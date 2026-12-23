use riscv_core::AsDynamicVerilatedModel;
use riscv_core::{create_gfx2d_peripheral_runtime, Gfx2dPeripheralTestWrapper};
use riscv_shared::bus::{gfx2d_control_addr, GFX2D_CONTROL_ENABLE};

const GFX2D_BASE_ADDR: u32 = 0x3000_0000;
const GFX2D_SCROLL_X_ADDR: u32 = GFX2D_BASE_ADDR;
const GFX2D_SCROLL_Y_ADDR: u32 = GFX2D_BASE_ADDR + 4;
const GFX2D_CONTROL_ADDR: u32 = gfx2d_control_addr();
const GFX2D_FRAME_INDEX_ADDR: u32 = GFX2D_BASE_ADDR + 12;
const GFX2D_CHAR_MAP_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x1000;
const GFX2D_FONT_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x2000;
const GFX2D_PALETTE_BASE_ADDR: u32 = GFX2D_BASE_ADDR + 0x6000;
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

macro_rules! clock_cycle {
    ($dut:expr) => {
        // Keep all domains phase-aligned in the baseline unit tests so bus
        // writes and raster progress are deterministic while still exercising
        // the CDC paths. Dedicated tests drive video_clk/render_clk with
        // independent schedules.
        $dut.sys_clk = 0;
        $dut.video_clk = 0;
        $dut.render_clk = 0;
        $dut.eval();
        $dut.sys_clk = 1;
        $dut.video_clk = 1;
        $dut.render_clk = 1;
        $dut.eval();
        $dut.sys_clk = 0;
        $dut.video_clk = 0;
        $dut.render_clk = 0;
        $dut.eval();
    };
}

fn reset(dut: &mut Gfx2dPeripheralTestWrapper) {
    dut.rst = 1;
    dut.mem_a_addr = 0;
    dut.mem_a_wdata = 0;
    dut.mem_a_we = 0;
    dut.mem_a_size = 0;
    dut.mem_a_valid = 0;
    dut.mem_d_ready = 0;

    for _ in 0..6 {
        clock_cycle!(dut);
    }

    dut.rst = 0;
    for _ in 0..6 {
        clock_cycle!(dut);
    }
}

fn wait_for_response(dut: &mut Gfx2dPeripheralTestWrapper, max_cycles: usize) -> usize {
    for elapsed_cycles in 0..max_cycles {
        if dut.mem_d_valid != 0 {
            return elapsed_cycles;
        }
        clock_cycle!(dut);
    }

    panic!("timed out waiting for gfx2d peripheral response");
}

fn write_access_with_size(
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
    clock_cycle!(dut);
    elapsed_cycles += 1;
    dut.mem_a_valid = 0;
    dut.mem_a_we = 0;
    dut.eval();

    elapsed_cycles += wait_for_response(dut, GFX2D_ACCESS_TIMEOUT_CYCLES);
    assert_eq!(
        dut.mem_d_rdata, 0,
        "writes should acknowledge with zero data"
    );

    dut.mem_d_ready = 1;
    clock_cycle!(dut);
    elapsed_cycles += 1;
    dut.mem_d_ready = 0;
    dut.eval();

    elapsed_cycles
}

fn write_access(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32, wdata: u32) -> usize {
    write_access_with_size(dut, addr, wdata, MEM_SIZE_WORD)
}

fn set_video_enable(dut: &mut Gfx2dPeripheralTestWrapper, enabled: bool) -> usize {
    write_access(
        dut,
        GFX2D_CONTROL_ADDR,
        if enabled { GFX2D_CONTROL_ENABLE } else { 0 },
    )
}

fn read_access_with_size(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32, size: u8) -> u32 {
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

    clock_cycle!(dut);
    dut.mem_a_valid = 0;
    dut.eval();

    wait_for_response(dut, GFX2D_ACCESS_TIMEOUT_CYCLES);
    let rdata = dut.mem_d_rdata;

    dut.mem_d_ready = 1;
    clock_cycle!(dut);
    dut.mem_d_ready = 0;
    dut.eval();

    rdata
}

fn read_access(dut: &mut Gfx2dPeripheralTestWrapper, addr: u32) -> u32 {
    read_access_with_size(dut, addr, MEM_SIZE_WORD)
}

fn font_addr(glyph: u8, row: u8, col: u8) -> u32 {
    GFX2D_FONT_BASE_ADDR + (u32::from(glyph) << 6) + (u32::from(row) << 3) + u32::from(col)
}

fn palette_addr(index: u8) -> u32 {
    GFX2D_PALETTE_BASE_ADDR + (u32::from(index) << 2)
}

