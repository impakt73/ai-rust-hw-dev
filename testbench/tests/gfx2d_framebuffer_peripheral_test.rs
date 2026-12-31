use std::collections::HashMap;

use riscv_core::AsDynamicVerilatedModel;
use riscv_core::{
    create_gfx2d_framebuffer_peripheral_runtime, Gfx2dFramebufferPeripheralTestWrapper,
};
use riscv_shared::bus::{
    gfx2d_char_map_layer_addr, gfx2d_frame_index_addr, gfx2d_framebuffer_base_addr,
    gfx2d_framebuffer_start_addr, gfx2d_framebuffer_status_addr, gfx2d_framebuffer_stride_addr,
    gfx2d_layer_enable_addr, gfx2d_scroll_x_addr, gfx2d_scroll_y_addr, GFX2D_BASE,
    GFX2D_FRAMEBUFFER_START_TRIGGER, GFX2D_FRAMEBUFFER_STATUS_BUSY, GFX2D_FRAMEBUFFER_STATUS_DONE,
    GFX2D_FRAMEBUFFER_STATUS_ERROR, GFX2D_LAYER_ENABLE_BACKGROUND, GFX2D_LAYER_ENABLE_FOREGROUND,
    GFX2D_LAYER_ENABLE_RESET, GFX2D_LAYER_ENABLE_UI,
};

const GFX2D_SCROLL_X_ADDR: u32 = gfx2d_scroll_x_addr(0);
const GFX2D_SCROLL_Y_ADDR: u32 = gfx2d_scroll_y_addr(0);
const GFX2D_LAYER_ENABLE_ADDR: u32 = gfx2d_layer_enable_addr();
const GFX2D_FRAME_START_ADDR: u32 = gfx2d_framebuffer_start_addr();
const GFX2D_FRAME_INDEX_ADDR: u32 = gfx2d_frame_index_addr();
const GFX2D_FB_BASE_ADDR: u32 = gfx2d_framebuffer_base_addr();
const GFX2D_FB_STRIDE_ADDR: u32 = gfx2d_framebuffer_stride_addr();
const GFX2D_STATUS_ADDR: u32 = gfx2d_framebuffer_status_addr();
const GFX2D_CHAR_MAP_BASE_ADDR: u32 = 0x3000_1000;
const GFX2D_FONT_BASE_ADDR: u32 = 0x3000_4000;
const GFX2D_PALETTE_BASE_ADDR: u32 = 0x3000_2000;
const MEM_SIZE_BYTE: u8 = 0;
const MEM_SIZE_HALFWORD: u8 = 1;
const MEM_SIZE_WORD: u8 = 2;
const ACCESS_TIMEOUT_TICKS: usize = 4096;
const FRAME_TIMEOUT_POLLS: usize = 50_000;

const ACTIVE_WIDTH: u8 = 16;
const ACTIVE_HEIGHT: u8 = 16;
const MIN_STRIDE: u32 = (ACTIVE_WIDTH as u32) * 4;
const SCROLL_X_WRAP_MASK: u8 = ACTIVE_WIDTH - 1;
const SCROLL_Y_WRAP_MASK: u8 = ACTIVE_HEIGHT - 1;
const CHAR_MAP: [u8; 4] = [1, 2, 3, 4];
const FONT_ROWS: [[u8; 8]; 5] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
    [0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00],
    [0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0],
    [0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F],
];
// Palette writes include a non-zero top byte to verify it is ignored.
const PALETTE_WRITE0: u32 = 0xAA11_2233;
const PALETTE_WRITE1: u32 = 0x55AA_BBCC;
const EXPECTED_PALETTE0: u32 = 0x0011_2233;
const EXPECTED_PALETTE1: u32 = 0x00AA_BBCC;
const PADDING_SENTINEL: u32 = 0xDEAD_BEEF;

macro_rules! with_gfx2d_framebuffer_dut {
    (|$dut:ident| $body:block) => {{
        let runtime = create_gfx2d_framebuffer_peripheral_runtime()
            .expect("Failed to create gfx2d framebuffer runtime");
        let $dut = runtime
            .create_model_simple::<Gfx2dFramebufferPeripheralTestWrapper>()
            .expect("Failed to create gfx2d framebuffer model");
        $body
    }};
}

fn font_addr(glyph: u8, row: u8, col: u8) -> u32 {
    GFX2D_FONT_BASE_ADDR + (u32::from(glyph) << 6) + (u32::from(row) << 3) + u32::from(col)
}

fn palette_addr(index: u8) -> u32 {
    GFX2D_PALETTE_BASE_ADDR + (u32::from(index) << 2)
}

fn expected_pixel(x: u8, y: u8) -> u32 {
    let tile_x = usize::from(x / 8);
    let tile_y = usize::from(y / 8);
    let glyph = usize::from(CHAR_MAP[(tile_y * 2) + tile_x]);
    let glyph_row = FONT_ROWS[glyph][usize::from(y % 8)];
    if ((glyph_row >> (7 - (x % 8))) & 1) != 0 {
        EXPECTED_PALETTE1
    } else {
        EXPECTED_PALETTE0
    }
}

fn expected_scrolled_pixel(x: u8, y: u8, scroll_x: u8, scroll_y: u8) -> u32 {
    expected_pixel(
        (x.wrapping_add(scroll_x)) & SCROLL_X_WRAP_MASK,
        (y.wrapping_add(scroll_y)) & SCROLL_Y_WRAP_MASK,
    )
}

#[derive(Clone, Copy, Debug)]
struct PreEdge {
    a_fire: bool,
    a_addr: u32,
    a_wdata: u32,
    a_we: u8,
    a_size: u8,
    d_fire: bool,
}

struct MemoryModel {
    words: HashMap<u32, u32>,
    write_log: Vec<(u32, u32)>,
    protocol_errors: Vec<String>,
    pending_resp: bool,
    resp_delay_remaining: u32,
    d_valid: bool,
    a_ready: bool,
    rng_seed: u64,
    rng_state: u64,
    a_ready_percent: u32,
    max_resp_delay: u32,
    force_a_stall: bool,
    prev_a_valid: bool,
    prev_a_ready: bool,
    prev_a_addr: u32,
    prev_a_wdata: u32,
    prev_a_we: u8,
    prev_a_size: u8,
    prev_d_valid: bool,
    prev_d_ready: bool,
}

