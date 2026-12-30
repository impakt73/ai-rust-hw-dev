#![no_std]
#![no_main]

// End-to-end iCE Pi Zero hardware test for the GFX2D framebuffer peripheral.
// FRAME_INDEX and status are treated relative to the observed baseline so the
// program also works across repeated fpga-host CPU-only resets, which do not
// reset the peripheral.

mod common;

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use riscv_rt::entry;
use riscv_shared::bus::{
    gfx2d_frame_index_addr, gfx2d_framebuffer_base_addr, gfx2d_framebuffer_start_addr,
    gfx2d_framebuffer_status_addr, gfx2d_framebuffer_stride_addr, gfx2d_layer_enable_addr,
    gfx2d_scroll_x_addr, gfx2d_scroll_y_addr, is_valid_icepi_zero_sdram_range, GFX2D_BASE,
    GFX2D_CHAR_MAP_OFFSET, GFX2D_FONT_OFFSET, GFX2D_FRAMEBUFFER_START_TRIGGER,
    GFX2D_FRAMEBUFFER_STATUS_BUSY, GFX2D_FRAMEBUFFER_STATUS_DONE, GFX2D_FRAMEBUFFER_STATUS_ERROR,
    GFX2D_LAYER_ENABLE_BACKGROUND, GFX2D_PALETTE_OFFSET, ICEPI_ZERO_SDRAM_BASE,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    common::default_panic_handler(_info)
}

const ACTIVE_WIDTH: u32 = 256;
const ACTIVE_HEIGHT: u32 = 224;
const TILE_COLUMNS: u32 = 32;
const TILE_ROWS: u32 = 32;
const MIN_STRIDE: u32 = ACTIVE_WIDTH * 4;
const PADDING_SENTINEL: u32 = 0xDEAD_BEEF;
const GLYPH_COUNT: u8 = 6;
const POLL_LIMIT: usize = 2_000_000;

const GFX2D_SCROLL_X_ADDR: u32 = gfx2d_scroll_x_addr(0);
const GFX2D_SCROLL_Y_ADDR: u32 = gfx2d_scroll_y_addr(0);
const GFX2D_FRAME_START_ADDR: u32 = gfx2d_framebuffer_start_addr();
const GFX2D_FRAME_INDEX_ADDR: u32 = gfx2d_frame_index_addr();
const GFX2D_FB_BASE_ADDR: u32 = gfx2d_framebuffer_base_addr();
const GFX2D_FB_STRIDE_ADDR: u32 = gfx2d_framebuffer_stride_addr();
const GFX2D_STATUS_ADDR: u32 = gfx2d_framebuffer_status_addr();
const GFX2D_CHAR_MAP_BASE: u32 = GFX2D_BASE + GFX2D_CHAR_MAP_OFFSET;
const GFX2D_FONT_BASE: u32 = GFX2D_BASE + GFX2D_FONT_OFFSET;
const GFX2D_PALETTE_BASE: u32 = GFX2D_BASE + GFX2D_PALETTE_OFFSET;

struct FrameSpec {
    base: u32,
    stride: u32,
    scroll_x: u32,
    scroll_y: u32,
    pattern_seed: u8,
    palette0: u32,
    palette1: u32,
}

const FRAMES: [FrameSpec; 4] = [
    FrameSpec {
        base: ICEPI_ZERO_SDRAM_BASE + 0x0010_0000,
        stride: 1024,
        scroll_x: 0,
        scroll_y: 0,
        pattern_seed: 0,
        palette0: 0x0011_2233,
        palette1: 0x00AA_BBCC,
    },
    FrameSpec {
        base: ICEPI_ZERO_SDRAM_BASE + 0x0014_0000,
        stride: 1024,
        scroll_x: 13,
        scroll_y: 7,
        pattern_seed: 1,
        palette0: 0x00FF_8800,
        palette1: 0x0000_44FF,
    },
    FrameSpec {
        base: ICEPI_ZERO_SDRAM_BASE + 0x0018_0000,
        stride: 1040,
        scroll_x: 37,
        scroll_y: 201,
        pattern_seed: 2,
        palette0: 0x0000_FF66,
        palette1: 0x0066_00CC,
    },
    FrameSpec {
        base: ICEPI_ZERO_SDRAM_BASE + 0x0020_0000,
        stride: 1024,
        scroll_x: 255,
        scroll_y: 223,
        pattern_seed: 3,
        palette0: 0x00FE_DCBA,
        palette1: 0x0001_2345,
    },
];

