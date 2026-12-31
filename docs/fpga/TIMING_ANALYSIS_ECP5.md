# ECP5-25F Critical Path & Timing Analysis

- **Date:** 2026-12-30
- **Target Device:** Lattice ECP5-25F-CABGA256 (iCE Pi Zero)
- **Synthesis Tools:** Yosys, nextpnr-ecp5, ecppack
- **Design Configuration:** RV32IMAC + Zicsr CPU, shared PLL-derived 100 MHz `sys_clk` domain with SDRAM and GFX2D framebuffer peripheral

---

## Acceptance Criteria

The iCE Pi Zero timing floor is enforced by the default `make` flow through
`rtl/fpga/fpga_timing_check.py`:

- The shared **100 MHz `sys_clk`** domain must reach at least **100.00 MHz** after final routing.
- The routed critical path must leave at least **1.00 ns of setup slack** at the 10 ns
  (100 MHz) target period.
- At a 10 ns period, 1.00 ns of slack requires an equivalent Fmax of at least
  **111.11 MHz** (critical path delay <= 9.00 ns).

The `clk` board oscillator domain is separately constrained at 50 MHz. A timing
check fails the build if any clock reports `FAIL` or if the routed slack falls
below the required floor.

---

## Executive Summary

The current routed iCE Pi Zero build meets the 100 MHz target with:

- **Achieved `sys_clk` Fmax:** **112.41 MHz** (critical path **8.90 ns**)
- **Setup slack at 100 MHz:** **+1.10 ns** (floor: >= 1.00 ns)
- **Board oscillator `clk`:** **239.98 MHz** at the 50 MHz constraint
- **Timing status:** **PASS**

As with previous ECP5 builds, the post-placement estimate is lower than the final
routed result (`78.91 MHz FAIL` during placement vs. `112.41 MHz PASS` after
routing), so the final routed section of `nextpnr.log` or the routed timing report
is the signoff source of truth.

### Key Metrics

| Metric | Value | Requirement | Status |
|--------|-------|-------------|--------|
| **`sys_clk` Fmax** | **112.41 MHz** | >= 100.00 MHz | **PASS** |
| **`sys_clk` critical path** | **8.90 ns** | <= 10.00 ns | **PASS** |
| **`sys_clk` setup slack** | **+1.10 ns** | >= 1.00 ns | **PASS** |
| **`clk` (50 MHz input) Fmax** | 239.98 MHz | >= 50.00 MHz | PASS |

### Resource Utilization (Post-Route)

| Resource | Used | Available | Utilization |
|----------|------|-----------|-------------|
| **TRELLIS_COMB** | 9,095 | 24,288 | **37%** |
| **TRELLIS_FF** | 6,495 | 24,288 | **26%** |
| **DP16KD** | 40 | 56 | **71%** |
| **MULT18X18D** | 0 | 28 | **0%** |
| **TRELLIS_IO** | 48 | 197 | **24%** |
| **EHXPLLL** | 1 | 2 | **50%** |

Block RAM is the most utilized resource at 71%, driven by the GFX2D font
replication and character-map memories. Logic and register utilization remain
comfortable.

---

## Critical Path (`sys_clk`)

- **Clock domain:** `$glbnet$sys_clk`
- **Total delay:** **8.90 ns** (2.62 ns logic + 6.28 ns routing)
- **Achieved Fmax:** **112.41 MHz**
- **RTL modules involved:** `video_line_buffer.sv`, `ff_sync.sv`, `gfx2d_core.sv`

The worst routed path starts at the GFX2D line-buffer release toggle synchronizer
and propagates into the renderer state enable and response counter logic:

```text
gfx2d u_video_line_buffer.u_release_sync.sync_regs[1]
  -> release_toggle_sync_wr[0]
  -> u_gfx2d_core.send_active enable logic
  -> u_gfx2d_core.resp_x_counter[4] synchronous reset
```

The path is dominated by routing (6.28 ns of 8.90 ns). Its remaining slack is
1.10 ns, leaving 0.10 ns above the 1.00 ns acceptance floor.

---

## Cross-Domain Timing

The routed report shows the following worst cross-domain delays:

| Path Type | Max Delay |
|-----------|-----------|
| **`<async>` -> `clk` (50 MHz)** | 1.06 ns |
| **`<async>` -> `sys_clk`** | 1.04 ns |
| **`<async>` -> `sdram_sample_clk`** | 2.03 ns |
| **`clk` -> `sys_clk`** | 4.15 ns |
| **`sdram_sample_clk` -> `sys_clk`** | 1.90 ns |
| **`sys_clk` -> `<async>`** | 3.78 ns |
| **`sys_clk` -> forwarded `sdram_clk`** | 1.18 ns |

These paths are covered by the existing CDC structures and remain well within
the 10 ns system-clock period.

---

## Data Sources and Reproduction

The numbers above come from the generated iCE Pi Zero build artifacts:

- `rtl/fpga/build/ecp5_icepi_zero/riscv_fpga_timing.rpt` (when `nextpnr-ecp5 --report` is available)
- `rtl/fpga/build/ecp5_icepi_zero/nextpnr.log` (final routed timing section)
- `rtl/fpga/build/ecp5_icepi_zero/yosys.log`

Reproduce the timing check and normalized statistics from `rtl/fpga/`:

```bash
make TARGET=ecp5_icepi_zero
python3 fpga_timing_check.py --target ecp5_icepi_zero
make TARGET=ecp5_icepi_zero stats STATS_FORMAT=text
```

For endpoint-level slack analysis against the 10 ns period and 1.0 ns floor:

```bash
python3 fpga_sdf_top_paths.py \
  --sdf build/ecp5_icepi_zero/riscv_fpga.sdf \
  --clock-pattern sys_clk \
  --period-ns 10.0 \
  --slack-less-than 1.0
```

The SDF script reports every endpoint pin with less than 1.0 ns of slack and
counts endpoints below the configured thresholds.

---

## Recommendations

1. Treat the **100 MHz + 1.0 ns slack** floor as a gating requirement for all
   iCE Pi Zero changes; `make` now enforces it automatically.
2. If the margin tightens, inspect the GFX2D line-buffer release synchronizer and
   `send_active`/`resp_x_counter` control path first, since it is the routed
   bottleneck on this branch.
3. Use `fpga_sdf_top_paths.py` with `--slack-less-than 1.0` after timing changes
   to confirm no individual endpoint falls below the floor, not just the
   single worst path reported by nextpnr.
