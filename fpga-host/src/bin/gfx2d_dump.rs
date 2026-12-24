// Temporary helper for scratch verification: dump RTL SDRAM framebuffer bytes
// from the connected iCE Pi Zero board over the UART host-bus path.

use device_runtime::{create_device_runtime, DeviceRuntimeType, StartupReset};
use std::env;
use std::fs::File;
use std::io::Write;

fn parse_hex(text: &str) -> Result<u32, String> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .ok_or_else(|| format!("expected 0x-prefixed hex, got '{text}'"))?;
    u32::from_str_radix(hex, 16).map_err(|e| format!("invalid hex '{text}': {e}"))
}

fn main() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 6 {
        return Err("usage: gfx2d_dump <device> <baud> <address> <size> <output_path>".to_string());
    }
    let device = &args[1];
    let baud: u32 = args[2]
        .parse()
        .map_err(|e| format!("invalid baud '{}': {e}", args[2]))?;
    let address = parse_hex(&args[3])?;
    let size = parse_hex(&args[4])?;
    let output_path = &args[5];

    if !(0x1000_0000..=0x11FF_FFFF).contains(&address) {
        return Err(format!(
            "address 0x{address:08x} is outside on-board RTL SDRAM range 0x10000000-0x11ffffff"
        ));
    }
    address
        .checked_add(size.saturating_sub(1))
        .filter(|end| (0x1000_0000..=0x11FF_FFFF).contains(end))
        .ok_or_else(|| format!("range 0x{address:08x}+0x{size:x} exceeds RTL SDRAM"))?;

    eprintln!("Connecting to {device} at {baud} baud...");
    let runtime_type = DeviceRuntimeType::Fpga {
        device: device.clone(),
        baud,
        startup_reset: StartupReset::None,
    };
    let mut runtime =
        create_device_runtime(runtime_type, None).map_err(|e| format!("connect failed: {e}"))?;

    const CHUNK_BYTES: u32 = 4096;
    let mut all = Vec::with_capacity(size as usize);
    let mut offset = 0u32;
    while offset < size {
        let chunk = CHUNK_BYTES.min(size - offset);
        let chunk_addr = address + offset;
        let data = runtime
            .read_memory_region(chunk_addr, chunk, None)
            .map_err(|e| format!("read failed at 0x{chunk_addr:08x} size 0x{chunk:x}: {e}"))?;
        if data.len() != chunk as usize {
            return Err(format!(
                "short read at 0x{chunk_addr:08x}: got {} bytes, expected {chunk}",
                data.len()
            ));
        }
        eprintln!(
            "read 0x{:08x}..0x{:08x} ({} bytes)",
            chunk_addr,
            chunk_addr + chunk - 1,
            chunk
        );
        all.extend_from_slice(&data);
        offset += chunk;
    }

    let mut file =
        File::create(output_path).map_err(|e| format!("create {output_path} failed: {e}"))?;
    file.write_all(&all)
        .map_err(|e| format!("write {output_path} failed: {e}"))?;
    eprintln!(
        "Dumped {} bytes from 0x{address:08x} to {output_path}",
        all.len()
    );
    Ok(())
}
