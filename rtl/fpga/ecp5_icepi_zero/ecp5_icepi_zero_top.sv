`default_nettype none
// FPGA Top-Level Module for iCE Pi Zero (ECP5-25F)
// Wraps RISC-V CPU with host communication via USB serial

module ecp5_icepi_zero_top #(
    parameter bit ENABLE_M_EXT = 1'b1,
    parameter bit ENABLE_F_EXT = 1'b0,
    parameter int BAUD_RATE = 1_000_000,
    parameter bit SDRAM_USE_PLL = 1'b1,
    parameter int unsigned SDRAM_CHIP_PHASE_DEG = 225,
    parameter int unsigned SDRAM_SAMPLE_PHASE_DEG = 270,
    parameter int unsigned SDRAM_CAS_LATENCY = 3,
    parameter int unsigned SDRAM_EXTRA_READ_LATENCY_CYCLES = 0,
    parameter int unsigned SDRAM_BASE_READ_CAPTURE_STAGES = 0
) (
    input wire logic clk,
    input wire logic rst_n_btn,
    output logic [4:0] led,
    input wire logic usb_rx,
    output logic usb_tx,
    output logic [12:0] sdram_a,
    inout wire logic [15:0] sdram_dq,
    output logic [1:0] sdram_ba,
    output logic [1:0] sdram_dqm,
    output logic sdram_csn,
    output logic sdram_cke,
    output logic sdram_clk,
    output logic sdram_wen,
    output logic sdram_casn,
    output logic sdram_rasn
);
    localparam int unsigned BUTTON_DEBOUNCE_US = 10_000;
    localparam int unsigned SDRAM_CONTROLLER_CLK_FREQ_HZ =
        SDRAM_USE_PLL ? 100_000_000 : 50_000_000;
    localparam int unsigned SDRAM_BASE_ADDR = 32'h1000_0000;
    localparam int unsigned SDRAM_ADDR_SIZE = 32'h0200_0000;

    // iCE Pi Zero board clock is 50 MHz
    logic sys_clk;
    assign sys_clk = clk;
    logic rst_n_btn_sync2;
    logic rst_n_btn_debounced;
    logic rst_board;
    // Keep synchronizer reset deasserted so it can safely sample the async button
    // even while downstream reset is asserted.
    ff_sync #(
        .WIDTH(1)
    ) rst_n_btn_sync_inst (
        .clk(sys_clk),
        .rst(1'b0),
        .din(rst_n_btn),
        .dout(rst_n_btn_sync2)
    );

    debouncer #(
        .CLK_FREQ_HZ(50_000_000),
        .STABLE_TIME_US(BUTTON_DEBOUNCE_US)
    ) rst_n_btn_debouncer_inst (
        .clk(sys_clk),
        .rst(~rst_n_btn_sync2),
        .din(rst_n_btn_sync2),
        .dout(rst_n_btn_debounced)
    );

    assign rst_board = ~rst_n_btn_debounced;

    logic sdram_ctrl_clk;
    logic sdram_sample_clk;
    logic sdram_forwarded_clk;
    logic sdram_ctrl_rst;
    logic board_reset_gated;
    logic pll_locked;

    ecp5_icepi_zero_sdram_clocking #(
        .USE_PLL(SDRAM_USE_PLL),
        .CHIP_CLK_INVERT(1'b0),
        .SAMPLE_CLK_INVERTED(1'b0),
        .CHIP_PHASE_DEG(SDRAM_CHIP_PHASE_DEG),
        .SAMPLE_PHASE_DEG(SDRAM_SAMPLE_PHASE_DEG),
        .DYNAMIC_PHASE_EN(1'b0)
    ) sdram_clocking_inst (
        .clk(sys_clk),
        .rst_board(rst_board),
        .soft_rst(1'b0),
        .phasesel(2'd1),
        .phasedir(1'b0),
        .phasestep(1'b0),
        .phaseloadreg(1'b0),
        .ctrl_clk(sdram_ctrl_clk),
        .sample_clk(sdram_sample_clk),
        .sdram_clk(sdram_forwarded_clk),
        .ctrl_rst(sdram_ctrl_rst),
        .reset_clean(board_reset_gated),
        .pll_locked_out(pll_locked)
    );

    assign sdram_clk = sdram_forwarded_clk;

    logic [7:0] sys_led_out;
    logic sdram_word_rd;
    logic sdram_word_wr;
    logic [23:0] sdram_word_addr;
    logic [31:0] sdram_word_data;
    logic [31:0] sdram_word_q;
    logic sdram_word_busy;

    fpga_common_top #(
        .ENABLE_M_EXT(ENABLE_M_EXT),
        .ENABLE_F_EXT(ENABLE_F_EXT),
        .ENABLE_SDRAM(1'b1),
        .CLK_FREQ_HZ(50_000_000),
        .RESET_CYCLES(50_000_000),
        .BAUD_RATE(BAUD_RATE),
        .SDRAM_BASE_ADDR(SDRAM_BASE_ADDR),
        .SDRAM_ADDR_SIZE(SDRAM_ADDR_SIZE)
    ) fpga_common_top_inst (
        .sys_clk(sys_clk),
        .video_clk(1'b0),
        .audio_clk(1'b0),
        .sdram_clk(sdram_ctrl_clk),
        .rst(board_reset_gated),
        .usb_rx(usb_rx),
        .usb_tx(usb_tx),
        .led_out(),
        .sys_led_out(sys_led_out),
        .rst_core(),
        .gamepad_in(10'b0),
        .ext_cpu_boot(1'b0),
        .ext_cpu_boot_addr(32'h0000_0000),
        .cpu_is_booting(),
        .apf_bridge_addr(32'h0000_0000),
        .apf_bridge_rd(1'b0),
        .apf_bridge_rd_ready(),
        .apf_bridge_wr(1'b0),
        .apf_bridge_wr_ready(),
        .apf_bridge_wr_data(32'h0000_0000),
        .apf_bridge_rd_data(),
        .video_rgb(),
        .video_de(),
        .video_skip(),
        .video_vs(),
        .video_hs(),
        .audio_dac(),
        .audio_lrclk(),
        .sdram_word_rd(sdram_word_rd),
        .sdram_word_wr(sdram_word_wr),
        .sdram_word_addr(sdram_word_addr),
        .sdram_word_data(sdram_word_data),
        .sdram_word_q(sdram_word_q),
        .sdram_word_busy(sdram_word_busy)
    );

    sdram_controller #(
        .CONTROLLER_CLK_FREQ_HZ(SDRAM_CONTROLLER_CLK_FREQ_HZ),
        .CAS_LATENCY(SDRAM_CAS_LATENCY),
        .EXTRA_READ_LATENCY_CYCLES(SDRAM_EXTRA_READ_LATENCY_CYCLES),
        .BASE_READ_CAPTURE_STAGES(SDRAM_BASE_READ_CAPTURE_STAGES),
        .INIT_DELAY_US(200),
        .BANK_ADDR_BITS(2),
        .ROW_ADDR_BITS(13),
        .COL_WORD_BITS(8),
        .USE_EXTENDED_MODE_REG(1'b0),
        .INIT_REFRESH_COUNT(8),
        .INIT_DQM_HIGH(1'b1),
        .AUTO_PRECHARGE_LAST(1'b1),
        .T_RAS_NS(42),
        .T_RC_NS(60)
    ) sdram_controller_inst (
        .controller_clk(sdram_ctrl_clk),
        .sample_clk(sdram_sample_clk),
        .rst(sdram_ctrl_rst),
        .phy_cke(sdram_cke),
        .phy_cas(sdram_casn),
        .phy_ras(sdram_rasn),
        .phy_we(sdram_wen),
        .phy_ba(sdram_ba),
        .phy_a(sdram_a),
        .phy_dq(sdram_dq),
        .phy_dqm(sdram_dqm),
        .word_rd(sdram_word_rd),
        .word_wr(sdram_word_wr),
        .word_addr(sdram_word_addr),
        .word_data(sdram_word_data),
        .word_q(sdram_word_q),
        .word_busy(sdram_word_busy)
    );

    assign sdram_csn = 1'b0;

    logic led_pwm_gate;

    pwm_generator #(
        .CLK_FREQ_HZ(50_000_000),
        .PWM_FREQ_HZ(100_000),
        .DUTY_PERCENT(5)
    ) led_pwm_generator_inst (
        .clk(sys_clk),
        .rst(board_reset_gated),
        .pwm_out(led_pwm_gate)
    );

    assign led = sys_led_out[4:0] & {5{led_pwm_gate}};

endmodule
`default_nettype wire
