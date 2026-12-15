# iCE Pi Zero SDRAM Hardware Research

Research date: 2026-12-14

## Executive Summary

The iCE Pi Zero (ECP5-25F) has a **Winbond W9825G6KH-6**, a 3.3 V, 16-bit SDR
SDRAM organized as **4 banks × 8192 rows × 512 columns × 16 bits = 32 MiB**.
It is a plain single-data-rate SDRAM (no DQS, no DDR PHY) wired directly to the
ECP5 with 3.3 V LVCMOS I/O.

The repository's shared `rtl/common/memory/sdram_controller.sv` is a reasonable
starting point and is **architecturally reusable**, but it is **not currently a
drop-in fit** for the iCE Pi Zero:

1. Its address mapping is hard-coded for the Pocket's 512 Mbit part
   (`4 banks × 8192 rows × 1024 columns = 64 MiB`), while the W9825 has only
   `512` columns (`32 MiB`). As written, bit 8 of the controller word address is
   driven on `sdram_a[9]`, which is not a column address on the W9825.
2. It has no `phy_csn` or `phy_clk` outputs. The board needs `sdram_csn` driven
   and a PLL/ODDR-generated `sdram_clk` on pin `A3`.
3. Its initialization sequence writes an Extended Mode Register (BA = `10`),
   which the W9825 does not implement; the W9825 specifies 8 auto-refresh cycles
   during initialization, while the controller issues only 2.
4. The controller never issues a PRECHARGE for normal read/write transactions
   (`A10` is always 0 in the READ/WRITE command states), and it always issues
   ACT to the target bank on the next transaction. The existing test model does
   not enforce JEDEC precharge rules, so this is not caught by current tests.
5. The repository's SDRAM peripheral/window is globally described as 64 MiB
   (`0x1000_0000–0x13FF_FFFF`), while this board has 32 MiB of physical SDRAM.

Clocking also needs a new ECP5 PLL domain (the current board target runs the CPU
directly at 50 MHz with no PLL), plus a forwarded, phase-shifted SDRAM clock and
a DQ capture clock strategy.

**Verdict:** parameterize the shared
`rtl/common/memory/sdram_controller.sv` so one implementation supports both the
Pocket and iCE Pi Zero, rather than forking. Keep the existing Pocket values as
the default/parameter set (`COL_WORD_BITS=9`, EMR enabled, 2 init refreshes),
add W9825 overrides (`COL_WORD_BITS=8`, EMR disabled, 8 init refreshes,
auto-precharge/tRAS/tRC guards), and test both configurations. The Pocket SDRAM
path is not currently working properly, so the shared correctness fixes
(precharge/row timing, init sequence) are intended to benefit that platform too;
validate them on the iCE Pi Zero first, then validate the Pocket configuration
(and hardware if available). The existing `sdram_peripheral` + CPU bus
integration is preserved because the controller's word/PHY interface stays
unchanged.

**Clocking verdict:** keep the CPU/system domain at 50 MHz and add only a
separate SDRAM clock domain (50 MHz for P0, optional 100 MHz PLL for P1). The
board oscillator is already 50 MHz, so 100 MHz still requires a PLL; moreover
the current ECP5 CPU design only closes at ~65 MHz (`docs/fpga/TIMING_ANALYSIS_ECP5.md`),
so running the whole design at 100 MHz would add a CPU timing-closure project
without simplifying SDRAM bring-up. `sdram_peripheral` already has a
`bus_cdc_bridge` between `sys_clk` and `sdram_clk`.

---

## 1. Board SDRAM Hardware

### 1.1 Device and wiring

- **SDRAM IC:** `U11`, Winbond **W9825G6KH-6** (`TSOP-II-54`, 16-bit data).
- **Organization:** 4,194,304 words × 4 banks × 16 bits = 256 Mbit = **32 MiB**.
- **Addressing:** row `A0–A12` (13 bits / 8192 rows), column `A0–A8`
  (9 bits / 512 columns), bank `BA0–BA1`, `A10` = auto-precharge during
  READ/WRITE and precharge-all during PRECHARGE.
- **Interface:** SDR (single data rate), LVTTL/LVCMOS33, 3.3 V; no differential
  clock and no DQS.
- **Byte masks:** `LDQM` (lower byte), `UDQM` (upper byte), active-high mask.
- **Speed grade:** `-6` = 166 MHz at CL3 or 133 MHz at CL2.
- **Schematic:** `hardware/v1.4/sdram.kicad_sch` in the upstream board repository
  (U11 driven directly by ECP5 pins; local 100 nF / 10 µF decoupling on v1.4).
- **Board revision notes:** SDRAM pin sites are identical on v1.0–v1.4. v1.0/v1.1
  LPF names the data bus `sdram_d[...]`; v1.2–v1.4 use `sdram_dq[...]`. v1.4
  improved SDRAM length matching and decoupling.

### 1.2 Pinout and constraints (upstream v1.4 LPF)

The current repository LPF only constrains clock, reset, LEDs and UART, so all
SDRAM pin assignments must be added to
`rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero.lpf`.

| Signal | ECP5 site | Notes |
|---|---|---|
| `sdram_a[0]` | `B10` | |
| `sdram_a[1]` | `A9` | |
| `sdram_a[2]` | `B9` | |
| `sdram_a[3]` | `A8` | |
| `sdram_a[4]` | `B8` | |
| `sdram_a[5]` | `A7` | |
| `sdram_a[6]` | `B7` | |
| `sdram_a[7]` | `A6` | |
| `sdram_a[8]` | `B6` | |
| `sdram_a[9]` | `A5` | |
| `sdram_a[10]` | `A10` | Auto-precharge / precharge-all |
| `sdram_a[11]` | `B5` | |
| `sdram_a[12]` | `A4` | |
| `sdram_dq[0]` | `B16` | Bidirectional |
| `sdram_dq[1]` | `C14` | |
| `sdram_dq[2]` | `C16` | |
| `sdram_dq[3]` | `C15` | |
| `sdram_dq[4]` | `D16` | |
| `sdram_dq[5]` | `A15` | |
| `sdram_dq[6]` | `B15` | |
| `sdram_dq[7]` | `A14` | |
| `sdram_dq[8]` | `A2` | |
| `sdram_dq[9]` | `B2` | |
| `sdram_dq[10]` | `E2` | |
| `sdram_dq[11]` | `D1` | |
| `sdram_dq[12]` | `C2` | |
| `sdram_dq[13]` | `C1` | |
| `sdram_dq[14]` | `C3` | |
| `sdram_dq[15]` | `B1` | |
| `sdram_ba[0]` | `A11` | |
| `sdram_ba[1]` | `B11` | |
| `sdram_dqm[0]` | `B14` | Lower-byte mask |
| `sdram_dqm[1]` | `B3` | Upper-byte mask |
| `sdram_csn` | `B12` | Active-low chip select |
| `sdram_cke` | `B4` | Active-high clock enable |
| `sdram_clk` | `A3` | Forwarded SDRAM clock |
| `sdram_wen` | `A13` | Active-low write enable |
| `sdram_casn` | `B13` | Active-low column strobe |
| `sdram_rasn` | `A12` | Active-low row strobe |

Upstream constraint style is:

```text
LOCATE COMP "sdram_a[0]" SITE "B10";
IOBUF PORT "sdram_a[0]" IO_TYPE=LVCMOS33 PULLMODE=NONE DRIVE=4;
```

`sdram_dq[*]` are bidirectional, so they must be declared as top-level `inout`
and receive `IOBUF` constraints. `sdram_clk` (`A3`) is a general-purpose I/O,
**not a dedicated clock input pin**; it must be driven out from the FPGA through
an ECP5 DDR output primitive (e.g. `ODDRX1F`, the cell LiteX `DDROutput` maps
to) or equivalent clock-forwarding path. It cannot be used to feed a PLL.

The board's 50 MHz oscillator is on `M1` for v1.3/v1.4 (v1.0–v1.2 used `M2`).
The repository already constrains `clk` to `M1`, so it targets v1.3/v1.4.

### 1.3 W9825G6KH-6 timing data

From the Winbond W9825G6KH datasheet (Rev. A05):

