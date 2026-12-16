# iCE Pi Zero SDRAM P0 Read-Capture Root Cause

**Research Document**  
**Context:** Root-cause analysis of the iCE Pi Zero SDRAM P0 probe failures found during real-hardware bring-up  
**Date:** 2026-12-16

## Executive Summary

The iCE Pi Zero SDRAM P0 probe initialized the W9825 SDRAM correctly and completed controller handshakes, but every 32-bit read returned the lower halfword duplicated:

- expected `0xA5A5_5A5A`, got `0x5A5A_5A5A`
- expected `0x1234_5678`, got `0x5678_5678`
- expected `0xDEAD_BEEF`, got `0xBEEF_BEEF`

This was not a board, pin, write-path, or clock-polarity failure. The controller's read-capture pipeline was two controller cycles too long for the real hardware capture path. The existing auto depth was `CAS_LATENCY + 4`, while the hardware probe required `CAS_LATENCY + 2` (`5` stages for `CAS_LATENCY=3`).

The old depth was masked by the behavioral SDRAM test wrapper, whose model latency formula and clock-tick ordering were tuned to the old controller pipeline. The fix was to:

1. change the controller's automatic read-capture depth to `CAS_LATENCY + 2`,
2. update the behavioral SDRAM test wrapper to present read data at the correspondingly earlier slot,
3. expose `BASE_READ_CAPTURE_STAGES` as an override parameter so future clocking/phase tuning does not require editing the controller.

With the fix, the P0 probe passes all hardware tests at 50 MHz.

## Scope

Files changed:

- `rtl/common/memory/sdram_controller.sv`
- `rtl/common/wrappers/sdram_controller_test_wrapper.sv`
- `rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe_top.sv`

Hardware and build context:

- iCE Pi Zero / ECP5-25F-CABGA256
- W9825G6KH SDRAM, W9825 parameter set (`COL_WORD_BITS=8`, 8 init refreshes, no EMR)
- 50 MHz controller clock directly from the board oscillator
- forwarded SDRAM clock from `ODDRX1F` (`chipclk=180`)
- `sample_clk` equal to `clk` (`sample=0`)
- `CAS_LATENCY=3`, `EXTRA_READ_LATENCY_CYCLES=0`
- P0 probe programmed through the FT231X JTAG/UART bridge

## Observed Hardware Behavior

Initial hardware output from the default probe build:

```text
RESET
PROBE P0 chipclk=180 sample=0 extra=0 cas=3
INIT PASS
SMOKE FAIL id=11 addr=00000000 got=5a5a5a5a exp=a5a55a5a
READY
```

Direct UART `W`/`D` checks confirmed deterministic lower-halfword duplication:

```text
W FAIL 00000020 56785678 12345678
D 00000020 56785678
W FAIL 00000021 beefbeef deadbeef
D 00000021 beefbeef
```

`INIT PASS` and successful standalone writes/reads to distinct addresses ruled out:

- SDRAM clock stopping or reset/init failure,
- basic command pin or DQM failure,
- address/geometry aliasing between words (word `0x20` and word `0x21` retained distinct values),
- a uniform DQ bit failure (different values were stored and returned consistently).

The repeated value was always the lower halfword of the written 32-bit word, which pointed at halfword read capture alignment rather than the data bus itself.

## Root Cause: Read-Capture Pipeline Was Two Cycles Too Long

The controller issues two halfword `READ` commands for one 32-bit word:

- `ST_READ_CMD_0`: column halfword 0, expected in `word_data[31:16]`
- `ST_READ_CMD_1`: next column halfword, expected in `word_data[15:0]`

Three pipeline marker bits (`valid`, `low`, `last`) travel through the `READ_COMPLETION_STAGES` shift pipeline. When the first marker reaches the consume stage, the captured halfword is stored in `read_high_pending`. When the last marker reaches the consume stage one cycle later, the word is assembled as `{read_high_pending, phy_dq_sync}`.

The DQ path itself adds stages:

1. SDRAM launches read data relative to its forwarded clock.
2. `phy_dq_captured` registers `phy_dq` on `sample_clk`.
3. `phy_dq_sync` registers `phy_dq_captured` on `controller_clk`.
4. The FSM consume point compares the marker pipeline output against `phy_dq_sync`.

The original `BASE_READ_CAPTURE_STAGES = max_u(2, CAS_LATENCY + 4)` therefore placed the two marker consume points two full controller cycles later than the actual hardware data eye. With a 3-cycle CAS and two back-to-back halfword reads, the first consume point landed on the second halfword instead of the first. The later consume point also still observed the second halfword (the bus remains near its last driven value after the read burst ends), producing `{low, low}`.

The capture window is only one controller cycle wide because the two halfword `READ` commands are issued on consecutive cycles. Shifting the capture by one full cycle in either direction breaks the other halfword:

| `BASE_READ_CAPTURE_STAGES` (`CAS=3`) | Observed result | Meaning |
|---|---|---|
| `2` or `4` | `0xA5A5_A5A5` (high halfword duplicated) | Capture too early |
| `5` (`CAS+2`) | `0x5A5A_A5A5` at addr 0, full `SMOKE PASS` | Correct alignment |
| `6` or `7` (`CAS+4`) | `0x5A5A_5A5A` (low halfword duplicated) | Capture too late |

The same relationship was confirmed with `CAS_LATENCY=2`: `BASE_READ_CAPTURE_STAGES=4` (`CAS+2`) passed the smoke test, while the old auto value `CAS+4=6` failed.

### Why the Other P0 Knobs Did Not Fix It