fn load_test_pattern(dut: &mut Gfx2dPeripheralTestWrapper) {
    for (index, glyph) in GFX2D_CHAR_MAP.iter().enumerate() {
        write_access_with_size(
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
                write_access_with_size(
                    dut,
                    font_addr(glyph as u8, row as u8, col as u8),
                    palette_index,
                    MEM_SIZE_BYTE,
                );
            }
        }
    }

    write_access(dut, palette_addr(0), 0xAA00_0000);
    write_access(dut, palette_addr(1), 0x12FF_FFFF);
}

fn wait_for_active_frame_start(dut: &mut Gfx2dPeripheralTestWrapper, occurrence: usize) {
    let mut seen = 0;
    let mut saw_vsync_pulse = false;

    for _ in 0..(GFX2D_FRAME_CYCLES * 4) {
        clock_cycle!(dut);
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

    panic!("timed out waiting for active frame start occurrence {occurrence}");
}

fn wait_for_next_active_frame_start(dut: &mut Gfx2dPeripheralTestWrapper) {
    wait_for_active_frame_start(dut, 1);
}

fn capture_active_frame_pixels(
    dut: &mut Gfx2dPeripheralTestWrapper,
    occurrence: usize,
) -> Vec<u32> {
    let width = usize::from(GFX2D_ACTIVE_WIDTH);
    let height = usize::from(GFX2D_ACTIVE_HEIGHT);
    let mut pixels = Vec::with_capacity(width * height);

    wait_for_active_frame_start(dut, occurrence);

    for row in 0..height {
        for col in 0..width {
            assert_eq!(
                dut.video_de, 1,
                "expected active video at raster coordinate ({col}, {row})"
            );
            pixels.push(dut.video_rgb);

            if col + 1 != width {
                clock_cycle!(dut);
            }
        }

        if row + 1 != height {
            clock_cycle!(dut);
            for _ in 0..GFX2D_H_TOTAL {
                if dut.video_de == 1 {
                    break;
                }
                clock_cycle!(dut);
            }

            assert_eq!(
                dut.video_de,
                1,
                "timed out waiting for active video on row {}",
                row + 1
            );
        }
    }

    pixels
}

fn capture_frame_de_mask(dut: &mut Gfx2dPeripheralTestWrapper, occurrence: usize) -> Vec<bool> {
    let mut de_mask = Vec::with_capacity(GFX2D_FRAME_CYCLES);

    wait_for_active_frame_start(dut, occurrence);

    for _ in 0..GFX2D_FRAME_CYCLES {
        de_mask.push(dut.video_de == 1);
        clock_cycle!(dut);
    }

    de_mask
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

fn capture_video_timing_from_current_active_cycle(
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
        clock_cycle!(dut);
    }

    samples
}

fn capture_video_frame_timing(
    dut: &mut Gfx2dPeripheralTestWrapper,
    occurrence: usize,
) -> Vec<VideoTimingSample> {
    wait_for_active_frame_start(dut, occurrence);
    capture_video_timing_from_current_active_cycle(dut)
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

fn verify_active_pixels_from_current_frame(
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

        clock_cycle!(dut);
    }

    panic!(
        "timed out validating {active_pixels_to_check} active pixels before frame end starting at cycle {start_cycle_in_frame}"
    );
}

fn verify_black_active_pixels_from_current_frame(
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

        clock_cycle!(dut);
    }

    panic!(
        "timed out validating {active_pixels_to_check} black active pixels before frame end starting at cycle {start_cycle_in_frame}"
    );
}

#[test]
fn test_gfx2d_scroll_registers_reset_low_and_read_back() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

    reset(&mut dut);

    assert_eq!(read_access(&mut dut, GFX2D_SCROLL_X_ADDR), 0);
    assert_eq!(read_access(&mut dut, GFX2D_SCROLL_Y_ADDR), 0);
}

#[test]
fn test_gfx2d_control_register_reset_low_and_read_back() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

#[test]
fn test_gfx2d_video_timing_matches_wrapper_geometry_from_reset() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
        clock_cycle!(&mut dut);
        cycles_until_first_active += 1;
        assert!(
            cycles_until_first_active < GFX2D_FRAME_CYCLES,
            "timed out waiting for the first active video after reset"
        );
    }

    let frame = capture_video_timing_from_current_active_cycle(&mut dut);
    for (cycle_in_frame, sample) in frame.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame}"
        );
    }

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
}

