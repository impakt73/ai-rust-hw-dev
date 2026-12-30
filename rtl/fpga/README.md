# FPGA Synthesis

This directory contains the board wrappers, constraints, and build collateral for the supported FPGA targets in this repository.

## Supported targets

- **`TARGET=ecp5_icepi_zero`** *(default)* — iCE Pi Zero (Lattice ECP5-25F) via Yosys + nextpnr-ecp5 + ecppack
- **`TARGET=artix7_alchitry_au`** — Alchitry Au (Xilinx Artix-7) via Vivado batch Tcl
- **`TARGET=cyclonev_analogue_pocket`** — Analogue Pocket bring-up target via Quartus batch Tcl
- **`TARGET=gowin_tang_primer_25k`** — Sipeed Tang Primer 25K bring-up target via Gowin batch Tcl

## Default open-source target

The repository's default FPGA flow is now **`ecp5_icepi_zero`**.

Current baseline characteristics for that target:

- **Board / FPGA**: iCE Pi Zero / ECP5-25F-CABGA256
- **Clocking**: 50 MHz board oscillator reference for PLL and board reset button debounce; single 100 MHz PLL `out0` clock shared by system, LED PWM, and SDRAM controller (plus 225° forwarded clock and 270° DQ sample clock)
- **Programming default**: SRAM (`PROGRAM_MODE=sram`)
- **Primary artifact**: `build/ecp5_icepi_zero/riscv_fpga.bit`
- **Timing target**: the 100 MHz `sys_clk` domain must report at least **100 MHz** with **>= 1.0 ns** post-route setup slack (equivalent to >= 111.11 MHz Fmax at a 10 ns period). `make` enforces this through `fpga_timing_check.py`.
- **Host link**: UART-backed host bus through `fpga_common_top`

## Quick start

### Install open-source ECP5 tools

```bash
sudo apt-get update
sudo apt-get install -y yosys fpga-trellis fpga-trellis-database nextpnr-ecp5 openfpgaloader
```

### Build the default target

```bash
cd rtl/fpga
make
```

### Build another supported target

```bash
cd rtl/fpga
make TARGET=artix7_alchitry_au
make TARGET=cyclonev_analogue_pocket
make TARGET=gowin_tang_primer_25k
```

### Program the default target

```bash
cd rtl/fpga
sudo make program

# Equivalent explicit command
sudo openFPGALoader -b icepi-zero -m build/ecp5_icepi_zero/riscv_fpga.bit
```

`sudo` is only needed if your user lacks udev permission for the JTAG cable.
If you already have a udev rule (or are in the `dialout`/`plugdev` group with
the right rules), the same command works without `sudo`.

### Find the connected board

Confirm the board is detected over JTAG and note the serial device for the
host link:

```bash
openFPGALoader -b icepi-zero --detect   # should report Lattice ECP5, LFE5U-25
ls /dev/ttyUSB*                          # host UART typically shows up as /dev/ttyUSB0
```

### Run a test ELF on the board

Use `fpga-host` to load and run a bare-metal ELF over the board UART link. From the repository root, first build the test program if needed:

```bash
(cd rust-test-program && cargo build --release --bin test_sdram)
```

Run it headlessly with `fpga-host run`:

```bash
cargo run -p fpga-host -- run \
  --device /dev/ttyUSB0 \
  --baud 1000000 \
  --elf rust-test-program/target/riscv32imafc-unknown-none-elf/release/test_sdram \
  --timeout 120
```

Headless mode connects to the target, loads the ELF, resets the CPU if it is not in boot-wait state, boots the program, and waits for tohost termination or CPU halt. It exits with status 0 only when the program reports `SUCCESS_CODE` (`0x2a`), and exits nonzero on timeout or a non-success exit code.

After a successful run, `--dump-buffer BASE:SIZE:FILE` can save a raw `.bin`
memory range and `--dump-image BASE:WIDTH:HEIGHT:STRIDE:FILE` can save a
32-bit little-endian XRGB8888 framebuffer as a `.png` image. For example, to
extract the GFX2D test card rendered by `test_gfx2d_framebuffer_image`:

```bash
cargo run -p fpga-host -- run \
  --device /dev/ttyUSB0 \
  --baud 3000000 \
  --elf rust-test-program/target/riscv32imafc-unknown-none-elf/release/test_gfx2d_framebuffer_image \
  --timeout 120 \
  --dump-image 0x10100000:256:224:1024:frame.png
```

See [fpga-host/README.md](../../fpga-host/README.md) for the dump format
details.

For interactive use, start the TUI and enter `help` to list shell commands (`loadelf`, `boot`, `read`, `write`, `memtest`, `reset`, and others):

```bash
cargo run -p fpga-host -- fpga --device /dev/ttyUSB0 --baud 1000000
```

Use `cargo run -p fpga-host -- --help` or `cargo run -p fpga-host -- run --help` for all CLI options. Adjust `--device` and `--baud` for the connected board (the default baud rate is 1,000,000). See [fpga-host/README.md](../../fpga-host/README.md) for the interactive TUI command list.

## Standardized FPGA stats

Use the stats flow when you need concise utilization and max-frequency data for a supported target with stats support.

