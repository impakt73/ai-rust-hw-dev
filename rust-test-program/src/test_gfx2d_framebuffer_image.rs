#![no_std]
#![no_main]

// iCE Pi Zero hardware verification image test for the GFX2D framebuffer.
// Renders a colorful 256x224 test card to on-board RTL SDRAM at 0x1010_0000
// through the real character-map / font / palette pipeline, waits for
// STATUS.DONE, verifies the rendered pixels, and exits through tohost so the
// rendered framebuffer remains stable for host-side inspection or dumping.
//
// FRAME_INDEX and status are treated relative to the observed baseline so the
// program also works across repeated fpga-host CPU-only resets, which do not
// reset the peripheral.

mod common;

use core::panic::PanicInfo;
use core::ptr::{read_volatile, write_volatile};
use riscv_rt::entry;
use riscv_shared::bus::{
    gfx2d_char_map_layer_addr, gfx2d_frame_index_addr, gfx2d_framebuffer_base_addr,
    gfx2d_framebuffer_start_addr, gfx2d_framebuffer_status_addr, gfx2d_framebuffer_stride_addr,
    gfx2d_layer_enable_addr, gfx2d_scroll_x_addr, gfx2d_scroll_y_addr,
    is_valid_icepi_zero_sdram_range, GFX2D_BASE, GFX2D_CHAR_MAP_OFFSET, GFX2D_FONT_OFFSET,
    GFX2D_FRAMEBUFFER_START_TRIGGER, GFX2D_FRAMEBUFFER_STATUS_BUSY, GFX2D_FRAMEBUFFER_STATUS_DONE,
    GFX2D_FRAMEBUFFER_STATUS_ERROR, GFX2D_LAYER_ENABLE_ALL, GFX2D_LAYER_ENABLE_BACKGROUND,
    GFX2D_LAYER_ENABLE_FOREGROUND, GFX2D_LAYER_ENABLE_UI, GFX2D_PALETTE_OFFSET,
    ICEPI_ZERO_SDRAM_BASE,
};

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    common::default_panic_handler(_info)
}

const ACTIVE_WIDTH: u32 = 256;
const ACTIVE_HEIGHT: u32 = 224;
const TILE_COLUMNS: u32 = 32;
const TILE_ROWS: u32 = 32;
const FRAME_STRIDE: u32 = ACTIVE_WIDTH * 4;
const FRAME_BASE: u32 = ICEPI_ZERO_SDRAM_BASE + 0x0010_0000;
const SNAPSHOT_FRAME_BASE: u32 = ICEPI_ZERO_SDRAM_BASE + 0x0018_0000;
const POLL_LIMIT: usize = 2_000_000;
const PALETTE_ENTRIES: u32 = 256;

const GFX2D_FRAME_START_ADDR: u32 = gfx2d_framebuffer_start_addr();
const GFX2D_FRAME_INDEX_ADDR: u32 = gfx2d_frame_index_addr();
const GFX2D_FB_BASE_ADDR: u32 = gfx2d_framebuffer_base_addr();
const GFX2D_FB_STRIDE_ADDR: u32 = gfx2d_framebuffer_stride_addr();
const GFX2D_STATUS_ADDR: u32 = gfx2d_framebuffer_status_addr();
const GFX2D_CHAR_MAP_BASE: u32 = GFX2D_BASE + GFX2D_CHAR_MAP_OFFSET;
const GFX2D_FONT_BASE: u32 = GFX2D_BASE + GFX2D_FONT_OFFSET;
const GFX2D_PALETTE_BASE: u32 = GFX2D_BASE + GFX2D_PALETTE_OFFSET;

// Palette layout:
//   0..15   named colors
//   16..47  32-step HSV rainbow
//   48..79  32-step grayscale ramp
const PAL_BLACK: u8 = 0;
const PAL_WHITE: u8 = 1;
const PAL_RED: u8 = 2;
const PAL_GREEN: u8 = 3;
const PAL_BLUE: u8 = 4;
const PAL_YELLOW: u8 = 5;
const PAL_CYAN: u8 = 6;
const PAL_MAGENTA: u8 = 7;
const PAL_ORANGE: u8 = 8;
const PAL_NAVY: u8 = 9;
const PAL_PURPLE: u8 = 11;

const PAL_RAINBOW_START: u8 = 16;
const PAL_RAINBOW_COUNT: u32 = 32;
const PAL_GRAY_START: u8 = 48;
const PAL_GRAY_COUNT: u32 = 32;
const PAL_NAMED_COUNT: u32 = 16;

