`default_nettype none
module pwm_generator_wrapper (
    input wire logic clk,
    input wire logic rst,
    output logic pwm_out
);

    pwm_generator #(
        .CLK_FREQ_HZ(100),
        .PWM_FREQ_HZ(25),
        .DUTY_PERCENT(25)
    ) u_pwm_generator (
        .clk(clk),
        .rst(rst),
        .pwm_out(pwm_out)
    );

endmodule
`default_nettype wire
