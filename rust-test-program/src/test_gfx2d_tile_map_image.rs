#![no_std]
#![no_main]

// iCE Pi Zero hardware verification image test for the GFX2D framebuffer.
// Renders a classic top-down 2D tile map to on-board RTL SDRAM at 0x1010_0000.
// Layer 0 is the opaque terrain/castle/village background; layer 1 is a
// foreground object layer that relies on palette-index-0 cutout transparency
// for trees, characters, tall grass, waterfall streaks, smoke, and bridge
// rails. Layer 2 is a cutout UI overlay with a gold-framed HUD panel, "MAP"
// text, three heart icons, and a coin icon. After rendering, the program
// verifies the full composited frame and exits through tohost so fpga-host
// --dump-image can capture the result.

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
    GFX2D_FRAMEBUFFER_STATUS_ERROR, GFX2D_LAYER_ENABLE_BACKGROUND, GFX2D_LAYER_ENABLE_FOREGROUND,
    GFX2D_LAYER_ENABLE_UI, GFX2D_PALETTE_OFFSET, ICEPI_ZERO_SDRAM_BASE,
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

// Palette entries.
const C_OUTLINE: u8 = 0;
const C_WATER_DEEP: u8 = 1;
const C_WATER: u8 = 2;
const C_WATER_LIGHT: u8 = 3;
const C_FOAM: u8 = 4;
const C_SAND: u8 = 5;
const C_SAND_DARK: u8 = 6;
const C_GRASS_DARK: u8 = 7;
const C_GRASS: u8 = 8;
const C_GRASS_LIGHT: u8 = 9;
const C_GRASS_HILITE: u8 = 10;
const C_DIRT: u8 = 11;
const C_DIRT_DARK: u8 = 12;
const C_STONE_DARK: u8 = 13;
const C_STONE: u8 = 14;
const C_STONE_LIGHT: u8 = 15;
const C_PLASTER: u8 = 16;
const C_PLASTER_SHADE: u8 = 17;
const C_WOOD: u8 = 18;
const C_WOOD_LIGHT: u8 = 19;
const C_WOOD_DARK: u8 = 20;
const C_ROOF_RED: u8 = 21;
const C_ROOF_RED_LIGHT: u8 = 22;
const C_ROOF_RED_DARK: u8 = 23;
const C_ROOF_BLUE: u8 = 24;
const C_ROOF_BLUE_LIGHT: u8 = 25;
const C_ROOF_BLUE_DARK: u8 = 26;
const C_TREE_DARK: u8 = 27;
const C_TREE: u8 = 28;
const C_TREE_LIGHT: u8 = 29;
const C_TREE_HILITE: u8 = 30;
const C_SKIN: u8 = 31;
const C_SKIN_SHADE: u8 = 32;
const C_TUNIC_GREEN: u8 = 33;
const C_TUNIC_GREEN_LIGHT: u8 = 34;
const C_TUNIC_BLUE: u8 = 35;
const C_TUNIC_BLUE_LIGHT: u8 = 36;
const C_GOLD: u8 = 37;
const C_WHITE: u8 = 38;
const C_PINK: u8 = 39;
const C_HAIR: u8 = 41;
const C_SMOKE: u8 = 42;
const C_SMOKE_SHADE: u8 = 43;
const C_EYE: u8 = 45;
const C_UI_BG: u8 = 47;
const C_UI_BG_LIGHT: u8 = 48;
const C_UI_BORDER_DARK: u8 = 49;
const COLOR_COUNT: u32 = 50;

const PALETTE_COLORS: [u32; 50] = [
    0x101018, // 0 outline / cutout source
    0x143A78, // 1 deep water
    0x2864B0, // 2 water
    0x66B8E8, // 3 water light
    0xD8F8FF, // 4 foam
    0xE8D090, // 5 sand
    0xC0A060, // 6 sand dark
    0x2A7038, // 7 grass dark
    0x4A9C48, // 8 grass
    0x78C850, // 9 grass light
    0xA8DC68, // 10 grass highlight
    0xC09050, // 11 dirt
    0x986838, // 12 dirt dark
    0x5A5A70, // 13 stone dark
    0x8C8CA0, // 14 stone
    0xC4C4D0, // 15 stone light
    0xD8C8A0, // 16 plaster
    0xB0A080, // 17 plaster shade
    0x8C5A2C, // 18 wood
    0xC08848, // 19 wood light
    0x5C3820, // 20 wood dark
    0xC03828, // 21 roof red
    0xE86848, // 22 roof red light
    0x802018, // 23 roof red dark
    0x3058A8, // 24 roof blue
    0x5888D8, // 25 roof blue light
    0x183068, // 26 roof blue dark
    0x143C24, // 27 tree dark
    0x246C38, // 28 tree
    0x48A850, // 29 tree light
    0x80D060, // 30 tree highlight
    0xF0B888, // 31 skin
    0xC08050, // 32 skin shade
    0x209850, // 33 tunic green
    0x50C878, // 34 tunic green light
    0x3058C0, // 35 tunic blue
    0x6088E8, // 36 tunic blue light
    0xF8D848, // 37 gold
    0xFFFFFF, // 38 white
    0xE06898, // 39 pink
    0x7838A8, // 40 purple
    0x6C3C18, // 41 hair
    0xC8C8D8, // 42 smoke
    0x9898B0, // 43 smoke shade
    0xD84040, // 44 red
    0x203060, // 45 eye
    0x184828, // 46 dark green
    0x101C30, // 47 UI panel background
    0x203450, // 48 UI panel background highlight
    0xA07820, // 49 UI panel border shadow
];

