`default_nettype none
// Tile Lookup Pipeline
//
// Free-flowing pipelined pixel lookup that maps a screen coordinate and scroll
// configuration through a character map, font bitmap, and palette:
//
//   request -> tilemap/scroll mapping -> char_mem -> font_mem -> palette_mem
//           -> response RGB
//
// The pipeline has no backpressure: one request may be presented every clock
// cycle, and each asserted req_valid produces exactly one response with
// resp_valid asserted at a fixed latency later. Valid bubbles pass through the
// pipeline in the same way, so consumers rely on resp_valid rather than an
// implicit cycle count.
//
// A packed req_sideband bus of SIDEBAND_WIDTH bits is carried through the same
// latency as the response, shifting every cycle regardless of req_valid. This
// allows callers to align timing/control signals without knowing the pipeline
// depth. The sideband pipeline resets to zero because callers may use it for
// free-running control (such as video sync) outside active response cycles.
//
// Backing memories use the existing fixed-latency synchronous RAM convention,
// parameterized by MEM_READ_LATENCY (two cycles for sync_dpram/sync_sprom).
module tile_lookup_pipe #(
    parameter int unsigned ACTIVE_WIDTH = 640,
    parameter int unsigned ACTIVE_HEIGHT = 480,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 128,
    parameter int unsigned TILE_ROWS = 64,
    parameter int unsigned MEM_READ_LATENCY = 2,
    parameter int unsigned SIDEBAND_WIDTH = 1
) (
    input wire logic clk,
    input wire logic rst,

    // Pixel lookup request
    input wire logic req_valid,
    input wire logic [((ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH))-1:0] req_x,
    input wire logic [((ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT))-1:0] req_y,
    input wire logic [(((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 : $clog2(TILE_WIDTH * TILE_COLUMNS))-1:0]
        req_scroll_x,
    input wire logic [(((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_HEIGHT * TILE_ROWS))-1:0]
        req_scroll_y,
    input wire logic [SIDEBAND_WIDTH-1:0] req_sideband,

    // Fixed-latency character-map read port
    output logic [(((TILE_COLUMNS * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_COLUMNS * TILE_ROWS))-1:0]
        char_mem_addr,
    input wire logic [7:0] char_mem_rdata,

    // Fixed-latency font read port
    output logic [(8 + (((TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT)) +
        (((TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH)))))-1:0] font_mem_addr,
    input wire logic [7:0] font_mem_rdata,

    // Fixed-latency palette read port
    output logic [7:0] palette_mem_addr,
    input wire logic [23:0] palette_mem_rdata,

    // Pixel lookup response
    output logic resp_valid,
    output logic [23:0] resp_rgb,
    output logic [SIDEBAND_WIDTH-1:0] resp_sideband
);

    localparam int unsigned FONT_ROW_INDEX_WIDTH = (TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT);
    localparam int unsigned FONT_COLUMN_INDEX_WIDTH = (TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH);
    localparam int unsigned TILE_ROW_SHIFT = (TILE_HEIGHT <= 1) ? 0 : $clog2(TILE_HEIGHT);
    localparam int unsigned TILE_COLUMN_SHIFT = (TILE_WIDTH <= 1) ? 0 : $clog2(TILE_WIDTH);
    localparam int unsigned FONT_GLYPH_OFFSET_WIDTH =
        FONT_ROW_INDEX_WIDTH + FONT_COLUMN_INDEX_WIDTH;
    localparam int unsigned TILEMAP_WIDTH = TILE_WIDTH * TILE_COLUMNS;
    localparam int unsigned TILEMAP_HEIGHT = TILE_HEIGHT * TILE_ROWS;
    localparam int unsigned SCROLL_X_WIDTH = (TILEMAP_WIDTH <= 1) ? 1 : $clog2(TILEMAP_WIDTH);
    localparam int unsigned SCROLL_Y_WIDTH = (TILEMAP_HEIGHT <= 1) ? 1 : $clog2(TILEMAP_HEIGHT);
    localparam int unsigned TILE_COLUMN_WIDTH = (TILE_COLUMNS <= 1) ? 1 : $clog2(TILE_COLUMNS);
    localparam int unsigned TILE_ROW_WIDTH = (TILE_ROWS <= 1) ? 1 : $clog2(TILE_ROWS);
    localparam int unsigned CHARMAP_DEPTH = TILE_COLUMNS * TILE_ROWS;
    localparam int unsigned CHARMAP_ADDR_WIDTH = (CHARMAP_DEPTH <= 1) ? 1 : $clog2(CHARMAP_DEPTH);
    // Two pre-memory register stages plus three fixed-latency memory lookups.
    localparam int unsigned LOOKUP_LATENCY = 2 + (3 * MEM_READ_LATENCY);

    // Stage 0: accepted request scroll coordinates
    logic                         s0_valid;
    logic [SCROLL_X_WIDTH-1:0]    s0_scrolled_x;
    logic [SCROLL_Y_WIDTH-1:0]    s0_scrolled_y;

    // Stage 1: mapped character-map address and glyph sideband
    logic                              s1_valid;
    logic [CHARMAP_ADDR_WIDTH-1:0]     s1_char_addr;
    logic [FONT_GLYPH_OFFSET_WIDTH-1:0] s1_glyph_offset;

    logic [SCROLL_X_WIDTH-1:0] req_scrolled_x_next;
    logic [SCROLL_Y_WIDTH-1:0] req_scrolled_y_next;
    logic [TILE_COLUMN_WIDTH-1:0] s1_tile_column;
    logic [TILE_ROW_WIDTH-1:0] s1_tile_row;
    logic [CHARMAP_ADDR_WIDTH-1:0] s1_tile_row_base_addr;
    logic [FONT_GLYPH_OFFSET_WIDTH-1:0] s1_glyph_offset_next;
    logic [CHARMAP_ADDR_WIDTH-1:0] s1_char_addr_next;

    localparam int unsigned CHAR_GLYPH_DELAY_WIDTH =
        MEM_READ_LATENCY * FONT_GLYPH_OFFSET_WIDTH;

    // Fixed-latency valid and sideband delay lines matching the backing RAMs.
    logic [MEM_READ_LATENCY-1:0] char_valid_delay;
    logic [CHAR_GLYPH_DELAY_WIDTH-1:0] char_glyph_delay;
    logic [CHAR_GLYPH_DELAY_WIDTH-1:0] char_glyph_delay_next;
    logic [MEM_READ_LATENCY-1:0] font_valid_delay;
    logic [MEM_READ_LATENCY-1:0] palette_valid_delay;
    logic char_rvalid;
    logic font_rvalid;
    logic [FONT_GLYPH_OFFSET_WIDTH-1:0] char_glyph_aligned;
    // Packed sideband delay line matching the full lookup pipeline latency.
    logic [LOOKUP_LATENCY*SIDEBAND_WIDTH-1:0] sideband_delay;

`ifndef SYNTHESIS
    initial begin
        if (ACTIVE_WIDTH == 0) begin
            $fatal(1, "tile_lookup_pipe: ACTIVE_WIDTH must be > 0");
        end
        if (ACTIVE_HEIGHT == 0) begin
            $fatal(1, "tile_lookup_pipe: ACTIVE_HEIGHT must be > 0");
        end
        if (TILE_WIDTH != 8) begin
            $fatal(1, "tile_lookup_pipe: TILE_WIDTH must be 8");
        end
        if (TILE_HEIGHT != 8) begin
            $fatal(1, "tile_lookup_pipe: TILE_HEIGHT must be 8");
        end
        if ((TILE_COLUMNS == 0) || ((TILE_COLUMNS & (TILE_COLUMNS - 1)) != 0)) begin
            $fatal(1, "tile_lookup_pipe: TILE_COLUMNS must be a non-zero power of two");
        end
        if ((TILE_ROWS == 0) || ((TILE_ROWS & (TILE_ROWS - 1)) != 0)) begin
            $fatal(1, "tile_lookup_pipe: TILE_ROWS must be a non-zero power of two");
        end
        if (MEM_READ_LATENCY == 0) begin
            $fatal(1, "tile_lookup_pipe: MEM_READ_LATENCY must be >= 1");
        end
        if (SIDEBAND_WIDTH == 0) begin
            $fatal(1, "tile_lookup_pipe: SIDEBAND_WIDTH must be >= 1");
        end
    end
