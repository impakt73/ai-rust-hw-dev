`default_nettype none

// GFX2D Render Core
//
// Reusable render-side core extracted from gfx2d_peripheral. This module owns
// the per-layer tile/font memories, the shared palette memory, the layer index
// lookup pipelines, the palette-index compositor, and the line-renderer
// FSM/counters/frame-latched configuration. It knows nothing about video
// timing, scanout scheduling, MMIO register addresses, or line-buffer
// ownership.
//
// Layers (NUM_LAYERS = 3 by default):
//   - Layer 0 (background): always opaque when enabled (palette index 0 is a
//     normal color).
//   - Layers 1..NUM_LAYERS-1 (foreground, UI): palette index 0 is transparent.
//   - Fixed priority is highest layer index wins (UI > Foreground > Background).
//   - If no enabled/highest layer selects a color, palette index 0 is used.
//
// Boundary contract:
//   - The wrapper (gfx2d_peripheral or framebuffer variant) decodes MMIO
//     accesses and drives the write-only RAM write ports, per-layer scroll
//     values, and layer-enable bits. It also owns all wrapper-specific
//     registers/status.
//   - The wrapper/scheduler requests a line with line_req_* (ready/valid,
//     slot + line_y). A request is accepted even if line_slot_writable[slot]
//     is low; the core then waits in ST_WAIT_SLOT until that slot becomes
//     writable before issuing lookups or pixel writes.
//   - Rendered pixels leave through the line_wr_* interface with
//     line_wr_line_commit asserted on the final pixel of the line. The wrapper
//     connects this to its line-buffer writer or other line consumer.
//
// Frame-latched configuration: per-layer scroll values and layer-enable bits
// are snapshotted when the line_y == 0 request is accepted. Subsequent lines in
// the frame use the latched values, so mid-frame writes take effect on the next
// frame. Callers must issue line 0 at each frame start before any non-zero line
// request; this also seeds the latches after reset.
//
// RAM write ordering: CPU write ports are staged in local registers before
// driving the high-fanout BRAM write cones. The staged control/data commit to
// the synchronous RAMs on the clock edge after the staging register captures
// them (roughly two clock edges from the CPU-visible request to committed RAM
// contents). The core blocks new line-request acceptance while a staged write
// is pending so a write accepted in a render-safe window always commits before
// another line can begin reading the memories.

module gfx2d_core #(
    parameter int unsigned ACTIVE_WIDTH = 256,
    parameter int unsigned ACTIVE_HEIGHT = 224,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 32,
    parameter int unsigned TILE_ROWS = 32,
    parameter int unsigned NUM_SLOTS = 2,
    parameter int unsigned NUM_LAYERS = 3
) (
    input  wire logic        clk,
    input  wire logic        rst,

    // Wrapper MMIO RAM write ports (synchronous to clk)
    input  wire logic [((NUM_LAYERS <= 1) ? 1 : $clog2(NUM_LAYERS))-1:0] char_ram_wlayer,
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

    // Wrapper per-layer configuration (render-clock domain)
    input  wire logic [NUM_LAYERS*(((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 :
        $clog2(TILE_WIDTH * TILE_COLUMNS))-1:0] scroll_x,
    input  wire logic [NUM_LAYERS*(((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 :
        $clog2(TILE_HEIGHT * TILE_ROWS))-1:0] scroll_y,
    input  wire logic [NUM_LAYERS-1:0] layer_enable,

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
    localparam int unsigned LAYER_SEL_WIDTH = (NUM_LAYERS <= 1) ? 1 : $clog2(NUM_LAYERS);

`ifndef SYNTHESIS
    initial begin
        if ((NUM_SLOTS == 0) || ((NUM_SLOTS & (NUM_SLOTS - 1)) != 0)) begin
            $fatal(1, "gfx2d_core requires NUM_SLOTS to be a non-zero power of two");
        end
        if (NUM_LAYERS == 0) begin
            $fatal(1, "gfx2d_core requires NUM_LAYERS >= 1");
        end
    end