// Background (opaque) glyphs.
const G_GRASS_A: u8 = 0;
const G_GRASS_B: u8 = 1;
const G_GRASS_FLOWERS: u8 = 2;
const G_GRASS_DARK: u8 = 3;
const G_PATH_A: u8 = 4;
const G_PATH_B: u8 = 5;
const G_WATER_A: u8 = 6;
const G_WATER_B: u8 = 7;
const G_WATER_C: u8 = 8;
const G_SAND_A: u8 = 9;
const G_SAND_B: u8 = 10;
const G_BRIDGE: u8 = 11;
const G_CLIFF_A: u8 = 12;
const G_CLIFF_B: u8 = 13;
const G_STONE_A: u8 = 14;
const G_STONE_B: u8 = 15;
const G_HOUSE_WALL: u8 = 16;
const G_HOUSE_WINDOW: u8 = 17;
const G_HOUSE_DOOR: u8 = 18;
const G_ROOF_RED_A: u8 = 19;
const G_ROOF_RED_RIDGE: u8 = 20;
const G_ROOF_BLUE_A: u8 = 21;
const G_ROOF_BLUE_RIDGE: u8 = 22;
const G_CASTLE_WALL: u8 = 23;
const G_CASTLE_WINDOW: u8 = 24;
const G_CASTLE_GATE_LEFT: u8 = 25;
const G_CASTLE_GATE_RIGHT: u8 = 26;
const G_BATTLEMENT: u8 = 27;
const G_TOWER_ROOF: u8 = 28;
const G_TOWER_ROOF_RIDGE: u8 = 29;

// Foreground (cutout) glyphs. Palette index 0 is transparent.
const G_TREE_TL: u8 = 128;
const G_TREE_TR: u8 = 129;
const G_TREE_BL: u8 = 130;
const G_TREE_BR: u8 = 131;
const G_HERO_TOP: u8 = 132;
const G_HERO_BOTTOM: u8 = 133;
const G_NPC_TOP: u8 = 134;
const G_NPC_BOTTOM: u8 = 135;
const G_TALL_GRASS: u8 = 136;
const G_FLOWERS: u8 = 137;
const G_WATERFALL_LEFT: u8 = 138;
const G_WATERFALL_RIGHT: u8 = 139;
const G_SMOKE: u8 = 140;
const G_BRIDGE_RAIL: u8 = 141;
const G_TRANSPARENT: u8 = 142;

// UI (cutout) glyphs. Palette index 0 is transparent.
const G_UI_PANEL_TL: u8 = 143;
const G_UI_PANEL_T: u8 = 144;
const G_UI_PANEL_TR: u8 = 145;
const G_UI_PANEL_L: u8 = 146;
const G_UI_PANEL_R: u8 = 147;
const G_UI_PANEL_BL: u8 = 148;
const G_UI_PANEL_B: u8 = 149;
const G_UI_PANEL_BR: u8 = 150;
const G_UI_PANEL_CENTER: u8 = 151;
const G_UI_FONT_M: u8 = 152;
const G_UI_FONT_A: u8 = 153;
const G_UI_FONT_P: u8 = 154;
const G_UI_HEART: u8 = 155;
const G_UI_COIN: u8 = 156;

const UI_PANEL_X: u32 = 20;
const UI_PANEL_Y: u32 = 1;
const UI_PANEL_W: u32 = 11;
const UI_PANEL_H: u32 = 3;

const TREE_ORIGINS: [(u32, u32); 32] = [
    (0, 0),
    (2, 1),
    (0, 3),
    (2, 4),
    (4, 2),
    (7, 0),
    (7, 3),
    (16, 0),
    (6, 7),
    (15, 8),
    (17, 7),
    (0, 8),
    (0, 11),
    (0, 16),
    (1, 19),
    (8, 17),
    (0, 22),
    (3, 22),
    (7, 23),
    (10, 20),
    (12, 25),
    (8, 26),
    (14, 22),
    (24, 1),
    (27, 2),
    (29, 0),
    (26, 5),
    (29, 7),
    (25, 10),
    (28, 10),
    (27, 14),
    (28, 21),
];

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

fn palette_color(index: u8) -> u32 {
    if u32::from(index) < COLOR_COUNT {
        PALETTE_COLORS[index as usize]
    } else {
        0
    }
}

fn program_palette() {
    for index in 0..PALETTE_ENTRIES {
        write_word(palette_addr(index), palette_color(index as u8));
    }
}

fn hash2(x: u32, y: u32) -> u32 {
    (x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663)) & 0xFF
}

// ---------------------------------------------------------------------------
// Background map definition
// ---------------------------------------------------------------------------

fn is_water(tx: i32, ty: i32) -> bool {
    if !(0..TILE_COLUMNS as i32).contains(&tx) || !(0..TILE_ROWS as i32).contains(&ty) {
        return false;
    }
    if ty <= 15 {
        (20..=22).contains(&tx)
    } else {
        let half = (ty - 15) / 2 + 1;
        let left = 21 - half;
        let right = 22 + half;
        tx >= left && tx <= right
    }
}

fn is_sand(tx: i32, ty: i32) -> bool {
    if is_water(tx, ty) {
        return false;
    }
    for dy in -1..=1 {
        for dx in -1..=1 {
            if (dx != 0 || dy != 0) && is_water(tx + dx, ty + dy) {
                return true;
            }
        }
    }
    false
}

