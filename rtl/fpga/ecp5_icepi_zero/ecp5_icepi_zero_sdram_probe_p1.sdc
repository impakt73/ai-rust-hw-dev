# Timing constraints for the iCE Pi Zero SDRAM P1 probe.
# 50 MHz board clock feeds the ECP5 PLL; nextpnr derives the 100 MHz
# controller/sample/chip clock constraints from the EHXPLLL configuration.

create_clock -name clk_50mhz -period 20.000 [get_ports clk]

set_false_path -from [get_ports rst_n_btn]
set_false_path -from [get_ports usb_rx]
set_false_path -to [get_ports usb_tx]
set_false_path -to [get_ports sdram_clk]

# Conservative board envelope for the 100 MHz phase-sweep probe. The capture
# window is calibrated over UART with the phase/sample-clock knobs.
set_output_delay -clock clk_50mhz -max 2.5 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_output_delay -clock clk_50mhz -min 0.0 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_input_delay -clock clk_50mhz -max 5.0 [get_ports {sdram_dq[*]}]
set_input_delay -clock clk_50mhz -min 0.0 [get_ports {sdram_dq[*]}]