// Overlay layer palette entries (80..82 are unused by the background card).
const PAL_LAYER_FG_A: u8 = 80;
const PAL_LAYER_FG_B: u8 = 81;
const PAL_LAYER_UI: u8 = 82;

const PALETTE_NAMED: [u32; 16] = [
    0x000000, // black
    0xFFFFFF, // white
    0xFF0000, // red
    0x00FF00, // green
    0x0000FF, // blue
    0xFFFF00, // yellow
    0x00FFFF, // cyan
    0xFF00FF, // magenta
    0xFF8000, // orange
    0x101840, // navy
    0x202020, // dark gray
    0x7030C0, // purple
    0xFF60A0, // pink
    0x00A0A0, // teal
    0x80FF20, // lime
    0xFFD020, // gold
];

// Classic top/bottom color bars, left to right.
const BAR_COLORS: [u8; 8] = [
    PAL_WHITE,
    PAL_YELLOW,
    PAL_CYAN,
    PAL_GREEN,
    PAL_MAGENTA,
    PAL_RED,
    PAL_BLUE,
    PAL_BLACK,
];

// Font glyph IDs 0..71 are solid color tiles, 72 is the solid panel color,
// 73..117 are the 5x3x3 title tiles, 118..133 are the 4x2x2 subtitle tiles,
// and 134..139 are repeating geometric pattern tiles.
const GLYPH_BAR_START: u8 = 0;
const GLYPH_RAINBOW_START: u8 = 8;
const GLYPH_GRAY_START: u8 = 40;
const GLYPH_NAVY_SOLID: u8 = 72;
const GLYPH_TITLE_START: u8 = 73;
const GLYPH_SUBTITLE_START: u8 = 118;
const GLYPH_CHECKER4: u8 = 134;
const GLYPH_DIAGONAL: u8 = 135;
const GLYPH_CHECKER2: u8 = 136;
const GLYPH_VSTRIPES: u8 = 137;
const GLYPH_HSTRIPES: u8 = 138;
const GLYPH_DIAMOND: u8 = 139;

// Multi-layer overlay glyphs. Foreground/UI palette index 0 is transparent.
const GLYPH_TRANSPARENT: u8 = 140;
const GLYPH_FG_CHECKER_A: u8 = 141;
const GLYPH_FG_CHECKER_B: u8 = 142;
const GLYPH_UI_TOP: u8 = 143;
const GLYPH_UI_BOTTOM: u8 = 144;
const GLYPH_UI_LEFT: u8 = 145;
const GLYPH_UI_RIGHT: u8 = 146;
const GLYPH_UI_TOP_LEFT: u8 = 147;
const GLYPH_UI_TOP_RIGHT: u8 = 148;
const GLYPH_UI_BOTTOM_LEFT: u8 = 149;
const GLYPH_UI_BOTTOM_RIGHT: u8 = 150;

const OVERLAY_TILE_X_MIN: u32 = 10;
const OVERLAY_TILE_X_MAX: u32 = 23;
const OVERLAY_TILE_Y_MIN: u32 = 7;
const OVERLAY_TILE_Y_MAX: u32 = 20;

#[derive(Clone, Copy)]
struct LayerConfig {
    layer_enable: u32,
    bg_scroll_x: u32,
    bg_scroll_y: u32,
    fg_scroll_x: u32,
    fg_scroll_y: u32,
    ui_scroll_x: u32,
    ui_scroll_y: u32,
}

const DEMO_LAYERS: LayerConfig = LayerConfig {
    layer_enable: GFX2D_LAYER_ENABLE_ALL,
    bg_scroll_x: 0,
    bg_scroll_y: 0,
    fg_scroll_x: 5,
    fg_scroll_y: 3,
    ui_scroll_x: 2,
    ui_scroll_y: 1,
};

const SNAPSHOT_LAYERS: LayerConfig = LayerConfig {
    layer_enable: GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND,
    bg_scroll_x: 0,
    bg_scroll_y: 0,
    fg_scroll_x: 7,
    fg_scroll_y: 9,
    ui_scroll_x: 0,
    ui_scroll_y: 0,
};

const NEXT_LAYERS: LayerConfig = LayerConfig {
    layer_enable: GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_UI,
    bg_scroll_x: 3,
    bg_scroll_y: 4,
    fg_scroll_x: 0,
    fg_scroll_y: 0,
    ui_scroll_x: 9,
    ui_scroll_y: 11,
};

