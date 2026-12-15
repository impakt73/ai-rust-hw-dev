# Timing constraints for the iCE Pi Zero SDRAM P0 probe.
# 50 MHz board clock, loose SDRAM board envelope for functional bring-up.

create_clock -name clk_50mhz -period 20.000 [get_ports clk]

set_false_path -from [get_ports rst_n_btn]
set_false_path -from [get_ports usb_rx]
set_false_path -to [get_ports usb_tx]
set_false_path -to [get_ports sdram_clk]

# Loose board envelope at 20 ns; enough for 50 MHz functional bring-up.
set_output_delay -clock clk_50mhz -max 5.0 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_output_delay -clock clk_50mhz -min 0.0 \
    [get_ports {sdram_a[*] sdram_ba[*] sdram_dqm[*] sdram_cke sdram_csn sdram_rasn sdram_casn sdram_wen sdram_dq[*]}]
set_input_delay -clock clk_50mhz -max 15.0 [get_ports {sdram_dq[*]}]
set_input_delay -clock clk_50mhz -min 0.0 [get_ports {sdram_dq[*]}]
