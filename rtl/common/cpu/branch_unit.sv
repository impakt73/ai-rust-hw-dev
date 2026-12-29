`default_nettype none
// Branch Decision Unit
// Evaluates branch conditions for RISC-V branch instructions
// All comparisons are performed directly on registered operands to break
// the timing path through the ALU.

module branch_unit (
    input wire logic        clk,
    input wire logic        rst,
    input wire logic        branch,
    input wire logic [2:0]  funct3,
    input wire logic [31:0] rs1_data,
    input wire logic [31:0] rs2_data,
    
    output logic        take_branch
);

    logic take_branch_next;
    logic [7:0] rs1_top_signed_key;
    logic [7:0] rs2_top_signed_key;
    logic [3:0] lt_u_chunk, eq_u_chunk;
    logic lt_s_top;
    logic lt_u_l1_lo, eq_u_l1_lo, lt_u_l1_hi, eq_u_l1_hi;
    logic lt_s_l1_hi;
    logic lt_u, eq_u, lt_s;

    // Compare in 8-bit chunks and combine pairwise so synthesis does not
    // build a full 32-bit ripple comparator on the branch-decision path.
    // Flipping the top sign bit maps signed ordering onto unsigned ordering.
    assign rs1_top_signed_key = {~rs1_data[31], rs1_data[30:24]};
    assign rs2_top_signed_key = {~rs2_data[31], rs2_data[30:24]};

    always_comb begin
        for (int i = 0; i < 4; i++) begin
            lt_u_chunk[i] = rs1_data[i*8 +: 8] < rs2_data[i*8 +: 8];
            eq_u_chunk[i] = rs1_data[i*8 +: 8] == rs2_data[i*8 +: 8];
        end
    end

    assign lt_s_top = rs1_top_signed_key < rs2_top_signed_key;

    assign lt_u_l1_lo = lt_u_chunk[1] | (eq_u_chunk[1] & lt_u_chunk[0]);
    assign eq_u_l1_lo = eq_u_chunk[1] & eq_u_chunk[0];
    assign lt_u_l1_hi = lt_u_chunk[3] | (eq_u_chunk[3] & lt_u_chunk[2]);
    assign eq_u_l1_hi = eq_u_chunk[3] & eq_u_chunk[2];
    assign lt_u = lt_u_l1_hi | (eq_u_l1_hi & lt_u_l1_lo);
    assign eq_u = eq_u_l1_hi & eq_u_l1_lo;

    // Signed ordering differs from unsigned only in the top byte; when the
    // top bytes are equal both operands share a sign, so the remaining bytes
    // compare identically to unsigned.
    assign lt_s_l1_hi = lt_s_top | (eq_u_chunk[3] & lt_u_chunk[2]);
    assign lt_s = lt_s_l1_hi | (eq_u_l1_hi & lt_u_l1_lo);

    // Branch decision logic
    // Note: All comparisons are done directly on registered operands (rs1_data, rs2_data)
    // during the CPU's S_EXECUTE state and then registered locally to break the
    // path into the following S_BRANCH stage.
    always_comb begin
        take_branch_next = 1'b0;
        if (branch) begin
            case (funct3)
                3'b000: take_branch_next = eq_u;    // BEQ
                3'b001: take_branch_next = ~eq_u;   // BNE
                3'b100: take_branch_next = lt_s;    // BLT (signed)
                3'b101: take_branch_next = ~lt_s;   // BGE (signed)
                3'b110: take_branch_next = lt_u;    // BLTU (unsigned)
                3'b111: take_branch_next = ~lt_u;   // BGEU (unsigned)
                default: take_branch_next = 1'b0;
            endcase
        end
    end

    always_ff @(posedge clk) begin
        if (rst)
            take_branch <= 1'b0;
        else
            take_branch <= take_branch_next;
    end

endmodule
`default_nettype wire