| Parameter | `-6` grade | Controller default (`CONTROLLER_CLK_FREQ_HZ=133M`) |
|---|---|---|
| `tCK` CL3 / CL2 | 6 ns / 7.5 ns | 7.5 ns (133 MHz) |
| `tRCD` | 15 ns | `ceil(18 ns)` → conservative |
| `tRP` | 15 ns | `ceil(18 ns)` → conservative |
| `tRAS` | 42 ns min | not explicitly enforced per transaction |
| `tRC` | 60 ns | not explicitly enforced |
| `tWR` | 2 tCK | uses `ceil(15 ns)`, min 2 cycles |
| `tCCD` | 1 tCK | back-to-back two halfword commands (OK) |
| `tRRD` | 2 tCK | not explicitly enforced |
| `tRSC` / `tMRD` | 2 tCK | 2 cycles |
| `tRFC` | ~60 ns (LiteDRAM value) | 80 ns conservative |
| `tREF` | 8K cycles / 64 ms = 7.8125 µs | `7_813 ns` minus slip |
| Power-up pause | 200 µs min | `INIT_DELAY_US=200` default |

At 100 MHz or 133 MHz the controller's conservative `tRP/tRCD/tRFC/tWR` values
are adequate, but its missing row-precharge handling and `tRAS/tRC` enforcement
are real protocol gaps (see section 3).

W9825 power-up requirements from section 7.1:

1. Hold the device in NOP during a minimum 200 µs pause; datasheet explicitly
   says DQM and CKE should be held high during the initial pause to avoid DQ
   contention.
2. Precharge all banks.
3. Issue **eight** Auto Refresh cycles (before or after mode-register set).
4. Program the Mode Register (BA = `00`, BS0/BS1 = `0`). W9825 supports mode
   register fields for burst length, CAS latency 2/3, sequential/interleave,
   and single-write mode. It **does not have an extended mode register**; the
   mode-register table specifies BS0 = 0 and BS1 = 0.

---

## 2. Comparison with the Analogue Pocket SDRAM

The Pocket target uses the same shared RTL controller through
`rtl/fpga/cyclonev_analogue_pocket/src/fpga/core/core_top.v:422-446`:

```text
sdram_controller #(
    .CONTROLLER_CLK_FREQ_HZ(133_000_000),
    .CAS_LATENCY(3),
    .EXTRA_READ_LATENCY_CYCLES(0)
) sdram_inst ( ... .phy_a(dram_a) ... )
```

The Pocket's SDRAM is a 512 Mbit x16 part (e.g. AS4C32M16MS): **4 banks × 8192
rows × 1024 columns × 16 bits = 64 MiB**. LiteDRAM models the same part as:

```text
AS4C32M16: nbanks=4, nrows=8192, ncols=1024
W9825G6KH6: nbanks=4, nrows=8192, ncols=512
```

That geometry difference is why the shared controller currently matches the
Pocket and not the iCE Pi Zero.

The legacy `rtl/fpga/cyclonev_analogue_pocket/src/fpga/core/io_sdram.v` is the
older Analogue controller with a burst interface; it is not what the Pocket
`core_top.v` currently integrates. The shared `sdram_controller` (word/PHY
interface) is the single parameterized implementation for both boards; the
device differences are passed as parameters (section 4.3).

| Item | Shared controller / Pocket | iCE Pi Zero / W9825 | Impact |
|---|---|---|---|
| Word capacity | 24-bit word addr, 64 MiB | 23-bit word addr, 32 MiB | Address geometry mismatch |
| Row address | `word_addr[21:9]` (13 bits) | 13 bits `A0–A12` | Matches row width |
| Column address | 2 halfword columns using `A0–A9` (1024 cols) | `A0–A8` only (512 cols) | `A9` is not a column pin on W9825; word addr bit 8 is lost/aliased |
| Bank address | `word_addr[23:22]` | `BA0–BA1` | Matches width |
| Initialization | 200 µs, precharge, 2 refreshes, MR, EMR | 200 µs, precharge, 8 refreshes, MR only | EMR is unsupported; refresh count short |
| Chip select | not output (tied implicitly on Pocket) | `sdram_csn` pin on board | Must drive low or add output |
| Clocking | Cyclone V PLL 133 MHz + DDIO forwarded clock + sample clock | ECP5 has 2 PLLs (currently 0 used), 50 MHz board clock | New PLL/PHY wrapper required |
| Read timing | external clock phases (+90 / −90) in Pocket SDC | ECP5 PLL phase + DQ sample clock needed | Must tune `EXTRA_READ_LATENCY_CYCLES` / phase |

The shared controller's PHY command encoding is active-low and matches the board
signals: `{phy_ras, phy_cas, phy_we}` with `NOP=111`, `ACT=011`, `READ=101`,
`WRITE=100`, `PRECHG=010`, `AUTOREF=001`, `LMR=000`. `phy_cke` is active-high,
`phy_dqm` active-high mask, `phy_dq` is a 16-bit tristate bus. These map directly
to the W9825 pins.

---

## 3. Issues to Address in `sdram_controller.sv`

The shared implementation (`rtl/common/memory/sdram_controller.sv`) has the
following limitations for the W9825. Fix them in the shared module using
parameters for the device-dependent geometry/init/timing values so the same
module serves both Pocket and iCE Pi Zero. The iCE Pi Zero prototype is the
first place to validate the fixes; the Pocket configuration must remain
buildable/testable with its own parameter set and be validated once the fixes
work on hardware. These issues are independent of the ECP5 clocking work.

### 3.1 Hard-coded Pocket geometry

`rtl/common/memory/sdram_controller.sv:182-186`:

```text
req_bank          = req_word_addr[23:22];
req_row           = req_word_addr[21:9];
req_col_halfword  = {req_word_addr[8:0], 1'b0};
req_col_halfword_next = req_col_halfword + 10'd1;
```

For the W9825, only 9 column bits (`A0–A8`) exist, and `A9` is not used for
column addressing. With the current mapping, `req_word_addr[8]` goes out on
`A9` and is ignored by the chip; the logical address loses that bit and the
controller's assumed 64 MiB mapping aliases across rows instead of forming a
contiguous 32 MiB window. The clean fix is to parameterize the address layout
(e.g. `BANK_BITS`, `ROW_BITS`, `COL_BITS` or a geometry enum), selecting:

- W9825: bank `[22:21]`, row `[20:8]`, word column `[7:0]`
  (halfword column = `{word_col, 1'b0}` on `A0–A8`).
- Pocket AS4C32M16: bank `[23:22]`, row `[21:9]`, word column `[8:0]`
  (halfword column = `{word_col, 1'b0}` on `A0–A9`).

Also update the test harness (`rtl/common/wrappers/sdram_controller_test_wrapper.sv`)
to model W9825 row/column sizes and verify row/bank boundary crossing.

### 3.2 No chip-select or clock output

The controller emits `phy_ras/cas/we/cke/ba/a/dq/dqm` but no `phy_csn` and no
`phy_clk`. On iCE Pi Zero:

- `sdram_csn` (pin `B12`) must be driven low for the single chip. This can be a
  board-level tie to `1'b0` initially, but adding `phy_csn` to the controller is
  cleaner and allows future power-up/self-refresh behavior.
- `sdram_clk` (pin `A3`) must be generated by the board wrapper from a PLL
  output through an `ODDRX1F`/DDIO primitive. It is not part of the controller
  currently, consistent with Pocket where `altddio_out` drove `dram_clk`
  separately (`core_top.v:448-463`).

### 3.3 Initialization sequence does not match W9825

- `ST_INIT_MR` writes `MODE_REG` with `BA=00`; this matches W9825
  (`CAS=3`, burst length 1, sequential, write burst mode 0).
- `ST_INIT_EMR` then writes `EXT_MODE_REG` with `BA=10`
  (`sdram_controller.sv:339-345`). W9825 has no extended mode register and its
  mode-register table requires BS0/BS1 = 0. Make this state optional/skipped for
  W9825.
- Controller does 2 auto-refreshes before MR; W9825 asks for 8 auto-refreshes.
  Add an init-refresh count parameter/loop.
- During the 200 µs pause the controller holds `phy_cke=0` and `phy_dqm=00`
  (mask disabled) due to reset (`sdram_controller.sv:195-210` and
  `ST_RESET`/`ST_INIT_WAIT`). W9825 recommends CKE and DQM high during the
  power-up pause; consider driving DQM high until init completes, and verify CKE
  timing against the datasheet.

The 200 µs initial pause itself (`INIT_DELAY_US=200`) is correct.

### 3.4 Missing per-transaction PRECHARGE / red flag for real chips

The controller issues `CMD_ACT` on every transaction (`ST_ACTIVATE`), then
`CMD_READ`/`CMD_WRITE` with `A10 = 0` in both command states
(`sdram_controller.sv:409-428,456-474`). There is no `CMD_PRECHG` outside the
initialization sequence and no per-bank open-row tracking.