impl MemoryModel {
    fn new(seed: u64, a_ready_percent: u32, max_resp_delay: u32) -> Self {
        let seed = seed | 1;
        let mut model = Self {
            words: HashMap::new(),
            write_log: Vec::new(),
            protocol_errors: Vec::new(),
            pending_resp: false,
            resp_delay_remaining: 0,
            d_valid: false,
            a_ready: false,
            rng_seed: seed,
            rng_state: seed,
            a_ready_percent,
            max_resp_delay,
            force_a_stall: false,
            prev_a_valid: false,
            prev_a_ready: false,
            prev_a_addr: 0,
            prev_a_wdata: 0,
            prev_a_we: 0,
            prev_a_size: 0,
            prev_d_valid: false,
            prev_d_ready: false,
        };
        model.a_ready = model.compute_a_ready();
        model
    }

    fn reset_state(&mut self) {
        self.words.clear();
        self.write_log.clear();
        self.protocol_errors.clear();
        self.pending_resp = false;
        self.resp_delay_remaining = 0;
        self.d_valid = false;
        self.rng_state = self.rng_seed;
        self.force_a_stall = false;
        self.prev_a_valid = false;
        self.prev_a_ready = false;
        self.prev_a_addr = 0;
        self.prev_a_wdata = 0;
        self.prev_a_we = 0;
        self.prev_a_size = 0;
        self.prev_d_valid = false;
        self.prev_d_ready = false;
        self.a_ready = self.compute_a_ready();
    }

    fn rng_next(&mut self) -> u32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        (x & 0xFFFF_FFFF) as u32
    }

    fn compute_a_ready(&mut self) -> bool {
        if self.force_a_stall {
            return false;
        }
        match self.a_ready_percent {
            0 => false,
            1..=99 => (self.rng_next() % 100) < self.a_ready_percent,
            _ => true,
        }
    }

    fn choose_resp_delay(&mut self) -> u32 {
        if self.max_resp_delay == 0 {
            0
        } else {
            self.rng_next() % (self.max_resp_delay + 1)
        }
    }

    fn drive(&self, dut: &mut Gfx2dFramebufferPeripheralTestWrapper<'_>) {
        dut.master_mem_a_ready = u8::from(self.a_ready);
        dut.master_mem_d_rdata = 0;
        dut.master_mem_d_valid = u8::from(self.d_valid);
    }

    fn sample_pre_edge(
        &mut self,
        a_valid: bool,
        a_addr: u32,
        a_wdata: u32,
        a_we: u8,
        a_size: u8,
        d_ready: bool,
    ) -> PreEdge {
        if self.prev_a_valid && !self.prev_a_ready {
            if !a_valid {
                self.protocol_errors
                    .push("master a_valid dropped while stalled".to_string());
            } else if a_addr != self.prev_a_addr
                || a_wdata != self.prev_a_wdata
                || a_we != self.prev_a_we
                || a_size != self.prev_a_size
            {
                self.protocol_errors
                    .push("master a payload changed while stalled".to_string());
            }
        }
        if self.prev_d_valid && !self.prev_d_ready && !d_ready {
            self.protocol_errors
                .push("master d_ready dropped while response pending".to_string());
        }

        let a_fire = a_valid && self.a_ready;
        let d_fire = self.d_valid && d_ready;
        if a_fire && self.pending_resp && !d_fire {
            self.protocol_errors
                .push("master issued a new write before prior response".to_string());
        }

        self.prev_a_valid = a_valid;
        self.prev_a_ready = self.a_ready;
        self.prev_a_addr = a_addr;
        self.prev_a_wdata = a_wdata;
        self.prev_a_we = a_we;
        self.prev_a_size = a_size;
        self.prev_d_valid = self.d_valid;
        self.prev_d_ready = d_ready;

        PreEdge {
            a_fire,
            a_addr,
            a_wdata,
            a_we,
            a_size,
            d_fire,
        }
    }

    fn post_edge_update(&mut self, pre: PreEdge) {
        if pre.d_fire {
            self.pending_resp = false;
            self.d_valid = false;
            self.resp_delay_remaining = 0;
        }
        if pre.a_fire {
            if pre.a_we != 1 || pre.a_size != 2 || (pre.a_addr & 3) != 0 {
                self.protocol_errors.push(format!(
                    "master write protocol error addr=0x{:08x} we={} size={}",
                    pre.a_addr, pre.a_we, pre.a_size
                ));
            }
            self.words.insert(pre.a_addr, pre.a_wdata);
            self.write_log.push((pre.a_addr, pre.a_wdata));
            self.pending_resp = true;
            self.resp_delay_remaining = self.choose_resp_delay();
            self.d_valid = self.resp_delay_remaining == 0;
        } else if self.pending_resp && !pre.d_fire {
            if self.resp_delay_remaining > 0 {
                self.resp_delay_remaining -= 1;
            }
            self.d_valid = self.resp_delay_remaining == 0;
        } else if !self.pending_resp {
            self.d_valid = false;
        }
        self.a_ready = self.compute_a_ready();
    }
}

struct Harness<'a> {
    dut: Gfx2dFramebufferPeripheralTestWrapper<'a>,
    memory: MemoryModel,
    sys_half: u64,
    render_half: u64,
    time: u64,
    sys_next: u64,
    render_next: u64,
    sys_level: bool,
    render_level: bool,
}

impl<'a> Harness<'a> {
    fn new(
        mut dut: Gfx2dFramebufferPeripheralTestWrapper<'a>,
        sys_half: u64,
        render_half: u64,
        seed: u64,
        a_ready_percent: u32,
        max_resp_delay: u32,
    ) -> Self {
        assert!(sys_half > 0);
        assert!(render_half > 0);
        dut.rst = 0;
        dut.mem_a_addr = 0;
        dut.mem_a_wdata = 0;
        dut.mem_a_we = 0;
        dut.mem_a_size = 0;
        dut.mem_a_valid = 0;
        dut.mem_d_ready = 0;
        dut.master_mem_a_ready = 0;
        dut.master_mem_d_rdata = 0;
        dut.master_mem_d_valid = 0;
        dut.sys_clk = 0;
        dut.render_clk = 0;
        dut.eval();

        let memory = MemoryModel::new(seed, a_ready_percent, max_resp_delay);
        let mut harness = Self {
            dut,
            memory,
            sys_half,
            render_half,
            time: 0,
            sys_next: sys_half,
            render_next: render_half,
            sys_level: false,
            render_level: false,
        };
        harness.memory.drive(&mut harness.dut);
        harness.dut.eval();
        harness
    }

    fn set_memory_policy(&mut self, seed: u64, a_ready_percent: u32, max_resp_delay: u32) {
        let seed = seed | 1;
        self.memory.rng_seed = seed;
        self.memory.rng_state = seed;
        self.memory.a_ready_percent = a_ready_percent;
        self.memory.max_resp_delay = max_resp_delay;
        self.memory.reset_state();
        self.memory.drive(&mut self.dut);
        self.dut.eval();
    }

