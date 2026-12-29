`default_nettype none
// ALU Module - Arithmetic Logic Unit
// Implements RISC-V RV32I ALU operations
// Multi-cycle support for multiplication and division operations
// Configurable M extension support for resource-constrained FPGAs

module alu #(
    parameter bit ENABLE_M_EXT = 1'b1  // RV32M extension: Multiply/Divide (default: enabled)
) (
    input wire logic        clk,
    input wire logic        rst,
    input wire logic [31:0] a,
    input wire logic [31:0] b,
    input wire logic [4:0]  alu_op,
    input wire logic        in_valid,
    output logic        in_ready,
    output logic [31:0] out_data,
    output logic        out_valid
);

    // ALU Operation Encodings (RV32I)
    localparam logic [4:0] ALU_ADD  = 5'b00000;
    localparam logic [4:0] ALU_SUB  = 5'b00001;
    localparam logic [4:0] ALU_AND  = 5'b00010;
    localparam logic [4:0] ALU_OR   = 5'b00011;
    localparam logic [4:0] ALU_XOR  = 5'b00100;
    localparam logic [4:0] ALU_SLL  = 5'b00101;
    localparam logic [4:0] ALU_SRL  = 5'b00110;
    localparam logic [4:0] ALU_SRA  = 5'b00111;
    localparam logic [4:0] ALU_SLT  = 5'b01000;
    localparam logic [4:0] ALU_SLTU = 5'b01001;
    
    // M Extension Operation Encodings (RV32IM)
    localparam logic [4:0] ALU_MUL    = 5'b01010;  // Multiply (lower 32 bits)
    localparam logic [4:0] ALU_MULH   = 5'b01011;  // Multiply High (signed×signed)
    localparam logic [4:0] ALU_MULHSU = 5'b01100;  // Multiply High (signed×unsigned)
    localparam logic [4:0] ALU_MULHU  = 5'b01101;  // Multiply High (unsigned×unsigned)
    localparam logic [4:0] ALU_DIV    = 5'b01110;  // Divide (signed)
    localparam logic [4:0] ALU_DIVU   = 5'b01111;  // Divide (unsigned)
    localparam logic [4:0] ALU_REM    = 5'b10000;  // Remainder (signed)
    localparam logic [4:0] ALU_REMU   = 5'b10001;  // Remainder (unsigned)
    
    // A Extension Operation Encodings (RV32A - Atomic MIN/MAX)
    localparam logic [4:0] ALU_MIN    = 5'b10010;  // Minimum (signed)
    localparam logic [4:0] ALU_MAX    = 5'b10011;  // Maximum (signed)
    localparam logic [4:0] ALU_MINU   = 5'b10100;  // Minimum (unsigned)
    localparam logic [4:0] ALU_MAXU   = 5'b10101;  // Maximum (unsigned)

    // ============================================================
    // M Extension: Division Unit (Conditional Generation)
    // ============================================================
    // Division unit signals
    logic        div_start;
    logic        div_is_signed;
    logic        div_rem_sel;
    logic [31:0] div_result;
    logic        div_ready;
    logic        launch_is_div_op;
    logic        launch_op;
    
    generate
        if (ENABLE_M_EXT) begin : gen_m_ext
            // Instantiate division unit with default 32-bit width for integer operations
            div_unit #(
                .WIDTH(32)
            ) u_div (
                .clk(clk),
                .rst(rst),
                .start(div_start),
                .is_signed(div_is_signed),
                .rem_sel(div_rem_sel),
                .dividend(req_a_reg),
                .divisor(req_b_reg),
                .result(div_result),
                .ready(div_ready)
            );
            
            // Start division when requested
            assign div_start = launch_op && launch_is_div_op;
        end else begin : gen_no_m_ext
            // M extension disabled: No division unit
            assign div_result = 32'd0;
            assign div_ready = 1'b1;
            assign div_start = 1'b0;
        end
    endgenerate
    
    // ============================================================
    // M Extension: Multiplication Unit (Conditional Generation)
    // ============================================================
    // Multi-cycle shift-and-add multiplier for MUL, MULH, MULHSU, MULHU
    // Replaces single-cycle 64x64 multiplier for better FPGA resource usage
    logic        mul_start;
    logic [1:0]  mul_op_type;
    logic [31:0] mul_result;
    logic        mul_ready;
    logic        launch_is_mul_op;
    
    generate
        if (ENABLE_M_EXT) begin : gen_multiplier
            // Instantiate multiplication unit with default 32-bit width for integer operations
            mul_unit #(
                .WIDTH(32)
            ) u_mul (
                .clk(clk),
                .rst(rst),
                .start(mul_start),
                .op_type(mul_op_type),
                .multiplicand(req_a_reg),
                .multiplier(req_b_reg),
                .result(mul_result),
                .ready(mul_ready)
            );
            
            // Start multiplication when requested
            assign mul_start = launch_op && launch_is_mul_op;
        end else begin : gen_no_multiplier
            // M extension disabled: No multiplier
            assign mul_result = 32'd0;
            assign mul_ready = 1'b1;
            assign mul_start = 1'b0;
        end
    endgenerate
    
    logic [31:0] bitwise_result;
    logic [31:0] shift_coarse_result;
    logic [31:0] shift_fine_result;
    logic [31:0] muldiv_result;
    logic        launch_is_add_op;
    logic        launch_is_staged_arith_op;
    logic        launch_is_bitwise_op;
    logic        launch_is_shift_op;
    logic        launch_is_minmax_op;
    logic [31:0] arith_operand_b;
    logic [32:0] arith_sum_ext;
    logic [31:0] arith_sum;
    logic        arith_signed_lt;
    logic        arith_unsigned_lt;
    logic        minmax_signed_lt;
    logic        minmax_unsigned_lt;
    logic [31:0] arith_sum_reg;
    logic        arith_signed_lt_reg;
    logic        arith_unsigned_lt_reg;
    logic        simple_stage_reg;
    logic [31:0] shift_stage_reg;
    logic        shift_stage_valid_reg;
    logic        minmax_signed_lt_reg;
    logic        minmax_unsigned_lt_reg;
    logic        minmax_use_signed_compare_reg;
    logic        minmax_is_min_op_reg;
    logic        minmax_less_than_reg;
    logic [31:0] minmax_min_result_reg;
    logic [31:0] minmax_max_result_reg;
    logic        pending_operation_reg;
    logic [31:0] req_a_reg;
    logic [31:0] req_b_reg;
    // Dedicated operand copies for the shared add/subtract/compare carry chain.
    // Operand inversion and carry-in are captured at launch so the carry tree
    // is driven directly from local flops with no pre-adder select mux.
    logic [31:0] arith_a_reg;
    logic [31:0] arith_b_reg;
    logic        arith_sub_reg;
    logic        arith_b_sign_reg;
    // Per-class response registers isolate the result mux from the arithmetic
    // carry chain; out_data selects among registered results.
    logic [31:0] add_result_reg;
    logic [31:0] staged_arith_result_reg;
    logic [31:0] bitwise_result_reg;
    logic [31:0] shift_result_reg;
    logic [31:0] muldiv_result_reg;
    logic [31:0] minmax_result_reg;
    logic [4:0]  req_op_reg;
    logic        req_is_add_reg;
    logic        req_is_staged_arith_reg;
    logic        req_is_bitwise_reg;
    logic        req_is_shift_reg;
    logic        req_is_minmax_reg;
    logic        req_is_mul_reg;
    logic        req_is_div_reg;
    // minmax_state_reg is reset to MINMAX_STAGE_IDLE and acts as the
    // validity/control guard for the min/max pipeline. The datapath payload
    // registers (minmax_signed_lt_reg/minmax_unsigned_lt_reg/
    // minmax_less_than_reg/minmax_min_result_reg/minmax_max_result_reg)
    // intentionally stay off the reset fanout per project reset guidelines.
    typedef enum logic [2:0] {
        MINMAX_STAGE_IDLE            = 3'd0,
        MINMAX_STAGE_COMPARE_CAPTURE = 3'd1,
        MINMAX_STAGE_COMPARE_SELECT  = 3'd2,
        MINMAX_STAGE_RESULT_CAPTURE  = 3'd3,
        MINMAX_STAGE_OUTPUT_SELECT   = 3'd4
    } minmax_state_t;
    minmax_state_t minmax_state_reg;

    assign launch_is_add_op = (alu_op == ALU_ADD);

    assign launch_is_staged_arith_op = (alu_op == ALU_SUB)  ||
                                       (alu_op == ALU_SLT)  ||
                                       (alu_op == ALU_SLTU);

    assign launch_is_bitwise_op = (alu_op == ALU_AND) ||
                                  (alu_op == ALU_OR)  ||
                                  (alu_op == ALU_XOR);

    assign launch_is_shift_op = (alu_op == ALU_SLL) ||
                                (alu_op == ALU_SRL) ||
                                (alu_op == ALU_SRA);

    assign launch_is_minmax_op = (alu_op == ALU_MIN)  ||
                                 (alu_op == ALU_MAX)  ||
                                 (alu_op == ALU_MINU) ||
                                 (alu_op == ALU_MAXU);

    assign launch_is_mul_op = ENABLE_M_EXT &&
                              ((alu_op == ALU_MUL)    ||
                               (alu_op == ALU_MULH)   ||
                               (alu_op == ALU_MULHSU) ||
                               (alu_op == ALU_MULHU));

    assign launch_is_div_op = ENABLE_M_EXT &&
                              ((alu_op == ALU_DIV)  ||
                               (alu_op == ALU_DIVU) ||
                               (alu_op == ALU_REM)  ||
                               (alu_op == ALU_REMU));

    // Shared add/subtract carry chain for ADD/SUB/SLT/SLTU and atomics MIN/MAX.
    // The subtract flag is registered at launch and selects the inverted
    // operand before the CCU2C chain; the result capture has no post-adder mux.
    assign arith_operand_b = arith_sub_reg ? ~arith_b_reg : arith_b_reg;

    assign arith_sum_ext = {1'b0, arith_a_reg} + {1'b0, arith_operand_b} +
                           {32'd0, arith_sub_reg};
    assign arith_sum = arith_sum_ext[31:0];
    assign arith_unsigned_lt = ~arith_sum_ext[32];
    assign arith_signed_lt =
        (arith_a_reg[31] != arith_b_sign_reg) ? arith_a_reg[31] : arith_sum[31];
    assign minmax_signed_lt = arith_signed_lt;
    assign minmax_unsigned_lt = arith_unsigned_lt;

    // Backpressure new requests while the ALU holds a latched request that has not
    // yet produced a registered response.
    assign in_ready = !pending_operation_reg;
    assign launch_op = in_valid && in_ready;

    always_comb begin
        bitwise_result = 32'd0;

        case (req_op_reg)
            ALU_AND: bitwise_result = req_a_reg & req_b_reg;
            ALU_OR:  bitwise_result = req_a_reg | req_b_reg;
            ALU_XOR: bitwise_result = req_a_reg ^ req_b_reg;
            default: bitwise_result = 32'd0;
        endcase
    end

    // Split the barrel shifter across two request stages: coarse shift by
    // req_b[4:2] (multiples of four) in the first stage, then the fine 0-3 bit
    // shift in the second stage. This keeps each shifter cone within one cycle.
    always_comb begin
        shift_coarse_result = 32'd0;

        case (req_op_reg)
            ALU_SLL: shift_coarse_result = req_a_reg << {req_b_reg[4:2], 2'b00};
            ALU_SRL: shift_coarse_result = req_a_reg >> {req_b_reg[4:2], 2'b00};
            ALU_SRA: shift_coarse_result = $signed(req_a_reg) >>> {req_b_reg[4:2], 2'b00};
            default: shift_coarse_result = 32'd0;
        endcase
    end

    always_comb begin
        shift_fine_result = 32'd0;

        case (req_op_reg)
            ALU_SLL: shift_fine_result = shift_stage_reg << req_b_reg[1:0];
            ALU_SRL: shift_fine_result = shift_stage_reg >> req_b_reg[1:0];
            ALU_SRA: shift_fine_result = $signed(shift_stage_reg) >>> req_b_reg[1:0];
            default: shift_fine_result = 32'd0;
        endcase
    end

    always_comb begin
        if (!ENABLE_M_EXT) begin
            muldiv_result = 32'd0;
        end else if (req_is_mul_reg) begin
            muldiv_result = mul_result;
        end else if (req_is_div_reg) begin
            muldiv_result = div_result;
        end else begin
            muldiv_result = 32'd0;
        end
    end

    // Staged subtract/compare result selection (second cycle after request).
    logic [31:0] staged_arith_result;
    always_comb begin
        case (req_op_reg)
            ALU_SUB: staged_arith_result = arith_sum_reg;
            ALU_SLT: staged_arith_result = {31'd0, arith_signed_lt_reg};
            ALU_SLTU: staged_arith_result = {31'd0, arith_unsigned_lt_reg};
            default: staged_arith_result = 32'd0;
        endcase
    end

    logic        response_complete;

    // One-hot request flags make completion a parallel OR instead of a deep
    // priority chain; each result class also captures from its own condition.
    always_comb begin
        response_complete = pending_operation_reg &&
            ( (req_is_minmax_reg       && (minmax_state_reg == MINMAX_STAGE_OUTPUT_SELECT)) ||
              (req_is_mul_reg          && mul_ready) ||
              (req_is_div_reg          && div_ready) ||
              (req_is_staged_arith_reg && simple_stage_reg) ||
              (req_is_shift_reg        && shift_stage_valid_reg) ||
              (!(req_is_minmax_reg || req_is_mul_reg || req_is_div_reg ||
                 req_is_staged_arith_reg || req_is_shift_reg)) );
    end

    // Response registers are updated from one explicit completion condition so
    // the multiplier/divider ready signals only drive the capture enable rather
    // than a deep priority chain through every operation branch.
    always_ff @(posedge clk) begin
        if (rst) begin
            out_valid <= 1'b0;
        end else if (response_complete) begin
            out_valid <= 1'b1;
        end else if (launch_op) begin
            out_valid <= 1'b0;
        end
    end

    // Capture each result class directly into its own register so the long
    // arithmetic carry chain is not followed by a wide result-select mux.
    // These datapath payload registers are guarded by pending_operation_reg
    // and the response flags and intentionally stay off the reset fanout.
    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_add_reg)
            add_result_reg <= arith_sum;
    end

    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_staged_arith_reg && simple_stage_reg)
            staged_arith_result_reg <= staged_arith_result;
    end

    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_bitwise_reg)
            bitwise_result_reg <= bitwise_result;
    end

    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_shift_reg && shift_stage_valid_reg)
            shift_result_reg <= shift_fine_result;
    end

    always_ff @(posedge clk) begin
        if (pending_operation_reg &&
            ((req_is_mul_reg && mul_ready) || (req_is_div_reg && div_ready)))
            muldiv_result_reg <= muldiv_result;
    end

    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_minmax_reg &&
            (minmax_state_reg == MINMAX_STAGE_OUTPUT_SELECT))
            minmax_result_reg <= minmax_is_min_op_reg ? minmax_min_result_reg
                                                     : minmax_max_result_reg;
    end

    always_comb begin
        out_data = 32'd0;

        if (req_is_add_reg)
            out_data = add_result_reg;
        else if (req_is_staged_arith_reg)
            out_data = staged_arith_result_reg;
        else if (req_is_bitwise_reg)
            out_data = bitwise_result_reg;
        else if (req_is_shift_reg)
            out_data = shift_result_reg;
        else if (req_is_minmax_reg)
            out_data = minmax_result_reg;
        else if (req_is_mul_reg || req_is_div_reg)
            out_data = muldiv_result_reg;
    end

    // Datapath operand payload is qualified by pending_operation_reg and the
    // per-operation request flags, so it stays off the reset fanout.
    always_ff @(posedge clk) begin
        if (launch_op) begin
            arith_a_reg      <= a;
            arith_b_reg      <= b;
            arith_sub_reg    <= (alu_op != ALU_ADD);
            arith_b_sign_reg <= b[31];
        end
    end

    // Capture subtract/compare payloads in their own stage so the carry chain
    // is not followed by the result-select mux. Datapath payload registers are
    // intentionally not reset; pending_operation_reg and simple_stage_reg guard
    // them.
    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_staged_arith_reg && !simple_stage_reg) begin
            arith_sum_reg         <= arith_sum;
            arith_signed_lt_reg   <= arith_signed_lt;
            arith_unsigned_lt_reg <= arith_unsigned_lt;
        end
    end

    // First barrel-shifter stage: coarse shift.
    always_ff @(posedge clk) begin
        if (pending_operation_reg && req_is_shift_reg && !shift_stage_valid_reg) begin
            shift_stage_reg <= shift_coarse_result;
        end
    end

    // Per-operation stage-valid flags toggle once per pending request and are
    // cleared on launch so each result class has a local capture condition.
    always_ff @(posedge clk) begin
        if (rst) begin
            simple_stage_reg      <= 1'b0;
            shift_stage_valid_reg <= 1'b0;
        end else if (launch_op) begin
            simple_stage_reg      <= 1'b0;
            shift_stage_valid_reg <= 1'b0;
        end else begin
            if (pending_operation_reg && req_is_staged_arith_reg)
                simple_stage_reg <= !simple_stage_reg;
            if (pending_operation_reg && req_is_shift_reg)
                shift_stage_valid_reg <= !shift_stage_valid_reg;
        end
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            pending_operation_reg <= 1'b0;
        end else if (launch_op) begin
            pending_operation_reg <= 1'b1;
        end else if (response_complete) begin
            pending_operation_reg <= 1'b0;
        end
    end

    // Request registers and operation configuration.
    always_ff @(posedge clk) begin
        if (rst) begin
            req_a_reg             <= 32'd0;
            req_b_reg             <= 32'd0;
            req_op_reg            <= 5'd0;
            req_is_add_reg        <= 1'b0;
            req_is_staged_arith_reg <= 1'b0;
            req_is_bitwise_reg    <= 1'b0;
            req_is_shift_reg      <= 1'b0;
            req_is_minmax_reg     <= 1'b0;
            req_is_mul_reg        <= 1'b0;
            req_is_div_reg        <= 1'b0;
            div_is_signed         <= 1'b0;
            div_rem_sel           <= 1'b0;
            mul_op_type           <= 2'b00;
        end else if (launch_op) begin
            req_a_reg             <= a;
            req_b_reg             <= b;
            req_op_reg            <= alu_op;
            req_is_add_reg        <= launch_is_add_op;
            req_is_staged_arith_reg <= launch_is_staged_arith_op;
            req_is_bitwise_reg    <= launch_is_bitwise_op;
            req_is_shift_reg      <= launch_is_shift_op;
            req_is_minmax_reg     <= launch_is_minmax_op;
            req_is_mul_reg        <= launch_is_mul_op;
            req_is_div_reg        <= launch_is_div_op;
            case (alu_op)
                ALU_DIV: begin
                    div_is_signed <= 1'b1;
                    div_rem_sel   <= 1'b0;
                end
                ALU_DIVU: begin
                    div_is_signed <= 1'b0;
                    div_rem_sel   <= 1'b0;
                end
                ALU_REM: begin
                    div_is_signed <= 1'b1;
                    div_rem_sel   <= 1'b1;
                end
                ALU_REMU: begin
                    div_is_signed <= 1'b0;
                    div_rem_sel   <= 1'b1;
                end
                default: begin
                    div_is_signed <= 1'b0;
                    div_rem_sel   <= 1'b0;
                end
            endcase

            case (alu_op)
                ALU_MUL:    mul_op_type <= 2'b00;
                ALU_MULH:   mul_op_type <= 2'b01;
                ALU_MULHSU: mul_op_type <= 2'b10;
                ALU_MULHU:  mul_op_type <= 2'b11;
                default:    mul_op_type <= 2'b00;
            endcase
        end
    end

    // Min/max staging pipeline.
    always_ff @(posedge clk) begin
        if (rst) begin
            minmax_use_signed_compare_reg <= 1'b0;
            minmax_is_min_op_reg  <= 1'b0;
            minmax_state_reg      <= MINMAX_STAGE_IDLE;
        end else if (launch_op) begin
            minmax_state_reg <= launch_is_minmax_op ? MINMAX_STAGE_COMPARE_CAPTURE
                                                    : MINMAX_STAGE_IDLE;
        end else if (pending_operation_reg && req_is_minmax_reg) begin
            case (minmax_state_reg)
                MINMAX_STAGE_COMPARE_CAPTURE: begin
                    minmax_signed_lt_reg          <= minmax_signed_lt;
                    minmax_unsigned_lt_reg        <= minmax_unsigned_lt;
                    minmax_use_signed_compare_reg <= (req_op_reg == ALU_MIN) || (req_op_reg == ALU_MAX);
                    minmax_is_min_op_reg          <= (req_op_reg == ALU_MIN) || (req_op_reg == ALU_MINU);
                    minmax_state_reg              <= MINMAX_STAGE_COMPARE_SELECT;
                end
                MINMAX_STAGE_COMPARE_SELECT: begin
                    minmax_less_than_reg <= minmax_use_signed_compare_reg ?
                                           minmax_signed_lt_reg :
                                           minmax_unsigned_lt_reg;
                    minmax_state_reg <= MINMAX_STAGE_RESULT_CAPTURE;
                end
                MINMAX_STAGE_RESULT_CAPTURE: begin
                    minmax_min_result_reg <= minmax_less_than_reg ? req_a_reg : req_b_reg;
                    minmax_max_result_reg <= minmax_less_than_reg ? req_b_reg : req_a_reg;
                    minmax_state_reg      <= MINMAX_STAGE_OUTPUT_SELECT;
                end
                MINMAX_STAGE_OUTPUT_SELECT: begin
                    minmax_state_reg <= MINMAX_STAGE_IDLE;
                end
                default: begin
                    minmax_state_reg <= MINMAX_STAGE_IDLE;
                end
            endcase
        end
    end

endmodule
`default_nettype wire
