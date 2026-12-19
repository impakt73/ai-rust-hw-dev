//! FPGA Host Interface
//!
//! This binary provides a host interface for communicating with a RISC-V CPU
//! via a device runtime. It features an interactive TUI with a scrolling log
//! view, command shell, and dynamic device connection management.

mod app;
mod headless;
mod shell;
mod ui;

use app::{create_fifo_device, format_timeout_duration, App};
use clap::{Parser, Subcommand};
use crossterm::event::{self, Event};
use device_runtime::{create_device_runtime, BusEvent, DeviceRuntimeType, SimDeviceRuntimeArgs};
use ratatui::DefaultTerminal;
use std::io;
use std::panic;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(author, version, about = "FPGA Host Interface for RISC-V CPU")]
struct Args {
    /// Device runtime configuration (auto-connect on startup)
    #[command(subcommand)]
    runtime: Option<RuntimeArgs>,

    /// Path to the RISC-V ELF executable to load
    /// If provided, auto-load on startup
    #[arg(short, long)]
    elf: Option<PathBuf>,

    /// Enable verbose logging (debug level)
    #[arg(short, long)]
    verbose: bool,
}

const SIM_TRACE_CALLBACK: device_runtime::SimInstructionTraceCallback =
    |trace| log::info!("SIM TRACE: {}", trace);

#[derive(Debug, Subcommand)]
enum RuntimeArgs {
    /// Connect to an FPGA over a serial link
    Fpga {
        /// Path to the device (e.g., /dev/ttyUSB0)
        #[arg(short = 'd', long)]
        device: PathBuf,

        /// Baud rate for device communication
        #[arg(short, long, default_value_t = 1_000_000, value_parser = clap::value_parser!(u32).range(1..))]
        baud: u32,
    },
    /// Use the software simulator
    Sim {
        /// Enable instruction trace callback logging.
        #[arg(long)]
        trace: bool,
        /// Optional VCD output path.
        #[arg(long)]
        vcd: Option<PathBuf>,
        /// Fixed simulator memory latency in cycles.
        #[arg(long, default_value_t = 0)]
        memory_latency_cycles: u32,
    },
    /// Run an ELF on an FPGA without the interactive TUI
    Run {
        /// Path to the device (e.g., /dev/ttyUSB0)
        #[arg(short = 'd', long)]
        device: PathBuf,

        /// Baud rate for device communication
        #[arg(short, long, default_value_t = 1_000_000, value_parser = clap::value_parser!(u32).range(1..))]
        baud: u32,

        /// Path to the RISC-V ELF executable to load and run
        #[arg(short, long)]
        elf: PathBuf,

        /// Timeout in seconds waiting for CPU halt or tohost termination
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..))]
        timeout: u64,
    },
}

fn main() -> io::Result<()> {
    // Parse CLI arguments
    let args = Args::parse();

    // Handle headless mode before any terminal/TUI initialization.
    if let Some(RuntimeArgs::Run {
        device,
        baud,
        elf,
        timeout,
    }) = &args.runtime
    {
        let exit_code = match headless::run(device, *baud, elf, Duration::from_secs(*timeout)) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("fpga-host run error: {e}");
                1
            }
        };
        std::process::exit(exit_code);
    }

    // Set up panic hook to restore terminal on panic
    let original_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic_info| {
        // Attempt to restore terminal before displaying panic
        ratatui::restore();
        original_hook(panic_info);
    }));

    // Initialize terminal (switches to alternate screen)
    let terminal = ratatui::init();

    // Run the application
    let result = run_app(terminal, args);

    // Restore terminal to normal state
    ratatui::restore();

    result
}