fn read_word(addr: u32) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}

fn write_word(addr: u32, value: u32) {
    unsafe { write_volatile(addr as *mut u32, value) };
}

fn write_byte(addr: u32, value: u8) {
    unsafe { write_volatile(addr as *mut u8, value) };
}

fn fail() -> ! {
    common::write_tohost(common::FAILURE_CODE)
}

fn font_addr(glyph: u8, row: u8, col: u8) -> u32 {
    GFX2D_FONT_BASE + (u32::from(glyph) << 6) + (u32::from(row) << 3) + u32::from(col)
}

fn palette_addr(index: u32) -> u32 {
    GFX2D_PALETTE_BASE + index * 4
}

fn font_palette_index(glyph: u8, row: u8, col: u8) -> u8 {
    let value = u32::from(glyph)
        .wrapping_mul(5)
        .wrapping_add(u32::from(row).wrapping_mul(7))
        .wrapping_add(u32::from(col).wrapping_mul(3));
    if (value % 11) < 5 {
        1
    } else {
        0
    }
}

fn tile_glyph(tile_x: u32, tile_y: u32, pattern_seed: u8) -> u8 {
    ((tile_x + tile_y * 3 + u32::from(pattern_seed)) % u32::from(GLYPH_COUNT)) as u8
}

fn expected_word(frame: &FrameSpec, x: u32, y: u32) -> u32 {
    // The default 32x32-tile map is 256x256 pixels, so both scrolled
    // coordinates wrap modulo 256.
    let scrolled_x = (x + frame.scroll_x) & 0xFF;
    let scrolled_y = (y + frame.scroll_y) & 0xFF;
    let glyph = tile_glyph(scrolled_x / 8, scrolled_y / 8, frame.pattern_seed);
    let index = font_palette_index(glyph, (scrolled_y % 8) as u8, (scrolled_x % 8) as u8);
    if index != 0 {
        frame.palette1
    } else {
        frame.palette0
    }
}

fn program_font() {
    for glyph in 0..GLYPH_COUNT {
        for row in 0..8u8 {
            for col in 0..8u8 {
                write_byte(
                    font_addr(glyph, row, col),
                    font_palette_index(glyph, row, col),
                );
            }
        }
    }
}

fn program_frame_pattern(frame: &FrameSpec) {
    for tile_y in 0..TILE_ROWS {
        for tile_x in 0..TILE_COLUMNS {
            let addr = GFX2D_CHAR_MAP_BASE + tile_y * TILE_COLUMNS + tile_x;
            write_byte(addr, tile_glyph(tile_x, tile_y, frame.pattern_seed));
        }
    }
    write_word(palette_addr(0), frame.palette0);
    write_word(palette_addr(1), frame.palette1);
}

fn prefill_stride_padding(frame: &FrameSpec) {
    if frame.stride <= MIN_STRIDE {
        return;
    }
    for y in 0..ACTIVE_HEIGHT {
        let row_base = frame.base + y * frame.stride;
        let mut offset = MIN_STRIDE;
        while offset < frame.stride {
            write_word(row_base + offset, PADDING_SENTINEL);
            offset += 4;
        }
    }
}

fn wait_for_idle_baseline() -> u32 {
    let mut polls = 0usize;
    loop {
        let status = read_word(GFX2D_STATUS_ADDR);
        if (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) == 0 {
            return read_word(GFX2D_FRAME_INDEX_ADDR);
        }
        polls += 1;
        if polls >= POLL_LIMIT {
            fail();
        }
    }
}

