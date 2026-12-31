`default_nettype none

// GFX2D Framebuffer Peripheral
//
// Framebuffer-only variant of the GFX2D peripheral. It reuses gfx2d_core and
// the two-slot video_line_buffer ping-pong ownership protocol, but has no video
// sync, porch timing, scanout prefetch scheduler, or video outputs. Instead a
// one-shot whole-frame renderer writes the active frame into a configurable
// 32-bit SDRAM framebuffer as row-major XRGB8888 words through the existing
// sys_clk bus-master port.
//
// Clock domains:
//   - render_clk: MMIO registers/response path, gfx2d_core (memories, tile
//     lookup, line renderer), and the write side of video_line_buffer.
//   - sys_clk: frame request/response CDC, line scheduler, line-buffer read
//     side, and bus-master writer. sys_clk and render_clk may be tied or run
//     asynchronously; all crossings use cdc_handshake/ff_sync and the
//     dual-clock line buffer.
//
// MMIO map (decoded by offset[15:12]; registers use banked decode):
//   0x0000-0x0FFF registers: offset[8:6] bank, offset[4:2] register index;
//     offset[5] and offset[11:9] are ignored, so registers alias every 32
//     bytes within a bank and every 1 KiB across the register region
//     bank 0 global:
//       0x0000 FRAME_START         WO trigger (bit 0 = 1 starts a frame while idle)
//       0x0004 FRAME_INDEX         RO completed frame count
//       0x0008 LAYER_ENABLE        RW layer enable bits (reset 3'b001)
//       0x000C STATUS              RO bit 0 BUSY, bit 1 DONE, bit 2 ERROR
//       0x0010 FRAMEBUFFER_BASE    RW 32-bit byte address (4-byte aligned)
//       0x0014 FRAMEBUFFER_STRIDE  RW 32-bit byte stride (>= ACTIVE_WIDTH * 4)
//     bank 1/2/3: layer 0/1/2 SCROLL_X (offset +0x00) and SCROLL_Y (+0x04)
//   0x1000-0x1FFF per-layer CHAR_MAP RAM (byte access only; offset[11:10]
//     selects layer 0/1/2, offset[9:0] is tile address; layer 3 reserved)
//   0x2000-0x2FFF shared PALETTE RAM (WO word access only; 0x2000-0x23FF canonical)
//   0x4000-0x7FFF shared FONT RAM (WO byte access only; 16 KiB, broadcast to all copies)
//
// Frame trigger semantics:
//   - A valid trigger while idle latches all per-layer SCROLL_X/SCROLL_Y
//     values, LAYER_ENABLE, framebuffer base, and stride, clears ERROR/DONE,
//     sets BUSY, and starts one frame.
//   - An invalid trigger while idle (unaligned base/stride or
//     stride < ACTIVE_WIDTH * 4) leaves BUSY low and sets sticky ERROR.
//   - Triggers and other FRAME_START writes while BUSY are ignored.
//   - RAM writes (CHAR_MAP/FONT/PALETTE) are accepted only while not BUSY;
//     writes attempted while BUSY are acknowledged and dropped to avoid
//     read/write collisions in the renderer memories.
//   - FRAME_INDEX increments when the writer finishes the final line and
//     reports completion back to the render/MMIO domain.
//
// DONE remains set until the next valid trigger; ERROR remains sticky until
// the next valid trigger.

module gfx2d_framebuffer_peripheral #(
    parameter int unsigned ACTIVE_WIDTH = 256,
    parameter int unsigned ACTIVE_HEIGHT = 224,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 32,
    parameter int unsigned TILE_ROWS = 32,
    parameter int unsigned BUS_CDC_SYNC_STAGES = 3
) (
    input  wire logic        sys_clk,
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
    // Bus master write interface (sys_clk domain)
    output logic [31:0]      master_mem_a_addr,
    output logic [31:0]      master_mem_a_wdata,
    output logic             master_mem_a_we,
    output logic [1:0]       master_mem_a_size,
    output logic             master_mem_a_valid,
    input  wire logic        master_mem_a_ready,
    input  wire logic [31:0] master_mem_d_rdata,
    input  wire logic        master_mem_d_valid,
    output logic             master_mem_d_ready
);

    // -------------------------------------------------------------------------
    // Parameters / constants / localparams
    // -------------------------------------------------------------------------
    localparam logic [3:0] MMIO_REGION_REGS = 4'h0;
    localparam logic [3:0] MMIO_REGION_CHAR_MAP = 4'h1;
    localparam logic [3:0] MMIO_REGION_PALETTE = 4'h2;
    localparam logic [2:0] REG_FRAME_START = 3'd0;
    localparam logic [2:0] REG_FRAME_INDEX = 3'd1;
    localparam logic [2:0] REG_LAYER_ENABLE = 3'd2;
    localparam logic [2:0] REG_STATUS = 3'd3;
    localparam logic [2:0] REG_FRAMEBUFFER_BASE = 3'd4;
    localparam logic [2:0] REG_FRAMEBUFFER_STRIDE = 3'd5;
    localparam int unsigned NUM_LAYERS = 3;
    localparam logic [2:0] LAYER_ENABLE_RESET = 3'b001;
    localparam int unsigned ACTIVE_X_WIDTH =
        (ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH);
    localparam int unsigned ACTIVE_Y_WIDTH =
        (ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT);
    localparam int unsigned REQ_LINE_WIDTH =
        (ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT + 1);
    localparam int unsigned MIN_STRIDE_BYTES = ACTIVE_WIDTH * 4;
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
    // Parameter validation
    // -------------------------------------------------------------------------
`ifndef SYNTHESIS
    initial begin
        if (64'(CHARMAP_SPAN_BYTES) > 64'd1024) begin
            $fatal(1, "gfx2d_framebuffer_peripheral char map exceeds 1 KiB per-layer decode window");
        end
        if (64'(PALETTE_SPAN_BYTES) > 64'd4096) begin
            $fatal(1, "gfx2d_framebuffer_peripheral palette exceeds 4 KiB decode block");
        end
        if (64'(FONT_SPAN_BYTES) > 64'd16384) begin
            $fatal(1, "gfx2d_framebuffer_peripheral font exceeds 16 KiB decode block");
        end
    end
