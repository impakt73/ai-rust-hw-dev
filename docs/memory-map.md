# Memory Map

This document is the **source of truth** for all memory-mapped addresses used in the project.

The canonical definitions of memory-map ranges and base addresses live in [`riscv_shared/src/bus.rs`](../riscv_shared/src/bus.rs); individual peripherals may define additional address and register constants in their own modules (for example, `riscv_shared/src/dma.rs`, `riscv_shared/src/sim_control.rs`, and `riscv_shared/src/fifo.rs`).

## Address Map Overview

```
Address Range            | Device              | Type | Description
-------------------------|---------------------|------|----------------------------
0x10000000 - 0x13FFFFFF  | SDRAM Peripheral    | RTL  | Pocket RTL SDRAM window (64 MiB); iCE Pi Zero decodes 32 MiB (0x10000000 - 0x11FFFFFF)
0xF0000000 - 0xF0000003  | SimControl          | Rust | Simulation control (tohost)
0x90000000 - 0x9000000F  | Video               | Rust | Video frame buffer
0xA0000000 - 0xA000000F  | Audio               | Rust | Audio buffer
0xB0000000 - 0xB0000007  | FIFO                | Rust | Host communication FIFO
0xC0000000 - 0xC0000013  | DMA                 | Rust | DMA controller
0x20000000 - 0x20000027  | System Controller   | RTL  | CPU control, LED output, elapsed time, CPU debug state
0x30000000 - 0x30007FFF  | GFX2D Peripheral    | RTL  | Display or framebuffer variant registers and tile/font/palette RAMs
0x40000000 - 0x4000001F  | Interrupt Controller| RTL  | Machine-mode external interrupt controller (PLIC-lite)
0x50000000 - 0x5000000F  | Gamepad Peripheral  | RTL  | Live gamepad button state register
0x60000000 - 0x6000001F  | Audiosys Peripheral | RTL  | Pocket audio tone generator control registers
0x70000000 - 0x70002FFF  | SRAM Peripheral     | RTL  | 12KB on-chip SRAM
0x80000000 - 0x8FFFFFFF  | DRAM                | Rust | System memory (256 MiB)
```

## Peripheral Types

- **Rust peripherals** (`0x80000000 - 0xFFFFFFFF`):
  Handled by the Rust `SystemBus` on the host. On FPGA backends, these same
  addresses are reached remotely through the host bus interface. DRAM is part
  of this Rust peripheral range in this project.
- **RTL peripherals** (`0x00000000 - 0x7FFFFFFF`):
  Handled by the SystemVerilog `registered_bus.sv` address decoder (top-bit split + top-nibble select),
  synthesizable to FPGA.
  Decode is window-based on the top nibble (`addr[31:28]`), so accesses within a given
  256 MiB RTL window may intentionally mirror/alias at the peripheral level.
- **Pocket RTL SDRAM** (`0x10000000 - 0x13FFFFFF`): A CPU-visible RTL memory
  peripheral backed by `sdram_controller`. This is distinct from host DRAM and must be
  targeted explicitly by software that wants to execute or store data there.
- **DRAM** (`0x80000000 - 0x8FFFFFFF`): Main system memory implemented as a
  Rust peripheral and handled by the Rust `SystemBus` path (including FPGA
  host-side access through the host bus).

## Rust Peripherals (upper-half address space)

### SimControl (0xF0000000)

The SimControl device provides the `tohost` register used to signal program
termination to the simulator.

| Offset | Register | Access | Description |
|--------|----------|--------|-------------|
| 0x00   | TOHOST   | WO     | Write to halt simulation. Value is captured as exit code. |

**Constants:** `SIM_CONTROL_BASE`, `TOHOST_ADDR`

**Usage:**
```rust
lui(reg, SIM_CONTROL_BASE);  // Load SimControl base address
addi(val, 0, 42);            // Load success code
sw(reg, val, 0);             // Write to tohost → halts simulation
```

### Video (0x90000000)

The Video device provides a framebuffer interface for rendering.