const TITLE_START_TX: u32 = 8;
const TITLE_START_TY: u32 = 7;
const TITLE_CHAR_COUNT: u32 = 5;
const TITLE_SCALE: u32 = 3;
const TITLE_COLORS: [u8; 5] = [PAL_CYAN, PAL_YELLOW, PAL_MAGENTA, PAL_GREEN, PAL_ORANGE];

const SUBTITLE_START_TX: u32 = 11;
const SUBTITLE_START_TY: u32 = 11;
const SUBTITLE_CHAR_COUNT: u32 = 5;
const SUBTITLE_SCALE: u32 = 2;

// 5x7 font rows (bit 4 = leftmost column), rendered inside 8x8 cells.
const FONT_G: [u8; 7] = [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E];
const FONT_F: [u8; 7] = [0x0F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10];
const FONT_X: [u8; 7] = [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11];
const FONT_2: [u8; 7] = [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F];
const FONT_D: [u8; 7] = [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E];
const FONT_H: [u8; 7] = [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11];
const FONT_W: [u8; 7] = [0x11, 0x11, 0x11, 0x11, 0x15, 0x15, 0x0A];
const FONT_O: [u8; 7] = [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E];
const FONT_K: [u8; 7] = [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11];
const FONT_SPACE: [u8; 7] = [0; 7];

#[derive(Clone, Copy)]
enum Pattern {
    Checker4,
    Checker2,
    Diagonal,
    Vertical4,
    Horizontal4,
    Diamond,
}

fn read_word(addr: u32) -> u32 {
    unsafe { read_volatile(addr as *const u32) }
}

fn write_word(addr: u32, value: u32) {
    unsafe { write_volatile(addr as *mut u32, value) };
}

#[inline(never)]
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

fn rainbow_color(hue: u32) -> u32 {
    // hue spans 0..383 across six 64-step HSV sextants.
    let hue = hue % 384;
    let sextant = hue / 64;
    let offset = hue % 64;
    let rising = offset * 255 / 64;
    let falling = 255 - rising;
    let (r, g, b) = match sextant {
        0 => (255, rising, 0),
        1 => (falling, 255, 0),
        2 => (0, 255, rising),
        3 => (0, falling, 255),
        4 => (rising, 0, 255),
        _ => (255, 0, falling),
    };
    (r << 16) | (g << 8) | b
}

#[inline(never)]
fn palette_color(index: u8) -> u32 {
    let index = u32::from(index);
    if index < PAL_NAMED_COUNT {
        PALETTE_NAMED[index as usize]
    } else if index < u32::from(PAL_RAINBOW_START) + PAL_RAINBOW_COUNT {
        rainbow_color((index - u32::from(PAL_RAINBOW_START)) * 384 / PAL_RAINBOW_COUNT)
    } else if index < u32::from(PAL_GRAY_START) + PAL_GRAY_COUNT {
        let step = index - u32::from(PAL_GRAY_START);
        let value = step * 255 / (PAL_GRAY_COUNT - 1);
        (value << 16) | (value << 8) | value
    } else if index == u32::from(PAL_LAYER_FG_A) {
        0x00FF4FA0
    } else if index == u32::from(PAL_LAYER_FG_B) {
        0x0070FF40
    } else if index == u32::from(PAL_LAYER_UI) {
        0x00FFD830
    } else {
        0
    }
}

fn program_palette() {
    for index in 0..PALETTE_ENTRIES {
        write_word(palette_addr(index), palette_color(index as u8));
    }
}

#[inline(never)]
fn write_glyph_pixel(glyph: u8, row: u32, col: u32, color: u8) {
    write_byte(font_addr(glyph, row as u8, col as u8), color);
}

#[inline(never)]
fn make_solid_glyph(glyph: u8, color: u8) {
    for row in 0..8u32 {
        for col in 0..8u32 {
            write_glyph_pixel(glyph, row, col, color);
        }
    }
}

#[inline(never)]
fn scaled_char_is_fg(
    font: &[u8; 7],
    scale: u32,
    sub_tile_x: u32,
    sub_tile_y: u32,
    px: u32,
    py: u32,
) -> bool {
    let src_x = sub_tile_x * 8 + px;
    let src_y = sub_tile_y * 8 + py;
    let base_x = src_x / scale;
    let base_y = src_y / scale;
    if !(1..=5).contains(&base_x) || !(1..=7).contains(&base_y) {
        return false;
    }
    let row = font[(base_y - 1) as usize];
    (row & (1u8 << (5 - base_x))) != 0
}

