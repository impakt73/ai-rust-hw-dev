//! Bidirectional UART integrity benchmark for FPGA targets.
//!
//! Writes pseudorandom data over the host bus and reads it back, verifying
//! every byte. This exercises both host-to-FPGA and FPGA-to-host UART paths
//! through the same protocol used by the normal `fpga-host` commands.

use device_runtime::{create_device_runtime, DeviceRuntimeType, StartupReset};
use std::path::Path;
use std::time::Instant;

/// Host-bus packet framing overhead in bytes (ctrl0, ctrl1, len_m1, addr).
const PACKET_HEADER_BYTES: u64 = 8;
/// UART framing overhead in bits per transmitted byte for standard 8N1 links.
const UART_BITS_PER_BYTE: f64 = 10.0;

/// Run the UART integrity benchmark against an FPGA device.
pub fn run(
    device: &Path,
    baud: u32,
    address: u32,
    size: u32,
    iterations: u32,
) -> Result<(), String> {
    if size == 0 || !size.is_multiple_of(4) {
        return Err(format!(
            "Benchmark size 0x{size:x} must be a non-zero multiple of 4 bytes"
        ));
    }
    if !address.is_multiple_of(4) {
        return Err(format!(
            "Benchmark address 0x{address:08x} must be 4-byte aligned"
        ));
    }
    if address.checked_add(size - 1).is_none() {
        return Err(format!(
            "Benchmark range 0x{address:08x}+0x{size:x} overflows 32-bit address space"
        ));
    }

    println!("Connecting to {} at {} baud...", device.display(), baud);
    let runtime_type = DeviceRuntimeType::Fpga {
        device: device.to_string_lossy().into_owned(),
        baud,
        startup_reset: StartupReset::None,
    };
    let mut runtime = create_device_runtime(runtime_type, None)
        .map_err(|e| format!("Failed to connect to {}: {}", device.display(), e))?;
    println!("Connected to {}", runtime);
    println!(
        "Running UART integrity benchmark: address 0x{address:08x}, {} bytes/iteration, {} iteration(s)",
        size, iterations
    );

    let started = Instant::now();
    let mut total_payload_bytes = 0u64;

    for iteration in 0..iterations {
        let pattern = generate_pattern(address, size, iteration);

        runtime
            .write_memory_region(address, &pattern, None)
            .map_err(|e| format!("Iteration {iteration} write pass failed: {e}"))?;

        let read_back = runtime
            .read_memory_region(address, size, None)
            .map_err(|e| format!("Iteration {iteration} read pass failed: {e}"))?;

        if read_back.len() != pattern.len() {
            return Err(format!(
                "Iteration {iteration} read-back size mismatch: expected {} bytes, got {} bytes",
                pattern.len(),
                read_back.len()
            ));
        }

        if let Some((offset, expected, actual)) = first_mismatch(&pattern, &read_back) {
            return Err(format!(
                "Data integrity failure at iteration {iteration}, offset 0x{offset:x} (address 0x{:08x}): expected 0x{expected:02x}, got 0x{actual:02x}",
                address + offset as u32
            ));
        }

        total_payload_bytes += u64::from(size) * 2;
    }

    let elapsed = started.elapsed();
    let elapsed_secs = elapsed.as_secs_f64();
    let payload_mib_per_sec = total_payload_bytes as f64 / (1024.0 * 1024.0) / elapsed_secs;
    let wire_bytes = u64::from(iterations) * (2 * u64::from(size) + 4 * PACKET_HEADER_BYTES);
    let line_rate_bps = wire_bytes as f64 * UART_BITS_PER_BYTE / elapsed_secs;

    println!(
        "UART benchmark PASSED: {iterations} iteration(s), {total_payload_bytes} payload bytes verified in {:.3}s",
        elapsed_secs
    );
    println!("  Effective payload throughput: {payload_mib_per_sec:.3} MiB/s");
    println!("  Approx. serial line rate: {line_rate_bps:.0} bps (including protocol framing)");
    Ok(())
}

fn generate_pattern(base_addr: u32, size: u32, iteration: u32) -> Vec<u8> {
    let word_count = (size / 4) as usize;
    let mut buffer = Vec::with_capacity(word_count * 4);
    let mut state = base_addr ^ iteration.wrapping_mul(0x9E37_79B9) ^ 0xA5A5_5A5A;
    if state == 0 {
        state = 1;
    }

    for _ in 0..word_count {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        buffer.extend_from_slice(&state.to_le_bytes());
    }

    buffer
}

fn first_mismatch(expected: &[u8], actual: &[u8]) -> Option<(usize, u8, u8)> {
    expected.iter().zip(actual.iter()).enumerate().find_map(
        |(offset, (&expected_byte, &actual_byte))| {
            (expected_byte != actual_byte).then_some((offset, expected_byte, actual_byte))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pattern_is_deterministic_and_differs_between_iterations() {
        let first = generate_pattern(0x7000_0000, 64, 0);
        let first_again = generate_pattern(0x7000_0000, 64, 0);
        let second = generate_pattern(0x7000_0000, 64, 1);

        assert_eq!(first, first_again);
        assert_ne!(first, second);
        assert_eq!(first.len(), 64);
    }

    #[test]
    fn first_mismatch_reports_first_differing_byte() {
        let expected = [0x00, 0x11, 0x22, 0x33];
        let actual = [0x00, 0x11, 0xAA, 0x44];

        assert_eq!(first_mismatch(&expected, &actual), Some((2, 0x22, 0xAA)));
        assert_eq!(first_mismatch(&expected, &expected), None);
    }
}
