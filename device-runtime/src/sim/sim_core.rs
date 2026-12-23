use super::hung_detector::{HungDetector, HungDetectorConfig, HungStateError};
use bus_shared::SystemBus;
use bus_shared::{
    classify_request_region, request_end_addr, AccessSize, BusDevice, BusRequest, BusResponse,
    HandlerError, HostBusHandler, RequestAddressRegion,
};
use riscv_core::trace::InstructionTrace;
use riscv_core::AsDynamicVerilatedModel;
use riscv_core::{TopSim, Vcd, VerilatedModelConfig, VerilatorRuntime};
use std::time::Instant;

/// Maximum number of clock cycles allowed for any boot phase before timing out
const BOOT_TIMEOUT_CYCLES: u32 = 10_000;

/// Errors that can occur during the CPU boot/reset sequence
#[derive(Debug)]
pub enum BootError {
    /// A boot phase timed out waiting for a condition
    Timeout { phase: &'static str, cycles: u32 },
}

impl std::fmt::Display for BootError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BootError::Timeout { phase, cycles } => {
                write!(f, "Boot timeout in '{}' after {} cycles", phase, cycles)
            }
        }
    }
}

impl std::error::Error for BootError {}

/// Pending response for a host-initiated request (awaiting completion after latency)
#[derive(Debug, Clone)]
struct PendingResponse {
    /// The bus response to send
    response: BusResponse,
    /// Cycle at which the request was accepted
    accepted_cycle: u64,
}

/// Result of stepping a single clock cycle
#[derive(Debug)]
pub struct SimulationStepCycleResult {
    pub tohost_value: Option<u32>,
}

/// RISC-V CPU Simulator
///
/// This structure owns its runtime internally using an unsafe self-referential pattern.
/// The CPU model borrows from the runtime with a 'static lifetime, which is safe because:
/// 1. The runtime is boxed (stable heap address)
/// 2. Field drop order ensures CPU drops before runtime (fields drop in declaration order)
pub struct Simulator<T>
where
    T: FnMut(&InstructionTrace),
{
    // CRITICAL: Fields must be in this order for safe drop semantics
    // 1. CPU (dependent) MUST be declared FIRST - drops first
    pub(crate) cpu: TopSim<'static>,
    vcd: Option<Vcd<'static>>,

    // 2. Runtime (owner) MUST be declared AFTER cpu - drops last
    // Box ensures stable heap address so moving Simulator doesn't invalidate cpu's reference
    _runtime: Box<VerilatorRuntime>,

    // Other fields can be in any order
    pub bus: SystemBus,
    cycle_count: u64,
    total_elapsed_time_us: u64, // Cumulative elapsed time in microseconds
    print_inst_trace: bool,
    print_fsm_state: bool,
    trace_callback: Option<T>,
    vcd_time: u64, // VCD timestamp counter (incremented independently from cycle_count)
    // Memory latency simulation
    mem_latency_cycles: u32, // Number of cycles to delay memory operations
    // Host bus handler
    pub(crate) host_bus_handler: HostBusHandler,
    // Immediate response for host requests routed directly to SystemBus
    pub(crate) host_bus_direct_response: Option<BusResponse>,
    // Pending response for memory latency simulation
    pending_response: Option<PendingResponse>,
    // Hung state detection
    pub(crate) hung_detector: Option<HungDetector>,
}