    fn set_force_a_stall(&mut self, stall: bool) {
        self.memory.force_a_stall = stall;
        self.memory.a_ready = self.memory.compute_a_ready();
        self.memory.drive(&mut self.dut);
        self.dut.eval();
    }

    fn advance_to(&mut self, target: u64) {
        loop {
            let next = self.sys_next.min(self.render_next);
            if next > target {
                break;
            }
            self.time = next;
            let sys_toggle = self.sys_next == next;
            let render_toggle = self.render_next == next;
            let sys_rising = sys_toggle && !self.sys_level;
            let pre = if sys_rising {
                let a_valid = self.dut.master_mem_a_valid != 0;
                let a_addr = self.dut.master_mem_a_addr;
                let a_wdata = self.dut.master_mem_a_wdata;
                let a_we = self.dut.master_mem_a_we;
                let a_size = self.dut.master_mem_a_size;
                let d_ready = self.dut.master_mem_d_ready != 0;
                Some(
                    self.memory
                        .sample_pre_edge(a_valid, a_addr, a_wdata, a_we, a_size, d_ready),
                )
            } else {
                None
            };

            if sys_toggle {
                self.sys_level = !self.sys_level;
                self.sys_next = next + self.sys_half;
                self.dut.sys_clk = u8::from(self.sys_level);
            }
            if render_toggle {
                self.render_level = !self.render_level;
                self.render_next = next + self.render_half;
                self.dut.render_clk = u8::from(self.render_level);
            }
            self.dut.eval();

            if let Some(pre) = pre {
                self.memory.post_edge_update(pre);
                self.memory.drive(&mut self.dut);
                self.dut.eval();
            }
        }
        self.time = target;
    }

    fn tick(&mut self) {
        let target = self.time + 2 * self.sys_half;
        self.advance_to(target);
    }

    fn tick_n(&mut self, cycles: usize) {
        for _ in 0..cycles {
            self.tick();
        }
    }

    fn reset(&mut self) {
        self.dut.mem_a_addr = 0;
        self.dut.mem_a_wdata = 0;
        self.dut.mem_a_we = 0;
        self.dut.mem_a_size = 0;
        self.dut.mem_a_valid = 0;
        self.dut.mem_d_ready = 0;
        self.memory.reset_state();
        self.memory.drive(&mut self.dut);
        self.dut.rst = 1;
        self.dut.eval();
        self.tick_n(16);
        self.dut.rst = 0;
        self.dut.eval();
        self.tick_n(16);
    }

    fn wait_for_response(&mut self) -> u32 {
        for _ in 0..ACCESS_TIMEOUT_TICKS {
            if self.dut.mem_d_valid != 0 {
                let rdata = self.dut.mem_d_rdata;
                self.dut.mem_d_ready = 1;
                self.dut.eval();
                self.tick();
                self.dut.mem_d_ready = 0;
                self.dut.eval();
                return rdata;
            }
            self.tick();
        }
        panic!("timed out waiting for gfx2d framebuffer MMIO response");
    }

    fn write_access_with_size(&mut self, addr: u32, wdata: u32, size: u8) {
        self.dut.mem_a_addr = addr;
        self.dut.mem_a_wdata = wdata;
        self.dut.mem_a_we = 1;
        self.dut.mem_a_size = size;
        self.dut.mem_a_valid = 1;
        self.dut.eval();
        assert_eq!(
            self.dut.mem_a_ready, 1,
            "expected system bus request to be accepted"
        );
        self.tick();
        self.dut.mem_a_valid = 0;
        self.dut.mem_a_we = 0;
        self.dut.eval();
        let rdata = self.wait_for_response();
        assert_eq!(rdata, 0, "writes should acknowledge with zero data");
    }

    fn write_access(&mut self, addr: u32, wdata: u32) {
        self.write_access_with_size(addr, wdata, MEM_SIZE_WORD);
    }

    fn write_access_with_size_and_trigger_now(&mut self, addr: u32, wdata: u32, size: u8) {
        self.dut.mem_a_addr = addr;
        self.dut.mem_a_wdata = wdata;
        self.dut.mem_a_we = 1;
        self.dut.mem_a_size = size;
        self.dut.mem_a_valid = 1;
        self.dut.eval();
        assert_eq!(
            self.dut.mem_a_ready, 1,
            "expected final RAM write to be accepted"
        );
        self.tick();

        // Present FRAME_START immediately without waiting for the RAM write
        // response, then drain both write responses.
        self.dut.mem_a_addr = GFX2D_FRAME_START_ADDR;
        self.dut.mem_a_wdata = GFX2D_FRAMEBUFFER_START_TRIGGER;
        self.dut.mem_a_we = 1;
        self.dut.mem_a_size = MEM_SIZE_WORD;
        self.dut.mem_a_valid = 1;
        let mut trigger_accepted = false;
        let mut responses_consumed = 0u32;
        for _ in 0..ACCESS_TIMEOUT_TICKS {
            self.dut.mem_d_ready = u8::from(self.dut.mem_d_valid != 0);
            self.dut.eval();
            let trigger_will_accept = !trigger_accepted && self.dut.mem_a_ready != 0;
            let response_will_consume = self.dut.mem_d_valid != 0 && self.dut.mem_d_ready != 0;
            self.tick();
            if trigger_will_accept {
                trigger_accepted = true;
                self.dut.mem_a_valid = 0;
                self.dut.mem_a_we = 0;
                self.dut.eval();
            }
            if response_will_consume {
                responses_consumed += 1;
            }
            if trigger_accepted && responses_consumed == 2 {
                break;
            }
        }
        self.dut.mem_a_valid = 0;
        self.dut.mem_a_we = 0;
        self.dut.mem_d_ready = 0;
        self.dut.eval();
        assert!(
            trigger_accepted,
            "timed out presenting FRAME_START immediately after RAM write"
        );
        assert_eq!(
            responses_consumed, 2,
            "expected responses for both the RAM write and FRAME_START"
        );
    }

    fn read_access_with_size(&mut self, addr: u32, size: u8) -> u32 {
        self.dut.mem_a_addr = addr;
        self.dut.mem_a_wdata = 0;
        self.dut.mem_a_we = 0;
        self.dut.mem_a_size = size;
        self.dut.mem_a_valid = 1;
        self.dut.eval();
        assert_eq!(
            self.dut.mem_a_ready, 1,
            "expected system bus request to be accepted"
        );
        self.tick();
        self.dut.mem_a_valid = 0;
        self.dut.eval();
        self.wait_for_response()
    }

    fn read_access(&mut self, addr: u32) -> u32 {
        self.read_access_with_size(addr, MEM_SIZE_WORD)
    }

