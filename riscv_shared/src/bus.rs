//! Bus device base addresses and memory range validation

/// Rust Peripheral Address Space
/// Base address for Rust peripherals handled by SystemBus (including DRAM)
/// and reached through the host-bus path on FPGA backends.
pub const RUST_PERIPH_BASE: u32 = 0x8000_0000;

/// Limit marker for Rust peripheral region (inclusive upper-half address space)
pub const RUST_PERIPH_LIMIT: u32 = 0xFFFF_FFFF;

/// Base address for SimControl device (tohost register)
pub const SIM_CONTROL_BASE: u32 = 0xF000_0000;

/// Base address for Video device
/// This is the recommended base address for external Video bus devices
pub const VIDEO_BASE: u32 = 0x9000_0000;

/// Base address for Audio device
/// This is the recommended base address for external Audio bus devices
pub const AUDIO_BASE: u32 = 0xA000_0000;

/// Base address for FIFO device
pub const FIFO_BASE: u32 = 0xB000_0000;

/// RTL Peripheral Address Space
/// Base address for RTL peripherals (synthesizable peripherals in Verilog)
pub const RTL_PERIPH_BASE: u32 = 0x0000_0000;

/// Limit address for RTL peripherals (exclusive)
pub const RTL_PERIPH_LIMIT: u32 = 0x8000_0000;

/// SRAM Peripheral (RTL)
pub const SRAM_BASE: u32 = 0x7000_0000;
pub const SRAM_SIZE: u32 = 0x0000_3000; // 12KB

/// SDRAM Peripheral (RTL)
/// The shared window remains Pocket-centric (64 MiB); board-specific physical
/// sizes are documented below (for example the iCE Pi Zero W9825 has 32 MiB).
pub const SDRAM_BASE: u32 = 0x1000_0000;
pub const SDRAM_SIZE: u32 = 0x0400_0000; // 64 MiB
pub const SDRAM_END: u32 = SDRAM_BASE + SDRAM_SIZE - 1;

/// iCE Pi Zero board-specific SDRAM window (W9825G6KH: 32 MiB).
/// The FPGA wrapper decodes this smaller window at the same base address to
/// avoid silent 64 MiB aliasing on hardware with a 32 MiB device.
pub const ICEPI_ZERO_SDRAM_BASE: u32 = SDRAM_BASE;
pub const ICEPI_ZERO_SDRAM_SIZE: u32 = 0x0200_0000; // 32 MiB
pub const ICEPI_ZERO_SDRAM_END: u32 = ICEPI_ZERO_SDRAM_BASE + ICEPI_ZERO_SDRAM_SIZE - 1;

/// GFX2D Peripheral (RTL, default geometry)
pub const GFX2D_BASE: u32 = 0x3000_0000;
pub const GFX2D_SIZE: u32 = 0x0000_8000;

/// GFX2D global register bank (bank 0) offsets
pub const GFX2D_CONTROL_OFFSET: u32 = 0x0000;
pub const GFX2D_FRAME_INDEX_OFFSET: u32 = 0x0004;
pub const GFX2D_LAYER_ENABLE_OFFSET: u32 = 0x0008;
pub const GFX2D_STATUS_OFFSET: u32 = 0x000C;
pub const GFX2D_BUS_MASTER_ADDR_OFFSET: u32 = 0x0010;

/// GFX2D layer register banks: bank 1/2/3 hold layer 0/1/2 SCROLL_X/SCROLL_Y.
pub const GFX2D_LAYER_COUNT: u32 = 3;
pub const GFX2D_LAYER_BANK_STRIDE: u32 = 0x0040;
pub const GFX2D_LAYER0_SCROLL_X_OFFSET: u32 = 0x0040;
pub const GFX2D_LAYER0_SCROLL_Y_OFFSET: u32 = 0x0044;
pub const GFX2D_LAYER1_SCROLL_X_OFFSET: u32 = 0x0080;
pub const GFX2D_LAYER1_SCROLL_Y_OFFSET: u32 = 0x0084;
pub const GFX2D_LAYER2_SCROLL_X_OFFSET: u32 = 0x00C0;
pub const GFX2D_LAYER2_SCROLL_Y_OFFSET: u32 = 0x00C4;