`endif

    always_comb begin
        // Width truncation drops the carry bit, wrapping the scrolled
        // coordinates within the power-of-two tilemap dimensions.
        req_scrolled_x_next = SCROLL_X_WIDTH'(req_x) + req_scroll_x;
        req_scrolled_y_next = SCROLL_Y_WIDTH'(req_y) + req_scroll_y;

        s1_tile_column = TILE_COLUMN_WIDTH'(s0_scrolled_x >> TILE_COLUMN_SHIFT);
        s1_tile_row = TILE_ROW_WIDTH'(s0_scrolled_y >> TILE_ROW_SHIFT);
        s1_tile_row_base_addr = CHARMAP_ADDR_WIDTH'(s1_tile_row * TILE_COLUMNS);
        s1_glyph_offset_next = {
            FONT_ROW_INDEX_WIDTH'(s0_scrolled_y[FONT_ROW_INDEX_WIDTH-1:0]),
            FONT_COLUMN_INDEX_WIDTH'(s0_scrolled_x[FONT_COLUMN_INDEX_WIDTH-1:0])
        };
        s1_char_addr_next = s1_tile_row_base_addr + CHARMAP_ADDR_WIDTH'(s1_tile_column);
    end

    generate
        if (MEM_READ_LATENCY == 1) begin : gen_glyph_delay_single
            assign char_glyph_delay_next = s1_glyph_offset;
        end else begin : gen_glyph_delay_shift
            assign char_glyph_delay_next = {
                char_glyph_delay[CHAR_GLYPH_DELAY_WIDTH-FONT_GLYPH_OFFSET_WIDTH-1:0],
                s1_glyph_offset
            };
        end
    endgenerate

    always_ff @(posedge clk) begin
        if (rst) begin
            s0_valid <= 1'b0;
            s1_valid <= 1'b0;
            char_valid_delay <= '0;
            font_valid_delay <= '0;
            palette_valid_delay <= '0;
            // Sideband may carry free-running control signals, so clear it on
            // reset instead of relying on resp_valid qualification.
            sideband_delay <= '0;
        end else begin
            s0_valid <= req_valid;
            s0_scrolled_x <= req_scrolled_x_next;
            s0_scrolled_y <= req_scrolled_y_next;

            s1_valid <= s0_valid;
            s1_char_addr <= s1_char_addr_next;
            s1_glyph_offset <= s1_glyph_offset_next;

            char_valid_delay[0] <= s1_valid;
            char_glyph_delay <= char_glyph_delay_next;
            for (int i = 1; i < MEM_READ_LATENCY; i++) begin
                char_valid_delay[i] <= char_valid_delay[i-1];
            end

            font_valid_delay[0] <= char_rvalid;
            for (int i = 1; i < MEM_READ_LATENCY; i++) begin
                font_valid_delay[i] <= font_valid_delay[i-1];
            end

            palette_valid_delay[0] <= font_rvalid;
            for (int i = 1; i < MEM_READ_LATENCY; i++) begin
                palette_valid_delay[i] <= palette_valid_delay[i-1];
            end

            sideband_delay <= {
                sideband_delay[((LOOKUP_LATENCY - 1) * SIDEBAND_WIDTH)-1:0],
                req_sideband
            };
        end
    end

    // Backing memory ports and fixed-latency lookup chaining.
    assign char_mem_addr = s1_char_addr;
    assign char_rvalid = char_valid_delay[MEM_READ_LATENCY-1];
    assign char_glyph_aligned =
        char_glyph_delay[CHAR_GLYPH_DELAY_WIDTH-1:CHAR_GLYPH_DELAY_WIDTH-FONT_GLYPH_OFFSET_WIDTH];

    assign font_mem_addr = {char_mem_rdata, char_glyph_aligned};
    assign font_rvalid = font_valid_delay[MEM_READ_LATENCY-1];

    assign palette_mem_addr = font_mem_rdata;

    assign resp_valid = palette_valid_delay[MEM_READ_LATENCY-1];
    assign resp_rgb = palette_mem_rdata;
    assign resp_sideband =
        sideband_delay[(LOOKUP_LATENCY * SIDEBAND_WIDTH)-1:((LOOKUP_LATENCY - 1) * SIDEBAND_WIDTH)];

endmodule
`default_nettype wire