`endif

    // -------------------------------------------------------------------------
    // Line lookup / renderer state
    // -------------------------------------------------------------------------
    logic [CHARMAP_ADDR_WIDTH-1:0] char_mem_addr [NUM_LAYERS];
    logic [7:0] char_mem_rdata [NUM_LAYERS];
    logic [FONT_ADDR_WIDTH-1:0] font_mem_addr [NUM_LAYERS];
    logic [7:0] font_mem_rdata [NUM_LAYERS];
    logic [7:0] lane_resp_index [NUM_LAYERS];
    logic [NUM_LAYERS-1:0] lane_resp_valid;
    logic selected_overlay;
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
    logic [SCROLL_X_WIDTH-1:0] frame_scroll_x [NUM_LAYERS];
    logic [SCROLL_Y_WIDTH-1:0] frame_scroll_y [NUM_LAYERS];
    logic [NUM_LAYERS-1:0] frame_layer_enable;
    logic send_active;
    logic [ACTIVE_X_WIDTH-1:0] req_x_counter;
    logic [ACTIVE_X_WIDTH-1:0] resp_x_counter;

    logic req_fire;
    logic lookup_req_valid;
    logic lookup_any_resp_valid;
    logic [7:0] selected_palette_index;
    logic comp_valid;
    logic [7:0] comp_index;
    logic palette_meta_valid;
    logic palette_valid;
    logic resp_write;

    // Registered RAM write staging controls. Declared here because the
    // renderer idle/line-request qualification depends on pending writes.
    logic char_ram_we_q;
    logic palette_ram_we_q;
    logic font_ram_we_q;
    logic ram_write_pending;

    assign ram_write_pending = char_ram_we_q | palette_ram_we_q | font_ram_we_q;
    assign renderer_idle =
        (renderer_state == ST_IDLE) &&
        !ram_write_pending &&
        !lookup_any_resp_valid &&
        !comp_valid &&
        !palette_meta_valid &&
        !palette_valid;

    // -------------------------------------------------------------------------
    // Renderer / line generation + per-layer index pipelines + compositor
    // -------------------------------------------------------------------------
    // Lines are generated sequentially: x runs from 0 through ACTIVE_WIDTH-1
    // and each final composited palette/RGB response is emitted on the line
    // write interface. The line is committed on the same cycle as the final
    // pixel.
    //
    // line_req_ready is combinational from the renderer state (asserted only
    // while idle with no staged RAM write pending) because the requesting
    // scheduler (the line buffer's cdc_handshake destination interface in the
    // display wrapper) requires a same-cycle ready response. Blocking a new
    // line while a staged write commits guarantees the write lands while the
    // renderer is parked rather than colliding with the first lookup reads.
    assign line_req_ready = (renderer_state == ST_IDLE) && !ram_write_pending;
    assign req_fire = line_req_valid && line_req_ready;

    assign lookup_req_valid = (renderer_state == ST_RUN) && send_active;

    generate
        for (genvar layer = 0; layer < NUM_LAYERS; layer++) begin : gen_layers
            logic [SCROLL_X_WIDTH-1:0] lane_scroll_x;
            logic [SCROLL_Y_WIDTH-1:0] lane_scroll_y;
            logic lookup_resp_sideband_unused;

            assign lane_scroll_x = frame_scroll_x[layer];
            assign lane_scroll_y = frame_scroll_y[layer];

            tile_index_pipe #(
                .ACTIVE_WIDTH(ACTIVE_WIDTH),
                .ACTIVE_HEIGHT(ACTIVE_HEIGHT),
                .TILE_WIDTH(TILE_WIDTH),
                .TILE_HEIGHT(TILE_HEIGHT),
                .TILE_COLUMNS(TILE_COLUMNS),
                .TILE_ROWS(TILE_ROWS),
                .MEM_READ_LATENCY(2),
                .SIDEBAND_WIDTH(1)
            ) u_tile_index_pipe (
                .clk(clk),
                .rst(rst),
                .req_valid(lookup_req_valid),
                .req_x(req_x_counter),
                .req_y(cur_line_y),
                .req_scroll_x(lane_scroll_x),
                .req_scroll_y(lane_scroll_y),
                .req_sideband(1'b0),
                .char_mem_addr(char_mem_addr[layer]),
                .char_mem_rdata(char_mem_rdata[layer]),
                .font_mem_addr(font_mem_addr[layer]),
                .font_mem_rdata(font_mem_rdata[layer]),
                .resp_valid(lane_resp_valid[layer]),
                .resp_index(lane_resp_index[layer]),
                .resp_sideband(lookup_resp_sideband_unused)
            );
        end
    endgenerate

    // All lanes share the same request/valid pipeline depth, so lane 0
    // qualifies the shared lookup response for every layer.
    assign lookup_any_resp_valid = lane_resp_valid[0];

    // Fixed-priority compositor over 8-bit palette indices. Highest layer
    // index wins; layers above background treat index 0 as transparent.
    // Background (layer 0) is opaque when enabled. If no overlay selects a
    // color, the enabled background wins; otherwise palette index 0 is used as
    // the defined fallback.
    always_comb begin
        selected_palette_index = 8'h00;
        selected_overlay = 1'b0;
        for (int layer = 1; layer < NUM_LAYERS; layer++) begin
            if (frame_layer_enable[layer] && (lane_resp_index[layer] != 8'h00)) begin
                selected_overlay = 1'b1;
                selected_palette_index = lane_resp_index[layer];
            end
        end
        if (!selected_overlay && frame_layer_enable[0]) begin
            selected_palette_index = lane_resp_index[0];
        end
    end

    // Compositor register stage before the shared palette RAM address.
    always_ff @(posedge clk) begin
        if (rst) begin
            comp_valid <= 1'b0;
            palette_meta_valid <= 1'b0;
            palette_valid <= 1'b0;
        end else begin
            comp_valid <= lookup_any_resp_valid;
            comp_index <= selected_palette_index;
            palette_meta_valid <= comp_valid;
            palette_valid <= palette_meta_valid;
        end
    end

    assign palette_mem_addr = comp_index;

    // The palette RAM read output is already registered (two-cycle read
    // latency), so it directly forms the final composited RGB stream.
    assign resp_write = (renderer_state == ST_RUN) && palette_valid;
    assign line_wr_valid = resp_write;
    assign line_wr_slot = cur_slot;
    assign line_wr_x = resp_x_counter;
    assign line_wr_rgb = palette_mem_rdata;
    assign line_wr_line_commit =
        resp_write && (resp_x_counter == ACTIVE_X_WIDTH'(ACTIVE_WIDTH - 1));

    always_ff @(posedge clk) begin
        if (rst) begin
            renderer_state <= ST_IDLE;
            send_active <= 1'b0;
            // cur_slot, cur_line_y, and counters are qualified by
            // renderer_state/send_active and written before use.
            // frame_scroll_x/y and frame_layer_enable are latched on the
            // line_y == 0 request, so callers must begin each frame with line 0
            // (which also seeds the latches after reset); these payload
            // registers therefore intentionally are not reset.
        end else begin
            case (renderer_state)
                ST_IDLE: begin
                    if (req_fire) begin
                        cur_slot <= line_req_slot;
                        cur_line_y <= line_req_line_y;
                        if (line_req_line_y == '0) begin
                            for (int layer = 0; layer < NUM_LAYERS; layer++) begin
                                frame_scroll_x[layer] <=
                                    scroll_x[layer*SCROLL_X_WIDTH +: SCROLL_X_WIDTH];
                                frame_scroll_y[layer] <=
                                    scroll_y[layer*SCROLL_Y_WIDTH +: SCROLL_Y_WIDTH];
                            end
                            frame_layer_enable <= layer_enable;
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
    // Registered RAM write staging (keeps MMIO decode off the BRAM write cone)
    // -------------------------------------------------------------------------
    logic [LAYER_SEL_WIDTH-1:0] char_ram_wlayer_q;
    logic [CHARMAP_ADDR_WIDTH-1:0] char_ram_waddr_q;
    logic [7:0] char_ram_wdata_q;
    logic [PALETTE_ADDR_WIDTH-1:0] palette_ram_waddr_q;
    logic [23:0] palette_ram_wdata_q;

    always_ff @(posedge clk) begin
        if (rst) begin
            char_ram_we_q <= 1'b0;
            palette_ram_we_q <= 1'b0;
            font_ram_we_q <= 1'b0;
        end else begin
            char_ram_we_q <= char_ram_we;
            char_ram_wlayer_q <= char_ram_wlayer;
            char_ram_waddr_q <= char_ram_waddr;
            char_ram_wdata_q <= char_ram_wdata;
            palette_ram_we_q <= palette_ram_we;
            palette_ram_waddr_q <= palette_ram_waddr;
            palette_ram_wdata_q <= palette_ram_wdata;
            // Font RAM stages its write port internally; mirror the staging
            // flag here so the renderer cannot accept a new line before the
            // font write commits.
            font_ram_we_q <= font_ram_we;
        end
    end

    // -------------------------------------------------------------------------
    // Per-layer character map / replicated font / shared palette memories
    // -------------------------------------------------------------------------
    generate
        for (genvar layer = 0; layer < NUM_LAYERS; layer++) begin : gen_memories
            logic layer_char_ram_we;
            assign layer_char_ram_we =
                char_ram_we_q && (char_ram_wlayer_q == LAYER_SEL_WIDTH'(layer));

            // All write ports are gated behind the renderer-idle safe window,
            // so no active read can collide with a write.
            sync_dpram #(
                .DATA_WIDTH(8),
                .ADDR_WIDTH(CHARMAP_ADDR_WIDTH),
                .NO_RW_CHECK(1'b1)
            ) u_char_map_ram (
                .wclk(clk),
                .rclk(clk),
                .wrst(rst),
                .we(layer_char_ram_we),
                .waddr(char_ram_waddr_q),
                .wdata(char_ram_wdata_q),
                .raddr(char_mem_addr[layer]),
                .rdata(char_mem_rdata[layer])
            );

            // Font writes are broadcast to every physical copy so each layer
            // can read one glyph byte per cycle through its own lookup lane.
            // Each copy locally registers its write inputs to keep MMIO decode
            // fanout off the replicated BRAM write cones.
            sync_dpram #(
                .DATA_WIDTH(8),
                .ADDR_WIDTH(FONT_ADDR_WIDTH),
                .NO_RW_CHECK(1'b1),
                .REGISTER_WRITE_INPUTS(1'b1)
            ) u_font_ram (
                .wclk(clk),
                .rclk(clk),
                .wrst(rst),
                .we(font_ram_we),
                .waddr(font_ram_waddr),
                .wdata(font_ram_wdata),
                .raddr(font_mem_addr[layer]),
                .rdata(font_mem_rdata[layer])
            );
        end
    endgenerate

    // Palette writes use the same renderer-idle gating as the tile/font RAMs.
    sync_dpram #(
        .DATA_WIDTH(24),
        .ADDR_WIDTH(PALETTE_ADDR_WIDTH),
        .NO_RW_CHECK(1'b1)
    ) u_palette_ram (
        .wclk(clk),
        .rclk(clk),
        .wrst(rst),
        .we(palette_ram_we_q),
        .waddr(palette_ram_waddr_q),
        .wdata(palette_ram_wdata_q),
        .raddr(palette_mem_addr),
        .rdata(palette_mem_rdata)
    );

endmodule

`default_nettype wire