/// GFX2D per-layer RAM windows
pub const GFX2D_CHAR_MAP_OFFSET: u32 = 0x1000;
pub const GFX2D_CHAR_MAP_SIZE: u32 = 0x0400;
pub const GFX2D_CHAR_MAP_LAYER_STRIDE: u32 = 0x0400;
pub const GFX2D_FONT_OFFSET: u32 = 0x4000;
pub const GFX2D_FONT_SIZE: u32 = 0x4000;
pub const GFX2D_PALETTE_OFFSET: u32 = 0x2000;
pub const GFX2D_PALETTE_SIZE: u32 = 0x0400;

/// GFX2D CONTROL register bit masks
pub const GFX2D_CONTROL_ENABLE: u32 = 1 << 0;

/// GFX2D LAYER_ENABLE register bit masks (layer 0 background, 1 foreground, 2 UI).
pub const GFX2D_LAYER_ENABLE_BACKGROUND: u32 = 1 << 0;
pub const GFX2D_LAYER_ENABLE_FOREGROUND: u32 = 1 << 1;
pub const GFX2D_LAYER_ENABLE_UI: u32 = 1 << 2;
pub const GFX2D_LAYER_ENABLE_ALL: u32 =
    GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND | GFX2D_LAYER_ENABLE_UI;
pub const GFX2D_LAYER_ENABLE_RESET: u32 = GFX2D_LAYER_ENABLE_BACKGROUND;

/// Returns the memory-mapped address of the GFX2D CONTROL register.
pub const fn gfx2d_control_addr() -> u32 {
    GFX2D_BASE + GFX2D_CONTROL_OFFSET
}

/// Returns the memory-mapped address of the GFX2D LAYER_ENABLE register.
pub const fn gfx2d_layer_enable_addr() -> u32 {
    GFX2D_BASE + GFX2D_LAYER_ENABLE_OFFSET
}

/// Returns the offset of layer `layer`'s SCROLL_X register (0 <= layer < 3).
pub const fn gfx2d_scroll_x_offset(layer: u32) -> u32 {
    (layer + 1) * GFX2D_LAYER_BANK_STRIDE
}

/// Returns the offset of layer `layer`'s SCROLL_Y register (0 <= layer < 3).
pub const fn gfx2d_scroll_y_offset(layer: u32) -> u32 {
    gfx2d_scroll_x_offset(layer) + 4
}

/// Returns the memory-mapped address of layer `layer`'s SCROLL_X register.
pub const fn gfx2d_scroll_x_addr(layer: u32) -> u32 {
    GFX2D_BASE + gfx2d_scroll_x_offset(layer)
}

/// Returns the memory-mapped address of layer `layer`'s SCROLL_Y register.
pub const fn gfx2d_scroll_y_addr(layer: u32) -> u32 {
    GFX2D_BASE + gfx2d_scroll_y_offset(layer)
}

/// Returns the offset of layer `layer`'s CHAR_MAP window (0 <= layer < 3).
pub const fn gfx2d_char_map_layer_offset(layer: u32) -> u32 {
    GFX2D_CHAR_MAP_OFFSET + layer * GFX2D_CHAR_MAP_LAYER_STRIDE
}

/// Returns the memory-mapped address of layer `layer`'s CHAR_MAP window.
pub const fn gfx2d_char_map_layer_addr(layer: u32) -> u32 {
    GFX2D_BASE + gfx2d_char_map_layer_offset(layer)
}

/// Returns the memory-mapped address of the GFX2D BUS_MASTER_ADDR register.
/// A non-zero value triggers an in-place word bitwise-NOT operation at that
/// address, then the register clears to zero on completion.
pub const fn gfx2d_bus_master_addr() -> u32 {
    GFX2D_BASE + GFX2D_BUS_MASTER_ADDR_OFFSET
}

/// Returns the memory-mapped address of the GFX2D FRAME_INDEX register.
pub const fn gfx2d_frame_index_addr() -> u32 {
    GFX2D_BASE + GFX2D_FRAME_INDEX_OFFSET
}

/// GFX2D framebuffer-variant register offsets (same MMIO aperture as the
/// display peripheral, with a framebuffer-specific register layout).
pub const GFX2D_FRAMEBUFFER_START_OFFSET: u32 = 0x0000;
pub const GFX2D_FRAMEBUFFER_BASE_OFFSET: u32 = 0x0010;
pub const GFX2D_FRAMEBUFFER_STRIDE_OFFSET: u32 = 0x0014;
pub const GFX2D_FRAMEBUFFER_STATUS_OFFSET: u32 = 0x000C;

