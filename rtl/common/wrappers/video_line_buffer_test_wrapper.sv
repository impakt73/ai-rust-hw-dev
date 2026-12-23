`default_nettype none
module video_line_buffer_test_wrapper (
    input wire logic        wclk,
    input wire logic        rclk,
    input wire logic        rst,

    input wire logic        wr_valid,
    input wire logic        wr_slot,
    input wire logic [3:0]  wr_x,
    input wire logic [23:0] wr_rgb,
    input wire logic        wr_line_commit,
    output logic [1:0]      wr_slot_writable,
    output logic            wr_overflow,

    output logic            wr_req_valid,
    input wire logic        wr_req_ready,
    output logic            wr_req_slot,
    output logic [3:0]      wr_req_line_y,

    input wire logic        rd_en,
    input wire logic        rd_slot,
    input wire logic [3:0]  rd_x,
    output logic            rd_pixel_valid,
    output logic [23:0]     rd_pixel_rgb,
    input wire logic        rd_line_release,
    output logic [1:0]      rd_slot_ready,
    output logic            rd_underrun,

    input wire logic        rd_req_valid,
    output logic            rd_req_ready,
    input wire logic        rd_req_slot,
    input wire logic [3:0]  rd_req_line_y
);

    // 12-pixel width (4-bit address space) also exercises out-of-range
    // address guarding for addresses 12..15.
    video_line_buffer #(
        .LINE_WIDTH(12),
        .LINE_Y_WIDTH(4),
        .SYNC_STAGES(2)
    ) u_video_line_buffer (
        .wclk(wclk),
        .rclk(rclk),
        .wr_rst(rst),
        .rd_rst(rst),
        .wr_valid(wr_valid),
        .wr_slot(wr_slot),
        .wr_x(wr_x),
        .wr_rgb(wr_rgb),
        .wr_line_commit(wr_line_commit),
        .wr_slot_writable(wr_slot_writable),
        .wr_overflow(wr_overflow),
        .wr_req_valid(wr_req_valid),
        .wr_req_ready(wr_req_ready),
        .wr_req_slot(wr_req_slot),
        .wr_req_line_y(wr_req_line_y),
        .rd_en(rd_en),
        .rd_slot(rd_slot),
        .rd_x(rd_x),
        .rd_pixel_valid(rd_pixel_valid),
        .rd_pixel_rgb(rd_pixel_rgb),
        .rd_line_release(rd_line_release),
        .rd_slot_ready(rd_slot_ready),
        .rd_underrun(rd_underrun),
        .rd_req_valid(rd_req_valid),
        .rd_req_ready(rd_req_ready),
        .rd_req_slot(rd_req_slot),
        .rd_req_line_y(rd_req_line_y)
    );

endmodule
`default_nettype wire
