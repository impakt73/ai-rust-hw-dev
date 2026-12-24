`default_nettype none

module gfx2d_framebuffer_peripheral_test_wrapper (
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

    gfx2d_framebuffer_peripheral #(
        .ACTIVE_WIDTH(16),
        .ACTIVE_HEIGHT(16),
        .TILE_WIDTH(8),
        .TILE_HEIGHT(8),
        .TILE_COLUMNS(2),
        .TILE_ROWS(2)
    ) u_gfx2d_framebuffer_peripheral (
        .sys_clk(sys_clk),
        .render_clk(render_clk),
        .rst(rst),
        .mem_a_addr(mem_a_addr),
        .mem_a_wdata(mem_a_wdata),
        .mem_a_we(mem_a_we),
        .mem_a_size(mem_a_size),
        .mem_a_valid(mem_a_valid),
        .mem_a_ready(mem_a_ready),
        .mem_d_rdata(mem_d_rdata),
        .mem_d_valid(mem_d_valid),
        .mem_d_ready(mem_d_ready),
        .master_mem_a_addr(master_mem_a_addr),
        .master_mem_a_wdata(master_mem_a_wdata),
        .master_mem_a_we(master_mem_a_we),
        .master_mem_a_size(master_mem_a_size),
        .master_mem_a_valid(master_mem_a_valid),
        .master_mem_a_ready(master_mem_a_ready),
        .master_mem_d_rdata(master_mem_d_rdata),
        .master_mem_d_valid(master_mem_d_valid),
        .master_mem_d_ready(master_mem_d_ready)
    );

endmodule

`default_nettype wire