/// GFX2D framebuffer FRAME_START trigger bit mask.
pub const GFX2D_FRAMEBUFFER_START_TRIGGER: u32 = 1 << 0;

/// GFX2D framebuffer STATUS register bit masks.
pub const GFX2D_FRAMEBUFFER_STATUS_BUSY: u32 = 1 << 0;
pub const GFX2D_FRAMEBUFFER_STATUS_DONE: u32 = 1 << 1;
pub const GFX2D_FRAMEBUFFER_STATUS_ERROR: u32 = 1 << 2;

/// Returns the memory-mapped address of the GFX2D framebuffer FRAME_START register.
pub const fn gfx2d_framebuffer_start_addr() -> u32 {
    GFX2D_BASE + GFX2D_FRAMEBUFFER_START_OFFSET
}

/// Returns the memory-mapped address of the GFX2D framebuffer FRAMEBUFFER_BASE register.
pub const fn gfx2d_framebuffer_base_addr() -> u32 {
    GFX2D_BASE + GFX2D_FRAMEBUFFER_BASE_OFFSET
}

/// Returns the memory-mapped address of the GFX2D framebuffer FRAMEBUFFER_STRIDE register.
pub const fn gfx2d_framebuffer_stride_addr() -> u32 {
    GFX2D_BASE + GFX2D_FRAMEBUFFER_STRIDE_OFFSET
}

/// Returns the memory-mapped address of the GFX2D framebuffer STATUS register.
pub const fn gfx2d_framebuffer_status_addr() -> u32 {
    GFX2D_BASE + GFX2D_FRAMEBUFFER_STATUS_OFFSET
}

/// System Controller Peripheral (RTL)
pub const SYSCTRL_BASE: u32 = 0x2000_0000;
pub const SYSCTRL_SIZE: u32 = 0x0000_0028; // 40 bytes

/// External interrupt controller peripheral (RTL)
pub const INTERRUPT_CTRL_BASE: u32 = 0x4000_0000;
pub const INTERRUPT_CTRL_SIZE: u32 = 0x0000_0020; // 32 bytes

/// External interrupt controller register offsets
pub const INTERRUPT_CTRL_RAW_STATUS_OFFSET: u32 = 0x00;
pub const INTERRUPT_CTRL_PENDING_OFFSET: u32 = 0x04;
pub const INTERRUPT_CTRL_ENABLE_OFFSET: u32 = 0x08;
pub const INTERRUPT_CTRL_CLAIM_OFFSET: u32 = 0x0C;
pub const INTERRUPT_CTRL_COMPLETE_OFFSET: u32 = 0x10;
pub const INTERRUPT_CTRL_PENDING_SET_OFFSET: u32 = 0x14;
pub const INTERRUPT_CTRL_PENDING_CLEAR_OFFSET: u32 = 0x18;
pub const INTERRUPT_CTRL_SOURCE_COUNT_OFFSET: u32 = 0x1C;

/// External interrupt controller source IDs.
pub const INTERRUPT_CTRL_SOURCE_TEST0: u32 = 1;
pub const INTERRUPT_CTRL_SOURCE_TEST1: u32 = 2;
pub const INTERRUPT_CTRL_SOURCE_TEST2: u32 = 3;
pub const INTERRUPT_CTRL_SOURCE_TEST3: u32 = 4;
pub const INTERRUPT_CTRL_SOURCE_AUDIOSYS_FIFO_LOW_WATER: u32 = 5;

/// Gamepad Peripheral (RTL)
/// Single 32-bit read-only register that exposes controller button state.
/// Address: 0x5000_0000
/// Register map (offset 0x00):
///   [0]  dpad_up    [1]  dpad_down  [2]  dpad_left   [3]  dpad_right
///   [4]  btn_a      [5]  btn_b      [6]  btn_x        [7]  btn_y
///   [8]  trig_l     [9]  trig_r     [31:10] reserved (read 0)
pub const GAMEPAD_BASE: u32 = 0x5000_0000;
pub const GAMEPAD_SIZE: u32 = 0x0000_0010; // 16 bytes