    fn load_test_pattern(&mut self) {
        for (index, glyph) in CHAR_MAP.iter().enumerate() {
            self.write_access_with_size(
                GFX2D_CHAR_MAP_BASE_ADDR + u32::try_from(index).unwrap(),
                u32::from(*glyph),
                MEM_SIZE_BYTE,
            );
        }

        for (glyph, rows) in FONT_ROWS.iter().enumerate() {
            for (row, bits) in rows.iter().enumerate() {
                for col in 0..8 {
                    let palette_index = u32::from(((bits >> (7 - col)) & 1) != 0);
                    self.write_access_with_size(
                        font_addr(glyph as u8, row as u8, col as u8),
                        palette_index,
                        MEM_SIZE_BYTE,
                    );
                }
            }
        }

        self.write_access(palette_addr(0), PALETTE_WRITE0);
        self.write_access(palette_addr(1), PALETTE_WRITE1);
    }

    fn configure_frame(&mut self, base: u32, stride: u32, scroll_x: u32, scroll_y: u32) {
        self.write_access(GFX2D_SCROLL_X_ADDR, scroll_x);
        self.write_access(GFX2D_SCROLL_Y_ADDR, scroll_y);
        self.write_access(GFX2D_FB_BASE_ADDR, base);
        self.write_access(GFX2D_FB_STRIDE_ADDR, stride);
    }

    fn trigger_frame(&mut self) {
        self.write_access(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
    }

    fn wait_for_frame_idle(&mut self) -> u32 {
        for _ in 0..FRAME_TIMEOUT_POLLS {
            let status = self.read_access(GFX2D_STATUS_ADDR);
            if (status & GFX2D_FRAMEBUFFER_STATUS_BUSY) == 0 {
                return status;
            }
        }
        panic!("timed out waiting for gfx2d framebuffer frame completion");
    }

    fn assert_frame_matches(&self, base: u32, stride: u32, scroll_x: u8, scroll_y: u8) {
        for y in 0..ACTIVE_HEIGHT {
            for x in 0..ACTIVE_WIDTH {
                let addr = base + u32::from(y) * stride + u32::from(x) * 4;
                let got = self
                    .memory
                    .words
                    .get(&addr)
                    .copied()
                    .unwrap_or_else(|| panic!("missing framebuffer word at 0x{addr:08x}"));
                let expected = expected_scrolled_pixel(x, y, scroll_x, scroll_y);
                assert_eq!(
                    got, expected,
                    "unexpected framebuffer word at ({x}, {y}) addr=0x{addr:08x}"
                );
            }
        }
    }

    fn assert_frame_matches_with(&self, base: u32, stride: u32, expected: impl Fn(u8, u8) -> u32) {
        for y in 0..ACTIVE_HEIGHT {
            for x in 0..ACTIVE_WIDTH {
                let addr = base + u32::from(y) * stride + u32::from(x) * 4;
                let got = self
                    .memory
                    .words
                    .get(&addr)
                    .copied()
                    .unwrap_or_else(|| panic!("missing framebuffer word at 0x{addr:08x}"));
                let expected = expected(x, y);
                assert_eq!(
                    got, expected,
                    "unexpected framebuffer word at ({x}, {y}) addr=0x{addr:08x}"
                );
            }
        }
    }

    fn write_font_glyph(&mut self, glyph: u8, pixel: impl Fn(u8, u8) -> u8) {
        for row in 0..8u8 {
            for col in 0..8u8 {
                self.write_access_with_size(
                    font_addr(glyph, row, col),
                    u32::from(pixel(col, row)),
                    MEM_SIZE_BYTE,
                );
            }
        }
    }

    fn assert_no_protocol_errors(&self) {
        assert!(
            self.memory.protocol_errors.is_empty(),
            "master protocol errors: {:?}",
            self.memory.protocol_errors
        );
    }

    fn write_layer_char_map(&mut self, layer: u32, glyph: u8) {
        for index in 0..4u32 {
            self.write_access_with_size(
                gfx2d_char_map_layer_addr(layer) + index,
                u32::from(glyph),
                MEM_SIZE_BYTE,
            );
        }
    }

    fn setup_multilayer_pattern(&mut self) {
        for (index, color) in MULTILAYER_COLORS.iter().enumerate() {
            self.write_access(palette_addr(index as u8), *color | 0xFF00_0000);
        }
        self.write_font_glyph(0, |col, row| if ((col + row) & 1) != 0 { 1 } else { 0 });
        self.write_font_glyph(2, |col, _row| if col < 4 { 2 } else { 0 });
        self.write_font_glyph(3, |_col, row| if row < 4 { 3 } else { 0 });

        self.write_layer_char_map(0, 0);
        self.write_layer_char_map(1, 2);
        self.write_layer_char_map(2, 3);
        for index in 0..4u32 {
            self.write_access_with_size(GFX2D_BASE + 0x1C00 + index, 0x7F, MEM_SIZE_BYTE);
        }
    }

    fn configure_layers(&mut self, config: &LayerConfig) {
        for layer in 0..3u32 {
            self.write_access(
                gfx2d_scroll_x_addr(layer),
                u32::from(config.scroll_x[layer as usize]),
            );
            self.write_access(
                gfx2d_scroll_y_addr(layer),
                u32::from(config.scroll_y[layer as usize]),
            );
        }
        self.write_access(GFX2D_LAYER_ENABLE_ADDR, config.layer_enable);
    }
}

const MULTILAYER_COLORS: [u32; 4] = [0x0011_2233, 0x0044_5566, 0x0077_8899, 0x00AA_BBCC];

#[derive(Clone, Copy)]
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

fn multilayer_expected_word(config: &LayerConfig, x: u8, y: u8) -> u32 {
    let scrolled = |layer: usize| -> (u8, u8) {
        (
            (x.wrapping_add(config.scroll_x[layer])) & SCROLL_X_WRAP_MASK,
            (y.wrapping_add(config.scroll_y[layer])) & SCROLL_Y_WRAP_MASK,
        )
    };
    let (bg_x, bg_y) = scrolled(0);
    let bg_index = if (((bg_x % 8) + (bg_y % 8)) & 1) != 0 {
        1
    } else {
        0
    };
    let (fg_x, _fg_y) = scrolled(1);
    let fg_index = if (fg_x % 8) < 4 { 2 } else { 0 };
    let (_ui_x, ui_y) = scrolled(2);
    let ui_index = if (ui_y % 8) < 4 { 3 } else { 0 };

    let index: u8 = if ((config.layer_enable & GFX2D_LAYER_ENABLE_UI) != 0) && ui_index != 0 {
        ui_index
    } else if ((config.layer_enable & GFX2D_LAYER_ENABLE_FOREGROUND) != 0) && fg_index != 0 {
        fg_index
    } else if (config.layer_enable & GFX2D_LAYER_ENABLE_BACKGROUND) != 0 {
        bg_index
    } else {
        0
    };
    MULTILAYER_COLORS[usize::from(index)]
}

#[test]
fn test_gfx2d_framebuffer_register_reset_readback_and_access_rules() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 1, 100, 0);
        h.reset();

        assert_eq!(h.read_access(GFX2D_SCROLL_X_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_SCROLL_Y_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FRAME_START_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FB_BASE_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FB_STRIDE_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_STATUS_ADDR), 0);

        h.write_access(GFX2D_SCROLL_X_ADDR, 0x1234_5678);
        h.write_access(GFX2D_SCROLL_Y_ADDR, 0x9ABC_DEF0);
        h.write_access(GFX2D_FB_BASE_ADDR, 0x1020_3040);
        h.write_access(GFX2D_FB_STRIDE_ADDR, 0x0000_0500);
        assert_eq!(h.read_access(GFX2D_SCROLL_X_ADDR), 0x1234_5678);
        assert_eq!(h.read_access(GFX2D_SCROLL_Y_ADDR), 0x9ABC_DEF0);
        assert_eq!(h.read_access(GFX2D_FB_BASE_ADDR), 0x1020_3040);
        assert_eq!(h.read_access(GFX2D_FB_STRIDE_ADDR), 0x0000_0500);

        // RO registers ignore writes.
        h.write_access(GFX2D_FRAME_INDEX_ADDR, 0xDEAD_BEEF);
        h.write_access(GFX2D_STATUS_ADDR, 0xFFFF_FFFF);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_STATUS_ADDR), 0);

        // Subword / unaligned accesses are acknowledged and dropped.
        h.write_access_with_size(GFX2D_SCROLL_X_ADDR, 0xAA, MEM_SIZE_BYTE);
        h.write_access_with_size(GFX2D_SCROLL_X_ADDR, 0xBBCC, MEM_SIZE_HALFWORD);
        h.write_access_with_size(GFX2D_SCROLL_X_ADDR + 1, 0x5566_7788, MEM_SIZE_WORD);
        h.write_access_with_size(GFX2D_FB_BASE_ADDR, 0x1122_3344, MEM_SIZE_HALFWORD);
        h.write_access_with_size(GFX2D_FB_STRIDE_ADDR + 1, 0x5566_7788, MEM_SIZE_WORD);
        assert_eq!(h.read_access(GFX2D_SCROLL_X_ADDR), 0x1234_5678);
        assert_eq!(h.read_access(GFX2D_FB_BASE_ADDR), 0x1020_3040);
        assert_eq!(h.read_access(GFX2D_FB_STRIDE_ADDR), 0x0000_0500);
        assert_eq!(
            h.read_access_with_size(GFX2D_SCROLL_X_ADDR, MEM_SIZE_BYTE),
            0
        );
        assert_eq!(
            h.read_access_with_size(GFX2D_SCROLL_X_ADDR, MEM_SIZE_HALFWORD),
            0
        );
        assert_eq!(
            h.read_access_with_size(GFX2D_SCROLL_X_ADDR + 1, MEM_SIZE_WORD),
            0
        );
        assert_eq!(h.read_access_with_size(GFX2D_STATUS_ADDR, MEM_SIZE_BYTE), 0);

        // FRAME_START bit 0 = 0 is a no-op even with invalid configuration.
        h.write_access(GFX2D_FRAME_START_ADDR, 0);
        assert_eq!(h.read_access(GFX2D_STATUS_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);

        // RAM windows keep the display peripheral's write-only/access rules.
        h.load_test_pattern();
        assert_eq!(
            h.read_access_with_size(GFX2D_CHAR_MAP_BASE_ADDR, MEM_SIZE_BYTE),
            0
        );
        assert_eq!(
            h.read_access_with_size(font_addr(2, 3, 4), MEM_SIZE_BYTE),
            0
        );
        h.write_access(GFX2D_PALETTE_BASE_ADDR, 0x1234_5678);
        assert_eq!(h.read_access(GFX2D_PALETTE_BASE_ADDR), 0);
        h.write_access_with_size(GFX2D_CHAR_MAP_BASE_ADDR, 0x12, MEM_SIZE_HALFWORD);
        h.write_access_with_size(palette_addr(1), 0x12, MEM_SIZE_BYTE);
        h.write_access_with_size(font_addr(1, 0, 0), 0x12, MEM_SIZE_WORD);
    });
}

