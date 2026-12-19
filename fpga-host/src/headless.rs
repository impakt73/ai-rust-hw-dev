//! Non-interactive/headless FPGA execution mode.
//!
//! Connects to an FPGA device runtime, loads an ELF, boots the CPU at the ELF
//! entry point, and waits for a CPU halt or tohost termination event without
//! initializing the ratatui terminal UI.

use crate::app::create_fifo_device;
use bus_shared::{AccessSize, BusRequest};
use device_runtime::{
    create_device_runtime, BusEvent, DeviceRuntime, DeviceRuntimeType, ResetKind, StartupReset,
};
use riscv_shared::bus::{
    sysctrl_status_addr, SYSCTRL_STATUS_CPU_BOOTING, SYSCTRL_STATUS_CPU_HALTED,
};
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Interval between host-side CPU status polls while waiting for completion.
const STATUS_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Timeout for one-off host requests outside the main execution wait loop.
const CONTROL_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Timeout for verifying that a reset restored the CPU boot-wait state.
const BOOT_STATE_TIMEOUT: Duration = Duration::from_secs(5);

/// Interval between CPU status polls while waiting for boot-wait state.
const BOOT_STATUS_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Run an ELF in headless mode until the CPU halts or reports tohost termination.
pub fn run(device: &Path, baud: u32, elf_path: &Path, timeout: Duration) -> Result<(), String> {
    println!("Connecting to {} at {} baud...", device.display(), baud);

    let (fifo_reg, fifo_rx) = create_fifo_device();
    let runtime_type = DeviceRuntimeType::Fpga {
        device: device.to_string_lossy().into_owned(),
        baud,
        startup_reset: StartupReset::None,
    };
    let mut runtime = create_device_runtime(runtime_type, Some(vec![fifo_reg]))
        .map_err(|e| format!("Failed to connect to {}: {}", device.display(), e))?;
    println!("Connected to {}", runtime);

    let entry = runtime
        .load_elf(elf_path)
        .map_err(|e| format!("Failed to load ELF {}: {}", elf_path.display(), e))?;
    println!(
        "Loaded ELF {} (entry point 0x{:08x})",
        elf_path.display(),
        entry
    );

    ensure_cpu_ready_to_boot(runtime.as_mut(), &fifo_rx)?;

    // Discard any stale events queued before the new program was booted.
    drain_events(runtime.as_mut())?;

    runtime
        .boot_cpu(entry)
        .map_err(|e| format!("Failed to boot CPU at 0x{entry:08x}: {e}"))?;
    println!("CPU booted at 0x{entry:08x}");

    wait_for_completion(runtime.as_mut(), &fifo_rx, timeout)
}

fn ensure_cpu_ready_to_boot(
    runtime: &mut dyn DeviceRuntime,
    fifo_rx: &mpsc::Receiver<String>,
) -> Result<(), String> {
    let status = read_status_once(runtime, fifo_rx, CONTROL_REQUEST_TIMEOUT)?;
    if (status & SYSCTRL_STATUS_CPU_BOOTING) != 0 {
        println!("CPU ready to boot (STATUS=0x{status:08x})");
        return Ok(());
    }

    println!("CPU not in boot-wait state (STATUS=0x{status:08x}); attempting CPU reset");
    let cpu_reset_error = match runtime.reset(ResetKind::Cpu) {
        Ok(()) => match wait_for_cpu_booting(runtime, fifo_rx, BOOT_STATE_TIMEOUT) {
            Ok(Some(status)) => {
                println!("CPU reset verified (STATUS=0x{status:08x})");
                return Ok(());
            }
            Ok(None) => format!(
                "CPU reset did not restore boot-wait state within {}s",
                BOOT_STATE_TIMEOUT.as_secs()
            ),
            Err(e) => format!("Failed to verify CPU reset: {e}"),
        },
        Err(e) => format!("CPU reset failed: {e}"),
    };

    println!("{cpu_reset_error}; falling back to full system reset");
    runtime
        .reset(ResetKind::System)
        .map_err(|e| format!("{cpu_reset_error}; full system reset failed: {e}"))?;

    match wait_for_cpu_booting(runtime, fifo_rx, BOOT_STATE_TIMEOUT) {
        Ok(Some(status)) => {
            println!("System reset verified (STATUS=0x{status:08x})");
            Ok(())
        }
        Ok(None) => Err(format!(
            "{cpu_reset_error}; full system reset did not restore boot-wait state within {}s",
            BOOT_STATE_TIMEOUT.as_secs()
        )),
        Err(e) => Err(format!(
            "{cpu_reset_error}; failed to verify full system reset: {e}"
        )),
    }
}

