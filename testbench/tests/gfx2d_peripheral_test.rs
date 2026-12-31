use riscv_core::AsDynamicVerilatedModel;
use riscv_core::{create_gfx2d_peripheral_runtime, Gfx2dPeripheralTestWrapper};
use riscv_shared::bus::{
    gfx2d_bus_master_addr, gfx2d_char_map_layer_addr, gfx2d_control_addr, gfx2d_frame_index_addr,
    gfx2d_layer_enable_addr, gfx2d_scroll_x_addr, gfx2d_scroll_y_addr, GFX2D_CONTROL_ENABLE,
    GFX2D_LAYER_ENABLE_BACKGROUND, GFX2D_LAYER_ENABLE_FOREGROUND, GFX2D_LAYER_ENABLE_RESET,
    GFX2D_LAYER_ENABLE_UI,
};

const GFX2D_BASE_ADDR: u32 = 0x3000_0000;
const GFX2D_SCROLL_X_ADDR: u32 = gfx2d_scroll_x_addr(0);
const GFX2D_SCROLL_Y_ADDR: u32 = gfx2d_scroll_y_addr(0);
const GFX2D_CONTROL_ADDR: u32 = gfx2d_control_addr();
const GFX2D_FRAME_INDEX_ADDR: u32 = gfx2d_frame_index_addr();
const GFX2D_LAYER_ENABLE_ADDR: u32 = gfx2d_layer_enable_addr();
const GFX2D_BUS_MASTER_ADDR_ADDR: u32 = gfx2d_bus_master_addr();
const GFX2D_CHAR_MAP_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x1000;
const GFX2D_FONT_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x4000;
const GFX2D_PALETTE_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x2000;
const MEM_SIZE_BYTE: u8 = 0;
const MEM_SIZE_HALFWORD: u8 = 1;
const MEM_SIZE_WORD: u8 = 2;
const GFX2D_ACCESS_TIMEOUT_CYCLES: usize = 64;

// Must match gfx2d_peripheral_test_wrapper's video timing parameters.
const GFX2D_H_FRONT_PORCH: usize = 1;
const GFX2D_H_SYNC_WIDTH: usize = 1;
const GFX2D_H_BACK_PORCH: usize = 16;
const GFX2D_V_FRONT_PORCH: usize = 1;
const GFX2D_V_SYNC_WIDTH: usize = 1;
const GFX2D_V_BACK_PORCH: usize = 1;
const GFX2D_H_TOTAL: usize = 34;
const GFX2D_V_TOTAL: usize = 19;
const GFX2D_FRAME_CYCLES: usize = GFX2D_H_TOTAL * GFX2D_V_TOTAL;
const GFX2D_ACTIVE_WIDTH: u8 = 16;
const GFX2D_ACTIVE_HEIGHT: u8 = 16;
const GFX2D_SCROLL_X_WRAP_MASK: u8 = GFX2D_ACTIVE_WIDTH - 1;
const GFX2D_SCROLL_Y_WRAP_MASK: u8 = GFX2D_ACTIVE_HEIGHT - 1;
const GFX2D_CHAR_MAP: [u8; 4] = [1, 2, 3, 4];
const GFX2D_FONT_ROWS: [[u8; 8]; 5] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
    [0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00],
    [0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0],
    [0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F],
];

macro_rules! with_gfx2d_dut {
    (|$dut:ident| $body:block) => {{
        let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
        let mut $dut = runtime
            .create_model_simple::<Gfx2dPeripheralTestWrapper>()
            .expect("Failed to create gfx2d model");
        $body
    }};
}

fn clear_inputs(dut: &mut Gfx2dPeripheralTestWrapper) {
    dut.mem_a_addr = 0;
    dut.mem_a_wdata = 0;
    dut.mem_a_we = 0;
    dut.mem_a_size = 0;
    dut.mem_a_valid = 0;
    dut.mem_d_ready = 0;
    dut.master_mem_a_ready = 0;
    dut.master_mem_d_rdata = 0;
    dut.master_mem_d_valid = 0;
}

trait ClockDriver {
    const ACCESS_TIMEOUT_CYCLES: usize;
    const FRAME_SCAN_MULTIPLIER: usize;
    const RESET_CYCLES: usize;
    const CLOCK_LABEL: &'static str;

    fn tick(&mut self, dut: &mut Gfx2dPeripheralTestWrapper);

    fn tick_n(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, cycles: usize) {
        for _ in 0..cycles {
            self.tick(dut);
        }
    }

    fn reset(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        clear_inputs(dut);
        dut.rst = 1;
        self.tick_n(dut, Self::RESET_CYCLES);
        dut.rst = 0;
        self.tick_n(dut, Self::RESET_CYCLES);
    }

    fn wait_for_response(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        max_cycles: usize,
    ) -> usize {
        for elapsed_cycles in 0..max_cycles {
            if dut.mem_d_valid != 0 {
                return elapsed_cycles;
            }
            self.tick(dut);
        }

        panic!(
            "timed out waiting for gfx2d peripheral response ({})",
            Self::CLOCK_LABEL
        );
    }

    fn write_access_with_size(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        addr: u32,
        wdata: u32,
        size: u8,
    ) -> usize {
        dut.mem_a_addr = addr;
        dut.mem_a_wdata = wdata;
        dut.mem_a_we = 1;
        dut.mem_a_size = size;
        dut.mem_a_valid = 1;
        dut.eval();

        assert_eq!(
            dut.mem_a_ready, 1,
            "expected system bus request to be accepted"
        );

        let mut elapsed_cycles = 0;
        self.tick(dut);
        elapsed_cycles += 1;
        dut.mem_a_valid = 0;
        dut.mem_a_we = 0;
        dut.eval();

        elapsed_cycles += self.wait_for_response(dut, Self::ACCESS_TIMEOUT_CYCLES);
        assert_eq!(
            dut.mem_d_rdata, 0,
            "writes should acknowledge with zero data"
        );

        dut.mem_d_ready = 1;
        self.tick(dut);
        elapsed_cycles += 1;
        dut.mem_d_ready = 0;
        dut.eval();

        elapsed_cycles
    }

    fn write_access(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        addr: u32,
        wdata: u32,
    ) -> usize {
        self.write_access_with_size(dut, addr, wdata, MEM_SIZE_WORD)
    }

    fn read_access_with_size(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        addr: u32,
        size: u8,
    ) -> u32 {
        dut.mem_a_addr = addr;
        dut.mem_a_wdata = 0;
        dut.mem_a_we = 0;
        dut.mem_a_size = size;
        dut.mem_a_valid = 1;
        dut.eval();

        assert_eq!(
            dut.mem_a_ready, 1,
            "expected system bus request to be accepted"
        );

        self.tick(dut);
        dut.mem_a_valid = 0;
        dut.eval();

        self.wait_for_response(dut, Self::ACCESS_TIMEOUT_CYCLES);
        let rdata = dut.mem_d_rdata;

        dut.mem_d_ready = 1;
        self.tick(dut);
        dut.mem_d_ready = 0;
        dut.eval();

        rdata
    }

    fn read_access(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, addr: u32) -> u32 {
        self.read_access_with_size(dut, addr, MEM_SIZE_WORD)
    }

    fn set_video_enable(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, enabled: bool) -> usize {
        self.write_access(
            dut,
            GFX2D_CONTROL_ADDR,
            if enabled { GFX2D_CONTROL_ENABLE } else { 0 },
        )
    }

    fn load_test_pattern(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        for (index, glyph) in GFX2D_CHAR_MAP.iter().enumerate() {
            self.write_access_with_size(
                dut,
                GFX2D_CHAR_MAP_BASE_ADDR + u32::try_from(index).unwrap(),
                u32::from(*glyph),
                MEM_SIZE_BYTE,
            );
        }

        for (glyph, rows) in GFX2D_FONT_ROWS.iter().enumerate() {
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..8 {
                    let palette_index = u32::from(((bits >> (7 - col)) & 1) != 0);
                    self.write_access_with_size(
                        dut,
                        font_addr(glyph as u8, row as u8, col as u8),
                        palette_index,
                        MEM_SIZE_BYTE,
                    );
                }
            }
        }