| Offset | Register      | Access | Description |
|--------|---------------|--------|-------------|
| 0x00   | VIDEO_ADDR    | RW     | Framebuffer address in DRAM |
| 0x04   | VIDEO_CONFIG  | RW     | Width, height, format configuration |
| 0x08   | VIDEO_STATUS  | RO     | Status flags (FRAME_READY, PRESENT_READY) |
| 0x0C   | VIDEO_PRESENT | WO     | Trigger frame presentation |

**Constants:** `VIDEO_BASE`, `VIDEO_ADDR`, `VIDEO_CONFIG`, `VIDEO_STATUS`, `VIDEO_PRESENT`

### Audio (0xA0000000)

The Audio device provides a sample buffer interface for audio output.

| Offset | Register     | Access | Description |
|--------|--------------|--------|-------------|
| 0x00   | AUDIO_ADDR   | RW     | Sample buffer address in DRAM |
| 0x04   | AUDIO_CONFIG | RW     | Sample rate, channels, sample count |
| 0x08   | AUDIO_STATUS | RO     | Status flags (DMA_READY, SAMPLE_BUFFER_READY) |
| 0x0C   | AUDIO_DMA    | WO     | Trigger DMA transfer from buffer |

**Constants:** `AUDIO_BASE`, `AUDIO_ADDR`, `AUDIO_CONFIG`, `AUDIO_STATUS`, `AUDIO_DMA`

### FIFO (0xB0000000)

The FIFO device provides bidirectional host communication using a packet protocol.

| Offset | Register    | Access | Description |
|--------|-------------|--------|-------------|
| 0x00   | FIFO_DATA   | RW     | Read/write FIFO data (32-bit words) |
| 0x04   | FIFO_STATUS | RO     | Status: bit 0 = RX_VALID, bit 1 = TX_READY |

**Constants:** `FIFO_BASE`, `FIFO_DATA`, `FIFO_STATUS`, `RX_VALID`, `TX_READY`

### DMA (0xC0000000)

The DMA device provides hardware-accelerated memory-to-memory transfers.

| Offset | Register     | Access | Description |
|--------|--------------|--------|-------------|
| 0x00   | DMA_SRC_ADDR | RW     | Source address |
| 0x04   | DMA_DST_ADDR | RW     | Destination address |
| 0x08   | DMA_SIZE     | RW     | Transfer size in bytes |
| 0x0C   | DMA_STATUS   | RO     | Status: bit 0 = BUSY |
| 0x10   | DMA_DISPATCH | WO     | Write 1 to trigger transfer |

**Constants:** `DMA_BASE`, `DMA_SRC_ADDR`, `DMA_DST_ADDR`, `DMA_SIZE`, `DMA_STATUS`, `DMA_DISPATCH`

## RTL Peripherals (top-nibble decoded windows)

### GFX2D Peripheral (0x30000000)

Tile/sprite text renderer control space plus the three video-clocked RAMs that back
the renderer.

| Offset | Region/Register | Access | Description |
|--------|-----------------|--------|-------------|
| 0x0000 | SCROLL_X        | RW     | Horizontal scroll value, word access only |
| 0x0004 | SCROLL_Y        | RW     | Vertical scroll value, word access only |
| 0x0008 | CONTROL         | RW     | Bit 0 enables video output; bits [31:1] are reserved. Reset = 0, so video starts disabled until enabled by software |
| 0x000C | FRAME_INDEX     | RO     | Frame index: resets to 0 and increments on each `frame_start` pulse |
| 0x0010 | BUS_MASTER_ADDR | RW     | Non-zero value triggers a one-time 32-bit bus master read-modify-write: reads the word at that address, bitwise-inverts it, and writes it back in place; reads back the pending address and clears to 0 after completion |
| 0x1000-0x13FF | CHAR_MAP RAM | WO | 8-bit tile IDs, byte access only (aliases in the 0x1000-0x1FFF block) |
| 0x2000-0x23FF | PALETTE RAM | WO | 24-bit RGB entries in 32-bit words, word access only (aliases in the 0x2000-0x2FFF block) |
| 0x4000-0x7FFF | FONT RAM | WO | 8-bit per-pixel palette indices, byte access only |

