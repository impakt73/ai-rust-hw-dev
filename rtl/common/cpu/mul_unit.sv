`default_nettype none
// Multiplication Unit Module
// Hardware-synthesizable multiplication using Shift-and-Add Algorithm
// Parameterizable width for all RISC-V M-extension multiply operations
// Supports: MUL, MULH, MULHSU, MULHU

module mul_unit #(
    parameter WIDTH = 32  // Bit width of operands (default 32-bit for RV32IM integer ops)
) (
    input wire logic        clk,
    input wire logic        rst,
    
    // Control interface
    input wire logic        start,        // Start multiplication (pulse)
    input wire logic [1:0]  op_type,      // 00=MUL, 01=MULH, 10=MULHSU, 11=MULHU
    
    // Data interface
    input wire logic [WIDTH-1:0] multiplicand,  // First operand (rs1)
    input wire logic [WIDTH-1:0] multiplier,    // Second operand (rs2)
    output logic [WIDTH-1:0] result,        // Lower 32-bits for MUL, upper 32-bits for MULH*
    output logic             ready          // Result valid
);

    // ============================================================
    // State Machine Definition
    // ============================================================
    typedef enum logic [2:0] {
        MUL_IDLE   = 3'b000,  // Waiting for start
        MUL_INIT   = 3'b001,  // Initialize registers and handle signs
        MUL_ITER   = 3'b010,  // Perform WIDTH iterations (shift-and-add)
        MUL_OUTPUT = 3'b100,  // Select product half and negation carry
        MUL_NEGATE = 3'b101,  // Register sign-corrected result
        MUL_DONE   = 3'b011   // Result ready
    } mul_state_t;
    
    mul_state_t state, next_state;
    
    // ============================================================
    // Internal Registers
    // ============================================================
    
    // Multiplication working registers
    // product[2*WIDTH-1:WIDTH] = partial product (accumulator)
    // product[WIDTH-1:0] = multiplier (shifted right each iteration)
    logic [2*WIDTH-1:0] product;              // Combined accumulator and multiplier
    logic [WIDTH-1:0]   mcand;                // Multiplicand (constant during iteration)
    logic [$clog2(WIDTH)-1:0] iter_count;     // Iteration counter (0 to WIDTH-1)
    
    // Sign tracking for result correction
    logic        result_negative;   // Final result should be negated
    logic [1:0]  op_type_reg;       // Registered operation type
    
    // Intermediate values (combinational)
    logic [WIDTH-1:0] abs_multiplicand;
    logic [WIDTH-1:0] abs_multiplier;
    logic [WIDTH-1:0] result_reg;
    logic [WIDTH-1:0] product_low;
    logic [WIDTH-1:0] product_high;
    logic [WIDTH-1:0] sel_product_reg;
    logic             neg_carry_reg;
    
    // For shift-and-add: add multiplicand to upper half if LSB of lower half is 1
    logic [WIDTH:0] add_result;  // WIDTH+1 bits to capture carry
    
    // ============================================================
    // State Register
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst)
            state <= MUL_IDLE;
        else
            state <= next_state;
    end
    
    // ============================================================
    // Next State Logic
    // ============================================================
    always_comb begin
        next_state = state;
        
        case (state)
            MUL_IDLE: begin
                if (start)
                    next_state = MUL_INIT;
            end
            
            MUL_INIT: begin
                next_state = MUL_ITER;
            end
            
            MUL_ITER: begin
                /* verilator lint_off WIDTHEXPAND */
                if (iter_count == (WIDTH-1))  // After WIDTH iterations (0 to WIDTH-1)
                /* verilator lint_on WIDTHEXPAND */
                    next_state = MUL_OUTPUT;
                else
                    next_state = MUL_ITER;
            end

            MUL_OUTPUT: begin
                next_state = MUL_NEGATE;
            end

            MUL_NEGATE: begin
                next_state = MUL_DONE;
            end

            MUL_DONE: begin
                // Return to IDLE unconditionally
                next_state = MUL_IDLE;
            end
            
            default: next_state = MUL_IDLE;
        endcase
    end
    
    // ============================================================
    // Combinational logic for absolute value conversion
    // ============================================================
    always_comb begin
        // Default: pass through unchanged (for unsigned operations)
        abs_multiplicand = multiplicand;
        abs_multiplier = multiplier;
        
        // Compute absolute values when in INIT state for signed operations
        if (state == MUL_INIT) begin
            // Handle multiplicand (rs1) - signed for MUL, MULH, MULHSU
            // op_type: 00=MUL, 01=MULH, 10=MULHSU, 11=MULHU
            if ((op_type == 2'b00) || (op_type == 2'b01) || (op_type == 2'b10)) begin
                abs_multiplicand = multiplicand[WIDTH-1] ? (~multiplicand + 1'b1) : multiplicand;
            end
            
            // Handle multiplier (rs2) - signed for MUL, MULH only (NOT for MULHSU)
            if ((op_type == 2'b00) || (op_type == 2'b01)) begin
                abs_multiplier = multiplier[WIDTH-1] ? (~multiplier + 1'b1) : multiplier;
            end
        end
        
        // Compute add result: upper half of product + multiplicand (with carry)
        add_result = {1'b0, product[2*WIDTH-1:WIDTH]} + {1'b0, mcand};
    end
    
    // ============================================================
    // Datapath Registers
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst) begin
            product <= '0;
            mcand <= '0;
            iter_count <= '0;
            result_negative <= 1'b0;
            op_type_reg <= '0;
        end else begin
            case (state)
                MUL_INIT: begin
                    // Register the operation type for later use
                    op_type_reg <= op_type;
                    
                    // Determine if final result needs to be negated
                    // op_type: 00=MUL, 01=MULH, 10=MULHSU, 11=MULHU
                    if ((op_type == 2'b00) || (op_type == 2'b01)) begin  // MUL or MULH
                        result_negative <= multiplicand[WIDTH-1] ^ multiplier[WIDTH-1];
                    end else if (op_type == 2'b10) begin  // MULHSU
                        result_negative <= multiplicand[WIDTH-1];
                    end else begin  // MULHU
                        result_negative <= 1'b0;
                    end
                    
                    // Initialize: product = {0, abs_multiplier}
                    // Upper half is accumulator (starts at 0), lower half is multiplier
                    product <= {{WIDTH{1'b0}}, abs_multiplier};
                    mcand <= abs_multiplicand;
                    iter_count <= '0;
                end
                
                MUL_ITER: begin
                    // Shift-and-Add Algorithm:
                    // 1. If LSB of product (multiplier bit) is 1, add multiplicand to upper half
                    // 2. Shift entire product right by 1 (carrying any add result)
                    
                    if (product[0]) begin
                        // Add multiplicand to upper half, then shift right
                        // add_result[WIDTH] is the carry bit, which becomes the new MSB
                        product <= {add_result[WIDTH:0], product[WIDTH-1:1]};
                    end else begin
                        // Just shift right (no add needed)
                        product <= {1'b0, product[2*WIDTH-1:1]};
                    end
                    
                    iter_count <= iter_count + 1'b1;
                end
                
                MUL_OUTPUT: begin
                    // Stage the selected product half and the negation carry
                    // before the wide sign-correction incrementer.
                    sel_product_reg <= (op_type_reg == 2'b00) ? product_low
                                                              : product_high;
                    neg_carry_reg   <= (op_type_reg == 2'b00) ? 1'b1
                                                              : ~(|product_low);
                end

                MUL_NEGATE: begin
                    // Register the sign-corrected result before asserting ready
                    // so the wide negation carry chain is not in the downstream
                    // ALU capture cycle.
                    if (result_negative)
                        result_reg <= ~sel_product_reg + {{(WIDTH-1){1'b0}}, neg_carry_reg};
                    else
                        result_reg <= sel_product_reg;
                end

                default: begin
                    // Hold values in other states
                end
            endcase
        end
    end

    // ============================================================
    // Product Half Selection
    // ============================================================
    assign product_low  = product[WIDTH-1:0];
    assign product_high = product[2*WIDTH-1:WIDTH];

    // ============================================================
    // Output Logic (Combinational)
    // ============================================================
    assign ready  = (state == MUL_DONE);
    assign result = (state == MUL_DONE) ? result_reg : '0;

endmodule

`default_nettype wire