fn structure_tile(tx: u32, ty: u32) -> Option<u8> {
    // Castle: 8 tiles wide, 7 tiles tall, top center-left.
    if (9..=16).contains(&tx) && ty <= 6 {
        return Some(match ty {
            0 => {
                if tx == 9 || tx == 16 {
                    G_TOWER_ROOF_RIDGE
                } else {
                    G_BATTLEMENT
                }
            }
            1 => {
                if tx == 9 || tx == 16 {
                    G_TOWER_ROOF
                } else {
                    G_CASTLE_WALL
                }
            }
            2 => {
                if tx == 11 || tx == 14 {
                    G_CASTLE_WINDOW
                } else {
                    G_CASTLE_WALL
                }
            }
            3 => {
                if tx == 10 || tx == 15 {
                    G_CASTLE_WINDOW
                } else {
                    G_CASTLE_WALL
                }
            }
            4 => G_CASTLE_WALL,
            5 => {
                if tx == 11 || tx == 14 {
                    G_CASTLE_WINDOW
                } else {
                    G_CASTLE_WALL
                }
            }
            _ => {
                if tx == 12 {
                    G_CASTLE_GATE_LEFT
                } else if tx == 13 {
                    G_CASTLE_GATE_RIGHT
                } else {
                    G_CASTLE_WALL
                }
            }
        });
    }

    // House A (red roof), left of the path.
    if (2..=5).contains(&tx) && (9..=11).contains(&ty) {
        return Some(match ty {
            9 => G_ROOF_RED_RIDGE,
            10 => G_ROOF_RED_A,
            _ => {
                if tx == 2 || tx == 5 {
                    G_HOUSE_WINDOW
                } else if tx == 4 {
                    G_HOUSE_DOOR
                } else {
                    G_HOUSE_WALL
                }
            }
        });
    }

    // House B (blue roof), between village and castle.
    if (7..=10).contains(&tx) && (9..=11).contains(&ty) {
        return Some(match ty {
            9 => G_ROOF_BLUE_RIDGE,
            10 => G_ROOF_BLUE_A,
            _ => {
                if tx == 7 || tx == 10 {
                    G_HOUSE_WINDOW
                } else if tx == 8 {
                    G_HOUSE_DOOR
                } else {
                    G_HOUSE_WALL
                }
            }
        });
    }

    // House C (red roof), south of the path.
    if (3..=6).contains(&tx) && (17..=19).contains(&ty) {
        return Some(match ty {
            17 => G_ROOF_RED_RIDGE,
            18 => G_ROOF_RED_A,
            _ => {
                if tx == 3 || tx == 6 {
                    G_HOUSE_WINDOW
                } else if tx == 4 {
                    G_HOUSE_DOOR
                } else {
                    G_HOUSE_WALL
                }
            }
        });
    }

    None
}

fn is_path(tx: u32, ty: u32) -> bool {
    ty == 13 || ((12..=13).contains(&tx) && (7..=12).contains(&ty))
}

fn background_tile(tx: u32, ty: u32) -> u8 {
    if let Some(glyph) = structure_tile(tx, ty) {
        return glyph;
    }

    if ty == 13 && (20..=22).contains(&tx) {
        return G_BRIDGE;
    }

    let ix = tx as i32;
    let iy = ty as i32;
    if is_water(ix, iy) {
        return match hash2(tx, ty) % 3 {
            0 => G_WATER_A,
            1 => G_WATER_B,
            _ => G_WATER_C,
        };
    }
    if is_sand(ix, iy) {
        return if hash2(tx, ty) & 1 == 0 {
            G_SAND_A
        } else {
            G_SAND_B
        };
    }

    // River-source cliffs flanking the waterfall at the top edge.
    if ty <= 1 && ((17..=19).contains(&tx) || (23..=25).contains(&tx)) {
        return if hash2(tx, ty) & 1 == 0 {
            G_CLIFF_A
        } else {
            G_CLIFF_B
        };
    }

    // Stone courtyard/steps just below the castle.
    if ty == 7 && (10..=15).contains(&tx) {
        return if (tx & 1) == 0 { G_STONE_A } else { G_STONE_B };
    }

    if is_path(tx, ty) {
        return if hash2(tx, ty) & 1 == 0 {
            G_PATH_A
        } else {
            G_PATH_B
        };
    }

    match hash2(tx, ty) % 23 {
        0 => G_GRASS_FLOWERS,
        1 | 2 => G_GRASS_B,
        3 => G_GRASS_DARK,
        _ => G_GRASS_A,
    }
}

// ---------------------------------------------------------------------------
// Foreground map definition
// ---------------------------------------------------------------------------

fn tree_quadrant_at(tx: u32, ty: u32) -> Option<u8> {
    for &(ox, oy) in TREE_ORIGINS.iter() {
        if (tx == ox || tx == ox + 1) && (ty == oy || ty == oy + 1) {
            let right = tx == ox + 1;
            let bottom = ty == oy + 1;
            return Some(match (right, bottom) {
                (false, false) => G_TREE_TL,
                (true, false) => G_TREE_TR,
                (false, true) => G_TREE_BL,
                (true, true) => G_TREE_BR,
            });
        }
    }
    None
}

fn foreground_tile(tx: u32, ty: u32) -> u8 {
    // Waterfall streams over the river source.
    if ty <= 2 && (tx == 20 || tx == 21) {
        return if tx == 20 {
            G_WATERFALL_LEFT
        } else {
            G_WATERFALL_RIGHT
        };
    }

    // Cutout railings over the bridge deck.
    if ty == 13 && (20..=22).contains(&tx) {
        return G_BRIDGE_RAIL;
    }

    if let Some(glyph) = tree_quadrant_at(tx, ty) {
        return glyph;
    }

    // Characters / sprites.
    if tx == 11 && ty == 12 {
        return G_HERO_TOP;
    }
    if tx == 11 && ty == 13 {
        return G_HERO_BOTTOM;
    }
    if tx == 8 && ty == 13 {
        return G_NPC_TOP;
    }
    if tx == 8 && ty == 14 {
        return G_NPC_BOTTOM;
    }
    if tx == 25 && ty == 11 {
        return G_NPC_TOP;
    }
    if tx == 25 && ty == 12 {
        return G_NPC_BOTTOM;
    }

    // Chimney smoke above the village houses.
    if (tx == 5 && ty == 8) || (tx == 10 && ty == 8) {
        return G_SMOKE;
    }

    // Sparse cutout vegetation on background grass tiles.
    let bg = background_tile(tx, ty);
    if bg <= G_GRASS_DARK {
        let h = hash2(tx, ty);
        if h % 17 == 3 {
            return G_FLOWERS;
        }
        if h % 13 == 5 {
            return G_TALL_GRASS;
        }
    }

    G_TRANSPARENT
}