#[test]
fn test_gfx2d_framebuffer_one_shot_busy_done_and_frame_index() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 11, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0000;
        h.configure_frame(base, MIN_STRIDE, 0, 0);
        h.set_force_a_stall(true);
        h.trigger_frame();

        // Writer is stalled at its first master transaction, so the frame stays
        // BUSY while MMIO remains responsive.
        for _ in 0..256 {
            if h.dut.master_mem_a_valid != 0 {
                break;
            }
            h.tick();
        }
        assert_eq!(h.dut.master_mem_a_valid, 1);
        let status = h.read_access(GFX2D_STATUS_ADDR);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_BUSY,
            GFX2D_FRAMEBUFFER_STATUS_BUSY
        );
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_DONE, 0);
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);

        // A second FRAME_START while busy is ignored.
        h.write_access(GFX2D_FRAME_START_ADDR, GFX2D_FRAMEBUFFER_START_TRIGGER);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);
        assert_eq!(h.dut.master_mem_a_valid, 1);

        h.set_force_a_stall(false);
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_BUSY, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
        h.assert_frame_matches(base, MIN_STRIDE, 0, 0);
        h.assert_no_protocol_errors();
        assert_eq!(
            h.memory.write_log.len(),
            (ACTIVE_WIDTH as usize) * (ACTIVE_HEIGHT as usize)
        );

        // One-shot: after completion no further writes occur without a trigger.
        let log_len = h.memory.write_log.len();
        h.tick_n(128);
        assert_eq!(h.memory.write_log.len(), log_len);
    });
}