#[test]
fn test_gfx2d_first_active_frame_is_underrun_black_with_unchanged_timing() {
    // Line requests start at vblank_start (after the first active frame), so
    // the very first active frame after reset has no committed line-buffer
    // lines and must show black underrun output while DE/HS/VS timing stays
    // identical to the characterized raster timing.
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

    reset(&mut dut);

    let mut cycles_until_first_active = 0usize;
    while dut.video_de == 0 {
        assert_eq!(
            dut.video_rgb, 0,
            "video_rgb must stay black before first active"
        );
        clock_cycle!(&mut dut);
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
        clock_cycle!(&mut dut);
    }

    for (cycle_in_frame, sample) in samples.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "underrun frame timing mismatch at frame cycle {cycle_in_frame}"
        );
    }
}

#[test]
fn test_gfx2d_control_enable_does_not_change_video_timing() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

#[test]
fn test_gfx2d_bus_writes_change_rendered_scroll_output() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

    reset(&mut dut);
    load_test_pattern(&mut dut);
    set_video_enable(&mut dut, true);

    let baseline_pixels = capture_active_frame_pixels(&mut dut, 2);
    for y in 0..GFX2D_ACTIVE_HEIGHT {
        for x in 0..GFX2D_ACTIVE_WIDTH {
            assert_eq!(
                active_frame_pixel(&baseline_pixels, x, y),
                expected_pixel(x, y),
                "unexpected baseline pixel at ({x}, {y})"
            );
        }
    }

    wait_for_active_frame_start(&mut dut, 1);
    let elapsed_cycles = write_access(&mut dut, GFX2D_SCROLL_X_ADDR, 1)
        + write_access(&mut dut, GFX2D_SCROLL_Y_ADDR, 1);

    verify_active_pixels_from_current_frame(&mut dut, elapsed_cycles % GFX2D_FRAME_CYCLES, 8, 0, 0);
    assert_eq!(read_access(&mut dut, GFX2D_SCROLL_X_ADDR), 1);
    assert_eq!(read_access(&mut dut, GFX2D_SCROLL_Y_ADDR), 1);

    let pixels = capture_active_frame_pixels(&mut dut, 1);
    for y in 0..GFX2D_ACTIVE_HEIGHT {
        for x in 0..GFX2D_ACTIVE_WIDTH {
            assert_eq!(
                active_frame_pixel(&pixels, x, y),
                expected_scrolled_pixel(x, y, 1, 1),
                "unexpected pixel at ({x}, {y}) after frame-latched scroll update"
            );
        }
    }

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
        for y in 0..GFX2D_ACTIVE_HEIGHT {
            for x in 0..GFX2D_ACTIVE_WIDTH {
                assert_eq!(
                    active_frame_pixel(&pixels, x, y),
                    expected_scrolled_pixel(x, y, scroll_x, scroll_y),
                    "unexpected pixel at ({x}, {y}) with scroll_x={scroll_x} scroll_y={scroll_y}"
                );
            }
        }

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
            clock_cycle!(dut);
        }

        assert!(observed_blanking, "expected blanking interval");
        assert!(saw_hsync_pulse, "expected horizontal sync pulse");
        assert!(saw_vsync_pulse, "expected vertical sync pulse");
        assert_eq!(dut.video_skip, 0, "video_skip should stay low");
    }
}

#[test]
fn test_gfx2d_first_rendered_frame_matches_legacy_aligned_pixel_expectations() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

#[test]
fn test_gfx2d_first_enabled_frame_primes_tile_zero_after_reset() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

    reset(&mut dut);
    load_test_pattern(&mut dut);

    // Start enabling video at the beginning of an active frame so the enable
    // latches at the following vblank and the next active frame is the first
    // rendered frame after reset.
    wait_for_active_frame_start(&mut dut, 1);
    set_video_enable(&mut dut, true);
    let pixels = capture_active_frame_pixels(&mut dut, 1);

    for y in 0..GFX2D_ACTIVE_HEIGHT {
        for x in 0..GFX2D_ACTIVE_WIDTH {
            assert_eq!(
                active_frame_pixel(&pixels, x, y),
                expected_pixel(x, y),
                "unexpected first enabled frame pixel at ({x}, {y})"
            );
        }
    }
}