JEDEC SDR SDRAM requires a bank to be precharged before another ACT to that
bank, and requires `tRAS`/`tRC` constraints to be met. The current behavioral
test wrapper accepts repeated ACT commands and simply overwrites its active row
(`sdram_controller_test_wrapper.sv`, `CMD_ACT` case), so it does not catch this.

Options when adapting the controller:

- **Simplest:** use auto-precharge (`A10=1`) on the final halfword command
  (second READ/WRITE of a 32-bit word), then ensure recovery waits satisfy
  `tWR + tRP` (and `tRAS`; reads may need extra active time). Handle the case of
  a 32-bit write split into two halfword commands carefully.
- **More efficient:** track the currently active row per bank, keep it open,
  issue PRECHARGE only when switching row/bank, and enforce `tRAS`/`tRC`.
- At minimum, add explicit PRECHARGE states and update the test model to reject
  a second ACT to an un-precharged bank.

Without one of these changes, real hardware is not guaranteed to work beyond a
single open row.

### 3.5 Read capture/sample latency

`sdram_controller` has separate `controller_clk` and `sample_clk` inputs; DQ is
registered on `sample_clk` (`sdram_controller.sv:189-191`) and then staged into
`controller_clk`. The read completion pipeline is
`BASE_READ_CAPTURE_STAGES = CAS_LATENCY + 4` plus
`EXTRA_READ_LATENCY_CYCLES` (`sdram_controller.sv:113-118`). On Pocket the
constraints target controller `0°`, forwarded clock `+90°`, and sample clock
`−90°` (see `core_top.v:419-425` and `core_constraints.sdc`). For ECP5 you need
equivalent PLL outputs/phases and should keep `EXTRA_READ_LATENCY_CYCLES` as a
tuning knob during board bring-up.

---

## 4. Integration Plan with Existing Repository Pieces

### 4.1 What already exists

The rest of the data path is already present:

- `rtl/common/top.sv` exposes `ENABLE_SDRAM`,
  `SDRAM_BASE_ADDR=0x1000_0000`, `SDRAM_ADDR_SIZE=0x0400_0000`, a `sdram_clk`
  input, and the `sdram_word_*` handshake ports. It instantiates
  `sdram_peripheral` and maps it as `registered_bus` slave 3
  (`top.sv:19-32,103-108,835-859`).
- `sdram_peripheral` (`rtl/common/peripherals/sdram_peripheral.sv:3-27`) takes a
  CPU-side bus request on `sys_clk`, crosses it via `bus_cdc_bridge` into
  `sdram_clk`, and emits the 24-bit-word `word_rd/word_wr/word_addr/word_data`
  requests to the controller. It already supports byte/halfword/word accesses
  via read-modify-write.
- `rtl/fpga/common/fpga_common_top.sv:2-71` already has `ENABLE_SDRAM`,
  `SDRAM_BASE_ADDR`, `SDRAM_ADDR_SIZE`, `sdram_clk`, and `sdram_word_*` ports.
- `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_top.sv` currently disables all of
  this: `.sdram_clk(1'b0)` and ties `sdram_word_*` outputs off
  (`lines 56, 81-86`).
- `rtl/fpga/Makefile` already includes `sdram_controller.sv` and
  `sdram_peripheral.sv` in `RTL_SOURCES`; the parameterized controller needs no
  new source entry.
- `riscv_shared/src/bus.rs:37-39` defines the global RTL SDRAM window as
  `0x1000_0000`, size `0x0400_0000` (64 MiB).

### 4.2 Required board wrapper changes

**Why not run the whole iCE Pi Zero design at 100 MHz?** Running the CPU/host
system at 100 MHz is not simpler for this bring-up:

- The board oscillator is 50 MHz, so any 100 MHz design still needs an ECP5 PLL;
  keeping the CPU at 50 MHz does not avoid the PLL once the optional 100 MHz
  SDRAM domain (P1) is enabled.
- The existing ECP5 CPU/host build closes at 65.02 MHz for a 50 MHz target
  (`docs/fpga/TIMING_ANALYSIS_ECP5.md` with the 15.4 ns critical path through
  the CPU control/ALU/host-bus path). A whole-design 100 MHz target would fail
  timing without CPU pipelining/ALU work and extra SystemVerilog timing work,
  which is orthogonal and much larger than getting SDRAM working.
- Changing `sys_clk` also changes CPU timing, `CLK_FREQ_HZ`-dependent host/UART/
  timer behavior and every verification model. The existing
  `sdram_peripheral` already crosses `sys_clk` to `sdram_clk` through
  `bus_cdc_bridge`, so a separate SDRAM domain costs almost nothing.

Therefore keep `fpga_common_top.sys_clk` at 50 MHz and give only the SDRAM
controller a separate clock: 50 MHz in P0 (no PLL) and optionally 100 MHz from a
PLL in P1. If the CPU design is later optimized to run at 100 MHz, the SDRAM
domain can share that PLL output, but that is an independent optimization.

In `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_top.sv`:

1. Add top-level SDRAM ports:
   `sdram_a[12:0]`, `sdram_dq[15:0]` (inout), `sdram_ba[1:0]`,
   `sdram_dqm[1:0]`, `sdram_csn`, `sdram_cke`, `sdram_clk`, `sdram_wen`,
   `sdram_casn`, `sdram_rasn`.
2. Add an ECP5 PLL (`EHXPLLL`; the device has 2, currently 0 used) from `clk`
   (50 MHz) to generate the SDRAM controller/sample clocks **when moving beyond
   P0**. P0 uses 50 MHz directly; P1 uses 100 MHz (a 100 MHz controller clock is
   straightforward from 50 MHz; 133 MHz is feasible in PLL arithmetic but needs
   tighter timing closure and phase calibration). The chip supports 166 MHz CL3,
   but 100 MHz is a lower-risk bring-up point.
   - `fpga_common_top.sys_clk` must stay at 50 MHz (CPU, UART, timers all use
     `CLK_FREQ_HZ=50_000_000`); do not run the CPU domain at 100/133 MHz.
     `sdram_peripheral` handles the `sys_clk` → `sdram_clk` CDC.
3. Generate the forwarded SDRAM clock on `A3` from a PLL output (phase-shifted;
   LiteX's iCE Pi Zero target uses `sys_ps` at 90° plus `DDROutput(1,0,...)`;
   upstream `gateware/sdram/memtest` uses a 100 MHz PLL output with 90° phase and
   warns phase is board/timing sensitive). Use an ECP5 DDR output cell
   (`ODDRX1F`) for 50% duty cycle and pad timing.
   - Consider a phase-sweep/bring-up mode controlled over the USB/UART link
     before hard-coding a phase. Different board revisions, PLL VCO settings
     and routing can shift the valid phase window.
   - Provide a DQ sample clock with the intended phase relative to the
     controller; tune `EXTRA_READ_LATENCY_CYCLES` and phase together.
4. Instantiate the parameterized shared `sdram_controller` with:
   - `CONTROLLER_CLK_FREQ_HZ` set to the actual controller clock frequency,
   - `CAS_LATENCY=3` (or 2 if running at 100 MHz and testing CL2; datasheet
     allows CL2 at 133 MHz for `-6`),
   - W9825 geometry/init/precharge parameters from section 6.2,
   - `phy_csn` driven low (or new output tied to `sdram_csn`),
   - `phy_dq` connected directly to `sdram_dq`.
   - `phy_a/phy_ba/phy_dqm/phy_cke/phy_ras/phy_cas/phy_we` connect directly to
     the board pins (active-low command pins mean `rasn/casn/wen`).
5. Gate reset/PLL lock: hold SDRAM controller and `sdram_peripheral` reset while
   the PLL is unlocked (`rst | ~pll_locked`), with proper synchronization; the
   controller's 200 µs init wait then starts from a valid clock.
6. Update `fpga_common_top` instantiation:
   - `.ENABLE_SDRAM(1'b1)`,
   - `.SDRAM_BASE_ADDR(32'h1000_0000)`,
   - `.SDRAM_ADDR_SIZE(...)` (see memory-map decision below),
   - `.sdram_clk(sdram_ctrl_clk)`,
   - connect `.sdram_word_rd/wr/addr/data/q/busy` to the controller.