#[inline(never)]
fn make_scaled_char_glyph(
    glyph: u8,
    font: &[u8; 7],
    scale: u32,
    sub_tile_x: u32,
    sub_tile_y: u32,
    foreground: u8,
    background: u8,
) {
    for py in 0..8u32 {
        for px in 0..8u32 {
            let color = if scaled_char_is_fg(font, scale, sub_tile_x, sub_tile_y, px, py) {
                foreground
            } else {
                background
            };
            write_glyph_pixel(glyph, py, px, color);
        }
    }
}

#[inline(never)]
fn pattern_picks_a(pattern: Pattern, x: u32, y: u32) -> bool {
    match pattern {
        Pattern::Checker4 => ((x / 4) + (y / 4)) & 1 == 0,
        Pattern::Checker2 => ((x / 2) + (y / 2)) & 1 == 0,
        Pattern::Diagonal => ((x + y) & 7) < 4,
        Pattern::Vertical4 => (x & 4) == 0,
        Pattern::Horizontal4 => (y & 4) == 0,
        Pattern::Diamond => {
            let rising = ((x + y) & 7) < 4;
            let falling = ((x + 8 - y) & 7) < 4;
            rising ^ falling
        }
    }
}

#[inline(never)]
fn make_pattern_glyph(glyph: u8, pattern: Pattern, color_a: u8, color_b: u8) {
    for y in 0..8u32 {
        for x in 0..8u32 {
            let color = if pattern_picks_a(pattern, x, y) {
                color_a
            } else {
                color_b
            };
            write_glyph_pixel(glyph, y, x, color);
        }
    }
}

#[inline(never)]
fn make_overlay_checker_glyph(glyph: u8, color: u8, invert: bool) {
    for y in 0..8u32 {
        for x in 0..8u32 {
            let checker_phase = ((x / 4) + (y / 4)) & 1 == 0;
            let use_color = if invert {
                !checker_phase
            } else {
                checker_phase
            };
            write_glyph_pixel(glyph, y, x, if use_color { color } else { PAL_BLACK });
        }
    }
}

#[inline(never)]
fn make_ui_edge_glyph(glyph: u8, color: u8, top: bool, bottom: bool, left: bool, right: bool) {
    for y in 0..8u32 {
        for x in 0..8u32 {
            let edge = (top && y < 2) || (bottom && y >= 6) || (left && x < 2) || (right && x >= 6);
            write_glyph_pixel(glyph, y, x, if edge { color } else { PAL_BLACK });
        }
    }
}

fn title_font(char_index: u32) -> &'static [u8; 7] {
    match char_index {
        0 => &FONT_G,
        1 => &FONT_F,
        2 => &FONT_X,
        3 => &FONT_2,
        4 => &FONT_D,
        _ => &FONT_SPACE,
    }
}

fn subtitle_font(char_index: u32) -> Option<&'static [u8; 7]> {
    match char_index {
        0 => Some(&FONT_H),
        1 => Some(&FONT_W),
        2 => None, // space
        3 => Some(&FONT_O),
        4 => Some(&FONT_K),
        _ => None,
    }
}

fn subtitle_slot(char_index: u32) -> Option<u32> {
    match char_index {
        0 => Some(0),
        1 => Some(1),
        2 => None,
        3 => Some(2),
        4 => Some(3),
        _ => None,
    }
}

fn subtitle_font_by_slot(slot: u32) -> &'static [u8; 7] {
    match slot {
        0 => &FONT_H,
        1 => &FONT_W,
        2 => &FONT_O,
        3 => &FONT_K,
        _ => &FONT_SPACE,
    }
}

fn subtitle_glyph(char_index: u32, sub_x: u32, sub_y: u32) -> u8 {
    match subtitle_slot(char_index) {
        Some(slot) => GLYPH_SUBTITLE_START + (slot * 4 + sub_y * SUBTITLE_SCALE + sub_x) as u8,
        None => GLYPH_NAVY_SOLID,
    }
}