/// Gamepad register offset
pub const GAMEPAD_STATE_OFFSET: u32 = 0x00;

/// Gamepad GAMEPAD_STATE register bit masks
pub const GAMEPAD_DPAD_UP: u32 = 1 << 0;
pub const GAMEPAD_DPAD_DOWN: u32 = 1 << 1;
pub const GAMEPAD_DPAD_LEFT: u32 = 1 << 2;
pub const GAMEPAD_DPAD_RIGHT: u32 = 1 << 3;
pub const GAMEPAD_BTN_A: u32 = 1 << 4;
pub const GAMEPAD_BTN_B: u32 = 1 << 5;
pub const GAMEPAD_BTN_X: u32 = 1 << 6;
pub const GAMEPAD_BTN_Y: u32 = 1 << 7;
pub const GAMEPAD_TRIG_L: u32 = 1 << 8;
pub const GAMEPAD_TRIG_R: u32 = 1 << 9;

/// Helper: address of the GAMEPAD_STATE register.
pub const fn gamepad_state_addr() -> u32 {
    GAMEPAD_BASE + GAMEPAD_STATE_OFFSET
}

/// Helper: address of the interrupt controller RAW_STATUS register.
pub const fn interrupt_ctrl_raw_status_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_RAW_STATUS_OFFSET
}

/// Helper: address of the interrupt controller PENDING register.
pub const fn interrupt_ctrl_pending_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_PENDING_OFFSET
}

/// Helper: address of the interrupt controller ENABLE register.
pub const fn interrupt_ctrl_enable_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_ENABLE_OFFSET
}

/// Helper: address of the interrupt controller CLAIM register.
pub const fn interrupt_ctrl_claim_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_CLAIM_OFFSET
}

/// Helper: address of the interrupt controller COMPLETE register.
pub const fn interrupt_ctrl_complete_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_COMPLETE_OFFSET
}

/// Helper: address of the interrupt controller PENDING_SET register.
pub const fn interrupt_ctrl_pending_set_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_PENDING_SET_OFFSET
}

/// Helper: address of the interrupt controller PENDING_CLEAR register.
pub const fn interrupt_ctrl_pending_clear_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_PENDING_CLEAR_OFFSET
}

/// Helper: address of the interrupt controller SOURCE_COUNT register.
pub const fn interrupt_ctrl_source_count_addr() -> u32 {
    INTERRUPT_CTRL_BASE + INTERRUPT_CTRL_SOURCE_COUNT_OFFSET
}

/// Audiosys Peripheral (RTL)
/// Mode register, tone-generator tuning word, FIFO sample write port, and FIFO
/// free-space status for the Pocket-target audio system.
/// Address: 0x6000_0000
/// Register map:
///   +0x00 MODE         0=off, 1=tone generator, 2=fifo playback
///   +0x04 TUNING_WORD  phase increment for the tone generator
///   +0x08 FIFO_SAMPLE  write-only stereo sample register
///   +0x0C FIFO_SPACE   read-only available FIFO entries
pub const AUDIOSYS_BASE: u32 = 0x6000_0000;
pub const AUDIOSYS_SIZE: u32 = 0x0000_0020; // 32 bytes

/// Audiosys register offsets
pub const AUDIOSYS_MODE_OFFSET: u32 = 0x00;
pub const AUDIOSYS_TUNING_WORD_OFFSET: u32 = 0x04;
pub const AUDIOSYS_FIFO_SAMPLE_OFFSET: u32 = 0x08;
pub const AUDIOSYS_FIFO_SPACE_OFFSET: u32 = 0x0C;

/// Compatibility alias for the old register name.
pub const AUDIOSYS_CONTROL_OFFSET: u32 = AUDIOSYS_MODE_OFFSET;

/// Audiosys MODE register encodings.
pub const AUDIOSYS_MODE_OFF: u32 = 0;
pub const AUDIOSYS_MODE_TONE: u32 = 1;
pub const AUDIOSYS_MODE_FIFO: u32 = 2;

/// FIFO stereo sample packing: left channel in bits [31:16], right in [15:0]
/// so the serializer transmits left first on LRCLK=0, then right on LRCLK=1.
pub const AUDIOSYS_FIFO_SAMPLE_LEFT_SHIFT: u32 = 16;
pub const AUDIOSYS_FIFO_SAMPLE_RIGHT_SHIFT: u32 = 0;
pub const AUDIOSYS_FIFO_SAMPLE_CHANNEL_MASK: u32 = 0xFFFF;

