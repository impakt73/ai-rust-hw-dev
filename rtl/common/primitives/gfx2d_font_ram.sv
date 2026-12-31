`default_nettype none
// GFX2D Font RAM
//
// 16 KiB font bitmap RAM (8-bit per pixel) with a local registered write port
// and a 2-cycle read pipeline backed by sync_dpram.
//
// The local write staging keeps MMIO decode from directly driving the fanout
// of the replicated font RAM write ports. Same-cycle read/write collisions are
// prevented by the GFX2D write-safety gating, so the backing sync_dpram marks
// them as don't-care to keep collision-emulation logic off the read path.
// Valid qualification is handled by the consumer (tile_index_pipe), so the
// read payload registers are intentionally not reset.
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

    // Write controls are staged locally so MMIO decode does not directly
    // drive the fanout of the replicated font RAM write ports.
    logic                      we_q;
    logic [ADDR_WIDTH-1:0]     waddr_q;
    logic [DATA_WIDTH-1:0]     wdata_q;

    always_ff @(posedge clk) begin
        if (rst) begin
            we_q <= 1'b0;
        end else begin
            we_q <= we;
            waddr_q <= waddr;
            wdata_q <= wdata;
        end
    end

    sync_dpram #(
        .DATA_WIDTH(DATA_WIDTH),
        .ADDR_WIDTH(ADDR_WIDTH),
        .NO_RW_CHECK(1'b1)
    ) u_ram (
        .wclk(clk),
        .rclk(clk),
        .we(we_q),
        .waddr(waddr_q),
        .wdata(wdata_q),
        .raddr(raddr),
        .rdata(rdata)
    );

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
