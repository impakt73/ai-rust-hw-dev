`default_nettype none
// GFX2D Render-Side Line Generator
//
// Accepts scanout line requests (slot, line_y) and renders one complete active
// scan line into the requested video_line_buffer slot. Lines are generated
// sequentially: x runs from 0 through ACTIVE_WIDTH-1 and each tile_lookup_pipe
// response is written into the requested line-buffer slot. The line is
// committed on the same cycle as the final pixel write.
//
// The line buffer request handshake is ready/valid. req_ready is combinational
// from the renderer state (asserted only while idle) because the line buffer's
// cdc_handshake destination interface requires a same-cycle ready response.
//
// Frame-latched scroll: SCROLL_X/SCROLL_Y are snapshotted when the line_y == 0
// request is accepted (scanout issues line 0 at vblank_start). Subsequent lines
// in the frame use the latched values, so mid-frame scroll writes take effect
// on the next frame.
//
// A request is accepted even if its target slot is still owned by the scanout
// domain; the renderer then waits for wr_slot_writable[slot] before issuing
// lookup requests or pixel writes. This avoids spurious line-buffer overflow
// while the slot release toggle synchronizes.

module gfx2d_line_renderer #(
    parameter int unsigned ACTIVE_WIDTH = 256,
    parameter int unsigned ACTIVE_HEIGHT = 224,
    parameter int unsigned TILE_WIDTH = 8,
    parameter int unsigned TILE_HEIGHT = 8,
    parameter int unsigned TILE_COLUMNS = 32,
    parameter int unsigned TILE_ROWS = 32,
    parameter int unsigned MEM_READ_LATENCY = 2
) (
    input wire logic clk,
    input wire logic rst,

    // Live frame-scroll register values (video_clk domain in this revision).
    input wire logic [(((TILE_WIDTH * TILE_COLUMNS) <= 1) ?
        1 : $clog2(TILE_WIDTH * TILE_COLUMNS))-1:0] scroll_x,
    input wire logic [(((TILE_HEIGHT * TILE_ROWS) <= 1) ?
        1 : $clog2(TILE_HEIGHT * TILE_ROWS))-1:0] scroll_y,

    // Line request from video_line_buffer write domain.
    input  wire logic req_valid,
    output logic req_ready,
    input  wire logic req_slot,
    input  wire logic [((ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT))-1:0] req_line_y,

    // Line-buffer write port.
    input  wire logic [1:0] wr_slot_writable,
    output logic wr_valid,
    output logic wr_slot,
    output logic [((ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH))-1:0] wr_x,
    output logic [23:0] wr_rgb,
    output logic wr_line_commit,

    // Fixed-latency backing memory read ports for tile_lookup_pipe.
    output logic [(((TILE_COLUMNS * TILE_ROWS) <= 1) ?
        1 : $clog2(TILE_COLUMNS * TILE_ROWS))-1:0] char_mem_addr,
    input wire logic [7:0] char_mem_rdata,
    output logic [(8 + (((TILE_HEIGHT <= 1) ? 1 : $clog2(TILE_HEIGHT)) +
        (((TILE_WIDTH <= 1) ? 1 : $clog2(TILE_WIDTH)))))-1:0] font_mem_addr,
    input wire logic [7:0] font_mem_rdata,
    output logic [7:0] palette_mem_addr,
    input wire logic [23:0] palette_mem_rdata
);

    localparam int unsigned X_WIDTH = (ACTIVE_WIDTH <= 1) ? 1 : $clog2(ACTIVE_WIDTH);
    localparam int unsigned SCROLL_X_WIDTH =
        ((TILE_WIDTH * TILE_COLUMNS) <= 1) ? 1 : $clog2(TILE_WIDTH * TILE_COLUMNS);
    localparam int unsigned SCROLL_Y_WIDTH =
        ((TILE_HEIGHT * TILE_ROWS) <= 1) ? 1 : $clog2(TILE_HEIGHT * TILE_ROWS);

    typedef enum logic [1:0] {
        ST_IDLE = 2'd0,
        ST_WAIT_SLOT = 2'd1,
        ST_RUN = 2'd2
    } state_t;

    state_t state;
    logic cur_slot;
    logic [((ACTIVE_HEIGHT <= 1) ? 1 : $clog2(ACTIVE_HEIGHT))-1:0] cur_line_y;
    logic [SCROLL_X_WIDTH-1:0] frame_scroll_x;
    logic [SCROLL_Y_WIDTH-1:0] frame_scroll_y;
    logic send_active;
    logic [X_WIDTH-1:0] req_x_counter;
    logic [X_WIDTH-1:0] resp_x_counter;

    logic req_fire;
    logic lookup_req_valid;
    logic lookup_resp_valid;
    logic [23:0] lookup_resp_rgb;
    logic lookup_resp_sideband_unused;
    logic resp_write;

    assign req_ready = (state == ST_IDLE);
    assign req_fire = req_valid && req_ready;

    assign lookup_req_valid = (state == ST_RUN) && send_active;

    tile_lookup_pipe #(
        .ACTIVE_WIDTH(ACTIVE_WIDTH),
        .ACTIVE_HEIGHT(ACTIVE_HEIGHT),
        .TILE_WIDTH(TILE_WIDTH),
        .TILE_HEIGHT(TILE_HEIGHT),
        .TILE_COLUMNS(TILE_COLUMNS),
        .TILE_ROWS(TILE_ROWS),
        .MEM_READ_LATENCY(MEM_READ_LATENCY),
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

    assign resp_write = (state == ST_RUN) && lookup_resp_valid;
    assign wr_valid = resp_write;
    assign wr_slot = cur_slot;
    assign wr_x = resp_x_counter;
    assign wr_rgb = lookup_resp_rgb;
    assign wr_line_commit =
        resp_write && (resp_x_counter == X_WIDTH'(ACTIVE_WIDTH - 1));

    always_ff @(posedge clk) begin
        if (rst) begin
            state <= ST_IDLE;
            send_active <= 1'b0;
            // Datapath payload registers (cur_slot, cur_line_y, scroll latches,
            // and counters) are qualified by state/send_active and are written
            // before use, so they intentionally are not reset.
        end else begin
            case (state)
                ST_IDLE: begin
                    if (req_fire) begin
                        cur_slot <= req_slot;
                        cur_line_y <= req_line_y;
                        if (req_line_y == '0) begin
                            frame_scroll_x <= scroll_x;
                            frame_scroll_y <= scroll_y;
                        end
                        if (wr_slot_writable[req_slot]) begin
                            state <= ST_RUN;
                            send_active <= 1'b1;
                            req_x_counter <= '0;
                            resp_x_counter <= '0;
                        end else begin
                            state <= ST_WAIT_SLOT;
                        end
                    end
                end

                ST_WAIT_SLOT: begin
                    if (wr_slot_writable[cur_slot]) begin
                        state <= ST_RUN;
                        send_active <= 1'b1;
                        req_x_counter <= '0;
                        resp_x_counter <= '0;
                    end
                end

                ST_RUN: begin
                    if (send_active) begin
                        if (req_x_counter == X_WIDTH'(ACTIVE_WIDTH - 1)) begin
                            send_active <= 1'b0;
                        end else begin
                            req_x_counter <= req_x_counter + 1'b1;
                        end
                    end
                    if (resp_write) begin
                        if (resp_x_counter == X_WIDTH'(ACTIVE_WIDTH - 1)) begin
                            state <= ST_IDLE;
                        end else begin
                            resp_x_counter <= resp_x_counter + 1'b1;
                        end
                    end
                end

                default: begin
                    state <= ST_IDLE;
                    send_active <= 1'b0;
                end
            endcase
        end
    end

endmodule

`default_nettype wire