/// Compatibility alias for software that still uses the old enable symbol.
pub const AUDIOSYS_CONTROL_ENABLE: u32 = AUDIOSYS_MODE_TONE;

/// Helper: pack a stereo FIFO sample word.
pub const fn audiosys_fifo_pack_stereo_sample(left: u16, right: u16) -> u32 {
    ((left as u32) << AUDIOSYS_FIFO_SAMPLE_LEFT_SHIFT) | (right as u32)
}

/// Helper: address of the Audiosys MODE register.
pub const fn audiosys_mode_addr() -> u32 {
    AUDIOSYS_BASE + AUDIOSYS_MODE_OFFSET
}

/// Helper: address of the Audiosys CONTROL register.
pub const fn audiosys_control_addr() -> u32 {
    audiosys_mode_addr()
}

/// Helper: address of the Audiosys TUNING_WORD register.
pub const fn audiosys_tuning_word_addr() -> u32 {
    AUDIOSYS_BASE + AUDIOSYS_TUNING_WORD_OFFSET
}

/// Helper: address of the Audiosys FIFO_SAMPLE register.
pub const fn audiosys_fifo_sample_addr() -> u32 {
    AUDIOSYS_BASE + AUDIOSYS_FIFO_SAMPLE_OFFSET
}

/// Helper: address of the Audiosys FIFO_SPACE register.
pub const fn audiosys_fifo_space_addr() -> u32 {
    AUDIOSYS_BASE + AUDIOSYS_FIFO_SPACE_OFFSET
}

/// System Controller register offsets
pub const SYSCTRL_STATUS_OFFSET: u32 = 0x00;
pub const SYSCTRL_RESET_OFFSET: u32 = 0x04;
pub const SYSCTRL_BOOT_OFFSET: u32 = 0x08;
pub const SYSCTRL_HALT_OFFSET: u32 = 0x0C;
pub const SYSCTRL_LED_OUT_OFFSET: u32 = 0x10;
pub const SYSCTRL_ELAPSED_US_OFFSET: u32 = 0x14;
pub const SYSCTRL_ELAPSED_MS_OFFSET: u32 = 0x18;
pub const SYSCTRL_ELAPSED_S_OFFSET: u32 = 0x1C;
pub const SYSCTRL_CPU_PC_OFFSET: u32 = 0x20;
pub const SYSCTRL_CPU_INSTR_OFFSET: u32 = 0x24;

/// System Controller RESET register write values.
///
/// Only write-data bit 0 selects the reset type:
/// - bit 0 = 0 => system reset
/// - bit 0 = 1 => CPU reset (halts the CPU first, then pulses reset)
pub const SYSCTRL_RESET_SYSTEM: u32 = 0x0000_0000;
pub const SYSCTRL_RESET_CPU: u32 = 0x0000_0001;

/// System Controller status register bit masks
pub const SYSCTRL_STATUS_CPU_BOOTING: u32 = 1 << 0;
pub const SYSCTRL_STATUS_CPU_HALTED: u32 = 1 << 1;

/// Helper function to get System Controller STATUS register address
pub const fn sysctrl_status_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_STATUS_OFFSET
}

/// Helper function to get System Controller RESET register address
pub const fn sysctrl_reset_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_RESET_OFFSET
}

/// Helper function to get System Controller BOOT register address
pub const fn sysctrl_boot_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_BOOT_OFFSET
}

/// Helper function to get System Controller HALT register address
pub const fn sysctrl_halt_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_HALT_OFFSET
}

/// Helper function to get System Controller LED_OUT register address
pub const fn sysctrl_led_out_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_LED_OUT_OFFSET
}

/// Helper function to get System Controller ELAPSED_US register address
pub const fn sysctrl_elapsed_us_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_ELAPSED_US_OFFSET
}

/// Helper function to get System Controller ELAPSED_MS register address
pub const fn sysctrl_elapsed_ms_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_ELAPSED_MS_OFFSET
}

/// Helper function to get System Controller ELAPSED_S register address
pub const fn sysctrl_elapsed_s_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_ELAPSED_S_OFFSET
}

/// Helper function to get System Controller CPU_PC register address
pub const fn sysctrl_cpu_pc_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_CPU_PC_OFFSET
}