// ---------------------------------------------------------------------------
// UI overlay map definition
// ---------------------------------------------------------------------------

fn ui_tile(tx: u32, ty: u32) -> u8 {
    if !(UI_PANEL_X..UI_PANEL_X + UI_PANEL_W).contains(&tx)
        || !(UI_PANEL_Y..UI_PANEL_Y + UI_PANEL_H).contains(&ty)
    {
        return G_TRANSPARENT;
    }

    let lx = tx - UI_PANEL_X;
    let ly = ty - UI_PANEL_Y;
    let right_edge = lx == UI_PANEL_W - 1;

    if ly == 0 {
        if lx == 0 {
            G_UI_PANEL_TL
        } else if right_edge {
            G_UI_PANEL_TR
        } else {
            G_UI_PANEL_T
        }
    } else if ly == UI_PANEL_H - 1 {
        if lx == 0 {
            G_UI_PANEL_BL
        } else if right_edge {
            G_UI_PANEL_BR
        } else {
            G_UI_PANEL_B
        }
    } else if lx == 0 {
        G_UI_PANEL_L
    } else if right_edge {
        G_UI_PANEL_R
    } else {
        match lx {
            1 => G_UI_FONT_M,
            2 => G_UI_FONT_A,
            3 => G_UI_FONT_P,
            4 => G_UI_PANEL_CENTER,
            5 => G_UI_HEART,
            6 => G_UI_HEART,
            7 => G_UI_HEART,
            8 => G_UI_PANEL_CENTER,
            9 => G_UI_COIN,
            _ => G_UI_PANEL_CENTER,
        }
    }
}

// ---------------------------------------------------------------------------
// Glyph pixel art
// ---------------------------------------------------------------------------

fn grass_pixel(px: u32, py: u32, variant: u32) -> u8 {
    let n = (px * 3 + py * 7 + px * py * 5 + variant * 11) % 13;
    match n {
        0 | 7 => C_GRASS_LIGHT,
        1 | 9 => C_GRASS_DARK,
        2 => C_GRASS_HILITE,
        _ => C_GRASS,
    }
}

fn water_pixel(px: u32, py: u32, variant: u32) -> u8 {
    let wave = (px + py * 2 + variant * 3) % 8;
    let ripple = (px * 2 + py * 3 + variant * 5) % 11;
    if ripple == 0 {
        C_FOAM
    } else if wave < 2 {
        C_WATER_LIGHT
    } else if wave == 5 {
        C_WATER_DEEP
    } else {
        C_WATER
    }
}

fn sand_pixel(px: u32, py: u32, variant: u32) -> u8 {
    let n = (px * 5 + py * 3 + px * py + variant * 7) % 9;
    if n == 0 {
        C_SAND_DARK
    } else {
        C_SAND
    }
}

fn roof_pixel(px: u32, py: u32, base: u8, light: u8, dark: u8, ridge: bool) -> u8 {
    let row = py / 4;
    let offset = (px + row * 4) % 8;
    if ridge && py < 2 {
        return dark;
    }
    if py % 4 == 3 {
        dark
    } else if offset < 2 {
        light
    } else if offset < 5 {
        base
    } else {
        dark
    }
}

fn wall_pixel(px: u32, py: u32, window: bool, door: bool) -> u8 {
    if window && (2..=5).contains(&px) && (2..=5).contains(&py) {
        let frame = px == 2 || px == 5 || py == 2 || py == 5;
        if frame {
            return C_WOOD_LIGHT;
        }
        if (px == 3 && py == 3) || (px == 4 && py == 3) {
            return C_WATER_LIGHT;
        }
        if px == 4 && py == 4 {
            return C_WATER;
        }
        return C_WATER_DEEP;
    }
    if door && (2..=5).contains(&px) && py >= 3 {
        if px == 2 || px == 5 {
            return C_WOOD_DARK;
        }
        if py == 3 {
            return C_WOOD_LIGHT;
        }
        if px == 4 && py == 5 {
            return C_GOLD;
        }
        return if px.is_multiple_of(2) {
            C_WOOD
        } else {
            C_WOOD_LIGHT
        };
    }
    let n = (px * 7 + py * 11) % 19;
    let base = if n == 0 { C_PLASTER_SHADE } else { C_PLASTER };
    if py == 6 || py == 7 {
        if px % 4 == 3 {
            C_PLASTER_SHADE
        } else {
            C_WOOD
        }
    } else if py == 0 {
        C_PLASTER_SHADE
    } else {
        base
    }
}

fn castle_wall_pixel(px: u32, py: u32) -> u8 {
    let brick_x = (px + ((py / 4) & 1) * 4) % 8;
    if py % 4 == 3 || brick_x == 7 {
        C_STONE_DARK
    } else if (px * 3 + py * 5).is_multiple_of(17) || py.is_multiple_of(4) {
        C_STONE_LIGHT
    } else {
        C_STONE
    }
}

