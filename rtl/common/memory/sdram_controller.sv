`default_nettype none

module sdram_controller #(
    parameter int unsigned CONTROLLER_CLK_FREQ_HZ = 133_000_000,
    parameter int unsigned CAS_LATENCY = 3,
    parameter int unsigned INIT_DELAY_US = 200,
    parameter int unsigned BANK_ADDR_BITS = 2,
    parameter int unsigned ROW_ADDR_BITS = 13,
    parameter int unsigned COL_WORD_BITS = 9,
    parameter bit USE_EXTENDED_MODE_REG = 1'b1,
    parameter int unsigned INIT_REFRESH_COUNT = 2,
    parameter bit INIT_DQM_HIGH = 1'b1,
    // When 0, the controller does not auto-precharge after the last halfword
    // command. This is only intended for negative model tests: normal operation
    // requires 1 because there is no explicit post-transaction PRECHARGE state.
    parameter bit AUTO_PRECHARGE_LAST = 1'b1,
    parameter int unsigned T_RAS_NS = 42,
    parameter int unsigned T_RC_NS = 60
) (
    input  wire logic        controller_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,

    output wire logic        phy_cke,
    output wire logic        phy_cas,
    output wire logic        phy_ras,
    output wire logic        phy_we,
    output wire logic [1:0]  phy_ba,
    output wire logic [12:0] phy_a,
    inout  wire logic [15:0] phy_dq,
    output wire logic [1:0]  phy_dqm,

    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy
);

    // Bit 5 is set only in ST_WRITE_CMD_0/1 so the DQ output enable can be
    // derived directly from the state register without a decode LUT. Bit 0
    // selects the upper/lower write halfword for those two states.
    typedef enum logic [5:0] {
        ST_RESET               = 6'd0,
        ST_INIT_WAIT           = 6'd1,
        ST_INIT_CKE            = 6'd2,
        ST_INIT_PRECHARGE_WAIT = 6'd3,
        ST_INIT_REFRESH        = 6'd4,
        ST_INIT_REFRESH_WAIT   = 6'd5,
        ST_INIT_MR             = 6'd6,
        ST_INIT_MR_WAIT        = 6'd7,
        ST_INIT_EMR            = 6'd8,
        ST_INIT_EMR_WAIT       = 6'd9,
        ST_IDLE                = 6'd10,
        ST_REFRESH             = 6'd11,
        ST_REFRESH_WAIT        = 6'd12,
        ST_ACTIVATE            = 6'd13,
        ST_ACTIVATE_WAIT       = 6'd14,
        ST_READ_CMD_0          = 6'd15,
        ST_READ_CMD_1          = 6'd16,
        ST_READ_WAIT           = 6'd17,
        ST_READ_RECOVERY       = 6'd18,
        ST_WRITE_RECOVERY      = 6'd19,
        ST_WRITE_CMD_0         = 6'd32,
        ST_WRITE_CMD_1         = 6'd33
    } state_t;

    localparam logic [2:0] CMD_NOP     = 3'b111;
    localparam logic [2:0] CMD_ACT     = 3'b011;
    localparam logic [2:0] CMD_READ    = 3'b101;
    localparam logic [2:0] CMD_WRITE   = 3'b100;
    localparam logic [2:0] CMD_PRECHG  = 3'b010;
    localparam logic [2:0] CMD_AUTOREF = 3'b001;
    localparam logic [2:0] CMD_LMR     = 3'b000;

    function automatic int unsigned max_u(input int unsigned a, input int unsigned b);
        if (a > b) begin
            max_u = a;
        end else begin
            max_u = b;
        end
    endfunction

    function automatic logic [2:0] cas_mode_bits(input int unsigned cas);
        begin
            case (cas)
                2: cas_mode_bits = 3'b010;
                3: cas_mode_bits = 3'b011;
                default: cas_mode_bits = 3'b011;
            endcase
        end
    endfunction

    function automatic int unsigned ns_to_cycles_ceil(input int unsigned ns);
        logic [63:0] numerator;
        logic [63:0] quotient;
        begin
            numerator = ({32'd0, CONTROLLER_CLK_FREQ_HZ} * {32'd0, ns}) + 64'd1_000_000_000 - 64'd1;
            quotient = numerator / 64'd1_000_000_000;
            ns_to_cycles_ceil = quotient[31:0];
        end
    endfunction

    function automatic int unsigned ns_to_cycles_floor(input int unsigned ns);
        logic [63:0] numerator;
        logic [63:0] quotient;
        begin
            numerator = {32'd0, CONTROLLER_CLK_FREQ_HZ} * {32'd0, ns};
            quotient = numerator / 64'd1_000_000_000;
            ns_to_cycles_floor = quotient[31:0];
        end
    endfunction

    function automatic int unsigned us_to_cycles_ceil(input int unsigned us);
        logic [63:0] numerator;
        logic [63:0] quotient;
        begin
            numerator = ({32'd0, CONTROLLER_CLK_FREQ_HZ} * {32'd0, us}) + 64'd1_000_000 - 64'd1;
            quotient = numerator / 64'd1_000_000;
            us_to_cycles_ceil = quotient[31:0];
        end
    endfunction

    localparam int unsigned COL_HALFWORD_BITS = COL_WORD_BITS + 1;
    // Stage 0 is asserted in the same controller cycle as the READ command, and
    // the SDRAM/sample clock crossing adds two more controller cycles before the
    // controller-side consume point can safely use the captured data.
    localparam int unsigned READ_COMPLETION_STAGES = max_u(2, CAS_LATENCY + 2);
    localparam int unsigned TRP_CYCLES = max_u(2, ns_to_cycles_ceil(18));
    localparam int unsigned TRCD_CYCLES = max_u(2, ns_to_cycles_ceil(18));
    localparam int unsigned TRFC_CYCLES = max_u(2, ns_to_cycles_ceil(80));
    localparam int unsigned TMRD_CYCLES = 2;
    localparam int unsigned TWR_CYCLES = max_u(2, ns_to_cycles_ceil(15));
    localparam int unsigned TRAS_CYCLES = max_u(2, ns_to_cycles_ceil(T_RAS_NS));
    localparam int unsigned TRC_CYCLES = max_u(TRAS_CYCLES, ns_to_cycles_ceil(T_RC_NS));
    localparam int unsigned ACT_TO_CMD_CYCLES =
        max_u(TRCD_CYCLES, max_u(2, TRAS_CYCLES - 2));
    // The controller has no explicit PRECHARGE state and relies on the last
    // column command's auto-precharge. This global guard ensures the next ACT
    // or AUTO REFRESH does not start before tRC or tRAS + tRP has elapsed.
    localparam int unsigned ACT_GUARD_CYCLES = max_u(TRC_CYCLES, TRAS_CYCLES + TRP_CYCLES);
    localparam int unsigned ACT_GUARD_WIDTH = (ACT_GUARD_CYCLES <= 1) ? 1 : $clog2(ACT_GUARD_CYCLES);
    localparam int unsigned READ_RECOVERY_CYCLES = max_u(2, TRP_CYCLES + 1);
    localparam int unsigned WRITE_RECOVERY_CYCLES = max_u(4, TWR_CYCLES + TRP_CYCLES + 1);
    localparam int unsigned INIT_DELAY_CYCLES = max_u(2, us_to_cycles_ceil(INIT_DELAY_US));
    localparam int unsigned INIT_REFRESH_COUNT_WIDTH =
        (INIT_REFRESH_COUNT <= 1) ? 1 : $clog2(INIT_REFRESH_COUNT);
    localparam int unsigned REFRESH_MAX_CYCLES = max_u(2, ns_to_cycles_floor(7_813));
    localparam int unsigned REFRESH_SLIP_CYCLES =
        max_u(
            TRCD_CYCLES + READ_COMPLETION_STAGES + READ_RECOVERY_CYCLES + 2,
            TRCD_CYCLES + WRITE_RECOVERY_CYCLES + 3
        );
    localparam int unsigned REFRESH_INTERVAL_CYCLES =
        max_u(2, REFRESH_MAX_CYCLES - REFRESH_SLIP_CYCLES);
    localparam int unsigned TIMER_MAX_CYCLES =
        max_u(
            max_u(INIT_DELAY_CYCLES, TRFC_CYCLES),
            max_u(
                max_u(WRITE_RECOVERY_CYCLES, REFRESH_INTERVAL_CYCLES),
                READ_RECOVERY_CYCLES
            )
        );
    localparam int unsigned TIMER_WIDTH = (TIMER_MAX_CYCLES <= 1) ? 1 : $clog2(TIMER_MAX_CYCLES);

    initial begin
        if (CONTROLLER_CLK_FREQ_HZ == 0) begin
            $fatal(1, "sdram_controller: CONTROLLER_CLK_FREQ_HZ must be > 0");
        end
        if ((CAS_LATENCY != 2) && (CAS_LATENCY != 3)) begin
            $fatal(1, "sdram_controller: CAS_LATENCY must be 2 or 3, got %0d", CAS_LATENCY);
        end
        if ((BANK_ADDR_BITS == 0) || (BANK_ADDR_BITS > 2)) begin
            $fatal(1, "sdram_controller: BANK_ADDR_BITS must be 1..2, got %0d", BANK_ADDR_BITS);
        end
        if ((ROW_ADDR_BITS == 0) || (ROW_ADDR_BITS > 13)) begin
            $fatal(1, "sdram_controller: ROW_ADDR_BITS must be 1..13, got %0d", ROW_ADDR_BITS);
        end
        if ((COL_WORD_BITS == 0) || (COL_HALFWORD_BITS > 10)) begin
            $fatal(
                1,
                "sdram_controller: COL_WORD_BITS must be 1..9 so COL_HALFWORD_BITS fits A[9:0], got %0d",
                COL_WORD_BITS
            );
        end
        if ((COL_WORD_BITS + ROW_ADDR_BITS + BANK_ADDR_BITS) > 24) begin
            $fatal(
                1,
                "sdram_controller: geometry requires %0d word-address bits, max 24",
                COL_WORD_BITS + ROW_ADDR_BITS + BANK_ADDR_BITS
            );
        end
        if (INIT_REFRESH_COUNT == 0) begin
            $fatal(1, "sdram_controller: INIT_REFRESH_COUNT must be > 0");
        end
        if ((T_RAS_NS == 0) || (T_RC_NS == 0)) begin
            $fatal(1, "sdram_controller: T_RAS_NS and T_RC_NS must be > 0");
        end
    end

    localparam logic [2:0] MODE_REG_CAS = cas_mode_bits(CAS_LATENCY);
    localparam logic [12:0] MODE_REG = {3'b000, 1'b0, 2'b00, MODE_REG_CAS, 1'b0, 3'b000};
    localparam logic [12:0] EXT_MODE_REG = 13'b00000_010_00_000;

    state_t                  state;
    logic [TIMER_WIDTH-1:0]  wait_counter;
    logic [TIMER_WIDTH-1:0]  refresh_counter;
    logic                    refresh_pending;
    logic                    req_is_write;
    logic [23:0]             req_word_addr;
    logic [31:0]             req_word_data;
    logic                    req_pending;
    logic [COL_WORD_BITS-1:0] req_col_word;
    logic [COL_HALFWORD_BITS-1:0] req_col_halfword;
    logic [COL_HALFWORD_BITS-1:0] req_col_halfword_next;
    logic [ROW_ADDR_BITS-1:0] req_row;
    logic [BANK_ADDR_BITS-1:0] req_bank;
    logic [INIT_REFRESH_COUNT_WIDTH-1:0] init_refresh_counter;
    logic [ACT_GUARD_WIDTH-1:0] act_guard_counter;
    logic [READ_COMPLETION_STAGES-1:0] read_capture_valid_pipe;
    logic [READ_COMPLETION_STAGES-1:0] read_capture_low_pipe;
    logic [READ_COMPLETION_STAGES-1:0] read_capture_last_pipe;
    // The first halfword must be retained until the last pipeline slot fires.
    // The final low halfword is consumed from the controller-clock staging register.
    logic [15:0] read_high_pending;

    logic [2:0]  phy_cmd_reg;
    logic        phy_cke_reg;
    logic [1:0]  phy_ba_reg;
    logic [12:0] phy_a_reg;
    logic [1:0]  phy_dqm_reg;
    logic        phy_dq_oe_next;
    logic [15:0] phy_dq_out_next;
    logic [15:0] phy_dq_captured;
    logic [15:0] phy_dq_sync;

    assign phy_cke = phy_cke_reg;
    assign {phy_ras, phy_cas, phy_we} = phy_cmd_reg;
    assign phy_ba = phy_ba_reg;
    assign phy_a = phy_a_reg;
    assign phy_dqm = phy_dqm_reg;

    // Keep the write-data and output-enable registers per DQ lane so synthesis
    // and place-and-route can locate each lane's registers near its own pad.
    // The state encoding makes state[5] the write-command window and state[0]
    // the upper/lower halfword select, avoiding a shared decode LUT on these
    // wide-fanout I/O registers.
    assign phy_dq_oe_next = !rst && state[5];
    assign phy_dq_out_next = state[0] ? req_word_data[15:0] : req_word_data[31:16];

    generate
        for (genvar dq_idx = 0; dq_idx < 16; dq_idx++) begin : gen_phy_dq
            logic dq_oe_reg;
            logic dq_out_reg;

            (* keep = 1 *)
            always_ff @(posedge controller_clk) begin
                dq_oe_reg <= phy_dq_oe_next;
            end

            (* keep = 1, syn_useioff = 1 *)
            always_ff @(posedge controller_clk) begin
                dq_out_reg <= phy_dq_out_next[dq_idx];
            end

            assign phy_dq[dq_idx] = dq_oe_reg ? dq_out_reg : 1'bz;
        end
    endgenerate

    function automatic logic [12:0] build_col_phy_a(
        input logic [COL_HALFWORD_BITS-1:0] col,
        input logic auto_precharge
    );
        logic [12:0] a;
        begin
            a = 13'd0;
            a[COL_HALFWORD_BITS-1:0] = col;
            a[10] = auto_precharge;
            build_col_phy_a = a;
        end
    endfunction

    always_comb begin
        req_col_word = req_word_addr[COL_WORD_BITS-1:0];
        req_col_halfword = {req_col_word, 1'b0};
        req_col_halfword_next = req_col_halfword + COL_HALFWORD_BITS'(1);
        req_row = req_word_addr[COL_WORD_BITS +: ROW_ADDR_BITS];
        req_bank = req_word_addr[COL_WORD_BITS+ROW_ADDR_BITS +: BANK_ADDR_BITS];
    end

    always_ff @(posedge sample_clk) begin
        phy_dq_captured <= phy_dq;
    end

    always_ff @(posedge controller_clk) begin
        if (rst) begin
            state <= ST_RESET;
            wait_counter <= '0;
            refresh_counter <= '0;
            refresh_pending <= 1'b0;
            req_is_write <= 1'b0;
            req_word_addr <= '0;
            req_word_data <= '0;
            req_pending <= 1'b0;
            init_refresh_counter <= '0;
            act_guard_counter <= '0;
            read_capture_valid_pipe <= '0;
            read_capture_low_pipe <= '0;
            read_capture_last_pipe <= '0;
            read_high_pending <= '0;
            phy_cmd_reg <= CMD_NOP;
            phy_cke_reg <= 1'b0;
            phy_ba_reg <= 2'b00;
            phy_a_reg <= 13'h0000;
            phy_dqm_reg <= INIT_DQM_HIGH ? 2'b11 : 2'b00;
            word_q <= 32'h0000_0000;
            word_busy <= 1'b1;
        end else begin
            phy_dq_sync <= phy_dq_captured;
            phy_cmd_reg <= CMD_NOP;
            phy_dqm_reg <= 2'b00;

            read_capture_valid_pipe <= {
                read_capture_valid_pipe[READ_COMPLETION_STAGES-2:0],
                1'b0
            };
            read_capture_low_pipe <= {
                read_capture_low_pipe[READ_COMPLETION_STAGES-2:0],
                1'b0
            };
            read_capture_last_pipe <= {
                read_capture_last_pipe[READ_COMPLETION_STAGES-2:0],
                1'b0
            };

            if (refresh_counter == TIMER_WIDTH'(REFRESH_INTERVAL_CYCLES - 1)) begin
                refresh_counter <= '0;
                refresh_pending <= 1'b1;
            end else begin
                refresh_counter <= refresh_counter + 1'b1;
            end

            if (act_guard_counter != '0) begin
                act_guard_counter <= act_guard_counter - 1'b1;
            end

            if (!req_pending && (word_rd || word_wr)) begin
                req_is_write <= word_wr;
                req_word_addr <= word_addr;
                req_word_data <= word_data;
                req_pending <= 1'b1;
            end

            case (state)
                ST_RESET: begin
                    phy_cke_reg <= 1'b0;
                    phy_dqm_reg <= INIT_DQM_HIGH ? 2'b11 : 2'b00;
                    word_busy <= 1'b1;
                    wait_counter <= TIMER_WIDTH'(INIT_DELAY_CYCLES - 1);
                    state <= ST_INIT_WAIT;
                end

                ST_INIT_WAIT: begin
                    word_busy <= 1'b1;
                    phy_dqm_reg <= INIT_DQM_HIGH ? 2'b11 : 2'b00;
                    if (wait_counter == '0) begin
                        phy_cke_reg <= 1'b1;
                        wait_counter <= '0;
                        state <= ST_INIT_CKE;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_INIT_CKE: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        phy_cmd_reg <= CMD_PRECHG;
                        phy_a_reg <= 13'b001_0000_0000_000;
                        wait_counter <= TIMER_WIDTH'(TRP_CYCLES - 1);
                        state <= ST_INIT_PRECHARGE_WAIT;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_INIT_PRECHARGE_WAIT: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        init_refresh_counter <= '0;
                        state <= ST_INIT_REFRESH;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_INIT_REFRESH: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_AUTOREF;
                    wait_counter <= TIMER_WIDTH'(TRFC_CYCLES - 1);
                    state <= ST_INIT_REFRESH_WAIT;
                end

                ST_INIT_REFRESH_WAIT: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        if (init_refresh_counter ==
                            INIT_REFRESH_COUNT_WIDTH'(INIT_REFRESH_COUNT - 1)) begin
                            state <= ST_INIT_MR;
                        end else begin
                            init_refresh_counter <= init_refresh_counter + 1'b1;
                            state <= ST_INIT_REFRESH;
                        end
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_INIT_MR: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_LMR;
                    phy_ba_reg <= 2'b00;
                    phy_a_reg <= MODE_REG;
                    wait_counter <= TIMER_WIDTH'(TMRD_CYCLES - 1);
                    state <= ST_INIT_MR_WAIT;
                end

                ST_INIT_MR_WAIT: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        if (USE_EXTENDED_MODE_REG) begin
                            state <= ST_INIT_EMR;
                        end else begin
                            refresh_pending <= 1'b0;
                            word_busy <= 1'b0;
                            state <= ST_IDLE;
                        end
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_INIT_EMR: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_LMR;
                    phy_ba_reg <= 2'b10;
                    phy_a_reg <= EXT_MODE_REG;
                    wait_counter <= TIMER_WIDTH'(TMRD_CYCLES - 1);
                    state <= ST_INIT_EMR_WAIT;
                end

                ST_INIT_EMR_WAIT: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        refresh_pending <= 1'b0;
                        word_busy <= 1'b0;
                        state <= ST_IDLE;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_IDLE: begin
                    word_busy <= req_pending || word_rd || word_wr;
                    if (act_guard_counter == '0) begin
                        if (refresh_pending) begin
                            state <= ST_REFRESH;
                        end else if (req_pending) begin
                            req_pending <= 1'b0;
                            word_busy <= 1'b1;
                            state <= ST_ACTIVATE;
                        end
                    end
                end

                ST_REFRESH: begin
                    phy_cmd_reg <= CMD_AUTOREF;
                    refresh_pending <= 1'b0;
                    word_busy <= req_pending || word_rd || word_wr;
                    wait_counter <= TIMER_WIDTH'(TRFC_CYCLES - 1);
                    state <= ST_REFRESH_WAIT;
                end

                ST_REFRESH_WAIT: begin
                    word_busy <= req_pending || word_rd || word_wr;
                    if (wait_counter == '0) begin
                        state <= ST_IDLE;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_ACTIVATE: begin
                    phy_cmd_reg <= CMD_ACT;
                    phy_ba_reg <= 2'(req_bank);
                    phy_a_reg <= 13'(req_row);
                    act_guard_counter <= ACT_GUARD_WIDTH'(ACT_GUARD_CYCLES - 1);
                    wait_counter <= TIMER_WIDTH'(ACT_TO_CMD_CYCLES - 1);
                    state <= ST_ACTIVATE_WAIT;
                end

                ST_ACTIVATE_WAIT: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        if (req_is_write) begin
                            state <= ST_WRITE_CMD_0;
                        end else begin
                            state <= ST_READ_CMD_0;
                        end
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_READ_CMD_0: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_READ;
                    phy_ba_reg <= 2'(req_bank);
                    phy_a_reg <= build_col_phy_a(req_col_halfword, 1'b0);
                    read_capture_valid_pipe[0] <= 1'b1;
                    read_capture_low_pipe[0] <= 1'b0;
                    read_capture_last_pipe[0] <= 1'b0;
                    state <= ST_READ_CMD_1;
                end

                ST_READ_CMD_1: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_READ;
                    phy_ba_reg <= 2'(req_bank);
                    phy_a_reg <= build_col_phy_a(req_col_halfword_next, AUTO_PRECHARGE_LAST);
                    read_capture_valid_pipe[0] <= 1'b1;
                    read_capture_low_pipe[0] <= 1'b1;
                    read_capture_last_pipe[0] <= 1'b1;
                    state <= ST_READ_WAIT;
                end

                ST_READ_WAIT: begin
                    word_busy <= 1'b1;
                    if (read_capture_valid_pipe[READ_COMPLETION_STAGES-1]) begin
                        if (!read_capture_low_pipe[READ_COMPLETION_STAGES-1]) begin
                            read_high_pending <= phy_dq_sync;
                        end

                        if (read_capture_last_pipe[READ_COMPLETION_STAGES-1]) begin
                            word_q <= {read_high_pending, phy_dq_sync};
                            wait_counter <= TIMER_WIDTH'(READ_RECOVERY_CYCLES - 1);
                            state <= ST_READ_RECOVERY;
                        end
                    end
                end

                ST_READ_RECOVERY: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        word_busy <= 1'b0;
                        state <= ST_IDLE;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                ST_WRITE_CMD_0: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_WRITE;
                    phy_ba_reg <= 2'(req_bank);
                    phy_a_reg <= build_col_phy_a(req_col_halfword, 1'b0);
                    state <= ST_WRITE_CMD_1;
                end

                ST_WRITE_CMD_1: begin
                    word_busy <= 1'b1;
                    phy_cmd_reg <= CMD_WRITE;
                    phy_ba_reg <= 2'(req_bank);
                    phy_a_reg <= build_col_phy_a(req_col_halfword_next, AUTO_PRECHARGE_LAST);
                    wait_counter <= TIMER_WIDTH'(WRITE_RECOVERY_CYCLES - 1);
                    state <= ST_WRITE_RECOVERY;
                end

                ST_WRITE_RECOVERY: begin
                    word_busy <= 1'b1;
                    if (wait_counter == '0) begin
                        word_busy <= 1'b0;
                        state <= ST_IDLE;
                    end else begin
                        wait_counter <= wait_counter - 1'b1;
                    end
                end

                default: begin
                    word_busy <= 1'b1;
                    state <= ST_RESET;
                end
            endcase
        end
    end

endmodule

`default_nettype wire