#[test]
fn test_gfx2d_framebuffer_ram_writes_while_busy_are_ignored_and_idle_writes_work() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 103, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0000;
        h.configure_frame(base, MIN_STRIDE, 0, 0);
        h.set_force_a_stall(true);
        h.trigger_frame();

        // Hold the writer at its first bus transaction so BUSY stays asserted
        // while MMIO remains responsive.
        for _ in 0..256 {
            if h.dut.master_mem_a_valid != 0 {
                break;
            }
            h.tick();
        }
        assert_eq!(h.dut.master_mem_a_valid, 1);
        assert_eq!(
            h.read_access(GFX2D_STATUS_ADDR) & GFX2D_FRAMEBUFFER_STATUS_BUSY,
            GFX2D_FRAMEBUFFER_STATUS_BUSY
        );

        // Valid RAM writes attempted while BUSY are acknowledged and dropped.
        h.write_access(palette_addr(1), 0x0012_3456);
        h.write_access_with_size(font_addr(2, 0, 0), 0, MEM_SIZE_BYTE);
        h.write_access_with_size(GFX2D_CHAR_MAP_BASE_ADDR + 2, 0, MEM_SIZE_BYTE);
        let status = h.read_access(GFX2D_STATUS_ADDR);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_ERROR,
            0,
            "dropped RAM writes while BUSY must not set ERROR"
        );
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_BUSY,
            GFX2D_FRAMEBUFFER_STATUS_BUSY
        );

        h.set_force_a_stall(false);
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
        h.assert_frame_matches(base, MIN_STRIDE, 0, 0);

        // Once idle, the same writes are accepted and visible to the next frame.
        let replacement_color = 0x000F_0F0F;
        h.write_font_glyph(5, |_col, _row| 1);
        h.write_access_with_size(GFX2D_CHAR_MAP_BASE_ADDR, 5, MEM_SIZE_BYTE);
        h.write_access(palette_addr(1), replacement_color);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 2);
        h.assert_frame_matches_with(base, MIN_STRIDE, |x, y| {
            if x < 8 && y < 8 {
                replacement_color
            } else {
                let tile_x = usize::from(x / 8);
                let tile_y = usize::from(y / 8);
                let glyph = usize::from(CHAR_MAP[(tile_y * 2) + tile_x]);
                let glyph_row = FONT_ROWS[glyph][usize::from(y % 8)];
                if ((glyph_row >> (7 - (x % 8))) & 1) != 0 {
                    replacement_color
                } else {
                    EXPECTED_PALETTE0
                }
            }
        });
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_scroll_and_config_snapshot_at_trigger() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 23, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0000;
        let stride = MIN_STRIDE;
        h.configure_frame(base, stride, 3, 5);
        h.trigger_frame();

        // Modify all latched MMIO state while busy; the in-flight frame must
        // keep using the values latched at the trigger.
        let next_base = 0x1000_1000;
        let next_stride = MIN_STRIDE + 16;
        h.write_access(GFX2D_SCROLL_X_ADDR, 9);
        h.write_access(GFX2D_SCROLL_Y_ADDR, 10);
        h.write_access(GFX2D_FB_BASE_ADDR, next_base);
        h.write_access(GFX2D_FB_STRIDE_ADDR, next_stride);
        // A busy start trigger is ignored.
        h.trigger_frame();

        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
        h.assert_frame_matches(base, stride, 3, 5);
        assert_eq!(h.memory.words.get(&next_base), None);

        // Registers retained the writes made while busy, so the next frame uses
        // the new base/stride/scroll.
        assert_eq!(h.read_access(GFX2D_SCROLL_X_ADDR), 9);
        assert_eq!(h.read_access(GFX2D_SCROLL_Y_ADDR), 10);
        assert_eq!(h.read_access(GFX2D_FB_BASE_ADDR), next_base);
        assert_eq!(h.read_access(GFX2D_FB_STRIDE_ADDR), next_stride);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 2);
        h.assert_frame_matches(next_base, next_stride, 9, 10);
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_line_order_and_stride_layout() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 31, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0100;
        let stride = MIN_STRIDE + 16;
        for y in 0..ACTIVE_HEIGHT {
            for pad in 0..4u32 {
                let addr = base + u32::from(y) * stride + u32::from(ACTIVE_WIDTH) * 4 + pad * 4;
                h.memory.words.insert(addr, PADDING_SENTINEL);
            }
        }

        h.configure_frame(base, stride, 0, 0);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );

        let total_pixels = usize::from(ACTIVE_WIDTH) * usize::from(ACTIVE_HEIGHT);
        assert_eq!(h.memory.write_log.len(), total_pixels);
        for (index, &(addr, wdata)) in h.memory.write_log.iter().enumerate() {
            let expected_y = (index / usize::from(ACTIVE_WIDTH)) as u8;
            let expected_x = (index % usize::from(ACTIVE_WIDTH)) as u8;
            let expected_addr = base + u32::from(expected_y) * stride + u32::from(expected_x) * 4;
            assert_eq!(
                addr, expected_addr,
                "writes must occur in row-major line order (write {index})"
            );
            let expected_word = expected_scrolled_pixel(expected_x, expected_y, 0, 0);
            assert_eq!(wdata, expected_word);
            assert_eq!(wdata & 0xFF00_0000, 0, "XRGB8888 top byte must be zero");
        }

        h.assert_frame_matches(base, stride, 0, 0);
        for y in 0..ACTIVE_HEIGHT {
            for pad in 0..4u32 {
                let addr = base + u32::from(y) * stride + u32::from(ACTIVE_WIDTH) * 4 + pad * 4;
                assert_eq!(
                    h.memory.words.get(&addr),
                    Some(&PADDING_SENTINEL),
                    "stride padding must not be overwritten"
                );
            }
        }
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_multiple_sequential_frames_keep_earlier_frames_intact() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 41, 100, 0);
        h.reset();
        h.load_test_pattern();

        let frames = [
            (0x1000_0000u32, MIN_STRIDE, 0u8, 0u8),
            (0x1000_1000u32, MIN_STRIDE, 4u8, 7u8),
            (0x1000_2000u32, MIN_STRIDE + 16, 15u8, 15u8),
        ];

        for (index, &(base, stride, scroll_x, scroll_y)) in frames.iter().enumerate() {
            h.configure_frame(base, stride, u32::from(scroll_x), u32::from(scroll_y));
            h.trigger_frame();
            let status = h.wait_for_frame_idle();
            assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
            assert_eq!(
                status & GFX2D_FRAMEBUFFER_STATUS_DONE,
                GFX2D_FRAMEBUFFER_STATUS_DONE
            );
            assert_eq!(
                h.read_access(GFX2D_FRAME_INDEX_ADDR),
                u32::try_from(index + 1).unwrap()
            );
        }

        h.tick_n(64);
        for &(base, stride, scroll_x, scroll_y) in &frames {
            h.assert_frame_matches(base, stride, scroll_x, scroll_y);
        }
        assert_eq!(
            h.memory.write_log.len(),
            frames.len() * usize::from(ACTIVE_WIDTH) * usize::from(ACTIVE_HEIGHT)
        );
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_invalid_base_and_stride_set_sticky_error() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 53, 100, 0);
        h.reset();
        h.load_test_pattern();

        let invalid_configs = [
            (0x1000_0001u32, MIN_STRIDE),
            (0x1000_0002u32, MIN_STRIDE),
            (0x1000_0000u32, MIN_STRIDE + 2),
            (0x1000_0000u32, MIN_STRIDE - 4),
            (0x1000_0000u32, 0),
        ];

        for &(base, stride) in &invalid_configs {
            h.configure_frame(base, stride, 0, 0);
            h.trigger_frame();
            let status = h.read_access(GFX2D_STATUS_ADDR);
            assert_eq!(
                status & GFX2D_FRAMEBUFFER_STATUS_BUSY,
                0,
                "invalid config must not start a frame (base=0x{base:08x}, stride={stride})"
            );
            assert_eq!(
                status & GFX2D_FRAMEBUFFER_STATUS_ERROR,
                GFX2D_FRAMEBUFFER_STATUS_ERROR,
                "invalid config must set ERROR (base=0x{base:08x}, stride={stride})"
            );
            assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);
            assert!(h.memory.write_log.is_empty());
        }

        // ERROR is sticky across register writes until a valid start.
        h.write_access(GFX2D_FB_BASE_ADDR, 0x1000_0000);
        h.write_access(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE);
        assert_ne!(
            h.read_access(GFX2D_STATUS_ADDR) & GFX2D_FRAMEBUFFER_STATUS_ERROR,
            0
        );

        h.write_access(GFX2D_SCROLL_X_ADDR, 1);
        h.write_access(GFX2D_SCROLL_Y_ADDR, 2);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
        h.assert_frame_matches(0x1000_0000, MIN_STRIDE, 1, 2);
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_backpressure_and_master_stalls() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 5, 5, 61, 100, 0);

        let scenarios = [
            (101u64, 100u32, 0u32),
            (202, 50, 3),
            (303, 20, 11),
            (404, 75, 17),
        ];

        for (scenario_index, &(seed, a_ready_percent, max_resp_delay)) in
            scenarios.iter().enumerate()
        {
            h.set_memory_policy(seed, a_ready_percent, max_resp_delay);
            h.reset();
            h.load_test_pattern();

            let base = 0x1000_0000 + (scenario_index as u32) * 0x1000;
            let scroll_x = (scenario_index as u8).wrapping_mul(3);
            let scroll_y = (scenario_index as u8).wrapping_mul(5);
            h.configure_frame(base, MIN_STRIDE, u32::from(scroll_x), u32::from(scroll_y));
            h.trigger_frame();

            // Explicitly hold the bus-master address phase stalled more than
            // once while the frame is active; the writer must hold valid and
            // payload stable and resume without corrupting the frame.
            for _ in 0..2 {
                for _ in 0..1000 {
                    if h.dut.master_mem_a_valid != 0 {
                        break;
                    }
                    h.tick();
                }
                assert_eq!(h.dut.master_mem_a_valid, 1);
                h.set_force_a_stall(true);
                let held_addr = h.dut.master_mem_a_addr;
                let held_wdata = h.dut.master_mem_a_wdata;
                for _ in 0..13 {
                    h.tick();
                    assert_eq!(h.dut.master_mem_a_valid, 1);
                    assert_eq!(h.dut.master_mem_a_addr, held_addr);
                    assert_eq!(h.dut.master_mem_a_wdata, held_wdata);
                }
                h.set_force_a_stall(false);
            }

            let status = h.wait_for_frame_idle();
            assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
            assert_eq!(
                status & GFX2D_FRAMEBUFFER_STATUS_DONE,
                GFX2D_FRAMEBUFFER_STATUS_DONE
            );
            assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
            h.assert_frame_matches(base, MIN_STRIDE, scroll_x, scroll_y);
            h.assert_no_protocol_errors();
        }
    });
}