- **Size:** 32 KiB window (`0x30000000 – 0x30007FFF`) in the default 32x32-tile configuration.
- **Decode:** Regions are selected by `offset[15:12]`; registers alias every 32 bytes, CHAR_MAP and
  PALETTE alias within their 4 KiB decode blocks, and FONT occupies the full 16 KiB block.
- **Access sizes:** `SCROLL_X`, `SCROLL_Y`, `CONTROL`, `FRAME_INDEX`, and `PALETTE RAM` accept aligned
  word accesses only;
  `CHAR_MAP RAM` and `FONT RAM` accept byte accesses only. Unsupported sizes are acknowledged
  and dropped.
- **CPU visibility:** the renderer owns the RAM read ports exclusively; CPU accesses to the RAM
  windows are write-only and reads return zero.
- **RAM write window:** RAM writes are accepted only while `CONTROL[0]` is 0 and the
  renderer/scanout path is parked and idle: for a previously enabled frame, video disable
  must have latched at a `vblank_start` boundary, no line request may be in flight, and the
  render core, line buffer, and scanout scheduling state must have drained. This prevents
  simultaneous read/write collisions in the dual-port GFX2D RAMs. Writes attempted while
  `CONTROL[0]` is 1, or mid-frame before a disable has parked the renderer, are acknowledged
  and dropped without modifying RAM contents. Software should disable video, then write RAMs
  once the renderer has parked (for example after waiting for the previously enabled frame to
  finish), then re-enable video.
- **Palette write format:** writes ignore `wdata[31:24]`.
- **Clock domains:** GFX2D uses three clock domains:
  - `sys_clk`: CPU/host bus side of `bus_cdc_bridge`.
  - `render_clk`: the `bus_cdc_bridge` peripheral target domain. The MMIO-visible register
    storage (`SCROLL_X`, `SCROLL_Y`, `CONTROL`, and the `FRAME_INDEX` shadow), response path,
    `CHAR_MAP`/`FONT`/`PALETTE` RAMs (both ports), render-side line generator,
    `tile_lookup_pipe`, and the write side (`wclk`) of `video_line_buffer` all run on
    `render_clk`. CPU register accesses and responses therefore complete locally in
    `render_clk`.
  - `video_clk`: scanout/pixel clock. `video_sync`, scanout line scheduling, the read side
    (`rclk`) of `video_line_buffer`, the scanout frame counter, and the registered
    `video_rgb`/`video_de`/`video_hs`/`video_vs` output stage run on `video_clk`.
  On the Analogue Pocket target, `render_clk` is the PLL-generated ~133 MHz clock (faster than
  the 12.288 MHz `video_clk`); targets without GFX2D enabled tie `render_clk` low alongside
  `video_clk`. The dual-clock `video_line_buffer` uses `wclk=render_clk` and
  `rclk=video_clk`, and supports tied clocks for standalone tests.
- **Line-buffered scanout:** Scanout owns frame boundaries and line scheduling. It requests
  per-line `(slot, line_y)` work in order at line boundaries, starting with line 0 at
  `vblank_start`; a render-side line generator drives `tile_lookup_pipe` for each line and
  writes the resulting 24-bit RGB pixels into the requested slot of a two-line ping-pong
  `video_line_buffer`. Scanout swaps to the completed front buffer and releases the consumed
  slot at line boundaries while prefetching line-buffer reads during horizontal back porch so
  pixels align with the existing `video_de`/`video_hs`/`video_vs` timing.
- **Scroll snapshot:** `SCROLL_X`/`SCROLL_Y` are stored in `render_clk`. The line generator
  snapshots them when the scanout-issued line 0 request is accepted at the `vblank_start`
  boundary, so subsequent lines in the frame use the latched values and writes after the
  boundary apply to the following frame. A write issued right at the boundary may land on
  either side of the video-to-render request/CDC synchronization, so the frame immediately
  following such a boundary write may observe the old or new scroll value; the following frame
  observes the new value. RAM writes are accepted only in the parked/idle write window
  described above, so an accepted RAM write is visible to any subsequently started frame.
