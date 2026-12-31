`default_nettype none

// GFX2D Peripheral
//
// Display-side wrapper around gfx2d_core. It provides the CPU MMIO register
// map, the render/MMIO clock-domain CDC boundary, the bus-master POC engine,
// and the line-buffer-backed video scanout path. Scanout owns video timing,
// prefetch/swap scheduling, underrun discard, video enable latching, and the
// FRAME_INDEX snapshot.
//
// The render-side line generator (per-layer character maps, replicated font
// and shared palette memories, per-layer tile_index_pipe lanes, palette
// compositor, line-renderer FSM, and frame-latched layer configuration) lives
// in gfx2d_core, which is instantiated here. gfx2d_core accepts line requests
// (slot, line_y), renders one complete active scan line, and emits pixels plus
// line commit to video_line_buffer. video_line_buffer stays in this display
// wrapper so a future variant can choose a different consumer clock/slot
// configuration.
//
// Wrapper MMIO uses banked register decode: bank 0 holds CONTROL, FRAME_INDEX,
// LAYER_ENABLE, and BUS_MASTER_ADDR; banks 1/2/3 hold per-layer SCROLL_X/Y for
// background/foreground/UI. CHAR_MAP windows are selected per layer, font
// writes are broadcast to all font copies, and the palette is shared.
//
// Frame-latched configuration: all per-layer SCROLL_X/Y values and
// LAYER_ENABLE are snapshotted by gfx2d_core when the line_y == 0 request is
// accepted (scanout issues line 0 at vblank_start). Subsequent lines in the
// frame use the latched values, so mid-frame writes take effect on the next
// frame.
//
// RAM write window: CHAR_MAP/FONT/PALETTE writes are accepted only while the
// video-domain scanout/line-buffer state is parked (video disabled and latched,
// no in-flight line request, line buffer drained) and the render core is idle
// with no pending line request. Writes outside that window are acknowledged
// and dropped to avoid read/write collisions in the dual-port GFX2D RAMs.
//
// A request is accepted even if its target slot is still owned by the scanout
// domain; gfx2d_core then waits for wr_slot_writable[slot] before issuing
// lookup requests or pixel writes. This avoids spurious line-buffer overflow
// while the slot release toggle synchronizes.

module gfx2d_peripheral #(
    parameter int unsigned VIDEO_ACTIVE_WIDTH = 256,
    parameter int unsigned VIDEO_ACTIVE_HEIGHT = 224,
    parameter int unsigned VIDEO_H_FRONT_PORCH = 10,
    parameter int unsigned VIDEO_H_SYNC_WIDTH = 1,
    parameter int unsigned VIDEO_H_BACK_PORCH = 133,
    parameter int unsigned VIDEO_V_FRONT_PORCH = 10,
    parameter int unsigned VIDEO_V_SYNC_WIDTH = 1,
    parameter int unsigned VIDEO_V_BACK_PORCH = 277,
    parameter bit VIDEO_HSYNC_ACTIVE_HIGH = 1'b1,
    parameter bit VIDEO_VSYNC_ACTIVE_HIGH = 1'b1,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 32,
    parameter int unsigned TILE_ROWS = 32,
    parameter int unsigned BUS_CDC_SYNC_STAGES = 3
) (
    input  wire logic        sys_clk,
    input  wire logic        video_clk,
    input  wire logic        render_clk,
    input  wire logic        rst,
    input  wire logic [31:0] mem_a_addr,
    input  wire logic [31:0] mem_a_wdata,
    input  wire logic        mem_a_we,
    input  wire logic [1:0]  mem_a_size,
    input  wire logic        mem_a_valid,
    output logic             mem_a_ready,
    output logic [31:0]      mem_d_rdata,
    output logic             mem_d_valid,
    input  wire logic        mem_d_ready,
    // Bus master read/write interface (sys_clk domain)
    output logic [31:0]      master_mem_a_addr,
    output logic [31:0]      master_mem_a_wdata,
    output logic             master_mem_a_we,
    output logic [1:0]       master_mem_a_size,
    output logic             master_mem_a_valid,
    input  wire logic        master_mem_a_ready,
    input  wire logic [31:0] master_mem_d_rdata,
    input  wire logic        master_mem_d_valid,
    output logic             master_mem_d_ready,
    output logic [23:0]      video_rgb,
    output logic             video_de,
    output logic             video_hs,
    output logic             video_vs,
    output logic             video_skip
);

    // -------------------------------------------------------------------------
    // Parameters / constants / localparams
    // -------------------------------------------------------------------------
    // MMIO map (decoded by offset[15:12]; registers use banked decode):
    //   0x0000-0x0FFF registers: offset[8:6] bank, offset[4:2] register index
    //     bank 0: global registers, bank 1/2/3: layer 0/1/2 scroll registers
    //   0x1000-0x1FFF per-layer CHAR_MAP RAM (byte access only; offset[11:10]
    //     selects layer 0/1/2, offset[9:0] is tile address; layer 3 reserved)
    //   0x2000-0x2FFF shared PALETTE RAM (word access only; 0x2000-0x23FF canonical)
    //   0x4000-0x7FFF shared FONT RAM (byte access only; 16 KiB, broadcast to all copies)
    localparam logic [3:0] MMIO_REGION_REGS = 4'h0;
    localparam logic [3:0] MMIO_REGION_CHAR_MAP = 4'h1;
    localparam logic [3:0] MMIO_REGION_PALETTE = 4'h2;
    localparam logic [2:0] REG_CONTROL = 3'd0;
    localparam logic [2:0] REG_FRAME_INDEX = 3'd1;
    localparam logic [2:0] REG_LAYER_ENABLE = 3'd2;
    localparam logic [2:0] REG_BUS_MASTER_ADDR = 3'd4;
    localparam int unsigned NUM_LAYERS = 3;
    localparam logic [2:0] LAYER_ENABLE_RESET = 3'b001;
    localparam int unsigned ACTIVE_X_WIDTH =
        (VIDEO_ACTIVE_WIDTH <= 1) ? 1 : $clog2(VIDEO_ACTIVE_WIDTH);
    localparam int unsigned ACTIVE_Y_WIDTH =
        (VIDEO_ACTIVE_HEIGHT <= 1) ? 1 : $clog2(VIDEO_ACTIVE_HEIGHT);
    localparam int unsigned H_TOTAL =
        VIDEO_ACTIVE_WIDTH + VIDEO_H_FRONT_PORCH + VIDEO_H_SYNC_WIDTH + VIDEO_H_BACK_PORCH;
    localparam int unsigned V_TOTAL =
        VIDEO_ACTIVE_HEIGHT + VIDEO_V_FRONT_PORCH + VIDEO_V_SYNC_WIDTH + VIDEO_V_BACK_PORCH;
    localparam int unsigned H_COUNTER_WIDTH = (H_TOTAL <= 1) ? 1 : $clog2(H_TOTAL);
    localparam int unsigned V_COUNTER_WIDTH = (V_TOTAL <= 1) ? 1 : $clog2(V_TOTAL);
    localparam int unsigned V_ACTIVE_START = VIDEO_V_BACK_PORCH;
    localparam int unsigned V_ACTIVE_END = VIDEO_V_BACK_PORCH + VIDEO_ACTIVE_HEIGHT;
    // Reads are issued two cycles before the active window to match the
    // two-cycle sync_dpram read latency inside video_line_buffer. Swap occurs
    // at line_start (one registered cycle), so H_BACK_PORCH must leave at
    // least one cycle between the swap decision and the first prefetch.
    localparam int unsigned PREFETCH_START = VIDEO_H_BACK_PORCH - 2;
    localparam int unsigned LINE_COUNT_WIDTH = $clog2(VIDEO_ACTIVE_HEIGHT + 1);
    localparam int unsigned CHARMAP_DEPTH = TILE_COLUMNS * TILE_ROWS;
    localparam int unsigned CHARMAP_ADDR_WIDTH =
        (CHARMAP_DEPTH <= 1) ? 1 : $clog2(CHARMAP_DEPTH);
    localparam int unsigned FONT_ADDR_WIDTH =
        8 + (((TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT)) +
        ((TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH)));
    localparam int unsigned FONT_DEPTH = (1 << FONT_ADDR_WIDTH);
    localparam int unsigned PALETTE_ADDR_WIDTH = 8;
    localparam int unsigned PALETTE_DEPTH = (1 << PALETTE_ADDR_WIDTH);
    localparam int unsigned CHARMAP_SPAN_BYTES = CHARMAP_DEPTH;
    localparam int unsigned FONT_SPAN_BYTES = FONT_DEPTH;
    localparam int unsigned PALETTE_SPAN_BYTES = PALETTE_DEPTH * 4;
    localparam int unsigned SCROLL_X_WIDTH =
        ((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 : $clog2(TILE_WIDTH * TILE_COLUMNS);
    localparam int unsigned SCROLL_Y_WIDTH =
        ((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_HEIGHT * TILE_ROWS);

    // -------------------------------------------------------------------------
    // Interface / signal declarations
    // -------------------------------------------------------------------------
    logic reset_n_video_sync;
    logic reset_n_render_sync;
    logic video_rst;
    logic render_rst;

    logic [31:0] periph_mem_a_addr;
    logic [31:0] periph_mem_a_wdata;
    logic        periph_mem_a_we;
    logic [1:0]  periph_mem_a_size;
    logic        periph_mem_a_valid;
    logic        periph_mem_a_ready;
    logic [31:0] periph_mem_d_rdata;
    logic        periph_mem_d_valid;
    logic        periph_mem_d_ready;
    logic [15:0] periph_addr_offset;
    logic [2:0]  periph_reg_bank;
    logic [2:0]  periph_reg_index;
    logic        periph_byte_access;
    logic        periph_word_access;
    logic        periph_reg_access;
    logic        periph_char_map_access;
    logic        periph_font_access;
    logic        periph_palette_access;

    logic        periph_mem_a_handshake;
    logic        periph_mem_d_handshake;
    logic [31:0] response_data;
    logic        response_pending;
    // MMIO-visible registers and response path live in the render clock domain
    // (the bus_cdc_bridge peripheral target domain).
    logic [31:0] scroll_x_reg [0:NUM_LAYERS-1];
    logic [31:0] scroll_y_reg [0:NUM_LAYERS-1];
    logic [2:0]  layer_enable_reg;
    logic        video_enable_reg;
    logic [31:0] frame_index_reg;

    // Bus master request staging (render_clk register -> sys_clk master engine)
    logic [31:0] bus_master_addr_reg;
    logic        bus_master_inflight_reg;
    logic        bus_master_rewritten_reg;
    logic        bus_master_addr_write;
    logic        bus_master_launch;
    logic        bus_master_launch_fire;
    logic        bus_master_cdc_src_ready;
    logic        bus_master_cdc_dst_valid;
    logic        bus_master_cdc_dst_ready;
    logic [31:0] bus_master_cdc_dst_addr;
    logic        bus_master_done_toggle_sys;
    logic        bus_master_done_toggle_sync;
    logic        bus_master_done_toggle_seen;
    logic        bus_master_done_event;

    // Bus master proof-of-concept FSM: read the word at the programmed
    // address, invert all bits, and write the result back to that address.
    typedef enum logic [2:0] {
        BM_IDLE = 3'd0,
        BM_READ_ADDR = 3'd1,
        BM_READ_RESP = 3'd2,
        BM_WRITE_ADDR = 3'd3,
        BM_WRITE_RESP = 3'd4
    } bus_master_state_t;

    bus_master_state_t bus_master_state;
    logic [31:0] bus_master_target_addr;
    logic [31:0] bus_master_read_data;

    // Scanout-domain state and CDC signals.
    logic        video_enable_sync_video;
    logic        renderer_video_enable;
    logic [31:0] frame_index_video;
    logic [31:0] frame_snapshot_data;
    logic        frame_snapshot_valid;
    logic        frame_snapshot_src_ready_unused;

    logic        sync_video_de;
    logic        sync_video_hs;
    logic        sync_video_vs;
    logic        sync_line_start;
    logic        sync_frame_start;
    logic        sync_hblank_start;
    logic        sync_vblank_start;
    logic [ACTIVE_X_WIDTH-1:0] sync_active_x;
    logic [ACTIVE_Y_WIDTH-1:0] sync_active_y;
    logic [H_COUNTER_WIDTH-1:0] sync_scan_x;
    logic [V_COUNTER_WIDTH-1:0] sync_scan_y;
    logic [1:0] char_ram_wlayer;
    logic [CHARMAP_ADDR_WIDTH-1:0] char_ram_waddr;
    logic [7:0] char_ram_wdata;
    logic       char_ram_we;
    logic [FONT_ADDR_WIDTH-1:0] font_ram_waddr;
    logic [7:0] font_ram_wdata;
    logic       font_ram_we;
    logic [PALETTE_ADDR_WIDTH-1:0] palette_ram_waddr;
    logic [23:0] palette_ram_wdata;
    logic        palette_ram_we;
    logic        scanout_idle_video;
    logic        scanout_idle_render_sync;
    logic        core_renderer_idle;
    logic        ram_write_safe;
    logic        lb_wr_req_valid;
    logic        lb_wr_req_ready;
    logic        lb_wr_req_slot;
    logic [ACTIVE_Y_WIDTH-1:0] lb_wr_req_line_y;
    logic [1:0]  lb_wr_slot_writable;
    logic        lb_wr_overflow_unused;
    logic        lb_wr_valid;
    logic        lb_wr_slot;
    logic [ACTIVE_X_WIDTH-1:0] lb_wr_x;
    logic [23:0] lb_wr_rgb;
    logic        lb_wr_line_commit;
    logic        lb_rd_en;
    logic        lb_rd_slot;
    logic [ACTIVE_X_WIDTH-1:0] lb_rd_x;
    logic        lb_rd_pixel_valid;
    logic [23:0] lb_rd_pixel_rgb;
    logic        lb_rd_line_release;
    logic [1:0]  lb_rd_slot_ready;
    logic        lb_rd_underrun_unused;
    logic        lb_rd_req_valid;
    logic        lb_rd_req_ready;
    logic        lb_rd_req_slot;
    logic [ACTIVE_Y_WIDTH-1:0] lb_rd_req_line_y;

    // Scanout scheduling / swap / prefetch state.
    logic [LINE_COUNT_WIDTH-1:0] plan_remaining;
    logic [ACTIVE_Y_WIDTH-1:0] next_req_line_y;
    logic [1:0] lines_in_use;
    logic       front_valid;
    logic       front_slot;
    logic [1:0] discard_slot;
    logic [1:0] slot_req_count [0:1];
    logic       active_scan_line;
    logic [ACTIVE_Y_WIDTH-1:0] scan_line_y;
    logic       scan_line_slot;
    logic       line_end_counted;
    logic [2:0] lines_in_use_after_release;
    logic       allow_plan_req;
    logic       lb_req_fire;
    logic       release_front;
    logic       discard_release;
    logic       discard_release_slot;
    logic       discard0_ready;
    logic       discard1_ready;
    logic       release_any;
    logic       release_slot;
    logic       prefetch_window;
    logic [ACTIVE_X_WIDTH-1:0] prefetch_x;

    // -------------------------------------------------------------------------
    // Parameter validation
    // -------------------------------------------------------------------------
`ifndef SYNTHESIS
    initial begin
        if (64'(CHARMAP_SPAN_BYTES) > 64'd1024) begin
            $fatal(1, "gfx2d_peripheral char map exceeds 1 KiB per-layer decode window");
        end
        if (64'(PALETTE_SPAN_BYTES) > 64'd4096) begin
            $fatal(1, "gfx2d_peripheral palette exceeds 4 KiB decode block");
        end
        if (64'(FONT_SPAN_BYTES) > 64'd16384) begin
            $fatal(1, "gfx2d_peripheral font exceeds 16 KiB decode block");
        end
        if (VIDEO_H_BACK_PORCH < 3) begin
            $fatal(1, "gfx2d_peripheral requires VIDEO_H_BACK_PORCH >= 3 for line-buffer prefetch");
        end
    end
