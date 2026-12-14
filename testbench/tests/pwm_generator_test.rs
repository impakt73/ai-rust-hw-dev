use riscv_core::{create_pwm_generator_runtime, PwmGeneratorWrapper};

use riscv_core::AsDynamicVerilatedModel;

fn clock_cycle(dut: &mut PwmGeneratorWrapper) {
    dut.clk = 0;
    dut.eval();
    dut.clk = 1;
    dut.eval();
    dut.clk = 0;
    dut.eval();
}

#[test]
fn test_pwm_output_stays_low_during_reset() {
    let runtime = create_pwm_generator_runtime().expect("Failed to create pwm_generator runtime");
    let mut dut = runtime
        .create_model_simple::<PwmGeneratorWrapper>()
        .expect("Failed to create pwm_generator model");

    dut.rst = 1;
    for _ in 0..4 {
        clock_cycle(&mut dut);
        assert_eq!(
            dut.pwm_out, 0,
            "pwm_out must stay low while reset is asserted"
        );
    }
}

#[test]
fn test_pwm_output_duty_cycle() {
    let runtime = create_pwm_generator_runtime().expect("Failed to create pwm_generator runtime");
    let mut dut = runtime
        .create_model_simple::<PwmGeneratorWrapper>()
        .expect("Failed to create pwm_generator model");

    // Wrapper parameters: CLK_FREQ_HZ=100, PWM_FREQ_HZ=25 => 4-cycle period,
    // DUTY_PERCENT=25 => one high cycle per period.
    const TEST_CYCLES: u64 = 400;

    dut.rst = 1;
    clock_cycle(&mut dut);
    dut.rst = 0;

    let mut high_cycles = 0u64;
    for _ in 0..TEST_CYCLES {
        clock_cycle(&mut dut);
        high_cycles += u64::from(dut.pwm_out);
    }

    assert_eq!(
        high_cycles,
        TEST_CYCLES / 4,
        "pwm_out must be high for 25% of cycles"
    );
}