- **CONTROL enable CDC:** `CONTROL[0]` is stored in `render_clk` and synchronized into
  `video_clk` through an `ff_sync` (`BUS_CDC_SYNC_STAGES` stages). Scanout latches the
  synchronized enable at `vblank_start`. When disabled, scanout issues no line-render requests
  and performs no line-buffer prefetch reads, so `gfx2d_core` and the line buffer stay idle;
  the output stage still drives black RGB and DE/HS/VS timing is unchanged. As with scroll, a
  write close to the vblank boundary may be observed on either the current or next frame
  depending on CDC synchronization phase.
- **FRAME_INDEX snapshot:** The scanout-domain frame counter increments once per scanout
  `frame_start` pulse and resets to 0. A continuous request/acknowledge `cdc_handshake`
  snapshots the counter into a `render_clk` shadow register that services MMIO reads locally.
  The observable `FRAME_INDEX` value can therefore lag the scanout frame boundary by a few
  CDC/handshake cycles (an MMIO read immediately after `frame_start` may still return the
  previous index), then converges to the latest count; the handshake never loses an update for
  arbitrary clock ratios.
- **Video outputs and underrun:** `video_rgb`, `video_de`, `video_hs`, and `video_vs` are
  emitted from a common `video_clk` registered output stage. `CONTROL[0]` gates `video_rgb`
  black at the scanout output stage and disables scanout line rendering/prefetch while
  sync/de timing stays unchanged. If a requested scan line is not ready when scanout needs it
  (for example when `render_clk` is too slow or stopped), that line is output black (underrun)
  without changing DE/HS/VS timing. `video_skip` is tied low.
- **Reset:** `sys_clk`, `render_clk`, and `video_clk` domains each use synchronous active-high
  reset sampled from the common `rst` input through their own synchronizers. `video_line_buffer`
  receives separate per-domain resets (`wr_rst` on `render_clk`, `rd_rst` on `video_clk`) so
  slot ownership toggles clear safely in both domains; `rst` must be asserted long enough to
  be observed by both clocks (a stopped clock domain remains in reset until its clock runs).
- **Bus master proof of concept:** `BUS_MASTER_ADDR` is stored in the `render_clk` MMIO
  domain and is always writable/readable independently of the bus master state. A
  non-zero value is transferred to the `sys_clk` bus master engine through a CDC handshake;
  the engine performs one word read of that address, bitwise-inverts the returned value,
  and writes the complemented word back to the same address on the RTL registered bus. It
  then reports completion back to `render_clk` and clears the register to 0. A CPU write
  issued while a master operation is in flight is still accepted; the newer non-zero
  address is preserved and triggers a subsequent read-modify-write after the current one
  completes.
- **Constants:** `GFX2D_BASE`, `GFX2D_SIZE`, `GFX2D_SCROLL_X_OFFSET`, `GFX2D_SCROLL_Y_OFFSET`,
  `GFX2D_CONTROL_OFFSET`, `GFX2D_CONTROL_ENABLE`, `gfx2d_control_addr()`,
  `GFX2D_FRAME_INDEX_OFFSET`, `gfx2d_frame_index_addr()`, `GFX2D_BUS_MASTER_ADDR_OFFSET`,
  `gfx2d_bus_master_addr()`, `GFX2D_CHAR_MAP_OFFSET`, `GFX2D_CHAR_MAP_SIZE`,
  `GFX2D_FONT_OFFSET`, `GFX2D_FONT_SIZE`, `GFX2D_PALETTE_OFFSET`, `GFX2D_PALETTE_SIZE`

#### GFX2D Framebuffer Variant (0x30000000, iCE Pi Zero)

The iCE Pi Zero target elaborates `gfx2d_framebuffer_peripheral` instead of the
display wrapper (selected at elaboration time through `GFX2D_FRAMEBUFFER_VARIANT`;
there is no runtime mode switching). It reuses `gfx2d_core` and the two-slot
`video_line_buffer` ping-pong ownership protocol, but has no video timing or
video outputs. Instead, a one-shot whole-frame renderer writes the active frame
into SDRAM through the existing GFX2D bus-master port.

