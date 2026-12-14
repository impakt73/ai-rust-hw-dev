`default_nettype none
// PWM Generator
// Produces a registered pulse-width-modulated output using an integer
// percentage duty cycle.
//
// Parameters:
//   CLK_FREQ_HZ  - Input clock frequency in Hz
//   PWM_FREQ_HZ  - Desired PWM frequency in Hz
//   DUTY_PERCENT - High-time duty cycle as an integer percentage (0-100)
//
// Interface:
//   clk     - System clock
//   rst     - Synchronous active-high reset
//   pwm_out - Registered PWM output

module pwm_generator #(
    parameter int unsigned CLK_FREQ_HZ = 100_000_000,
    parameter int unsigned PWM_FREQ_HZ = 1_000,
    parameter int unsigned DUTY_PERCENT = 50
) (
    input wire logic clk,
    input wire logic rst,
    output logic pwm_out
);

    localparam longint unsigned PERIOD_CYCLES =
        (64'(CLK_FREQ_HZ) + (64'(PWM_FREQ_HZ) / 64'd2)) / 64'(PWM_FREQ_HZ);
    localparam int unsigned COUNTER_WIDTH = (PERIOD_CYCLES <= 1) ? 1 : $clog2(PERIOD_CYCLES);
    localparam int unsigned COMPARE_WIDTH = COUNTER_WIDTH + 1;
    localparam logic [COUNTER_WIDTH-1:0] PERIOD_COUNT_MAX = COUNTER_WIDTH'(PERIOD_CYCLES - 1);
    localparam longint unsigned DUTY_HIGH_CYCLES =
        ((PERIOD_CYCLES * 64'(DUTY_PERCENT)) + 64'd50) / 64'd100;
    localparam logic [COMPARE_WIDTH-1:0] DUTY_THRESHOLD = COMPARE_WIDTH'(DUTY_HIGH_CYCLES);

    logic [COUNTER_WIDTH-1:0] counter;

    // Parameter validation (simulation only)
    initial begin
        if (CLK_FREQ_HZ == 0) begin
            $fatal(1, "pwm_generator: CLK_FREQ_HZ must be > 0");
        end
        if (PWM_FREQ_HZ == 0) begin
            $fatal(1, "pwm_generator: PWM_FREQ_HZ must be > 0");
        end
        if (DUTY_PERCENT > 100) begin
            $fatal(1, "pwm_generator: DUTY_PERCENT must be <= 100, got %0d", DUTY_PERCENT);
        end
        if (PERIOD_CYCLES < 2) begin
            $fatal(1, "pwm_generator: PWM_FREQ_HZ too high for CLK_FREQ_HZ (period must be >= 2 cycles)");
        end
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            counter <= '0;
            pwm_out <= 1'b0;
        end else begin
            if (counter == PERIOD_COUNT_MAX) begin
                counter <= '0;
            end else begin
                counter <= counter + 1'b1;
            end
            pwm_out <= ({1'b0, counter} < DUTY_THRESHOLD);
        end
    end

endmodule
`default_nettype wire