#[test]
fn test_gfx2d_video_disable_forces_black_active_pixels_without_changing_de_timing() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

    reset(&mut dut);
    load_test_pattern(&mut dut);

    let reset_disabled_pixels = capture_active_frame_pixels(&mut dut, 2);
    assert!(
        reset_disabled_pixels.iter().all(|&pixel| pixel == 0),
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
    verify_active_pixels_from_current_frame(&mut dut, elapsed_cycles % GFX2D_FRAME_CYCLES, 8, 0, 0);
    assert_eq!(read_access(&mut dut, GFX2D_CONTROL_ADDR), 0);

    let disabled_pixels = capture_active_frame_pixels(&mut dut, 2);
    let disabled_de_mask = capture_frame_de_mask(&mut dut, 1);
    assert!(
        disabled_pixels.iter().all(|&pixel| pixel == 0),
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
    verify_black_active_pixels_from_current_frame(&mut dut, elapsed_cycles % GFX2D_FRAME_CYCLES, 8);
    assert_eq!(
        read_access(&mut dut, GFX2D_CONTROL_ADDR),
        GFX2D_CONTROL_ENABLE
    );

    let reenabled_pixels = capture_active_frame_pixels(&mut dut, 1);
    assert!(
        reenabled_pixels.iter().any(|&pixel| pixel != 0),
        "re-enabling video must restore active pixels on the next frame"
    );
}

#[test]
fn test_gfx2d_subword_mmio_accesses_are_ignored() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

#[test]
fn test_gfx2d_ram_windows_are_write_only() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

#[test]
fn test_gfx2d_frame_index_advances_once_per_frame() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");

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
}

// ============================================================================
// Independent render_clk test harness
// ============================================================================

/// Deterministic two-domain clock scheduler. `sys_clk` is tied to `video_clk`
/// (as in the baseline harness); `render_clk` toggles on its own half-period
/// schedule so tests can exercise arbitrary (including non-integer) ratios,
/// phase offsets, and stopped-clock behavior. Time is measured in arbitrary
/// integer units; only relative half-periods matter.
struct AsyncClocks {
    video_half: u64,
    render_half: u64,
    sys_half: u64,
    time: u64,
    next_video_toggle: u64,
    next_render_toggle: u64,
    next_sys_toggle: u64,
    video_level: bool,
    render_level: bool,
    sys_level: bool,
    video_running: bool,
    render_running: bool,
    sys_running: bool,
}

impl AsyncClocks {
    fn new(video_half: u64, render_half: u64) -> Self {
        assert!(video_half > 0);
        assert!(render_half > 0);
        let sys_half = video_half;
        // Keep sys_clk at the video period but phase-shifted so it continues
        // independently when the video clock is stopped in tests.
        let next_sys_toggle = (video_half / 2).max(1);
        Self {
            video_half,
            render_half,
            sys_half,
            time: 0,
            next_video_toggle: video_half,
            next_render_toggle: render_half,
            next_sys_toggle,
            video_level: false,
            render_level: false,
            sys_level: false,
            video_running: true,
            render_running: true,
            sys_running: true,
        }
    }

    fn advance_to(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, target: u64) {
        loop {
            let next_sys = if self.sys_running {
                self.next_sys_toggle
            } else {
                u64::MAX
            };
            let next_video = if self.video_running {
                self.next_video_toggle
            } else {
                u64::MAX
            };
            let next_render = if self.render_running {
                self.next_render_toggle
            } else {
                u64::MAX
            };
            let next = next_sys.min(next_video).min(next_render);
            if next == u64::MAX || next > target {
                break;
            }

            self.time = next;
            if next_render <= next_sys && next_render <= next_video {
                self.render_level = !self.render_level;
                dut.render_clk = u8::from(self.render_level);
                self.next_render_toggle = next.saturating_add(self.render_half);
                dut.eval();
            } else if next_sys <= next_video {
                self.sys_level = !self.sys_level;
                dut.sys_clk = u8::from(self.sys_level);
                self.next_sys_toggle = next.saturating_add(self.sys_half);
                dut.eval();
            } else {
                self.video_level = !self.video_level;
                dut.video_clk = u8::from(self.video_level);
                self.next_video_toggle = next.saturating_add(self.video_half);
                dut.eval();
            }
        }
        self.time = target;
    }

    /// Advance through one full video clock period (rise + fall). If the video
    /// clock is stopped this still advances time so render/system edges can be
    /// stepped.
    fn tick_video_period(&mut self, dut: &mut Gfx2dPeripheralTestWrapper) {
        let target = self.time + 2 * self.video_half;
        self.advance_to(dut, target);
    }

    fn set_render_running(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, running: bool) {
        if running == self.render_running {
            return;
        }
        if !running {
            if self.render_level {
                self.render_level = false;
                dut.render_clk = 0;
                dut.eval();
            }
        } else {
            self.render_level = false;
            dut.render_clk = 0;
            dut.eval();
            self.next_render_toggle = self.time + self.render_half;
        }
        self.render_running = running;
    }