| Offset | Register/Region | Access | Description |
|--------|-----------------|--------|-------------|
| 0x0000 | SCROLL_X | RW | Horizontal scroll value, word access only |
| 0x0004 | SCROLL_Y | RW | Vertical scroll value, word access only |
| 0x0008 | FRAME_START | WO | Write bit 0 = 1 while idle starts a one-shot frame; reads return 0 |
| 0x000C | FRAME_INDEX | RO | Completed frame count; resets to 0 and increments when the final line write completes |
| 0x0010 | FRAMEBUFFER_BASE | RW | 32-bit byte address of framebuffer origin; must be 4-byte aligned at trigger time |
| 0x0014 | FRAMEBUFFER_STRIDE | RW | 32-bit byte stride between rows; must be 4-byte aligned and >= `ACTIVE_WIDTH * 4` at trigger time |
| 0x0018 | STATUS | RO | Bit 0 BUSY, bit 1 DONE (last frame completed), bit 2 ERROR (sticky until next valid start) |
| 0x1000-0x13FF | CHAR_MAP RAM | WO | 8-bit tile IDs, byte access only (aliases in the 0x1000-0x1FFF block) |
| 0x2000-0x23FF | PALETTE RAM | WO | 24-bit RGB entries in 32-bit words, word access only (aliases in the 0x2000-0x2FFF block) |
| 0x4000-0x7FFF | FONT RAM | WO | 8-bit per-pixel palette indices, byte access only |

- **Access sizes:** Register accesses (`SCROLL_X/Y`, `FRAME_START`, `FRAME_INDEX`,
  `FRAMEBUFFER_BASE/STRIDE`, `STATUS`) and `PALETTE RAM` accept aligned word accesses only;
  `CHAR_MAP RAM` and `FONT RAM` accept byte accesses only. Unsupported sizes/alignments are
  acknowledged and dropped. RAM windows are write-only and reads return zero; palette writes
  ignore `wdata[31:24]`.
- **RAM write window:** `CHAR_MAP`, `FONT`, and `PALETTE` writes are accepted only while
  `STATUS.BUSY` is 0 (no frame in progress and the line/writer path is drained). Writes
  attempted while BUSY are acknowledged and dropped without modifying RAM contents or setting
  `ERROR`. This prevents simultaneous read/write collisions in the dual-purpose GFX2D RAMs;
  software must wait for BUSY to clear before updating RAM contents for the next frame.
- **Trigger and status semantics:** A valid `FRAME_START` write (bit 0 = 1) while not BUSY
  latches `SCROLL_X`, `SCROLL_Y`, `FRAMEBUFFER_BASE`, and `FRAMEBUFFER_STRIDE`, clears
  `DONE`/`ERROR`, sets `BUSY`, and starts rendering one frame. Writes to `FRAME_START` while
  BUSY are ignored, as are writes with bit 0 = 0. If the latched configuration has an
  unaligned base/stride or `stride < ACTIVE_WIDTH * 4`, the trigger does not start a frame;
  `BUSY` stays low and sticky `ERROR` is set. Writes to base/stride/scroll registers while
  BUSY update the registers for the next frame without changing the in-flight frame snapshot.
- **Frame writer:** The sys-clk scheduler requests lines `0..ACTIVE_HEIGHT-1` in order through
  the line buffer's request interface, alternating the two slots. As each line commits, the
  sys-clk writer drains pixels from the line buffer, converts each 24-bit RGB pixel to
  32-bit XRGB8888 `{8'h00, rgb[23:0]}`, and writes it as an aligned 32-bit word to
  `base + line_y * stride + x * 4` (row-major byte addressing), then releases the slot.
  The scheduler requests upcoming lines as slots permit so rendering and SDRAM writes
  overlap; backpressure on `master_mem_a_ready`/response stalls the writer and the renderer
  waits on `slot_writable` between lines. `DONE` is set and `FRAME_INDEX` increments after
  the final pixel of the final line is written and completion crosses back to the MMIO domain.
  Internal writer/line-buffer error signals (`wr_overflow`/`rd_underrun`) also set `ERROR`.