`endif

    // -------------------------------------------------------------------------
    // Reset / CDC
    // -------------------------------------------------------------------------
    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        .RESET_VALUE(1'b0)
    ) video_reset_sync (
        .clk(video_clk),
        .rst(1'b0),
        .din(!rst),
        .dout(reset_n_video_sync)
    );

    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        .RESET_VALUE(1'b0)
    ) render_reset_sync (
        .clk(render_clk),
        .rst(1'b0),
        .din(!rst),
        .dout(reset_n_render_sync)
    );

    assign video_rst = !reset_n_video_sync;
    assign render_rst = !reset_n_render_sync;

    bus_cdc_bridge #(
        .ADDR_WIDTH(32),
        .DATA_WIDTH(32),
        .SIZE_WIDTH(2),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) u_bus_cdc_bridge (
        .sys_clk(sys_clk),
        .periph_clk(render_clk),
        .sys_rst(rst),
        .periph_rst(render_rst),
        .sys_mem_a_addr(mem_a_addr),
        .sys_mem_a_wdata(mem_a_wdata),
        .sys_mem_a_we(mem_a_we),
        .sys_mem_a_size(mem_a_size),
        .sys_mem_a_valid(mem_a_valid),
        .sys_mem_a_ready(mem_a_ready),
        .sys_mem_d_rdata(mem_d_rdata),
        .sys_mem_d_valid(mem_d_valid),
        .sys_mem_d_ready(mem_d_ready),
        .periph_mem_a_addr(periph_mem_a_addr),
        .periph_mem_a_wdata(periph_mem_a_wdata),
        .periph_mem_a_we(periph_mem_a_we),
        .periph_mem_a_size(periph_mem_a_size),
        .periph_mem_a_valid(periph_mem_a_valid),
        .periph_mem_a_ready(periph_mem_a_ready),
        .periph_mem_d_rdata(periph_mem_d_rdata),
        .periph_mem_d_valid(periph_mem_d_valid),
        .periph_mem_d_ready(periph_mem_d_ready)
    );

    // -------------------------------------------------------------------------
    // MMIO register / response logic
    // -------------------------------------------------------------------------
    assign periph_mem_a_handshake = periph_mem_a_valid && periph_mem_a_ready;
    assign periph_mem_d_handshake = periph_mem_d_valid && periph_mem_d_ready;
    assign periph_addr_offset = periph_mem_a_addr[15:0];
    // Keep the MMIO path single-issue so the zero/non-zero response payload
    // stays paired with exactly one accepted request.
    // The CDC bridge keeps periph_mem_a_valid low while render_rst is asserted,
    // so ready does not need a combinational reset dependency here.
    assign periph_mem_a_ready = !response_pending;
    assign periph_mem_d_rdata = response_data;
    assign periph_mem_d_valid = response_pending;
    assign periph_byte_access = (periph_mem_a_size == 2'b00);
    assign periph_word_access = (periph_mem_a_size == 2'b10) && (periph_mem_a_addr[1:0] == 2'b00);
    assign periph_reg_bank = periph_addr_offset[8:6];
    assign periph_reg_index = periph_addr_offset[4:2];

    always_comb begin
        periph_reg_access = 1'b0;
        periph_char_map_access = 1'b0;
        periph_font_access = 1'b0;
        periph_palette_access = 1'b0;
        case (periph_addr_offset[15:12])
            MMIO_REGION_REGS: periph_reg_access = periph_word_access;
            MMIO_REGION_CHAR_MAP: periph_char_map_access = periph_byte_access;
            MMIO_REGION_PALETTE: periph_palette_access = periph_word_access;
            4'h4, 4'h5, 4'h6, 4'h7: periph_font_access = periph_byte_access;
            default: begin
            end
        endcase
    end

    // RAM writes are accepted only while CONTROL is disabled and the
    // scanout/line-buffer path is parked with the render core idle and no
    // pending line request. This avoids same-address read/write collisions in
    // the dual-port GFX2D memories; writes in the unsafe window are
    // acknowledged and dropped.
    assign ram_write_safe =
        !video_enable_reg && scanout_idle_render_sync &&
        core_renderer_idle && !lb_wr_req_valid;

    assign char_ram_wlayer = periph_addr_offset[11:10];
    assign char_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_char_map_access &&
        (char_ram_wlayer != 2'd3) && ram_write_safe;
    assign char_ram_waddr = CHARMAP_ADDR_WIDTH'(periph_addr_offset[CHARMAP_ADDR_WIDTH-1:0]);
    assign char_ram_wdata = periph_mem_a_wdata[7:0];

    assign font_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_font_access &&
        ram_write_safe;
    assign font_ram_waddr = FONT_ADDR_WIDTH'(periph_addr_offset[FONT_ADDR_WIDTH-1:0]);
    assign font_ram_wdata = periph_mem_a_wdata[7:0];

    assign palette_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_palette_access &&
        ram_write_safe;
    assign palette_ram_waddr =
        PALETTE_ADDR_WIDTH'(periph_addr_offset[2 +: PALETTE_ADDR_WIDTH]);
    assign palette_ram_wdata = periph_mem_a_wdata[23:0];

    assign bus_master_addr_write =
        periph_mem_a_handshake &&
        periph_reg_access &&
        periph_mem_a_we &&
        (periph_reg_bank == 3'd0) &&
        (periph_reg_index == REG_BUS_MASTER_ADDR);

    assign video_skip = 1'b0;

    // Render/MMIO domain: register storage, response path, and frame-index
    // shadow. All MMIO bridge handshakes and responses are local to render_clk.
    always_ff @(posedge render_clk) begin
        if (render_rst) begin
            for (int layer = 0; layer < NUM_LAYERS; layer++) begin
                scroll_x_reg[layer] <= 32'h0000_0000;
                scroll_y_reg[layer] <= 32'h0000_0000;
            end
            layer_enable_reg <= LAYER_ENABLE_RESET;
            video_enable_reg <= 1'b0;
            frame_index_reg <= 32'h0000_0000;
            response_pending <= 1'b0;
        end else begin
            if (frame_snapshot_valid) begin
                frame_index_reg <= frame_snapshot_data;
            end

            if (periph_mem_d_handshake) begin
                response_pending <= 1'b0;
            end

            if (periph_mem_a_handshake) begin
                // response_data intentionally is not reset because response_pending
                // marks when the payload is meaningful.
                response_data <= 32'h0000_0000;
                response_pending <= 1'b1;

                if (periph_reg_access) begin
                    if (periph_mem_a_we) begin
                        case (periph_reg_bank)
                            3'd0: begin
                                case (periph_reg_index)
                                    REG_CONTROL: video_enable_reg <= periph_mem_a_wdata[0];
                                    REG_LAYER_ENABLE:
                                        layer_enable_reg <= periph_mem_a_wdata[2:0];
                                    default: begin
                                    end
                                endcase
                            end
                            3'd1: begin
                                case (periph_reg_index)
                                    3'd0: scroll_x_reg[0] <= periph_mem_a_wdata;
                                    3'd1: scroll_y_reg[0] <= periph_mem_a_wdata;
                                    default: begin
                                    end
                                endcase
                            end
                            3'd2: begin
                                case (periph_reg_index)
                                    3'd0: scroll_x_reg[1] <= periph_mem_a_wdata;
                                    3'd1: scroll_y_reg[1] <= periph_mem_a_wdata;
                                    default: begin
                                    end
                                endcase
                            end
                            3'd3: begin
                                case (periph_reg_index)
                                    3'd0: scroll_x_reg[2] <= periph_mem_a_wdata;
                                    3'd1: scroll_y_reg[2] <= periph_mem_a_wdata;
                                    default: begin
                                    end
                                endcase
                            end
                            default: begin
                            end
                        endcase
                    end else begin
                        case (periph_reg_bank)
                            3'd0: begin
                                case (periph_reg_index)
                                    REG_CONTROL:
                                        response_data <= {31'h0000_0000, video_enable_reg};
                                    REG_FRAME_INDEX: response_data <= frame_index_reg;
                                    REG_LAYER_ENABLE:
                                        response_data <= {29'h0000_0000, layer_enable_reg};
                                    REG_BUS_MASTER_ADDR:
                                        response_data <= bus_master_addr_reg;
                                    default: response_data <= 32'h0000_0000;
                                endcase
                            end
                            3'd1: begin
                                case (periph_reg_index)
                                    3'd0: response_data <= scroll_x_reg[0];
                                    3'd1: response_data <= scroll_y_reg[0];
                                    default: response_data <= 32'h0000_0000;
                                endcase
                            end
                            3'd2: begin
                                case (periph_reg_index)
                                    3'd0: response_data <= scroll_x_reg[1];
                                    3'd1: response_data <= scroll_y_reg[1];
                                    default: response_data <= 32'h0000_0000;
                                endcase
                            end
                            3'd3: begin
                                case (periph_reg_index)
                                    3'd0: response_data <= scroll_x_reg[2];
                                    3'd1: response_data <= scroll_y_reg[2];
                                    default: response_data <= 32'h0000_0000;
                                endcase
                            end
                            default: response_data <= 32'h0000_0000;
                        endcase
                    end
                end
            end
        end
    end

    // Bus master MMIO register / trigger state in the render/MMIO clock domain.
    // The register write path is independent of the master engine: the bus
    // master request crosses to sys_clk through a CDC handshake, and completion
    // of the read-modify-write returns through a synchronized toggle that clears
    // the register (unless software rewrote the register while the previous
    // operation was in flight).
    assign bus_master_launch =
        (bus_master_addr_reg != 32'h0000_0000) && !bus_master_inflight_reg;
    assign bus_master_launch_fire = bus_master_launch && bus_master_cdc_src_ready;
    assign bus_master_done_event =
        (bus_master_done_toggle_sync != bus_master_done_toggle_seen);

    always_ff @(posedge render_clk) begin
        if (render_rst) begin
            bus_master_addr_reg <= 32'h0000_0000;
            bus_master_inflight_reg <= 1'b0;
            bus_master_rewritten_reg <= 1'b0;
            bus_master_done_toggle_seen <= 1'b0;
        end else begin
            if (bus_master_done_event) begin
                bus_master_done_toggle_seen <= bus_master_done_toggle_sync;
            end

            if (bus_master_done_event) begin
                bus_master_inflight_reg <= 1'b0;
            end else if (bus_master_launch_fire) begin
                bus_master_inflight_reg <= 1'b1;
            end

            if (bus_master_addr_write) begin
                bus_master_addr_reg <= periph_mem_a_wdata;
            end else if (bus_master_done_event && !bus_master_rewritten_reg) begin
                bus_master_addr_reg <= 32'h0000_0000;
            end

            if (bus_master_done_event) begin
                bus_master_rewritten_reg <= 1'b0;
            end else if (bus_master_addr_write) begin
                bus_master_rewritten_reg <= bus_master_inflight_reg || bus_master_launch_fire;
            end else if (bus_master_launch_fire) begin
                bus_master_rewritten_reg <= 1'b0;
            end
        end
    end

    cdc_handshake #(
        .WIDTH(32),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) bus_master_req_cdc (
        .src_clk(render_clk),
        .dst_clk(sys_clk),
        .src_rst(render_rst),
        .dst_rst(rst),
        .src_valid(bus_master_launch),
        .src_ready(bus_master_cdc_src_ready),
        .src_data(bus_master_addr_reg),
        .dst_valid(bus_master_cdc_dst_valid),
        .dst_ready(bus_master_cdc_dst_ready),
        .dst_data(bus_master_cdc_dst_addr)
    );

    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        .RESET_VALUE(1'b0)
    ) bus_master_done_sync (
        .clk(render_clk),
        .rst(render_rst),
        .din(bus_master_done_toggle_sys),
        .dout(bus_master_done_toggle_sync)
    );

    assign bus_master_cdc_dst_ready = (bus_master_state == BM_IDLE);

    assign master_mem_a_addr = bus_master_target_addr;
    assign master_mem_a_wdata =
        (bus_master_state == BM_WRITE_ADDR) ? ~bus_master_read_data : 32'h0000_0000;
    assign master_mem_a_we = (bus_master_state == BM_WRITE_ADDR);
    assign master_mem_a_size = 2'b10;
    assign master_mem_a_valid =
        (bus_master_state == BM_READ_ADDR) || (bus_master_state == BM_WRITE_ADDR);
    assign master_mem_d_ready =
        (bus_master_state == BM_READ_RESP) || (bus_master_state == BM_WRITE_RESP);

    always_ff @(posedge sys_clk) begin
        if (rst) begin
            bus_master_state <= BM_IDLE;
            bus_master_done_toggle_sys <= 1'b0;
        end else begin
            case (bus_master_state)
                BM_IDLE: begin
                    if (bus_master_cdc_dst_valid) begin
                        bus_master_target_addr <= bus_master_cdc_dst_addr;
                        bus_master_state <= BM_READ_ADDR;
                    end
                end
                BM_READ_ADDR: begin
                    if (master_mem_a_ready) begin
                        bus_master_state <= BM_READ_RESP;
                    end
                end
                BM_READ_RESP: begin
                    if (master_mem_d_valid) begin
                        bus_master_read_data <= master_mem_d_rdata;
                        bus_master_state <= BM_WRITE_ADDR;
                    end
                end
                BM_WRITE_ADDR: begin
                    if (master_mem_a_ready) begin
                        bus_master_state <= BM_WRITE_RESP;
                    end
                end
                BM_WRITE_RESP: begin
                    if (master_mem_d_valid) begin
                        bus_master_state <= BM_IDLE;
                        bus_master_done_toggle_sys <= ~bus_master_done_toggle_sys;
                    end
                end
                default: begin
                    bus_master_state <= BM_IDLE;
                end
            endcase
        end
    end

    // -------------------------------------------------------------------------
    // Line buffer
    // -------------------------------------------------------------------------
    video_line_buffer #(
        .LINE_WIDTH(VIDEO_ACTIVE_WIDTH),
        .LINE_Y_WIDTH(ACTIVE_Y_WIDTH),
        .SYNC_STAGES(2)
    ) u_video_line_buffer (
        .wclk(render_clk),
        .rclk(video_clk),
        .wr_rst(render_rst),
        .rd_rst(video_rst),
        .wr_valid(lb_wr_valid),
        .wr_slot(lb_wr_slot),
        .wr_x(lb_wr_x),
        .wr_rgb(lb_wr_rgb),
        .wr_line_commit(lb_wr_line_commit),
        .wr_slot_writable(lb_wr_slot_writable),
        .wr_overflow(lb_wr_overflow_unused),
        .wr_req_valid(lb_wr_req_valid),
        .wr_req_ready(lb_wr_req_ready),
        .wr_req_slot(lb_wr_req_slot),
        .wr_req_line_y(lb_wr_req_line_y),
        .rd_en(lb_rd_en),
        .rd_slot(lb_rd_slot),
        .rd_x(lb_rd_x),
        .rd_pixel_valid(lb_rd_pixel_valid),
        .rd_pixel_rgb(lb_rd_pixel_rgb),
        .rd_line_release(lb_rd_line_release),
        .rd_slot_ready(lb_rd_slot_ready),
        .rd_underrun(lb_rd_underrun_unused),
        .rd_req_valid(lb_rd_req_valid),
        .rd_req_ready(lb_rd_req_ready),
        .rd_req_slot(lb_rd_req_slot),
        .rd_req_line_y(lb_rd_req_line_y)
    );

    // -------------------------------------------------------------------------
    // Render core (memories + tile lookup + line renderer)
    // -------------------------------------------------------------------------
    // gfx2d_core owns the per-layer tile/font memories, shared palette,
    // tile_index_pipe lanes/compositor, and line-renderer FSM/config latches.
    // The wrapper owns the MMIO decode above and connects the core to
    // video_line_buffer's render-domain side.
    logic [NUM_LAYERS*SCROLL_X_WIDTH-1:0] core_scroll_x;
    logic [NUM_LAYERS*SCROLL_Y_WIDTH-1:0] core_scroll_y;
    generate
        for (genvar layer = 0; layer < NUM_LAYERS; layer++) begin : gen_core_scroll_bus
            assign core_scroll_x[layer*SCROLL_X_WIDTH +: SCROLL_X_WIDTH] =
                scroll_x_reg[layer][SCROLL_X_WIDTH-1:0];
            assign core_scroll_y[layer*SCROLL_Y_WIDTH +: SCROLL_Y_WIDTH] =
                scroll_y_reg[layer][SCROLL_Y_WIDTH-1:0];
        end
    endgenerate

    gfx2d_core #(
        .ACTIVE_WIDTH(VIDEO_ACTIVE_WIDTH),
        .ACTIVE_HEIGHT(VIDEO_ACTIVE_HEIGHT),
        .TILE_WIDTH(TILE_WIDTH),
        .TILE_HEIGHT(TILE_HEIGHT),
        .TILE_COLUMNS(TILE_COLUMNS),
        .TILE_ROWS(TILE_ROWS),
        .NUM_SLOTS(2),
        .NUM_LAYERS(NUM_LAYERS)
    ) u_gfx2d_core (
        .clk(render_clk),
        .rst(render_rst),
        .char_ram_wlayer(char_ram_wlayer),
        .char_ram_waddr(char_ram_waddr),
        .char_ram_wdata(char_ram_wdata),
        .char_ram_we(char_ram_we),
        .font_ram_waddr(font_ram_waddr),
        .font_ram_wdata(font_ram_wdata),
        .font_ram_we(font_ram_we),
        .palette_ram_waddr(palette_ram_waddr),
        .palette_ram_wdata(palette_ram_wdata),
        .palette_ram_we(palette_ram_we),
        .scroll_x(core_scroll_x),
        .scroll_y(core_scroll_y),
        .layer_enable(layer_enable_reg),
        .line_req_valid(lb_wr_req_valid),
        .line_req_ready(lb_wr_req_ready),
        .line_req_slot(lb_wr_req_slot),
        .line_req_line_y(lb_wr_req_line_y),
        .line_slot_writable(lb_wr_slot_writable),
        .line_wr_valid(lb_wr_valid),
        .line_wr_slot(lb_wr_slot),
        .line_wr_x(lb_wr_x),
        .line_wr_rgb(lb_wr_rgb),
        .line_wr_line_commit(lb_wr_line_commit),
        .renderer_idle(core_renderer_idle)
    );

    // The scanout side is parked only after video disable has latched at a
    // vblank boundary, no line requests remain in flight in the line-buffer
    // handshake, and all scheduled/committed lines have drained out of the
    // scanout bookkeeping. Synchronize that video-domain state into render_clk
    // so RAM write enables are gated by an actual parking condition rather than
    // CONTROL[0] alone (a mid-frame disable still has an active renderer).
    assign scanout_idle_video =
        !renderer_video_enable &&
        (plan_remaining == '0) &&
        (lines_in_use == 2'd0) &&
        !front_valid &&
        (discard_slot == 2'b00) &&
        (slot_req_count[0] == 2'd0) &&
        (slot_req_count[1] == 2'd0) &&
        !lb_rd_req_valid &&
        lb_rd_req_ready;

    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        // Reset state has video disabled and scanout idle, so the
        // synchronized parked indication may start high.
        .RESET_VALUE(1'b1)
    ) scanout_idle_sync (
        .clk(render_clk),
        .rst(render_rst),
        .din(scanout_idle_video),
        .dout(scanout_idle_render_sync)
    );

    // Synchronize the CONTROL enable bit from the render/MMIO domain into the
    // scanout domain. It is latched at vblank_start to preserve frame-level
    // enable semantics; a write close to the boundary may be observed on either
    // the current or next frame depending on synchronization phase.
    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        .RESET_VALUE(1'b0)
    ) video_enable_sync_inst (
        .clk(video_clk),
        .rst(video_rst),
        .din(video_enable_reg),
        .dout(video_enable_sync_video)
    );

    // Snapshot the scanout frame counter into the render/MMIO domain through a
    // continuous request/acknowledge handshake. The source always presents the
    // latest counter value, so the render-domain shadow eventually matches the
    // scanout count after a short CDC delay without losing updates even when
    // the clock ratio varies. MMIO reads of FRAME_INDEX are served entirely in
    // the render clock domain from this shadow register.
    cdc_handshake #(
        .WIDTH(32),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) frame_index_snapshot_inst (
        .src_clk(video_clk),
        .dst_clk(render_clk),
        .src_rst(video_rst),
        .dst_rst(render_rst),
        .src_valid(1'b1),
        .src_ready(frame_snapshot_src_ready_unused),
        .src_data(frame_index_video),
        .dst_valid(frame_snapshot_valid),
        .dst_ready(1'b1),
        .dst_data(frame_snapshot_data)
    );

    // -------------------------------------------------------------------------
    // Scanout scheduling / swap / prefetch
    // -------------------------------------------------------------------------
    // Scanout issues line requests in order with slot alternation starting at
    // line 0 slot 0. All combinational handshake outputs (rd_req_*, line-buffer
    // request) are driven from local registered state and feed ready/valid
    // interfaces.
    assign active_scan_line =
        (sync_scan_y >= V_COUNTER_WIDTH'(V_ACTIVE_START)) &&
        (sync_scan_y < V_COUNTER_WIDTH'(V_ACTIVE_END));
    assign scan_line_y =
        ACTIVE_Y_WIDTH'(sync_scan_y - V_COUNTER_WIDTH'(V_ACTIVE_START));
    assign scan_line_slot = scan_line_y[0];

    assign line_end_counted =
        sync_hblank_start && active_scan_line && (lines_in_use != 2'd0);
    assign lines_in_use_after_release =
        {1'b0, lines_in_use} - (line_end_counted ? 3'd1 : 3'd0);
    // A disabled frame issues no line-render requests, so gfx2d_core and the
    // line buffer stay idle until the enable latches at a vblank boundary.
    assign allow_plan_req =
        renderer_video_enable &&
        (plan_remaining != '0) &&
        (lines_in_use_after_release < 3'd2);

    assign lb_rd_req_valid =
        sync_vblank_start ? video_enable_sync_video : allow_plan_req;
    assign lb_rd_req_line_y = sync_vblank_start ? '0 : next_req_line_y;
    assign lb_rd_req_slot = sync_vblank_start ? 1'b0 : next_req_line_y[0];
    assign lb_req_fire = lb_rd_req_valid && lb_rd_req_ready;

    assign prefetch_window =
        active_scan_line &&
        (sync_scan_x >= H_COUNTER_WIDTH'(PREFETCH_START)) &&
        (sync_scan_x < H_COUNTER_WIDTH'(PREFETCH_START + VIDEO_ACTIVE_WIDTH));
    assign prefetch_x =
        ACTIVE_X_WIDTH'(sync_scan_x - H_COUNTER_WIDTH'(PREFETCH_START));
    assign lb_rd_en = renderer_video_enable && prefetch_window && front_valid;
    assign lb_rd_x = prefetch_x;

    assign release_front =
        sync_hblank_start && active_scan_line && front_valid;
    assign discard0_ready =
        discard_slot[0] && lb_rd_slot_ready[0] && (slot_req_count[0] != 2'd0);
    assign discard1_ready =
        discard_slot[1] && lb_rd_slot_ready[1] && (slot_req_count[1] != 2'd0);
    assign discard_release =
        !release_front && !lb_rd_en && (discard0_ready || discard1_ready);
    assign discard_release_slot = discard0_ready ? 1'b0 : 1'b1;
    assign lb_rd_line_release = release_front || discard_release;
    assign release_any = release_front || discard_release;
    assign release_slot = release_front ? front_slot : discard_release_slot;
    assign lb_rd_slot = (lb_rd_en || release_front) ? front_slot : discard_release_slot;

    always_ff @(posedge video_clk) begin
        if (video_rst) begin
            plan_remaining <= '0;
            next_req_line_y <= '0;
            lines_in_use <= 2'd0;
            front_valid <= 1'b0;
            front_slot <= 1'b0;
            discard_slot <= 2'b00;
            slot_req_count[0] <= 2'd0;
            slot_req_count[1] <= 2'd0;
        end else begin
            if (sync_vblank_start) begin
                if (!video_enable_sync_video) begin
                    plan_remaining <= '0;
                    next_req_line_y <= '0;
                    lines_in_use <= 2'd0;
                end else if (lb_req_fire) begin
                    plan_remaining <= LINE_COUNT_WIDTH'(VIDEO_ACTIVE_HEIGHT - 1);
                    next_req_line_y <= ACTIVE_Y_WIDTH'(1);
                    lines_in_use <= 2'd1;
                end else begin
                    plan_remaining <= LINE_COUNT_WIDTH'(VIDEO_ACTIVE_HEIGHT);
                    next_req_line_y <= '0;
                    lines_in_use <= 2'd0;
                end
            end else begin
                if (lb_req_fire) begin
                    plan_remaining <= plan_remaining - LINE_COUNT_WIDTH'(1);
                    next_req_line_y <= next_req_line_y + ACTIVE_Y_WIDTH'(1);
                end
                lines_in_use <=
                    lines_in_use + (lb_req_fire ? 2'd1 : 2'd0) -
                    (line_end_counted ? 2'd1 : 2'd0);
            end

            // Track requested-but-unreleased lines per slot so underrun
            // clean-up only discards a slot that actually has a pending line.
            slot_req_count[0] <=
                slot_req_count[0] +
                ((lb_req_fire && !lb_rd_req_slot) ? 2'd1 : 2'd0) -
                ((release_any && !release_slot) ? 2'd1 : 2'd0);
            slot_req_count[1] <=
                slot_req_count[1] +
                ((lb_req_fire && lb_rd_req_slot) ? 2'd1 : 2'd0) -
                ((release_any && release_slot) ? 2'd1 : 2'd0);

            if (discard_release) begin
                discard_slot[discard_release_slot] <= 1'b0;
            end

            if (sync_line_start && active_scan_line) begin
                front_slot <= scan_line_slot;
                if (renderer_video_enable && lb_rd_slot_ready[scan_line_slot]) begin
                    front_valid <= 1'b1;
                end else begin
                    front_valid <= 1'b0;
                    discard_slot[scan_line_slot] <=
                        (slot_req_count[scan_line_slot] != 2'd0);
                end
            end

            if (release_front) begin
                front_valid <= 1'b0;
            end
        end
    end

    // -------------------------------------------------------------------------
    // video_sync + output registers
    // -------------------------------------------------------------------------
    video_sync #(
        .H_ACTIVE(VIDEO_ACTIVE_WIDTH),
        .H_FRONT_PORCH(VIDEO_H_FRONT_PORCH),
        .H_SYNC_WIDTH(VIDEO_H_SYNC_WIDTH),
        .H_BACK_PORCH(VIDEO_H_BACK_PORCH),
        .V_ACTIVE(VIDEO_ACTIVE_HEIGHT),
        .V_FRONT_PORCH(VIDEO_V_FRONT_PORCH),
        .V_SYNC_WIDTH(VIDEO_V_SYNC_WIDTH),
        .V_BACK_PORCH(VIDEO_V_BACK_PORCH),
        .HSYNC_ACTIVE_HIGH(VIDEO_HSYNC_ACTIVE_HIGH),
        .VSYNC_ACTIVE_HIGH(VIDEO_VSYNC_ACTIVE_HIGH)
    ) u_video_sync (
        .clk(video_clk),
        .rst(video_rst),
        .hsync(sync_video_hs),
        .vsync(sync_video_vs),
        .active_video(sync_video_de),
        .line_start(sync_line_start),
        .frame_start(sync_frame_start),
        .hblank_start(sync_hblank_start),
        .vblank_start(sync_vblank_start),
        .active_x(sync_active_x),
        .active_y(sync_active_y),
        .scan_x(sync_scan_x),
        .scan_y(sync_scan_y)
    );

    // Scanout/video output domain: video timing, output registers, enable latch,
    // and scanout frame counter.
    always_ff @(posedge video_clk) begin
        if (video_rst) begin
            renderer_video_enable <= 1'b0;
            frame_index_video <= 32'h0000_0000;
            video_de <= 1'b0;
            video_hs <= ~VIDEO_HSYNC_ACTIVE_HIGH;
            video_vs <= ~VIDEO_VSYNC_ACTIVE_HIGH;
            video_rgb <= 24'h00_00_00;
        end else begin
            video_de <= sync_video_de;
            video_hs <= sync_video_hs;
            video_vs <= sync_video_vs;
            video_rgb <=
                (renderer_video_enable && sync_video_de && lb_rd_pixel_valid) ?
                lb_rd_pixel_rgb :
                24'h00_00_00;

            if (sync_frame_start) begin
                frame_index_video <= frame_index_video + 1'b1;
            end

            if (sync_vblank_start) begin
                renderer_video_enable <= video_enable_sync_video;
            end
        end
    end

endmodule

`default_nettype wire