        self.write_access(dut, palette_addr(0), 0xAA00_0000);
        self.write_access(dut, palette_addr(1), 0x12FF_FFFF);
    }

    fn wait_for_active_frame_start(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        occurrence: usize,
    ) {
        let mut seen = 0;
        let mut saw_vsync_pulse = false;

        for _ in 0..(GFX2D_FRAME_CYCLES * Self::FRAME_SCAN_MULTIPLIER) {
            self.tick(dut);
            if dut.video_vs == 0 {
                saw_vsync_pulse = true;
            }
            if saw_vsync_pulse && dut.video_vs == 1 && dut.video_de == 1 {
                seen += 1;
                if seen == occurrence {
                    return;
                }
                saw_vsync_pulse = false;
            }
        }

        panic!(
            "timed out waiting for active frame start occurrence {occurrence} ({})",
            Self::CLOCK_LABEL
        );
    }

    fn capture_active_frame_pixels_from_current(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
    ) -> Vec<u32> {
        let width = usize::from(GFX2D_ACTIVE_WIDTH);
        let height = usize::from(GFX2D_ACTIVE_HEIGHT);
        let mut pixels = Vec::with_capacity(width * height);

        for row in 0..height {
            for col in 0..width {
                assert_eq!(
                    dut.video_de,
                    1,
                    "expected active video at raster coordinate ({col}, {row}) ({})",
                    Self::CLOCK_LABEL
                );
                pixels.push(dut.video_rgb);

                if col + 1 != width {
                    self.tick(dut);
                }
            }

            if row + 1 != height {
                self.tick(dut);
                for _ in 0..GFX2D_H_TOTAL {
                    if dut.video_de == 1 {
                        break;
                    }
                    self.tick(dut);
                }

                assert_eq!(
                    dut.video_de,
                    1,
                    "timed out waiting for active video on row {} ({})",
                    row + 1,
                    Self::CLOCK_LABEL
                );
            }
        }

        pixels
    }

    fn capture_active_frame_pixels(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        occurrence: usize,
    ) -> Vec<u32> {
        self.wait_for_active_frame_start(dut, occurrence);
        self.capture_active_frame_pixels_from_current(dut)
    }

    fn capture_next_active_frame_pixels(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
    ) -> Vec<u32> {
        self.wait_for_active_frame_start(dut, 1);
        self.capture_active_frame_pixels_from_current(dut)
    }

    fn capture_frame_de_mask(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        occurrence: usize,
    ) -> Vec<bool> {
        let mut de_mask = Vec::with_capacity(GFX2D_FRAME_CYCLES);

        self.wait_for_active_frame_start(dut, occurrence);

        for _ in 0..GFX2D_FRAME_CYCLES {
            de_mask.push(dut.video_de == 1);
            self.tick(dut);
        }

        de_mask
    }

    fn capture_video_timing_from_current_active_cycle(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
    ) -> Vec<VideoTimingSample> {
        let mut samples = Vec::with_capacity(GFX2D_FRAME_CYCLES);

        for cycle_in_frame in 0..GFX2D_FRAME_CYCLES {
            assert_eq!(
                dut.video_skip, 0,
                "video_skip must stay low at frame cycle {cycle_in_frame}"
            );
            if dut.video_de == 0 {
                assert_eq!(
                    dut.video_rgb, 0,
                    "video_rgb must stay low during blanking at frame cycle {cycle_in_frame}"
                );
            }
            samples.push(VideoTimingSample {
                de: dut.video_de,
                hs: dut.video_hs,
                vs: dut.video_vs,
            });
            self.tick(dut);
        }

        samples
    }

    fn capture_video_frame_timing(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        occurrence: usize,
    ) -> Vec<VideoTimingSample> {
        self.wait_for_active_frame_start(dut, occurrence);
        self.capture_video_timing_from_current_active_cycle(dut)
    }

    fn wait_for_first_active_pixel(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        for _ in 0..(GFX2D_FRAME_CYCLES * 4) {
            if dut.video_de == 1 {
                return;
            }
            self.tick(dut);
        }
        panic!(
            "timed out waiting for first active video after reset ({})",
            Self::CLOCK_LABEL
        );
    }

    fn verify_active_pixels_from_current_frame(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        start_cycle_in_frame: usize,
        active_pixels_to_check: usize,
        scroll_x: u8,
        scroll_y: u8,
    ) {
        let mut checked = 0usize;

        for cycle_in_frame in start_cycle_in_frame..GFX2D_FRAME_CYCLES {
            let row = cycle_in_frame / GFX2D_H_TOTAL;
            let col = cycle_in_frame % GFX2D_H_TOTAL;

            if row < usize::from(GFX2D_ACTIVE_HEIGHT) && col < usize::from(GFX2D_ACTIVE_WIDTH) {
                assert_eq!(
                    dut.video_de, 1,
                    "expected active video while validating current frame"
                );
                assert_eq!(
                    dut.video_rgb,
                    expected_scrolled_pixel(col as u8, row as u8, scroll_x, scroll_y),
                    "unexpected pixel during same-frame validation at output coordinate ({col}, {row})"
                );
                checked += 1;
                if checked == active_pixels_to_check {
                    return;
                }
            }

            self.tick(dut);
        }

        panic!(
            "timed out validating {active_pixels_to_check} active pixels before frame end starting at cycle {start_cycle_in_frame}"
        );
    }

    fn verify_black_active_pixels_from_current_frame(
        &mut self,
        dut: &mut Gfx2dPeripheralTestWrapper,
        start_cycle_in_frame: usize,
        active_pixels_to_check: usize,
    ) {
        let mut checked = 0usize;

        for cycle_in_frame in start_cycle_in_frame..GFX2D_FRAME_CYCLES {
            let row = cycle_in_frame / GFX2D_H_TOTAL;
            let col = cycle_in_frame % GFX2D_H_TOTAL;

            if row < usize::from(GFX2D_ACTIVE_HEIGHT) && col < usize::from(GFX2D_ACTIVE_WIDTH) {
                assert_eq!(
                    dut.video_de, 1,
                    "expected active video while validating current frame"
                );
                assert_eq!(
                    dut.video_rgb, 0,
                    "expected black pixel during same-frame validation at output coordinate ({col}, {row})"
                );
                checked += 1;
                if checked == active_pixels_to_check {
                    return;
                }
            }

            self.tick(dut);
        }

        panic!(
            "timed out validating {active_pixels_to_check} black active pixels before frame end starting at cycle {start_cycle_in_frame}"
        );
    }
}

struct AlignedClock;

impl ClockDriver for AlignedClock {
    const ACCESS_TIMEOUT_CYCLES: usize = GFX2D_ACCESS_TIMEOUT_CYCLES;
    const FRAME_SCAN_MULTIPLIER: usize = 4;
    const RESET_CYCLES: usize = 6;
    const CLOCK_LABEL: &'static str = "aligned clocks";

    fn tick(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        // Keep all domains phase-aligned in the baseline unit tests so bus
        // writes and raster progress are deterministic while still exercising
        // the CDC paths. Dedicated tests drive video_clk/render_clk with
        // independent schedules.
        dut.sys_clk = 0;
        dut.video_clk = 0;
        dut.render_clk = 0;
        dut.eval();
        dut.sys_clk = 1;
        dut.video_clk = 1;
        dut.render_clk = 1;
        dut.eval();
        dut.sys_clk = 0;
        dut.video_clk = 0;
        dut.render_clk = 0;
        dut.eval();
    }
}

fn reset(dut: &mut Gfx2dPeripheralTestWrapper) {
    AlignedClock.reset(dut);
}

fn write_access_with_size(
    dut: &mut Gfx2dPeripheralTestWrapper,
    addr: u32,
    wdata: u32,
    size: u8,
) -> usize {
    AlignedClock.write_access_with_size(dut, addr, wdata, size)
}

fn write_access(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32, wdata: u32) -> usize {
    AlignedClock.write_access(dut, addr, wdata)
}

fn read_access_with_size(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32, size: u8) -> u32 {
    AlignedClock.read_access_with_size(dut, addr, size)
}

fn read_access(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32) -> u32 {
    AlignedClock.read_access(dut, addr)
}

fn set_video_enable(dut: &mut Gfx2dPeripheralTestWrapper, enabled: bool) -> usize {
    AlignedClock.set_video_enable(dut, enabled)
}

fn load_test_pattern(dut: &mut Gfx2dPeripheralTestWrapper) {
    AlignedClock.load_test_pattern(dut);
}

fn wait_for_active_frame_start(dut: &mut Gfx2dPeripheralTestWrapper, occurrence: usize) {
    AlignedClock.wait_for_active_frame_start(dut, occurrence);
}

fn wait_for_next_active_frame_start(dut: &mut Gfx2dPeripheralTestWrapper) {
    AlignedClock.wait_for_active_frame_start(dut, 1);
}

fn capture_active_frame_pixels(
    dut: &mut Gfx2dPeripheralTestWrapper,
    occurrence: usize,
) -> Vec<u32> {
    AlignedClock.capture_active_frame_pixels(dut, occurrence)
}

fn capture_frame_de_mask(dut: &mut Gfx2dPeripheralTestWrapper, occurrence: usize) -> Vec<bool> {
    AlignedClock.capture_frame_de_mask(dut, occurrence)
}

fn capture_video_timing_from_current_active_cycle(
    dut: &mut Gfx2dPeripheralTestWrapper,
) -> Vec<VideoTimingSample> {
    AlignedClock.capture_video_timing_from_current_active_cycle(dut)
}

fn capture_video_frame_timing(
    dut: &mut Gfx2dPeripheralTestWrapper,
    occurrence: usize,
) -> Vec<VideoTimingSample> {
    AlignedClock.capture_video_frame_timing(dut, occurrence)
}

fn verify_active_pixels_from_current_frame(
    dut: &mut Gfx2dPeripheralTestWrapper,
    start_cycle_in_frame: usize,
    active_pixels_to_check: usize,
    scroll_x: u8,
    scroll_y: u8,
) {
    AlignedClock.verify_active_pixels_from_current_frame(
        dut,
        start_cycle_in_frame,
        active_pixels_to_check,
        scroll_x,
        scroll_y,
    );
}

fn verify_black_active_pixels_from_current_frame(
    dut: &mut Gfx2dPeripheralTestWrapper,
    start_cycle_in_frame: usize,
    active_pixels_to_check: usize,
) {
    AlignedClock.verify_black_active_pixels_from_current_frame(
        dut,
        start_cycle_in_frame,
        active_pixels_to_check,
    );
}

fn font_addr(glyph: u8, row: u8, col: u8) -> u32 {
    GFX2D_FONT_BASE_ADDR + (u32::from(glyph) << 6) + (u32::from(row) << 3) + u32::from(col)
}