/// Helper function to get System Controller CPU_INSTR register address
pub const fn sysctrl_cpu_instr_addr() -> u32 {
    SYSCTRL_BASE + SYSCTRL_CPU_INSTR_OFFSET
}

/// Check if an address targets RTL peripheral space.
///
/// By convention, all RTL peripherals live in the lower half of the address
/// space and all Rust/host-routed devices live in the upper half.
pub const fn is_rtl_peripheral_addr(addr: u32) -> bool {
    (addr & 0x8000_0000) == 0
}

/// Base address for DRAM (a Rust peripheral in this project)
pub const DRAM_BASE: u32 = 0x8000_0000;

/// End address for DRAM (inclusive)
/// DRAM range is [DRAM_BASE, DRAM_END] = [0x8000_0000, 0x8FFF_FFFF] (256 MiB)
pub const DRAM_END: u32 = 0x8FFF_FFFF;

/// Check if an address range is within the valid DRAM range
///
/// # Arguments
/// * `addr` - Starting address
/// * `size` - Number of bytes the access will span
///
/// # Returns
/// `true` if the entire range [addr, addr+size-1] is within DRAM range
pub fn is_valid_dram_range(addr: u32, size: u32) -> bool {
    // A zero-sized access corresponds to an empty range and is not considered valid
    if size == 0 {
        return false;
    }

    // Check for overflow when computing the inclusive end address
    let end_addr = addr.checked_add(size.saturating_sub(1));
    if end_addr.is_none() {
        return false;
    }
    let end_addr = end_addr.unwrap();

    // Check if both start and end are within the inclusive DRAM range [DRAM_BASE, DRAM_END]
    // Using explicit range checks for maintainability. If DRAM_END is changed in the future
    // (e.g., to reserve high addresses for memory-mapped I/O), this validation will continue
    // to work correctly.
    (DRAM_BASE..=DRAM_END).contains(&addr) && (DRAM_BASE..=DRAM_END).contains(&end_addr)
}

/// Check if an address range is within the valid RTL SDRAM range.
///
/// This is separate from [`is_valid_dram_range`] because Pocket RTL SDRAM lives
/// in a different address window and is backed by a different implementation
/// than host/SystemBus DRAM.
pub fn is_valid_sdram_range(addr: u32, size: u32) -> bool {
    if size == 0 {
        return false;
    }

    let Some(end_addr) = addr.checked_add(size - 1) else {
        return false;
    };

    (SDRAM_BASE..=SDRAM_END).contains(&addr) && (SDRAM_BASE..=SDRAM_END).contains(&end_addr)
}

/// Check if an address range is within the iCE Pi Zero 32 MiB SDRAM window.
pub fn is_valid_icepi_zero_sdram_range(addr: u32, size: u32) -> bool {
    if size == 0 {
        return false;
    }

    let Some(end_addr) = addr.checked_add(size - 1) else {
        return false;
    };

    (ICEPI_ZERO_SDRAM_BASE..=ICEPI_ZERO_SDRAM_END).contains(&addr)
        && (ICEPI_ZERO_SDRAM_BASE..=ICEPI_ZERO_SDRAM_END).contains(&end_addr)
}