/// Main application loop
fn run_app(mut terminal: DefaultTerminal, args: Args) -> io::Result<()> {
    let mut app = App::new();

    // Apply verbose mode from CLI args
    app.set_verbose(args.verbose);

    // Welcome messages
    app.add_log(log::Level::Info, "FPGA Host Interface started".to_string());
    app.add_log(
        log::Level::Info,
        "Type 'help' for available commands".to_string(),
    );

    // Handle CLI-provided device connection
    if let Some(runtime_args) = args.runtime {
        let runtime_type = match runtime_args {
            RuntimeArgs::Fpga { device, baud } => DeviceRuntimeType::Fpga {
                device: device.to_string_lossy().to_string(),
                baud,
                startup_reset: device_runtime::StartupReset::None,
            },
            RuntimeArgs::Sim {
                trace,
                vcd,
                memory_latency_cycles,
            } => DeviceRuntimeType::Sim {
                args: SimDeviceRuntimeArgs {
                    vcd_path: vcd.map(|path| path.to_string_lossy().to_string()),
                    instruction_trace_callback: if trace {
                        Some(SIM_TRACE_CALLBACK)
                    } else {
                        None
                    },
                    memory_latency_cycles,
                },
            },
            RuntimeArgs::Run { .. } => {
                unreachable!("headless run mode is handled before TUI initialization")
            }
        };
        let (fifo_reg, fifo_rx) = create_fifo_device();
        match create_device_runtime(runtime_type, Some(vec![fifo_reg])) {
            Ok(runtime) => {
                let description = runtime.to_string();
                app.add_log(log::Level::Info, format!("Connected to {}", description));
                app.fifo_line_rx = Some(fifo_rx);
                app.device_runtime = Some(runtime);
            }
            Err(e) => {
                app.add_log(log::Level::Error, format!("Failed to connect: {}", e));
            }
        }
    }

    // Handle CLI-provided ELF file (requires an active device connection)
    if let Some(ref elf_path) = args.elf {
        if let Some(ref mut runtime) = app.device_runtime {
            match runtime.load_elf(elf_path) {
                Ok(entry) => {
                    app.last_entry_point = Some(entry);
                    app.add_log(
                        log::Level::Info,
                        format!(
                            "Loaded ELF: {} (entry: 0x{:08x})",
                            elf_path.display(),
                            entry
                        ),
                    );
                }
                Err(e) => {
                    app.add_log(log::Level::Error, format!("Failed to load ELF: {}", e));
                }
            }
        } else {
            app.add_log(
                log::Level::Error,
                "Cannot load ELF: no device connected. Connect first, then load ELF.".to_string(),
            );
        }
    }

    // Main event loop
    loop {
        // Draw UI
        terminal.draw(|frame| ui::render(frame, &app))?;

        // Handle input events (with timeout for device polling)
        if event::poll(Duration::from_millis(10))? {
            if let Event::Key(key) = event::read()? {
                app.handle_key_event(key);
            }
        }

        // Poll device runtime if connected
        let mut should_disconnect = false;

        if let Some(ref mut runtime) = app.device_runtime {
            match runtime.poll() {
                Ok(Some(event)) => {
                    match &event {
                        BusEvent::Read { .. } | BusEvent::Write { .. } => {
                            // CPU-initiated transaction
                            app.log_bus_event(&event);
                            app.request_count += 1;
                        }
                        BusEvent::HostReadResponse {
                            addr, data, size, ..
                        } => {
                            // Host-initiated read response
                            app.log_host_read_response(*addr, *data, *size);
                        }
                        BusEvent::HostWriteResponse { addr, wdata, size } => {
                            // Host-initiated write response - log with request details
                            app.log_host_write_response(*addr, *wdata, *size);
                        }
                        BusEvent::HostRequestTimeout { addr, timeout } => {
                            // Host request timed out - emit warning in TUI
                            app.add_log(
                                log::Level::Warn,
                                format!(
                                    "Host request timed out after {} for address 0x{:08x}. Resetting host bus handler.",
                                    format_timeout_duration(*timeout),
                                    addr
                                ),
                            );
                        }
                        BusEvent::TohostTermination { value } => {
                            app.add_log(
                                log::Level::Info,
                                format!("Tohost termination detected (value: 0x{:08x})", value),
                            );
                        }
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    // Check if this is a fatal error (e.g., device disconnected)
                    if e.is_fatal() {
                        app.add_log(log::Level::Error, format!("Device connection lost: {}", e));
                        should_disconnect = true;
                    } else {
                        app.add_log(log::Level::Error, format!("Device runtime error: {}", e));
                    }
                }
            }
        }

        // Handle fatal device errors by disconnecting (outside the borrow)
        if should_disconnect {
            if let Some(runtime) = app.device_runtime.take() {
                let device = runtime.to_string();
                drop(runtime);
                app.fifo_line_rx = None;
                app.add_log(
                    log::Level::Warn,
                    format!("Disconnected from {} due to device error", device),
                );
            }
        }

        // Drain any lines printed by the CPU program via the FIFO
        app.poll_fifo();

        // Check exit condition
        if app.should_quit {
            break;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_headless_run_defaults() {
        let args = Args::try_parse_from([
            "fpga-host",
            "run",
            "--device",
            "/dev/ttyUSB0",
            "--elf",
            "test.elf",
        ])
        .expect("run arguments should parse");

        assert!(!args.verbose);
        assert!(args.elf.is_none());
        match args.runtime {
            Some(RuntimeArgs::Run {
                device,
                baud,
                elf,
                timeout,
            }) => {
                assert_eq!(device, PathBuf::from("/dev/ttyUSB0"));
                assert_eq!(baud, 1_000_000);
                assert_eq!(elf, PathBuf::from("test.elf"));
                assert_eq!(timeout, 60);
            }
            other => panic!("expected run subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parse_headless_run_with_options() {
        let args = Args::try_parse_from([
            "fpga-host",
            "run",
            "--device",
            "/dev/ttyACM1",
            "--baud",
            "115200",
            "--elf",
            "/tmp/program.elf",
            "--timeout",
            "5",
        ])
        .expect("run arguments with options should parse");

        match args.runtime {
            Some(RuntimeArgs::Run {
                device,
                baud,
                elf,
                timeout,
            }) => {
                assert_eq!(device, PathBuf::from("/dev/ttyACM1"));
                assert_eq!(baud, 115_200);
                assert_eq!(elf, PathBuf::from("/tmp/program.elf"));
                assert_eq!(timeout, 5);
            }
            other => panic!("expected run subcommand, got {other:?}"),
        }
    }

    #[test]
    fn parse_headless_run_requires_device_and_elf() {
        assert!(Args::try_parse_from(["fpga-host", "run", "--elf", "test.elf"]).is_err());
        assert!(Args::try_parse_from(["fpga-host", "run", "--device", "/dev/ttyUSB0"]).is_err());
    }

    #[test]
    fn parse_headless_run_rejects_invalid_baud_and_timeout() {
        assert!(Args::try_parse_from([
            "fpga-host",
            "run",
            "--device",
            "/dev/ttyUSB0",
            "--baud",
            "0",
            "--elf",
            "test.elf",
        ])
        .is_err());

        assert!(Args::try_parse_from([
            "fpga-host",
            "run",
            "--device",
            "/dev/ttyUSB0",
            "--elf",
            "test.elf",
            "--timeout",
            "0",
        ])
        .is_err());
    }

    #[test]
    fn parse_interactive_fpga_subcommand_unchanged() {
        let args = Args::try_parse_from([
            "fpga-host",
            "fpga",
            "--device",
            "/dev/ttyUSB0",
            "--baud",
            "115200",
        ])
        .expect("interactive fpga arguments should parse");

        match args.runtime {
            Some(RuntimeArgs::Fpga { device, baud }) => {
                assert_eq!(device, PathBuf::from("/dev/ttyUSB0"));
                assert_eq!(baud, 115_200);
            }
            other => panic!("expected fpga subcommand, got {other:?}"),
        }
    }
}