#[inline(never)]
fn tile_glyph_at(tile_x: u32, tile_y: u32) -> u8 {
    match tile_y {
        0..=3 => GLYPH_BAR_START + (tile_x / 4) as u8,
        4..=5 => GLYPH_RAINBOW_START + tile_x as u8,
        6..=14 => {
            let title_x = TITLE_START_TX..=TITLE_START_TX + TITLE_CHAR_COUNT * TITLE_SCALE - 1;
            let title_y = TITLE_START_TY..=TITLE_START_TY + TITLE_SCALE - 1;
            let subtitle_x =
                SUBTITLE_START_TX..=SUBTITLE_START_TX + SUBTITLE_CHAR_COUNT * SUBTITLE_SCALE - 1;
            let subtitle_y = SUBTITLE_START_TY..=SUBTITLE_START_TY + SUBTITLE_SCALE - 1;
            if title_x.contains(&tile_x) && title_y.contains(&tile_y) {
                let relative_x = tile_x - TITLE_START_TX;
                let char_index = relative_x / TITLE_SCALE;
                let sub_x = relative_x % TITLE_SCALE;
                let sub_y = tile_y - TITLE_START_TY;
                GLYPH_TITLE_START
                    + (char_index * TITLE_SCALE * TITLE_SCALE + sub_y * TITLE_SCALE + sub_x) as u8
            } else if subtitle_x.contains(&tile_x) && subtitle_y.contains(&tile_y) {
                let relative_x = tile_x - SUBTITLE_START_TX;
                let char_index = relative_x / SUBTITLE_SCALE;
                let sub_x = relative_x % SUBTITLE_SCALE;
                let sub_y = tile_y - SUBTITLE_START_TY;
                subtitle_glyph(char_index, sub_x, sub_y)
            } else {
                GLYPH_NAVY_SOLID
            }
        }
        15..=17 => {
            if tile_x < 16 {
                GLYPH_CHECKER4
            } else {
                GLYPH_DIAGONAL
            }
        }
        18..=19 => GLYPH_GRAY_START + tile_x as u8,
        20..=23 => match tile_x / 8 {
            0 => GLYPH_CHECKER2,
            1 => GLYPH_VSTRIPES,
            2 => GLYPH_HSTRIPES,
            _ => GLYPH_DIAMOND,
        },
        24..=25 => GLYPH_RAINBOW_START + (31 - tile_x) as u8,
        26..=27 => GLYPH_BAR_START + (tile_x / 4) as u8,
        _ => GLYPH_NAVY_SOLID,
    }
}

fn program_font() {
    for (index, color) in BAR_COLORS.iter().enumerate() {
        make_solid_glyph(GLYPH_BAR_START + index as u8, *color);
    }
    for step in 0..PAL_RAINBOW_COUNT {
        make_solid_glyph(
            GLYPH_RAINBOW_START + step as u8,
            PAL_RAINBOW_START + step as u8,
        );
    }
    for step in 0..PAL_GRAY_COUNT {
        make_solid_glyph(GLYPH_GRAY_START + step as u8, PAL_GRAY_START + step as u8);
    }
    make_solid_glyph(GLYPH_NAVY_SOLID, PAL_NAVY);

    for char_index in 0..TITLE_CHAR_COUNT {
        let font = title_font(char_index);
        for sub_y in 0..TITLE_SCALE {
            for sub_x in 0..TITLE_SCALE {
                let glyph = GLYPH_TITLE_START
                    + (char_index * TITLE_SCALE * TITLE_SCALE + sub_y * TITLE_SCALE + sub_x) as u8;
                make_scaled_char_glyph(
                    glyph,
                    font,
                    TITLE_SCALE,
                    sub_x,
                    sub_y,
                    TITLE_COLORS[char_index as usize],
                    PAL_NAVY,
                );
            }
        }
    }

    for char_index in 0..SUBTITLE_CHAR_COUNT {
        if let Some(font) = subtitle_font(char_index) {
            for sub_y in 0..SUBTITLE_SCALE {
                for sub_x in 0..SUBTITLE_SCALE {
                    let glyph = subtitle_glyph(char_index, sub_x, sub_y);
                    make_scaled_char_glyph(
                        glyph,
                        font,
                        SUBTITLE_SCALE,
                        sub_x,
                        sub_y,
                        PAL_WHITE,
                        PAL_NAVY,
                    );
                }
            }
        }
    }

    make_pattern_glyph(GLYPH_CHECKER4, Pattern::Checker4, PAL_ORANGE, PAL_PURPLE);
    make_pattern_glyph(GLYPH_DIAGONAL, Pattern::Diagonal, PAL_CYAN, PAL_BLUE);
    make_pattern_glyph(GLYPH_CHECKER2, Pattern::Checker2, PAL_YELLOW, PAL_BLACK);
    make_pattern_glyph(GLYPH_VSTRIPES, Pattern::Vertical4, PAL_GREEN, PAL_MAGENTA);
    make_pattern_glyph(GLYPH_HSTRIPES, Pattern::Horizontal4, PAL_WHITE, PAL_BLUE);
    make_pattern_glyph(GLYPH_DIAMOND, Pattern::Diamond, PAL_RED, PAL_CYAN);

    make_solid_glyph(GLYPH_TRANSPARENT, PAL_BLACK);
    make_overlay_checker_glyph(GLYPH_FG_CHECKER_A, PAL_LAYER_FG_A, false);
    make_overlay_checker_glyph(GLYPH_FG_CHECKER_B, PAL_LAYER_FG_B, true);
    make_ui_edge_glyph(GLYPH_UI_TOP, PAL_LAYER_UI, true, false, false, false);
    make_ui_edge_glyph(GLYPH_UI_BOTTOM, PAL_LAYER_UI, false, true, false, false);
    make_ui_edge_glyph(GLYPH_UI_LEFT, PAL_LAYER_UI, false, false, true, false);
    make_ui_edge_glyph(GLYPH_UI_RIGHT, PAL_LAYER_UI, false, false, false, true);
    make_ui_edge_glyph(GLYPH_UI_TOP_LEFT, PAL_LAYER_UI, true, false, true, false);
    make_ui_edge_glyph(GLYPH_UI_TOP_RIGHT, PAL_LAYER_UI, true, false, false, true);
    make_ui_edge_glyph(GLYPH_UI_BOTTOM_LEFT, PAL_LAYER_UI, false, true, true, false);
    make_ui_edge_glyph(
        GLYPH_UI_BOTTOM_RIGHT,
        PAL_LAYER_UI,
        false,
        true,
        false,
        true,
    );
}