fn palette_addr(index: u8) -> u32 {
    GFX2D_PALETTE_BASE_ADDR + (u32::from(index) << 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VideoTimingSample {
    de: u8,
    hs: u8,
    vs: u8,
}

fn expected_video_timing(cycle_in_frame: usize) -> VideoTimingSample {
    // Samples are anchored at the first active output pixel (h=back porch,
    // v=back porch) of a frame.
    let anchor_cycle = (GFX2D_V_BACK_PORCH * GFX2D_H_TOTAL) + GFX2D_H_BACK_PORCH;
    let raster_cycle = (anchor_cycle + cycle_in_frame) % GFX2D_FRAME_CYCLES;
    let h = raster_cycle % GFX2D_H_TOTAL;
    let v = raster_cycle / GFX2D_H_TOTAL;
    let h_active =
        h >= GFX2D_H_BACK_PORCH && h < GFX2D_H_BACK_PORCH + usize::from(GFX2D_ACTIVE_WIDTH);
    let v_active =
        v >= GFX2D_V_BACK_PORCH && v < GFX2D_V_BACK_PORCH + usize::from(GFX2D_ACTIVE_HEIGHT);
    let h_sync_start = GFX2D_H_BACK_PORCH + usize::from(GFX2D_ACTIVE_WIDTH) + GFX2D_H_FRONT_PORCH;
    let v_sync_start = GFX2D_V_BACK_PORCH + usize::from(GFX2D_ACTIVE_HEIGHT) + GFX2D_V_FRONT_PORCH;
    let h_sync = h >= h_sync_start && h < h_sync_start + GFX2D_H_SYNC_WIDTH;
    let v_sync = v >= v_sync_start && v < v_sync_start + GFX2D_V_SYNC_WIDTH;

    VideoTimingSample {
        de: u8::from(h_active && v_active),
        // The test wrapper configures active-low sync pulses.
        hs: if h_sync { 0 } else { 1 },
        vs: if v_sync { 0 } else { 1 },
    }
}

fn assert_video_timing_matches(samples: &[VideoTimingSample], context: &str) {
    for (cycle_in_frame, sample) in samples.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame} ({context})"
        );
    }
}

fn active_frame_pixel(pixels: &[u32], x: u8, y: u8) -> u32 {
    pixels[(usize::from(y) * usize::from(GFX2D_ACTIVE_WIDTH)) + usize::from(x)]
}

fn expected_pixel(x: u8, y: u8) -> u32 {
    let tile_x = usize::from(x / 8);
    let tile_y = usize::from(y / 8);
    let glyph = usize::from(GFX2D_CHAR_MAP[(tile_y * 2) + tile_x]);
    let glyph_row = GFX2D_FONT_ROWS[glyph][usize::from(y % 8)];
    if ((glyph_row >> (7 - (x % 8))) & 1) != 0 {
        0xFF_FF_FF
    } else {
        0x00_00_00
    }
}

fn expected_scrolled_pixel(x: u8, y: u8, scroll_x: u8, scroll_y: u8) -> u32 {
    expected_pixel(
        (x.wrapping_add(scroll_x)) & GFX2D_SCROLL_X_WRAP_MASK,
        (y.wrapping_add(scroll_y)) & GFX2D_SCROLL_Y_WRAP_MASK,
    )
}

fn frame_matches(pixels: &[u32], expected: impl Fn(u8, u8) -> u32) -> bool {
    pixels.iter().enumerate().all(|(index, &pixel)| {
        let x = (index % usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        let y = (index / usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        pixel == expected(x, y)
    })
}

fn frame_is_black(pixels: &[u32]) -> bool {
    pixels.iter().all(|&pixel| pixel == 0)
}

fn assert_rendered_pixels(pixels: &[u32], expected: impl Fn(u8, u8) -> u32, context: &str) {
    for y in 0..GFX2D_ACTIVE_HEIGHT {
        for x in 0..GFX2D_ACTIVE_WIDTH {
            assert_eq!(
                active_frame_pixel(pixels, x, y),
                expected(x, y),
                "unexpected pixel at ({x}, {y}) ({context})"
            );
        }
    }
}

#[test]
fn test_gfx2d_scroll_registers_reset_low_and_read_back() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        assert_eq!(read_access(&mut dut, GFX2D_SCROLL_X_ADDR), 0);
        assert_eq!(read_access(&mut dut, GFX2D_SCROLL_Y_ADDR), 0);
    });
}

#[test]
fn test_gfx2d_control_register_reset_low_and_read_back() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        assert_eq!(read_access(&mut dut, GFX2D_CONTROL_ADDR), 0);

        write_access(&mut dut, GFX2D_CONTROL_ADDR, u32::MAX);
        assert_eq!(
            read_access(&mut dut, GFX2D_CONTROL_ADDR),
            GFX2D_CONTROL_ENABLE,
            "reserved control bits must read back as zero"
        );

        set_video_enable(&mut dut, false);
        assert_eq!(read_access(&mut dut, GFX2D_CONTROL_ADDR), 0);
    });
}

#[test]
fn test_gfx2d_video_timing_matches_wrapper_geometry_from_reset() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        assert_eq!(dut.video_de, 0, "video_de must be low after reset");
        assert_eq!(
            dut.video_hs, 1,
            "active-low video_hs must be idle high after reset"
        );
        assert_eq!(
            dut.video_vs, 1,
            "active-low video_vs must be idle high after reset"
        );
        assert_eq!(dut.video_rgb, 0, "video_rgb must be black after reset");
        assert_eq!(dut.video_skip, 0, "video_skip must be low after reset");

        let mut cycles_until_first_active = 0usize;
        while dut.video_de == 0 {
            assert_eq!(dut.video_skip, 0, "video_skip must stay low after reset");
            assert_eq!(
                dut.video_rgb, 0,
                "video_rgb must stay black before the first active frame"
            );
            AlignedClock.tick(&mut dut);
            cycles_until_first_active += 1;
            assert!(
                cycles_until_first_active < GFX2D_FRAME_CYCLES,
                "timed out waiting for the first active video after reset"
            );
        }

        let frame = capture_video_timing_from_current_active_cycle(&mut dut);
        assert_video_timing_matches(&frame, "timing from reset");

        let active_cycles = frame.iter().filter(|sample| sample.de == 1).count();
        assert_eq!(
            active_cycles,
            usize::from(GFX2D_ACTIVE_WIDTH) * usize::from(GFX2D_ACTIVE_HEIGHT),
            "DE must be high for exactly one configured active window per frame"
        );
        let hsync_pulses = frame.iter().filter(|sample| sample.hs == 0).count();
        assert_eq!(
            hsync_pulses,
            GFX2D_V_TOTAL * GFX2D_H_SYNC_WIDTH,
            "HS must pulse once per scan line for the configured sync width"
        );
        let vsync_pulses = frame.iter().filter(|sample| sample.vs == 0).count();
        assert_eq!(
            vsync_pulses,
            GFX2D_V_SYNC_WIDTH * GFX2D_H_TOTAL,
            "VS must pulse once per frame for the configured sync width"
        );
    });
}

#[test]
fn test_gfx2d_first_active_frame_is_underrun_black_with_unchanged_timing() {
    // Line requests start at vblank_start (after the first active frame), so
    // the very first active frame after reset has no committed line-buffer
    // lines and must show black underrun output while DE/HS/VS timing stays
    // identical to the characterized raster timing.
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        let mut cycles_until_first_active = 0usize;
        while dut.video_de == 0 {
            assert_eq!(
                dut.video_rgb, 0,
                "video_rgb must stay black before first active"
            );
            AlignedClock.tick(&mut dut);
            cycles_until_first_active += 1;
            assert!(
                cycles_until_first_active < GFX2D_FRAME_CYCLES,
                "timed out waiting for the first active video after reset"
            );
        }

        let mut samples = Vec::with_capacity(GFX2D_FRAME_CYCLES);
        for cycle_in_frame in 0..GFX2D_FRAME_CYCLES {
            assert_eq!(
                dut.video_rgb, 0,
                "first active frame must be black underrun at frame cycle {cycle_in_frame}"
            );
            assert_eq!(
                dut.video_skip, 0,
                "video_skip must stay low at frame cycle {cycle_in_frame}"
            );
            samples.push(VideoTimingSample {
                de: dut.video_de,
                hs: dut.video_hs,
                vs: dut.video_vs,
            });
            AlignedClock.tick(&mut dut);
        }

        assert_video_timing_matches(&samples, "underrun frame");
    });
}

#[test]
fn test_gfx2d_control_enable_does_not_change_video_timing() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);

        let disabled_timing = capture_video_frame_timing(&mut dut, 1);

        set_video_enable(&mut dut, true);
        let enabled_timing = capture_video_frame_timing(&mut dut, 1);
        assert_eq!(
            enabled_timing, disabled_timing,
            "CONTROL[0] must not change DE/HS/VS timing"
        );

        set_video_enable(&mut dut, false);
        let disabled_again_timing = capture_video_frame_timing(&mut dut, 1);
        assert_eq!(
            disabled_again_timing, disabled_timing,
            "clearing CONTROL[0] must not change DE/HS/VS timing"
        );
    });
}