fn check_invalid_config_error(base_frame_index: u32) {
    let base = FRAMES[0].base;

    // Unaligned base with an otherwise valid stride.
    write_word(GFX2D_FB_BASE_ADDR, base + 2);
    write_word(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE);
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
    let status = read_word(GFX2D_STATUS_ADDR);
    if (status & GFX2D_FRAMEBUFFER_STATUS_ERROR) == 0
        || (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) != 0
        || read_word(GFX2D_FRAME_INDEX_ADDR) != base_frame_index
    {
        fail();
    }

    // Unaligned stride.
    write_word(GFX2D_FB_BASE_ADDR, base);
    write_word(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE + 2);
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
    let status = read_word(GFX2D_STATUS_ADDR);
    if (status & GFX2D_FRAMEBUFFER_STATUS_ERROR) == 0
        || (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) != 0
        || read_word(GFX2D_FRAME_INDEX_ADDR) != base_frame_index
    {
        fail();
    }

    // Aligned stride smaller than one row.
    write_word(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE - 4);
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
    let status = read_word(GFX2D_STATUS_ADDR);
    if (status & GFX2D_FRAMEBUFFER_STATUS_ERROR) == 0
        || (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) != 0
        || read_word(GFX2D_FRAME_INDEX_ADDR) != base_frame_index
    {
        fail();
    }
}

fn render_and_wait(frame: &FrameSpec, expected_frame_index: u32) {
    let span = (ACTIVE_HEIGHT - 1) * frame.stride + MIN_STRIDE;
    if !is_valid_icepi_zero_sdram_range(frame.base, span) {
        fail();
    }

    program_frame_pattern(frame);
    prefill_stride_padding(frame);
    write_word(GFX2D_SCROLL_X_ADDR, frame.scroll_x);
    write_word(GFX2D_SCROLL_Y_ADDR, frame.scroll_y);
    write_word(GFX2D_FB_BASE_ADDR, frame.base);
    write_word(GFX2D_FB_STRIDE_ADDR, frame.stride);
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);

    // Change scroll registers after the trigger; the in-flight frame must use
    // the trigger-time snapshot.
    write_word(GFX2D_SCROLL_X_ADDR, (frame.scroll_x + 33) & 0xFF);
    write_word(GFX2D_SCROLL_Y_ADDR, (frame.scroll_y + 17) & 0xFF);

    let mut polls = 0usize;
    let status = loop {
        let status = read_word(GFX2D_STATUS_ADDR);
        if (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) == 0 {
            break status;
        }
        polls += 1;
        if polls >= POLL_LIMIT {
            fail();
        }
    };

    if (status & GFX2D_FRAMEBUFFER_STATUS_ERROR) != 0
        || (status & GFX2D_FRAMEBUFFER_STATUS_DONE) == 0
        || read_word(GFX2D_FRAME_INDEX_ADDR) != expected_frame_index
    {
        fail();
    }
}

fn verify_frame(frame: &FrameSpec) {
    for y in 0..ACTIVE_HEIGHT {
        let row_base = frame.base + y * frame.stride;
        for x in 0..ACTIVE_WIDTH {
            let addr = row_base + x * 4;
            if read_word(addr) != expected_word(frame, x, y) {
                fail();
            }
        }
        let mut offset = MIN_STRIDE;
        while offset < frame.stride {
            if read_word(row_base + offset) != PADDING_SENTINEL {
                fail();
            }
            offset += 4;
        }
    }
}

#[entry]
fn main() -> ! {
    let baseline_frame_index = wait_for_idle_baseline();
    check_invalid_config_error(baseline_frame_index);
    program_font();
    write_word(gfx2d_layer_enable_addr(), GFX2D_LAYER_ENABLE_BACKGROUND);

    for (index, frame) in FRAMES.iter().enumerate() {
        render_and_wait(
            frame,
            baseline_frame_index + u32::try_from(index + 1).unwrap(),
        );
    }

    if read_word(GFX2D_STATUS_ADDR) & GFX2D_FRAMEBUFFER_STATUS_ERROR != 0 {
        fail();
    }
    if read_word(GFX2D_FRAME_INDEX_ADDR)
        != baseline_frame_index + u32::try_from(FRAMES.len()).unwrap()
    {
        fail();
    }

    // Verify all framebuffers after every frame has been rendered so earlier
    // frames also prove they remained intact in SDRAM.
    for frame in FRAMES.iter() {
        verify_frame(frame);
    }

    common::write_tohost(common::SUCCESS_CODE)
}