fn program_char_map() {
    for tile_y in 0..TILE_ROWS {
        for tile_x in 0..TILE_COLUMNS {
            let addr = GFX2D_CHAR_MAP_BASE + tile_y * TILE_COLUMNS + tile_x;
            write_byte(addr, tile_glyph_at(tile_x, tile_y));
        }
    }
}

fn overlay_tile(tile_x: u32, tile_y: u32) -> bool {
    (OVERLAY_TILE_X_MIN..=OVERLAY_TILE_X_MAX).contains(&tile_x)
        && (OVERLAY_TILE_Y_MIN..=OVERLAY_TILE_Y_MAX).contains(&tile_y)
}

fn ui_frame_glyph(tile_x: u32, tile_y: u32) -> u8 {
    if !overlay_tile(tile_x, tile_y) {
        return GLYPH_TRANSPARENT;
    }
    let top = tile_y == OVERLAY_TILE_Y_MIN;
    let bottom = tile_y == OVERLAY_TILE_Y_MAX;
    let left = tile_x == OVERLAY_TILE_X_MIN;
    let right = tile_x == OVERLAY_TILE_X_MAX;
    match (top, bottom, left, right) {
        (true, _, true, _) => GLYPH_UI_TOP_LEFT,
        (true, _, _, true) => GLYPH_UI_TOP_RIGHT,
        (_, true, true, _) => GLYPH_UI_BOTTOM_LEFT,
        (_, true, _, true) => GLYPH_UI_BOTTOM_RIGHT,
        (true, _, _, _) => GLYPH_UI_TOP,
        (_, true, _, _) => GLYPH_UI_BOTTOM,
        (_, _, true, _) => GLYPH_UI_LEFT,
        (_, _, _, true) => GLYPH_UI_RIGHT,
        _ => GLYPH_TRANSPARENT,
    }
}

fn program_layer_char_maps() {
    let fg_base = gfx2d_char_map_layer_addr(1);
    let ui_base = gfx2d_char_map_layer_addr(2);
    for tile_y in 0..TILE_ROWS {
        for tile_x in 0..TILE_COLUMNS {
            let index = tile_y * TILE_COLUMNS + tile_x;
            let fg_glyph = if overlay_tile(tile_x, tile_y) {
                if ((tile_x + tile_y) & 1) == 0 {
                    GLYPH_FG_CHECKER_A
                } else {
                    GLYPH_FG_CHECKER_B
                }
            } else {
                GLYPH_TRANSPARENT
            };
            write_byte(fg_base + index, fg_glyph);
            write_byte(ui_base + index, ui_frame_glyph(tile_x, tile_y));
        }
    }
}