#[cfg(test)]
mod tests {
    use super::{
        gfx2d_bus_master_addr, gfx2d_char_map_layer_addr, gfx2d_char_map_layer_offset,
        gfx2d_control_addr, gfx2d_frame_index_addr, gfx2d_framebuffer_base_addr,
        gfx2d_framebuffer_start_addr, gfx2d_framebuffer_status_addr, gfx2d_framebuffer_stride_addr,
        gfx2d_layer_enable_addr, gfx2d_scroll_x_addr, gfx2d_scroll_x_offset, gfx2d_scroll_y_addr,
        gfx2d_scroll_y_offset, is_rtl_peripheral_addr, is_valid_dram_range,
        is_valid_icepi_zero_sdram_range, is_valid_sdram_range, DRAM_BASE, DRAM_END, GFX2D_BASE,
        GFX2D_BUS_MASTER_ADDR_OFFSET, GFX2D_CHAR_MAP_LAYER_STRIDE, GFX2D_CHAR_MAP_OFFSET,
        GFX2D_CHAR_MAP_SIZE, GFX2D_CONTROL_OFFSET, GFX2D_FONT_OFFSET, GFX2D_FONT_SIZE,
        GFX2D_FRAMEBUFFER_BASE_OFFSET, GFX2D_FRAMEBUFFER_START_OFFSET,
        GFX2D_FRAMEBUFFER_START_TRIGGER, GFX2D_FRAMEBUFFER_STATUS_BUSY,
        GFX2D_FRAMEBUFFER_STATUS_DONE, GFX2D_FRAMEBUFFER_STATUS_ERROR,
        GFX2D_FRAMEBUFFER_STATUS_OFFSET, GFX2D_FRAMEBUFFER_STRIDE_OFFSET, GFX2D_FRAME_INDEX_OFFSET,
        GFX2D_LAYER0_SCROLL_X_OFFSET, GFX2D_LAYER0_SCROLL_Y_OFFSET, GFX2D_LAYER1_SCROLL_X_OFFSET,
        GFX2D_LAYER1_SCROLL_Y_OFFSET, GFX2D_LAYER2_SCROLL_X_OFFSET, GFX2D_LAYER2_SCROLL_Y_OFFSET,
        GFX2D_LAYER_ENABLE_ALL, GFX2D_LAYER_ENABLE_BACKGROUND, GFX2D_LAYER_ENABLE_FOREGROUND,
        GFX2D_LAYER_ENABLE_OFFSET, GFX2D_LAYER_ENABLE_RESET, GFX2D_LAYER_ENABLE_UI,
        GFX2D_PALETTE_OFFSET, GFX2D_PALETTE_SIZE, GFX2D_SIZE, GFX2D_STATUS_OFFSET,
        ICEPI_ZERO_SDRAM_BASE, ICEPI_ZERO_SDRAM_END, SDRAM_BASE, SDRAM_END,
    };

    #[test]
    fn sdram_range_checks_enforce_full_span() {
        assert!(!is_valid_sdram_range(SDRAM_BASE, 0));
        assert!(is_valid_sdram_range(SDRAM_BASE, 4));
        assert!(is_valid_sdram_range(SDRAM_END, 1));
        assert!(is_valid_sdram_range(SDRAM_END - 1, 2));
        assert!(!is_valid_sdram_range(SDRAM_END, 2));
        assert!(!is_valid_sdram_range(SDRAM_BASE - 1, 1));
    }

    #[test]
    fn icepi_zero_sdram_range_checks_enforce_32mib_span() {
        assert!(!is_valid_icepi_zero_sdram_range(ICEPI_ZERO_SDRAM_BASE, 0));
        assert!(is_valid_icepi_zero_sdram_range(ICEPI_ZERO_SDRAM_BASE, 4));
        assert!(is_valid_icepi_zero_sdram_range(ICEPI_ZERO_SDRAM_END, 1));
        assert!(is_valid_icepi_zero_sdram_range(ICEPI_ZERO_SDRAM_END - 1, 2));
        assert!(!is_valid_icepi_zero_sdram_range(ICEPI_ZERO_SDRAM_END, 2));
        assert!(!is_valid_icepi_zero_sdram_range(
            ICEPI_ZERO_SDRAM_BASE - 1,
            1
        ));
        assert!(!is_valid_icepi_zero_sdram_range(
            ICEPI_ZERO_SDRAM_END + 1,
            1
        ));
    }

    #[test]
    fn dram_range_checks_remain_unchanged() {
        assert!(is_valid_dram_range(DRAM_BASE, 4));
        assert!(is_valid_dram_range(DRAM_END, 1));
        assert!(!is_valid_dram_range(DRAM_END, 2));
    }

    #[test]
    fn sdram_addresses_are_in_rtl_space() {
        assert!(is_rtl_peripheral_addr(SDRAM_BASE));
        assert!(!is_rtl_peripheral_addr(DRAM_BASE));
    }

