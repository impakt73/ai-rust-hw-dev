`default_nettype none

// Reusable iCE Pi Zero SDRAM clocking block extracted from the validated
// SDRAM P0/P1 probe design:
//  - USE_PLL=0: P0-style direct 50 MHz controller/sample clock and forwarded
//    clock through ODDRX1F (D0=0, D1=1 with CHIP_CLK_INVERT=0).
//  - USE_PLL=1: 50 MHz -> 100 MHz ECP5 PLL with the validated fixed defaults
//    out0=100 MHz 0 deg (controller), out1=100 MHz CHIP_PHASE_DEG (forwarded
//    through ODDRX1F with D0=1, D1=0), out2=100 MHz SAMPLE_PHASE_DEG (sample).
// Reset/PLL-lock gating mirrors the P1 probe: reset_clean is asserted while
// the board reset is active or the synchronized PLL lock is low, and the
// controller-domain reset is synchronized into ctrl_clk.
module ecp5_icepi_zero_sdram_clocking #(
    parameter bit USE_PLL = 1'b1,
    parameter bit CHIP_CLK_INVERT = 1'b0,
    parameter bit SAMPLE_CLK_INVERTED = 1'b0,
    parameter int unsigned CHIP_PHASE_DEG = 225,
    parameter int unsigned SAMPLE_PHASE_DEG = 270,
    parameter bit DYNAMIC_PHASE_EN = 1'b0
) (
    input  wire logic        clk,
    input  wire logic        rst_board,
    input  wire logic        soft_rst,
    input  wire logic [1:0]  phasesel,
    input  wire logic        phasedir,
    input  wire logic        phasestep,
    input  wire logic        phaseloadreg,
    output logic             ctrl_clk,
    output logic             sample_clk,
    output logic             sdram_clk,
    output logic             ctrl_rst,
    output logic             reset_clean,
    output logic             pll_locked_out
);

    logic combined_rst;

    assign combined_rst = reset_clean | soft_rst;

    generate
        if (!USE_PLL) begin : gen_direct_clocking
            assign ctrl_clk = clk;
            assign sample_clk = SAMPLE_CLK_INVERTED ? ~clk : clk;
            assign ctrl_rst = combined_rst;
            assign reset_clean = rst_board;
            assign pll_locked_out = 1'b1;

            ODDRX1F sdram_clk_oddr (
                .SCLK(clk),
                .RST(combined_rst),
                .D0(CHIP_CLK_INVERT ? 1'b1 : 1'b0),
                .D1(CHIP_CLK_INVERT ? 1'b0 : 1'b1),
                .Q(sdram_clk)
            );
        end else begin : gen_pll_clocking
            logic [3:0] pll_clk_o;
            logic pll_locked;
            logic pll_locked_board_sync;
            logic ctrl_rst_sync;

            ff_sync #(
                .STAGES(2),
                .WIDTH(1)
            ) pll_locked_sync_inst (
                .clk(clk),
                .rst(1'b0),
                .din(pll_locked),
                .dout(pll_locked_board_sync)
            );

            ecp5pll #(
                .in_hz(50_000_000),
                .out0_hz(100_000_000),
                .out0_deg(0),
                .out1_hz(100_000_000),
                .out1_deg(CHIP_PHASE_DEG),
                .out2_hz(100_000_000),
                .out2_deg(SAMPLE_PHASE_DEG),
                .out3_hz(0),
                .dynamic_en(DYNAMIC_PHASE_EN ? 1 : 0)
            ) pll_inst (
                .clk_i(clk),
                .clk_o(pll_clk_o),
                .reset(1'b0),
                .standby(1'b0),
                .phasesel(phasesel),
                .phasedir(phasedir),
                .phasestep(phasestep),
                .phaseloadreg(phaseloadreg),
                .locked(pll_locked)
            );

            assign ctrl_clk = pll_clk_o[0];
            assign sample_clk =
                SAMPLE_CLK_INVERTED ? ~pll_clk_o[2] : pll_clk_o[2];
            assign reset_clean = rst_board | ~pll_locked_board_sync;
            assign pll_locked_out = pll_locked_board_sync;

            ff_sync #(
                .STAGES(2),
                .WIDTH(1),
                .RESET_VALUE(1'b1)
            ) ctrl_rst_sync_inst (
                .clk(ctrl_clk),
                .rst(combined_rst),
                .din(1'b0),
                .dout(ctrl_rst_sync)
            );
            assign ctrl_rst = ctrl_rst_sync;

            ODDRX1F sdram_clk_oddr (
                .SCLK(pll_clk_o[1]),
                .RST(combined_rst),
                .D0(CHIP_CLK_INVERT ? 1'b0 : 1'b1),
                .D1(CHIP_CLK_INVERT ? 1'b1 : 1'b0),
                .Q(sdram_clk)
            );
        end
    endgenerate

endmodule

`default_nettype wire