    fn set_video_running(&mut self, dut: &mut Gfx2dPeripheralTestWrapper, running: bool) {
        if running == self.video_running {
            return;
        }
        if !running {
            if self.video_level {
                self.video_level = false;
                dut.video_clk = 0;
                dut.eval();
            }
        } else {
            self.video_level = false;
            dut.video_clk = 0;
            dut.eval();
            self.next_video_toggle = self.time + self.video_half;
        }
        self.video_running = running;
    }
}

fn async_clear_inputs(dut: &mut Gfx2dPeripheralTestWrapper) {
    dut.mem_a_addr = 0;
    dut.mem_a_wdata = 0;
    dut.mem_a_we = 0;
    dut.mem_a_size = 0;
    dut.mem_a_valid = 0;
    dut.mem_d_ready = 0;
}

fn async_reset_with(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    reset_cycles: usize,
    release_cycles: usize,
) {
    async_clear_inputs(dut);
    dut.rst = 1;
    for _ in 0..reset_cycles {
        clk.tick_video_period(dut);
    }
    dut.rst = 0;
    for _ in 0..release_cycles {
        clk.tick_video_period(dut);
    }
}

fn async_reset(dut: &mut Gfx2dPeripheralTestWrapper, clk: &mut AsyncClocks) {
    async_reset_with(dut, clk, 16, 16);
}

fn async_wait_for_response(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    max_cycles: usize,
) -> usize {
    for elapsed_cycles in 0..max_cycles {
        if dut.mem_d_valid != 0 {
            return elapsed_cycles;
        }
        clk.tick_video_period(dut);
    }
    panic!("timed out waiting for gfx2d peripheral response (async clocks)");
}

const ASYNC_ACCESS_TIMEOUT_CYCLES: usize = 1024;

fn async_write_access_with_size(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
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
    clk.tick_video_period(dut);
    elapsed_cycles += 1;
    dut.mem_a_valid = 0;
    dut.mem_a_we = 0;
    dut.eval();

    elapsed_cycles += async_wait_for_response(dut, clk, ASYNC_ACCESS_TIMEOUT_CYCLES);
    assert_eq!(
        dut.mem_d_rdata, 0,
        "writes should acknowledge with zero data"
    );

    dut.mem_d_ready = 1;
    clk.tick_video_period(dut);
    elapsed_cycles += 1;
    dut.mem_d_ready = 0;
    dut.eval();
    elapsed_cycles
}

fn async_write_access(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    addr: u32,
    wdata: u32,
) -> usize {
    async_write_access_with_size(dut, clk, addr, wdata, MEM_SIZE_WORD)
}

fn async_read_access_with_size(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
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

    clk.tick_video_period(dut);
    dut.mem_a_valid = 0;
    dut.eval();

    async_wait_for_response(dut, clk, ASYNC_ACCESS_TIMEOUT_CYCLES);
    let rdata = dut.mem_d_rdata;
    dut.mem_d_ready = 1;
    clk.tick_video_period(dut);
    dut.mem_d_ready = 0;
    dut.eval();
    rdata
}

fn async_read_access(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    addr: u32,
) -> u32 {
    async_read_access_with_size(dut, clk, addr, MEM_SIZE_WORD)
}

fn async_load_test_pattern(dut: &mut Gfx2dPeripheralTestWrapper, clk: &mut AsyncClocks) {
    for (index, glyph) in GFX2D_CHAR_MAP.iter().enumerate() {
        async_write_access_with_size(
            dut,
            clk,
            GFX2D_CHAR_MAP_BASE_ADDR + u32::try_from(index).unwrap(),
            u32::from(*glyph),
            MEM_SIZE_BYTE,
        );
    }

    for (glyph, rows) in GFX2D_FONT_ROWS.iter().enumerate() {
        for (row, bits) in rows.iter().enumerate() {
            for col in 0..8 {
                let palette_index = u32::from(((bits >> (7 - col)) & 1) != 0);
                async_write_access_with_size(
                    dut,
                    clk,
                    font_addr(glyph as u8, row as u8, col as u8),
                    palette_index,
                    MEM_SIZE_BYTE,
                );
            }
        }
    }

    async_write_access(dut, clk, palette_addr(0), 0xAA00_0000);
    async_write_access(dut, clk, palette_addr(1), 0x12FF_FFFF);
}

fn async_set_video_enable(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    enabled: bool,
) -> usize {
    async_write_access(
        dut,
        clk,
        GFX2D_CONTROL_ADDR,
        if enabled { GFX2D_CONTROL_ENABLE } else { 0 },
    )
}