fn castle_window_pixel(px: u32, py: u32) -> u8 {
    if (2..=5).contains(&px) && (2..=5).contains(&py) {
        if px == 2 || px == 5 || py == 2 || py == 5 {
            return C_STONE_DARK;
        }
        if py == 3 && (px == 3 || px == 4) {
            return C_GOLD;
        }
        return C_OUTLINE;
    }
    castle_wall_pixel(px, py)
}

fn castle_gate_pixel(px: u32, py: u32, right_half: bool) -> u8 {
    let local_x = px;
    if py >= 1 && ((right_half && local_x <= 5) || (!right_half && local_x >= 2)) {
        if py == 1 {
            return C_STONE_DARK;
        }
        if (right_half && local_x <= 1) || (!right_half && local_x >= 6) {
            // Stone jamb on the outer edge.
            return castle_wall_pixel(px, py);
        }
        if right_half {
            if local_x == 2 || local_x == 3 {
                return if py.is_multiple_of(2) {
                    C_WOOD
                } else {
                    C_WOOD_DARK
                };
            }
        } else if local_x == 4 || local_x == 5 {
            return if py.is_multiple_of(2) {
                C_WOOD
            } else {
                C_WOOD_DARK
            };
        }
        if py == 4 && ((right_half && local_x == 4) || (!right_half && local_x == 3)) {
            return C_GOLD;
        }
        return C_OUTLINE;
    }
    castle_wall_pixel(px, py)
}

fn battlement_pixel(px: u32, py: u32) -> u8 {
    if py < 4 {
        let merlon = (px % 4) < 2;
        if merlon {
            if py == 0 {
                C_STONE_LIGHT
            } else {
                C_STONE
            }
        } else if py == 3 {
            C_STONE_DARK
        } else {
            C_OUTLINE
        }
    } else {
        castle_wall_pixel(px, py)
    }
}

fn background_pixel(glyph: u8, px: u32, py: u32) -> u8 {
    match glyph {
        G_GRASS_A => grass_pixel(px, py, 0),
        G_GRASS_B => grass_pixel(px, py, 1),
        G_GRASS_FLOWERS => {
            if (px == 2 && py == 2) || (px == 5 && py == 5) {
                C_WHITE
            } else if (px == 3 && py == 2) || (px == 2 && py == 3) || (px == 5 && py == 6) {
                C_PINK
            } else if (px == 2 && py == 1) || (px == 4 && py == 2) {
                C_GOLD
            } else {
                grass_pixel(px, py, 0)
            }
        }
        G_GRASS_DARK => {
            if (px == 1 || px == 4) && py == 5 {
                C_GRASS_DARK
            } else if (px + py).is_multiple_of(4) {
                C_GRASS_LIGHT
            } else {
                grass_pixel(px, py, 2)
            }
        }
        G_PATH_A | G_PATH_B => {
            let variant = u32::from(glyph - G_PATH_A);
            let n = (px * 5 + py * 7 + px * py + variant * 3) % 11;
            if n == 0 {
                C_DIRT_DARK
            } else if n == 1 {
                C_SAND_DARK
            } else {
                C_DIRT
            }
        }
        G_WATER_A => water_pixel(px, py, 0),
        G_WATER_B => water_pixel(px, py, 1),
        G_WATER_C => water_pixel(px, py, 2),
        G_SAND_A => sand_pixel(px, py, 0),
        G_SAND_B => sand_pixel(px, py, 1),
        G_BRIDGE => {
            if px.is_multiple_of(4) {
                C_WOOD_DARK
            } else if py == 0 || py == 7 {
                C_WOOD
            } else {
                C_WOOD_LIGHT
            }
        }
        G_CLIFF_A | G_CLIFF_B => {
            let variant = u32::from(glyph - G_CLIFF_A);
            let crack = (px + py * 2 + variant * 3).is_multiple_of(7)
                || (px * 2 + py + variant).is_multiple_of(11);
            if crack {
                C_STONE_DARK
            } else if (py == 0 && px.is_multiple_of(3))
                || (px * 3 + py * 5 + variant).is_multiple_of(9)
            {
                C_STONE_LIGHT
            } else {
                C_STONE
            }
        }
        G_STONE_A | G_STONE_B => {
            let variant = u32::from(glyph - G_STONE_A);
            if py % 4 == 3 || (px + ((py / 4) & 1) * 4 + variant * 2) % 8 == 7 {
                C_STONE_DARK
            } else if py.is_multiple_of(4) {
                C_STONE_LIGHT
            } else {
                C_STONE
            }
        }
        G_HOUSE_WALL => wall_pixel(px, py, false, false),
        G_HOUSE_WINDOW => wall_pixel(px, py, true, false),
        G_HOUSE_DOOR => wall_pixel(px, py, false, true),
        G_ROOF_RED_A => roof_pixel(px, py, C_ROOF_RED, C_ROOF_RED_LIGHT, C_ROOF_RED_DARK, false),
        G_ROOF_RED_RIDGE => roof_pixel(px, py, C_ROOF_RED, C_ROOF_RED_LIGHT, C_ROOF_RED_DARK, true),
        G_ROOF_BLUE_A => roof_pixel(
            px,
            py,
            C_ROOF_BLUE,
            C_ROOF_BLUE_LIGHT,
            C_ROOF_BLUE_DARK,
            false,
        ),
        G_ROOF_BLUE_RIDGE => roof_pixel(
            px,
            py,
            C_ROOF_BLUE,
            C_ROOF_BLUE_LIGHT,
            C_ROOF_BLUE_DARK,
            true,
        ),
        G_CASTLE_WALL => castle_wall_pixel(px, py),
        G_CASTLE_WINDOW => castle_window_pixel(px, py),
        G_CASTLE_GATE_LEFT => castle_gate_pixel(px, py, false),
        G_CASTLE_GATE_RIGHT => castle_gate_pixel(px, py, true),
        G_BATTLEMENT => battlement_pixel(px, py),
        G_TOWER_ROOF => roof_pixel(
            px,
            py,
            C_ROOF_BLUE,
            C_ROOF_BLUE_LIGHT,
            C_ROOF_BLUE_DARK,
            false,
        ),
        G_TOWER_ROOF_RIDGE => roof_pixel(
            px,
            py,
            C_ROOF_BLUE,
            C_ROOF_BLUE_LIGHT,
            C_ROOF_BLUE_DARK,
            true,
        ),
        _ => C_OUTLINE,
    }
}