fn wait_for_cpu_booting(
    runtime: &mut dyn DeviceRuntime,
    fifo_rx: &mpsc::Receiver<String>,
    timeout: Duration,
) -> Result<Option<u32>, String> {
    let start = Instant::now();
    loop {
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(None);
        }

        let status = read_status_once(runtime, fifo_rx, remaining.min(CONTROL_REQUEST_TIMEOUT))?;
        if (status & SYSCTRL_STATUS_CPU_BOOTING) != 0 {
            return Ok(Some(status));
        }

        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(None);
        }
        std::thread::sleep(BOOT_STATUS_POLL_INTERVAL.min(remaining));
    }
}

fn read_status_once(
    runtime: &mut dyn DeviceRuntime,
    fifo_rx: &mpsc::Receiver<String>,
    timeout: Duration,
) -> Result<u32, String> {
    let status_addr = sysctrl_status_addr();
    runtime
        .send_host_request(BusRequest::read(status_addr, AccessSize::Word))
        .map_err(|e| format!("Failed to send CPU status request: {e}"))?;

    let start = Instant::now();
    loop {
        drain_fifo(fifo_rx);

        if start.elapsed() >= timeout {
            return Err(format!(
                "Timed out waiting for CPU status response after {}s",
                timeout.as_secs()
            ));
        }

        match runtime
            .poll()
            .map_err(|e| format!("Device error while reading CPU status: {e}"))?
        {
            Some(BusEvent::HostReadResponse { addr, data, .. })
                if addr == status_addr && !runtime.has_pending_host_request() =>
            {
                return Ok(data);
            }
            Some(BusEvent::HostRequestTimeout { addr, .. }) if addr == status_addr => {
                return Err(format!(
                    "Timed out reading CPU status at address 0x{status_addr:08x}"
                ));
            }
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
}

fn drain_events(runtime: &mut dyn DeviceRuntime) -> Result<(), String> {
    while runtime
        .poll()
        .map_err(|e| format!("Device error: {e}"))?
        .is_some()
    {}
    Ok(())
}

fn wait_for_completion(
    runtime: &mut dyn DeviceRuntime,
    fifo_rx: &mpsc::Receiver<String>,
    timeout: Duration,
) -> Result<(), String> {
    let status_addr = sysctrl_status_addr();
    let start = Instant::now();
    let mut next_status_poll = Instant::now();
    let mut status_request_pending = false;
    let mut last_status = None;

    loop {
        drain_fifo(fifo_rx);

        if start.elapsed() >= timeout {
            let status_detail = match last_status {
                Some(status) => format!(" (last STATUS=0x{status:08x})"),
                None => String::new(),
            };
            return Err(format!(
                "Timed out after {}s waiting for CPU halt or tohost termination{}",
                timeout.as_secs(),
                status_detail
            ));
        }

        let processed_event = match runtime
            .poll()
            .map_err(|e| format!("Device error while waiting for completion: {e}"))?
        {
            Some(BusEvent::TohostTermination { value }) => {
                println!("Tohost termination (value: 0x{value:08x})");
                return Ok(());
            }
            Some(BusEvent::HostReadResponse { addr, data, .. })
                if addr == status_addr && !runtime.has_pending_host_request() =>
            {
                status_request_pending = false;
                last_status = Some(data);
                if (data & SYSCTRL_STATUS_CPU_HALTED) != 0 {
                    println!("CPU halted (STATUS=0x{data:08x})");
                    return Ok(());
                }
                true
            }
            Some(BusEvent::HostRequestTimeout { addr, timeout }) => {
                return Err(format!(
                    "Host request timed out after {}ms at address 0x{addr:08x}",
                    timeout.as_millis()
                ));
            }
            Some(_) => true,
            None => false,
        };

        if !status_request_pending && Instant::now() >= next_status_poll {
            runtime
                .send_host_request(BusRequest::read(status_addr, AccessSize::Word))
                .map_err(|e| format!("Failed to send CPU status request: {e}"))?;
            status_request_pending = true;
            next_status_poll = Instant::now() + STATUS_POLL_INTERVAL;
        }

        if status_request_pending || !processed_event {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn drain_fifo(fifo_rx: &mpsc::Receiver<String>) {
    while let Ok(line) = fifo_rx.try_recv() {
        println!("{line}");
    }
}