fn async_wait_for_active_frame_start(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    occurrence: usize,
) {
    let mut seen = 0;
    let mut saw_vsync_pulse = false;

    for _ in 0..(GFX2D_FRAME_CYCLES * 8) {
        clk.tick_video_period(dut);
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

    panic!("timed out waiting for active frame start occurrence {occurrence} (async clocks)");
}

fn async_capture_active_frame_pixels_from_current(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
) -> Vec<u32> {
    let width = usize::from(GFX2D_ACTIVE_WIDTH);
    let height = usize::from(GFX2D_ACTIVE_HEIGHT);
    let mut pixels = Vec::with_capacity(width * height);

    for row in 0..height {
        for col in 0..width {
            assert_eq!(
                dut.video_de, 1,
                "expected active video at raster coordinate ({col}, {row}) (async clocks)"
            );
            pixels.push(dut.video_rgb);

            if col + 1 != width {
                clk.tick_video_period(dut);
            }
        }

        if row + 1 != height {
            clk.tick_video_period(dut);
            for _ in 0..GFX2D_H_TOTAL {
                if dut.video_de == 1 {
                    break;
                }
                clk.tick_video_period(dut);
            }
            assert_eq!(
                dut.video_de,
                1,
                "timed out waiting for active video on row {} (async clocks)",
                row + 1
            );
        }
    }

    pixels
}

fn async_capture_active_frame_pixels(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
    occurrence: usize,
) -> Vec<u32> {
    async_wait_for_active_frame_start(dut, clk, occurrence);
    async_capture_active_frame_pixels_from_current(dut, clk)
}

fn async_wait_for_first_active_pixel(dut: &mut Gfx2dPeripheralTestWrapper, clk: &mut AsyncClocks) {
    for _ in 0..(GFX2D_FRAME_CYCLES * 4) {
        if dut.video_de == 1 {
            return;
        }
        clk.tick_video_period(dut);
    }
    panic!("timed out waiting for first active video after reset (async clocks)");
}

fn async_capture_video_timing_from_current_active_cycle(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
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
        clk.tick_video_period(dut);
    }

    samples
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
fn test_gfx2d_async_fast_non_integer_render_clock_preserves_pixels_and_timing() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    // video_half/render_half = 11/7 => ~1.57x render clock, non-integer ratio
    // with coprime periods so clock edges continuously drift in phase.
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);

    let pixels = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&pixels, expected_pixel, "fast async render clock");

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    let timing = async_capture_video_timing_from_current_active_cycle(&mut dut, &mut clk);
    for (cycle_in_frame, sample) in timing.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame} (fast async render clock)"
        );
    }
}

#[test]
fn test_gfx2d_async_slower_render_clock_renders_pixels() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    // video_half/render_half = 19/21 => ~0.90x render clock. Slower than video
    // but still fast enough to render each line within the scanout line period.
    let mut clk = AsyncClocks::new(19, 21);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);

    let pixels = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&pixels, expected_pixel, "slower async render clock");

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    let timing = async_capture_video_timing_from_current_active_cycle(&mut dut, &mut clk);
    for (cycle_in_frame, sample) in timing.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame} (slower async render clock)"
        );
    }
}

#[test]
fn test_gfx2d_stopped_render_clock_outputs_black_with_unchanged_timing() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);

    // Verify rendering works before stopping the render clock.
    let rendered = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&rendered, expected_pixel, "before stop");

    // Stop render_clk and let pending line-buffer contents drain/release.
    clk.set_render_running(&mut dut, false);
    for _ in 0..(GFX2D_FRAME_CYCLES * 3) {
        clk.tick_video_period(&mut dut);
    }

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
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
        clk.tick_video_period(&mut dut);
    }
    assert_eq!(
        black_pixels,
        usize::from(GFX2D_ACTIVE_WIDTH) * usize::from(GFX2D_ACTIVE_HEIGHT),
        "active window must still contain all DE cycles while render clock is stopped"
    );

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    let timing = async_capture_video_timing_from_current_active_cycle(&mut dut, &mut clk);
    for (cycle_in_frame, sample) in timing.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame} (render clock stopped)"
        );
    }
}

fn async_capture_next_active_frame_pixels(
    dut: &mut Gfx2dPeripheralTestWrapper,
    clk: &mut AsyncClocks,
) -> Vec<u32> {
    async_wait_for_active_frame_start(dut, clk, 1);
    async_capture_active_frame_pixels_from_current(dut, clk)
}