#[test]
fn test_gfx2d_framebuffer_reset_mid_frame_recovers_cleanly() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 5, 5, 71, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0000;
        h.configure_frame(base, MIN_STRIDE, 2, 3);
        h.set_force_a_stall(true);
        h.trigger_frame();
        for _ in 0..256 {
            if h.dut.master_mem_a_valid != 0 {
                break;
            }
            h.tick();
        }
        assert_eq!(h.dut.master_mem_a_valid, 1);
        assert_ne!(
            h.read_access(GFX2D_STATUS_ADDR) & GFX2D_FRAMEBUFFER_STATUS_BUSY,
            0
        );

        h.reset();
        assert_eq!(h.dut.master_mem_a_valid, 0);
        assert_eq!(h.dut.master_mem_d_ready, 0);
        assert_eq!(h.read_access(GFX2D_SCROLL_X_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_SCROLL_Y_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FB_BASE_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_FB_STRIDE_ADDR), 0);
        assert_eq!(h.read_access(GFX2D_STATUS_ADDR), 0);

        h.load_test_pattern();
        let base = 0x1000_4000;
        h.configure_frame(base, MIN_STRIDE, 6, 9);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        assert_eq!(
            status & GFX2D_FRAMEBUFFER_STATUS_DONE,
            GFX2D_FRAMEBUFFER_STATUS_DONE
        );
        assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
        h.assert_frame_matches(base, MIN_STRIDE, 6, 9);
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_layer_registers_and_multilayer_composition() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 91, 100, 0);
        h.reset();

        assert_eq!(
            h.read_access(GFX2D_LAYER_ENABLE_ADDR),
            GFX2D_LAYER_ENABLE_RESET
        );
        for layer in 0..3u32 {
            assert_eq!(h.read_access(gfx2d_scroll_x_addr(layer)), 0);
            assert_eq!(h.read_access(gfx2d_scroll_y_addr(layer)), 0);
        }

        let scroll_x_values = [0x1111_2222u32, 0x3333_4444, 0x5555_6666];
        let scroll_y_values = [0x7777_8888u32, 0x9999_AAAA, 0xBBBB_CCCC];
        for layer in 0..3u32 {
            h.write_access(gfx2d_scroll_x_addr(layer), scroll_x_values[layer as usize]);
            h.write_access(gfx2d_scroll_y_addr(layer), scroll_y_values[layer as usize]);
        }
        for layer in 0..3u32 {
            assert_eq!(
                h.read_access(gfx2d_scroll_x_addr(layer)),
                scroll_x_values[layer as usize]
            );
            assert_eq!(
                h.read_access(gfx2d_scroll_y_addr(layer)),
                scroll_y_values[layer as usize]
            );
        }
        h.write_access(GFX2D_LAYER_ENABLE_ADDR, u32::MAX);
        assert_eq!(h.read_access(GFX2D_LAYER_ENABLE_ADDR), 7);
        for offset in [0x0018u32, 0x001C, 0x0100, 0x0140, 0x0FC0] {
            h.write_access(GFX2D_BASE + offset, 0xDEAD_BEEF);
            assert_eq!(h.read_access(GFX2D_BASE + offset), 0);
        }

        h.setup_multilayer_pattern();

        let base = 0x1000_0000;
        let config = LayerConfig::all_enabled();
        h.configure_layers(&config);
        h.write_access(GFX2D_FB_BASE_ADDR, base);
        h.write_access(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE);
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        h.assert_frame_matches_with(base, MIN_STRIDE, |x, y| {
            multilayer_expected_word(&config, x, y)
        });

        for (index, (mask, label)) in [
            (
                3u32,
                GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND,
            ),
            (1, GFX2D_LAYER_ENABLE_BACKGROUND),
            (0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let frame_base = base + ((index as u32) + 1) * 0x1000;
            let frame_config = LayerConfig {
                layer_enable: mask,
                ..config
            };
            h.configure_layers(&frame_config);
            h.write_access(GFX2D_FB_BASE_ADDR, frame_base);
            h.write_access(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE);
            h.trigger_frame();
            let status = h.wait_for_frame_idle();
            assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
            h.assert_frame_matches_with(frame_base, MIN_STRIDE, |x, y| {
                multilayer_expected_word(&frame_config, x, y)
            });
            let _ = label;
        }
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_layer_config_snapshot_at_trigger() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 97, 100, 0);
        h.reset();
        h.setup_multilayer_pattern();

        let base = 0x1000_0000;
        let initial = LayerConfig::all_enabled();
        h.configure_layers(&initial);
        h.write_access(GFX2D_FB_BASE_ADDR, base);
        h.write_access(GFX2D_FB_STRIDE_ADDR, MIN_STRIDE);
        h.trigger_frame();

        let next = LayerConfig {
            layer_enable: GFX2D_LAYER_ENABLE_BACKGROUND | GFX2D_LAYER_ENABLE_FOREGROUND,
            scroll_x: [0, 5, 7],
            scroll_y: [0, 6, 8],
        };
        h.configure_layers(&next);
        // Busy trigger is ignored.
        h.trigger_frame();

        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        h.assert_frame_matches_with(base, MIN_STRIDE, |x, y| {
            multilayer_expected_word(&initial, x, y)
        });

        // Registers retained the writes made while busy, so the next trigger
        // snapshots the new layer enable and scroll configuration.
        h.trigger_frame();
        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        h.assert_frame_matches_with(base, MIN_STRIDE, |x, y| {
            multilayer_expected_word(&next, x, y)
        });
        h.assert_no_protocol_errors();
    });
}

