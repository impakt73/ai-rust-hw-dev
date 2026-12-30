`default_nettype none
// GFX2D Font RAM
//
// 16 KiB font bitmap RAM (8-bit per pixel) with a local registered write port
// and a 3-cycle read pipeline.
//
// The storage array is written as portable behavioral synchronous RAM so
// synthesis flows infer block RAM without target-specific primitive
// instantiation:
//   - Yosys maps the 16384x8 array onto eight bit-sliced DP16KD blocks on
//     ECP5; other FPGA targets use their own inferred block RAM resources.
//   - Yosys' ECP5 BRAM library hardcodes REGMODE_A/B to NOREG, so the read
//     pipeline is kept explicitly in RTL rather than expecting the inferred
//     BRAM to absorb an output register.
//   - no_rw_check marks same-cycle read/write collisions as don't-care,
//     matching the previous direct-DP16KD behavior and preventing Yosys from
//     inserting transparency-emulation muxes into the read path.
//
// Read timing (3 cycles): raddr is sampled by the memory read register, then
// passes through two explicit pipeline registers to rdata. Valid qualification
// is handled by the consumer (tile_index_pipe), so the read payload registers
// are intentionally not reset.
module gfx2d_font_ram #(
    parameter int unsigned ADDR_WIDTH = 14,
    parameter int unsigned DATA_WIDTH = 8
) (
    input  wire logic                      clk,
    input  wire logic                      rst,
    input  wire logic                      we,
    input  wire logic [ADDR_WIDTH-1:0]     waddr,
    input  wire logic [DATA_WIDTH-1:0]     wdata,
    input  wire logic [ADDR_WIDTH-1:0]     raddr,
    output logic [DATA_WIDTH-1:0]          rdata
);

    localparam int unsigned DEPTH = 1 << ADDR_WIDTH;

    // Write controls are staged locally so MMIO decode does not directly
    // drive the fanout of the replicated font RAM write ports.
    logic                      we_q;
    logic [ADDR_WIDTH-1:0]     waddr_q;
    logic [DATA_WIDTH-1:0]     wdata_q;

    logic [DATA_WIDTH-1:0]     rd_pipe1;
    logic [DATA_WIDTH-1:0]     rd_pipe2;

    (* ram_style = "block", no_rw_check = 1 *)
    logic [DATA_WIDTH-1:0] mem [0:DEPTH-1];

    always_ff @(posedge clk) begin
        if (rst) begin
            we_q <= 1'b0;
        end else begin
            we_q <= we;
            waddr_q <= waddr;
            wdata_q <= wdata;
        end
    end

    always_ff @(posedge clk) begin
        if (we_q) begin
            mem[waddr_q] <= wdata_q;
        end
    end

    always_ff @(posedge clk) begin
        rd_pipe1 <= mem[raddr];
        rd_pipe2 <= rd_pipe1;
        rdata <= rd_pipe2;
    end

`ifndef SYNTHESIS
    initial begin
        if (ADDR_WIDTH == 0) begin
            $fatal(1, "gfx2d_font_ram: ADDR_WIDTH must be > 0");
        end
        if (DATA_WIDTH == 0) begin
            $fatal(1, "gfx2d_font_ram: DATA_WIDTH must be > 0");
        end
    end
`endif

endmodule

`default_nettype wire