- **Clocks/reset:** MMIO register storage, responses, `gfx2d_core`, and the line-buffer write
  side run on `render_clk`; the line scheduler, line-buffer read side, config/completion CDC,
  and bus-master writer run on `sys_clk`. The domains may be tied or asynchronous with safe
  CDC. Each domain uses its own synchronous active-high reset synchronized from the common
  `rst` input. On the iCE Pi Zero, both domains run from the 50 MHz board clock.
- **Constants:** `GFX2D_FRAMEBUFFER_START_OFFSET`, `GFX2D_FRAMEBUFFER_BASE_OFFSET`,
  `GFX2D_FRAMEBUFFER_STRIDE_OFFSET`, `GFX2D_FRAMEBUFFER_STATUS_OFFSET`,
  `GFX2D_FRAMEBUFFER_START_TRIGGER`, `GFX2D_FRAMEBUFFER_STATUS_BUSY`,
  `GFX2D_FRAMEBUFFER_STATUS_DONE`, `GFX2D_FRAMEBUFFER_STATUS_ERROR`,
  `gfx2d_framebuffer_start_addr()`, `gfx2d_framebuffer_base_addr()`,
  `gfx2d_framebuffer_stride_addr()`, `gfx2d_framebuffer_status_addr()`

### Gamepad Peripheral (0x50000000)

Single read-only register exposing live button state sampled in the system bus clock domain.

| Offset | Register | Access | Description |
|--------|----------|--------|-------------|
| 0x00   | GAMEPAD_STATE | RO | Bits [9:0] reflect dpad/buttons/triggers; bits [31:10] read as 0 |

- **Bit mapping:** [0] up, [1] down, [2] left, [3] right, [4] A, [5] B, [6] X, [7] Y, [8] L, [9] R
- **Access sizes:** Only aligned 32-bit word reads from offset `0x00` return button state. Byte reads, halfword reads, unaligned word reads, and reads to other offsets are acknowledged but return zero.
- **Latency:** Single response register in the bus clock domain (no CDC path).
- **Platform note:** The Analogue Pocket top inverts `cont1_key[9:0]` before driving the peripheral because Pocket button inputs are active-low.
- **Constants:** `GAMEPAD_BASE`, `GAMEPAD_SIZE`, `GAMEPAD_STATE_OFFSET`, `GAMEPAD_DPAD_UP`, `GAMEPAD_DPAD_DOWN`, `GAMEPAD_DPAD_LEFT`, `GAMEPAD_DPAD_RIGHT`, `GAMEPAD_BTN_A`, `GAMEPAD_BTN_B`, `GAMEPAD_BTN_X`, `GAMEPAD_BTN_Y`, `GAMEPAD_TRIG_L`, `GAMEPAD_TRIG_R`

### Interrupt Controller (0x40000000)

Machine-mode external interrupt controller with one target context, source-ID priority, latched pending bits, and host/CPU MMIO injection support.

| Offset | Register | Access | Description |
|--------|----------|--------|-------------|
| 0x00   | RAW_STATUS   | RO | Live interrupt-source inputs |
| 0x04   | PENDING      | RO | Latched pending bits |
| 0x08   | ENABLE       | RW | Per-source enable bits |
| 0x0C   | CLAIM        | RO | Highest-priority enabled pending source ID, or 0 |
| 0x10   | COMPLETE     | WO | Write source ID to clear its pending bit |
| 0x14   | PENDING_SET  | WO | Write-1-set software/host injected pending bits |
| 0x18   | PENDING_CLEAR| WO | Write-1-clear pending bits |
| 0x1C   | SOURCE_COUNT | RO | Number of implemented sources |