#[test]
fn test_gfx2d_bus_writes_change_rendered_scroll_output() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        let baseline_pixels = capture_active_frame_pixels(&mut dut, 2);
        assert_rendered_pixels(&baseline_pixels, expected_pixel, "baseline frame");

        wait_for_active_frame_start(&mut dut, 1);
        let elapsed_cycles = write_access(&mut dut, GFX2D_SCROLL_X_ADDR, 1)
            + write_access(&mut dut, GFX2D_SCROLL_Y_ADDR, 1);

        verify_active_pixels_from_current_frame(
            &mut dut,
            elapsed_cycles % GFX2D_FRAME_CYCLES,
            8,
            0,
            0,
        );
        assert_eq!(read_access(&mut dut, GFX2D_SCROLL_X_ADDR), 1);
        assert_eq!(read_access(&mut dut, GFX2D_SCROLL_Y_ADDR), 1);

        let pixels = capture_active_frame_pixels(&mut dut, 1);
        assert_rendered_pixels(
            &pixels,
            |x, y| expected_scrolled_pixel(x, y, 1, 1),
            "after frame-latched scroll update",
        );

        for (scroll_x, scroll_y) in [
            (1u8, 0u8),
            (15u8, 0u8),
            (0u8, 1u8),
            (0u8, 15u8),
            (9u8, 10u8),
        ] {
            write_access(&mut dut, GFX2D_SCROLL_X_ADDR, u32::from(scroll_x));
            write_access(&mut dut, GFX2D_SCROLL_Y_ADDR, u32::from(scroll_y));
            assert_eq!(
                read_access(&mut dut, GFX2D_SCROLL_X_ADDR),
                u32::from(scroll_x)
            );
            assert_eq!(
                read_access(&mut dut, GFX2D_SCROLL_Y_ADDR),
                u32::from(scroll_y)
            );

            let pixels = capture_active_frame_pixels(&mut dut, 2);
            assert_rendered_pixels(
                &pixels,
                |x, y| expected_scrolled_pixel(x, y, scroll_x, scroll_y),
                &format!("scroll_x={scroll_x} scroll_y={scroll_y}"),
            );

            let mut observed_blanking = false;
            let mut saw_hsync_pulse = false;
            let mut saw_vsync_pulse = false;
            for _ in 0..GFX2D_FRAME_CYCLES {
                if dut.video_de == 0 {
                    observed_blanking = true;
                    assert_eq!(dut.video_rgb, 0, "video_rgb must stay low during blanking");
                }
                if dut.video_hs == 0 {
                    saw_hsync_pulse = true;
                }
                if dut.video_vs == 0 {
                    saw_vsync_pulse = true;
                }
                AlignedClock.tick(&mut dut);
            }

            assert!(observed_blanking, "expected blanking interval");
            assert!(saw_hsync_pulse, "expected horizontal sync pulse");
            assert!(saw_vsync_pulse, "expected vertical sync pulse");
            assert_eq!(dut.video_skip, 0, "video_skip should stay low");
        }
    });
}

#[test]
fn test_gfx2d_first_rendered_frame_matches_legacy_aligned_pixel_expectations() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        let pixels = capture_active_frame_pixels(&mut dut, 2);

        // Legacy standalone bitmap_text_renderer expectations, now verified through
        // the integrated gfx2d peripheral path.
        let aligned_expected_pixels = [
            (0u8, 0u8, 0xFF_FF_FFu32),
            (1u8, 0u8, 0x00_00_00u32),
            (7u8, 0u8, 0xFF_FF_FFu32),
            (8u8, 0u8, 0xFF_FF_FFu32),
            (8u8, 1u8, 0x00_00_00u32),
            (0u8, 8u8, 0xFF_FF_FFu32),
            (3u8, 8u8, 0xFF_FF_FFu32),
            (4u8, 8u8, 0x00_00_00u32),
            (8u8, 8u8, 0x00_00_00u32),
            (12u8, 8u8, 0xFF_FF_FFu32),
        ];
        for (x, y, pixel_rgb) in aligned_expected_pixels {
            assert_eq!(
                active_frame_pixel(&pixels, x, y),
                pixel_rgb,
                "unexpected aligned pixel value at raster coordinate ({x}, {y})"
            );
        }

        let tile_zero_expected_pixels = [
            (1u8, 0u8, 0x00_00_00u32),
            (4u8, 0u8, 0x00_00_00u32),
            (6u8, 0u8, 0x00_00_00u32),
            (7u8, 0u8, 0xFF_FF_FFu32),
        ];
        for (x, y, pixel_rgb) in tile_zero_expected_pixels {
            assert_eq!(
                active_frame_pixel(&pixels, x, y),
                pixel_rgb,
                "unexpected first-rendered-frame pixel value at ({x}, {y})"
            );
        }
    });
}

#[test]
fn test_gfx2d_first_enabled_frame_primes_tile_zero_after_reset() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);

        // Start enabling video at the beginning of an active frame so the enable
        // latches at the following vblank and the next active frame is the first
        // rendered frame after reset.
        wait_for_active_frame_start(&mut dut, 1);
        set_video_enable(&mut dut, true);
        let pixels = capture_active_frame_pixels(&mut dut, 1);

        assert_rendered_pixels(&pixels, expected_pixel, "first enabled frame");
    });
}

#[test]
fn test_gfx2d_video_disable_forces_black_active_pixels_without_changing_de_timing() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);

        let reset_disabled_pixels = capture_active_frame_pixels(&mut dut, 2);
        assert!(
            frame_is_black(&reset_disabled_pixels),
            "video must start disabled after reset"
        );

        set_video_enable(&mut dut, true);

        let enabled_pixels = capture_active_frame_pixels(&mut dut, 2);
        let enabled_de_mask = capture_frame_de_mask(&mut dut, 1);
        assert!(
            enabled_pixels.iter().any(|&pixel| pixel != 0),
            "expected non-black pixels while video is enabled"
        );

        wait_for_active_frame_start(&mut dut, 1);
        let elapsed_cycles = set_video_enable(&mut dut, false);
        verify_active_pixels_from_current_frame(
            &mut dut,
            elapsed_cycles % GFX2D_FRAME_CYCLES,
            8,
            0,
            0,
        );
        assert_eq!(read_access(&mut dut, GFX2D_CONTROL_ADDR), 0);

        let disabled_pixels = capture_active_frame_pixels(&mut dut, 2);
        let disabled_de_mask = capture_frame_de_mask(&mut dut, 1);
        assert!(
            frame_is_black(&disabled_pixels),
            "disabling video must force active pixels to black"
        );

        assert_eq!(
            disabled_de_mask, enabled_de_mask,
            "video disable must preserve DE timing"
        );

        assert_eq!(
            disabled_de_mask.iter().filter(|&&de| de).count(),
            usize::from(GFX2D_ACTIVE_WIDTH) * usize::from(GFX2D_ACTIVE_HEIGHT),
            "video disable must preserve DE active-window timing"
        );

        wait_for_active_frame_start(&mut dut, 1);
        let elapsed_cycles = set_video_enable(&mut dut, true);
        verify_black_active_pixels_from_current_frame(
            &mut dut,
            elapsed_cycles % GFX2D_FRAME_CYCLES,
            8,
        );
        assert_eq!(
            read_access(&mut dut, GFX2D_CONTROL_ADDR),
            GFX2D_CONTROL_ENABLE
        );

        let reenabled_pixels = capture_active_frame_pixels(&mut dut, 1);
        assert!(
            reenabled_pixels.iter().any(|&pixel| pixel != 0),
            "re-enabling video must restore active pixels on the next frame"
        );
    });
}

#[test]
fn test_gfx2d_subword_mmio_accesses_are_ignored() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        write_access(&mut dut, GFX2D_SCROLL_X_ADDR, 0x1122_3344);
        write_access_with_size(&mut dut, GFX2D_SCROLL_X_ADDR, 0x0000_00AA, MEM_SIZE_BYTE);
        write_access_with_size(
            &mut dut,
            GFX2D_SCROLL_X_ADDR,
            0x0000_BBCC,
            MEM_SIZE_HALFWORD,
        );
        write_access_with_size(
            &mut dut,
            GFX2D_SCROLL_X_ADDR + 1,
            0x5566_7788,
            MEM_SIZE_WORD,
        );

        assert_eq!(
            read_access(&mut dut, GFX2D_SCROLL_X_ADDR),
            0x1122_3344,
            "subword and unaligned accesses must not modify MMIO registers"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_SCROLL_X_ADDR, MEM_SIZE_BYTE),
            0,
            "subword MMIO reads should return zero"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_SCROLL_X_ADDR, MEM_SIZE_HALFWORD),
            0,
            "subword MMIO reads should return zero"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_SCROLL_X_ADDR + 1, MEM_SIZE_WORD),
            0,
            "unaligned MMIO reads should return zero"
        );

        write_access(&mut dut, GFX2D_CONTROL_ADDR, GFX2D_CONTROL_ENABLE);
        write_access_with_size(&mut dut, GFX2D_CONTROL_ADDR, 0x0000_0000, MEM_SIZE_BYTE);
        write_access_with_size(&mut dut, GFX2D_CONTROL_ADDR, 0x0000_0000, MEM_SIZE_HALFWORD);
        write_access_with_size(&mut dut, GFX2D_CONTROL_ADDR + 1, 0x0000_0000, MEM_SIZE_WORD);
        assert_eq!(
            read_access(&mut dut, GFX2D_CONTROL_ADDR),
            GFX2D_CONTROL_ENABLE,
            "subword and unaligned accesses must not modify the control register"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_CONTROL_ADDR, MEM_SIZE_BYTE),
            0,
            "subword control reads should return zero"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_CONTROL_ADDR, MEM_SIZE_HALFWORD),
            0,
            "subword control reads should return zero"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_CONTROL_ADDR + 1, MEM_SIZE_WORD),
            0,
            "unaligned control reads should return zero"
        );

        let frame_index_before_write = read_access(&mut dut, GFX2D_FRAME_INDEX_ADDR);
        write_access(&mut dut, GFX2D_FRAME_INDEX_ADDR, 0xDEAD_BEEF);
        assert_eq!(
            read_access(&mut dut, GFX2D_FRAME_INDEX_ADDR),
            frame_index_before_write,
            "frame index writes must be ignored"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_FRAME_INDEX_ADDR, MEM_SIZE_HALFWORD),
            0,
            "subword frame index reads should return zero"
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_FRAME_INDEX_ADDR + 1, MEM_SIZE_WORD),
            0,
            "unaligned frame index reads should return zero"
        );
    });
}