7. Add all SDRAM pin constraints to `ecp5_icepi_zero.lpf` and extend
   `timing_async.sdc` with the PLL/generated SDRAM clock(s), input delay on
   `sdram_dq`, and output delay on the SDRAM command/address/DQM/DQ outputs
   using a conservative board envelope like the Pocket SDC. Update
   `rtl/fpga/fpga_timing_check.py` only if the existing multi-clock parser needs
   adjustment; its parser already iterates all reported clocks and fails on any
   `FAIL at target`.

### 4.3 Controller strategy: one parameterized shared module

Do **not** fork the controller. The Pocket implementation is not currently
working properly, and the missing W9825 items (precharge/row timing and init
handling) are shared correctness fixes rather than board-specific quirks.
Parameterize `rtl/common/memory/sdram_controller.sv` so both boards instantiate
the same module; validate the fixes on the iCE Pi Zero first, then validate the
Pocket configuration later.

Parameter surface:

| Parameter | Pocket default/value | iCE Pi Zero (W9825) | Notes |
|---|---|---|---|
| `BANK_ADDR_BITS` | `2` | `2` | Fixed 4 banks |
| `ROW_ADDR_BITS` | `13` | `13` | Fixed 8192 rows |
| `COL_WORD_BITS` | `9` | `8` | W9825 has 9 halfword columns (`A0–A8`); Pocket has 10 (`A0–A9`) |
| `USE_EXTENDED_MODE_REG` | `1` | `0` | W9825 has no EMR; skip BA=`10` write |
| `INIT_REFRESH_COUNT` | `2` | `8` | W9825 datasheet requires 8 auto-refreshes |
| `INIT_DQM_HIGH` | `1` (verify) | `1` | Mask DQM during 200 µs power-up pause per datasheet |
| `AUTO_PRECHARGE_LAST` | `1` | `1` | Correctness fix: use `A10=1` on final halfword command; parameter allows rollback/testing |
| `T_RAS_NS` / `T_RC_NS` | `42` / `60` (verify against Pocket module) | `42` / `60` | Enforce active/precharge timing guards |
| `CONTROLLER_CLK_FREQ_HZ` | `133_000_000` | P0 `50_000_000`, P1 `100_000_000` | Existing param |
| `CAS_LATENCY` | `3` | `3` (try 2) | Existing param |
| `EXTRA_READ_LATENCY_CYCLES` | `0` | tune 0..4 | Existing param |
| `INIT_DELAY_US` | `200` | `200` | Existing param |

Implementation approach:

- Keep the existing module name, ports, word handshake and active-low PHY command
  encoding unchanged so `sdram_peripheral`, `top.sv`, Pocket `core_top.v` and the
  Verilator wrappers continue to use the same contract.
- Defaults for geometry/EMR/init-refresh remain Pocket-compatible where
  practical; the Pocket instantiation should explicitly pass its parameter set
  as well. W9825 passes its overrides explicitly from the iCE Pi Zero board top.
- Put the precharge/tRAS/tRC and init-DQM fixes in the shared logic, gated by
  `AUTO_PRECHARGE_LAST`/`INIT_DQM_HIGH` so they can be disabled or adjusted if
  Pocket validation requires it. Do not silently change the word/PHY interface.
- Keep both configurations covered in simulation: existing default/Pocket tests
  continue to run, and add a W9825 parameter configuration test
  (`sdram_controller_w9825_test_wrapper` or a parameterized harness wrapper with
  `COL_WORD_BITS=8`, `USE_EXTENDED_MODE_REG=0`, `INIT_REFRESH_COUNT=8`, etc.)
  that models precharge legality and W9825 geometry.
- Hardware sequence: validate the parameterized module on iCE Pi Zero (P0/P1/P2)
  first; after those fixes are known good, build/run the Pocket configuration
  tests and, if Pocket hardware is available, validate the Pocket target with
  its parameter set. Parameterize first; do not add a separate W9825 fork unless
  a device difference cannot be expressed cleanly as a parameter.

### 4.4 Memory-map / software decision

`riscv_shared/src/bus.rs` and `docs/memory-map.md` currently describe a **64 MiB**
SDRAM window, and `sdram_peripheral` defaults to `ADDR_SIZE=0x0400_0000`.
The W9825 physically provides **32 MiB**.

Options:

- Set the iCE Pi Zero wrapper's `SDRAM_ADDR_SIZE` to `0x0200_0000` (32 MiB).
  Keep global `riscv_shared` constants at 64 MiB only if the shared map is
  intentionally Pocket-centric; otherwise introduce a board-dependent size or
  update the shared constant/docs to 32 MiB. Note that `riscv_shared` address
  validation is used by host/test tooling and currently assumes 64 MiB.
- If keeping a 64 MiB window, explicitly document that the upper 32 MiB is
  aliased/unmapped; do not silently rely on address bit aliasing caused by the
  controller's missing bit 8.

Whatever size is chosen, make the address decode/geometry consistent before
writing SDRAM tests from Rust code; walking past 32 MiB will wrap/alias on real
hardware.

---

## 5. Reference Configurations from the Community

Useful proven starting points for this exact board:

- **LiteX board target** (`litex-hub/litex-boards`,
  `litex_boards/platforms/icepi_zero.py` and `targets/icepi_zero.py`):
  - SDRAM pin table matches the LPF above.
  - Defaults to `sdram_module_cls="W9825G6KH6"`, `sys_clk_freq=50e6`,
    `sdram_rate="1:1"`.
  - PLL creates `sys_ps` with `phase=90`, drives `sdram_clock` through
    `DDROutput(1, 0, ...)`.
  - For `1:2`, uses 2× clock and `phase=180` (comment says ideally 90° but needs
    to be increased).
- **LiteDRAM module** (`litedram/modules.py`):
  - `W9825G6KH6`: `nbanks=4`, `nrows=8192`, `ncols=512`;
    `tRP=15, tRCD=15, tWR=15, tRFC=60, tRAS=42`, `tREFI=64ms/8192`.
- **`m1nl/icepi-zero-c64` `gateware/tiny_sdram.sv`:** a small ECP5 SDRAM
  controller for the board using 9-bit column addresses (`A0–A8`), 13-bit rows,
  2-bit bank, auto-precharge on the last burst beat, and 100 MHz-style timing.
  Its interface is multi-port/burst rather than the repository's word interface,
  so it is a timestamped reference for the W9825 geometry/timing and
  auto-precharge behavior, not the chosen implementation path.
- **Upstream iCE Pi Zero `gateware/sdram/memtest` and
  `third-party/memtest`:** memtest designs with button/phase control and
  video/LED reporting; useful as source/phase reference only, not as the
  UART-only verification path used here.
- **Repository `docs/research/pocket-sdram-write-hang-root-cause.md`:** shows
  that the real Pocket controller protocol had a registered-ready timing hazard;
  the shared `sdram_controller` path is simpler (word interface with busy), but
  it reinforces that behavioral models must model the real chip/controller
  properly.

---

## 6. Minimal Hardware Prototype and Bring-up Plan

This section is intended to be sufficient to implement and run a first hardware
test without needing the CPU/host stack. The first prototype deliberately runs
at **50 MHz directly from the board oscillator (no PLL)** to minimize bring-up
moving parts. A 100 MHz PLL variant and then the full CPU integration follow
only after the basic hardware path works.

**Verification constraint:** the FPGA will be connected only through the
USB/UART link. LEDs, buttons, video and external test equipment are not assumed
to be observable. Every test result, status indication, failure detail and
interactive control path in the prototype must be delivered over UART, and a
passing/failing run must be decided solely from the UART transcript.

### 6.1 Prototype stages

| Stage | What it proves | Clocking | Key risk/decision |
|---|---|---|---|
| **P0 — standalone 50 MHz probe** | Board pins, W9825 init, controller commands, DQ read/write, row/bank geometry | Board 50 MHz `clk` directly; forwarded `sdram_clk` half-cycle delayed | Easiest functional test; no PLL/lock/phase setup; results over UART |
| **P1 — 100 MHz PLL probe** (optional) | SDRAM controller at target-ish speed and phase margins | ECP5 PLL 50→100 MHz with phase-shifted chip/sample clocks | UART-controlled phase sweep / read capture tuning |
| **P2 — CPU/host integration** | Existing `sdram_peripheral` + `top` bus path reaches real SDRAM | Start at 50 MHz (or P1 clocks after it passes) | Address window size and `sdram_peripheral` handshake; result over UART host flow |

Do not use the upstream memtest bitstream as an acceptance test for this
UART-only setup, because it reports through video/LEDs/buttons rather than the
serial link. It may still be used as a source of PLL/phase reference code.

### 6.2 Parameterized `sdram_controller` changes required for P0

