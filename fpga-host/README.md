# fpga-host

Host-side utility for communicating with the RISC-V CPU on FPGA hardware (and
in the simulator) over the device-runtime abstraction. It provides three
subcommands:

| Subcommand | Purpose |
|------------|---------|
| `run`      | Headless: load an ELF, boot the CPU, and wait for tohost termination or halt. Exits 0 only on `SUCCESS_CODE` (0x2a). Suitable for CI-style scripts. |
| `uart-bench` | Headless bidirectional UART integrity benchmark: writes pseudorandom data and verifies readback over the serial host link. |
| `fpga`     | Interactive terminal UI (ratatui) with a scrolling log and command shell. |
| `sim`      | Interactive TUI backed by the software simulator instead of hardware. |

Run `cargo run -p fpga-host -- --help` (or `-- run --help`, `-- fpga --help`)
for the full option list.

## Quick start (headless test run on the board)

The board must already be programmed with the FPGA bitstream. See
[rtl/fpga/README.md](../rtl/fpga/README.md) for bitstream build/programming
and board detection; this section covers only the host side.

```bash
# Build a bare-metal test program
(cd rust-test-program && cargo build --release --bin test_sdram)

# Load it onto the board and wait for completion
cargo run -p fpga-host -- run \
  --device /dev/ttyUSB0 \
  --baud 1000000 \
  --elf rust-test-program/target/riscv32imafc-unknown-none-elf/release/test_sdram \
  --timeout 120
```

## Headless memory and image dumps

`fpga-host run` can capture device memory to disk after the program completes
successfully. Both options are repeatable and values accept decimal or
`0x`-prefixed hexadecimal:

- `--dump-buffer BASE:SIZE:FILE` — read `SIZE` bytes starting at `BASE` and
  write them to `FILE` (must end in `.bin`).
- `--dump-image BASE:WIDTH:HEIGHT:STRIDE:FILE` — read a framebuffer starting at
  `BASE` with the given pixel width, height, and row stride/pitch in bytes, and
  write it to `FILE` (must end in `.png`). Pixels are 32-bit little-endian
  XRGB8888 words as written by the GFX2D framebuffer peripheral.

Dumps are only captured if the program reports `SUCCESS_CODE`; failed or timed
out runs never write output files.

```bash
# Dump the 256x224 GFX2D test card framebuffer at 0x10100000 as a PNG
cargo run -p fpga-host -- run \
  --device /dev/ttyUSB0 \
  --baud 3000000 \
  --elf rust-test-program/target/riscv32imafc-unknown-none-elf/release/test_gfx2d_framebuffer_image \
  --timeout 120 \
  --dump-image 0x10100000:256:224:1024:frame.png

# Dump a raw 0x38000-byte buffer from the same region
cargo run -p fpga-host -- run \
  --device /dev/ttyUSB0 \
  --baud 3000000 \
  --elf rust-test-program/target/riscv32imafc-unknown-none-elf/release/test_gfx2d_framebuffer_image \
  --timeout 120 \
  --dump-buffer 0x10100000:0x38000:frame.bin
```

## UART integrity benchmark

The FPGA bitstream's compiled baud rate must match `--baud`. The benchmark
writes pseudorandom words to the RTL SRAM, reads them back, and verifies every
byte; it exits nonzero on any timeout, mismatch, or short response.

```bash
cargo run -p fpga-host -- uart-bench \
  --device /dev/ttyUSB0 \
  --baud 3000000 \
  --size 8192 \
  --iterations 16
```

`--address` defaults to the RTL SRAM base `0x70000000`; `--size` must be a
nonzero multiple of 4 and fit within the chosen region.

## Interactive TUI

```bash
cargo run -p fpga-host -- fpga --device /dev/ttyUSB0 --baud 1000000
```

Inside the TUI, type `help` for the command list. Available shell commands:

- `status` — show current device connection status
- `connect fpga <device> [baud]` / `connect sim` — (dis)connect to a device runtime
- `disconnect` — close the current device connection
- `loadelf <path>` — load an ELF file into memory
- `loadmem <address> <path>` — load a raw binary at an address
- `dumpmem <address> <size> <path>` — dump a memory region to disk
- `memtest <address> <size>` — write/verify an address-based memory test pattern
- `read <address> [--size byte|halfword|word]` — read memory
- `write <address> <data> [--size byte|halfword|word]` — write memory
- `reset [--hard]` — soft (CPU-only) or hard (system) reset via the system controller
- `boot [address]` — boot the CPU from an address or the last ELF entry point
- `exit` / `quit` / `q` — exit

## Related documentation

- **[rtl/fpga/README.md](../rtl/fpga/README.md)** — bitstream build, board
  programming, board detection, and the full hardware bring-up workflow
- **[rust-test-program/README.md](../rust-test-program/README.md)** — building
  the bare-metal test ELFs that run on the board
- **[device-runtime/](../device-runtime/)** — the runtime abstraction shared
  with the simulator backend