#[test]
fn test_gfx2d_bus_master_reads_inverts_and_writes_back_in_place() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        assert_eq!(read_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR), 0);
        assert_eq!(dut.master_mem_a_valid, 0);
        assert_eq!(dut.master_mem_d_ready, 0);

        let first_addr = 0x7000_0100;
        let first_original = 0x1234_5678u32;
        let first_expected = !first_original;
        let second_addr = 0x7000_0200;
        let second_original = 0xA5A5_5A5A_u32;
        let second_expected = !second_original;

        // Hold the master address phase so the register remains readable while
        // the bus master request is in flight.
        dut.master_mem_a_ready = 0;
        write_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR, first_addr);
        assert_eq!(
            read_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR),
            first_addr,
            "bus master address register should read back while the operation is pending"
        );

        let mut saw_read_address_phase = false;
        for _ in 0..64 {
            if dut.master_mem_a_valid != 0 {
                saw_read_address_phase = true;
                break;
            }
            AlignedClock.tick(&mut dut);
        }
        assert!(
            saw_read_address_phase,
            "bus master did not assert its read address phase"
        );
        assert_eq!(dut.master_mem_a_addr, first_addr);
        assert_eq!(dut.master_mem_a_we, 0, "first phase must be a read");
        assert_eq!(dut.master_mem_a_size, MEM_SIZE_WORD);

        // A register write must still complete while the master is stalled, and
        // the newer address must remain queued for a second operation.
        write_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR, second_addr);
        assert_eq!(
            read_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR),
            second_addr
        );

        // Complete the first read address phase and provide read data.
        dut.master_mem_a_ready = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_a_ready = 0;
        dut.eval();
        assert_eq!(dut.master_mem_a_valid, 0);
        assert_eq!(dut.master_mem_d_ready, 1);

        dut.master_mem_d_rdata = first_original;
        dut.master_mem_d_valid = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_d_valid = 0;
        dut.eval();

        // The master should now write the bitwise inverse back to the same address.
        assert_eq!(dut.master_mem_a_valid, 1);
        assert_eq!(dut.master_mem_a_addr, first_addr);
        assert_eq!(dut.master_mem_a_we, 1, "second phase must be a write");
        assert_eq!(dut.master_mem_a_wdata, first_expected);
        assert_eq!(dut.master_mem_a_size, MEM_SIZE_WORD);
        assert_eq!(dut.master_mem_d_ready, 0);

        dut.master_mem_a_ready = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_a_ready = 0;
        dut.eval();
        assert_eq!(dut.master_mem_a_valid, 0);
        assert_eq!(dut.master_mem_d_ready, 1);

        dut.master_mem_d_rdata = 0;
        dut.master_mem_d_valid = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_d_valid = 0;
        dut.eval();
        assert_eq!(dut.master_mem_d_ready, 0);

        // The queued second address should trigger the next read-modify-write.
        let mut saw_second_read_phase = false;
        for _ in 0..64 {
            if dut.master_mem_a_valid != 0 {
                saw_second_read_phase = true;
                break;
            }
            AlignedClock.tick(&mut dut);
        }
        assert!(
            saw_second_read_phase,
            "queued bus master address did not trigger a second operation"
        );
        assert_eq!(dut.master_mem_a_addr, second_addr);
        assert_eq!(dut.master_mem_a_we, 0);

        dut.master_mem_a_ready = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_a_ready = 0;
        dut.eval();
        assert_eq!(dut.master_mem_d_ready, 1);
        dut.master_mem_d_rdata = second_original;
        dut.master_mem_d_valid = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_d_valid = 0;
        dut.eval();

        assert_eq!(dut.master_mem_a_valid, 1);
        assert_eq!(dut.master_mem_a_addr, second_addr);
        assert_eq!(dut.master_mem_a_we, 1);
        assert_eq!(dut.master_mem_a_wdata, second_expected);

        dut.master_mem_a_ready = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_a_ready = 0;
        dut.eval();
        assert_eq!(dut.master_mem_d_ready, 1);
        dut.master_mem_d_valid = 1;
        AlignedClock.tick(&mut dut);
        dut.master_mem_d_valid = 0;
        dut.eval();

        let mut address_cleared = false;
        for _ in 0..64 {
            if read_access(&mut dut, GFX2D_BUS_MASTER_ADDR_ADDR) == 0 {
                address_cleared = true;
                break;
            }
        }
        assert!(
            address_cleared,
            "bus master address register must clear to zero after completion"
        );

        for _ in 0..32 {
            AlignedClock.tick(&mut dut);
            assert_eq!(
                dut.master_mem_a_valid, 0,
                "cleared bus master register must not retrigger operations"
            );
        }
    });
}

#[test]
fn test_gfx2d_ram_windows_are_write_only() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        write_access_with_size(
            &mut dut,
            GFX2D_CHAR_MAP_BASE_ADDR,
            0x0000_0034,
            MEM_SIZE_BYTE,
        );
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR, MEM_SIZE_BYTE),
            0,
            "char map RAM must be write-only from the CPU"
        );
        write_access(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR, 0xAABB_CCDD);
        assert_eq!(
            read_access(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR),
            0,
            "word reads from char map RAM must be dropped"
        );

        write_access_with_size(&mut dut, font_addr(2, 3, 4), 0x0000_0056, MEM_SIZE_BYTE);
        assert_eq!(
            read_access_with_size(&mut dut, font_addr(2, 3, 4), MEM_SIZE_BYTE),
            0,
            "font RAM must be write-only from the CPU"
        );
        write_access_with_size(&mut dut, font_addr(2, 3, 4), 0x0000_BBCC, MEM_SIZE_HALFWORD);
        assert_eq!(
            read_access_with_size(&mut dut, font_addr(2, 3, 4), MEM_SIZE_HALFWORD),
            0,
            "non-byte reads from font RAM must be dropped"
        );

        write_access(&mut dut, palette_addr(7), 0xAB12_3456);
        assert_eq!(
            read_access(&mut dut, palette_addr(7)),
            0,
            "palette RAM must be write-only from the CPU"
        );

        let baseline_pixels = capture_active_frame_pixels(&mut dut, 2);

        write_access_with_size(&mut dut, palette_addr(7), 0x0000_00EE, MEM_SIZE_BYTE);
        write_access_with_size(&mut dut, palette_addr(7), 0x0000_DDEE, MEM_SIZE_HALFWORD);
        write_access_with_size(&mut dut, palette_addr(7) + 1, 0x5566_7788, MEM_SIZE_WORD);
        assert_eq!(
            read_access_with_size(&mut dut, palette_addr(7), MEM_SIZE_BYTE),
            0,
            "subword palette reads must be dropped"
        );
        assert_eq!(
            read_access_with_size(&mut dut, palette_addr(7) + 1, MEM_SIZE_WORD),
            0,
            "unaligned palette reads must be dropped"
        );

        let pixels = capture_active_frame_pixels(&mut dut, 2);
        assert_eq!(
            pixels, baseline_pixels,
            "unsupported writes must not perturb the renderer-visible RAM contents"
        );
    });
}

#[test]
fn test_gfx2d_ram_writes_require_parked_renderer() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        load_test_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        let baseline_pixels = capture_active_frame_pixels(&mut dut, 2);
        assert_rendered_pixels(&baseline_pixels, expected_pixel, "baseline frame");

        // Valid writes to all three RAMs while video is active are acknowledged
        // and dropped.
        write_access(&mut dut, palette_addr(1), 0x0011_2233);
        write_access_with_size(&mut dut, font_addr(2, 0, 0), 0, MEM_SIZE_BYTE);
        write_access_with_size(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR + 2, 0, MEM_SIZE_BYTE);
        let after_enabled_attempts = capture_active_frame_pixels(&mut dut, 1);
        assert_rendered_pixels(
            &after_enabled_attempts,
            expected_pixel,
            "frame after RAM writes attempted while video enabled",
        );

        // Write CONTROL=0 near the start of an active frame. The disable only
        // latches at the next vblank boundary, so the renderer is still active
        // and writes attempted immediately after the disable must be dropped.
        wait_for_active_frame_start(&mut dut, 1);
        set_video_enable(&mut dut, false);
        write_access(&mut dut, palette_addr(0), 0x0044_5566);
        write_access_with_size(&mut dut, font_addr(4, 7, 7), 0, MEM_SIZE_BYTE);
        write_access_with_size(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR + 1, 0, MEM_SIZE_BYTE);

        // Wait for the disabled scanout/renderer/line-buffer path to park.
        AlignedClock.tick_n(&mut dut, GFX2D_FRAME_CYCLES * 2);

        // Writes accepted after the disabled path is parked take effect on the
        // next enabled frame.
        let replacement_color = 0x000F_0F0F;
        for row in 0..8u8 {
            for col in 0..8u8 {
                write_access_with_size(&mut dut, font_addr(5, row, col), 1, MEM_SIZE_BYTE);
            }
        }
        write_access_with_size(&mut dut, GFX2D_CHAR_MAP_BASE_ADDR, 5, MEM_SIZE_BYTE);
        write_access(&mut dut, palette_addr(1), replacement_color);

        set_video_enable(&mut dut, true);
        let pixels = capture_active_frame_pixels(&mut dut, 2);
        assert_rendered_pixels(
            &pixels,
            |x, y| {
                if x < 8 && y < 8 {
                    replacement_color
                } else {
                    let baseline = expected_pixel(x, y);
                    if baseline == 0x00FF_FFFF {
                        replacement_color
                    } else {
                        baseline
                    }
                }
            },
            "frame after parked RAM writes",
        );
    });
}

