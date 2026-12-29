`default_nettype none
// Division Unit Module
// Hardware-synthesizable division using Non-Restoring Algorithm
// Parameterizable width for signed and unsigned division and remainder

module div_unit #(
    parameter int WIDTH = 32  // Bit width of operands (default 32-bit for RV32IM integer ops)
) (
    input wire logic        clk,
    input wire logic        rst,
    
    // Control interface
    input wire logic        start,        // Start division (pulse)
    input wire logic        is_signed,    // 1=signed (DIV/REM), 0=unsigned (DIVU/REMU)
    input wire logic        rem_sel,      // 1=remainder, 0=quotient
    
    // Data interface
    input wire logic [WIDTH-1:0] dividend,     // Dividend (A)
    input wire logic [WIDTH-1:0] divisor,      // Divisor (B)
    output logic [WIDTH-1:0] result,       // Quotient or Remainder
    output logic             ready         // Result valid
);

    // ============================================================
    // State Machine Definition
    // ============================================================
    typedef enum logic [2:0] {
        DIV_IDLE     = 3'b000,  // Waiting for start
        DIV_INIT     = 3'b001,  // Initialize registers
        DIV_ITER     = 3'b010,  // Perform WIDTH iterations
        DIV_CORRECT  = 3'b011,  // Final correction if needed
        DIV_OUTPUT   = 3'b101,  // Stage sign-corrected result before asserting ready
        DIV_DONE     = 3'b100   // Result ready
    } div_state_t;
    
    div_state_t state, next_state;
    
    // ============================================================
    // Internal Registers
    // ============================================================
    
    // Division working registers
    logic [2*WIDTH-1:0] P;                   // Partial remainder (2*WIDTH-bit)
    logic [2*WIDTH-1:0] D;                   // Divisor aligned (2*WIDTH-bit)
    logic [WIDTH-1:0]   Q;                   // Quotient accumulator
    logic [$clog2(WIDTH)-1:0] iter_count;    // Iteration counter (0 to WIDTH-1), scales with WIDTH
    
    // Sign tracking
    logic        dividend_neg;
    logic        divisor_neg;
    
    // Special case flags
    logic        div_by_zero;
    logic        overflow;
    logic        div_by_zero_next;
    logic        overflow_next;

    assign div_by_zero_next = (divisor == {WIDTH{1'b0}});
    assign overflow_next = is_signed &&
                           (dividend == {1'b1, {(WIDTH-1){1'b0}}}) &&
                           (divisor == {WIDTH{1'b1}});
    
    // Intermediate values (combinational)
    logic [WIDTH-1:0] abs_dividend;
    logic [WIDTH-1:0] abs_divisor;
    logic [WIDTH-1:0] final_quotient;
    logic [WIDTH-1:0] final_remainder;
    logic [WIDTH-1:0] result_reg;
    
    // Temporary variables for division iteration
    logic [2*WIDTH-1:0] P_shifted;
    logic [2*WIDTH-1:0] P_add;      // P + D (for non-restoring when P is negative)
    logic [2*WIDTH-1:0] P_sub;      // P - D (for non-restoring when P is non-negative)
    
    // ============================================================
    // State Register
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst)
            state <= DIV_IDLE;
        else
            state <= next_state;
    end
    
    // ============================================================
    // Next State Logic
    // ============================================================
    always_comb begin
        next_state = state;
        
        case (state)
            DIV_IDLE: begin
                if (start)
                    next_state = DIV_INIT;
            end
            
            DIV_INIT: begin
                if (div_by_zero_next || overflow_next)
                    next_state = DIV_OUTPUT;  // Skip iterations for edge cases
                else
                    next_state = DIV_ITER;
            end
            
            DIV_ITER: begin
                /* verilator lint_off WIDTHEXPAND */
                if (iter_count == (WIDTH-1))  // After WIDTH iterations (0 to WIDTH-1)
                /* verilator lint_on WIDTHEXPAND */
                    next_state = DIV_CORRECT;  // Need correction for non-restoring
                else
                    next_state = DIV_ITER;
            end
            
            DIV_CORRECT: begin
                // Final correction step for non-restoring division
                next_state = DIV_OUTPUT;
            end

            DIV_OUTPUT: begin
                next_state = DIV_DONE;
            end

            DIV_DONE: begin
                // Return to IDLE unconditionally to avoid deadlock
                // (start pulse should be only 1 cycle from top-level FSM)
                next_state = DIV_IDLE;
            end
            
            default: next_state = DIV_IDLE;
        endcase
    end
    
    // ============================================================
    // Combinational logic for absolute value conversion
    // ============================================================
    always_comb begin
        // Default values
        abs_dividend = dividend;
        abs_divisor = divisor;
        
        // Compute absolute values in INIT state for signed operations
        if (state == DIV_INIT && is_signed) begin
            abs_dividend = dividend[WIDTH-1] ? (~dividend + 1'b1) : dividend;
            abs_divisor  = divisor[WIDTH-1]  ? (~divisor  + 1'b1) : divisor;
        end
        
        // Compute shifted, add, and subtract values for non-restoring division
        P_shifted = P << 1;
        P_sub = P_shifted - D;  // Subtract divisor from shifted P
        P_add = P_shifted + D;  // Add divisor to shifted P
    end
    
    // ============================================================
    // Datapath Registers
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst) begin
            P <= '0;
            D <= '0;
            Q <= '0;
            iter_count <= '0;
            dividend_neg <= 1'b0;
            divisor_neg <= 1'b0;
            div_by_zero <= 1'b0;
            overflow <= 1'b0;
        end else begin
            case (state)
                DIV_INIT: begin
                    // Check for special cases
                    div_by_zero <= div_by_zero_next;
                    // Overflow only for signed: most negative / -1
                    overflow <= overflow_next;
                    
                    // Handle sign tracking for signed division
                    if (is_signed) begin
                        dividend_neg <= dividend[WIDTH-1];
                        divisor_neg <= divisor[WIDTH-1];
                    end else begin
                        dividend_neg <= 1'b0;
                        divisor_neg <= 1'b0;
                    end

                    // Always capture the initialized operands. For divide-by-zero
                    // and overflow cases the output logic returns the
                    // architectural result regardless of P/D/Q contents, and
                    // removing the divisor-nonzero mux keeps the wide zero-detect
                    // tree off the P/D/Q clock-enable path.
                    P <= {{WIDTH{1'b0}}, abs_dividend};  // {remainder, dividend}
                    D <= {abs_divisor, {WIDTH{1'b0}}};   // Divisor in upper WIDTH bits
                    Q <= '0;
                    iter_count <= '0;
                end
                
                DIV_ITER: begin
                    // Non-restoring division iteration
                    // Decision based on current partial remainder sign:
                    // - If P >= 0: shift and subtract divisor
                    // - If P < 0: shift and add divisor
                    // Quotient bit is determined by the result's sign (1 if non-negative, 0 if negative)
                    
                    if (!P[2*WIDTH-1]) begin
                        // Partial remainder is non-negative: shift left and subtract divisor
                        P <= P_sub;
                        Q <= {Q[WIDTH-2:0], !P_sub[2*WIDTH-1] ? 1'b1 : 1'b0};
                    end else begin
                        // Partial remainder is negative: shift left and add divisor
                        P <= P_add;
                        Q <= {Q[WIDTH-2:0], !P_add[2*WIDTH-1] ? 1'b1 : 1'b0};
                    end
                    
                    iter_count <= iter_count + 1'b1;
                end
                
                DIV_CORRECT: begin
                    // Final correction for non-restoring division
                    // If the final remainder is negative, add divisor to make it positive
                    if (P[2*WIDTH-1]) begin
                        P <= P + D;
                    end
                    // Quotient is already correct from iteration loop
                end

                DIV_OUTPUT: begin
                    // Register the sign-corrected result before exposing ready so
                    // the output mux/negation carry chain is not in the capture
                    // cycle of the downstream ALU result register.
                    if (div_by_zero) begin
                        if (rem_sel)
                            result_reg <= dividend;
                        else
                            result_reg <= '1;
                    end else if (overflow) begin
                        if (rem_sel)
                            result_reg <= '0;
                        else
                            result_reg <= (1'b1 << (WIDTH-1));
                    end else if (rem_sel) begin
                        result_reg <= final_remainder;
                    end else begin
                        result_reg <= final_quotient;
                    end
                end

                default: begin
                    // Hold values in other states
                end
            endcase
        end
    end
    
    // ============================================================
    // Sign Correction (Combinational)
    // ============================================================
    always_comb begin
        // Apply signs to quotient and remainder based on RISC-V specification
        if (is_signed && !div_by_zero && !overflow) begin
            // Quotient sign: sign(dividend) XOR sign(divisor)
            if (dividend_neg ^ divisor_neg)
                final_quotient = ~Q + 1'b1;  // Two's complement negation
            else
                final_quotient = Q;
            
            // Remainder sign: same as dividend
            if (dividend_neg)
                final_remainder = ~P[2*WIDTH-1:WIDTH] + 1'b1;  // Two's complement negation
            else
                final_remainder = P[2*WIDTH-1:WIDTH];
        end else begin
            // Unsigned or edge cases: use values as-is
            final_quotient = Q;
            final_remainder = P[2*WIDTH-1:WIDTH];
        end
    end
    
    // ============================================================
    // Output Logic (Combinational)
    // ============================================================
    assign ready = (state == DIV_DONE);

    always_comb begin
        result = '0;

        if (state == DIV_DONE) begin
            if (div_by_zero) begin
                // RISC-V spec: division by zero
                if (rem_sel)
                    result = dividend;  // REM/REMU: return dividend unchanged
                else
                    result = '1;  // DIV/DIVU: return all 1's
            end else if (overflow) begin
                // RISC-V spec: most negative / -1 overflow
                if (rem_sel)
                    result = '0;  // REM: return 0
                else
                    result = (1'b1 << (WIDTH-1));  // DIV: return most negative number
            end else begin
                result = result_reg;
            end
        end
    end

endmodule
`default_nettype wire