Modify the shared `rtl/common/memory/sdram_controller.sv` in place using the
parameter surface from section 4.3 so both Pocket and W9825 use the same code.
For the iCE Pi Zero prototype pass the W9825 parameter set explicitly; keep the
module name and ports unchanged so `sdram_peripheral`, `top.sv`, Pocket
`core_top.v`, and the test wrappers continue to compile.

1. **Geometry parameters** (`BANK_ADDR_BITS=2`, `ROW_ADDR_BITS=13`, and
   `COL_WORD_BITS=9` default Pocket / `8` W9825; `COL_HALFWORD_BITS =
   COL_WORD_BITS + 1` is 10 for Pocket, 9 for W9825):
   - Replace the hard-coded mapping in `sdram_controller.sv:182-186` with:
     ```text
     req_col_word     = req_word_addr[COL_WORD_BITS-1:0];
     req_col_halfword = {req_col_word, 1'b0}; // width COL_HALFWORD_BITS
     req_row          = req_word_addr[COL_WORD_BITS +: ROW_ADDR_BITS];
     req_bank         = req_word_addr[COL_WORD_BITS+ROW_ADDR_BITS +: BANK_ADDR_BITS];
     ```
     This reproduces Pocket `[23:22]` bank / `[21:9]` row / `[8:0]` word col and
     gives W9825 `[22:21]` bank / `[20:8]` row / `[7:0]` word col.
   - Build `phy_a` explicitly as: `A10 = auto_precharge_bit`, lower
     `COL_HALFWORD_BITS` bits = `halfword_col`, all higher bits `0` (do not put
     a column bit on `A9` for W9825).
2. **Initialization parameters**:
   - `USE_EXTENDED_MODE_REG`: shared/Pocket default `1`; W9825 passes `0` to
     skip `ST_INIT_EMR`/`ST_INIT_EMR_WAIT` and go directly from MR wait to IDLE.
   - `INIT_REFRESH_COUNT`: shared/Pocket default `2`; W9825 passes `8` to issue
     8 `CMD_AUTOREF` cycles during init (keep `INIT_DELAY_US = 200`).
   - `INIT_DQM_HIGH`: drive `phy_dqm = 2'b11` (masked) during reset/200 µs init
     pause when enabled, then `2'b00` during normal accesses. Keep `phy_cke = 0`
     during the pause and raise it for init commands as the current FSM does; if
     the chip does not initialize, check this timing path in simulation and
     through the UART init-failure code rather than assuming scope access.
3. **Precharge after each 32-bit transaction**:
   - Implement the correctness fix in the shared module with
     `AUTO_PRECHARGE_LAST = 1` for both platforms: on `ST_READ_CMD_1` and
     `ST_WRITE_CMD_1` (the second/last halfword of the 32-bit word), construct
     `phy_a` with `A10 = 1`; keep `A10 = 0` on the first halfword.
   - Ensure the recovery waits are at least `tWR + tRP` after the last write
     command and `tRP` after the last read/precharge completion. Also ensure
     next ACT is not issued sooner than `tRC = ceil(T_RC_NS)` from the previous
     ACT (`tRAS = ceil(T_RAS_NS)` internally; W9825 `42/60 ns`). At 50 MHz
     (20 ns clock), the current `WRITE_RECOVERY_CYCLES`/`READ_RECOVERY_CYCLES`
     and pipeline are already very conservative, but add explicit
     `tRC`/`tRAS` parametrics or verify the state cycle count before trusting
     100+ MHz operation.
   - If `AUTO_PRECHARGE_LAST` is disabled for comparison/testing, expect failures
     when tests cross a row; that is a diagnostic, not a board failure.
4. **Chip select**: for P0 simply tie `sdram_csn = 1'b0` in the probe wrapper
   (the W9825 is the only device and the controller emits NOP when idle). Add a
   `phy_csn` output later if desired.
5. **Read latency knob**: expose `EXTRA_READ_LATENCY_CYCLES` as a top-level
   parameter (default 0) so P0 can try 0..4 without editing the controller.
6. **Clock/CS outputs are not added to the controller**: the probe wrapper
   generates `sdram_clk` and ties `sdram_csn`.

Extend the existing behavioral test harness/wrapper
(`rtl/common/wrappers/sdram_controller_test_wrapper.sv` and
`testbench/tests/sdram_controller_test.rs`) with a W9825 parameter wrapper
(`sdram_controller_w9825_test_wrapper`, e.g. `COL_WORD_BITS=8`,
`USE_EXTENDED_MODE_REG=0`, `INIT_REFRESH_COUNT=8`, `AUTO_PRECHARGE_LAST=1`) while
keeping the existing Pocket/default wrapper/tests passing. Make the chip model
geometry-aware so the new wrapper models W9825 row/column sizes, requires
PRECHARGE/auto-precharge after an active bank before another ACT to that bank,
enforces init-refresh count and no EMR write, and checks all boundary addresses.
This catches geometry/precharge mistakes in simulation before hardware while
also keeping the Pocket configuration covered.

### 6.3 P0 probe wrapper

Create `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe_top.sv`:

- **Ports:** `clk` (50 MHz, `M1`), `rst_n_btn` (`C4`), `usb_rx` (`K16`),
  `usb_tx` (`K15`), and the SDRAM ports from the table in section 1.2
  (`sdram_a[12:0]`, `sdram_dq[15:0]` inout, `sdram_ba[1:0]`,
  `sdram_dqm[1:0]`, `sdram_csn`, `sdram_cke`, `sdram_clk`, `sdram_wen`,
  `sdram_casn`, `sdram_rasn`). Do not add/require `led[*]` or `button[*]` ports
  for the probe; phase stepping and re-init are controlled over UART.
- **Reset:** reuse `ff_sync` + `debouncer` from the existing board top to
  synchronize/debounce `rst_n_btn`, producing active-high internal `rst`.
  Reset the probe FSM and controller with `rst`. Also provide a UART `X`
  command that asserts the same internal reset for ~1 ms so a remote host can
  reinitialize/retest without physical access to the board button.
- **Controller clocking (P0):**
  - `clk_ctrl = clk` (50 MHz, 20 ns period).
  - `sample_clk = clk` initially (or an alternate compile-time
    `SAMPLE_CLK_INVERTED` option using `~clk`).
  - `sdram_clk` must be a forwarded 50 MHz clock with a half-cycle offset
    relative to `clk_ctrl` so commands/data have setup/hold margin at the
    SDRAM. Use an ECP5 `ODDRX1F`:
    ```text
    ODDRX1F sdram_clk_oddr (
        .SCLK(clk),
        .RST(rst),
        .D0(1'b0),
        .D1(1'b1),
        .Q(sdram_clk)
    );
    ```
    This produces the inverted/half-cycle-shifted 50 MHz clock (swap `D0`/`D1`
    as a rebuild knob if UART smoke-test results indicate the opposite phase;
    LiteX uses the same `DDROutput` primitive for this pin). A simple
    `assign sdram_clk = ~clk` is a fallback for a quick test but is less clean
    for pad timing/placement.
- **Controller instantiation:**
  ```text
  sdram_controller #(
      .CONTROLLER_CLK_FREQ_HZ(50_000_000),
      .CAS_LATENCY(3),
      .EXTRA_READ_LATENCY_CYCLES(EXTRA_READ_LATENCY),
      // W9825 parameter set from section 6.2:
      .BANK_ADDR_BITS(2), .ROW_ADDR_BITS(13), .COL_WORD_BITS(8),
      .USE_EXTENDED_MODE_REG(1'b0), .INIT_REFRESH_COUNT(8),
      .INIT_DQM_HIGH(1'b1), .AUTO_PRECHARGE_LAST(1'b1),
      .T_RAS_NS(42), .T_RC_NS(60)
  ) dut (
      .controller_clk(clk_ctrl),
      .sample_clk(sample_clk),
      .rst(rst),
      .phy_cke(sdram_cke),
      .phy_cas(sdram_casn),
      .phy_ras(sdram_rasn),
      .phy_we(sdram_wen),
      .phy_ba(sdram_ba),
      .phy_a(sdram_a),
      .phy_dq(sdram_dq),
      .phy_dqm(sdram_dqm),
      .word_rd(word_rd), .word_wr(word_wr), .word_addr(word_addr),
      .word_data(word_data), .word_q(word_q), .word_busy(word_busy)
  );
  assign sdram_csn = 1'b0;
  ```
