`default_nettype none

// iCE Pi Zero clocking for the validated 100 MHz PLL configuration:
//  - out0: 100 MHz 0 deg shared system/SDRAM controller clock
//  - out1: 100 MHz 225 deg forwarded through ODDRX1F (D0=1, D1=0)
//  - out2: 100 MHz 270 deg DQ sample clock
// The CPU, peripherals, host link, LED PWM, PLL-lock synchronizer, and SDRAM
// controller all run from the PLL-derived 100 MHz clock outputs. As on the
// Alchitry Au target, the board 50 MHz `clk` input is only the PLL reference
// and the clock for board button reset conditioning/debounce. The debounced
// board reset directly resets the PLL so lock-loss/restart behaves cleanly.
// reset_clean is asserted while the board reset is active or the synchronized
// PLL lock is low, and soft_rst (the board-level core reset) is ORed into the
// controller/ODDR reset path.
module ecp5_icepi_zero_sdram_clocking (
    input  wire logic        clk,
    input  wire logic        rst_board,
    input  wire logic        soft_rst,
    output logic             sys_clk,
    output logic             sample_clk,
    output logic             sdram_clk,
    output logic             ctrl_rst,
    output logic             reset_clean
);

    // Register the combined reset request locally in the PLL-derived system
    // clock domain to keep the distributed reset sources off the SDRAM
    // clock-domain reset timing path.
    logic combined_rst;
    always_ff @(posedge sys_clk) begin
        combined_rst <= reset_clean | soft_rst;
    end

    logic [3:0] pll_clk_o;
    logic       pll_locked;
    logic       pll_locked_sys_sync;
    logic       ctrl_rst_sync;

    ff_sync #(
        .STAGES(2),
        .WIDTH(1)
    ) pll_locked_sync_inst (
        .clk(sys_clk),
        .rst(1'b0),
        .din(pll_locked),
        .dout(pll_locked_sys_sync)
    );

    ecp5pll #(
        .in_hz(50_000_000),
        .out0_hz(100_000_000),
        .out0_deg(0),
        .out1_hz(100_000_000),
        .out1_deg(225),
        .out2_hz(100_000_000),
        .out2_deg(270),
        .out3_hz(0),
        .reset_en(1),
        .standby_en(0),
        .dynamic_en(0)
    ) pll_inst (
        .clk_i(clk),
        .clk_o(pll_clk_o),
        .reset(rst_board),
        .standby(1'b0),
        .phasesel(2'd1),
        .phasedir(1'b0),
        .phasestep(1'b0),
        .phaseloadreg(1'b0),
        .locked(pll_locked)
    );

    assign sys_clk = pll_clk_o[0];
    assign sample_clk = pll_clk_o[2];
    assign reset_clean = rst_board | ~pll_locked_sys_sync;

    ff_sync #(
        .STAGES(2),
        .WIDTH(1),
        .RESET_VALUE(1'b1)
    ) ctrl_rst_sync_inst (
        .clk(sys_clk),
        .rst(combined_rst),
        .din(1'b0),
        .dout(ctrl_rst_sync)
    );
    assign ctrl_rst = ctrl_rst_sync;

    ODDRX1F sdram_clk_oddr (
        .SCLK(pll_clk_o[1]),
        .RST(combined_rst),
        .D0(1'b1),
        .D1(1'b0),
        .Q(sdram_clk)
    );

endmodule

`default_nettype wire