#[test]
fn test_gfx2d_reset_ordering_across_async_clock_domains_is_safe() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);
    let rendered_before = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&rendered_before, expected_pixel, "pre-reset rendered frame");

    // Scenario A: video reset releases while the render clock/reset are held.
    async_clear_inputs(&mut dut);
    dut.rst = 1;
    for _ in 0..16 {
        clk.tick_video_period(&mut dut);
    }
    clk.set_render_running(&mut dut, false);
    dut.rst = 0;
    for _ in 0..16 {
        clk.tick_video_period(&mut dut);
    }

    async_wait_for_first_active_pixel(&mut dut, &mut clk);
    let first_frame_video_first =
        async_capture_active_frame_pixels_from_current(&mut dut, &mut clk);
    assert!(
        first_frame_video_first.iter().all(|&pixel| pixel == 0),
        "stale line-buffer data must not be visible after video-domain reset release"
    );

    clk.set_render_running(&mut dut, true);
    for _ in 0..16 {
        clk.tick_video_period(&mut dut);
    }
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_X_ADDR),
        0
    );
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_Y_ADDR),
        0
    );
    assert_eq!(async_read_access(&mut dut, &mut clk, GFX2D_CONTROL_ADDR), 0);

    async_set_video_enable(&mut dut, &mut clk, true);
    let rendered_after_video_first = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(
        &rendered_after_video_first,
        expected_pixel,
        "recovery after video-domain reset release first",
    );

    // Scenario B: render reset releases while the video clock/reset are held.
    async_clear_inputs(&mut dut);
    dut.rst = 1;
    for _ in 0..16 {
        clk.tick_video_period(&mut dut);
    }
    clk.set_video_running(&mut dut, false);
    dut.rst = 0;
    for _ in 0..16 {
        clk.tick_video_period(&mut dut);
    }
    clk.set_video_running(&mut dut, true);

    async_wait_for_first_active_pixel(&mut dut, &mut clk);
    let first_frame_render_first =
        async_capture_active_frame_pixels_from_current(&mut dut, &mut clk);
    assert!(
        first_frame_render_first.iter().all(|&pixel| pixel == 0),
        "first frame after video reset must be black when render reset released first"
    );
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_X_ADDR),
        0
    );
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_Y_ADDR),
        0
    );
    assert_eq!(async_read_access(&mut dut, &mut clk, GFX2D_CONTROL_ADDR), 0);

    async_set_video_enable(&mut dut, &mut clk, true);
    let rendered_after_render_first = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(
        &rendered_after_render_first,
        expected_pixel,
        "recovery after render-domain reset release first",
    );
}

fn boundary_write_cycle_from_active_anchor() -> usize {
    // Distance from the observed first active pixel (h=H_BACK_PORCH,
    // v=V_BACK_PORCH) to the next vblank_start (h=0 at the line after active).
    (usize::from(GFX2D_ACTIVE_HEIGHT) * GFX2D_H_TOTAL) - GFX2D_H_BACK_PORCH - 8
}