- **Test FSM request handshake:** replicate the controller word handshake
  used by `sdram_peripheral`:
  1. Wait until `word_busy == 0` (controller init complete and idle).
  2. Drive `word_addr`, `word_data` and assert `word_rd` or `word_wr` for one
     `clk_ctrl` cycle, then deassert it.
  3. Wait until `word_busy == 1` (request accepted/busy).
  4. Wait until `word_busy == 0` (operation complete); for reads latch `word_q`.
  5. Apply a timeout (e.g. `1000` controller cycles per op; `100_000` cycles for
     init at 50 MHz) and set a sticky failure flag on timeout.
- **UART TX/RX and status reporting:** instantiate existing
  `rtl/common/io/uart.sv` with `CLK_FREQ_HZ=50_000_000` and a probe parameter
  `BAUD_RATE` defaulting to `115200` (8N1). Connect full-duplex
  `tx_data/tx_valid/tx_ready`, `rx_data/rx_valid/rx_ready`, `rx_error`, and
  `rx_error_clr`; `tx_out = usb_tx`, `rx_in = usb_rx`. No test result may rely
  on LEDs, buttons, video or external test equipment.
  - **Wire format:** ASCII, commands and responses terminated by CRLF (`\r\n`).
    Test IDs are decimal, addresses/data are fixed 8 lowercase hex digits
    without `0x` prefix. Unknown/malformed commands reply `ERR CMD\r\n`;
    UART framing/overrun replies `ERR UART\r\n` and resets the command parser.
  - **Automatic boot report (no host command needed):** after reset release
    (and PLL lock in P1), emit:
    ```text
    PROBE P0 chipclk=180 sample=0 extra=0 cas=3
    INIT PASS
    SMOKE PASS
    READY
    ```
    On failure emit the corresponding error line, then `READY`:
    ```text
    PROBE P0 chipclk=180 sample=0 extra=0 cas=3
    INIT FAIL code=IF cycles=<8hex>
    SMOKE SKIP
    READY
    ```
    or
    ```text
    PROBE P0 chipclk=180 sample=0 extra=0 cas=3
    INIT PASS
    SMOKE FAIL id=<dec> addr=<8hex> got=<8hex> exp=<8hex>
    READY
    ```
    Connecting a serial terminal after programming must therefore immediately
    show whether init and the smoke test passed.
  - **Interactive command set** (all commands answered only over UART; the host
    can use any serial terminal or the Rust `sdram-probe` verifier binary
    described in section 6.6):
    | Command | Action | Response |
    |---|---|---|
    | `?` | Report current probe/controller state | `STATUS stage=<P0 or P1> chipclk=<deg> sample=<deg> extra=<d> cas=<d> init=<0/1> smoke=<0/1/2 not-run/pass/fail> lastfail=<dec or 0> phase=<hex>` |
    | `S` | Run smoke/boundary + walking-bit test (section 6.4 steps 2–3) | `TEST S START` then `TEST S PASS` or `TEST S FAIL id=... addr=... got=... exp=...` |
    | `R` | Run row sweep (section 6.4 step 4) | `TEST R START`, optional `TEST R PROGRESS bank=<d> row=<d>`, then `TEST R PASS`/`FAIL ...` |
    | `F` | Run refresh-persistence test (section 6.4 step 5) | `TEST F PASS` or `TEST F FAIL ...` |
    | `W <addr8hex> <data8hex>` | Write one controller word, read it back, verify | `W OK <addr8> <data8>` / `W FAIL <addr8> <got8> <exp8>` / `W TIMEOUT <addr8>` |
    | `D <addr8hex>` | Read one controller word and report value | `D <addr8> <data8>` / `D TIMEOUT <addr8>` / `D ERR RANGE` |
    | `X` | Soft reset probe + controller for ~1 ms, then repeat boot report | `RESET` followed by the boot/init/smoke lines above |
    | `P+` / `P-` | P1 only: step chip-clock phase one PLL phase step | `PHASE <hex phase_counter>` (P0 replies `ERR NOPLL`) |
    | `A <dec_steps>` | P1 only: automatically step phase across `steps` points, run smoke test at each, report window | `SWEEP <step_hex> PASS` or `FAIL`, plus `SWEEP DONE <pass_count_dec>` (P0 replies `ERR NOPLL`) |
    Commands are ignored while a test is running except parser reset after
    completion; `X` always brings the probe back to a fresh init/boot report.
    A host-side verifier only needs to read UART lines and check for the expected
    `INIT PASS`, `SMOKE PASS`, `TEST ... PASS`, and absence of any `FAIL`/`ERR`
    lines.
  - Existing testpoint pins `tp[0]=C7`, `tp[1]=C8` are not required for
    verification and should not be assumed accessible.

**Controller/PHY knobs readable through UART:** include the probe build
parameters (`PROBE_STAGE`, `CHIP_CLK_INVERT`, `SAMPLE_CLK_INVERTED`,
`EXTRA_READ_LATENCY_CYCLES`, `CAS_LATENCY`) in the `PROBE`/`?` status strings so
the exact bitstream configuration is recorded in the UART transcript. This makes
rebuilt-configuration comparisons unambiguous when only the serial transcript
is available.

### 6.4 P0 test sequence (exact addresses and patterns)

All addresses below are **controller word addresses** (width 23 bits for
W9825). Convert to CPU byte offsets as `byte_offset = word_addr * 4` when
testing through `sdram_peripheral` later. For W9825 the layout is:

```text
word_addr[22:21] = bank (0..3)
word_addr[20:8]  = row  (0..8191)
word_addr[7:0]   = 32-bit word column (0..255)
byte_offset      = word_addr * 4  (0 .. 0x01FF_FFFC, 32 MiB)
```

Required tests, in order:

1. **Init wait:** reset release → wait for `word_busy` to fall. Timeout → fail
   with code `IF`. This exercises 200 µs pause, 8 auto-refreshes, mode register,
   no EMR, CKE/clock.
2. **Smoke/boundary table:** write a unique value to each address, read all
   back, then write/read a second time (to catch open-row/precharge issues).
   Use lookup table of addresses:
   | Word address | Byte offset | What it covers |
   |---|---|---|
   | `0x000000` | `0x000000` | bank 0, row 0, col 0 |
   | `0x0000FF` | `0x0003FC` | bank 0, row 0, last word col |
   | `0x000100` | `0x000400` | bank 0, row 1, col 0 (row boundary) |
   | `0x00FFFF` | `0x03FFFC` | bank 0, row 255, last col |
   | `0x010000` | `0x040000` | bank 0, row 256, col 0 |
   | `0x1FFFFF` | `0x7FFFFC` | bank 0, row 8191, last col |
   | `0x200000` | `0x800000` | bank 1, row 0, col 0 (bank boundary) |
   | `0x400000` | `0x1000000` | bank 2, row 0, col 0 |
   | `0x600000` | `0x1800000` | bank 3, row 0, col 0 |
   | `0x7FFFFF` | `0x1FFFFFC` | bank 3, row 8191, last col (top of 32 MiB) |
   Pattern: `value = addr ^ 32'hA5A5_5A5A` (XOR with address makes address
   aliasing obvious).
3. **Walking bits at one address** (e.g. `0x000020`): write/read patterns
   `0x0000_0001 << n` and `~(1 << n)` for `n = 0..31`; checks all 32 DQ bits
   including halfword order.
4. **Row sweep:** for each bank `0..3`, for each row `0..8191`, write/read one
   word at column 0 (or alternating col 0/255) with a row/bank/address-derived
   pattern. Also check all row boundary addresses where a carry out of the
   8-bit column occurs (`col 255 -> next row col 0`). This exercises every
   precharge/row-activate path and all 13 row address pins.
5. **Refresh persistence:** write and read back a few addresses, wait ≥ 10 ms
   (500,000 cycles at 50 MHz) while exercising idle/other accesses, then read
   back and comparison. Controller should issue periodic refreshes and preserve
   data.
6. **Optional reduced full memory march:** write/read a pseudo-random sequence
   across a subset of rows/columns in each bank (or all 8M words if time
   permits) to catch coupling/address issues; at 50 MHz each word operation is
   hundreds of ns, so a full 32 MiB sweep takes seconds, not minutes.

At the end: all tests pass means the UART transcript contains the expected
`INIT PASS`/`SMOKE PASS` (and `TEST S/R/F PASS` for requested tests) with no
`FAIL`/`ERR` lines; on failure the first failing `id/addr/got/exp` (or timeout
code) is delivered over UART and stored for `?` status.

### 6.5 P0 constraints

