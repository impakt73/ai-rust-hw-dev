`default_nettype none

module sdram_controller_test_harness #(
    parameter int unsigned CONTROLLER_CLK_FREQ_HZ = 133_000_000,
    parameter int unsigned CAS_LATENCY = 3,
    parameter int unsigned EXTRA_READ_LATENCY_CYCLES = 0,
    parameter int unsigned BASE_READ_CAPTURE_STAGES = 0,
    parameter int unsigned INIT_DELAY_US = 10,
    parameter int unsigned BANK_ADDR_BITS = 2,
    parameter int unsigned ROW_ADDR_BITS = 13,
    parameter int unsigned COL_WORD_BITS = 9,
    parameter bit USE_EXTENDED_MODE_REG = 1'b1,
    parameter int unsigned INIT_REFRESH_COUNT = 2,
    parameter bit INIT_DQM_HIGH = 1'b1,
    parameter bit AUTO_PRECHARGE_LAST = 1'b1,
    parameter int unsigned T_RAS_NS = 42,
    parameter int unsigned T_RC_NS = 60,
    // Optional model-only timing overrides (0 means mirror controller parameters).
    parameter int unsigned MODEL_T_RAS_NS = 0,
    parameter int unsigned MODEL_T_RC_NS = 0
) (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);

    localparam logic [2:0] CMD_ACT     = 3'b011;
    localparam logic [2:0] CMD_READ    = 3'b101;
    localparam logic [2:0] CMD_WRITE   = 3'b100;
    localparam logic [2:0] CMD_PRECHG  = 3'b010;
    localparam logic [2:0] CMD_AUTOREF = 3'b001;
    localparam logic [2:0] CMD_LMR     = 3'b000;
    localparam logic [2:0] CMD_NOP     = 3'b111;

    localparam int unsigned BANK_COUNT = 4;
    localparam int unsigned COL_HALFWORD_BITS = COL_WORD_BITS + 1;
    localparam int unsigned MAX_READ_PIPE = 8;
    // Bounded behavioral memory model. Tests must keep the number of distinct
    // written halfword keys within MODEL_ENTRIES; overflow is flagged as an error.
    localparam int unsigned MODEL_ENTRIES = 64;
    localparam int unsigned MODEL_IDX_WIDTH = 6;

    function automatic int unsigned max_u(input int unsigned a, input int unsigned b);
        if (a > b) begin
            max_u = a;
        end else begin
            max_u = b;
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

    localparam int unsigned MODEL_TRAS_NS = (MODEL_T_RAS_NS == 0) ? T_RAS_NS : MODEL_T_RAS_NS;
    localparam int unsigned MODEL_TRC_NS = (MODEL_T_RC_NS == 0) ? T_RC_NS : MODEL_T_RC_NS;
    localparam int unsigned TIMING_TRP_CYCLES = max_u(2, ns_to_cycles_ceil(18));
    localparam int unsigned TIMING_TRCD_CYCLES = max_u(2, ns_to_cycles_ceil(18));
    localparam int unsigned TIMING_TWR_CYCLES = max_u(2, ns_to_cycles_ceil(15));
    localparam int unsigned TIMING_TRFC_CYCLES = max_u(2, ns_to_cycles_ceil(80));
    localparam int unsigned TIMING_TRAS_CYCLES = max_u(2, ns_to_cycles_ceil(MODEL_TRAS_NS));
    localparam int unsigned TIMING_TRC_CYCLES =
        max_u(TIMING_TRAS_CYCLES, ns_to_cycles_ceil(MODEL_TRC_NS));

    logic        phy_cke;
    logic        phy_cas;
    logic        phy_ras;
    logic        phy_we;
    logic [1:0]  phy_ba;
    logic [12:0] phy_a;
    tri   [15:0] phy_dq;
    logic [1:0]  phy_dqm;

    logic        model_dq_oe;
    logic [15:0] model_dq_out;

    logic [12:0] active_row [0:BANK_COUNT-1];
    logic        active_row_valid [0:BANK_COUNT-1];
    logic        access_started;
    logic        mode_register_written;
    logic [MAX_READ_PIPE-1:0] read_valid_pipe;
    logic [15:0] read_data_pipe [0:MAX_READ_PIPE-1];

    logic [24:0] mem_key [0:MODEL_ENTRIES-1];
    logic [15:0] mem_data [0:MODEL_ENTRIES-1];
    logic [MODEL_ENTRIES-1:0] mem_valid;
    logic [MODEL_IDX_WIDTH-1:0] alloc_ptr;

    logic [31:0] cycle_counter;
    logic [31:0] last_act_cycle [0:BANK_COUNT-1];
    logic [31:0] last_precharge_cycle [0:BANK_COUNT-1];
    logic [31:0] last_write_cycle [0:BANK_COUNT-1];
    logic [31:0] last_autoref_cycle;
    logic [BANK_COUNT-1:0] bank_act_seen;
    logic [BANK_COUNT-1:0] bank_precharge_seen;
    logic [BANK_COUNT-1:0] bank_write_seen;
    logic autoref_seen;

    logic [12:0] write_active_row;
    logic [24:0] write_key;
    logic        write_match_found;
    logic [MODEL_IDX_WIDTH-1:0] write_match_idx;
    logic        write_free_found;
    logic [MODEL_IDX_WIDTH-1:0] write_free_idx;

    assign phy_dq = model_dq_oe ? model_dq_out : 16'hZZZZ;

    function automatic logic [12:0] select_active_row(input logic [1:0] bank);
        begin
            case (bank)
                2'd0: select_active_row = active_row[0];
                2'd1: select_active_row = active_row[1];
                2'd2: select_active_row = active_row[2];
                default: select_active_row = active_row[3];
            endcase
        end
    endfunction

    function automatic logic [24:0] make_key(
        input logic [1:0]  bank,
        input logic [12:0] row,
        input logic [COL_HALFWORD_BITS-1:0] col
    );
        logic [9:0] col10;
        begin
            col10 = 10'd0;
            col10[COL_HALFWORD_BITS-1:0] = col;
            make_key = {bank, row, col10};
        end
    endfunction

    function automatic logic [15:0] read_halfword(
        input logic [1:0]  bank,
        input logic [12:0] row,
        input logic [COL_HALFWORD_BITS-1:0] col
    );
        logic [24:0] key;
        logic [15:0] value;
        begin
            key = make_key(bank, row, col);
            value = 16'h0000;
            for (int unsigned idx = 0; idx < MODEL_ENTRIES; idx++) begin
                if (mem_valid[idx] && (mem_key[idx] == key)) begin
                    value = mem_data[idx];
                end
            end
            read_halfword = value;
        end
    endfunction

    function automatic int unsigned read_pipeline_slot(
        input logic [2:0] cas_latency
    );
        begin
            // The attached SDR SDRAM is only expected to run at CL=2 or CL=3.
            // Keep lower values pinned to slot 0 (the next chip-model beat) so
            // the behavioral model still has a deterministic fallback if a test
            // wrapper is misconfigured.
            if (cas_latency <= 1) begin
                read_pipeline_slot = 0;
            end else begin
                read_pipeline_slot = int'(cas_latency) + EXTRA_READ_LATENCY_CYCLES - 1;
            end
        end
    endfunction

    always_comb begin
        write_active_row = select_active_row(phy_ba);
        write_key = make_key(phy_ba, write_active_row, phy_a[COL_HALFWORD_BITS-1:0]);
        write_match_found = 1'b0;
        write_match_idx = '0;
        write_free_found = 1'b0;
        write_free_idx = alloc_ptr;
        for (int unsigned idx = 0; idx < MODEL_ENTRIES; idx++) begin
            if (mem_valid[idx] && (mem_key[idx] == write_key)) begin
                write_match_found = 1'b1;
                write_match_idx = MODEL_IDX_WIDTH'(idx);
            end
            if (!write_free_found && !mem_valid[idx]) begin
                write_free_found = 1'b1;
                write_free_idx = MODEL_IDX_WIDTH'(idx);
            end
        end
    end

    sdram_controller #(
        .CONTROLLER_CLK_FREQ_HZ(CONTROLLER_CLK_FREQ_HZ),
        .CAS_LATENCY(CAS_LATENCY),
        .EXTRA_READ_LATENCY_CYCLES(EXTRA_READ_LATENCY_CYCLES),
        .BASE_READ_CAPTURE_STAGES(BASE_READ_CAPTURE_STAGES),
        .INIT_DELAY_US(INIT_DELAY_US),
        .BANK_ADDR_BITS(BANK_ADDR_BITS),
        .ROW_ADDR_BITS(ROW_ADDR_BITS),
        .COL_WORD_BITS(COL_WORD_BITS),
        .USE_EXTENDED_MODE_REG(USE_EXTENDED_MODE_REG),
        .INIT_REFRESH_COUNT(INIT_REFRESH_COUNT),
        .INIT_DQM_HIGH(INIT_DQM_HIGH),
        .AUTO_PRECHARGE_LAST(AUTO_PRECHARGE_LAST),
        .T_RAS_NS(T_RAS_NS),
        .T_RC_NS(T_RC_NS)
    ) dut (
        .controller_clk(controller_clk),
        .sample_clk(sample_clk),
        .rst(rst),
        .phy_cke(phy_cke),
        .phy_cas(phy_cas),
        .phy_ras(phy_ras),
        .phy_we(phy_we),
        .phy_ba(phy_ba),
        .phy_a(phy_a),
        .phy_dq(phy_dq),
        .phy_dqm(phy_dqm),
        .word_rd(word_rd),
        .word_wr(word_wr),
        .word_addr(word_addr),
        .word_data(word_data),
        .word_q(word_q),
        .word_busy(word_busy)
    );

    always_ff @(posedge chip_clk) begin
        automatic int unsigned read_slot;
        read_slot = read_pipeline_slot(loaded_mode_reg[6:4]);

        if (rst) begin
            for (int unsigned bank = 0; bank < BANK_COUNT; bank++) begin
                active_row[bank] <= '0;
                active_row_valid[bank] <= 1'b0;
            end
            for (int unsigned pipe_idx = 0; pipe_idx < MAX_READ_PIPE; pipe_idx++) begin
                read_valid_pipe[pipe_idx] <= 1'b0;
                read_data_pipe[pipe_idx] <= '0;
            end
            loaded_mode_reg <= 13'b000_0_00_011_0_000;
            read_cmd_count <= '0;
            write_cmd_count <= '0;
            refresh_cmd_count <= '0;
            protocol_error_count <= '0;
            emr_write_count <= '0;
            init_refresh_cmd_count <= '0;
            timing_error_count <= '0;
            access_started <= 1'b0;
            mode_register_written <= 1'b0;
            mem_valid <= '0;
            alloc_ptr <= '0;
            cycle_counter <= '0;
            last_autoref_cycle <= '0;
            bank_act_seen <= '0;
            bank_precharge_seen <= '0;
            bank_write_seen <= '0;
            autoref_seen <= 1'b0;
            for (int unsigned bank = 0; bank < BANK_COUNT; bank++) begin
                last_act_cycle[bank] <= '0;
                last_precharge_cycle[bank] <= '0;
                last_write_cycle[bank] <= '0;
            end
            model_dq_oe <= 1'b0;
            model_dq_out <= '0;
        end else begin
            cycle_counter <= cycle_counter + 1'b1;
            model_dq_oe <= read_valid_pipe[0];
            model_dq_out <= read_data_pipe[0];

            for (int unsigned pipe_idx = 0; pipe_idx < MAX_READ_PIPE - 1; pipe_idx++) begin
                read_valid_pipe[pipe_idx] <= read_valid_pipe[pipe_idx + 1];
                read_data_pipe[pipe_idx] <= read_data_pipe[pipe_idx + 1];
            end
            read_valid_pipe[MAX_READ_PIPE - 1] <= 1'b0;
            read_data_pipe[MAX_READ_PIPE - 1] <= '0;

            if (autoref_seen &&
                ({phy_ras, phy_cas, phy_we} != CMD_NOP) &&
                ({phy_ras, phy_cas, phy_we} != CMD_AUTOREF) &&
                ((cycle_counter - last_autoref_cycle) < TIMING_TRFC_CYCLES)) begin
                timing_error_count <= timing_error_count + 1'b1;
            end

            unique case ({phy_ras, phy_cas, phy_we})
                CMD_PRECHG: begin
                    if (phy_a[10]) begin
                        for (int unsigned bank = 0; bank < BANK_COUNT; bank++) begin
                            if (active_row_valid[bank] &&
                                bank_act_seen[bank] &&
                                ((cycle_counter - last_act_cycle[bank]) < TIMING_TRAS_CYCLES)) begin
                                timing_error_count <= timing_error_count + 1'b1;
                            end
                            active_row_valid[bank] <= 1'b0;
                            last_precharge_cycle[bank] <= cycle_counter;
                            bank_precharge_seen[bank] <= 1'b1;
                        end
                    end else begin
                        if (active_row_valid[int'(phy_ba)] &&
                            bank_act_seen[int'(phy_ba)] &&
                            ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRAS_CYCLES)) begin
                            timing_error_count <= timing_error_count + 1'b1;
                        end
                        active_row_valid[int'(phy_ba)] <= 1'b0;
                        last_precharge_cycle[int'(phy_ba)] <= cycle_counter;
                        bank_precharge_seen[int'(phy_ba)] <= 1'b1;
                    end
                end

                CMD_ACT: begin
                    if (active_row_valid[int'(phy_ba)] ||
                        (!access_started &&
                         ((init_refresh_cmd_count != 8'(INIT_REFRESH_COUNT)) ||
                          !mode_register_written))) begin
                        protocol_error_count <= protocol_error_count + 1'b1;
                    end
                    if (bank_act_seen[int'(phy_ba)] &&
                        ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRC_CYCLES)) begin
                        timing_error_count <= timing_error_count + 1'b1;
                    end
                    if (bank_precharge_seen[int'(phy_ba)] &&
                        ((cycle_counter - last_precharge_cycle[int'(phy_ba)]) < TIMING_TRP_CYCLES)) begin
                        timing_error_count <= timing_error_count + 1'b1;
                    end
                    if (bank_write_seen[int'(phy_ba)] &&
                        ((cycle_counter - last_write_cycle[int'(phy_ba)]) <
                         (TIMING_TWR_CYCLES + TIMING_TRP_CYCLES))) begin
                        timing_error_count <= timing_error_count + 1'b1;
                    end
                    active_row[int'(phy_ba)] <= phy_a;
                    active_row_valid[int'(phy_ba)] <= 1'b1;
                    last_act_cycle[int'(phy_ba)] <= cycle_counter;
                    bank_act_seen[int'(phy_ba)] <= 1'b1;
                    access_started <= 1'b1;
                end

                CMD_READ: begin
                    if (active_row_valid[int'(phy_ba)]) begin
                        if (bank_act_seen[int'(phy_ba)] &&
                            ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRCD_CYCLES)) begin
                            timing_error_count <= timing_error_count + 1'b1;
                        end
                        if (phy_a[10] &&
                            bank_act_seen[int'(phy_ba)] &&
                            ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRAS_CYCLES)) begin
                            timing_error_count <= timing_error_count + 1'b1;
                        end
                        read_valid_pipe[read_slot] <= 1'b1;
                        read_data_pipe[read_slot] <= read_halfword(
                            phy_ba,
                            select_active_row(phy_ba),
                            phy_a[COL_HALFWORD_BITS-1:0]
                        );
                    end else begin
                        protocol_error_count <= protocol_error_count + 1'b1;
                    end
                    if (phy_a[10]) begin
                        active_row_valid[int'(phy_ba)] <= 1'b0;
                        last_precharge_cycle[int'(phy_ba)] <= cycle_counter;
                        bank_precharge_seen[int'(phy_ba)] <= 1'b1;
                    end
                    read_cmd_count <= read_cmd_count + 1'b1;
                end

                CMD_WRITE: begin
                    if (active_row_valid[int'(phy_ba)]) begin
                        if (bank_act_seen[int'(phy_ba)] &&
                            ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRCD_CYCLES)) begin
                            timing_error_count <= timing_error_count + 1'b1;
                        end
                        if (phy_a[10] &&
                            bank_act_seen[int'(phy_ba)] &&
                            ((cycle_counter - last_act_cycle[int'(phy_ba)]) < TIMING_TRAS_CYCLES)) begin
                            timing_error_count <= timing_error_count + 1'b1;
                        end
                        if (write_match_found) begin
                            if (!phy_dqm[0]) begin
                                mem_data[write_match_idx][7:0] <= phy_dq[7:0];
                            end
                            if (!phy_dqm[1]) begin
                                mem_data[write_match_idx][15:8] <= phy_dq[15:8];
                            end
                        end else begin
                            if (!write_free_found) begin
                                protocol_error_count <= protocol_error_count + 1'b1;
                            end
                            mem_key[write_free_idx] <= write_key;
                            mem_valid[write_free_idx] <= 1'b1;
                            if (!phy_dqm[0]) begin
                                mem_data[write_free_idx][7:0] <= phy_dq[7:0];
                            end else begin
                                mem_data[write_free_idx][7:0] <= 8'h00;
                            end
                            if (!phy_dqm[1]) begin
                                mem_data[write_free_idx][15:8] <= phy_dq[15:8];
                            end else begin
                                mem_data[write_free_idx][15:8] <= 8'h00;
                            end
                            alloc_ptr <= write_free_idx + 1'b1;
                        end
                    end else begin
                        protocol_error_count <= protocol_error_count + 1'b1;
                    end
                    last_write_cycle[int'(phy_ba)] <= cycle_counter;
                    bank_write_seen[int'(phy_ba)] <= 1'b1;
                    if (phy_a[10]) begin
                        active_row_valid[int'(phy_ba)] <= 1'b0;
                        last_precharge_cycle[int'(phy_ba)] <= cycle_counter;
                        bank_precharge_seen[int'(phy_ba)] <= 1'b1;
                    end
                    write_cmd_count <= write_cmd_count + 1'b1;
                end

                CMD_AUTOREF: begin
                    if (autoref_seen &&
                        ((cycle_counter - last_autoref_cycle) < TIMING_TRFC_CYCLES)) begin
                        timing_error_count <= timing_error_count + 1'b1;
                    end
                    for (int unsigned bank = 0; bank < BANK_COUNT; bank++) begin
                        if (active_row_valid[bank]) begin
                            protocol_error_count <= protocol_error_count + 1'b1;
                        end
                    end
                    last_autoref_cycle <= cycle_counter;
                    autoref_seen <= 1'b1;
                    refresh_cmd_count <= refresh_cmd_count + 1'b1;
                    if (!access_started) begin
                        init_refresh_cmd_count <= init_refresh_cmd_count + 1'b1;
                    end
                end

                CMD_LMR: begin
                    if (phy_ba == 2'b00) begin
                        loaded_mode_reg <= phy_a;
                        mode_register_written <= 1'b1;
                    end else if (phy_ba == 2'b10) begin
                        emr_write_count <= emr_write_count + 1'b1;
                        if (!USE_EXTENDED_MODE_REG) begin
                            protocol_error_count <= protocol_error_count + 1'b1;
                        end
                    end else begin
                        protocol_error_count <= protocol_error_count + 1'b1;
                    end
                end

                default: begin
                end
            endcase
        end
    end

endmodule

/* verilator lint_off MULTITOP */
module sdram_controller_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(133_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10)
    ) dut (.*);
endmodule

module sdram_controller_cas2_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(133_000_000),
        .CAS_LATENCY(2),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10)
    ) dut (.*);
endmodule

module sdram_controller_extra_latency_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(133_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(2),
        .INIT_DELAY_US(10)
    ) dut (.*);
endmodule

module sdram_controller_100mhz_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(100_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10)
    ) dut (.*);
endmodule

module sdram_controller_w9825_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(50_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10),
        .BANK_ADDR_BITS(2),
        .ROW_ADDR_BITS(13),
        .COL_WORD_BITS(8),
        .USE_EXTENDED_MODE_REG(1'b0),
        .INIT_REFRESH_COUNT(8),
        .INIT_DQM_HIGH(1'b1),
        .AUTO_PRECHARGE_LAST(1'b1),
        .T_RAS_NS(42),
        .T_RC_NS(60)
    ) dut (.*);
endmodule

module sdram_controller_no_precharge_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(50_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10),
        .BANK_ADDR_BITS(2),
        .ROW_ADDR_BITS(13),
        .COL_WORD_BITS(8),
        .USE_EXTENDED_MODE_REG(1'b0),
        .INIT_REFRESH_COUNT(8),
        .INIT_DQM_HIGH(1'b1),
        .AUTO_PRECHARGE_LAST(1'b0),
        .T_RAS_NS(42),
        .T_RC_NS(60)
    ) dut (.*);
endmodule
module sdram_controller_timing_violation_test_wrapper (
    input  wire logic        controller_clk,
    input  wire logic        chip_clk,
    input  wire logic        sample_clk,
    input  wire logic        rst,
    input  wire logic        word_rd,
    input  wire logic        word_wr,
    input  wire logic [23:0] word_addr,
    input  wire logic [31:0] word_data,
    output logic [31:0]      word_q,
    output logic             word_busy,
    output logic [12:0]      loaded_mode_reg,
    output logic [7:0]       read_cmd_count,
    output logic [7:0]       write_cmd_count,
    output logic [7:0]       refresh_cmd_count,
    output logic [7:0]       protocol_error_count,
    output logic [7:0]       emr_write_count,
    output logic [7:0]       init_refresh_cmd_count,
    output logic [7:0]       timing_error_count
);
    sdram_controller_test_harness #(
        .CONTROLLER_CLK_FREQ_HZ(50_000_000),
        .CAS_LATENCY(3),
        .EXTRA_READ_LATENCY_CYCLES(0),
        .INIT_DELAY_US(10),
        .BANK_ADDR_BITS(2),
        .ROW_ADDR_BITS(13),
        .COL_WORD_BITS(8),
        .USE_EXTENDED_MODE_REG(1'b0),
        .INIT_REFRESH_COUNT(8),
        .INIT_DQM_HIGH(1'b1),
        .AUTO_PRECHARGE_LAST(1'b1),
        .T_RAS_NS(42),
        .T_RC_NS(60),
        .MODEL_T_RAS_NS(200)
    ) dut (.*);
endmodule
/* verilator lint_on MULTITOP */

`default_nettype wire