- **Size:** 32 bytes (`0x40000000 – 0x4000001F`)
- **Priority:** Lowest non-zero source ID has highest priority.
- **Pending model:** Pending bits latch source pulses/levels and remain asserted until `COMPLETE` or `PENDING_CLEAR`.
- **Interrupt output:** `meip` asserts whenever any enabled pending source remains set.
- **Constants:** `INTERRUPT_CTRL_BASE`, `INTERRUPT_CTRL_SIZE`, `INTERRUPT_CTRL_RAW_STATUS_OFFSET`, `INTERRUPT_CTRL_PENDING_OFFSET`, `INTERRUPT_CTRL_ENABLE_OFFSET`, `INTERRUPT_CTRL_CLAIM_OFFSET`, `INTERRUPT_CTRL_COMPLETE_OFFSET`, `INTERRUPT_CTRL_PENDING_SET_OFFSET`, `INTERRUPT_CTRL_PENDING_CLEAR_OFFSET`, `INTERRUPT_CTRL_SOURCE_COUNT_OFFSET`, `interrupt_ctrl_enable_addr()`, `interrupt_ctrl_claim_addr()`, `interrupt_ctrl_complete_addr()`, `interrupt_ctrl_pending_set_addr()`, `interrupt_ctrl_pending_clear_addr()`

### SDRAM Peripheral (0x10000000)

CPU-visible RTL SDRAM exposed on Pocket-capable and iCE Pi Zero FPGA targets
through `sdram_peripheral` and the shared `sdram_controller`.

- **Shared window:** 64 MiB (`0x10000000 – 0x13FFFFFF`) for the Pocket-centric
  contract (`SDRAM_BASE`, `SDRAM_SIZE`, `SDRAM_END`).
- **iCE Pi Zero window:** the W9825G6KH provides 32 MiB, so the iCE Pi Zero
  wrapper sets `SDRAM_ADDR_SIZE=0x0200_0000` and decodes only
  `0x10000000 – 0x11FFFFFF`. Board-specific constants are
  `ICEPI_ZERO_SDRAM_BASE`, `ICEPI_ZERO_SDRAM_SIZE`, `ICEPI_ZERO_SDRAM_END`
  and `is_valid_icepi_zero_sdram_range`. The shared 64 MiB constants are kept
  unchanged for Pocket compatibility rather than silently aliasing the upper
  32 MiB on the iCE Pi Zero.
- **Access sizes:** Byte, halfword, word
- **Latency:** Variable; accesses cross from `sys_clk` into `sdram_clk` through `bus_cdc_bridge`
- **Constants:** `SDRAM_BASE`, `SDRAM_SIZE`, `SDRAM_END`,
  `ICEPI_ZERO_SDRAM_BASE`, `ICEPI_ZERO_SDRAM_SIZE`, `ICEPI_ZERO_SDRAM_END`
- **Execution note:** `fpga-host loadelf` writes segments to the ELF's linked
  virtual addresses, so this RTL SDRAM window remains distinct from the host
  DRAM window at `0x80000000`.

### Audiosys Peripheral (0x60000000)

Pocket-target audio system mode, tone-generator, and FIFO playback registers.

| Offset | Register | Access | Description |
|--------|----------|--------|-------------|
| 0x00   | MODE | RW | `0=off`, `1=tone generator`, `2=fifo playback`; other values are reserved and read back as `0` |
| 0x04   | TUNING_WORD | RW | Phase increment / tuning word for the tone generator |
| 0x08   | FIFO_SAMPLE | WO | 32-bit stereo sample write port; left channel in bits `[31:16]`, right in `[15:0]` |
| 0x0C   | FIFO_SPACE | RO | Number of additional stereo samples the FIFO can currently accept |

- **Size:** 32 bytes (`0x60000000 – 0x6000001F`)
- **Access sizes:** Only aligned 32-bit word accesses are supported. Other access sizes are acknowledged and ignored.
- **Latency:** CPU accesses cross from `sys_clk` into `audio_clk` through `bus_cdc_bridge`.
- **FIFO depth:** Parameterized in RTL as a count of 32-bit stereo samples; the default build holds 1024 entries.
- **Stereo ordering:** Samples use the usual packed-stereo convention `left[31:16] | right[15:0]`, matching the I2S left-then-right transmit order.
- **Full FIFO writes:** Software is expected to check `FIFO_SPACE` before writing. Writes attempted while the FIFO is full are acknowledged and dropped.
- **Interrupt behavior:** In fifo mode, audiosys asserts external interrupt source ID 5 whenever FIFO occupancy drops below half full. The signal is synchronized back into `sys_clk` before reaching the interrupt controller and remains level-asserted until software refills above the threshold.
- **Constants:** `AUDIOSYS_BASE`, `AUDIOSYS_SIZE`, `AUDIOSYS_MODE_OFFSET`, `AUDIOSYS_TUNING_WORD_OFFSET`, `AUDIOSYS_FIFO_SAMPLE_OFFSET`, `AUDIOSYS_FIFO_SPACE_OFFSET`, `AUDIOSYS_MODE_OFF`, `AUDIOSYS_MODE_TONE`, `AUDIOSYS_MODE_FIFO`, `audiosys_mode_addr()`, `audiosys_fifo_sample_addr()`, `audiosys_fifo_space_addr()`, `audiosys_tuning_word_addr()`