#[inline(never)]
fn glyph_pixel_index(glyph: u8, px: u32, py: u32) -> u8 {
    if glyph < GLYPH_RAINBOW_START {
        BAR_COLORS[(glyph - GLYPH_BAR_START) as usize]
    } else if glyph < GLYPH_GRAY_START {
        PAL_RAINBOW_START + (glyph - GLYPH_RAINBOW_START)
    } else if glyph < GLYPH_NAVY_SOLID {
        PAL_GRAY_START + (glyph - GLYPH_GRAY_START)
    } else if glyph == GLYPH_NAVY_SOLID {
        PAL_NAVY
    } else if glyph < GLYPH_SUBTITLE_START {
        let offset = u32::from(glyph - GLYPH_TITLE_START);
        let char_index = offset / (TITLE_SCALE * TITLE_SCALE);
        let rem = offset % (TITLE_SCALE * TITLE_SCALE);
        let sub_y = rem / TITLE_SCALE;
        let sub_x = rem % TITLE_SCALE;
        let fg = TITLE_COLORS[char_index as usize];
        if scaled_char_is_fg(title_font(char_index), TITLE_SCALE, sub_x, sub_y, px, py) {
            fg
        } else {
            PAL_NAVY
        }
    } else if glyph < GLYPH_CHECKER4 {
        let offset = u32::from(glyph - GLYPH_SUBTITLE_START);
        let slot = offset / (SUBTITLE_SCALE * SUBTITLE_SCALE);
        let rem = offset % (SUBTITLE_SCALE * SUBTITLE_SCALE);
        let sub_y = rem / SUBTITLE_SCALE;
        let sub_x = rem % SUBTITLE_SCALE;
        if scaled_char_is_fg(
            subtitle_font_by_slot(slot),
            SUBTITLE_SCALE,
            sub_x,
            sub_y,
            px,
            py,
        ) {
            PAL_WHITE
        } else {
            PAL_NAVY
        }
    } else {
        let (pattern, color_a, color_b) = match glyph {
            GLYPH_CHECKER4 => (Pattern::Checker4, PAL_ORANGE, PAL_PURPLE),
            GLYPH_DIAGONAL => (Pattern::Diagonal, PAL_CYAN, PAL_BLUE),
            GLYPH_CHECKER2 => (Pattern::Checker2, PAL_YELLOW, PAL_BLACK),
            GLYPH_VSTRIPES => (Pattern::Vertical4, PAL_GREEN, PAL_MAGENTA),
            GLYPH_HSTRIPES => (Pattern::Horizontal4, PAL_WHITE, PAL_BLUE),
            GLYPH_DIAMOND => (Pattern::Diamond, PAL_RED, PAL_CYAN),
            _ => return PAL_NAVY,
        };
        if pattern_picks_a(pattern, px, py) {
            color_a
        } else {
            color_b
        }
    }
}

fn background_index(x: u32, y: u32, scroll_x: u32, scroll_y: u32) -> u8 {
    let scrolled_x = (x + scroll_x) & 0xFF;
    let scrolled_y = (y + scroll_y) & 0xFF;
    let glyph = tile_glyph_at(scrolled_x / 8, scrolled_y / 8);
    glyph_pixel_index(glyph, scrolled_x % 8, scrolled_y % 8)
}

fn foreground_index(x: u32, y: u32, scroll_x: u32, scroll_y: u32) -> u8 {
    let scrolled_x = (x + scroll_x) & 0xFF;
    let scrolled_y = (y + scroll_y) & 0xFF;
    let tile_x = scrolled_x / 8;
    let tile_y = scrolled_y / 8;
    if !overlay_tile(tile_x, tile_y) {
        return 0;
    }
    let glyph = if ((tile_x + tile_y) & 1) == 0 {
        GLYPH_FG_CHECKER_A
    } else {
        GLYPH_FG_CHECKER_B
    };
    let px = scrolled_x % 8;
    let py = scrolled_y % 8;
    let checker_phase = ((px / 4) + (py / 4)) & 1 == 0;
    let use_color = if glyph == GLYPH_FG_CHECKER_A {
        checker_phase
    } else {
        !checker_phase
    };
    if !use_color {
        0
    } else if glyph == GLYPH_FG_CHECKER_A {
        PAL_LAYER_FG_A
    } else {
        PAL_LAYER_FG_B
    }
}

fn ui_index(x: u32, y: u32, scroll_x: u32, scroll_y: u32) -> u8 {
    let scrolled_x = (x + scroll_x) & 0xFF;
    let scrolled_y = (y + scroll_y) & 0xFF;
    let tile_x = scrolled_x / 8;
    let tile_y = scrolled_y / 8;
    if !overlay_tile(tile_x, tile_y) {
        return 0;
    }
    let top = tile_y == OVERLAY_TILE_Y_MIN;
    let bottom = tile_y == OVERLAY_TILE_Y_MAX;
    let left = tile_x == OVERLAY_TILE_X_MIN;
    let right = tile_x == OVERLAY_TILE_X_MAX;
    let px = scrolled_x % 8;
    let py = scrolled_y % 8;
    let on_border =
        (top && py < 2) || (bottom && py >= 6) || (left && px < 2) || (right && px >= 6);
    if on_border {
        PAL_LAYER_UI
    } else {
        0
    }
}

