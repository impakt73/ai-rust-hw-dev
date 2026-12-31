`default_nettype none

// GFX2D Render Core
//
// Reusable render-side core extracted from gfx2d_peripheral. This module owns
// the tile/font/palette memories, the tile_lookup_pipe, and the line-renderer
// FSM/counters/frame-latched scroll state. It knows nothing about video timing,
// scanout scheduling, MMIO register addresses, or line-buffer ownership.
//
// Boundary contract:
//   - The wrapper (gfx2d_peripheral or a future framebuffer variant) decodes
//     MMIO accesses and drives the three write-only RAM write ports plus the
//     scroll values. It also owns all wrapper-specific registers/status.
//   - The wrapper/scheduler requests a line with line_req_* (ready/valid,
//     slot + line_y). A request is accepted even if line_slot_writable[slot]
//     is low; the core then waits in ST_WAIT_SLOT until that slot becomes
//     writable before issuing lookups or pixel writes.
//   - Rendered pixels leave through the line_wr_* interface with
//     line_wr_line_commit asserted on the final pixel of the line. The wrapper
//     connects this to its line-buffer writer or other line consumer.
//
// Frame-latched scroll: scroll_x/scroll_y are snapshotted when the line_y == 0
// request is accepted. Subsequent lines in the frame use the latched values,
// so mid-frame scroll writes take effect on the next frame. Callers must issue
// line 0 at each frame start before any non-zero line request; this also seeds
// the scroll latches after reset.

module gfx2d_core #(
    parameter int unsigned ACTIVE_WIDTH = 256,
    parameter int unsigned ACTIVE_HEIGHT = 224,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 32,
    parameter int unsigned TILE_ROWS = 32,
    parameter int unsigned NUM_SLOTS = 2
) (
    input  wire logic        clk,
    input  wire logic        rst,

    // Wrapper MMIO RAM write ports (synchronous to clk)
    input  wire logic [(((TILE_COLUMNS * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_COLUMNS * TILE_ROWS))-1:0]
        char_ram_waddr,
    input  wire logic [7:0] char_ram_wdata,
    input  wire logic       char_ram_we,

    input  wire logic [(8 + (((TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT)) +
        (((TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH)))))-1:0] font_ram_waddr,
    input  wire logic [7:0] font_ram_wdata,
    input  wire logic       font_ram_we,

    input  wire logic [7:0]  palette_ram_waddr,
    input  wire logic [23:0] palette_ram_wdata,
    input  wire logic        palette_ram_we,

    // Wrapper scroll registers (render-clock domain)
    input  wire logic [(((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 :
        $clog2(TILE_WIDTH * TILE_COLUMNS))-1:0] scroll_x,
    input  wire logic [(((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 :
        $clog2(TILE_HEIGHT * TILE_ROWS))-1:0] scroll_y,

    // Line request interface (ready/valid)
    input  wire logic                          line_req_valid,
    output logic                               line_req_ready,
    input  wire logic [((NUM_SLOTS <= 1) ? 1 : $clog2(NUM_SLOTS))-1:0] line_req_slot,
    input  wire logic [((ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT))-1:0] line_req_line_y,
    input  wire logic [NUM_SLOTS-1:0]          line_slot_writable,

    // Line render output interface
    output logic                               line_wr_valid,
    output logic [((NUM_SLOTS <= 1) ? 1 : $clog2(NUM_SLOTS))-1:0] line_wr_slot,
    output logic [((ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH))-1:0] line_wr_x,
    output logic [23:0]                        line_wr_rgb,
    output logic                               line_wr_line_commit,

    // Renderer idle status (render_clk domain)
    output logic                               renderer_idle
);

    // -------------------------------------------------------------------------
    // Parameters / constants / localparams
    // -------------------------------------------------------------------------
    localparam int unsigned ACTIVE_X_WIDTH =
        (ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH);
    localparam int unsigned ACTIVE_Y_WIDTH =
        (ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT);
    localparam int unsigned SLOT_WIDTH =
        (NUM_SLOTS <= 1) ? 1 : $clog2(NUM_SLOTS);
    localparam int unsigned CHARMAP_DEPTH = TILE_COLUMNS * TILE_ROWS;
    localparam int unsigned CHARMAP_ADDR_WIDTH =
        (CHARMAP_DEPTH <= 1) ? 1 : $clog2(CHARMAP_DEPTH);
    localparam int unsigned FONT_ADDR_WIDTH =
        8 + (((TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT)) +
        ((TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH)));
    localparam int unsigned PALETTE_ADDR_WIDTH = 8;
    localparam int unsigned SCROLL_X_WIDTH =
        ((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 : $clog2(TILE_WIDTH * TILE_COLUMNS);
    localparam int unsigned SCROLL_Y_WIDTH =
        ((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_HEIGHT * TILE_ROWS);

`ifndef SYNTHESIS
    initial begin
        if ((NUM_SLOTS == 0) || ((NUM_SLOTS & (NUM_SLOTS - 1)) != 0)) begin
            $fatal(1, "gfx2d_core requires NUM_SLOTS to be a non-zero power of two");
        end
    end
