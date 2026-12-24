//! FPGA Host Interface
//!
//! This binary provides a host interface for communicating with a RISC-V CPU
//! via a device runtime. It features an interactive TUI with a scrolling log
//! view, command shell, and dynamic device connection management.

mod app;
mod dump;
mod headless;
mod shell;
mod uart_bench;
mod ui;

use app::{create_fifo_device, format_timeout_duration, App};
use clap::{Parser, Subcommand};
use crossterm::event::{self, Event};
use device_runtime::{create_device_runtime, BusEvent, DeviceRuntimeType, SimDeviceRuntimeArgs};
use dump::{
    parse_buffer_dump_spec, parse_image_dump_spec, BufferDumpSpec, ImageDumpSpec, MemoryDump,
};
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

#[derive(Subcommand)]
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

        /// Dump a raw memory buffer after successful completion.
        /// Format: BASE:SIZE:FILE (decimal or 0x-prefixed hex; FILE must end in .bin).
        /// May be specified multiple times.
        #[arg(
            long,
            value_name = "BASE:SIZE:FILE",
            value_parser = parse_buffer_dump_spec,
            action = clap::ArgAction::Append
        )]
        dump_buffer: Vec<BufferDumpSpec>,

        /// Dump a 32-bit little-endian XRGB8888 framebuffer image as a PNG after
        /// successful completion.
        /// Format: BASE:WIDTH:HEIGHT:STRIDE:FILE (stride/pitch is row bytes;
        /// values accept decimal or 0x-prefixed hex; FILE must end in .png).
        /// May be specified multiple times.
        #[arg(
            long,
            value_name = "BASE:WIDTH:HEIGHT:STRIDE:FILE",
            value_parser = parse_image_dump_spec,
            action = clap::ArgAction::Append
        )]
        dump_image: Vec<ImageDumpSpec>,
    },
    /// Run a bidirectional UART data-integrity benchmark against an FPGA
    UartBench {
        /// Path to the device (e.g., /dev/ttyUSB0)
        #[arg(short = 'd', long)]
        device: PathBuf,

        /// Baud rate for device communication
        #[arg(short, long, default_value_t = 1_000_000, value_parser = clap::value_parser!(u32).range(1..))]
        baud: u32,

        /// Memory address used for benchmark traffic (hex, must include 0x prefix)
        #[arg(long, default_value = "0x70000000", value_parser = parse_hex)]
        address: u32,

        /// Number of bytes written and verified per iteration (multiple of 4)
        #[arg(long, default_value_t = 8192, value_parser = clap::value_parser!(u32).range(4..))]
        size: u32,

        /// Number of write/read verification iterations
        #[arg(long, default_value_t = 16, value_parser = clap::value_parser!(u32).range(1..))]
        iterations: u32,
    },
}

fn parse_hex(s: &str) -> Result<u32, String> {
    let trimmed = s.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .ok_or_else(|| format!("Invalid hex number '{s}': expected 0x prefix"))?;
    u32::from_str_radix(hex, 16).map_err(|e| format!("Invalid hex number '{s}': {e}"))
}

fn main() -> io::Result<()> {
    // Parse CLI arguments
    let args = Args::parse();

    // Handle headless modes before any terminal/TUI initialization.
    if let Some(RuntimeArgs::Run {
        device,
        baud,
        elf,
        timeout,
        dump_buffer,
        dump_image,
    }) = &args.runtime
    {
        let dumps: Vec<MemoryDump> = dump_buffer
            .iter()
            .cloned()
            .map(MemoryDump::Buffer)
            .chain(dump_image.iter().cloned().map(MemoryDump::Image))
            .collect();
        let exit_code =
            match headless::run(device, *baud, elf, Duration::from_secs(*timeout), &dumps) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("fpga-host run error: {e}");
                    1
                }
            };
        std::process::exit(exit_code);
    }

    if let Some(RuntimeArgs::UartBench {
        device,
        baud,
        address,
        size,
        iterations,
    }) = &args.runtime
    {
        let exit_code = match uart_bench::run(device, *baud, *address, *size, *iterations) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("fpga-host uart-bench error: {e}");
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
            RuntimeArgs::Run { .. } | RuntimeArgs::UartBench { .. } => {
                unreachable!("headless modes are handled before TUI initialization")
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