fn expected_word(config: &LayerConfig, x: u32, y: u32) -> u32 {
    let ui = ui_index(x, y, config.ui_scroll_x, config.ui_scroll_y);
    let fg = foreground_index(x, y, config.fg_scroll_x, config.fg_scroll_y);
    let bg = background_index(x, y, config.bg_scroll_x, config.bg_scroll_y);
    let index = if (config.layer_enable & GFX2D_LAYER_ENABLE_UI) != 0 && ui != 0 {
        ui
    } else if (config.layer_enable & GFX2D_LAYER_ENABLE_FOREGROUND) != 0 && fg != 0 {
        fg
    } else if (config.layer_enable & GFX2D_LAYER_ENABLE_BACKGROUND) != 0 {
        bg
    } else {
        0
    };
    palette_color(index)
}

fn configure_layers(config: &LayerConfig) {
    write_word(gfx2d_scroll_x_addr(0), config.bg_scroll_x);
    write_word(gfx2d_scroll_y_addr(0), config.bg_scroll_y);
    write_word(gfx2d_scroll_x_addr(1), config.fg_scroll_x);
    write_word(gfx2d_scroll_y_addr(1), config.fg_scroll_y);
    write_word(gfx2d_scroll_x_addr(2), config.ui_scroll_x);
    write_word(gfx2d_scroll_y_addr(2), config.ui_scroll_y);
    write_word(gfx2d_layer_enable_addr(), config.layer_enable);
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

fn trigger_frame(base: u32) {
    let span = (ACTIVE_HEIGHT - 1) * FRAME_STRIDE + ACTIVE_WIDTH * 4;
    if !is_valid_icepi_zero_sdram_range(base, span) {
        fail();
    }
    write_word(GFX2D_FB_BASE_ADDR, base);
    write_word(GFX2D_FB_STRIDE_ADDR, FRAME_STRIDE);
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
}

fn wait_for_frame(expected_frame_index: u32) {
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

fn render_and_wait(base: u32, config: &LayerConfig, expected_frame_index: u32) {
    configure_layers(config);
    trigger_frame(base);
    wait_for_frame(expected_frame_index);
}

fn verify_frame(base: u32, config: &LayerConfig) {
    for y in 0..ACTIVE_HEIGHT {
        let row_base = base + y * FRAME_STRIDE;
        for x in 0..ACTIVE_WIDTH {
            let addr = row_base + x * 4;
            if read_word(addr) != expected_word(config, x, y) {
                fail();
            }
        }
    }
}

#[entry]
fn main() -> ! {
    let baseline_frame_index = wait_for_idle_baseline();
    program_palette();
    program_font();
    program_char_map();
    program_layer_char_maps();

    // Final multi-layer demo image captured by fpga-host --dump-image.
    render_and_wait(
        FRAME_BASE,
        &DEMO_LAYERS,
        baseline_frame_index.wrapping_add(1),
    );
    verify_frame(FRAME_BASE, &DEMO_LAYERS);

    // Trigger snapshots all per-layer scrolls and LAYER_ENABLE. Write the next
    // configuration while busy; the in-flight frame must still match the
    // trigger-time configuration.
    configure_layers(&SNAPSHOT_LAYERS);
    trigger_frame(SNAPSHOT_FRAME_BASE);
    configure_layers(&NEXT_LAYERS);
    // A busy trigger is ignored.
    write_word(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
    wait_for_frame(baseline_frame_index.wrapping_add(2));
    verify_frame(SNAPSHOT_FRAME_BASE, &SNAPSHOT_LAYERS);

    // Registers retained the writes made while busy, so the next trigger uses
    // the new layer-enable and scroll configuration.
    trigger_frame(SNAPSHOT_FRAME_BASE);
    wait_for_frame(baseline_frame_index.wrapping_add(3));
    verify_frame(SNAPSHOT_FRAME_BASE, &NEXT_LAYERS);

    // Final demo framebuffer remains intact.
    verify_frame(FRAME_BASE, &DEMO_LAYERS);
    common::write_tohost(common::SUCCESS_CODE)
}