#[test]
fn test_gfx2d_frame_index_advances_once_per_frame() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        let previous_frame_index = read_access(&mut dut, GFX2D_FRAME_INDEX_ADDR);
        write_access(&mut dut, GFX2D_FRAME_INDEX_ADDR, 0x1234_5678);
        let after_write_frame_index = read_access(&mut dut, GFX2D_FRAME_INDEX_ADDR);
        assert_ne!(
            after_write_frame_index, 0x1234_5678,
            "frame index write must be ignored"
        );
        assert!(
            after_write_frame_index == previous_frame_index
                || after_write_frame_index == previous_frame_index + 1,
            "frame index must stay read-only and only advance through snapshots"
        );

        let mut previous_frame_index = after_write_frame_index;
        for expected_increment in 1..=3 {
            wait_for_next_active_frame_start(&mut dut);
            let current_frame_index = read_access(&mut dut, GFX2D_FRAME_INDEX_ADDR);
            assert_eq!(
                current_frame_index,
                previous_frame_index + 1,
                "frame index should advance once per frame (step {expected_increment})"
            );
            previous_frame_index = current_frame_index;
        }
    });
}

// ============================================================================
// Multi-layer composition / layer register tests
// ============================================================================

const LAYER_COLORS: [u32; 4] = [0x0011_2233, 0x0044_5566, 0x0077_8899, 0x00AA_BBCC];

struct LayerConfig {
    layer_enable: u32,
    scroll_x: [u8; 3],
    scroll_y: [u8; 3],
}

impl LayerConfig {
    fn all_enabled() -> Self {
        Self {
            layer_enable: 7,
            scroll_x: [0, 1, 3],
            scroll_y: [0, 2, 1],
        }
    }
}

fn multilayer_expected_pixel(config: &LayerConfig, x: u8, y: u8) -> u32 {
    let scrolled = |layer: usize| -> (u8, u8) {
        (
            (x.wrapping_add(config.scroll_x[layer])) & GFX2D_SCROLL_X_WRAP_MASK,
            (y.wrapping_add(config.scroll_y[layer])) & GFX2D_SCROLL_Y_WRAP_MASK,
        )
    };

    let (bg_x, bg_y) = scrolled(0);
    let bg_col = bg_x % 8;
    let bg_row = bg_y % 8;
    let bg_index = if ((bg_col + bg_row) & 1) != 0 { 1 } else { 0 };

    let (fg_x, fg_y) = scrolled(1);
    let fg_col = fg_x % 8;
    let _fg_row = fg_y % 8;
    let fg_index = if fg_col < 4 { 2 } else { 0 };

    let (ui_x, ui_y) = scrolled(2);
    let _ui_col = ui_x % 8;
    let ui_row = ui_y % 8;
    let ui_index = if ui_row < 4 { 3 } else { 0 };

    let index: u8 = if ((config.layer_enable & GFX2D_LAYER_ENABLE_UI) != 0) && ui_index != 0 {
        ui_index
    } else if ((config.layer_enable & GFX2D_LAYER_ENABLE_FOREGROUND) != 0) && fg_index != 0 {
        fg_index
    } else if (config.layer_enable & GFX2D_LAYER_ENABLE_BACKGROUND) != 0 {
        bg_index
    } else {
        0
    };
    LAYER_COLORS[usize::from(index)]
}

fn write_font_glyph(dut: &mut Gfx2dPeripheralTestWrapper, glyph: u8, pixel: impl Fn(u8, u8) -> u8) {
    for row in 0..8u8 {
        for col in 0..8u8 {
            write_access_with_size(
                dut,
                font_addr(glyph, row, col),
                u32::from(pixel(col, row)),
                MEM_SIZE_BYTE,
            );
        }
    }
}

fn write_layer_char_map(dut: &mut Gfx2dPeripheralTestWrapper, layer: u32, glyph: u8) {
    for index in 0..4u32 {
        write_access_with_size(
            dut,
            gfx2d_char_map_layer_addr(layer) + index,
            u32::from(glyph),
            MEM_SIZE_BYTE,
        );
    }
}

fn setup_multilayer_pattern(dut: &mut Gfx2dPeripheralTestWrapper) {
    for (index, color) in LAYER_COLORS.iter().enumerate() {
        write_access(dut, palette_addr(index as u8), *color | 0xFF00_0000);
    }

    // Glyph 0 (background): opaque checkerboard of palette indices 0 and 1.
    write_font_glyph(
        dut,
        0,
        |col, row| {
            if ((col + row) & 1) != 0 {
                1
            } else {
                0
            }
        },
    );
    // Glyph 2 (foreground): left half palette index 2, right half transparent (0).
    write_font_glyph(dut, 2, |col, _row| if col < 4 { 2 } else { 0 });
    // Glyph 3 (UI): top half palette index 3, bottom half transparent (0).
    write_font_glyph(dut, 3, |_col, row| if row < 4 { 3 } else { 0 });

    write_layer_char_map(dut, 0, 0);
    write_layer_char_map(dut, 1, 2);
    write_layer_char_map(dut, 2, 3);
    // Layer-select 3 is reserved and must not alias the real layers.
    for index in 0..4u32 {
        write_access_with_size(dut, GFX2D_BASE_ADDR + 0x1C00 + index, 0x7F, MEM_SIZE_BYTE);
    }

    let config = LayerConfig::all_enabled();
    for layer in 0..3usize {
        write_access(
            dut,
            gfx2d_scroll_x_addr(layer as u32),
            u32::from(config.scroll_x[layer]),
        );
        write_access(
            dut,
            gfx2d_scroll_y_addr(layer as u32),
            u32::from(config.scroll_y[layer]),
        );
    }
    write_access(dut, GFX2D_LAYER_ENABLE_ADDR, config.layer_enable);
}

fn verify_active_pixels_matching_from_current_frame<F: Fn(u8, u8) -> u32>(
    dut: &mut Gfx2dPeripheralTestWrapper,
    start_cycle_in_frame: usize,
    active_pixels_to_check: usize,
    expected: F,
) {
    let mut checked = 0usize;

    for cycle_in_frame in start_cycle_in_frame..GFX2D_FRAME_CYCLES {
        let row = cycle_in_frame / GFX2D_H_TOTAL;
        let col = cycle_in_frame % GFX2D_H_TOTAL;

        if row < usize::from(GFX2D_ACTIVE_HEIGHT) && col < usize::from(GFX2D_ACTIVE_WIDTH) {
            assert_eq!(
                dut.video_de, 1,
                "expected active video while validating current frame"
            );
            assert_eq!(
                dut.video_rgb,
                expected(col as u8, row as u8),
                "unexpected pixel during same-frame validation at ({col}, {row})"
            );
            checked += 1;
            if checked == active_pixels_to_check {
                return;
            }
        }

        AlignedClock.tick(dut);
    }

    panic!(
        "timed out validating {active_pixels_to_check} active pixels before frame end starting at cycle {start_cycle_in_frame}"
    );
}

#[test]
fn test_gfx2d_layer_registers_reset_and_banked_mmio_decode() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);

        assert_eq!(
            read_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR),
            GFX2D_LAYER_ENABLE_RESET,
            "LAYER_ENABLE must reset to background-only"
        );
        for layer in 0..3u32 {
            assert_eq!(read_access(&mut dut, gfx2d_scroll_x_addr(layer)), 0);
            assert_eq!(read_access(&mut dut, gfx2d_scroll_y_addr(layer)), 0);
        }

        let scroll_x_values = [0x1111_2222u32, 0x3333_4444, 0x5555_6666];
        let scroll_y_values = [0x7777_8888u32, 0x9999_AAAA, 0xBBBB_CCCC];
        for layer in 0..3u32 {
            write_access(
                &mut dut,
                gfx2d_scroll_x_addr(layer),
                scroll_x_values[layer as usize],
            );
            write_access(
                &mut dut,
                gfx2d_scroll_y_addr(layer),
                scroll_y_values[layer as usize],
            );
        }
        for layer in 0..3u32 {
            assert_eq!(
                read_access(&mut dut, gfx2d_scroll_x_addr(layer)),
                scroll_x_values[layer as usize]
            );
            assert_eq!(
                read_access(&mut dut, gfx2d_scroll_y_addr(layer)),
                scroll_y_values[layer as usize]
            );
        }

        write_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR, u32::MAX);
        assert_eq!(
            read_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR),
            7,
            "LAYER_ENABLE must mask reserved bits [31:3]"
        );
        write_access_with_size(&mut dut, GFX2D_LAYER_ENABLE_ADDR, 0, MEM_SIZE_HALFWORD);
        assert_eq!(read_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR), 7);
        assert_eq!(
            read_access_with_size(&mut dut, GFX2D_LAYER_ENABLE_ADDR, MEM_SIZE_BYTE),
            0
        );

        // Display variant status/stride/reserved slots read zero and ignore writes.
        for offset in [0x000Cu32, 0x0014, 0x0018, 0x001C, 0x0100, 0x0140, 0x0FC0] {
            write_access(&mut dut, GFX2D_BASE_ADDR + offset, 0xDEAD_BEEF);
            assert_eq!(
                read_access(&mut dut, GFX2D_BASE_ADDR + offset),
                0,
                "reserved/unimplemented register at offset 0x{offset:04x} must read zero"
            );
        }
    });
}

