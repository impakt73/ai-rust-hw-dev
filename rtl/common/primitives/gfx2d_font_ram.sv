`default_nettype none
// GFX2D Font RAM
//
// 16 KiB font bitmap RAM (8-bit per pixel) with a local registered write port.
// Each physical font copy stages its own write controls so the MMIO decode
// logic only drives three local register inputs instead of the full 24-block
// BRAM write cone directly.
//
// Read timing (3 cycles):
//   - For Yosys/ECP5 synthesis the memory is mapped onto eight 2048x9 DP16KD
//     blocks per copy using the BRAM output pipeline register (REGMODE=OUTREG)
//     so the long memory-array clock-to-out path is isolated from the depth
//     mux, followed by a local output register for the bank mux. A delayed
//     bank-select register aligns the mux select with the bank data.
//   - For simulation and other synthesis targets the behavioral sync_dpram
//     plus a local output register provides the same 3-cycle read latency.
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

`ifdef YOSYS
    localparam int unsigned BANK_ADDR_WIDTH = 11;
    localparam int unsigned BANK_SEL_WIDTH = ADDR_WIDTH - BANK_ADDR_WIDTH;
    localparam int unsigned BANK_COUNT = 1 << BANK_SEL_WIDTH;

`ifndef SYNTHESIS
    initial begin
        if ((ADDR_WIDTH != 14) || (DATA_WIDTH != 8)) begin
            $fatal(1, "gfx2d_font_ram ECP5 mapping requires ADDR_WIDTH=14, DATA_WIDTH=8");
        end
    end
`endif

    logic [DATA_WIDTH-1:0] bank_rdata [0:BANK_COUNT-1];
    logic [BANK_SEL_WIDTH-1:0] raddr_hi_d1;
    logic [BANK_SEL_WIDTH-1:0] raddr_hi_d2;

    always_ff @(posedge clk) begin
        raddr_hi_d1 <= raddr[ADDR_WIDTH-1:BANK_ADDR_WIDTH];
        raddr_hi_d2 <= raddr_hi_d1;
    end

    generate
        for (genvar bank = 0; bank < BANK_COUNT; bank++) begin : gen_banks
            logic bank_we;
            logic bank_ce;
            logic [8:0] bank_dout;

            assign bank_we = we_q && (waddr_q[ADDR_WIDTH-1:BANK_ADDR_WIDTH] == BANK_SEL_WIDTH'(bank));
            assign bank_ce = 1'b1;

            DP16KD #(
                .DATA_WIDTH_A(9),
                .DATA_WIDTH_B(9),
                .REGMODE_A("NOREG"),
                .REGMODE_B("OUTREG"),
                .RESETMODE("SYNC"),
                .ASYNC_RESET_RELEASE("SYNC"),
                .CSDECODE_A("0b000"),
                .CSDECODE_B("0b000"),
                .WRITEMODE_A("NORMAL"),
                .WRITEMODE_B("NORMAL"),
                .GSR("DISABLED")
            ) u_bram (
                .CLKA(clk),
                .CEA(bank_ce),
                .OCEA(1'b1),
                .WEA(bank_we),
                .RSTA(1'b0),
                .CSA2(1'b0),
                .CSA1(1'b0),
                .CSA0(1'b0),
                .ADA13(waddr_q[10]),
                .ADA12(waddr_q[9]),
                .ADA11(waddr_q[8]),
                .ADA10(waddr_q[7]),
                .ADA9(waddr_q[6]),
                .ADA8(waddr_q[5]),
                .ADA7(waddr_q[4]),
                .ADA6(waddr_q[3]),
                .ADA5(waddr_q[2]),
                .ADA4(waddr_q[1]),
                .ADA3(waddr_q[0]),
                .ADA2(1'b0),
                .ADA1(1'b0),
                .ADA0(1'b0),
                .DIA17(1'b0),
                .DIA16(1'b0),
                .DIA15(1'b0),
                .DIA14(1'b0),
                .DIA13(1'b0),
                .DIA12(1'b0),
                .DIA11(1'b0),
                .DIA10(1'b0),
                .DIA9(1'b0),
                .DIA8(1'b0),
                .DIA7(wdata_q[7]),
                .DIA6(wdata_q[6]),
                .DIA5(wdata_q[5]),
                .DIA4(wdata_q[4]),
                .DIA3(wdata_q[3]),
                .DIA2(wdata_q[2]),
                .DIA1(wdata_q[1]),
                .DIA0(wdata_q[0]),
                .DOA17(),
                .DOA16(),
                .DOA15(),
                .DOA14(),
                .DOA13(),
                .DOA12(),
                .DOA11(),
                .DOA10(),
                .DOA9(),
                .DOA8(),
                .DOA7(),
                .DOA6(),
                .DOA5(),
                .DOA4(),
                .DOA3(),
                .DOA2(),
                .DOA1(),
                .DOA0(),
                .DOB17(),
                .DOB16(),
                .DOB15(),
                .DOB14(),
                .DOB13(),
                .DOB12(),
                .DOB11(),
                .DOB10(),
                .DOB9(),
                .DOB8(),
                .DOB7(bank_dout[7]),
                .DOB6(bank_dout[6]),
                .DOB5(bank_dout[5]),
                .DOB4(bank_dout[4]),
                .DOB3(bank_dout[3]),
                .DOB2(bank_dout[2]),
                .DOB1(bank_dout[1]),
                .DOB0(bank_dout[0]),
                .CLKB(clk),
                .CEB(bank_ce),
                .OCEB(1'b1),
                .WEB(1'b0),
                .RSTB(1'b0),
                .CSB2(1'b0),
                .CSB1(1'b0),
                .CSB0(1'b0),
                .ADB13(raddr[10]),
                .ADB12(raddr[9]),
                .ADB11(raddr[8]),
                .ADB10(raddr[7]),
                .ADB9(raddr[6]),
                .ADB8(raddr[5]),
                .ADB7(raddr[4]),
                .ADB6(raddr[3]),
                .ADB5(raddr[2]),
                .ADB4(raddr[1]),
                .ADB3(raddr[0]),
                .ADB2(1'b0),
                .ADB1(1'b0),
                .ADB0(1'b0),
                .DIB17(1'b0),
                .DIB16(1'b0),
                .DIB15(1'b0),
                .DIB14(1'b0),
                .DIB13(1'b0),
                .DIB12(1'b0),
                .DIB11(1'b0),
                .DIB10(1'b0),
                .DIB9(1'b0),
                .DIB8(1'b0),
                .DIB7(1'b0),
                .DIB6(1'b0),
                .DIB5(1'b0),
                .DIB4(1'b0),
                .DIB3(1'b0),
                .DIB2(1'b0),
                .DIB1(1'b0),
                .DIB0(1'b0)
            );

            assign bank_rdata[bank] = bank_dout[7:0];
        end
    endgenerate

    logic [DATA_WIDTH-1:0] bank_muxed_rdata;

    always_ff @(posedge clk) begin
        rdata <= bank_muxed_rdata;
    end

    assign bank_muxed_rdata = bank_rdata[raddr_hi_d2];
`else
    logic [DATA_WIDTH-1:0] ram_rdata;

    sync_dpram #(
        .DATA_WIDTH(DATA_WIDTH),
        .ADDR_WIDTH(ADDR_WIDTH)
    ) u_font_ram (
        .wclk(clk),
        .rclk(clk),
        .we(we_q),
        .waddr(waddr_q),
        .wdata(wdata_q),
        .raddr(raddr),
        .rdata(ram_rdata)
    );

    always_ff @(posedge clk) begin
        rdata <= ram_rdata;
    end
`endif

endmodule
`default_nettype wire