fn in_circle(x: i32, y: i32, cx: i32, cy: i32, radius_sq: i32) -> bool {
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius_sq
}

fn tree_canopy(x: i32, y: i32) -> bool {
    in_circle(x, y, 7, 5, 22)
        || in_circle(x, y, 3, 7, 13)
        || in_circle(x, y, 12, 7, 13)
        || in_circle(x, y, 7, 10, 14)
}

fn tree_pixel(quadrant: u8, px: u32, py: u32) -> u8 {
    let x = px as i32 + if quadrant & 1 != 0 { 8 } else { 0 };
    let y = py as i32 + if quadrant & 2 != 0 { 8 } else { 0 };

    if tree_canopy(x, y) {
        let edge = !tree_canopy(x - 1, y)
            || !tree_canopy(x + 1, y)
            || !tree_canopy(x, y - 1)
            || !tree_canopy(x, y + 1)
            || x <= 0
            || x >= 15
            || y <= 0;
        if edge {
            return C_TREE_DARK;
        }
        let shade = (x - 7) + (y - 6);
        let n = (x * 5 + y * 3) % 9;
        if shade + n <= -5 {
            return C_TREE_HILITE;
        }
        if shade <= -1 {
            return C_TREE_LIGHT;
        }
        if shade <= 4 {
            return C_TREE;
        }
        return C_TREE_DARK;
    }

    // Trunk and roots behind the canopy.
    if (6..=9).contains(&x) && (11..=15).contains(&y) {
        if x == 6 || x == 9 || y == 15 {
            return C_WOOD_DARK;
        }
        if x == 7 && y < 14 {
            return C_WOOD_LIGHT;
        }
        return C_WOOD;
    }
    if y >= 14 && (x == 5 || x == 10) {
        return C_WOOD_DARK;
    }
    0
}

fn hero_top_pixel(px: u32, py: u32) -> u8 {
    let (x, y) = (px as i32, py as i32);
    if y == 1 && (3..=4).contains(&x) {
        return C_TUNIC_GREEN_LIGHT;
    }
    if y == 2 && (2..=5).contains(&x) {
        return if x == 2 {
            C_TUNIC_GREEN
        } else {
            C_TUNIC_GREEN_LIGHT
        };
    }
    if y == 3 && (1..=6).contains(&x) {
        return if x <= 2 {
            C_TUNIC_GREEN_LIGHT
        } else {
            C_TUNIC_GREEN
        };
    }
    if (4..=6).contains(&y) && (2..=5).contains(&x) {
        if y == 5 && (x == 2 || x == 5) {
            return C_EYE;
        }
        if y == 6 && (x == 3 || x == 4) {
            return C_SKIN_SHADE;
        }
        return C_SKIN;
    }
    if y == 7 && (2..=5).contains(&x) {
        return C_TUNIC_GREEN;
    }
    0
}

fn hero_bottom_pixel(px: u32, py: u32) -> u8 {
    let (x, y) = (px as i32, py as i32);
    if (0..=2).contains(&y) && (2..=5).contains(&x) {
        if y == 0 && (x == 2 || x == 5) {
            return C_TUNIC_GREEN_LIGHT;
        }
        return C_TUNIC_GREEN;
    }
    if (1..=2).contains(&y) && (x == 1 || x == 6) {
        return C_SKIN;
    }
    if y == 3 && (2..=5).contains(&x) {
        return if x == 3 { C_GOLD } else { C_WOOD_DARK };
    }
    if y == 4 && (2..=5).contains(&x) {
        return C_TUNIC_GREEN;
    }
    if (5..=7).contains(&y) && ((2..=3).contains(&x) || (4..=5).contains(&x)) {
        if y == 7 {
            return C_WOOD_DARK;
        }
        return if (x + y) % 2 == 0 {
            C_WOOD
        } else {
            C_WOOD_LIGHT
        };
    }
    0
}

fn npc_top_pixel(px: u32, py: u32) -> u8 {
    let (x, y) = (px as i32, py as i32);
    if y == 1 && (2..=5).contains(&x) {
        return C_GOLD;
    }
    if y == 2 && (2..=5).contains(&x) {
        return if x <= 3 { C_GOLD } else { C_WOOD_LIGHT };
    }
    if y == 3 && (1..=6).contains(&x) {
        return C_GOLD;
    }
    if (4..=6).contains(&y) && (2..=5).contains(&x) {
        if y == 5 && (x == 2 || x == 5) {
            return C_EYE;
        }
        if y == 6 && (x == 3 || x == 4) {
            return C_HAIR;
        }
        return C_SKIN;
    }
    0
}

fn npc_bottom_pixel(px: u32, py: u32) -> u8 {
    let (x, y) = (px as i32, py as i32);
    if (0..=4).contains(&y) && (2..=5).contains(&x) {
        if y == 1 && x <= 3 {
            return C_TUNIC_BLUE_LIGHT;
        }
        if y == 3 {
            return C_WOOD_DARK;
        }
        return C_TUNIC_BLUE;
    }
    if (1..=2).contains(&y) && (x == 1 || x == 6) {
        return C_SKIN;
    }
    if (5..=7).contains(&y) && ((2..=3).contains(&x) || (4..=5).contains(&x)) {
        if y == 7 {
            return C_WOOD_DARK;
        }
        return C_WOOD;
    }
    0
}