The P0 failure matrix suggested trying `EXTRA_READ_LATENCY_CYCLES`, `CAS_LATENCY`, `SAMPLE_CLK_INVERTED`, and `CHIP_CLK_INVERT`. Hardware experiments showed why none of those fixed the duplicated-halfword failure:

- **`EXTRA_READ_LATENCY_CYCLES`** only increases the read-completion pipeline depth. Starting from an already-late capture point, adding cycles moves further past the correct data eye.
- **Changing `CAS_LATENCY` alone** changes both the SDRAM mode-register read latency (`CL`) and the controller capture depth (`CAS+4`). Those two shifts cancel in relative alignment, so `CAS=2` with the old formula still produced `0x5A5A_5A5A`.
- **`SAMPLE_CLK_INVERTED` and `CHIP_CLK_INVERT`** shift the capture/data relationship by half a controller cycle. The halfword commands and capture markers are one full controller cycle apart, so half-cycle shifts did not move the capture from the wrong halfword cycle to the correct one. The remaining failure still showed lower-halfword duplication.

The fix therefore had to change the integer read-capture stage count independently of the SDRAM CAS latency.

## Root Cause: Behavioral Model Masked the Alignment Bug

The existing test wrapper modeled read timing with:

```text
read_pipeline_slot = CAS_LATENCY + EXTRA_READ_LATENCY_CYCLES + 1
```

Together with the old controller depth `CAS_LATENCY + 4`, this passed all simulation tests. The Rust testbench `tick!` order also drives clocks in this sequence:

1. `sample_clk` rising edge,
2. `controller_clk` rising edge,
3. `chip_clk` rising edge.

That ordering lets `phy_dq_sync` consume a `phy_dq_captured` value within the same test tick more aggressively than the real FPGA, where `sample_clk` and `controller_clk` are the same physical clock edge. The simulator therefore expected one more cycle of read-capture depth than the hardware actually needed. Because the model was tuned to the buggy depth, the P0 probe implementation passed simulation while failing on the real board.

After reducing the controller's automatic base depth by two stages to `CAS_LATENCY + 2`, the wrapper model was changed to:

```text
read_pipeline_slot = CAS_LATENCY + EXTRA_READ_LATENCY_CYCLES - 1
```

This makes the behavioral SDRAM model present read data at the earlier pipeline slot matching the corrected controller timing. All existing SDRAM controller tests, including CAS latency timing, extra read latency, W9825 geometry, precharge boundaries, walking bits, Pocket geometry, and the missing-precharge diagnostic, continue to pass.

## Implementation Details

### Controller

`rtl/common/memory/sdram_controller.sv` now has:

- `BASE_READ_CAPTURE_STAGES` parameter, default `0` meaning automatic selection.
- Automatic selection `max_u(2, CAS_LATENCY + 2)`.
- Effective read completion depth `max_u(2, effective_base + EXTRA_READ_LATENCY_CYCLES)`.

The override parameter is useful for future P1/P2 bring-up where PLL phase shifts or different sample-clock wiring may change the required capture alignment. A value of `0` preserves the validated automatic behavior.

### Test Wrapper

`rtl/common/wrappers/sdram_controller_test_wrapper.sv` now schedules modeled read data at `CAS_LATENCY + EXTRA_READ_LATENCY_CYCLES - 1`, matching the corrected base capture depth and the controller's sampled-DQ crossing.

### P0 Probe

`rtl/fpga/ecp5_icepi_zero/ecp5_icepi_zero_sdram_probe_top.sv` exposes `BASE_READ_CAPTURE_STAGES` as a top-level parameter and passes it through to the controller. Its default of `0` selects the validated automatic hardware depth.

## Hardware Validation Result

Final P0 probe build with default parameters:

```text
PROBE P0 chipclk=180 sample=0 extra=0 cas=3
INIT PASS
SMOKE PASS
READY
```

Additional UART test transcript lines:

```text
STATUS stage=P0 chipclk=180 sample=0 extra=0 cas=3 init=1 smoke=1 lastfail=0 phase=00000000
TEST S START
TEST S PASS
TEST F PASS
TEST R START
TEST R PASS
W OK 00000020 12345678
D 00000020 12345678
W OK 007fffff a5a55a5a
D 007fffff a5a55a5a
```

This covers:

- W9825 initialization without EMR, with 8 refreshes and DQM behavior,
- all smoke boundary addresses and two-pass write/read,
- walking-bit patterns,
- all banks and all 8192 rows in the row sweep,
- refresh persistence over the 10 ms wait,
- single-word write/read at a mid-range address and the top of the 32 MiB range.

Validation also passed:

- `cargo test` (all workspace tests)
- Verilator SystemVerilog lint over `rtl/common`
- default ECP5 synthesis and timing closure (`89.81 MHz` achieved vs `50 MHz` target)

## Revisit Notes for P1/P2

- P1 will move the SDRAM controller to a 100 MHz PLL domain with phase-shifted chip/sample clocks. The required integer capture depth may change when clock phases and PLL outputs change; use the `BASE_READ_CAPTURE_STAGES` override or re-sweep `EXTRA_READ_LATENCY_CYCLES` with the UART smoke test.
- P2 CPU/host integration must keep the same hardware-validated capture alignment. If the integration uses a different `sample_clk` relationship than the P0 probe (`sample_clk = clk`), re-run the P0-style smoke/row tests before trusting the bus path.
- If the controller read pipeline formula changes again, update the behavioral test wrapper's `read_pipeline_slot` in the same commit so simulation continues to model the real sampled-DQ crossing rather than masking the change.
- Do not assume the simulation `tick!` ordering matches real FPGA same-edge clocking. When adding hardware-facing controller timing changes, validate at least smoke plus row-boundary behavior on real hardware.