#[test]
fn test_gfx2d_scroll_write_near_vblank_boundary_is_frame_latched() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);
    let baseline = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&baseline, expected_pixel, "boundary baseline");

    // Align to an active frame start, then advance to just before the next
    // vblank_start/line-0 request boundary before writing SCROLL_X.
    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    for _ in 0..boundary_write_cycle_from_active_anchor() {
        clk.tick_video_period(&mut dut);
    }
    async_write_access(&mut dut, &mut clk, GFX2D_SCROLL_X_ADDR, 1);

    // The frame immediately after the boundary may observe either the old or
    // new scroll value (normal CDC boundary uncertainty), but it must be a
    // complete frame with one consistent latched value.
    let boundary_frame = async_capture_next_active_frame_pixels(&mut dut, &mut clk);
    let matches_old = boundary_frame.iter().enumerate().all(|(index, &pixel)| {
        let x = (index % usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        let y = (index / usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        pixel == expected_pixel(x, y)
    });
    let matches_new = boundary_frame.iter().enumerate().all(|(index, &pixel)| {
        let x = (index % usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        let y = (index / usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        pixel == expected_scrolled_pixel(x, y, 1, 0)
    });
    assert!(
        matches_old || matches_new,
        "frame crossing the vblank boundary must be fully old-scroll or fully new-scroll"
    );

    // The following frame must definitely observe the new scroll value.
    let next_frame = async_capture_next_active_frame_pixels(&mut dut, &mut clk);
    assert_rendered_pixels(
        &next_frame,
        |x, y| expected_scrolled_pixel(x, y, 1, 0),
        "post-boundary frame",
    );
}

#[test]
fn test_gfx2d_enable_write_near_vblank_boundary_is_frame_latched() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_load_test_pattern(&mut dut, &mut clk);
    async_set_video_enable(&mut dut, &mut clk, true);
    let baseline = async_capture_active_frame_pixels(&mut dut, &mut clk, 2);
    assert_rendered_pixels(&baseline, expected_pixel, "enable boundary baseline");

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    for _ in 0..boundary_write_cycle_from_active_anchor() {
        clk.tick_video_period(&mut dut);
    }
    async_set_video_enable(&mut dut, &mut clk, false);

    let boundary_frame = async_capture_next_active_frame_pixels(&mut dut, &mut clk);
    let all_black = boundary_frame.iter().all(|&pixel| pixel == 0);
    let all_rendered = boundary_frame.iter().enumerate().all(|(index, &pixel)| {
        let x = (index % usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        let y = (index / usize::from(GFX2D_ACTIVE_WIDTH)) as u8;
        pixel == expected_pixel(x, y)
    });
    assert!(
        all_black || all_rendered,
        "enable write near vblank boundary must gate a complete frame consistently"
    );

    let next_frame = async_capture_next_active_frame_pixels(&mut dut, &mut clk);
    assert!(
        next_frame.iter().all(|&pixel| pixel == 0),
        "frame after enable disable must be black"
    );

    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);
    let timing = async_capture_video_timing_from_current_active_cycle(&mut dut, &mut clk);
    for (cycle_in_frame, sample) in timing.iter().enumerate() {
        assert_eq!(
            *sample,
            expected_video_timing(cycle_in_frame),
            "unexpected video timing at frame cycle {cycle_in_frame} after boundary disable"
        );
    }
}

#[test]
fn test_gfx2d_frame_index_snapshot_is_delayed_and_mmio_is_render_local() {
    let runtime = create_gfx2d_peripheral_runtime().expect("Failed to create gfx2d runtime");
    let mut dut = runtime
        .create_model_simple::<Gfx2dPeripheralTestWrapper>()
        .expect("Failed to create gfx2d model");
    let mut clk = AsyncClocks::new(11, 7);

    async_reset(&mut dut, &mut clk);
    async_wait_for_active_frame_start(&mut dut, &mut clk, 1);

    // Freeze scanout (video_clk) while sys_clk/render_clk keep running.
    clk.set_video_running(&mut dut, false);
    for _ in 0..32 {
        clk.tick_video_period(&mut dut);
    }

    // MMIO storage and responses are local to render_clk, so registers remain
    // fully accessible with the video clock stopped.
    let frozen_frame_index = async_read_access(&mut dut, &mut clk, GFX2D_FRAME_INDEX_ADDR);
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_FRAME_INDEX_ADDR),
        frozen_frame_index,
        "FRAME_INDEX shadow must remain stable while video_clk is stopped"
    );
    async_write_access(&mut dut, &mut clk, GFX2D_SCROLL_X_ADDR, 0x0000_1234);
    async_write_access(&mut dut, &mut clk, GFX2D_SCROLL_Y_ADDR, 0x0000_5678);
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_X_ADDR),
        0x0000_1234,
        "SCROLL_X must be accessible with video_clk stopped"
    );
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_SCROLL_Y_ADDR),
        0x0000_5678,
        "SCROLL_Y must be accessible with video_clk stopped"
    );
    async_write_access(&mut dut, &mut clk, GFX2D_CONTROL_ADDR, GFX2D_CONTROL_ENABLE);
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_CONTROL_ADDR),
        GFX2D_CONTROL_ENABLE,
        "CONTROL must be accessible with video_clk stopped"
    );

    // Resume video_clk for exactly the number of video posedges from the
    // active anchor to the next scanout frame_start increment, then stop.
    // The render-domain snapshot handshake has not yet captured the new count.
    let frame_start_cycle_from_anchor =
        GFX2D_FRAME_CYCLES - (GFX2D_V_BACK_PORCH * GFX2D_H_TOTAL + GFX2D_H_BACK_PORCH);
    clk.set_video_running(&mut dut, true);
    for _ in 0..frame_start_cycle_from_anchor {
        clk.tick_video_period(&mut dut);
    }
    clk.set_video_running(&mut dut, false);
    for _ in 0..32 {
        clk.tick_video_period(&mut dut);
    }
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_FRAME_INDEX_ADDR),
        frozen_frame_index,
        "FRAME_INDEX snapshot must lag the scanout frame_start event"
    );

    // Allow enough video cycles for the snapshot handshake to deliver the new
    // count, then verify the observable value catches up by exactly one.
    clk.set_video_running(&mut dut, true);
    for _ in 0..64 {
        clk.tick_video_period(&mut dut);
    }
    clk.set_video_running(&mut dut, false);
    for _ in 0..32 {
        clk.tick_video_period(&mut dut);
    }
    assert_eq!(
        async_read_access(&mut dut, &mut clk, GFX2D_FRAME_INDEX_ADDR),
        frozen_frame_index + 1,
        "FRAME_INDEX snapshot must eventually reflect the next scanout frame"
    );
}