`endif

    // -------------------------------------------------------------------------
    // Line lookup / renderer state
    // -------------------------------------------------------------------------
    logic [CHARMAP_ADDR_WIDTH-1:0] char_mem_addr;
    logic [7:0] char_mem_rdata;
    logic [FONT_ADDR_WIDTH-1:0] font_mem_addr;
    logic [7:0] font_mem_rdata;
    logic [7:0] palette_mem_addr;
    logic [23:0] palette_mem_rdata;

    typedef enum logic [1:0] {
        ST_IDLE = 2'd0,
        ST_WAIT_SLOT = 2'd1,
        ST_RUN = 2'd2
    } renderer_state_t;

    renderer_state_t renderer_state;
    logic [SLOT_WIDTH-1:0] cur_slot;
    logic [ACTIVE_Y_WIDTH-1:0] cur_line_y;
    logic [SCROLL_X_WIDTH-1:0] frame_scroll_x;
    logic [SCROLL_Y_WIDTH-1:0] frame_scroll_y;
    logic send_active;
    logic [ACTIVE_X_WIDTH-1:0] req_x_counter;
    logic [ACTIVE_X_WIDTH-1:0] resp_x_counter;

    logic req_fire;
    logic lookup_req_valid;
    logic lookup_resp_valid;
    logic [23:0] lookup_resp_rgb;
    logic lookup_resp_sideband_unused;
    logic resp_write;

    // Renderer idle is the safe window for wrapper RAM writes: the line FSM
    // is idle and no lookup response is pending. The wrappers gate RAM write
    // enables with this status (plus scanout/busy state) to avoid same-address
    // read/write collisions in the dual-port tile/font/palette memories.
    assign renderer_idle = (renderer_state == ST_IDLE) && !lookup_resp_valid;

    // -------------------------------------------------------------------------
    // Renderer / line generation + tile_lookup_pipe
    // -------------------------------------------------------------------------
    // Lines are generated sequentially: x runs from 0 through ACTIVE_WIDTH-1
    // and each tile_lookup_pipe response is emitted on the line write
    // interface. The line is committed on the same cycle as the final pixel.
    //
    // line_req_ready is combinational from the renderer state (asserted only
    // while idle) because the requesting scheduler (the line buffer's
    // cdc_handshake destination interface in the display wrapper) requires a
    // same-cycle ready response.
    assign line_req_ready = (renderer_state == ST_IDLE);
    assign req_fire = line_req_valid && line_req_ready;

    assign lookup_req_valid = (renderer_state == ST_RUN) && send_active;

    tile_lookup_pipe #(
        .ACTIVE_WIDTH(ACTIVE_WIDTH),
        .ACTIVE_HEIGHT(ACTIVE_HEIGHT),
        .TILE_WIDTH(TILE_WIDTH),
        .TILE_HEIGHT(TILE_HEIGHT),
        .TILE_COLUMNS(TILE_COLUMNS),
        .TILE_ROWS(TILE_ROWS),
        .MEM_READ_LATENCY(2),
        .SIDEBAND_WIDTH(1)
    ) u_tile_lookup_pipe (
        .clk(clk),
        .rst(rst),
        .req_valid(lookup_req_valid),
        .req_x(req_x_counter),
        .req_y(cur_line_y),
        .req_scroll_x(frame_scroll_x),
        .req_scroll_y(frame_scroll_y),
        .req_sideband(1'b0),
        .char_mem_addr(char_mem_addr),
        .char_mem_rdata(char_mem_rdata),
        .font_mem_addr(font_mem_addr),
        .font_mem_rdata(font_mem_rdata),
        .palette_mem_addr(palette_mem_addr),
        .palette_mem_rdata(palette_mem_rdata),
        .resp_valid(lookup_resp_valid),
        .resp_rgb(lookup_resp_rgb),
        .resp_sideband(lookup_resp_sideband_unused)
    );

    assign resp_write = (renderer_state == ST_RUN) && lookup_resp_valid;
    assign line_wr_valid = resp_write;
    assign line_wr_slot = cur_slot;
    assign line_wr_x = resp_x_counter;
    assign line_wr_rgb = lookup_resp_rgb;
    assign line_wr_line_commit =
        resp_write && (resp_x_counter == ACTIVE_X_WIDTH'(ACTIVE_WIDTH - 1));

    always_ff @(posedge clk) begin
        if (rst) begin
            renderer_state <= ST_IDLE;
            send_active <= 1'b0;
            // cur_slot, cur_line_y, and counters are qualified by
            // renderer_state/send_active and written before use.
            // frame_scroll_x/y are latched on the line_y == 0 request, so
            // callers must begin each frame with line 0 (which also seeds the
            // scroll latches after reset); these payload registers therefore
            // intentionally are not reset.
        end else begin
            case (renderer_state)
                ST_IDLE: begin
                    if (req_fire) begin
                        cur_slot <= line_req_slot;
                        cur_line_y <= line_req_line_y;
                        if (line_req_line_y == '0) begin
                            frame_scroll_x <= scroll_x;
                            frame_scroll_y <= scroll_y;
                        end
                        if (line_slot_writable[line_req_slot]) begin
                            renderer_state <= ST_RUN;
                            send_active <= 1'b1;
                            req_x_counter <= '0;
                            resp_x_counter <= '0;
                        end else begin
                            renderer_state <= ST_WAIT_SLOT;
                        end
                    end
                end

                ST_WAIT_SLOT: begin
                    if (line_slot_writable[cur_slot]) begin
                        renderer_state <= ST_RUN;
                        send_active <= 1'b1;
                        req_x_counter <= '0;
                        resp_x_counter <= '0;
                    end
                end

                ST_RUN: begin
                    if (send_active) begin
                        if (req_x_counter == ACTIVE_X_WIDTH'(ACTIVE_WIDTH - 1)) begin
                            send_active <= 1'b0;
                        end else begin
                            req_x_counter <= req_x_counter + 1'b1;
                        end
                    end
                    if (resp_write) begin
                        if (resp_x_counter == ACTIVE_X_WIDTH'(ACTIVE_WIDTH - 1)) begin
                            renderer_state <= ST_IDLE;
                        end else begin
                            resp_x_counter <= resp_x_counter + 1'b1;
                        end
                    end
                end

                default: begin
                    renderer_state <= ST_IDLE;
                    send_active <= 1'b0;
                end
            endcase
        end
    end

    // -------------------------------------------------------------------------
    // Character map / font / palette memories
    // -------------------------------------------------------------------------
    sync_dpram #(
        .DATA_WIDTH(8),
        .ADDR_WIDTH(CHARMAP_ADDR_WIDTH)
    ) u_char_map_ram (
        .wclk(clk),
        .rclk(clk),
        .we(char_ram_we),
        .waddr(char_ram_waddr),
        .wdata(char_ram_wdata),
        .raddr(char_mem_addr),
        .rdata(char_mem_rdata)
    );

    sync_dpram #(
        .DATA_WIDTH(8),
        .ADDR_WIDTH(FONT_ADDR_WIDTH)
    ) u_font_ram (
        .wclk(clk),
        .rclk(clk),
        .we(font_ram_we),
        .waddr(font_ram_waddr),
        .wdata(font_ram_wdata),
        .raddr(font_mem_addr),
        .rdata(font_mem_rdata)
    );

    sync_dpram #(
        .DATA_WIDTH(24),
        .ADDR_WIDTH(PALETTE_ADDR_WIDTH)
    ) u_palette_ram (
        .wclk(clk),
        .rclk(clk),
        .we(palette_ram_we),
        .waddr(palette_ram_waddr),
        .wdata(palette_ram_wdata),
        .raddr(palette_mem_addr),
        .rdata(palette_mem_rdata)
    );

endmodule

`default_nettype wire