Create `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe.lpf` (or extend the
target LPF) with only the pins needed by the probe:
- `clk` M1, `rst_n_btn` C4, `usb_rx` K16, `usb_tx` K15 (all LVCMOS33; reset
  pull-up and UART pullups as in existing LPF). No `led[*]` or `button[*]`
  constraints are needed for the probe.
- All SDRAM `LOCATE COMP` + `IOBUF` lines exactly as in section 1.2
  (`IO_TYPE=LVCMOS33 PULLMODE=NONE DRIVE=4`; `sdram_dq[*]` bidirectional).
- Keep `SYSCONFIG CONFIG_IOVOLTAGE=3.3 ...` and `BLOCK RESETPATHS; BLOCK
  ASYNCPATHS;`.

For P0 timing (`ecp5_icepi_zero_sdram_probe.sdc`), start with a 50 MHz clock and
loose SDRAM I/O constraints:

```text
create_clock -name clk_50mhz -period 20.000 [get_ports clk]
set_false_path -from [get_ports {rst_n_btn usb_rx}]
set_false_path -to [get_ports {usb_tx}]
# Loose board envelope at 20 ns; enough for 50 MHz functional bring-up.
set_output_delay -clock clk_50mhz -max 5.0 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_output_delay -clock clk_50mhz -min 0.0 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_input_delay -clock clk_50mhz -max 15.0 [get_ports {sdram_dq[*]}]
set_input_delay -clock clk_50mhz -min 0.0 [get_ports {sdram_dq[*]}]
```

If `nextpnr` cannot relate the `ODDRX1F`-generated `sdram_clk` cleanly, add a
generated clock definition for `sdram_clk` or mark only the clock-output port
false-path for the first functional build; revisit real external timing in P1.
The 20 ns period and W9825's 15 ns tRCD/tRP and 42 ns tRAS are generous; if the
functional test fails while internal timing passes, focus on clock phase and
pin/board issues, not speed closure.

### 6.6 P0 build and run

Add `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe_top.sv` to the
source list. A standalone build can be done without touching the main target
Makefile:

```bash
cd rtl/fpga
mkdir -p build/sdram_probe
yosys -p 'read_verilog -sv \
  ../common/memory/sdram_controller.sv \
  ../common/io/uart.sv \
  ../common/primitives/debouncer.sv \
  ../common/primitives/ff_sync.sv \
  ../common/primitives/phase_accumulator.sv \
  ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe_top.sv; \
  synth_ecp5 -top ecp5_icepi_zero_sdram_probe_top \
    -json build/sdram_probe/probe.json'

nextpnr-ecp5 --25k --package CABGA256 \
  --json build/sdram_probe/probe.json \
  --lpf ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe.lpf \
  --textcfg build/sdram_probe/probe.config --freq 50

ecppack build/sdram_probe/probe.config build/sdram_probe/probe.bit
sudo openFPGALoader -b icepi-zero -m build/sdram_probe/probe.bit
```

Open the board's USB serial port at 115200 8N1 after programming (Linux
usually `/dev/ttyUSB*`). For P0 no PLL is involved, so there is nothing to lock
or configure. The probe immediately prints the auto-run boot report
(`PROBE P0`, `INIT PASS/FAIL`, `SMOKE PASS/FAIL`, `READY`). Run additional tests
by sending `S`, `R`, `F`, `W ...`, `D ...`, `?`, or `X` over UART.

Implement the host-side verifier as Rust in the existing workspace rather than
introducing a scripting language:

- Add `fpga-host/src/bin/sdram_probe.rs` with a `[[bin]] name = "sdram-probe"`
  entry in `fpga-host/Cargo.toml`. Add `serialport = "4.6"` to the `fpga-host`
  dependencies (the same crate/version already used by `device-runtime`), and
  reuse the existing `clap` derive for CLI arguments.
- CLI: `--port <path>` (e.g. `/dev/ttyUSB0`), `--baud <rate>` default `115200`,
  `--auto` (wait for the boot report and require `PROBE`, `INIT PASS`,
  `SMOKE PASS`, and `READY`), optional `--cmd <ascii-command>` (send a command
  such as `S`, `R`, `F`, `A 64`, `W 00010000 A5A55A5A`, or `?` and wait for its
  terminal response), `--timeout-ms <ms>`, and optional `--log <path>` to tee
  the full UART transcript.
- The binary reads UART lines into a line buffer, echoes every received line to
  stdout/log, sends commands terminated with `\r\n`, matches the protocol
  responses from section 6.3 (`INIT PASS`, `SMOKE PASS`, `TEST <id> PASS`,
  `W OK`, `SWEEP DONE`, etc.), and returns a non-zero exit code if any
  `FAIL`/`ERR` line or timeout occurs. For `A <steps>`, print each
  `SWEEP <step> PASS/FAIL` line and fail if `SWEEP DONE` reports zero passing
  steps. Keep the line classification/response matching in small pure Rust
  functions with unit tests using synthetic UART lines so they run under
  `cargo test` without hardware.

Build and run the Rust verifier from the workspace root:

```bash
cargo build --release -p fpga-host --bin sdram-probe
cargo run --release -p fpga-host --bin sdram-probe -- \
  --port /dev/ttyUSB0 --baud 115200 --auto --log sdram-p0-boot.log
cargo run --release -p fpga-host --bin sdram-probe -- \
  --port /dev/ttyUSB0 --baud 115200 --cmd R --timeout-ms 30000 \
  --log sdram-p0-row.log
```

A failed/partial run is diagnosed from the UART transcript and `?`/`W`/`D`
readbacks; do not plan to inspect LEDs or attach a scope. Rebuild/retry knobs
from section 6.7 are selected by changing compile-time parameters, reprogramming
over USB UART/JTAG, and capturing the new UART report (which includes the knob
values) with `sdram-probe`. Follow the repository Rust checks for the new
binary: `cargo fmt`, `cargo clippy --fix --allow-dirty`,
`cargo clippy -- -D warnings`, and `cargo test`.

### 6.7 P0 failure matrix and quick knobs

Expose these probe-top parameters to investigate without redesign:

- `EXTRA_READ_LATENCY_CYCLES`: try `0, 1, 2, 3, 4`. Wrong value usually gives
  repeated/off-by-one halfword reads or stale data. This knob only adds delay;
  it cannot reduce base capture latency.
- `CAS_LATENCY`: try `3` first; `2` is also valid for the W9825-6 at
  50/100/133 MHz and shortens the base read pipeline by one cycle, which can
  distinguish a read-capture-alignment issue from a board/data issue.
- `SAMPLE_CLK_INVERTED`: try sampling with `clk` versus `~clk`.
- `ODDR_D0`/`ODDR_D1`: swap to invert forwarded clock phase (0° vs 180°).
- `CHIP_CLK_HALF_DELAY`: prove the SDRAM clock is toggling at 50 MHz via
  simulation/bitstream inspection or UART init/smoke behavior; do not assume
  scope access. If `ODDRX1F` configuration was not producing a clock, init will
  fail consistently.
- If the smoke test shows consistent halfword swapping/repetition, temporarily
  expose the controller's `BASE_READ_CAPTURE_STAGES`/read-completion depth as a
  probe parameter to locate the correct sampling phase before fixing the final
  controller configuration.

Typical symptoms and likely causes:

| Symptom in UART transcript | Check |
|---|---|
| `INIT FAIL code=IF` or no boot output | Is UART baud/pins correct? Is `sdram_clk` toggling? Is `sdram_csn` low? Is reset released/debounced? Did init skip EMR and issue 8 refreshes? DQM high during pause; check CKE/commands only via simulation or reconstruct from controller state (no scope assumed). |
| Every read returns `0`/`0xFFFF` or bus contention | Check DQM polarity, `phy_dq` tristate, `sdram_csn` tie, CS/WE/CAS/RAS pin constraints, and whether `sdram_clk` phase puts commands near the sampling edge. |
| Data is correct at one address but wrong after another access to same bank | Likely missing precharge/`A10` or `tRAS/tRC`; verify `AUTO_PRECHARGE_LAST` and recovery waits. |
| Fails at addresses that differ by `0x400` bytes (`0x100` words) or row transitions | Geometry/address mapping issue—`word_addr[8]` being dropped/aliased or wrong row/bank formula. Use UART `W`/`D` to probe individual addresses and report got/expected. |
| Only upper/lower 16 bits wrong or swapped | Halfword order/DQ byte lane/DQM mapping or `word_q` packing; verify first/second halfword data and `read_high_pending`. |
| Works at some addresses then times out (`W TIMEOUT`/`D TIMEOUT`/test fail code) | Refresh counter/init timing or state machine hang; check `word_busy` and FSM state via UART `?` status/timeout code. |
| Reads missed or first read after write wrong | Try `EXTRA_READ_LATENCY_CYCLES`, `CAS_LATENCY=2`, sample clock polarity, and forwarded clock phase; verify off-chip `tAC/tOH` margin (5 ns/3 ns at CL3) against controller sampling edge. |
| Pin errors/contention on only some DQ bits | Verify all 16 DQ LPF lines and board revision net naming (`sdram_dq` v1.2+ vs `sdram_d` v1.0/1.1). |