`endif

    // -------------------------------------------------------------------------
    // Reset / CDC
    // -------------------------------------------------------------------------
    logic reset_n_render_sync;
    logic reset_n_sys_sync;
    logic render_rst;
    logic sys_rst;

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

    ff_sync #(
        .STAGES(BUS_CDC_SYNC_STAGES),
        .WIDTH(1),
        .RESET_VALUE(1'b0)
    ) sys_reset_sync (
        .clk(sys_clk),
        .rst(1'b0),
        .din(!rst),
        .dout(reset_n_sys_sync)
    );

    assign render_rst = !reset_n_render_sync;
    assign sys_rst = !reset_n_sys_sync;

    logic [31:0] periph_mem_a_addr;
    logic [31:0] periph_mem_a_wdata;
    logic        periph_mem_a_we;
    logic [1:0]  periph_mem_a_size;
    logic        periph_mem_a_valid;
    logic        periph_mem_a_ready;
    logic [31:0] periph_mem_d_rdata;
    logic        periph_mem_d_valid;
    logic        periph_mem_d_ready;

    bus_cdc_bridge #(
        .ADDR_WIDTH(32),
        .DATA_WIDTH(32),
        .SIZE_WIDTH(2),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) u_bus_cdc_bridge (
        .sys_clk(sys_clk),
        .periph_clk(render_clk),
        .sys_rst(sys_rst),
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
    // MMIO decode / RAM write ports
    // -------------------------------------------------------------------------
    logic        periph_mem_a_handshake;
    logic        periph_mem_d_handshake;
    logic [15:0] periph_addr_offset;
    logic        periph_byte_access;
    logic        periph_word_access;
    logic        periph_reg_access;
    logic        periph_char_map_access;
    logic        periph_font_access;
    logic        periph_palette_access;
    logic [1:0]  char_ram_wlayer;
    logic [CHARMAP_ADDR_WIDTH-1:0] char_ram_waddr;
    logic [7:0]  char_ram_wdata;
    logic        char_ram_we;
    logic [FONT_ADDR_WIDTH-1:0] font_ram_waddr;
    logic [7:0]  font_ram_wdata;
    logic        font_ram_we;
    logic [PALETTE_ADDR_WIDTH-1:0] palette_ram_waddr;
    logic [23:0] palette_ram_wdata;
    logic        palette_ram_we;
    logic        frame_busy_reg;
    logic        core_renderer_idle_unused;

    logic [2:0]  periph_reg_bank;
    logic [2:0]  periph_reg_index;

    assign periph_mem_a_handshake = periph_mem_a_valid && periph_mem_a_ready;
    assign periph_mem_d_handshake = periph_mem_d_valid && periph_mem_d_ready;
    assign periph_addr_offset = periph_mem_a_addr[15:0];
    assign periph_reg_bank = periph_addr_offset[8:6];
    assign periph_reg_index = periph_addr_offset[4:2];
    // The CDC bridge keeps periph_mem_a_valid low while render_rst is asserted,
    // so ready does not need a combinational reset dependency here. Keeping
    // render_rst out of the handshake cone avoids long reset-to-datapath paths.
    assign periph_mem_a_ready = !response_pending;
    assign periph_mem_d_rdata = response_data;
    assign periph_mem_d_valid = response_pending;
    assign periph_byte_access = (periph_mem_a_size == 2'b00);
    assign periph_word_access =
        (periph_mem_a_size == 2'b10) && (periph_mem_a_addr[1:0] == 2'b00);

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

    // RAM writes are accepted only while no frame is in flight. frame_busy_reg
    // clears after the final line is written/drained and the writer and line
    // scheduler are done, so gating on it avoids same-address dual-port RAM
    // read/write collisions. Writes while BUSY are acknowledged and dropped.
    assign char_ram_wlayer = periph_addr_offset[11:10];
    assign char_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_char_map_access &&
        (char_ram_wlayer != 2'd3) && !frame_busy_reg;
    assign char_ram_waddr = CHARMAP_ADDR_WIDTH'(periph_addr_offset[CHARMAP_ADDR_WIDTH-1:0]);
    assign char_ram_wdata = periph_mem_a_wdata[7:0];

    assign font_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_font_access && !frame_busy_reg;
    assign font_ram_waddr = FONT_ADDR_WIDTH'(periph_addr_offset[FONT_ADDR_WIDTH-1:0]);
    assign font_ram_wdata = periph_mem_a_wdata[7:0];

    assign palette_ram_we =
        periph_mem_a_handshake && periph_mem_a_we && periph_palette_access && !frame_busy_reg;
    assign palette_ram_waddr =
        PALETTE_ADDR_WIDTH'(periph_addr_offset[2 +: PALETTE_ADDR_WIDTH]);
    assign palette_ram_wdata = periph_mem_a_wdata[23:0];

    // -------------------------------------------------------------------------
    // Render/MMIO domain state and frame control
    // -------------------------------------------------------------------------
    logic [31:0] scroll_x_reg [0:NUM_LAYERS-1];
    logic [31:0] scroll_y_reg [0:NUM_LAYERS-1];
    logic [2:0]  layer_enable_reg;
    logic [31:0] framebuffer_base_reg;
    logic [31:0] framebuffer_stride_reg;
    logic [31:0] frame_index_reg;
    logic [31:0] response_data;
    logic        response_pending;
    logic        frame_done_reg;
    logic        frame_error_reg;

    logic [31:0] frame_base_latched;
    logic [31:0] frame_stride_latched;
    logic [31:0] frame_scroll_x_latched [0:NUM_LAYERS-1];
    logic [31:0] frame_scroll_y_latched [0:NUM_LAYERS-1];
    logic [2:0]  frame_layer_enable_latched;

    logic        frame_cmd_valid_reg;
    logic        frame_cmd_ready;
    logic [63:0] frame_cmd_src_data;
    // Frame config validity is tracked when the base/stride registers are
    // written so frame-start CE fanout is driven directly by a local register
    // instead of a combinational comparison.
    logic        frame_base_valid_reg;
    logic        frame_stride_valid_reg;
    logic        frame_cfg_valid_reg;
    logic        frame_base_write_valid;
    logic        frame_stride_write_valid;

    logic        cfg_dst_valid;
    logic        cfg_dst_ready;
    logic [63:0] cfg_dst_data;
    logic        cfg_fire;

    logic        frame_done_valid;
    logic        frame_done_error;
    logic        done_src_valid;
    logic        done_src_ready;
    logic        done_src_data;

    // video_line_buffer overflow/underrun flags are sticky until reset, so
    // these edge detectors can only flag the first violation after reset.
    // Once reported, ERROR remains sticky until a valid trigger; a later
    // violation of the same sticky flag requires a peripheral reset.
    logic        render_overflow_prev;
    logic        render_overflow_edge;

    // line-buffer write-side signals (render_clk domain)
    logic [1:0]  lb_wr_slot_writable;
    logic        lb_wr_overflow;
    logic        lb_wr_req_valid;
    logic        lb_wr_req_ready;
    logic        lb_wr_req_slot;
    logic [ACTIVE_Y_WIDTH-1:0] lb_wr_req_line_y;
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
    logic        lb_rd_underrun;
    logic        lb_rd_req_valid;
    logic        lb_rd_req_ready;
    logic        lb_rd_req_slot;
    logic [ACTIVE_Y_WIDTH-1:0] lb_rd_req_line_y;

    assign frame_cmd_src_data = {frame_base_latched, frame_stride_latched};
    assign frame_base_write_valid = (periph_mem_a_wdata[1:0] == 2'b00);
    assign frame_stride_write_valid =
        (periph_mem_a_wdata[1:0] == 2'b00) &&
        (periph_mem_a_wdata >= 32'(MIN_STRIDE_BYTES));
    assign render_overflow_edge = lb_wr_overflow && !render_overflow_prev;

    always_ff @(posedge render_clk) begin
        if (render_rst) begin
            for (int layer = 0; layer < NUM_LAYERS; layer++) begin
                scroll_x_reg[layer] <= 32'h0000_0000;
                scroll_y_reg[layer] <= 32'h0000_0000;
                frame_scroll_x_latched[layer] <= 32'h0000_0000;
                frame_scroll_y_latched[layer] <= 32'h0000_0000;
            end
            layer_enable_reg <= LAYER_ENABLE_RESET;
            frame_layer_enable_latched <= LAYER_ENABLE_RESET;
            framebuffer_base_reg <= 32'h0000_0000;
            framebuffer_stride_reg <= 32'h0000_0000;
            frame_base_valid_reg <= 1'b1;
            frame_stride_valid_reg <= 1'b0;
            frame_cfg_valid_reg <= 1'b0;
            frame_index_reg <= 32'h0000_0000;
            frame_busy_reg <= 1'b0;
            frame_done_reg <= 1'b0;
            frame_error_reg <= 1'b0;
            frame_base_latched <= 32'h0000_0000;
            frame_stride_latched <= 32'h0000_0000;
            frame_cmd_valid_reg <= 1'b0;
            response_pending <= 1'b0;
            render_overflow_prev <= 1'b0;
        end else begin
            render_overflow_prev <= lb_wr_overflow;

            if (frame_cmd_valid_reg && frame_cmd_ready) begin
                frame_cmd_valid_reg <= 1'b0;
            end

            if (periph_mem_d_handshake) begin
                response_pending <= 1'b0;
            end

            if (periph_mem_a_handshake) begin
                // response_data intentionally is not reset because
                // response_pending marks when the payload is meaningful.
                response_data <= 32'h0000_0000;
                response_pending <= 1'b1;

                if (periph_reg_access) begin
                    if (periph_mem_a_we) begin
                        case (periph_reg_bank)
                            3'd0: begin
                                case (periph_reg_index)
                                    REG_FRAME_START: begin
                                        if (periph_mem_a_wdata[0] && !frame_busy_reg) begin
                                            if (frame_cfg_valid_reg) begin
                                                frame_busy_reg <= 1'b1;
                                                frame_done_reg <= 1'b0;
                                                frame_error_reg <= 1'b0;
                                                frame_base_latched <= framebuffer_base_reg;
                                                frame_stride_latched <= framebuffer_stride_reg;
                                                for (int layer = 0; layer < NUM_LAYERS; layer++) begin
                                                    frame_scroll_x_latched[layer] <=
                                                        scroll_x_reg[layer];
                                                    frame_scroll_y_latched[layer] <=
                                                        scroll_y_reg[layer];
                                                end
                                                frame_layer_enable_latched <= layer_enable_reg;
                                                frame_cmd_valid_reg <= 1'b1;
                                            end else begin
                                                frame_error_reg <= 1'b1;
                                            end
                                        end
                                    end
                                    REG_LAYER_ENABLE:
                                        layer_enable_reg <= periph_mem_a_wdata[2:0];
                                    REG_FRAMEBUFFER_BASE: begin
                                        framebuffer_base_reg <= periph_mem_a_wdata;
                                        frame_base_valid_reg <= frame_base_write_valid;
                                        frame_cfg_valid_reg <=
                                            frame_base_write_valid && frame_stride_valid_reg;
                                    end
                                    REG_FRAMEBUFFER_STRIDE: begin
                                        framebuffer_stride_reg <= periph_mem_a_wdata;
                                        frame_stride_valid_reg <= frame_stride_write_valid;
                                        frame_cfg_valid_reg <=
                                            frame_base_valid_reg && frame_stride_write_valid;
                                    end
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
                                    REG_FRAME_START: response_data <= 32'h0000_0000;
                                    REG_FRAME_INDEX: response_data <= frame_index_reg;
                                    REG_LAYER_ENABLE:
                                        response_data <= {29'h0000_0000, layer_enable_reg};
                                    REG_STATUS: response_data <= {
                                        29'b0, frame_error_reg, frame_done_reg, frame_busy_reg
                                    };
                                    REG_FRAMEBUFFER_BASE:
                                        response_data <= framebuffer_base_reg;
                                    REG_FRAMEBUFFER_STRIDE:
                                        response_data <= framebuffer_stride_reg;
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

            if (frame_done_valid) begin
                frame_busy_reg <= 1'b0;
                frame_done_reg <= 1'b1;
                frame_index_reg <= frame_index_reg + 32'd1;
                if (frame_done_error) begin
                    frame_error_reg <= 1'b1;
                end
            end

            if (render_overflow_edge) begin
                frame_error_reg <= 1'b1;
            end
        end
    end

    // Frame config (base/stride snapshot) crossing render_clk -> sys_clk.
    cdc_handshake #(
        .WIDTH(64),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) frame_cmd_cdc (
        .src_clk(render_clk),
        .dst_clk(sys_clk),
        .src_rst(render_rst),
        .dst_rst(sys_rst),
        .src_valid(frame_cmd_valid_reg),
        .src_ready(frame_cmd_ready),
        .src_data(frame_cmd_src_data),
        .dst_valid(cfg_dst_valid),
        .dst_ready(cfg_dst_ready),
        .dst_data(cfg_dst_data)
    );

    // Frame completion/error crossing sys_clk -> render_clk.
    cdc_handshake #(
        .WIDTH(1),
        .SYNC_STAGES(BUS_CDC_SYNC_STAGES)
    ) frame_done_cdc (
        .src_clk(sys_clk),
        .dst_clk(render_clk),
        .src_rst(sys_rst),
        .dst_rst(render_rst),
        .src_valid(done_src_valid),
        .src_ready(done_src_ready),
        .src_data(done_src_data),
        .dst_valid(frame_done_valid),
        .dst_ready(1'b1),
        .dst_data(frame_done_error)
    );

    // -------------------------------------------------------------------------
    // Line buffer
    // -------------------------------------------------------------------------
    video_line_buffer #(
        .LINE_WIDTH(ACTIVE_WIDTH),
        .LINE_Y_WIDTH(ACTIVE_Y_WIDTH),
        .SYNC_STAGES(2)
    ) u_video_line_buffer (
        .wclk(render_clk),
        .rclk(sys_clk),
        .wr_rst(render_rst),
        .rd_rst(sys_rst),
        .wr_valid(lb_wr_valid),
        .wr_slot(lb_wr_slot),
        .wr_x(lb_wr_x),
        .wr_rgb(lb_wr_rgb),
        .wr_line_commit(lb_wr_line_commit),
        .wr_slot_writable(lb_wr_slot_writable),
        .wr_overflow(lb_wr_overflow),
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
        .rd_underrun(lb_rd_underrun),
        .rd_req_valid(lb_rd_req_valid),
        .rd_req_ready(lb_rd_req_ready),
        .rd_req_slot(lb_rd_req_slot),
        .rd_req_line_y(lb_rd_req_line_y)
    );

    // -------------------------------------------------------------------------
    // Render core (memories + tile lookup + line renderer)
    // -------------------------------------------------------------------------
    logic [NUM_LAYERS*SCROLL_X_WIDTH-1:0] core_scroll_x;
    logic [NUM_LAYERS*SCROLL_Y_WIDTH-1:0] core_scroll_y;
    generate
        for (genvar layer = 0; layer < NUM_LAYERS; layer++) begin : gen_core_scroll_bus
            assign core_scroll_x[layer*SCROLL_X_WIDTH +: SCROLL_X_WIDTH] =
                frame_scroll_x_latched[layer][SCROLL_X_WIDTH-1:0];
            assign core_scroll_y[layer*SCROLL_Y_WIDTH +: SCROLL_Y_WIDTH] =
                frame_scroll_y_latched[layer][SCROLL_Y_WIDTH-1:0];
        end
    endgenerate

    gfx2d_core #(
        .ACTIVE_WIDTH(ACTIVE_WIDTH),
        .ACTIVE_HEIGHT(ACTIVE_HEIGHT),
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
        .layer_enable(frame_layer_enable_latched),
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
        .renderer_idle(core_renderer_idle_unused)
    );

    // -------------------------------------------------------------------------
    // sys_clk line scheduler + bus-master framebuffer writer
    // -------------------------------------------------------------------------
    typedef enum logic [3:0] {
        W_IDLE = 4'd0,
        W_LINE_WAIT = 4'd1,
        W_READ_REQ = 4'd2,
        W_READ_WAIT = 4'd3,
        W_WRITE_REQ = 4'd4,
        W_WRITE_RESP = 4'd5,
        W_RELEASE = 4'd6,
        W_DONE = 4'd7
    } writer_state_t;

    writer_state_t writer_state;
    logic frame_in_progress_sys;
    logic [REQ_LINE_WIDTH-1:0] sched_next_line;
    logic [ACTIVE_Y_WIDTH-1:0] writer_line_y;
    logic [ACTIVE_X_WIDTH-1:0] writer_pixel_x;
    logic [31:0] writer_stride_reg;
    logic [31:0] writer_line_base_reg;
    logic [31:0] writer_pixel_addr_reg;
    logic [31:0] writer_pixel_wdata_reg;
    logic        frame_error_sys;
    // Edge detector for the sticky line-buffer underrun flag (see above).
    logic        sys_underrun_prev;

    assign cfg_dst_ready = (writer_state == W_IDLE);
    assign cfg_fire = cfg_dst_valid && cfg_dst_ready;

    // Line scheduler: request lines 0..ACTIVE_HEIGHT-1 in order through the
    // line buffer's read-domain request interface. Slot alternates per line.
    assign lb_rd_req_valid =
        frame_in_progress_sys && (sched_next_line < REQ_LINE_WIDTH'(ACTIVE_HEIGHT));
    assign lb_rd_req_line_y = ACTIVE_Y_WIDTH'(sched_next_line);
    assign lb_rd_req_slot = sched_next_line[0];

    // Line-buffer read side: one pixel at a time with natural backpressure
    // from the bus-master write handshake/response.
    assign lb_rd_en = (writer_state == W_READ_REQ);
    assign lb_rd_slot = writer_line_y[0];
    assign lb_rd_x = writer_pixel_x;
    assign lb_rd_line_release = (writer_state == W_RELEASE);

    assign master_mem_a_addr = writer_pixel_addr_reg;
    assign master_mem_a_wdata = writer_pixel_wdata_reg;
    assign master_mem_a_we = (writer_state == W_WRITE_REQ);
    assign master_mem_a_size = 2'b10;
    assign master_mem_a_valid = (writer_state == W_WRITE_REQ);
    assign master_mem_d_ready = (writer_state == W_WRITE_RESP);

    assign done_src_valid = (writer_state == W_DONE);
    assign done_src_data = frame_error_sys;

    always_ff @(posedge sys_clk) begin
        if (sys_rst) begin
            writer_state <= W_IDLE;
            frame_in_progress_sys <= 1'b0;
            sched_next_line <= '0;
            frame_error_sys <= 1'b0;
            sys_underrun_prev <= 1'b0;
            // writer_stride_reg, line/pixel counters, and address/data payload
            // registers are qualified by writer_state and written before use.
        end else begin
            sys_underrun_prev <= lb_rd_underrun;
            if (cfg_fire) begin
                frame_error_sys <= lb_rd_underrun && !sys_underrun_prev;
            end else if (lb_rd_underrun && !sys_underrun_prev) begin
                frame_error_sys <= 1'b1;
            end

            if (cfg_fire) begin
                sched_next_line <= '0;
            end else if (lb_rd_req_valid && lb_rd_req_ready) begin
                sched_next_line <= sched_next_line + REQ_LINE_WIDTH'(1);
            end

            case (writer_state)
                W_IDLE: begin
                    if (cfg_fire) begin
                        writer_stride_reg <= cfg_dst_data[31:0];
                        writer_line_base_reg <= cfg_dst_data[63:32];
                        writer_pixel_addr_reg <= cfg_dst_data[63:32];
                        writer_line_y <= '0;
                        writer_pixel_x <= '0;
                        frame_in_progress_sys <= 1'b1;
                        writer_state <= W_LINE_WAIT;
                    end
                end

                W_LINE_WAIT: begin
                    if (lb_rd_slot_ready[writer_line_y[0]]) begin
                        writer_state <= W_READ_REQ;
                    end
                end

                W_READ_REQ: begin
                    writer_state <= W_READ_WAIT;
                end

                W_READ_WAIT: begin
                    if (lb_rd_pixel_valid) begin
                        writer_pixel_wdata_reg <= {8'h00, lb_rd_pixel_rgb};
                        writer_state <= W_WRITE_REQ;
                    end
                end

                W_WRITE_REQ: begin
                    if (master_mem_a_ready) begin
                        writer_state <= W_WRITE_RESP;
                    end
                end

                W_WRITE_RESP: begin
                    if (master_mem_d_valid) begin
                        if (writer_pixel_x == ACTIVE_X_WIDTH'(ACTIVE_WIDTH - 1)) begin
                            writer_state <= W_RELEASE;
                        end else begin
                            writer_pixel_x <= writer_pixel_x + 1'b1;
                            writer_pixel_addr_reg <= writer_pixel_addr_reg + 32'd4;
                            writer_state <= W_READ_REQ;
                        end
                    end
                end

                W_RELEASE: begin
                    // Refresh the line/pixel payload unconditionally so the
                    // last-line comparison only drives the state transition,
                    // not the pixel/line register enables.
                    writer_pixel_x <= '0;
                    writer_line_base_reg <= writer_line_base_reg + writer_stride_reg;
                    writer_pixel_addr_reg <= writer_line_base_reg + writer_stride_reg;
                    if (writer_line_y == ACTIVE_Y_WIDTH'(ACTIVE_HEIGHT - 1)) begin
                        writer_state <= W_DONE;
                    end else begin
                        writer_line_y <= writer_line_y + 1'b1;
                        writer_state <= W_LINE_WAIT;
                    end
                end

                W_DONE: begin
                    if (done_src_ready) begin
                        frame_in_progress_sys <= 1'b0;
                        writer_state <= W_IDLE;
                    end
                end

                default: begin
                    writer_state <= W_IDLE;
                end
            endcase
        end
    end

    // master_mem_d_rdata is intentionally unused: this writer only issues
    // aligned 32-bit writes and waits for the response completion handshake.

endmodule

`default_nettype wire