#[test]
fn test_gfx2d_multilayer_composition_priority_transparency_and_disable() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        setup_multilayer_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        let config = LayerConfig::all_enabled();
        let pixels = capture_active_frame_pixels(&mut dut, 2);
        assert_rendered_pixels(
            &pixels,
            |x, y| multilayer_expected_pixel(&config, x, y),
            "all layers enabled",
        );

        let scenarios = [
            (
                3u32,
                "background+foreground",
                GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND,
            ),
            (1, "background only", GFX2D_LAYER_ENABLE_BACKGROUND),
            (0, "all layers disabled", 0),
            (
                2,
                "foreground only with transparent fallback",
                GFX2D_LAYER_ENABLE_FOREGROUND,
            ),
        ];

        for (mask, label, layer_enable) in scenarios {
            write_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR, layer_enable);
            let frame_config = LayerConfig {
                layer_enable: mask,
                ..LayerConfig::all_enabled()
            };
            let pixels = capture_active_frame_pixels(&mut dut, 2);
            assert_rendered_pixels(
                &pixels,
                |x, y| multilayer_expected_pixel(&frame_config, x, y),
                label,
            );
        }
    });
}

#[test]
fn test_gfx2d_layer_config_writes_are_frame_latched() {
    with_gfx2d_dut!(|dut| {
        reset(&mut dut);
        setup_multilayer_pattern(&mut dut);
        set_video_enable(&mut dut, true);

        let initial = LayerConfig::all_enabled();
        let baseline = capture_active_frame_pixels(&mut dut, 2);
        assert_rendered_pixels(
            &baseline,
            |x, y| multilayer_expected_pixel(&initial, x, y),
            "frame latch baseline",
        );

        wait_for_active_frame_start(&mut dut, 1);
        let elapsed_cycles = write_access(&mut dut, GFX2D_LAYER_ENABLE_ADDR, 3)
            + write_access(&mut dut, gfx2d_scroll_x_addr(1), 5)
            + write_access(&mut dut, gfx2d_scroll_y_addr(1), 6)
            + write_access(&mut dut, gfx2d_scroll_x_addr(2), 7)
            + write_access(&mut dut, gfx2d_scroll_y_addr(2), 8);

        verify_active_pixels_matching_from_current_frame(
            &mut dut,
            elapsed_cycles % GFX2D_FRAME_CYCLES,
            8,
            |x, y| multilayer_expected_pixel(&initial, x, y),
        );

        let next = LayerConfig {
            layer_enable: 3,
            scroll_x: [0, 5, 7],
            scroll_y: [0, 6, 8],
        };
        let pixels = capture_active_frame_pixels(&mut dut, 1);
        assert_rendered_pixels(
            &pixels,
            |x, y| multilayer_expected_pixel(&next, x, y),
            "frame after mid-frame layer config writes",
        );
    });
}

// ============================================================================
// Independent render_clk test harness
// ============================================================================

#[derive(Clone, Copy)]
struct ClockDomain {
    half: u64,
    next_toggle: u64,
    level: bool,
    running: bool,
}

impl ClockDomain {
    fn new(half: u64, next_toggle: u64) -> Self {
        Self {
            half,
            next_toggle,
            level: false,
            running: true,
        }
    }

    fn next_event(&self) -> u64 {
        if self.running {
            self.next_toggle
        } else {
            u64::MAX
        }
    }

    fn toggle(&mut self, time: u64) -> bool {
        self.level = !self.level;
        self.next_toggle = time.saturating_add(self.half);
        self.level
    }

    fn set_running(&mut self, running: bool, time: u64) -> RunAction {
        if running == self.running {
            return RunAction::Unchanged;
        }
        let action = if !running {
            if self.level {
                self.level = false;
                RunAction::DriveLow
            } else {
                RunAction::Unchanged
            }
        } else {
            self.level = false;
            self.next_toggle = time + self.half;
            RunAction::Restart
        };
        self.running = running;
        action
    }
}

enum RunAction {
    Unchanged,
    DriveLow,
    Restart,
}

/// Deterministic two-domain clock scheduler. `sys_clk` is tied to `video_clk`
/// (as in the baseline harness) but phase-shifted so it continues independently
/// when the video clock is stopped; `render_clk` toggles on its own half-period
/// schedule so tests can exercise arbitrary (including non-integer) ratios,
/// phase offsets, and stopped-clock behavior. Time is measured in arbitrary
/// integer units; only relative half-periods matter.
struct AsyncClocks {
    video_half: u64,
    time: u64,
    video: ClockDomain,
    sys: ClockDomain,
    render: ClockDomain,
}

impl AsyncClocks {
    fn new(video_half: u64, render_half: u64) -> Self {
        assert!(video_half > 0);
        assert!(render_half > 0);
        Self {
            video_half,
            time: 0,
            video: ClockDomain::new(video_half, video_half),
            // Keep sys_clk at the video period but phase-shifted so it continues
            // independently when the video clock is stopped in tests.
            sys: ClockDomain::new(video_half, (video_half / 2).max(1)),
            render: ClockDomain::new(render_half, render_half),
        }
    }

    fn advance_to(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, target: u64) {
        loop {
            let next_sys = self.sys.next_event();
            let next_video = self.video.next_event();
            let next_render = self.render.next_event();
            let next = next_sys.min(next_video).min(next_render);
            if next == u64::MAX || next > target {
                break;
            }

            self.time = next;
            if next_render <= next_sys && next_render <= next_video {
                let level = self.render.toggle(next);
                dut.render_clk = u8::from(level);
                dut.eval();
            } else if next_sys <= next_video {
                let level = self.sys.toggle(next);
                dut.sys_clk = u8::from(level);
                dut.eval();
            } else {
                let level = self.video.toggle(next);
                dut.video_clk = u8::from(level);
                dut.eval();
            }
        }
        self.time = target;
    }

    fn set_render_running(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, running: bool) {
        let time = self.time;
        match self.render.set_running(running, time) {
            RunAction::Unchanged => {}
            RunAction::DriveLow | RunAction::Restart => {
                dut.render_clk = 0;
                dut.eval();
            }
        }
    }

    fn set_video_running(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, running: bool) {
        let time = self.time;
        match self.video.set_running(running, time) {
            RunAction::Unchanged => {}
            RunAction::DriveLow | RunAction::Restart => {
                dut.video_clk = 0;
                dut.eval();
            }
        }
    }
}

impl ClockDriver for AsyncClocks {
    const ACCESS_TIMEOUT_CYCLES: usize = 1024;
    const FRAME_SCAN_MULTIPLIER: usize = 8;
    const RESET_CYCLES: usize = 16;
    const CLOCK_LABEL: &'static str = "async clocks";

    fn tick(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        // Advance through one full video clock period (rise + fall). If the
        // video clock is stopped this still advances time so render/system edges
        // can be stepped.
        let target = self.time + 2 * self.video_half;
        self.advance_to(dut, target);
    }
}

fn with_async_gfx2d(
    video_half: u64,
    render_half: u64,
    body: impl FnOnce(&mut Gfx2dPeripheralTestWrapper, &mut AsyncClocks),
) {
    with_gfx2d_dut!(|dut| {
        let mut clk = AsyncClocks::new(video_half, render_half);
        body(&mut dut, &mut clk);
    });
}

fn initialize_rendered_video<C: ClockDriver>(dut: &mut Gfx2dPeripheralTestWrapper, clk: &mut C) {
    clk.reset(dut);
    clk.load_test_pattern(dut);
    clk.set_video_enable(dut, true);
}

fn prepare_rendered_async_baseline(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    context: &str,
) {
    initialize_rendered_video(dut, clk);
    let baseline = clk.capture_active_frame_pixels(dut, 2);
    assert_rendered_pixels(&baseline, expected_pixel, context);
}

fn run_async_ratio_case(video_half: u64, render_half: u64, context: &str) {
    with_async_gfx2d(video_half, render_half, |dut, clk| {
        initialize_rendered_video(dut, clk);
        let pixels = clk.capture_active_frame_pixels(dut, 2);
        assert_rendered_pixels(&pixels, expected_pixel, context);

        clk.wait_for_active_frame_start(dut, 1);
        let timing = clk.capture_video_timing_from_current_active_cycle(dut);
        assert_video_timing_matches(&timing, context);
    });
}

fn boundary_write_cycle_from_active_anchor() -> usize {
    // Distance from the observed first active pixel (h=H_BACK_PORCH,
    // v=V_BACK_PORCH) to the next vblank_start (h=0 at the line after active).
    (usize::from(GFX2D_ACTIVE_HEIGHT) * GFX2D_H_TOTAL) - GFX2D_H_BACK_PORCH - 8
}

fn align_before_vblank_boundary<C: ClockDriver>(dut: &mut Gfx2dPeripheralTestWrapper, clk: &mut C) {
    // Align to an active frame start, then advance to just before the next
    // vblank_start/line-0 request boundary before writing a register.
    clk.wait_for_active_frame_start(dut, 1);
    clk.tick_n(dut, boundary_write_cycle_from_active_anchor());
}

#[derive(Clone, Copy)]
enum ResetReleaseOrder {
    VideoReleasesFirst,
    RenderReleasesFirst,
}