### SRAM Peripheral (0x70000000)

12KB of general-purpose on-chip SRAM. Used by `rust-test-program` for the text, rodata, data, bss, and stack sections.

- **Size:** 12KB (0x70000000 – 0x70002FFF)
- **Access sizes:** Byte, halfword, word
- **Latency:** Writes: single-cycle (ready asserted immediately); Reads: 1-cycle latency (ready asserted in the cycle after request)
- **Constants:** `SRAM_BASE`, `SRAM_SIZE`

### System Controller (0x20000000)

| Offset | Register | Access | Description |
|--------|----------|--------|-------------|
| 0x00   | STATUS   | RO     | Bit 0: cpu_booting, Bit 1: cpu_halted |
| 0x04   | RESET    | WO     | Write-data bit 0 selects reset type: 0 = system reset, 1 = CPU reset (halt → reset pulse → wait for cpu_booting) |
| 0x08   | BOOT     | WO     | Write boot address to start CPU |
| 0x0C   | HALT     | RW     | Halt termination code (write requests CPU halt next cycle) |
| 0x10   | LED_OUT  | RW     | Bits [7:0]: LED output data |
| 0x14   | ELAPSED_US | RO   | Elapsed microseconds since reset |
| 0x18   | ELAPSED_MS | RO   | Elapsed milliseconds since reset |
| 0x1C   | ELAPSED_S  | RO   | Elapsed seconds since reset |
| 0x20   | CPU_PC     | RO   | Current CPU PC (`debug_current_pc`) |
| 0x24   | CPU_INSTR  | RO   | Current CPU instruction (`debug_current_instruction`) |

- **Size:** 40 bytes (`0x20000000 – 0x20000027`)
- **Access sizes:** `LED_OUT` supports byte, halfword, and word accesses; the elapsed-time and CPU debug registers are word reads.
- **Latency:** Single-cycle (ready = 1'b1)
- **Note:** Elapsed-time counters use the system controller `CLK_FREQ_HZ` parameter.
- **Constants:** `SYSCTRL_BASE`, `SYSCTRL_SIZE`, `SYSCTRL_STATUS_OFFSET`, `SYSCTRL_RESET_OFFSET`, `SYSCTRL_BOOT_OFFSET`, `SYSCTRL_HALT_OFFSET`, `SYSCTRL_LED_OUT_OFFSET`, `SYSCTRL_ELAPSED_US_OFFSET`, `SYSCTRL_ELAPSED_MS_OFFSET`, `SYSCTRL_ELAPSED_S_OFFSET`, `SYSCTRL_CPU_PC_OFFSET`, `SYSCTRL_CPU_INSTR_OFFSET`, `sysctrl_cpu_pc_addr()`, `sysctrl_cpu_instr_addr()`
- **CPU reset sequencing:** `RESET` writes with bit 0 set hold `req_cpu_halt` high until `cpu_halted`, pulse `cpu_rst` high for one cycle, and block new A-channel requests until `cpu_booting` reasserts and the D-channel completion response is returned.

## DRAM (0x80000000 - 0x8FFFFFFF)

System memory occupying a 256 MiB window in the upper-half Rust peripheral space. All test
programs should use addresses within this range for data storage.

**Constants:** `DRAM_BASE`, `DRAM_END`

```rust
lui(reg, 0x80000000);  // Load DRAM base address
sw(reg, val, offset);   // Store data
```