    #[test]
    fn gfx2d_framebuffer_constants_match_register_map() {
        assert_eq!(GFX2D_SIZE, 0x0000_8000);
        assert_eq!(GFX2D_CONTROL_OFFSET, 0x0000);
        assert_eq!(GFX2D_FRAME_INDEX_OFFSET, 0x0004);
        assert_eq!(GFX2D_LAYER_ENABLE_OFFSET, 0x0008);
        assert_eq!(GFX2D_STATUS_OFFSET, 0x000C);
        assert_eq!(GFX2D_BUS_MASTER_ADDR_OFFSET, 0x0010);
        assert_eq!(GFX2D_FRAMEBUFFER_STATUS_OFFSET, 0x000C);
        assert_eq!(GFX2D_FRAMEBUFFER_START_OFFSET, 0x0000);
        assert_eq!(GFX2D_FRAMEBUFFER_BASE_OFFSET, 0x0010);
        assert_eq!(GFX2D_FRAMEBUFFER_STRIDE_OFFSET, 0x0014);
        assert_eq!(GFX2D_FRAMEBUFFER_START_TRIGGER, 0x0001);
        assert_eq!(GFX2D_FRAMEBUFFER_STATUS_BUSY, 0x0001);
        assert_eq!(GFX2D_FRAMEBUFFER_STATUS_DONE, 0x0002);
        assert_eq!(GFX2D_FRAMEBUFFER_STATUS_ERROR, 0x0004);
        assert_eq!(gfx2d_framebuffer_start_addr(), GFX2D_BASE);
        assert_eq!(gfx2d_framebuffer_base_addr(), GFX2D_BASE + 0x0010);
        assert_eq!(gfx2d_framebuffer_stride_addr(), GFX2D_BASE + 0x0014);
        assert_eq!(gfx2d_framebuffer_status_addr(), GFX2D_BASE + 0x000C);
        assert_eq!(gfx2d_frame_index_addr(), GFX2D_BASE + 0x0004);
        assert_eq!(gfx2d_control_addr(), GFX2D_BASE);
        assert_eq!(gfx2d_bus_master_addr(), GFX2D_BASE + 0x0010);
    }

    #[test]
    fn gfx2d_layer_constants_match_register_map() {
        assert_eq!(GFX2D_LAYER_ENABLE_BACKGROUND, 0x1);
        assert_eq!(GFX2D_LAYER_ENABLE_FOREGROUND, 0x2);
        assert_eq!(GFX2D_LAYER_ENABLE_UI, 0x4);
        assert_eq!(GFX2D_LAYER_ENABLE_ALL, 0x7);
        assert_eq!(GFX2D_LAYER_ENABLE_RESET, 0x1);
        assert_eq!(gfx2d_layer_enable_addr(), GFX2D_BASE + 0x0008);
        assert_eq!(GFX2D_LAYER0_SCROLL_X_OFFSET, 0x0040);
        assert_eq!(GFX2D_LAYER0_SCROLL_Y_OFFSET, 0x0044);
        assert_eq!(GFX2D_LAYER1_SCROLL_X_OFFSET, 0x0080);
        assert_eq!(GFX2D_LAYER1_SCROLL_Y_OFFSET, 0x0084);
        assert_eq!(GFX2D_LAYER2_SCROLL_X_OFFSET, 0x00C0);
        assert_eq!(GFX2D_LAYER2_SCROLL_Y_OFFSET, 0x00C4);
        for layer in 0..3u32 {
            assert_eq!(gfx2d_scroll_x_offset(layer), 0x0040 + layer * 0x40);
            assert_eq!(gfx2d_scroll_y_offset(layer), 0x0044 + layer * 0x40);
            assert_eq!(
                gfx2d_scroll_x_addr(layer),
                GFX2D_BASE + 0x0040 + layer * 0x40
            );
            assert_eq!(
                gfx2d_scroll_y_addr(layer),
                GFX2D_BASE + 0x0044 + layer * 0x40
            );
            assert_eq!(
                gfx2d_char_map_layer_offset(layer),
                GFX2D_CHAR_MAP_OFFSET + layer * GFX2D_CHAR_MAP_LAYER_STRIDE
            );
            assert_eq!(
                gfx2d_char_map_layer_addr(layer),
                GFX2D_BASE + 0x1000 + layer * 0x400
            );
        }
        assert_eq!(GFX2D_CHAR_MAP_SIZE, 0x0400);
        assert_eq!(GFX2D_FONT_OFFSET, 0x4000);
        assert_eq!(GFX2D_FONT_SIZE, 0x4000);
        assert_eq!(GFX2D_PALETTE_OFFSET, 0x2000);
        assert_eq!(GFX2D_PALETTE_SIZE, 0x0400);
    }
}