```bash
cd rtl/fpga
make TARGET=ecp5_icepi_zero stats STATS_FORMAT=text
make TARGET=ecp5_icepi_zero stats STATS_FORMAT=json
make TARGET=artix7_alchitry_au stats STATS_FORMAT=markdown
```

Generated artifacts land under `build/<target>/`:

- `riscv_fpga_stats.json`
- `riscv_fpga_stats.md`

For `ecp5_icepi_zero`, the stats target the 100 MHz `sys_clk` domain and report both
frequency margin and post-route setup slack against the 1.0 ns minimum.

Stats are currently implemented for:

- `ecp5_icepi_zero`
- `artix7_alchitry_au`

## Detailed SDF timing path analysis

nextpnr's built-in timing report prints only the single worst path per clock
domain. For ECP5 timing closure work, `fpga_sdf_top_paths.py` reconstructs the
post-route timing graph from a nextpnr SDF file and reports ranked endpoint
paths, slack threshold counts, and optional per-module summaries. It uses the
routed `INTERCONNECT`, `IOPATH`, and `SETUPHOLD` delays directly, so it does not
require a Liberty library or OpenSTA installation.

### Generate the ECP5 SDF

Build or synthesize the target first, then replay nextpnr with `--sdf` to
annotate the routed delays (the build makefile does not emit the SDF by
default):

```bash
cd rtl/fpga
make TARGET=ecp5_icepi_zero

nextpnr-ecp5 --25k --package CABGA256 \
  --json build/ecp5_icepi_zero/riscv_fpga.json \
  --lpf ecp5_icepi_zero/ecp5_icepi_zero.lpf \
  --textcfg /tmp/ecp5_icepi_zero_sdf.config \
  --freq 50 \
  --sdc "$(pwd)/ecp5_icepi_zero/timing_async.sdc" \
  --sdf build/ecp5_icepi_zero/riscv_fpga.sdf
```

### Report top paths and thresholds

`sys_clk` at 100 MHz (10 ns period) is the default analysis target. The ECP5
iCE Pi Zero acceptance floor is **1.0 ns** of setup slack, so endpoints reported
below `slack 1.000 ns` are regressions:

```bash
cd rtl/fpga
python3 fpga_sdf_top_paths.py
```

Useful options:

```bash
python3 fpga_sdf_top_paths.py \
  --sdf build/ecp5_icepi_zero/riscv_fpga.sdf \
  --clock-pattern sys_clk \
  --period-ns 10.0 \
  --top 100 \
  --slack-less-than 2.0 \
  --module-summary
```

The ranked list reports the worst path per unique timing endpoint pin. Slack
thresholds count unique endpoint pins and unique endpoint cells separately
because a single flip-flop can have several constrained data pins (`M`, `DI`,
`CE`, `LSR`). The script uses worst-case (max) SDF delay values and checks setup
paths only; hold and cross-domain paths remain in nextpnr's normal reporting.

## Files

- **`common/fpga_common_top.sv`** — Shared FPGA integration wrapper used by the UART-backed board targets
- **`ecp5_icepi_zero/`** — Default open-source target wrapper, LPF constraints, and timing exceptions
- **`artix7_alchitry_au/`** — Artix-7 wrapper, XDC constraints, and Vivado batch flow
- **`cyclonev_analogue_pocket/`** — Quartus bring-up target and Pocket packaging collateral
- **`gowin_tang_primer_25k/`** — Gowin bring-up target and batch-flow collateral
- **`Makefile`** — Common build entry point for all supported targets
- **`fpga_design_stats.py`** — Normalized timing/utilization summary generator
- **`fpga_sdf_top_paths.py`** — Ranked SDF timing endpoint and threshold report generator

## Common commands

```bash
cd rtl/fpga
make help
make timing
make utilization
make clean
make check-tools
```

## Toolchain notes

### ECP5 iCE Pi Zero

- Uses Yosys + nextpnr-ecp5 + ecppack
- Uses `ecp5_icepi_zero/ecp5_icepi_zero.lpf` for pin constraints
- Uses `ecp5_icepi_zero/timing_async.sdc` for external timing intent
- Uses `openFPGALoader -b icepi-zero` for programming

### Artix-7 Alchitry Au

- Uses the checked-in Vivado batch Tcl flow in `artix7_alchitry_au/vivado_build.tcl`
- Emits reports and bitstream artifacts under `build/artix7_alchitry_au/`

### Analogue Pocket

- Uses the checked-in Quartus batch Tcl flow in `cyclonev_analogue_pocket/quartus_build.tcl`
- Produces a packaged Pocket deployment artifact during the build flow
- Remains a bring-up target rather than a default CI-validated flow

### Tang Primer 25K

- Uses the checked-in Gowin batch Tcl flow in `gowin_tang_primer_25k/gowin_build.tcl`
- Remains a local bring-up target outside default CI

## CI policy

GitHub Actions now verifies synthesis only for the default **`ecp5_icepi_zero`** target, including the 100 MHz `sys_clk` target and 1.0 ns minimum setup slack enforced by `fpga_timing_check.py`. Vendor-tool flows remain checked-in and reviewable, but they are intentionally outside the default CI environment.
