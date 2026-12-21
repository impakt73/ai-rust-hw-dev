# fpga-host

Host-side utility for communicating with the RISC-V CPU on FPGA hardware (and
in the simulator) over the device-runtime abstraction. It provides three
subcommands:

| Subcommand | Purpose |
|------------|---------|
| `run`      | Headless: load an ELF, boot the CPU, and wait for tohost termination or halt. Exits 0 only on `SUCCESS_CODE` (0x2a). Suitable for CI-style scripts. |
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
