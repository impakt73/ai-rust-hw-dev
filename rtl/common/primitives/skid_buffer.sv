`default_nettype none
// Full skid buffer (2-entry)
// Breaks combinational paths by registering out_valid/out_data and in_ready.
//
// Parameters:
//   WIDTH - Data width in bits (default: 8, must be > 0)
//
// Interface:
//   clk       - System clock
//   rst     - Synchronous active-high reset
//   in_valid  - Input valid from upstream producer
//   in_data   - Input payload from upstream producer
//   in_ready  - Input ready back to upstream producer
//   out_valid - Output valid to downstream consumer
//   out_data  - Output payload to downstream consumer
//   out_ready - Output ready from downstream consumer
module skid_buffer #(
    parameter int WIDTH = 8
) (
    input wire logic             clk,
    input wire logic             rst,

    // Input side
    input wire logic             in_valid,
    input wire logic [WIDTH-1:0] in_data,
    output logic             in_ready,

    // Output side
    output logic             out_valid,
    output logic [WIDTH-1:0] out_data,
    input wire logic             out_ready
);

    logic [WIDTH-1:0] out_data_current;
    logic [WIDTH-1:0] out_data_next;
    logic             out_valid_current;
    logic             out_valid_next;

    logic [WIDTH-1:0] skid_data_current;
    logic [WIDTH-1:0] skid_data_next;
    logic             skid_valid_current;
    logic             skid_valid_next;

    logic             in_ready_current;
    logic             in_ready_next;

    logic             out_pop_current;
    logic             in_push_current;

    // Parameter validation (simulation only)
    initial begin
        if (WIDTH <= 0) begin
            $fatal(1, "skid_buffer: WIDTH must be > 0, got %0d", WIDTH);
        end
    end

    // The data-slot enables use out_ready directly rather than deriving them
    // through the valid next-state chain. This keeps the downstream-ready path
    // to the wide payload registers shallow.
    always_comb begin
        out_pop_current = out_valid_current && out_ready;
        in_push_current = in_valid && in_ready_current;

        // Output slot updates directly when the skid entry drains or when an
        // incoming beat replaces the current head (empty or simultaneous pop).
        out_data_next = out_data_current;
        if (out_pop_current && skid_valid_current) begin
            out_data_next = skid_data_current;
        end else if (in_push_current && (!out_valid_current || out_ready)) begin
            out_data_next = in_data;
        end

        skid_data_next = skid_data_current;
        if (in_push_current && out_valid_current && !out_ready) begin
            skid_data_next = in_data;
        end

        out_valid_next = (out_valid_current && (!out_ready || skid_valid_current))
                         || in_push_current;
        skid_valid_next = !out_ready
                          && (skid_valid_current || (out_valid_current && in_push_current));
        in_ready_next = !(out_valid_next && skid_valid_next);
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            out_valid_current <= 1'b0;
            skid_valid_current <= 1'b0;
            in_ready_current  <= 1'b1;
        end else begin
            out_data_current  <= out_data_next;
            out_valid_current <= out_valid_next;
            skid_data_current <= skid_data_next;
            skid_valid_current <= skid_valid_next;
            in_ready_current  <= in_ready_next;
        end
    end

    assign out_data  = out_data_current;
    assign out_valid = out_valid_current;
    assign in_ready  = in_ready_current;

endmodule
`default_nettype wire