Because there is no LED/button/video/scope or UART-capable upstream memtest
link available for verification, every retry must produce a new UART boot report
containing the new compile-time knob values plus `INIT`/`SMOKE` results. Keep
the exact transcript from each attempt; that is the only evidence used to
converge on a working configuration.

### 6.8 P1 — optional 100 MHz PLL probe

Once P0 passes, add `rtl/fpga/ecp5_icepi_zero/ecp5_pll.sv` (vendor/adapt the
upstream `gateware/sdram/memtest/ecp5pll.sv`, BSD-licensed; retain attribution)
and create a P1 variant of the probe top:

- PLL input `in_hz = 50_000_000`.
- `out0_hz = 100_000_000`, `out0_deg = 0` → `controller_clk` (and
  `sample_clk` can be another PLL output).
- `out1_hz = 100_000_000`, `out1_deg = CHIP_PHASE_DEG` → phase-shifted SDRAM
  chip clock. Drive `sdram_clk` through an `ODDRX1F` (preferred, matching
  LiteX/Pocket practice) or directly from the PLL output as upstream memtest
  does.
- `out2_hz = 100_000_000`, `out2_deg = SAMPLE_PHASE_DEG` → `sample_clk`.
- `CONTROLLER_CLK_FREQ_HZ = 100_000_000`, `CAS_LATENCY = 3`.
- Use PLL lock to hold controller/probe reset until locked.

Starting phase guesses: Pocket-compatible `CHIP_PHASE_DEG = 90`,
`SAMPLE_PHASE_DEG = 270`. Upstream memtest has a note that at its 100 MHz setup
phases `0–45°` and `150–359°` worked while `90°` failed, so treat phases as
board/routing-specific and sweep. Expose `CHIP_PHASE_DEG` and `SAMPLE_PHASE_DEG`
as compile-time parameters first; then add UART-driven dynamic phase control:

- Instantiate `ecp5pll` with `dynamic_en = 1`, `phasesel = 2'd1` (upstream
  memtest selects `out1`), and implement a small UART-command-driven phase-step
  generator driving `PHASEDIR`/`PHASESTEP`/`PHASELOADREG` (do not depend on
  `btn_ecp5pll_phase.v`/physical buttons).
- Wire the probe UART commands `P+`/`P-` to step `out1` phase and report
  `PHASE <hex step_count>` over UART. The `A <dec_steps>` command automatically
  walks the phase counter, runs the smoke/boundary test after each step, and
  prints `SWEEP <step_hex> PASS|FAIL` plus `SWEEP DONE <pass_count_dec>` over
  UART. This identifies the valid phase window and center before hard-coding a
  phase, without requiring LEDs/buttons/scope.
- Keep `EXTRA_READ_LATENCY_CYCLES` available and sweep it jointly with
  `SAMPLE_PHASE_DEG`; if only one phase works at the edge, try adjacent sample
  phases/latency to center the capture point. Record all knob values in the
  `PROBE P1` boot line and `?` status output so the UART log identifies which
  configuration produced each result.
- Confirm actual PLL frequencies and phases from the `nextpnr`/Yosys log; do not
  assume requested degrees exactly equal realized phase.

If 100 MHz closure or phase tuning is troublesome, **do not block functional
integration**: proceed to P2 at 50 MHz, then revisit P1 with the same probe
infrastructure.

### 6.9 P2 — CPU/host integration smoke test

After P0 (or P1) works, wire the real target as described in section 4:

1. Connect the parameterized shared `sdram_controller` (W9825 parameter set) to
   `fpga_common_top` with `.ENABLE_SDRAM(1'b1)`, `.SDRAM_BASE_ADDR(32'h1000_0000)`,
   and `.SDRAM_ADDR_SIZE(...)` (32 MiB for this board; reconcile
   `riscv_shared`/docs or document aliasing). No new controller source file is
   needed in `rtl/fpga/Makefile` because `sdram_controller.sv` is already
   included; only the board top instantiation parameters change.
2. First integration pass can use `sys_clk = 50 MHz` for both CPU and SDRAM
   (`sdram_clk = clk`) to eliminate PLL-dependent issues; `sdram_peripheral`
   still works through `bus_cdc_bridge` with same-frequency clocks. Move to P1
   PLL clock for `sdram_clk` after the CPU path passes.
3. Add SDRAM pins to `ecp5_icepi_zero.lpf` and build the normal target.
4. Add `rust-test-program/src/test_sdram.rs` (and `[[bin]] name = "test_sdram"`
   in `rust-test-program/Cargo.toml`) linked to SRAM (`memory.x` already puts
   text/data/stack in SRAM at `0x7000_0000`), so the CPU executes from SRAM and
   only accesses SDRAM through volatile loads/stores. Test:
   - CPU base/word/halfword/byte accesses using `riscv_shared::bus::SDRAM_BASE`
     and `read_volatile`/`write_volatile` (byte/halfword path exercises
     `sdram_peripheral` read-modify-write);
   - the same boundary byte offsets from section 6.4 (`0x000400`, `0x7FFFFC`,
     `0x800000`, `0x1FFFFFC` etc.);
   - walking-bit and row-sweep patterns, signaling success/panic through the
     existing `common::write_tohost` mechanism used by other test programs.
5. Build the ELF:
   ```bash
   cd rust-test-program
   cargo build --release --target riscv32imafc-unknown-none-elf --bin test_sdram
   ```
   Load/boot it with the existing `fpga-host` flow (`loadelf`, then boot from
   ELF entry/SRAM), and verify the expected tohost success/panic result through
   the UART-based `fpga-host` session/response (not via LEDs).
6. Full PR validation remains: Rust fmt/clippy, Verilator tests including the
   updated controller model, `make TARGET=ecp5_icepi_zero` timing closure, and
   `fpga_timing_check.py` passing for both 50 MHz CPU and SDRAM clock domains.

## 7. Open Questions / Risks

- **Controller strategy (decided):** one parameterized shared
  `sdram_controller` supports both Pocket and iCE Pi Zero. Validate the shared
  correctness fixes (geometry/precharge/init) on iCE Pi Zero first, then
  validate the Pocket parameter configuration in simulation and on Pocket
  hardware if available. Do not fork unless an incompatible behavior proves
  impossible to parameterize cleanly.
- **System clock:** keep the CPU/system domain at 50 MHz; a whole-design 100 MHz
  target still needs a PLL and currently exceeds the ECP5 CPU Fmax (~65 MHz).
  The optional 100 MHz PLL applies only to the SDRAM clock domain.
- **Read capture phase:** the ECP5 PLL phase granularity, `ODDRX1F` placement,
  and board routing affect DQ setup/hold; plan for calibration/tuning rather than
  assuming Pocket's `+90/−90` phases transfer unchanged.
- **Global memory-map contract:** deciding whether SDRAM is a 32 MiB board
  capability or the shared 64 MiB peripheral contract must be resolved before
  updating `riscv_shared`, docs and tests.

## 8. Sources

- Upstream iCE Pi Zero board repository (schematic, v1.0–v1.4 LPF, gateware
  memtest and SDRAM examples): <https://github.com/cheyao/icepi-zero>
- Winbond W9825G6KH datasheet (Rev. A05):
  <https://www.mouser.com/datasheet/2/949/w9825g6kh_a04-1489735.pdf>
- LiteX-Boards iCE Pi Zero platform/target:
  <https://github.com/litex-hub/litex-boards/blob/master/litex_boards/platforms/icepi_zero.py>
  and
  <https://github.com/litex-hub/litex-boards/blob/master/litex_boards/targets/icepi_zero.py>
- LiteDRAM SDRAM module definitions:
  <https://github.com/enjoy-digital/litedram/blob/master/litedram/modules.py>
- `m1nl/icepi-zero-c64` `tiny_sdram.sv`:
  <https://github.com/m1nl/icepi-zero-c64/blob/main/gateware/tiny_sdram.sv>