fn run_reset_ordering_scenario(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    order: ResetReleaseOrder,
) {
    clear_inputs(dut);
    dut.rst = 1;
    clk.tick_n(dut, 16);
    match order {
        ResetReleaseOrder::VideoReleasesFirst => clk.set_render_running(dut, false),
        ResetReleaseOrder::RenderReleasesFirst => clk.set_video_running(dut, false),
    }
    dut.rst = 0;
    clk.tick_n(dut, 16);
    if matches!(order, ResetReleaseOrder::RenderReleasesFirst) {
        clk.set_video_running(dut, true);
    }

    clk.wait_for_first_active_pixel(dut);
    let first_frame = clk.capture_active_frame_pixels_from_current(dut);
    let black_message = match order {
        ResetReleaseOrder::VideoReleasesFirst => {
            "stale line-buffer data must not be visible after video-domain reset release"
        }
        ResetReleaseOrder::RenderReleasesFirst => {
            "first frame after video reset must be black when render reset released first"
        }
    };
    assert!(frame_is_black(&first_frame), "{black_message}");

    if matches!(order, ResetReleaseOrder::VideoReleasesFirst) {
        clk.set_render_running(dut, true);
        clk.tick_n(dut, 16);
    }
    assert_eq!(clk.read_access(dut, GFX2D_SCROLL_X_ADDR), 0);
    assert_eq!(clk.read_access(dut, GFX2D_SCROLL_Y_ADDR), 0);
    assert_eq!(clk.read_access(dut, GFX2D_CONTROL_ADDR), 0);

    clk.set_video_enable(dut, true);
    let rendered = clk.capture_active_frame_pixels(dut, 2);
    let recovery_context = match order {
        ResetReleaseOrder::VideoReleasesFirst => "recovery after video-domain reset release first",
        ResetReleaseOrder::RenderReleasesFirst => {
            "recovery after render-domain reset release first"
        }
    };
    assert_rendered_pixels(&rendered, expected_pixel, recovery_context);
}

#[test]
fn test_gfx2d_async_fast_non_integer_render_clock_preserves_pixels_and_timing() {
    // video_half/render_half = 11/7 => ~1.57x render clock, non-integer ratio
    // with coprime periods so clock edges continuously drift in phase.
    run_async_ratio_case(11, 7, "fast async render clock");
}

#[test]
fn test_gfx2d_async_slower_render_clock_renders_pixels() {
    // video_half/render_half = 19/21 => ~0.90x render clock. Slower than video
    // but still fast enough to render each line within the scanout line period.
    run_async_ratio_case(19, 21, "slower async render clock");
}

#[test]
fn test_gfx2d_stopped_render_clock_outputs_black_with_unchanged_timing() {
    with_async_gfx2d(11, 7, |dut, clk| {
        prepare_rendered_async_baseline(dut, clk, "before stop");

        // Stop render_clk and let pending line-buffer contents drain/release.
        clk.set_render_running(dut, false);
        clk.tick_n(dut, GFX2D_FRAME_CYCLES * 3);

        clk.wait_for_active_frame_start(dut, 1);
        let mut black_pixels = 0usize;
        for _ in 0..GFX2D_FRAME_CYCLES {
            assert_eq!(dut.video_skip, 0, "video_skip must stay low");
            if dut.video_de == 1 {
                assert_eq!(
                    dut.video_rgb, 0,
                    "stopped render clock must output black on active pixels"
                );
                black_pixels += 1;
            } else {
                assert_eq!(dut.video_rgb, 0, "blanking must stay black");
            }
            clk.tick(dut);
        }
        assert_eq!(
            black_pixels,
            usize::from(GFX2D_ACTIVE_WIDTH) * usize::from(GFX2D_ACTIVE_HEIGHT),
            "active window must still contain all DE cycles while render clock is stopped"
        );

        clk.wait_for_active_frame_start(dut, 1);
        let timing = clk.capture_video_timing_from_current_active_cycle(dut);
        assert_video_timing_matches(&timing, "render clock stopped");
    });
}

#[test]
fn test_gfx2d_reset_ordering_across_async_clock_domains_is_safe() {
    with_async_gfx2d(11, 7, |dut, clk| {
        prepare_rendered_async_baseline(dut, clk, "pre-reset rendered frame");
        run_reset_ordering_scenario(dut, clk, ResetReleaseOrder::VideoReleasesFirst);
        run_reset_ordering_scenario(dut, clk, ResetReleaseOrder::RenderReleasesFirst);
    });
}

#[test]
fn test_gfx2d_scroll_write_near_vblank_boundary_is_frame_latched() {
    with_async_gfx2d(11, 7, |dut, clk| {
        prepare_rendered_async_baseline(dut, clk, "boundary baseline");

        align_before_vblank_boundary(dut, clk);
        clk.write_access(dut, GFX2D_SCROLL_X_ADDR, 1);

        // The frame immediately after the boundary may observe either the old or
        // new scroll value (normal CDC boundary uncertainty), but it must be a
        // complete frame with one consistent latched value.
        let boundary_frame = clk.capture_next_active_frame_pixels(dut);
        let matches_old = frame_matches(&boundary_frame, expected_pixel);
        let matches_new =
            frame_matches(&boundary_frame, |x, y| expected_scrolled_pixel(x, y, 1, 0));
        assert!(
            matches_old || matches_new,
            "frame crossing the vblank boundary must be fully old-scroll or fully new-scroll"
        );

        // The following frame must definitely observe the new scroll value.
        let next_frame = clk.capture_next_active_frame_pixels(dut);
        assert_rendered_pixels(
            &next_frame,
            |x, y| expected_scrolled_pixel(x, y, 1, 0),
            "post-boundary frame",
        );
    });
}

#[test]
fn test_gfx2d_enable_write_near_vblank_boundary_is_frame_latched() {
    with_async_gfx2d(11, 7, |dut, clk| {
        prepare_rendered_async_baseline(dut, clk, "enable boundary baseline");

        align_before_vblank_boundary(dut, clk);
        clk.set_video_enable(dut, false);

        let boundary_frame = clk.capture_next_active_frame_pixels(dut);
        let all_black = frame_is_black(&boundary_frame);
        let all_rendered = frame_matches(&boundary_frame, expected_pixel);
        assert!(
            all_black || all_rendered,
            "enable write near vblank boundary must gate a complete frame consistently"
        );

        let next_frame = clk.capture_next_active_frame_pixels(dut);
        assert!(
            frame_is_black(&next_frame),
            "frame after enable disable must be black"
        );

        clk.wait_for_active_frame_start(dut, 1);
        let timing = clk.capture_video_timing_from_current_active_cycle(dut);
        assert_video_timing_matches(&timing, "after boundary disable");
    });
}

#[test]
fn test_gfx2d_frame_index_snapshot_is_delayed_and_mmio_is_render_local() {
    with_async_gfx2d(11, 7, |dut, clk| {
        clk.reset(dut);
        clk.wait_for_active_frame_start(dut, 1);

        // Freeze scanout (video_clk) while sys_clk/render_clk keep running.
        clk.set_video_running(dut, false);
        clk.tick_n(dut, 32);

        // MMIO storage and responses are local to render_clk, so registers remain
        // fully accessible with the video clock stopped.
        let frozen_frame_index = clk.read_access(dut, GFX2D_FRAME_INDEX_ADDR);
        assert_eq!(
            clk.read_access(dut, GFX2D_FRAME_INDEX_ADDR),
            frozen_frame_index,
            "FRAME_INDEX shadow must remain stable while video_clk is stopped"
        );
        clk.write_access(dut, GFX2D_SCROLL_X_ADDR, 0x0000_1234);
        clk.write_access(dut, GFX2D_SCROLL_Y_ADDR, 0x0000_5678);
        assert_eq!(
            clk.read_access(dut, GFX2D_SCROLL_X_ADDR),
            0x0000_1234,
            "SCROLL_X must be accessible with video_clk stopped"
        );
        assert_eq!(
            clk.read_access(dut, GFX2D_SCROLL_Y_ADDR),
            0x0000_5678,
            "SCROLL_Y must be accessible with video_clk stopped"
        );
        clk.write_access(dut, GFX2D_CONTROL_ADDR, GFX2D_CONTROL_ENABLE);
        assert_eq!(
            clk.read_access(dut, GFX2D_CONTROL_ADDR),
            GFX2D_CONTROL_ENABLE,
            "CONTROL must be accessible with video_clk stopped"
        );

        // Resume video_clk for exactly the number of video posedges from the
        // active anchor to the next scanout frame_start increment, then stop.
        // The render-domain snapshot handshake has not yet captured the new count.
        let frame_start_cycle_from_anchor =
            GFX2D_FRAME_CYCLES - (GFX2D_V_BACK_PORCH * GFX2D_H_TOTAL + GFX2D_H_BACK_PORCH);
        clk.set_video_running(dut, true);
        clk.tick_n(dut, frame_start_cycle_from_anchor);
        clk.set_video_running(dut, false);
        clk.tick_n(dut, 32);
        assert_eq!(
            clk.read_access(dut, GFX2D_FRAME_INDEX_ADDR),
            frozen_frame_index,
            "FRAME_INDEX snapshot must lag the scanout frame_start event"
        );

        // Allow enough video cycles for the snapshot handshake to deliver the new
        // count, then verify the observable value catches up by exactly one.
        clk.set_video_running(dut, true);
        clk.tick_n(dut, 64);
        clk.set_video_running(dut, false);
        clk.tick_n(dut, 32);
        assert_eq!(
            clk.read_access(dut, GFX2D_FRAME_INDEX_ADDR),
            frozen_frame_index + 1,
            "FRAME_INDEX snapshot must eventually reflect the next scanout frame"
        );
    });
}