fn tall_grass_pixel(px: u32, py: u32) -> u8 {
    let blade = (px == 1 && py >= 2)
        || (px == 4 && py >= 1)
        || (px == 6 && py >= 3)
        || (px == 2 && py >= 5)
        || (px == 5 && py >= 5);
    if blade {
        if py <= 2 {
            return C_TREE_HILITE;
        }
        if (px + py).is_multiple_of(3) {
            return C_TREE_LIGHT;
        }
        return C_GRASS_LIGHT;
    }
    0
}

fn flowers_pixel(px: u32, py: u32) -> u8 {
    let fx1 = px as i32 - 2;
    let fy1 = py as i32 - 2;
    let fx2 = px as i32 - 5;
    let fy2 = py as i32 - 5;
    let d1 = fx1 * fx1 + fy1 * fy1;
    let d2 = fx2 * fx2 + fy2 * fy2;
    if d1 == 0 || d2 == 0 {
        return C_GOLD;
    }
    if d1 == 1 || d1 == 2 {
        return C_WHITE;
    }
    if d2 == 1 || d2 == 2 {
        return C_PINK;
    }
    if (px == 2 && (py == 3 || py == 4))
        || (px == 5 && (py == 6 || py == 7))
        || (px == 1 && py == 2)
        || (px == 6 && py == 5)
    {
        return C_GRASS_LIGHT;
    }
    0
}

fn waterfall_pixel(px: u32, py: u32, variant: u32) -> u8 {
    let x = (px + variant * 2) % 8;
    let stream = (x == 1 && (py + variant) % 5 < 3)
        || (x == 4 && (py + variant + 1) % 5 < 3)
        || (x == 6 && (py + variant) % 4 < 2);
    if stream {
        if (py + x + variant).is_multiple_of(4) {
            return C_FOAM;
        }
        return C_WATER_LIGHT;
    }
    if x == 2 && !(py + variant).is_multiple_of(3) {
        return C_FOAM;
    }
    0
}

fn smoke_pixel(px: u32, py: u32) -> u8 {
    let x = px as i32;
    let y = py as i32;
    if in_circle(x, y, 3, 5, 5) || in_circle(x, y, 5, 2, 3) {
        if in_circle(x, y, 4, 4, 2) {
            C_WHITE
        } else if (x + y) % 3 == 0 {
            C_SMOKE_SHADE
        } else {
            C_SMOKE
        }
    } else {
        0
    }
}

fn bridge_rail_pixel(px: u32, py: u32) -> u8 {
    if py == 0 || py == 7 {
        if px.is_multiple_of(4) {
            C_WOOD_DARK
        } else {
            C_WOOD_LIGHT
        }
    } else if py == 1 || py == 6 {
        C_WOOD
    } else {
        0
    }
}

fn ui_bg_pixel(px: u32, py: u32) -> u8 {
    if (px + py * 2).is_multiple_of(7) {
        C_UI_BG_LIGHT
    } else {
        C_UI_BG
    }
}

fn panel_tile_pixel(top: bool, bottom: bool, left: bool, right: bool, px: u32, py: u32) -> u8 {
    let on_top = top && py < 2;
    let on_bottom = bottom && py >= 6;
    let on_left = left && px < 2;
    let on_right = right && px >= 6;
    if on_top || on_bottom || on_left || on_right {
        let outer =
            (top && py == 0) || (bottom && py == 7) || (left && px == 0) || (right && px == 7);
        if outer {
            C_UI_BORDER_DARK
        } else {
            C_GOLD
        }
    } else {
        ui_bg_pixel(px, py)
    }
}

const FONT_UI_M: [u8; 7] = [
    0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
];
const FONT_UI_A: [u8; 7] = [
    0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
];
const FONT_UI_P: [u8; 7] = [
    0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
];

fn ui_letter_pixel(rows: &[u8; 7], px: u32, py: u32) -> u8 {
    if (1..=7).contains(&py) && (1..=5).contains(&px) {
        let row = rows[(py - 1) as usize];
        if (row & (1u8 << (5 - px))) != 0 {
            return C_WHITE;
        }
    }
    ui_bg_pixel(px, py)
}

fn ui_heart_pixel(px: u32, py: u32) -> u8 {
    let (x, y) = (px as i32, py as i32);
    let heart = (y == 1 && (x == 1 || x == 2 || x == 5 || x == 6))
        || (y == 2 && (0..=7).contains(&x))
        || (y == 3 && (0..=7).contains(&x))
        || (y == 4 && (1..=6).contains(&x))
        || (y == 5 && (2..=5).contains(&x))
        || (y == 6 && (3..=4).contains(&x));
    if heart {
        if x == 1 && y == 2 {
            C_WHITE
        } else if x == 2 && y == 2 {
            C_PINK
        } else {
            C_ROOF_RED_LIGHT
        }
    } else {
        ui_bg_pixel(px, py)
    }
}

fn ui_coin_pixel(px: u32, py: u32) -> u8 {
    let x = px as i32 - 3;
    let y = py as i32 - 3;
    let dist = x * x + y * y;
    if dist <= 12 {
        if dist >= 10 {
            C_UI_BORDER_DARK
        } else if (x == -1 && y == -1) || dist <= 2 {
            C_WHITE
        } else {
            C_GOLD
        }
    } else {
        ui_bg_pixel(px, py)
    }
}

