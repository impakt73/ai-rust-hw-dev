`default_nettype none
// CPU Core Module
// Multi-cycle RISC-V RV32IMC processor with variable-latency memory support
// Configurable extension support for resource-constrained FPGA targets
//
// UNIFIED MEMORY INTERFACE: This CPU uses a single memory interface for both
// instruction fetch and data access. The multi-cycle FSM ensures that only one
// type of access is active at a time (S_FETCH for instructions, S_MEM_READ/
// S_MEM_WRITE/S_ATOMIC_RMW for data). This design simplifies the memory
// subsystem while remaining compatible with future arbiter integration if
// pipelining is added.
//
// REGISTER FILE: Uses dual-banked BRAM with 2-cycle read latency.
// The S_DECODE_WAIT, S_REG_READ, and S_REG_READ_WAIT states provide time for
// decode outputs to register and BRAM reads to complete after S_DECODE.

module cpu #(
    parameter bit ENABLE_M_EXT = 1'b1,  // RV32M extension: Multiply/Divide (default: enabled)
    parameter bit ENABLE_F_EXT = 1'b1   // RV32F extension: Floating-Point (default: enabled)
) (
    input wire logic        clk,
    input wire logic        rst,
    input wire logic        boot,
    input wire logic        req_halt,
    input wire logic [31:0] boot_addr,
    input wire logic        msip,
    input wire logic        mtip,
    input wire logic        meip,
    
    // Memory address channel (A)
    output logic [31:0] mem_a_addr,    // Memory address
    output logic [31:0] mem_a_wdata,   // Write data
    output logic        mem_a_we,      // Write enable
    output logic [1:0]  mem_a_size,    // Operation size: 00=byte, 01=halfword, 10=word
    output logic        mem_a_valid,   // Address channel valid
    input wire logic        mem_a_ready,   // Address channel ready
    
    // Memory data channel (D)
    input wire logic [31:0] mem_d_rdata,   // Read data / write response payload
    input wire logic        mem_d_valid,   // Data channel valid
    output logic        mem_d_ready,   // Data channel ready
    
    // System control signals
    output logic        halted,       // CPU halted (ECALL/EBREAK)
    output logic        instr_complete, // High for 1 cycle when instruction done
    
    // Debug outputs (for tracing register values)
    output logic [31:0] debug_rs1_data,
    output logic [31:0] debug_rs2_data,
    output logic [31:0] debug_rd_data,
    
    // Debug outputs for instruction tracing (completed instruction)
    output logic [31:0] debug_pc,         // PC of completed instruction
    output logic [31:0] debug_instruction, // Instruction word of completed instruction
    
    // Debug outputs for current execution state (live signals)
    output logic [31:0] debug_current_pc,         // Current PC (for hung detection)
    output logic [31:0] debug_current_instruction, // Current instruction (for hung detection)
    
    // Debug output for FSM state visibility
    output logic [3:0]  debug_fsm_state,  // Current FSM state (for debugging)
    
    // Boot state indicator
    output logic        is_booting        // High when CPU is in boot state (S_BOOT)
);

    // ============================================================
    // FSM State Definitions
    // ============================================================
    typedef enum logic [3:0] {
        S_BOOT       = 4'b0000,  // After reset, wait for boot signal
        S_FETCH      = 4'b0001,  // Fetch instruction (wait for D-channel response)
        S_DECODE     = 4'b0010,  // Decode instruction into registered control signals
        S_REG_READ   = 4'b1100,  // Launch BRAM register file read pipeline
        S_REG_READ_WAIT = 4'b1101,  // Capture BRAM register file read data
        S_DECODE_WAIT = 4'b1110,  // Let decoded addresses/control settle before BRAM read
        S_EXECUTE    = 4'b0011,  // ALU operation
        S_MEM_ADDR   = 4'b0100,  // Calculate memory address
        S_MEM_READ   = 4'b0101,  // Load from memory (wait for D-channel response)
        S_MEM_WRITE  = 4'b0110,  // Store to memory (wait for D-channel response)
        S_WRITEBACK  = 4'b0111,  // Write result to register
        S_BRANCH     = 4'b1000,  // Branch decision
        S_CSR        = 4'b1001,  // CSR operation
        S_HALT       = 4'b1010,  // ECALL/EBREAK
        S_ATOMIC_RMW = 4'b1011   // Atomic read-modify-write (A extension)
    } state_t;

    localparam logic [31:0] TRAP_CAUSE_ILLEGAL_INSTR = 32'd2;
    localparam logic [31:0] TRAP_CAUSE_BREAKPOINT    = 32'd3;
    localparam logic [31:0] TRAP_CAUSE_ECALL_MMODE   = 32'd11;
    localparam int MSTATUS_MIE_BIT = 3;
    localparam int MSTATUS_MPIE_BIT = 7;
    localparam int MIE_MSIE_BIT = 3;
    localparam int MIE_MTIE_BIT = 7;
    localparam int MIE_MEIE_BIT = 11;
    localparam logic [31:0] TRAP_CAUSE_MSI = 32'h8000_0003;
    localparam logic [31:0] TRAP_CAUSE_MTI = 32'h8000_0007;
    localparam logic [31:0] TRAP_CAUSE_MEI = 32'h8000_000B;

    state_t current_state, next_state;

    // ============================================================
    // Internal signals
    // ============================================================
    logic [31:0] pc;
    logic [31:0] instruction;
    
    // Internal instruction complete signal (immediate)
    logic instr_complete_internal;
    
    // ============================================================
    // RV32C Fetch Buffer Signals
    // ============================================================
    // Fetch buffer outputs
    logic [31:0] fetched_instruction; // Instruction from fetch buffer (decompressed if needed)
    logic        fetched_valid;       // Fetch buffer instruction validity
    logic        fetch_instruction_ready; // Registered fetch-buffer instruction ready to consume
    
    // Instruction width tracking (from fetch buffer)
    logic        pc_inc_2;           // High when current instruction advances PC by 2 bytes
    logic [31:0] pc_increment;       // How much to increment PC (2 or 4 bytes)
    logic        invalidate_fetch_buffer; // Flush buffered half-word after control flow changes
    
    // ============================================================
    // LR/SC Reservation Station (A Extension)
    // ============================================================
    logic        reservation_valid;
    logic [31:0] reservation_addr;
    
    // ============================================================
    // Staging Registers (Flip-Flops for Multi-Cycle Operation)
    // ============================================================
    
    // Instruction Register
    logic [31:0] ir_reg;
    logic ir_write;
    
    // Operand Registers (Integer)
    logic [31:0] a_reg;  // rs1 data (integer)
    logic [31:0] b_reg;  // rs2 data (integer)
    logic a_reg_write, b_reg_write;
    
    // FP Operand Registers
    logic [31:0] fa_reg;  // fs1 data (FP)
    logic [31:0] fb_reg;  // fs2 data (FP)
    logic [31:0] fc_reg;  // fs3 data (FP, for fused multiply-add)
    logic fa_reg_write, fb_reg_write, fc_reg_write;
    
    // Result Registers
    logic [31:0] alu_out_reg;  // ALU output
    logic [31:0] fpu_out_reg;  // FPU output
    logic [31:0] mdr;          // Memory data register
    logic alu_out_write, fpu_out_write, mdr_write;
    
    // Decoder outputs (registered inside decoder.sv)
    logic [6:0]  opcode_reg;
    logic [4:0]  rd_reg, rs1_reg, rs2_reg;
    logic        rd_is_x0, rs1_is_x0, rs2_is_x0;
    logic [2:0]  funct3_reg;
    logic [6:0]  funct7_reg;
    logic [31:0] imm_i_reg, imm_s_reg, imm_b_reg, imm_u_reg, imm_j_reg;
    logic [4:0]  alu_op_reg;
    logic        alu_src_reg, reg_write_reg, mem_write_reg, mem_read_reg;
    logic        mem_to_reg_reg, branch_reg, jump_reg, is_auipc_reg;
    
    // PC for the current instruction (captured when the instruction is fetched)
    // and its sequential fall-through address (captured during decode once the
    // fetch buffer's instruction-width tracking is stable for the current instruction).
    logic [31:0] instr_pc_reg;
    logic [31:0] instr_pc_next_reg;
    
    // Pre-computed control-flow target register (for timing closure)
    // control_target_reg holds the redirect target for branches, JAL, and JALR.
    logic [31:0] control_target_reg;
    logic        control_target_write;
    logic [31:0] control_target_next;
    logic        control_flow_redirect;
    
    // Completed instruction registers (captured at instruction completion for tracing)
    logic [31:0] completed_pc_reg;
    logic [31:0] completed_instr_reg;
    logic        is_ecall_reg, is_ebreak_reg, is_mret_reg, is_wfi_reg, is_fence_reg, is_csr_reg;
    logic        is_lr_reg, is_sc_reg, is_amo_reg;  // A extension registers
    logic [4:0]  funct5_reg;  // A extension - atomic operation type
    logic        sc_success_reg;  // Latched on SC.W completion to preserve success/failure for writeback
    // F extension registers
    logic [4:0]  fpu_op_reg;
    logic        fp_reg_write_reg, fp_to_int_reg, int_to_fp_reg;
    logic        is_fp_load_reg, is_fp_store_reg;  // FP load/store flags
    logic        instruction_valid;  // Decoder validity for the current instruction
    // Merged instruction validity register:
    // - Reset to 1 (assume valid on startup)
    // - Updated with decompressor validity when instruction fetched (ir_write)
    // - ANDed with decoder validity during S_DECODE_WAIT
    logic        is_instruction_valid_reg;
    
    // Debug trace data registers (capture operand values at instruction completion)
    logic [31:0] trace_rs1_data_reg;
    logic [31:0] trace_rs2_data_reg;
    logic [31:0] trace_rd_data_reg;
    
    // Control Signals
    logic        pc_write;
    logic        reg_write_en;
    logic        fp_reg_write_en;  // FP register write enable (gated by FSM)
    logic        csr_rdata_write;  // Control signal to latch CSR read data
    
    // Integer Register file signals
    logic [31:0] rs1_data;
    logic [31:0] rs2_data;
    logic [31:0] rd_data;
    
    // FP Register file signals
    logic [31:0] fs1_data;
    logic [31:0] fs2_data;
    logic [31:0] fs3_data;
    logic [31:0] fd_data;
    
    // ALU signals
    logic [31:0] alu_a;
    logic [31:0] alu_b;
    logic [31:0] alu_data;
    logic        alu_out_valid;
    logic        alu_in_valid;
    logic        alu_in_ready;
    logic        alu_req_sent;       // Track if the ALU request handshake completed (S_EXECUTE)
    logic        alu_req_sent_rmw;   // Track if the ALU request handshake completed (S_ATOMIC_RMW)
    
    // FPU signals
    logic [31:0] fpu_fp_result;   // FP result from FPU
    logic [31:0] fpu_int_result;  // Integer result from FPU (for comparisons, conversions)
    logic [4:0]  fpu_fflags;      // FPU exception flags
    logic [2:0]  fpu_rm;          // Rounding mode (from instruction or FCSR)
    logic        fpu_start;       // NEW: Start FPU operation
    logic        fpu_ready;       // NEW: FPU operation complete
    logic        fpu_start_sent;  // NEW: Track if start pulse has been sent
    
    // Branch/Jump logic
    logic        take_branch;
    
    // CSR signals
    logic [11:0] csr_addr;
    logic [31:0] csr_rdata;
    logic [31:0] csr_rdata_reg;  // Registered CSR read data (captured before the S_CSR write side effect)
    logic        csr_trap_entry;
    logic [31:0] csr_trap_mepc;
    logic [31:0] csr_trap_mcause;
    logic [31:0] csr_trap_mtval;
    logic        csr_trap_return;
    logic [31:0] csr_mtvec;
    logic [31:0] csr_mepc;
    logic [31:0] csr_mstatus;
    logic [31:0] csr_mie;
    logic [31:0] csr_mip;
    logic [31:0] csr_fcsr;
    logic        sync_trap_pending;
    logic        sync_trap_pending_reg;
    logic [31:0] sync_trap_cause;
    logic [31:0] sync_trap_mtval;
    logic        interrupt_ready_reg;
    logic        interrupt_taken;
    logic [31:0] interrupt_cause;
    logic [2:0]  interrupt_pending_next;
    logic        mstatus_mie_next;
    logic        wfi_active;
    // Register external interrupt inputs locally so the interrupt/trap control
    // cone starts from a local register instead of routing directly from the
    // interrupt controller/peripheral fabric into CPU FSM and memory mux logic.
    logic        msip_reg;
    logic        mtip_reg;
    logic        meip_reg;
    
    // Memory interface signals
    logic [31:0] formatted_load_data;
    
    // Internal memory interface signals (before unification)
    // These are generated by different pipeline stages and then muxed to the
    // unified memory interface outputs based on FSM state
    logic [31:0] imem_addr_internal;   // Instruction fetch address (PC)
    logic        imem_req_internal;    // Instruction fetch request
    logic [31:0] dmem_addr_internal;   // Data memory address
    logic [31:0] dmem_wdata_internal;  // Data memory write data
    logic        dmem_we_internal;     // Data memory write enable
    logic [1:0]  dmem_size_internal;   // Data memory operation size
    logic        dmem_req_internal;    // Data memory request
    logic [31:0] mem_addr_offset;
    logic [31:0] mem_addr_sum;
    logic        mem_req_inflight;     // Address request accepted, waiting for data response
    logic        mem_a_handshake;
    logic        mem_d_handshake;
    logic [31:0] imem_data_staging_reg; // Staged instruction fetch response data
    logic        imem_data_staging_valid; // Staged instruction fetch response is available
    logic        imem_data_staging_write;
    
    // Memory ready signal routing
    // In S_FETCH: imem_ready_internal indicates a staged instruction response is
    // available to the fetch buffer, while fetch_instruction_ready indicates the
    // registered/decompressed instruction is ready to consume.
    // In S_MEM_READ/S_MEM_WRITE/S_ATOMIC_RMW: dmem_ready_internal indicates
    // data response handshake.
    logic        imem_ready_internal;  // Instruction memory response available from staging
    logic        dmem_ready_internal;  // Data memory response handshake
    
    // Response completes on D-channel valid/ready handshake
    assign imem_ready_internal = imem_data_staging_valid;
    assign dmem_ready_internal = mem_d_valid && mem_d_ready;
    assign mem_a_handshake = mem_a_valid && mem_a_ready;
    assign mem_d_handshake = mem_d_valid && mem_d_ready;
    assign imem_data_staging_write = (current_state == S_FETCH) && mem_d_handshake;
    
    // Track whether an address-channel request has been accepted and is awaiting
    // a data-channel response.
    always_ff @(posedge clk) begin
        if (rst)
            mem_req_inflight <= 1'b0;
        else
            mem_req_inflight <= (mem_req_inflight || mem_a_handshake) && !mem_d_handshake;
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            imem_data_staging_valid <= 1'b0;
        end else begin
            if (imem_data_staging_write) begin
                imem_data_staging_reg <= mem_d_rdata;
                imem_data_staging_valid <= 1'b1;
            end else if (ir_write || invalidate_fetch_buffer) begin
                imem_data_staging_valid <= 1'b0;
            end
        end
    end
    
    // A extension: SC success/failure logic
    logic        sc_success;
    assign sc_success = reservation_valid && (reservation_addr == alu_out_reg);
    
    // A extension: AMO write data selection
    // AMOSWAP uses rs2 directly, others use ALU result
    logic [31:0] amo_write_data;
    assign amo_write_data = (funct5_reg == 5'b00001) ? b_reg : alu_data;  // funct5==00001 is AMOSWAP
    
    // CSR address comes directly from the decoder's registered immediate output.
    assign csr_addr = imm_i_reg[11:0];
    assign sync_trap_pending = !is_instruction_valid_reg || is_ecall_reg || is_ebreak_reg;
    // The decoder flags and merged validity are stable by S_REG_READ_WAIT;
    // register the trap-pending decision in S_REG_READ so the FSM/fetch-buffer
    // control fanout starts from a local register instead of the decoder bank.
    always_ff @(posedge clk) begin
        if (rst)
            sync_trap_pending_reg <= 1'b0;
        else
            sync_trap_pending_reg <= sync_trap_pending;
    end
    assign sync_trap_cause = !is_instruction_valid_reg ? TRAP_CAUSE_ILLEGAL_INSTR :
                             is_ebreak_reg ? TRAP_CAUSE_BREAKPOINT :
                             TRAP_CAUSE_ECALL_MMODE;
    assign sync_trap_mtval = !is_instruction_valid_reg ? ir_reg : 32'h0;

    // Register the interrupt request decision as part of the external
    // interrupt input synchronization stage. The lookahead uses the raw
    // interrupt inputs (which the CSR file latches on the same clock edge) and
    // the current CSR enable/status values, so the FSM and fetch-buffer
    // control fanout starts from a local register instead of a deep cone from
    // the CSR file. Trap entry and MRET use their next MSTATUS.MIE value so the
    // registered decision stays cycle-aligned with the CSR state.
    assign interrupt_pending_next = {
        csr_mie[MIE_MEIE_BIT] && meip,
        csr_mie[MIE_MSIE_BIT] && msip,
        csr_mie[MIE_MTIE_BIT] && mtip
    };

    always_comb begin
        if (csr_trap_entry)
            mstatus_mie_next = 1'b0;
        else if (csr_trap_return)
            mstatus_mie_next = csr_mstatus[MSTATUS_MPIE_BIT];
        else
            mstatus_mie_next = csr_mstatus[MSTATUS_MIE_BIT];
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            interrupt_ready_reg <= 1'b0;
            interrupt_cause <= 32'h0;
        end else begin
            interrupt_ready_reg <= mstatus_mie_next && (|interrupt_pending_next);

            // Standard machine-level interrupt priority: MEI > MSI > MTI.
            if (interrupt_pending_next[2])
                interrupt_cause <= TRAP_CAUSE_MEI;
            else if (interrupt_pending_next[1])
                interrupt_cause <= TRAP_CAUSE_MSI;
            else if (interrupt_pending_next[0])
                interrupt_cause <= TRAP_CAUSE_MTI;
            else
                interrupt_cause <= 32'h0;
        end
    end

    // Keep req_halt out of interrupt_taken so the halt gate does not feed the
    // long interrupt -> WFI -> fetch/IR control cone. Callers already give
    // req_halt explicit priority over interrupt entry.
    assign interrupt_taken = interrupt_ready_reg && !mem_req_inflight;
    
    // ============================================================
    // State Register (Flip-Flop Based FSM)
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst)
            current_state <= S_BOOT;
        else
            current_state <= next_state;
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            wfi_active <= 1'b0;
        end else begin
            if (current_state == S_REG_READ_WAIT && is_wfi_reg && !sync_trap_pending_reg)
                wfi_active <= 1'b1;

            if (interrupt_taken || req_halt)
                wfi_active <= 1'b0;
        end
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            msip_reg <= 1'b0;
            mtip_reg <= 1'b0;
            meip_reg <= 1'b0;
        end else begin
            msip_reg <= msip;
            mtip_reg <= mtip;
            meip_reg <= meip;
        end
    end
    
    // ============================================================
    // Staging Register Implementations (All Flip-Flops)
    // ============================================================
    
    // Instruction Register and Validity Tracking
    // Now stores the decompressed 32-bit instruction (expanded from 16-bit if compressed)
    // is_instruction_valid_reg tracks instruction validity through the pipeline:
    // - Reset to 1 (assume valid on startup)
    // - Populated with decompressor validity when instruction fetched (ir_write)
    // - ANDed with decoder validity during S_DECODE_WAIT
    always_ff @(posedge clk) begin
        if (rst) begin
            ir_reg <= 32'h0;
            instr_pc_reg <= 32'h0;
            instr_pc_next_reg <= 32'h0;
            is_instruction_valid_reg <= 1'b1;  // Assume valid on startup
            rd_is_x0 <= 1'b0;
            rs1_is_x0 <= 1'b0;
            rs2_is_x0 <= 1'b0;
        end else if (ir_write) begin
            ir_reg <= fetched_instruction;  // Use fetch buffer output
            instr_pc_reg <= pc;  // Capture PC of this instruction alongside the decode outputs
            is_instruction_valid_reg <= fetched_valid;  // Capture fetch buffer validity
        end else if (current_state == S_DECODE_WAIT) begin
            instr_pc_next_reg <= instr_pc_reg + pc_increment;  // Capture sequential fall-through PC
            rd_is_x0 <= (rd_reg == 5'd0);
            rs1_is_x0 <= (rs1_reg == 5'd0);
            rs2_is_x0 <= (rs2_reg == 5'd0);
            // The decoder's registered instruction_valid output becomes stable in
            // S_DECODE_WAIT after being registered on the S_DECODE clock edge. This merge combines
            // decompressor and decoder validity checks for the current instruction.
            // AND with decoder validity - instruction must be valid from both
            // decompressor and decoder to be considered valid
            is_instruction_valid_reg <= is_instruction_valid_reg & instruction_valid;
        end
    end
    
    // Operand Registers (Integer)
    always_ff @(posedge clk) begin
        if (rst) begin
            a_reg <= 32'h0;
            b_reg <= 32'h0;
        end else begin
            if (a_reg_write) a_reg <= rs1_is_x0 ? 32'd0 : rs1_data;
            if (b_reg_write) b_reg <= rs2_is_x0 ? 32'd0 : rs2_data;
        end
    end
    
    // ============================================================
    // FP Operand Registers (Conditional Generation)
    // ============================================================
    generate
        if (ENABLE_F_EXT) begin : gen_fp_operand_regs
            always_ff @(posedge clk) begin
                if (rst) begin
                    fa_reg <= 32'h0;
                    fb_reg <= 32'h0;
                    fc_reg <= 32'h0;
                end else begin
                    if (fa_reg_write) fa_reg <= fs1_data;
                    if (fb_reg_write) fb_reg <= fs2_data;
                    if (fc_reg_write) fc_reg <= fs3_data;
                end
            end
        end else begin : gen_no_fp_operand_regs
            // F extension disabled: Tie registers to zero
            assign fa_reg = 32'd0;
            assign fb_reg = 32'd0;
            assign fc_reg = 32'd0;
        end
    endgenerate
    
    // Result Registers
    always_ff @(posedge clk) begin
        if (rst) begin
            alu_out_reg <= 32'h0;
            fpu_out_reg <= 32'h0;
            mdr <= 32'h0;
            csr_rdata_reg <= 32'h0;
        end else begin
            if (alu_out_write) begin
                // S_MEM_ADDR still needs the address register updated in a single state so the
                // following MEM_READ/MEM_WRITE state can use it immediately. Compute the
                // address from a dedicated registered operand/offset mux rather than the
                // shared execute ALU operand mux (which depends on current_state).
                if (current_state == S_MEM_ADDR)
                    alu_out_reg <= mem_addr_sum;
                else
                    alu_out_reg <= alu_data;
            end
            if (ENABLE_F_EXT && fpu_out_write) fpu_out_reg <= fp_to_int_reg ? fpu_int_result : fpu_fp_result;
            else if (fpu_out_write) fpu_out_reg <= 32'd0;  // F extension disabled
            if (mdr_write) mdr <= formatted_load_data;
            if (csr_rdata_write) csr_rdata_reg <= csr_rdata;
        end
    end
    
    // Control-Flow Target Register
    // Pre-compute branch and jump targets during DECODE_WAIT/EXECUTE to break timing path
    // For B-type and JAL: instr_pc_reg + immediate is computed during S_DECODE_WAIT
    // For JALR: a_reg + imm_i is computed during EXECUTE (after a_reg is stable)
    // Note: Halfword alignment (~32'h1) is used because RV32C compressed instructions
    // can be 2-byte aligned. For non-compressed RV32I-only, this would be ~32'h3.
    always_ff @(posedge clk) begin
        if (rst)
            control_target_reg <= 32'h0;
        else begin
            if (control_target_write)
                control_target_reg <= control_target_next;
        end
    end

    
    // Completed Instruction Registers (captured at instruction completion)
    // Capture when current_state is in a completion state AND we're about to leave it
    // Delayed instr_complete signal for proper trace timing
    // Capture happens on cycle N when instr_complete_internal goes high
    // Output port sees delayed version on cycle N+1 after values have settled
    always_ff @(posedge clk) begin
        if (rst)
            instr_complete <= 1'b0;
        else
            instr_complete <= instr_complete_internal;
    end
    
    // Capture completed instruction info when instruction finishes
    always_ff @(posedge clk) begin
        if (rst) begin
            completed_pc_reg <= 32'h0;
            completed_instr_reg <= 32'h0;
            trace_rs1_data_reg <= 32'h0;
            trace_rs2_data_reg <= 32'h0;
            trace_rd_data_reg <= 32'h0;
        end else if (instr_complete_internal) begin
            completed_pc_reg <= instr_pc_reg;
            completed_instr_reg <= ir_reg;
            trace_rs1_data_reg <= a_reg;
            trace_rs2_data_reg <= b_reg;
            trace_rd_data_reg <= rd_data;
        end
    end
    
    // Track whether the ALU request valid/ready handshake has completed in S_EXECUTE.
    always_ff @(posedge clk) begin
        if (rst)
            alu_req_sent <= 1'b0;
        else if (current_state != S_EXECUTE)
            alu_req_sent <= 1'b0;  // Reset when leaving S_EXECUTE
        else if (alu_in_valid && alu_in_ready)
            alu_req_sent <= 1'b1;  // Mark as accepted after handshake
    end
    
    // Track whether the ALU request valid/ready handshake has completed in S_ATOMIC_RMW.
    always_ff @(posedge clk) begin
        if (rst)
            alu_req_sent_rmw <= 1'b0;
        else if (current_state != S_ATOMIC_RMW)
            alu_req_sent_rmw <= 1'b0;  // Reset when leaving S_ATOMIC_RMW
        else if (alu_in_valid && alu_in_ready)
            alu_req_sent_rmw <= 1'b1;  // Mark as accepted after handshake
    end
    
    // Track if FPU start pulse has been sent (for multi-cycle FP operations)
    always_ff @(posedge clk) begin
        if (rst)
            fpu_start_sent <= 1'b0;
        else if (current_state != S_EXECUTE)
            fpu_start_sent <= 1'b0;  // Reset when leaving S_EXECUTE
        else if (fpu_start)
            fpu_start_sent <= 1'b1;  // Mark as sent after pulsing
    end
    
    // ============================================================
    // LR/SC Reservation Tracking (A Extension)
    // ============================================================
    always_ff @(posedge clk) begin
        if (rst) begin
            reservation_valid <= 1'b0;
            reservation_addr <= 32'h0;
            sc_success_reg <= 1'b0;
        end else begin
            // Set reservation on LR.W completion (in S_MEM_READ with dmem_ready_internal)
            if (is_lr_reg && current_state == S_MEM_READ && dmem_ready_internal) begin
                reservation_valid <= 1'b1;
                reservation_addr <= alu_out_reg;  // Address from ALU (rs1 + 0)
            end
            // Clear reservation on SC.W (any SC, regardless of success)
            else if (is_sc_reg && current_state == S_MEM_WRITE && dmem_ready_internal) begin
                sc_success_reg <= sc_success;
                reservation_valid <= 1'b0;
            end
            // Clear reservation on any write to the reserved address (except SC.W writes)
            else if (dmem_we_internal && reservation_valid && dmem_addr_internal == reservation_addr && !is_sc_reg) begin
                reservation_valid <= 1'b0;
            end
        end
    end
    
    // ============================================================
    // RV32C Fetch Buffer Module Instantiation (with integrated decompressor)
    // ============================================================
    
    assign control_flow_redirect =
        (current_state == S_BRANCH && take_branch) ||
        (current_state == S_WRITEBACK && jump_reg) ||
        (current_state == S_FETCH && !req_halt && interrupt_taken) ||
        (current_state == S_REG_READ_WAIT &&
         (sync_trap_pending_reg || is_mret_reg));
    // All four redirect cases already assert pc_write in their state, so the
    // fetch-buffer invalidation does not need a separate pc_write combinational
    // fanin.
    assign invalidate_fetch_buffer = control_flow_redirect;

    // Instantiate fetch buffer module
    // Note: The fetch buffer consumes staged D-channel response data, registers
    // the assembled instruction in its own cycle, then decompresses it in the
    // following cycle. This preserves the response-registration boundary and
    // splits assembly from decompression at the cost of one extra fetch cycle.
    fetch_buffer u_fetch_buffer (
        .clk(clk),
        .rst(rst),
        .imem_data(imem_data_staging_reg), // Staged memory read data from D channel
        .imem_ready(imem_ready_internal),  // Staged fetch response available
        .pc(pc),
        .ir_write(ir_write),
        .invalidate_buffer(invalidate_fetch_buffer),
        .instruction(fetched_instruction),
        .valid(fetched_valid),
        .instruction_ready(fetch_instruction_ready),
        .pc_inc_2(pc_inc_2)
    );
    
    // ============================================================
    // Program Counter with Multi-Cycle Control
    // ============================================================
    // TIMING OPTIMIZATION: Branch/jump targets are pre-computed and registered
    // during DECODE (for B-type/JAL) or EXECUTE (for JALR) to break the critical
    // timing path from adder to PC in the same cycle.
    logic [31:0] next_pc_value;
    
    always_comb begin
        next_pc_value = instr_pc_next_reg;

        case (current_state)
            S_BOOT: begin
                next_pc_value = boot_addr;
            end
            S_FETCH: begin
                if (!req_halt && interrupt_taken)
                    next_pc_value = csr_mtvec;
            end
            S_REG_READ_WAIT: begin
                if (sync_trap_pending_reg)
                    next_pc_value = csr_mtvec;
                else if (is_mret_reg)
                    next_pc_value = csr_mepc;
            end
            S_BRANCH: begin
                if (take_branch)
                    next_pc_value = control_target_reg;
            end
            S_WRITEBACK: begin
                if (jump_reg)
                    next_pc_value = control_target_reg;
            end
            default: begin
                next_pc_value = instr_pc_next_reg;
            end
        endcase
    end

    assign pc_increment = pc_inc_2 ? 32'd2 : 32'd4;
    
    always_ff @(posedge clk) begin
        if (rst)
            pc <= 32'h0;
        else if (pc_write)
            pc <= next_pc_value;
    end
    
    // Halted signal
    assign halted = (current_state == S_HALT);
    
    // ============================================================
    // Internal Memory Address Assignments
    // ============================================================
    assign imem_addr_internal = pc;
    assign instruction = ir_reg;  // Use registered instruction
    
    // ============================================================
    // FSM Next-State Logic
    // ============================================================
    always_comb begin
        next_state = current_state;
        
        case (current_state)
            S_BOOT: begin
                if (req_halt)
                    next_state = S_HALT;
                else if (boot)
                    next_state = S_FETCH;
                else
                    next_state = S_BOOT;
            end
            
            S_FETCH: begin
                if (req_halt)
                    next_state = S_HALT;
                else if (interrupt_taken || wfi_active)
                    next_state = S_FETCH;
                // Wait for the registered fetch-buffer instruction to be consumed
                // before leaving FETCH.
                else if (fetch_instruction_ready)
                    next_state = S_DECODE;
                else
                    next_state = S_FETCH;
            end
            
            S_DECODE: begin
                // Decode instruction into the registered decoder outputs, then allow one
                // setup cycle for the registered decode outputs before launching the
                // BRAM read pipeline.
                next_state = S_DECODE_WAIT;
            end

            S_DECODE_WAIT: begin
                // Give decode outputs one full cycle to drive regfile/CSR addresses and
                // register decode-dependent validity/branch targets before the BRAM read starts.
                // Always transition through S_REG_READ and S_REG_READ_WAIT to cover the
                // two-cycle BRAM read latency.
                next_state = S_REG_READ;
            end
            
            // S_REG_READ: Wait for the internal BRAM pipeline stage
            S_REG_READ: begin
                next_state = S_REG_READ_WAIT;
            end

            // S_REG_READ_WAIT: BRAM data is now visible on the module outputs
            // Uses opcode_reg (captured in S_DECODE) to determine next state
            S_REG_READ_WAIT: begin
                if (sync_trap_pending_reg) begin
                    next_state = S_FETCH;
                end else begin
                    // Now register file data is available, proceed based on instruction type
                    case (opcode_reg)
                        7'b0110011,  // R-type
                        7'b0010011,  // I-type arithmetic
                        7'b0110111,  // LUI
                        7'b0010111,  // AUIPC
                        7'b1101111,  // JAL
                        7'b1100111:  // JALR
                            next_state = S_EXECUTE;
                        
                        7'b1010011,  // OP_FP: FP computational instructions
                        7'b1000011,  // OP_FMADD: Fused multiply-add
                        7'b1000111,  // OP_FMSUB: Fused multiply-sub
                        7'b1001011,  // OP_FNMSUB: Fused negate-multiply-sub
                        7'b1001111:  // OP_FNMADD: Fused negate-multiply-add
                            next_state = S_EXECUTE;  // FP operations execute in S_EXECUTE
                        
                        7'b0000011,  // Load (integer: LW, LH, LB, LHU, LBU)
                        7'b0000111,  // Load FP (FLW)
                        7'b0100011,  // Store (integer: SW, SH, SB)
                        7'b0100111:  // Store FP (FSW)
                            next_state = S_MEM_ADDR;
                        
                        7'b0101111:  // AMO (Atomic operations - A extension)
                            next_state = S_MEM_ADDR;
                        
                        7'b1100011:  // Branch
                            next_state = S_EXECUTE;
                        
                        7'b1110011: begin  // SYSTEM
                            if (is_csr_reg)
                                next_state = S_CSR;
                            else if (is_mret_reg || is_wfi_reg)
                                next_state = S_FETCH;
                            else
                                next_state = S_FETCH;
                        end

                        7'b0001111:  // FENCE
                            next_state = S_FETCH;
                        
                        default: next_state = S_HALT;  // Unknown instruction - halt for debug
                    endcase
                end
            end
            
            S_EXECUTE: begin
                if (branch_reg) begin
                    next_state = S_BRANCH;
                end else if ((fp_reg_write_reg || fp_to_int_reg) && !is_fp_load_reg) begin
                    // FP computational operations may be multi-cycle (e.g., FP division)
                    // But FP loads/stores go through memory states (not handled here)
                    // FP operations - wait for FPU ready
                    if (fpu_ready) begin
                        next_state = S_WRITEBACK;
                    end else begin
                        next_state = S_EXECUTE;  // Wait for multi-cycle FPU operation
                    end
                // Integer ALU operations may be multi-cycle (e.g., division)
                end else if (alu_req_sent && alu_out_valid) begin
                    next_state = S_WRITEBACK;
                end else begin
                    next_state = S_EXECUTE;  // Wait for multi-cycle ALU operation
                end
            end
            
            S_MEM_ADDR: begin
                if (mem_read_reg)
                    next_state = S_MEM_READ;
                else
                    next_state = S_MEM_WRITE;
            end
            
            S_MEM_READ: begin
                // Wait for data memory ready (unified interface)
                if (dmem_ready_internal) begin
                    if (is_amo_reg) begin
                        next_state = S_ATOMIC_RMW;  // AMO: proceed to RMW phase
                    end else begin
                        next_state = S_WRITEBACK;   // Normal load or LR.W
                    end
                end else begin
                    next_state = S_MEM_READ;
                end
            end
            
            S_MEM_WRITE: begin
                // Wait for data memory ready (unified interface)
                if (dmem_ready_internal) begin
                    if (is_sc_reg) begin
                        next_state = S_WRITEBACK;  // SC.W: write success/failure to rd
                    end else begin
                        next_state = S_FETCH;      // Normal store
                    end
                end else begin
                    next_state = S_MEM_WRITE;
                end
            end
            
            S_WRITEBACK: begin
                next_state = S_FETCH;
            end
            
            S_BRANCH: begin
                next_state = S_FETCH;
            end
            
            S_CSR: begin
                next_state = S_WRITEBACK;
            end
            
            S_ATOMIC_RMW: begin
                // Wait for the ALU response and data-memory write completion before writeback.
                if (alu_req_sent_rmw && alu_out_valid && dmem_ready_internal)
                    next_state = S_WRITEBACK;
                else
                    next_state = S_ATOMIC_RMW;
            end
            
            S_HALT: begin
                next_state = S_HALT;
            end
            
            default: begin
                next_state = S_HALT;
            end
        endcase
    end
    
    // ============================================================
    // FSM Control Signal Output Logic
    // ============================================================
    always_comb begin
        // Default all control signals to inactive
        ir_write = 1'b0;
        a_reg_write = 1'b0;
        b_reg_write = 1'b0;
        fa_reg_write = 1'b0;
        fb_reg_write = 1'b0;
        fc_reg_write = 1'b0;
        alu_out_write = 1'b0;
        fpu_out_write = 1'b0;
        mdr_write = 1'b0;
        csr_rdata_write = 1'b0;
        pc_write = 1'b0;
        reg_write_en = 1'b0;
        fp_reg_write_en = 1'b0;
        imem_req_internal = 1'b0;
        dmem_req_internal = 1'b0;
        instr_complete_internal = 1'b0;
        alu_in_valid = 1'b0;  // Default ALU request to inactive
        fpu_start = 1'b0;  // Default FPU start to inactive
        control_target_write = 1'b0;
        csr_trap_entry = 1'b0;
        csr_trap_mepc = 32'h0;
        csr_trap_mcause = 32'h0;
        csr_trap_mtval = 32'h0;
        csr_trap_return = 1'b0;
        
        case (current_state)
            S_BOOT:
                pc_write = boot && !req_halt;

            S_FETCH: begin
                // Do not launch a new fetch request on an interrupt-trap cycle,
                // but let an already-ready fetch-buffer instruction be consumed
                // independently of interrupt_taken. On trap entry
                // control_flow_redirect invalidates the fetch buffer, so the
                // stale ir_reg value is overwritten by the handler fetch. This
                // keeps the interrupt/trap control cone off ir_write.
                if (!req_halt && !wfi_active) begin
                    if (!interrupt_taken)
                        imem_req_internal = !imem_data_staging_valid;
                    if (fetch_instruction_ready)
                        ir_write = 1'b1;
                end
                if (req_halt) begin
                    // Next-state logic sends the CPU to S_HALT; leave PC/trap
                    // state untouched and suppress fetch/trap actions.
                end else if (interrupt_taken) begin
                    pc_write = 1'b1;
                    csr_trap_entry = 1'b1;
                    csr_trap_mepc = pc;
                    csr_trap_mcause = interrupt_cause;
                    csr_trap_mtval = 32'h0;
                end
            end
            
            S_DECODE: begin
                // Decode the registered instruction in its own cycle.
            end

            S_DECODE_WAIT: begin
                // Present decoded addresses to the register file.
                // Register data will be captured in S_REG_READ_WAIT after BRAM latency.
                if (branch_reg || (jump_reg && !alu_src_reg))
                    control_target_write = 1'b1;
            end

            S_REG_READ: begin
                // CSR software reads use a registered one-hot address decode in the
                // CSR file followed by a combinational read mux. S_DECODE_WAIT
                // presents the CSR address, the decoded select becomes available one
                // cycle later, and S_REG_READ latches that old value before any write
                // side effect in S_CSR.
                if (is_csr_reg)
                    csr_rdata_write = 1'b1;
            end
            
            // S_REG_READ_WAIT: Capture BRAM register file read data
            // This state captures register data after BRAM synchronous read
            S_REG_READ_WAIT: begin
                // BRAM data is now available, capture it
                a_reg_write = 1'b1;
                b_reg_write = 1'b1;
                // FP register reads (for FP operations) - using registered signals
                if (fp_reg_write_reg || fp_to_int_reg || int_to_fp_reg || is_fp_store_reg) begin
                    fa_reg_write = 1'b1;
                    fb_reg_write = 1'b1;
                    fc_reg_write = 1'b1;  // Always read rs3 for fused multiply-add
                end
                if (sync_trap_pending_reg) begin
                    pc_write = 1'b1;
                    csr_trap_entry = 1'b1;
                    csr_trap_mepc = instr_pc_reg;
                    csr_trap_mcause = sync_trap_cause;
                    csr_trap_mtval = sync_trap_mtval;
                end else if (is_fence_reg) begin
                    // FENCE permanently completes here after register reads.
                    pc_write = 1'b1;
                    instr_complete_internal = 1'b1;
                end else if (is_mret_reg) begin
                    pc_write = 1'b1;
                    csr_trap_return = 1'b1;
                    instr_complete_internal = 1'b1;
                end else if (is_wfi_reg) begin
                    pc_write = 1'b1;
                    instr_complete_internal = 1'b1;
                end
            end
            
            S_EXECUTE: begin
                if (branch_reg) begin
                    // Wait one cycle for branch_unit to register the branch comparison result.
                end
                // Integer ALU operations
                else if (!fp_reg_write_reg && !fp_to_int_reg) begin
                    // Hold the request valid until the ALU accepts it.
                    alu_in_valid = !alu_req_sent;
                    
                    if (alu_req_sent && alu_out_valid) begin
                        alu_out_write = 1'b1;
                    end
                    
                    // Capture JALR target (a_reg + imm_i_reg) during EXECUTE.
                    if (jump_reg && alu_src_reg)
                        control_target_write = 1'b1;
                end
                // FP operations (may be multi-cycle, e.g., division)
                else begin
                    // Pulse fpu_start only on first cycle in S_EXECUTE
                    fpu_start = !fpu_start_sent;
                    
                    if (fpu_ready) begin
                        fpu_out_write = 1'b1;
                    end
                end
            end
            
            S_MEM_ADDR: begin
                alu_out_write = 1'b1;
            end
            
            S_MEM_READ: begin
                dmem_req_internal = 1'b1;
                if (dmem_ready_internal)
                    mdr_write = 1'b1;
            end
            
            S_MEM_WRITE: begin
                dmem_req_internal = 1'b1;
                if (dmem_ready_internal) begin
                    pc_write = 1'b1;
                    instr_complete_internal = 1'b1;
                end
            end
            
            S_WRITEBACK: begin
                // Enable write to integer regfile (for integer ops and FP-to-int conversions)
                reg_write_en = 1'b1;
                // Enable write to FP regfile (for FP ops)
                fp_reg_write_en = 1'b1;
                pc_write = 1'b1;
                instr_complete_internal = 1'b1;
            end
            
            S_BRANCH: begin
                pc_write = 1'b1;
                instr_complete_internal = 1'b1;
            end
            
            S_CSR: begin
                // CSR operations: CSR read/modify happens here
                // CSR state transitions to WRITEBACK, which will complete the instruction
                // Don't set instr_complete here - let WRITEBACK do it
            end
            
            S_ATOMIC_RMW: begin
                // Atomic read-modify-write phase for AMO instructions
                // Hold the request valid until the ALU accepts it.
                alu_in_valid = !alu_req_sent_rmw;
                
                // Wait for the ALU's registered result before issuing the write request.
                dmem_req_internal = alu_req_sent_rmw && alu_out_valid;
                
                if (alu_req_sent_rmw && alu_out_valid && dmem_ready_internal) begin
                    alu_out_write = 1'b1;  // Capture computed result for memory write
                end
            end
            
            S_HALT: begin
                // HALT state: all control signals remain inactive
                // Note: instr_complete_internal should NOT be asserted here
                // It's already asserted when transitioning TO halt (see below)
            end
            
            default: begin
                // All inactive
            end
        endcase
        
    end
    
    // ============================================================
    // ============================================================
    // Module Instantiations
    // ============================================================
    
    // Branch Decision Unit (registers the branch-taken result for the branch stage)
    branch_unit u_branch_unit (
        .clk(clk),
        .rst(rst),
        .branch(branch_reg),
        .funct3(funct3_reg),
        .rs1_data(a_reg),
        .rs2_data(b_reg),
        .take_branch(take_branch)
    );
    
    // Decoder instantiation (registers decode outputs during S_DECODE)
    decoder #(
        .ENABLE_M_EXT(ENABLE_M_EXT),
        .ENABLE_F_EXT(ENABLE_F_EXT)
    ) u_decoder (
        .clk(clk),
        .rst(rst),
        .decode_en(current_state == S_DECODE),
        .instruction(ir_reg),
        .opcode(opcode_reg),
        .rd(rd_reg),
        .rs1(rs1_reg),
        .rs2(rs2_reg),
        .funct3(funct3_reg),
        .funct7(funct7_reg),
        .imm_i(imm_i_reg),
        .imm_s(imm_s_reg),
        .imm_b(imm_b_reg),
        .imm_u(imm_u_reg),
        .imm_j(imm_j_reg),
        .alu_op(alu_op_reg),
        .alu_src(alu_src_reg),
        .reg_write(reg_write_reg),
        .mem_write(mem_write_reg),
        .mem_read(mem_read_reg),
        .mem_to_reg(mem_to_reg_reg),
        .branch(branch_reg),
        .jump(jump_reg),
        .is_ecall(is_ecall_reg),
        .is_ebreak(is_ebreak_reg),
        .is_mret(is_mret_reg),
        .is_wfi(is_wfi_reg),
        .is_fence(is_fence_reg),
        .is_csr(is_csr_reg),
        .is_auipc(is_auipc_reg),
        .is_lr(is_lr_reg),
        .is_sc(is_sc_reg),
        .is_amo(is_amo_reg),
        .funct5(funct5_reg),
        // F extension outputs
        .fpu_op(fpu_op_reg),
        .fp_reg_write(fp_reg_write_reg),
        .fp_to_int(fp_to_int_reg),
        .int_to_fp(int_to_fp_reg),
        .is_fp_load(is_fp_load_reg),
        .is_fp_store(is_fp_store_reg),
        .instruction_valid(instruction_valid)
    );
    
    // Register file instantiation (write enable gated by FSM)
    // Uses dual-banked BRAM with 2-cycle read latency, handled by S_REG_READ and
    // S_REG_READ_WAIT states
    // x0 write gating: prevent writes to x0 (derived from the registered decode-time flag)
    logic reg_write_x0_gate;
    assign reg_write_x0_gate = !rd_is_x0;
    
    regfile u_regfile (
        .clk(clk),
        .we(reg_write_en & reg_write_reg & reg_write_x0_gate),  // Gated by FSM and x0 check
        .rs1_addr(rs1_reg),  // From decoder's registered outputs, BRAM samples on next clock edge
        .rs2_addr(rs2_reg),  // From decoder's registered outputs, BRAM samples on next clock edge
        .rd_addr(rd_reg),
        .rd_data(rd_data),
        .rs1_data(rs1_data),
        .rs2_data(rs2_data)
    );
    
    // ALU operation selection (multi-cycle: may need different ops for different states)
    logic [4:0] alu_op_mux;
    always_comb begin
        // Default: use the operation from decoder
        alu_op_mux = alu_op_reg;
        
        // Special case for S_MEM_ADDR: always use ADD for address calculation
        // even if the instruction is an AMO with a different operation
        if (current_state == S_MEM_ADDR) begin
            alu_op_mux = 5'b00000;  // ALU_ADD
        end
    end
    
    always_comb begin
        control_target_next = control_target_reg;

        if (current_state == S_DECODE_WAIT) begin
            if (branch_reg)
                control_target_next = (instr_pc_reg + imm_b_reg) & ~32'h1;
            else if (jump_reg && !alu_src_reg)
                control_target_next = (instr_pc_reg + imm_j_reg) & ~32'h1;
        end else if (current_state == S_EXECUTE && jump_reg && alu_src_reg) begin
            control_target_next = (a_reg + imm_i_reg) & ~32'h1;
        end
    end

    // Dedicated memory-address calculation path: operands depend only on
    // registered decode/operand values, never on the FSM state decode.
    always_comb begin
        if (is_amo_reg || is_lr_reg || is_sc_reg)
            mem_addr_offset = 32'h0;
        else if (mem_write_reg || is_fp_store_reg)
            mem_addr_offset = imm_s_reg;
        else
            mem_addr_offset = imm_i_reg;
    end
    assign mem_addr_sum = a_reg + mem_addr_offset;

    // ALU source selection (multi-cycle: uses registered operands and control)
    always_comb begin
        // Default sources
        alu_a = a_reg;
        // For S-type stores (SW, FSW), use imm_s; for I-type (loads, etc.), use imm_i
        alu_b = alu_src_reg ? ((mem_write_reg || is_fp_store_reg) ? imm_s_reg : imm_i_reg) : b_reg;
        
        // Special case for S_MEM_ADDR with AMO/LR/SC: address is just rs1 (no offset)
        if (current_state == S_MEM_ADDR && (is_amo_reg || is_lr_reg || is_sc_reg)) begin
            alu_a = a_reg;  // rs1
            alu_b = 32'h0;  // No offset for atomic operations
        end
        // Special cases in EXECUTE state
        else if (current_state == S_EXECUTE) begin
            if (is_auipc_reg) begin
                // Use the PC captured for this instruction at decode time
                alu_a = instr_pc_reg;
                alu_b = imm_u_reg;
            end
        end
        // Special case for S_ATOMIC_RMW: compute new value for AMO
        else if (current_state == S_ATOMIC_RMW) begin
            alu_a = mdr;    // Original value from memory
            alu_b = b_reg;  // rs2 data
        end
    end
    
    // ALU instantiation (uses registered control signals)
    alu #(
        .ENABLE_M_EXT(ENABLE_M_EXT)
    ) u_alu (
        .clk(clk),              // NEW: Clock for division unit
        .rst(rst),          // NEW: Reset for division unit
        .a(alu_a),
        .b(alu_b),
        .alu_op(alu_op_mux),    // Use muxed operation (not alu_op_reg directly)
        .in_valid(alu_in_valid),
        .in_ready(alu_in_ready),
        .out_data(alu_data),
        .out_valid(alu_out_valid)
    );
    
    // Memory Interface Module (uses registered control signals)
    // Generates internal data memory signals that will be muxed to unified interface
    mem_interface u_mem_interface (
        .funct3(funct3_reg),
        .mem_write(mem_write_reg),
        .mem_read(mem_read_reg),
        .is_atomic_rmw(current_state == S_ATOMIC_RMW),  // A extension
        .is_mem_write_state(current_state == S_MEM_WRITE), // In S_MEM_WRITE state
        .is_sc(is_sc_reg),                               // A extension
        .sc_success(sc_success),                         // A extension
        .is_fp_store(is_fp_store_reg),                   // F extension
        .alu_result(alu_out_reg),  // Use registered ALU output for address
        .rs2_data(b_reg),           // Use registered rs2 data
        .fs2_data(fs2_data),        // F extension: FP store data
        .dmem_rdata(mem_d_rdata),   // Memory read data from D channel
        .amo_wdata(amo_write_data),     // A extension: muxed AMO write data
        .dmem_addr(dmem_addr_internal),
        .dmem_wdata(dmem_wdata_internal),
        .dmem_we(dmem_we_internal),
        .dmem_size(dmem_size_internal),
        .formatted_load_data(formatted_load_data)
    );
    
    // CSR File Module (uses registered signals)
    csr_file #(
        .ENABLE_M_EXT(ENABLE_M_EXT),
        .ENABLE_F_EXT(ENABLE_F_EXT)
    ) u_csr_file (
        .clk(clk),
        .rst(rst),
        .is_csr(is_csr_reg & (current_state == S_CSR)),  // Gated by FSM
        .instr_complete(instr_complete_internal),         // Instruction completion signal
        .funct3(funct3_reg),
        .rs1(rs1_reg),
        .csr_addr(csr_addr),
        .rs1_data(a_reg),  // Use registered rs1 data
        .trap_entry(csr_trap_entry),
        .trap_mepc_in(csr_trap_mepc),
        .trap_mcause_in(csr_trap_mcause),
        .trap_mtval_in(csr_trap_mtval),
        .trap_return(csr_trap_return),
        .msip(msip_reg),
        .mtip(mtip_reg),
        .meip(meip_reg),
        .fp_fflags_in(fpu_fflags),
        .fp_fflags_we(current_state == S_WRITEBACK && (fp_reg_write_reg || fp_to_int_reg)),
        .csr_rdata(csr_rdata),
        .csr_mtvec_out(csr_mtvec),
        .csr_mepc_out(csr_mepc),
        .csr_mstatus_out(csr_mstatus),
        .csr_mie_out(csr_mie),
        .csr_mip_out(csr_mip),
        .csr_fcsr_out(csr_fcsr)
    );
    
    // ============================================================
    // F Extension: FP Register File and FPU (Conditional Generation)
    // ============================================================
    
    generate
        if (ENABLE_F_EXT) begin : gen_f_ext
            // FP Register File Module
            fp_regfile u_fp_regfile (
                .clk(clk),
                .rst(rst),
                .we(fp_reg_write_en & fp_reg_write_reg),  // Gated by FSM
                .rs1_addr(rs1_reg),  // Use registered decoder outputs for reads
                .rs2_addr(rs2_reg),  // Use registered decoder outputs for reads
                .rs3_addr(instruction[31:27]),  // rs3 field for fused multiply-add
                .rd_addr(rd_reg),
                .rd_data(fd_data),
                .rs1_data(fs1_data),
                .rs2_data(fs2_data),
                .rs3_data(fs3_data)
            );
            
            // FPU rounding mode selection
            // Instruction rm field (funct3) encodes:
            // 000=RNE, 001=RTZ, 010=RDN, 011=RUP, 100=RMM, 111=dynamic (use FCSR.frm)
            assign fpu_rm = (funct3_reg == 3'b111) ? csr_fcsr[7:5] : funct3_reg;
            
            // FPU Module
            fpu u_fpu (
                .clk(clk),                              // NEW: Clock for multi-cycle division
                .rst(rst),                          // NEW: Reset for multi-cycle division
                .fpu_start(fpu_start),                  // NEW: Start FPU operation
                .fs1(int_to_fp_reg ? a_reg : fa_reg),   // Source 1: integer or FP
                .fs2(fb_reg),                           // Source 2: always FP
                .fs3(fc_reg),                           // Source 3: FP (for fused multiply-add)
                .int_src(a_reg),                        // Integer source (for int-to-FP conversions)
                .fpu_op(fpu_op_reg),
                .rm(fpu_rm),
                .fp_result(fpu_fp_result),
                .int_result(fpu_int_result),
                .fflags(fpu_fflags),
                .fpu_ready(fpu_ready)                   // NEW: FPU operation complete
            );
            
        end else begin : gen_no_f_ext
            // F extension disabled: Tie FP signals to safe defaults
            assign fs1_data = 32'd0;
            assign fs2_data = 32'd0;
            assign fs3_data = 32'd0;
            assign fpu_fp_result = 32'd0;
            assign fpu_int_result = 32'd0;
            assign fpu_fflags = 5'd0;
            assign fpu_ready = 1'b1;
            assign fpu_rm = 3'd0;
        end
    endgenerate
    
    // Writeback Multiplexer Module (uses registered signals)
    writeback_mux u_writeback_mux (
        .opcode(opcode_reg),
        .jump(jump_reg),
        .is_csr(is_csr_reg),
        .mem_to_reg(mem_to_reg_reg),
        .is_lr(is_lr_reg),          // A extension
        .is_sc(is_sc_reg),          // A extension
        .is_amo(is_amo_reg),        // A extension
        .sc_success(sc_success_reg), // A extension
        .fp_to_int(fp_to_int_reg),  // F extension
        .imm_u(imm_u_reg),
        .instr_pc_next(instr_pc_next_reg),
        .alu_result(alu_out_reg),  // Use registered ALU output
        .csr_rdata(csr_rdata_reg),  // Use registered CSR read data (old value)
        .formatted_load_data(mdr),  // Use MDR (memory data register)
        .fpu_result(fpu_out_reg),   // F extension: FP-to-int result
        .rd_data(rd_data)
    );
    
    // FP Writeback Data Selection
    // For FP instructions, select between FP result, integer-to-FP result, and FP load
    always_comb begin
        if (fp_to_int_reg) begin
            // FP-to-integer operation: result goes to integer regfile (handled by writeback_mux via fpu_out_reg)
            fd_data = 32'h0;  // Not used
        end else if (is_fp_load_reg) begin
            // Load FP from memory (FLW) - use MDR
            fd_data = mdr;
        end else if (fp_reg_write_reg) begin
            // FP operation result goes to FP regfile
            fd_data = fpu_out_reg;
        end else begin
            // Default
            fd_data = 32'h0;
        end
    end
    
    // ============================================================
    // Memory Address Channel Multiplexing
    // ============================================================
    // In multi-cycle operation, instruction fetch (S_FETCH) and data access
    // (S_MEM_READ/S_MEM_WRITE/S_ATOMIC_RMW) never occur simultaneously.
    // This multiplexer routes either instruction or data signals to the
    // address channel based on FSM state.
    
    always_comb begin
        // Default: no request.
        mem_a_addr  = 32'h0;
        mem_a_wdata = 32'h0;
        mem_a_we    = 1'b0;
        mem_a_size  = 2'b00;
        mem_a_valid = 1'b0;

        // Data accesses take priority in the mux so interrupt/trap fetch
        // suppression on imem_req_internal cannot create a combinational path
        // into the data-channel address/we/wdata payloads.
        if (dmem_req_internal) begin
            mem_a_addr  = dmem_addr_internal;
            mem_a_wdata = dmem_wdata_internal;
            mem_a_we    = dmem_we_internal;
            mem_a_size  = dmem_size_internal;
            mem_a_valid = !mem_req_inflight;
        end else if (imem_req_internal) begin
            // Instruction fetch: read from PC, no write
            mem_a_addr  = imem_addr_internal;
            mem_a_wdata = 32'h0;
            mem_a_we    = 1'b0;
            mem_a_size  = 2'b10; // Always word-sized for instructions
            mem_a_valid = !mem_req_inflight;
        end
    end
    
    // CPU accepts D-channel responses only after an A-channel request handshake
    assign mem_d_ready = mem_req_inflight;
    
    // Debug outputs for trace callback (use captured values at instruction completion)
    assign debug_rs1_data = trace_rs1_data_reg;
    assign debug_rs2_data = trace_rs2_data_reg;
    assign debug_rd_data = trace_rd_data_reg;
    
    // Debug outputs for instruction tracing (completed instruction)
    assign debug_pc = completed_pc_reg;
    assign debug_instruction = completed_instr_reg;
    
    // Debug outputs for current execution state (for hung detection)
    // Use instr_pc_reg in states after DECODE, otherwise use pc
    // This ensures we always have a valid PC that corresponds to the current instruction
    // instr_pc_reg is written during DECODE, so it's valid from EXECUTE onward
    assign debug_current_pc = (current_state > S_DECODE) ? instr_pc_reg : pc;
    assign debug_current_instruction = ir_reg;
    
    // Debug output for FSM state
    assign debug_fsm_state = current_state;
    
    // Boot state indicator
    assign is_booting = (current_state == S_BOOT);

endmodule
`default_nettype wire
