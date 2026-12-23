`default_nettype none

module tile_lookup_pipe_test_rom #(
    parameter int unsigned DATA_WIDTH = 8,
    parameter int unsigned ADDR_WIDTH = 2,
    parameter int unsigned READ_LATENCY = 2,
    parameter INIT_FILE = ""
) (
    input  wire logic clk,
    input  wire logic rst,
    input  wire logic [ADDR_WIDTH-1:0] addr,
    output logic [DATA_WIDTH-1:0] rdata
);

    logic [DATA_WIDTH-1:0] mem [0:(1 << ADDR_WIDTH)-1];
    logic [READ_LATENCY-1:0][DATA_WIDTH-1:0] rdata_pipe;

    initial begin
        if (INIT_FILE != "") begin
            $readmemh(INIT_FILE, mem);
        end
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            rdata_pipe <= '0;
        end else begin
            rdata_pipe[0] <= mem[addr];
            for (int i = 1; i < READ_LATENCY; i++) begin
                rdata_pipe[i] <= rdata_pipe[i-1];
            end
        end
    end

    assign rdata = rdata_pipe[READ_LATENCY-1];

endmodule

module tile_lookup_pipe_test_wrapper_impl #(
    parameter int unsigned MEM_READ_LATENCY = 2
) (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        req_valid,
    input  wire logic [3:0]  req_x,
    input  wire logic [3:0]  req_y,
    input  wire logic [3:0]  req_scroll_x,
    input  wire logic [3:0]  req_scroll_y,
    input  wire logic [2:0]  req_sideband,
    output logic             resp_valid,
    output logic [23:0]      resp_rgb,
    output logic [2:0]       resp_sideband
);

    localparam int unsigned CHARMAP_ADDR_WIDTH = 2;
    localparam int unsigned FONT_ADDR_WIDTH = 14;

    logic [CHARMAP_ADDR_WIDTH-1:0] char_mem_addr;
    logic [7:0] char_mem_rdata;
    logic [FONT_ADDR_WIDTH-1:0] font_mem_addr;
    logic [7:0] font_mem_rdata;
    logic [7:0] palette_mem_addr;
    logic [23:0] palette_mem_rdata;

    tile_lookup_pipe_test_rom #(
        .DATA_WIDTH(8),
        .ADDR_WIDTH(CHARMAP_ADDR_WIDTH),
        .READ_LATENCY(MEM_READ_LATENCY),
        .INIT_FILE("../rtl/common/wrappers/tile_lookup_pipe_char_map_init.hex")
    ) u_char_map_rom (
        .clk(clk),
        .rst(rst),
        .addr(char_mem_addr),
        .rdata(char_mem_rdata)
    );

    tile_lookup_pipe_test_rom #(
        .DATA_WIDTH(8),
        .ADDR_WIDTH(FONT_ADDR_WIDTH),
        .READ_LATENCY(MEM_READ_LATENCY),
        .INIT_FILE("../rtl/common/wrappers/tile_lookup_pipe_font_init.hex")
    ) u_font_rom (
        .clk(clk),
        .rst(rst),
        .addr(font_mem_addr),
        .rdata(font_mem_rdata)
    );

    tile_lookup_pipe_test_rom #(
        .DATA_WIDTH(24),
        .ADDR_WIDTH(8),
        .READ_LATENCY(MEM_READ_LATENCY),
        .INIT_FILE("../rtl/common/wrappers/tile_lookup_pipe_palette_init.hex")
    ) u_palette_rom (
        .clk(clk),
        .rst(rst),
        .addr(palette_mem_addr),
        .rdata(palette_mem_rdata)
    );

    tile_lookup_pipe #(
        .ACTIVE_WIDTH(16),
        .ACTIVE_HEIGHT(16),
        .TILE_WIDTH(8),
        .TILE_HEIGHT(8),
        .TILE_COLUMNS(2),
        .TILE_ROWS(2),
        .MEM_READ_LATENCY(MEM_READ_LATENCY),
        .SIDEBAND_WIDTH(3)
    ) u_tile_lookup_pipe (
        .clk(clk),
        .rst(rst),
        .req_valid(req_valid),
        .req_x(req_x),
        .req_y(req_y),
        .req_scroll_x(req_scroll_x),
        .req_scroll_y(req_scroll_y),
        .req_sideband(req_sideband),
        .char_mem_addr(char_mem_addr),
        .char_mem_rdata(char_mem_rdata),
        .font_mem_addr(font_mem_addr),
        .font_mem_rdata(font_mem_rdata),
        .palette_mem_addr(palette_mem_addr),
        .palette_mem_rdata(palette_mem_rdata),
        .resp_valid(resp_valid),
        .resp_rgb(resp_rgb),
        .resp_sideband(resp_sideband)
    );

endmodule

module tile_lookup_pipe_test_wrapper (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        req_valid,
    input  wire logic [3:0]  req_x,
    input  wire logic [3:0]  req_y,
    input  wire logic [3:0]  req_scroll_x,
    input  wire logic [3:0]  req_scroll_y,
    input  wire logic [2:0]  req_sideband,
    output logic             resp_valid,
    output logic [23:0]      resp_rgb,
    output logic [2:0]       resp_sideband
);

    tile_lookup_pipe_test_wrapper_impl #(
        .MEM_READ_LATENCY(2)
    ) u_impl (
        .clk(clk),
        .rst(rst),
        .req_valid(req_valid),
        .req_x(req_x),
        .req_y(req_y),
        .req_scroll_x(req_scroll_x),
        .req_scroll_y(req_scroll_y),
        .req_sideband(req_sideband),
        .resp_valid(resp_valid),
        .resp_rgb(resp_rgb),
        .resp_sideband(resp_sideband)
    );

endmodule

module tile_lookup_pipe_mem_latency1_test_wrapper (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        req_valid,
    input  wire logic [3:0]  req_x,
    input  wire logic [3:0]  req_y,
    input  wire logic [3:0]  req_scroll_x,
    input  wire logic [3:0]  req_scroll_y,
    input  wire logic [2:0]  req_sideband,
    output logic             resp_valid,
    output logic [23:0]      resp_rgb,
    output logic [2:0]       resp_sideband
);

    tile_lookup_pipe_test_wrapper_impl #(
        .MEM_READ_LATENCY(1)
    ) u_impl (
        .clk(clk),
        .rst(rst),
        .req_valid(req_valid),
        .req_x(req_x),
        .req_y(req_y),
        .req_scroll_x(req_scroll_x),
        .req_scroll_y(req_scroll_y),
        .req_sideband(req_sideband),
        .resp_valid(resp_valid),
        .resp_rgb(resp_rgb),
        .resp_sideband(resp_sideband)
    );

endmodule

module tile_lookup_pipe_mem_latency3_test_wrapper (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        req_valid,
    input  wire logic [3:0]  req_x,
    input  wire logic [3:0]  req_y,
    input  wire logic [3:0]  req_scroll_x,
    input  wire logic [3:0]  req_scroll_y,
    input  wire logic [2:0]  req_sideband,
    output logic             resp_valid,
    output logic [23:0]      resp_rgb,
    output logic [2:0]       resp_sideband
);

    tile_lookup_pipe_test_wrapper_impl #(
        .MEM_READ_LATENCY(3)
    ) u_impl (
        .clk(clk),
        .rst(rst),
        .req_valid(req_valid),
        .req_x(req_x),
        .req_y(req_y),
        .req_scroll_x(req_scroll_x),
        .req_scroll_y(req_scroll_y),
        .req_sideband(req_sideband),
        .resp_valid(resp_valid),
        .resp_rgb(resp_rgb),
        .resp_sideband(resp_sideband)
    );

endmodule

`default_nettype wire