#[test]
fn test_gfx2d_framebuffer_ram_writes_immediately_before_trigger_are_visible() {
    with_gfx2d_framebuffer_dut!(|dut| {
        let mut h = Harness::new(dut, 3, 3, 101, 100, 0);
        h.reset();
        h.load_test_pattern();

        let base = 0x1000_0000;
        h.configure_frame(base, MIN_STRIDE, 0, 0);

        let replacement_color = 0x000F_0F0F;
        // Replace glyph 5 with solid palette index 1, remap tile 0 to glyph 5,
        // and change palette entry 1, then present FRAME_START immediately
        // after the final RAM write without waiting for its response.
        h.write_font_glyph(5, |_col, _row| 1);
        h.write_access_with_size(GFX2D_CHAR_MAP_BASE_ADDR, 5, MEM_SIZE_BYTE);
        h.write_access_with_size_and_trigger_now(palette_addr(1), replacement_color, MEM_SIZE_WORD);

        let status = h.wait_for_frame_idle();
        assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
        h.assert_frame_matches_with(base, MIN_STRIDE, |x, y| {
            if x < 8 && y < 8 {
                replacement_color
            } else {
                let tile_x = usize::from(x / 8);
                let tile_y = usize::from(y / 8);
                let glyph = usize::from(CHAR_MAP[(tile_y * 2) + tile_x]);
                let glyph_row = FONT_ROWS[glyph][usize::from(y % 8)];
                if ((glyph_row >> (7 - (x % 8))) & 1) != 0 {
                    replacement_color
                } else {
                    EXPECTED_PALETTE0
                }
            }
        });
        h.assert_no_protocol_errors();
    });
}

#[derive(Clone, Copy)]
struct AsyncFrameCase {
    sys_half: u64,
    render_half: u64,
    seed: u64,
    a_ready_percent: u32,
    max_resp_delay: u32,
    base: u32,
    scroll_x: u8,
    scroll_y: u8,
}

fn run_async_frame(dut: Gfx2dFramebufferPeripheralTestWrapper<'_>, case: AsyncFrameCase) {
    let mut h = Harness::new(
        dut,
        case.sys_half,
        case.render_half,
        case.seed,
        case.a_ready_percent,
        case.max_resp_delay,
    );
    h.reset();
    h.load_test_pattern();
    h.configure_frame(
        case.base,
        MIN_STRIDE,
        u32::from(case.scroll_x),
        u32::from(case.scroll_y),
    );
    h.trigger_frame();
    let status = h.wait_for_frame_idle();
    assert_eq!(status & GFX2D_FRAMEBUFFER_STATUS_ERROR, 0);
    assert_eq!(
        status & GFX2D_FRAMEBUFFER_STATUS_DONE,
        GFX2D_FRAMEBUFFER_STATUS_DONE
    );
    assert_eq!(h.read_access(GFX2D_FRAME_INDEX_ADDR), 1);
    h.assert_frame_matches(case.base, MIN_STRIDE, case.scroll_x, case.scroll_y);
    h.assert_no_protocol_errors();
}

#[test]
fn test_gfx2d_framebuffer_async_clock_ratios_and_tied_clocks() {
    // Tied clocks, fast non-integer render clock, and slow render clock.
    let cases = [(5u64, 5u64, 0u8, 0u8), (11, 7, 3, 5), (7, 19, 7, 11)];

    for (index, &(sys_half, render_half, scroll_x, scroll_y)) in cases.iter().enumerate() {
        with_gfx2d_framebuffer_dut!(|dut| {
            run_async_frame(
                dut,
                AsyncFrameCase {
                    sys_half,
                    render_half,
                    seed: 81 + index as u64,
                    a_ready_percent: 70,
                    max_resp_delay: 7,
                    base: 0x1000_0000 + (index as u32) * 0x1000,
                    scroll_x,
                    scroll_y,
                },
            );
        });
    }
}