fn ui_pixel(glyph: u8, px: u32, py: u32) -> u8 {
    match glyph {
        G_UI_PANEL_TL => panel_tile_pixel(true, false, true, false, px, py),
        G_UI_PANEL_T => panel_tile_pixel(true, false, false, false, px, py),
        G_UI_PANEL_TR => panel_tile_pixel(true, false, false, true, px, py),
        G_UI_PANEL_L => panel_tile_pixel(false, false, true, false, px, py),
        G_UI_PANEL_R => panel_tile_pixel(false, false, false, true, px, py),
        G_UI_PANEL_BL => panel_tile_pixel(false, true, true, false, px, py),
        G_UI_PANEL_B => panel_tile_pixel(false, true, false, false, px, py),
        G_UI_PANEL_BR => panel_tile_pixel(false, true, false, true, px, py),
        G_UI_PANEL_CENTER => ui_bg_pixel(px, py),
        G_UI_FONT_M => ui_letter_pixel(&FONT_UI_M, px, py),
        G_UI_FONT_A => ui_letter_pixel(&FONT_UI_A, px, py),
        G_UI_FONT_P => ui_letter_pixel(&FONT_UI_P, px, py),
        G_UI_HEART => ui_heart_pixel(px, py),
        G_UI_COIN => ui_coin_pixel(px, py),
        _ => 0,
    }
}

fn foreground_pixel(glyph: u8, px: u32, py: u32) -> u8 {
    match glyph {
        G_TREE_TL => tree_pixel(0, px, py),
        G_TREE_TR => tree_pixel(1, px, py),
        G_TREE_BL => tree_pixel(2, px, py),
        G_TREE_BR => tree_pixel(3, px, py),
        G_HERO_TOP => hero_top_pixel(px, py),
        G_HERO_BOTTOM => hero_bottom_pixel(px, py),
        G_NPC_TOP => npc_top_pixel(px, py),
        G_NPC_BOTTOM => npc_bottom_pixel(px, py),
        G_TALL_GRASS => tall_grass_pixel(px, py),
        G_FLOWERS => flowers_pixel(px, py),
        G_WATERFALL_LEFT => waterfall_pixel(px, py, 0),
        G_WATERFALL_RIGHT => waterfall_pixel(px, py, 1),
        G_SMOKE => smoke_pixel(px, py),
        G_BRIDGE_RAIL => bridge_rail_pixel(px, py),
        G_TRANSPARENT => 0,
        _ => 0,
    }
}

fn glyph_pixel(glyph: u8, px: u32, py: u32) -> u8 {
    if glyph >= G_UI_PANEL_TL {
        ui_pixel(glyph, px, py)
    } else if glyph >= G_TREE_TL {
        foreground_pixel(glyph, px, py)
    } else {
        background_pixel(glyph, px, py)
    }
}

fn program_font() {
    for glyph in 0..=G_UI_COIN {
        for py in 0..8u32 {
            for px in 0..8u32 {
                write_byte(
                    font_addr(glyph, py as u8, px as u8),
                    glyph_pixel(glyph, px, py),
                );
            }
        }
    }
}

fn program_char_maps() {
    let bg_base = GFX2D_CHAR_MAP_BASE;
    let fg_base = gfx2d_char_map_layer_addr(1);
    let ui_base = gfx2d_char_map_layer_addr(2);
    for tile_y in 0..TILE_ROWS {
        for tile_x in 0..TILE_COLUMNS {
            let index = tile_y * TILE_COLUMNS + tile_x;
            write_byte(bg_base + index, background_tile(tile_x, tile_y));
            write_byte(fg_base + index, foreground_tile(tile_x, tile_y));
            write_byte(ui_base + index, ui_tile(tile_x, tile_y));
        }
    }
}

fn background_index(x: u32, y: u32) -> u8 {
    let tx = (x / 8) % TILE_COLUMNS;
    let ty = (y / 8) % TILE_ROWS;
    glyph_pixel(background_tile(tx, ty), x % 8, y % 8)
}

fn foreground_index(x: u32, y: u32) -> u8 {
    let tx = (x / 8) % TILE_COLUMNS;
    let ty = (y / 8) % TILE_ROWS;
    glyph_pixel(foreground_tile(tx, ty), x % 8, y % 8)
}

fn ui_index(x: u32, y: u32) -> u8 {
    let tx = (x / 8) % TILE_COLUMNS;
    let ty = (y / 8) % TILE_ROWS;
    glyph_pixel(ui_tile(tx, ty), x % 8, y % 8)
}

fn expected_word(x: u32, y: u32) -> u32 {
    let ui = ui_index(x, y);
    let fg = foreground_index(x, y);
    let index = if ui != 0 {
        ui
    } else if fg != 0 {
        fg
    } else {
        background_index(x, y)
    };
    palette_color(index)
}

fn configure_layers() {
    write_word(gfx2d_scroll_x_addr(0), 0);
    write_word(gfx2d_scroll_y_addr(0), 0);
    write_word(gfx2d_scroll_x_addr(1), 0);
    write_word(gfx2d_scroll_y_addr(1), 0);
    write_word(gfx2d_scroll_x_addr(2), 0);
    write_word(gfx2d_scroll_y_addr(2), 0);
    write_word(
        gfx2d_layer_enable_addr(),
        GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND | GFX2D_LAYER_ENABLE_UI,
    );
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

fn verify_frame(base: u32) {
    for y in 0..ACTIVE_HEIGHT {
        let row_base = base + y * FRAME_STRIDE;
        for x in 0..ACTIVE_WIDTH {
            let addr = row_base + x * 4;
            if read_word(addr) != expected_word(x, y) {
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
    program_char_maps();

    configure_layers();
    trigger_frame(FRAME_BASE);
    wait_for_frame(baseline_frame_index.wrapping_add(1));
    verify_frame(FRAME_BASE);

    common::write_tohost(common::SUCCESS_CODE)
}
