# Timing intent and constraints for the iCE Pi Zero target.
#
# Clock intent:
# - Board oscillator `clk`: 50 MHz input clock (CPU, UART, timers, host link).
# - SDRAM domain: 100 MHz PLL output (`out0`, 0 deg) for controller and
#   peripheral logic, `out1` (225 deg, forwarded through ODDRX1F) for
#   `sdram_clk`, and `out2` (270 deg) for the DQ sample clock. nextpnr derives
#   the generated PLL clocks automatically from the EHXPLLL configuration in
#   the netlist and reports them in nextpnr.log.
# - The 50 MHz sys_clk <-> 100 MHz SDRAM crossings use bus_cdc_bridge/ff_sync
#   and are deliberately excluded from single-clock setup analysis by the
#   synchronizer structure; do not constrain them as synchronous paths.
# - The debounced board reset directly resets the PLL; synchronized PLL lock
#   gates the board/core reset, and the core-level reset (including software
#   system reset) also resets the SDRAM controller/PHY clocking.
#
# nextpnr 0.10/0.11 SDC parser limitation (still present on current main):
# only `create_clock` and `set_false_path` are implemented. `set_false_path`
# requires both `-from` and `-to` single entities and currently logs that it
# does nothing; `create_generated_clock`, `set_clock_groups`,
# `set_input_delay`, `set_output_delay`, `set_max_delay`, and
# `set_multicycle_path` are not parsed. Keep only `create_clock` active here so
# the file parses cleanly and nextpnr can validate the design with its derived
# clock and internal Fmax analysis.
#
# Intended constraints for a full SDC-capable flow (documented intent only,
# not consumed by nextpnr yet):
#   set_false_path -from [get_ports {rst_n_btn usb_rx}]
#   set_false_path -to [get_ports {sdram_clk usb_tx led[*]}]
#   set_output_delay -clock [get_clocks sdram_ctrl_clk] -max 2.5 \
#       [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn
#                   sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
#   set_output_delay -clock [get_clocks sdram_ctrl_clk] -min 0.0 \
#       [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn
#                   sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
#   set_input_delay -clock [get_clocks sdram_sample_clk] -max 5.0 \
#       [get_ports {sdram_dq[*]}]
#   set_input_delay -clock [get_clocks sdram_sample_clk] -min 0.0 \
#       [get_ports {sdram_dq[*]}]
#   set_clock_groups -asynchronous -group [get_clocks clk_50mhz] \
#       -group [get_clocks sdram_ctrl_clk]
#   create_generated_clock -name sdram_clk_out -source [get_ports clk] \
#       -divide_by 2 [get_ports sdram_clk]

# 50 MHz on-board oscillator.
create_clock -name clk_50mhz -period 20.000 [get_ports clk]