impl<T> Simulator<T>
where
    T: FnMut(&InstructionTrace),
{
    fn drive_clocks(&mut self, level: u8) {
        self.cpu.clk = level;
        self.cpu.video_clk = level;
        self.cpu.render_clk = level;
        self.cpu.audio_clk = level;
        self.cpu.sdram_clk = level;
    }

    /// Create a new simulator with optional callbacks
    ///
    /// The runtime, bus, and hung detector are created and owned internally using
    /// an unsafe self-referential pattern. This is safe because:
    /// 1. The runtime is boxed (stable heap address)
    /// 2. Field drop order ensures CPU drops before runtime
    ///
    /// # Arguments
    /// * `print_inst_trace` - Enable instruction trace printing
    /// * `print_fsm_state` - Enable FSM state printing
    /// * `trace_callback` - Optional callback for instruction traces
    /// * `vcd_path` - Optional path to VCD file for waveform tracing
    /// * `mem_latency_cycles` - Number of cycles to delay memory operations
    /// * `verilator_optimization` - Verilator optimization level (0-3), higher values increase execution speed but slow compilation
    pub fn new(
        print_inst_trace: bool,
        print_fsm_state: bool,
        trace_callback: Option<T>,
        vcd_path: Option<&str>,
        mem_latency_cycles: u32,
        verilator_optimization: usize,
    ) -> Result<Self, String> {
        // Create system bus with internal DRAM (always default)
        let bus = SystemBus::new();

        // Create hung detector config (always default)
        let hung_detector = Some(HungDetector::new(HungDetectorConfig::default()));

        // 1. Create and box the runtime immediately for stable heap address
        let runtime = Box::new(
            riscv_core::create_cpu_runtime()
                .map_err(|e| format!("Failed to create CPU runtime: {}", e))?,
        );

        // 2. Create CPU model using unsafe lifetime extension
        let (cpu, vcd) = unsafe {
            // Get a raw pointer to the runtime on the heap
            let runtime_ptr: *const VerilatorRuntime = &*runtime;

            // Create an unbounded ('static) reference
            // SAFETY: We guarantee the runtime will not be dropped while cpu exists
            // because _runtime is declared after cpu in the struct, so cpu drops first
            let runtime_ref: &'static VerilatorRuntime = &*runtime_ptr;

            // Create CPU model with configuration
            let config = VerilatedModelConfig {
                enable_tracing: vcd_path.is_some(),
                verilator_optimization,
                ..Default::default()
            };

            let mut cpu = runtime_ref
                .create_model::<TopSim>(&config)
                .map_err(|e| format!("Failed to create CPU model: {}", e))?;

            // Open VCD file if path is provided
            let vcd = if let Some(vcd_file_path) = vcd_path {
                let vcd = cpu.open_vcd(vcd_file_path);
                log::info!("VCD tracing enabled, writing to: {}", vcd_file_path);
                Some(vcd)
            } else {
                None
            };

            (cpu, vcd)
        };

        log::info!("Memory latency configured to {} cycles", mem_latency_cycles);

        // 3. Bundle everything together
        // CRITICAL: Field declaration order ensures safe drop - cpu drops before _runtime
        Ok(Simulator {
            cpu,
            vcd,
            _runtime: runtime,
            bus,
            cycle_count: 0,
            total_elapsed_time_us: 0,
            print_inst_trace,
            print_fsm_state,
            trace_callback,
            vcd_time: 0,
            mem_latency_cycles,
            host_bus_handler: HostBusHandler::new(),
            host_bus_direct_response: None,
            pending_response: None,
            hung_detector,
        })
    }

    /// Helper function to decode FSM state value to human-readable string
    fn fsm_state_name(state: u8) -> &'static str {
        match state {
            0 => "IDLE",
            1 => "FETCH",
            2 => "DECODE",
            3 => "EXECUTE",
            4 => "MEM_ADDR",
            5 => "MEM_READ",
            6 => "MEM_WRITE",
            7 => "WRITEBACK",
            8 => "BRANCH",
            9 => "CSR",
            10 => "HALT",
            _ => "UNKNOWN",
        }
    }

    /// Handle callbacks and tracing when an instruction completes
    fn handle_instruction_complete(&mut self) {
        // Unified instruction trace handling
        // Check if trace callback is valid or instruction trace printing is enabled
        if self.trace_callback.is_some() || self.print_inst_trace {
            // Assemble InstructionTrace structure using debug signals from CPU
            let pc = self.cpu.debug_pc;
            let instruction = self.cpu.debug_instruction;
            let rs1_value = self.cpu.debug_rs1_data;
            let rs2_value = self.cpu.debug_rs2_data;
            let rd_value = self.cpu.debug_rd_data;

            let trace =
                InstructionTrace::from_instruction(pc, instruction, rs1_value, rs2_value, rd_value);

            // Print the display version of the structure if printing is enabled
            if self.print_inst_trace {
                println!(
                    "Cycle {:6} | PC: 0x{:08x} | {}",
                    self.cycle_count, pc, trace
                );
            }

            // Call the trace callback with the structure if the callback is valid
            if let Some(ref mut callback) = self.trace_callback {
                callback(&trace);
            }
        }
    }

    /// Dump VCD waveform at current timestamp and increment the timestamp counter
    ///
    /// This is a helper function that handles VCD dumping if VCD tracing is enabled.
    /// It automatically increments the VCD timestamp after dumping.
    fn dump_vcd(&mut self) {
        if let Some(ref mut vcd) = self.vcd {
            vcd.dump(self.vcd_time);
            self.vcd_time += 1;
        }
    }

    /// Handle the host bus interface protocol using the HostBusHandler
    ///
    /// This method:
    /// 1. Transfers TX bytes from FPGA to handler when host_tx_valid=1
    /// 2. Transfers TX bytes from handler to FPGA when host_rx_ready=1
    /// 3. Accepts incoming requests and processes them with memory latency support
    fn handle_host_bus_interface(&mut self) {
        // Step 1: If host_tx_valid is 1, pass host_tx_data to handler via transfer_rx_byte()
        if self.cpu.host_tx_valid != 0 {
            let byte = self.cpu.host_tx_data;
            self.host_bus_handler.transfer_rx_byte(byte).expect(
                "Protocol violation: handler buffer full while FPGA is sending data. \
                 This indicates the FPGA sent more data than expected before the host \
                 could process it. Ensure incoming requests are accepted and completed \
                 before the FPGA sends the next request.",
            );
        }

        // Step 2: If host_rx_ready is 1, try to get a byte to send
        if self.cpu.host_rx_ready != 0 {
            if let Some(byte) = self.host_bus_handler.transfer_tx_byte() {
                self.cpu.host_rx_data = byte;
                self.cpu.host_rx_valid = 1;
            } else {
                self.cpu.host_rx_valid = 0;
            }
        } else {
            self.cpu.host_rx_valid = 0;
        }

        // Step 3: Handle pending response completion (memory latency support)
        if let Some(ref pending) = self.pending_response {
            // Check if latency delay has elapsed
            if self.cycle_count >= pending.accepted_cycle + self.mem_latency_cycles as u64 {
                // Latency complete - send the response
                self.host_bus_handler
                    .complete_request(pending.response.clone())
                    .expect("Failed to complete request");
                self.pending_response = None;
            }
        }

        // Step 4: Accept new incoming requests (only if no pending response waiting for latency)
        if self.pending_response.is_none() {
            if let Ok(request) = self.host_bus_handler.accept_request() {
                // Perform the bus operation and create the response immediately
                let response = if request.we {
                    // Write operation
                    self.perform_write(request.addr, request.wdata, request.size);
                    BusResponse::write_ack(request.size)
                } else {
                    // Read operation
                    let rdata = self.perform_read(request.addr, request.size);
                    BusResponse::read_data(rdata, request.size)
                };

                // Apply memory latency if configured
                if self.mem_latency_cycles > 0 {
                    // Store pending response to complete after latency
                    self.pending_response = Some(PendingResponse {
                        response,
                        accepted_cycle: self.cycle_count,
                    });
                } else {
                    // No latency - complete immediately
                    self.host_bus_handler
                        .complete_request(response)
                        .expect("Failed to complete request");
                }
            }
        }
    }

    /// Perform a read operation from the bus
    fn perform_read(&mut self, addr: u32, size: AccessSize) -> u32 {
        match size {
            AccessSize::Byte => self.bus.read_byte(addr) as u32,
            AccessSize::Halfword => self.bus.read_halfword(addr) as u32,
            AccessSize::Word => self.bus.read_word(addr),
        }
    }

    /// Perform a write operation to the bus
    fn perform_write(&mut self, addr: u32, wdata: u32, size: AccessSize) {
        match size {
            AccessSize::Byte => self.bus.write_byte(addr, wdata as u8),
            AccessSize::Halfword => self.bus.write_halfword(addr, wdata as u16),
            AccessSize::Word => self.bus.write_word(addr, wdata),
        }
    }

    /// Create a new simulator with default interactive options.
    pub fn new_with_options(
        trace_callback: Option<T>,
        vcd_path: Option<&str>,
        mem_latency_cycles: u32,
    ) -> Result<Self, String> {
        Self::new(
            false, // print_inst_trace
            false, // print_fsm_state
            trace_callback,
            vcd_path,
            mem_latency_cycles,
            3, // verilator_optimization (level 3 for interactive performance)
        )
    }

    /// Register a custom bus device at the specified base address.
    pub fn register_device(
        &mut self,
        base_addr: u32,
        device: Box<dyn BusDevice>,
    ) -> Result<(), String> {
        self.bus
            .register_device(base_addr, device)
            .map_err(|e| e.to_string())
    }

    /// Send a bus request from the host to the simulator target.
    pub fn send_bus_request(&mut self, request: BusRequest) -> Result<(), String> {
        if request_end_addr(&request).is_none() {
            return Err(format!(
                "Host request rejected: {:?}",
                HandlerError::InvalidAddressRange
            ));
        }

        if self.host_bus_handler.has_pending_outgoing_request()
            || self.host_bus_direct_response.is_some()
        {
            return Err(format!(
                "Host request rejected: {:?}",
                HandlerError::RequestPending
            ));
        }

        match classify_request_region(&request) {
            RequestAddressRegion::RtlPeripheral => self
                .host_bus_handler
                .send_request(request)
                .map_err(|e| format!("Host request rejected: {:?}", e)),
            RequestAddressRegion::NonRtl => {
                let beat_bytes = usize::from(request.size.byte_count());
                let beats = request.burst_len.max(1);
                let response = if request.we {
                    for beat_idx in 0..beats {
                        let addr = if request.dst_fixed {
                            request.addr
                        } else {
                            request
                                .addr
                                .checked_add(
                                    beat_idx * u32::try_from(beat_bytes).expect("beat bytes fit"),
                                )
                                .expect("request range pre-validated")
                        };
                        let byte_offset = (beat_idx as usize) * beat_bytes;
                        let mut beat_buf = [0u8; 4];
                        if request.data.len() >= byte_offset + beat_bytes {
                            beat_buf[..beat_bytes].copy_from_slice(
                                &request.data[byte_offset..byte_offset + beat_bytes],
                            );
                        } else if beat_idx == 0 {
                            beat_buf = request.wdata.to_le_bytes();
                        }
                        let wdata = u32::from_le_bytes(beat_buf);

                        match request.size {
                            AccessSize::Byte => self.bus.write_byte(addr, wdata as u8),
                            AccessSize::Halfword => self.bus.write_halfword(addr, wdata as u16),
                            AccessSize::Word => self.bus.write_word(addr, wdata),
                        }
                    }
                    let mut response = BusResponse::write_ack(request.size);
                    response.addr = request.addr;
                    response.burst_len = request.burst_len;
                    response.src_fixed = request.src_fixed;
                    response.dst_fixed = request.dst_fixed;
                    response
                } else {
                    let mut burst_data = Vec::with_capacity((beats as usize) * beat_bytes);
                    for beat_idx in 0..beats {
                        let addr = if request.src_fixed {
                            request.addr
                        } else {
                            request
                                .addr
                                .checked_add(
                                    beat_idx * u32::try_from(beat_bytes).expect("beat bytes fit"),
                                )
                                .expect("request range pre-validated")
                        };
                        let rdata = match request.size {
                            AccessSize::Byte => self.bus.read_byte(addr) as u32,
                            AccessSize::Halfword => self.bus.read_halfword(addr) as u32,
                            AccessSize::Word => self.bus.read_word(addr),
                        };
                        burst_data.extend_from_slice(&rdata.to_le_bytes()[..beat_bytes]);
                    }
                    BusResponse::burst_read_data(
                        request.addr,
                        request.size,
                        request.burst_len,
                        request.src_fixed,
                        request.dst_fixed,
                        burst_data,
                    )
                };
                self.host_bus_direct_response = Some(response);
                Ok(())
            }
            RequestAddressRegion::SpansRtlBoundary => Err(format!(
                "Host request rejected: {:?}",
                HandlerError::InvalidAddressRange
            )),
        }
    }

    /// Receive a bus response from the simulator target.
    pub fn receive_bus_response(&mut self) -> Option<BusResponse> {
        self.host_bus_direct_response
            .take()
            .or_else(|| self.host_bus_handler.receive_response())
    }

    /// Reset the CPU hardware and leave it in boot state (S_BOOT).
    ///
    /// # Returns
    /// * `Ok(())` if reset succeeds
    /// * `Err(BootError)` if a timeout occurs while waiting for reset completion
    pub fn reset(&mut self) -> Result<(), BootError> {
        // Initialize host bus interface signals
        // host_tx_ready is always 1 because the handler can buffer requests/responses
        // and the FPGA side never sends more than one request at a time
        self.cpu.host_tx_ready = 1;
        self.cpu.host_rx_valid = 0;
        self.cpu.host_rx_data = 0;
        self.cpu.com_err = 0;

        // Drive reset high (active-high reset)
        self.cpu.rst = 1;
        self.drive_clocks(0);
        self.cpu.eval();
        self.dump_vcd(); // Capture initial state with reset asserted, clk=0

        // First clock edge during reset
        self.drive_clocks(1);
        self.cpu.eval();
        self.dump_vcd(); // Capture state after rising edge during reset

        // Second clock cycle during reset (falling edge)
        self.drive_clocks(0);
        self.cpu.eval();
        self.dump_vcd(); // Capture state after falling edge during reset

        // Release reset (still at clk=0)
        self.cpu.rst = 0;
        self.cpu.eval();
        self.dump_vcd(); // Capture state with reset released

        // Reset the hung detector state
        if let Some(ref mut detector) = self.hung_detector {
            detector.reset();
        }

        // Reset all bus devices
        self.bus.reset_all_devices();

        // Reset cumulative elapsed time
        self.cycle_count = 0;
        self.total_elapsed_time_us = 0;

        // Reset the host bus handler
        self.host_bus_handler.reset();
        self.host_bus_direct_response = None;
        self.pending_response = None;

        // Boot the CPU via host bus requests to the system controller peripheral
        // First, run clock cycles until the internal reset controller has completed
        // (rst_out goes low). The reset controller holds internal reset for
        // RESET_CYCLES (default 8) after external rst goes low.
        for cycle in 0..BOOT_TIMEOUT_CYCLES {
            self.boot_clock_cycle();
            if self.cpu.rst_out == 0 {
                break;
            }
            if cycle == BOOT_TIMEOUT_CYCLES - 1 {
                return Err(BootError::Timeout {
                    phase: "waiting for reset controller",
                    cycles: BOOT_TIMEOUT_CYCLES,
                });
            }
        }

        log::info!("CPU hardware reset complete (boot deferred)");
        Ok(())
    }

    /// Execute a single clock cycle during the boot process
    ///
    /// This is a simplified clock cycle that only handles the host bus interface
    /// protocol and clock edge. It does NOT increment cycle_count, call
    /// bus.clock_cycle_all_devices(), run hung detector checks, or print FSM state.
    fn boot_clock_cycle(&mut self) {
        self.drive_clocks(0);
        self.cpu.eval();
        self.handle_host_bus_interface();
        self.drive_clocks(1);
        self.cpu.eval();
        self.dump_vcd();
    }

    /// Get the current LED output value
    ///
    /// Returns the 8-bit LED output value from the LED controller peripheral.
    #[allow(dead_code)]
    pub fn led_out(&self) -> u8 {
        self.cpu.led_out
    }

    /// Execute a single clock cycle
    ///
    /// This method steps the simulation forward by one clock cycle and returns
    /// a result indicating whether the current instruction has completed, along
    /// with timing information and optional termination status.
    ///
    /// # Returns
    /// * `Ok(SimulationStepCycleResult)` - Cycle completed successfully
    /// * `Err(HungStateError)` - Hung state detected
    pub fn step_cycle(&mut self) -> Result<SimulationStepCycleResult, HungStateError> {
        let start_time = Instant::now();

        // Clock edge
        self.drive_clocks(0);
        self.cpu.eval();

        // Handle host bus interface protocol
        // The CPU sends serialized bus transactions via host_tx_* signals
        // and we respond via host_rx_* signals
        self.handle_host_bus_interface();

        // Print FSM state if enabled (before clock edge)
        if self.print_fsm_state {
            let fsm_state = self.cpu.debug_fsm_state;
            let state_name = Self::fsm_state_name(fsm_state);
            println!(
                "Cycle {:6} | State: {:10} | PC: 0x{:08x} | host_tx_valid={} host_rx_ready={} | instr_complete={}",
                self.cycle_count,
                state_name,
                self.cpu.debug_current_pc,
                self.cpu.host_tx_valid,
                self.cpu.host_rx_ready,
                self.cpu.instr_complete
            );
        }

        self.drive_clocks(1);
        self.cpu.eval();

        // Increment cycle count
        self.cycle_count += 1;

        // Dump VCD if enabled (after clock edge)
        self.dump_vcd();

        // Call clock_cycle on all bus devices (after clock edge completes)
        self.bus.clock_cycle_all_devices();

        // Check if instruction complete (AFTER clock edge)
        // With delayed instr_complete, values have already settled by the time we see the signal
        let instruction_complete = self.cpu.instr_complete != 0;

        // Check for hung state on every cycle, but skip when CPU is in boot state
        // (S_BOOT) since it is not expected to make progress on instructions until booted.
        // Also skip once the CPU has halted, since halt is a terminal state.
        if self.cpu.cpu_booting == 0 && self.cpu.halted == 0 {
            if let Some(ref mut detector) = self.hung_detector {
                // Use current PC and instruction for hung detection (not completed ones)
                // debug_current_pc: PC that was used to fetch the current instruction
                // debug_current_instruction: The instruction currently being executed
                let pc = self.cpu.debug_current_pc;
                let instruction = self.cpu.debug_current_instruction;
                let fsm_state = self.cpu.debug_fsm_state;
                detector.check_cycle(
                    self.cycle_count,
                    pc,
                    instruction,
                    fsm_state,
                    instruction_complete,
                )?;
            }
        }

        if instruction_complete {
            self.handle_instruction_complete();
        }

        let elapsed_us = start_time.elapsed().as_micros() as u64;

        // Accumulate elapsed time
        self.total_elapsed_time_us = self.total_elapsed_time_us.saturating_add(elapsed_us);

        // Update bus with cumulative elapsed time for devices
        // This ensures Video and other time-sensitive devices get accurate cumulative time
        self.bus.update_elapsed_time(self.total_elapsed_time_us);

        // Check for termination via SimControl device
        let halt_value = self.bus.sim_control.acknowledge_termination();

        Ok(SimulationStepCycleResult {
            tohost_value: halt_value,
        })
    }
}
