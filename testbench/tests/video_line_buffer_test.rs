use riscv_core::{
    create_video_line_buffer_runtime, AsDynamicVerilatedModel, VideoLineBufferTestWrapper,
};

const LINE_WIDTH: u8 = 12;

fn pixel(tag: u8, slot: u8, x: u8) -> u32 {
    (((tag as u32) << 16) | ((slot as u32) << 12) | ((x as u32) << 4) | 0x5) & 0x00FF_FFFF
}

fn tick(dut: &mut VideoLineBufferTestWrapper, w_rise: bool, r_rise: bool) {
    dut.wclk = 0;
    dut.rclk = 0;
    dut.eval();

    if w_rise {
        dut.wclk = 1;
    }
    if r_rise {
        dut.rclk = 1;
    }
    dut.eval();

    dut.wclk = 0;
    dut.rclk = 0;
    dut.eval();
}

fn tick_sync(dut: &mut VideoLineBufferTestWrapper) {
    tick(dut, true, true);
}

fn tick_w(dut: &mut VideoLineBufferTestWrapper) {
    tick(dut, true, false);
}

fn tick_r(dut: &mut VideoLineBufferTestWrapper) {
    tick(dut, false, true);
}

fn clear_inputs(dut: &mut VideoLineBufferTestWrapper) {
    dut.wr_valid = 0;
    dut.wr_slot = 0;
    dut.wr_x = 0;
    dut.wr_rgb = 0;
    dut.wr_line_commit = 0;
    dut.wr_req_ready = 0;
    dut.rd_en = 0;
    dut.rd_slot = 0;
    dut.rd_x = 0;
    dut.rd_line_release = 0;
    dut.rd_req_valid = 0;
    dut.rd_req_slot = 0;
    dut.rd_req_line_y = 0;
}

fn reset_sync(dut: &mut VideoLineBufferTestWrapper) {
    clear_inputs(dut);
    dut.rst = 1;
    for _ in 0..4 {
        tick_sync(dut);
    }
    dut.rst = 0;
    dut.eval();
}

fn write_pixel_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8, x: u8, rgb: u32) {
    dut.wr_valid = 1;
    dut.wr_slot = slot;
    dut.wr_x = x;
    dut.wr_rgb = rgb;
    tick_sync(dut);
    dut.wr_valid = 0;
}

fn write_line_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8, tag: u8, commit: bool) {
    for x in 0..LINE_WIDTH {
        dut.wr_valid = 1;
        dut.wr_slot = slot;
        dut.wr_x = x;
        dut.wr_rgb = pixel(tag, slot, x);
        if commit && x == LINE_WIDTH - 1 {
            dut.wr_line_commit = 1;
        }
        tick_sync(dut);
    }
    dut.wr_valid = 0;
    dut.wr_line_commit = 0;
    if !commit {
        dut.wr_line_commit = 1;
        tick_sync(dut);
        dut.wr_line_commit = 0;
    }
}

fn wait_for_rd_ready_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8) {
    for _ in 0..8 {
        if (dut.rd_slot_ready >> slot) & 1 != 0 {
            return;
        }
        tick_sync(dut);
    }
    panic!("timed out waiting for rd_slot_ready[{slot}]");
}

fn wait_for_wr_writable_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8) {
    for _ in 0..8 {
        if (dut.wr_slot_writable >> slot) & 1 != 0 {
            return;
        }
        tick_sync(dut);
    }
    panic!("timed out waiting for wr_slot_writable[{slot}]");
}

/// Issues a single read and returns the pixel emitted two rclk edges later.
fn read_pixel_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8, x: u8) -> Option<u32> {
    dut.rd_en = 1;
    dut.rd_slot = slot;
    dut.rd_x = x;
    tick_sync(dut);
    dut.rd_en = 0;

    // Read latency is two rclk edges from address presentation.
    assert_eq!(
        dut.rd_pixel_valid, 0,
        "valid must not assert after one cycle"
    );
    tick_sync(dut);
    let result = if dut.rd_pixel_valid != 0 {
        Some(dut.rd_pixel_rgb)
    } else {
        None
    };
    tick_sync(dut);
    assert_eq!(
        dut.rd_pixel_valid, 0,
        "valid must deassert when no new read is issued"
    );
    result
}

fn read_line_sync(dut: &mut VideoLineBufferTestWrapper, slot: u8) -> Vec<u32> {
    let mut results = Vec::new();
    for x in 0..LINE_WIDTH {
        let rgb = read_pixel_sync(dut, slot, x)
            .unwrap_or_else(|| panic!("expected valid pixel for slot {slot} x {x}"));
        results.push(rgb);
    }
    results
}

#[test]
fn test_video_line_buffer_reset_state() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    assert_eq!(
        dut.wr_slot_writable, 0b11,
        "both slots writable after reset"
    );
    assert_eq!(dut.rd_slot_ready, 0, "no slot ready to read after reset");
    assert_eq!(dut.rd_pixel_valid, 0, "no pixel valid after reset");
    assert_eq!(dut.wr_overflow, 0, "no overflow after reset");
    assert_eq!(dut.rd_underrun, 0, "no underrun after reset");
    assert_eq!(dut.rd_req_ready, 1, "request interface ready after reset");
}

#[test]
fn test_video_line_buffer_same_clock_basic_write_read_release() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    // Fill slot 0 and commit.
    write_line_sync(&mut dut, 0, 1, false);
    assert_eq!(
        dut.wr_slot_writable, 0b10,
        "slot 0 owned by reader after commit"
    );
    assert_eq!(dut.rd_slot_ready, 0, "commit must cross CDC before ready");
    assert_eq!(dut.wr_overflow, 0);

    wait_for_rd_ready_sync(&mut dut, 0);
    assert_eq!(dut.rd_slot_ready, 0b01);
    assert_eq!(dut.rd_slot_ready & 0b10, 0, "slot 1 remains empty");

    let data = read_line_sync(&mut dut, 0);
    for (x, &rgb) in data.iter().enumerate() {
        assert_eq!(
            rgb,
            pixel(1, 0, x as u8),
            "slot 0 pixel {x} mismatch on tied clocks"
        );
    }

    // Release slot 0; ready drops immediately and writable recovers after CDC.
    dut.rd_line_release = 1;
    dut.rd_slot = 0;
    tick_sync(&mut dut);
    dut.rd_line_release = 0;
    assert_eq!(dut.rd_slot_ready, 0, "released slot must not be ready");
    wait_for_wr_writable_sync(&mut dut, 0);
    assert_eq!(dut.wr_slot_writable, 0b11);
    assert_eq!(dut.wr_overflow, 0);
    assert_eq!(dut.rd_underrun, 0);
}

#[test]
fn test_video_line_buffer_commit_with_last_pixel_and_back_to_back_swaps() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    // Commit on the same cycle as the final pixel write.
    write_line_sync(&mut dut, 0, 2, true);
    wait_for_rd_ready_sync(&mut dut, 0);

    // Fill slot 1 while slot 0 is pending consumption.
    write_line_sync(&mut dut, 1, 3, true);
    wait_for_rd_ready_sync(&mut dut, 1);
    assert_eq!(dut.rd_slot_ready, 0b11, "both ping-pong slots ready");

    // Consume slot 0 and release it, then immediately refill it while slot 1
    // remains ready for scanout.
    let slot0_a = read_line_sync(&mut dut, 0);
    for (x, &rgb) in slot0_a.iter().enumerate() {
        assert_eq!(rgb, pixel(2, 0, x as u8));
    }
    dut.rd_line_release = 1;
    dut.rd_slot = 0;
    tick_sync(&mut dut);
    dut.rd_line_release = 0;
    wait_for_wr_writable_sync(&mut dut, 0);

    write_line_sync(&mut dut, 0, 4, true);
    wait_for_rd_ready_sync(&mut dut, 0);
    assert_eq!(dut.rd_slot_ready, 0b11);

    // Read slot 1 (old line), release, then read newly refilled slot 0.
    let slot1 = read_line_sync(&mut dut, 1);
    for (x, &rgb) in slot1.iter().enumerate() {
        assert_eq!(rgb, pixel(3, 1, x as u8));
    }
    dut.rd_line_release = 1;
    dut.rd_slot = 1;
    tick_sync(&mut dut);
    dut.rd_line_release = 0;
    wait_for_wr_writable_sync(&mut dut, 1);

    let slot0_b = read_line_sync(&mut dut, 0);
    for (x, &rgb) in slot0_b.iter().enumerate() {
        assert_eq!(
            rgb,
            pixel(4, 0, x as u8),
            "refilled slot 0 must have new data"
        );
    }
}

#[test]
fn test_video_line_buffer_async_fast_writer_slow_reader() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    // Fill and commit slot 1 using only writer clocks; reader is stopped.
    for x in 0..LINE_WIDTH {
        dut.wr_valid = 1;
        dut.wr_slot = 1;
        dut.wr_x = x;
        dut.wr_rgb = pixel(5, 1, x);
        if x == LINE_WIDTH - 1 {
            dut.wr_line_commit = 1;
        }
        tick_w(&mut dut);
    }
    dut.wr_valid = 0;
    dut.wr_line_commit = 0;

    assert_eq!(dut.wr_slot_writable, 0b01);
    assert_eq!(dut.rd_slot_ready, 0, "reader clock stopped: not ready yet");

    // Two-stage synchronizer: not visible after one rclk edge, visible after two.
    tick_r(&mut dut);
    assert_eq!(dut.rd_slot_ready, 0);
    tick_r(&mut dut);
    assert_eq!(dut.rd_slot_ready, 0b10);

    // Read back on the slow reader clock.
    for x in 0..LINE_WIDTH {
        dut.rd_en = 1;
        dut.rd_slot = 1;
        dut.rd_x = x;
        tick_r(&mut dut);
        dut.rd_en = 0;
        tick_r(&mut dut);
        assert_eq!(dut.rd_pixel_valid, 1);
        assert_eq!(dut.rd_pixel_rgb, pixel(5, 1, x));
    }

    // Release on the reader clock; writer ownership recovers after two wclk edges.
    dut.rd_line_release = 1;
    dut.rd_slot = 1;
    tick_r(&mut dut);
    dut.rd_line_release = 0;
    assert_eq!(dut.rd_slot_ready, 0);
    assert_eq!(
        dut.wr_slot_writable, 0b01,
        "raw release not visible before sync"
    );
    tick_w(&mut dut);
    assert_eq!(dut.wr_slot_writable, 0b01, "sync stage 1");
    tick_w(&mut dut);
    assert_eq!(
        dut.wr_slot_writable, 0b11,
        "release synchronized after two edges"
    );
    assert_eq!(dut.wr_overflow, 0);
    assert_eq!(dut.rd_underrun, 0);
}

#[test]
fn test_video_line_buffer_async_slow_writer_fast_reader_and_request() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    // Scanout (fast reader domain) requests slot 1.
    assert_eq!(dut.rd_req_ready, 1);
    dut.rd_req_valid = 1;
    dut.rd_req_slot = 1;
    dut.rd_req_line_y = 0x9;
    tick_r(&mut dut);
    dut.rd_req_valid = 0;
    // Keep reader running fast while waiting for the request to cross.
    assert_eq!(
        dut.rd_req_ready, 0,
        "request pending until renderer accepts"
    );

    // Renderer clock is slow: hold the request before accepting it.
    dut.wr_req_ready = 0;
    let mut wait_cycles = 0;
    while dut.wr_req_valid == 0 {
        tick_w(&mut dut);
        wait_cycles += 1;
        assert!(wait_cycles < 8, "request did not cross into write domain");
    }
    assert_eq!(dut.wr_req_slot, 1, "request must carry selected slot");
    assert_eq!(dut.wr_req_line_y, 0x9, "request must carry source line_y");
    tick_w(&mut dut);
    assert_eq!(
        dut.wr_req_valid, 1,
        "request must stay valid until accepted"
    );
    assert_eq!(dut.wr_req_slot, 1);
    assert_eq!(dut.wr_req_line_y, 0x9);

    dut.wr_req_ready = 1;
    tick_w(&mut dut);
    dut.wr_req_ready = 0;
    assert_eq!(dut.wr_req_valid, 0, "request consumed");
    for _ in 0..8 {
        if dut.rd_req_ready != 0 {
            break;
        }
        tick_r(&mut dut);
    }
    assert_eq!(dut.rd_req_ready, 1, "ack returns to scanout domain");

    // Renderer fills slot 1 at a 1:4 clock ratio (1 wclk edge per 4 rclk edges).
    for x in 0..LINE_WIDTH {
        dut.wr_valid = 1;
        dut.wr_slot = 1;
        dut.wr_x = x;
        dut.wr_rgb = pixel(7, 1, x);
        if x == LINE_WIDTH - 1 {
            dut.wr_line_commit = 1;
        }
        tick_w(&mut dut);
        for _ in 0..4 {
            tick_r(&mut dut);
        }
    }
    dut.wr_valid = 0;
    dut.wr_line_commit = 0;

    // Let commit toggle synchronize into reader.
    for _ in 0..4 {
        if dut.rd_slot_ready & 0b10 != 0 {
            break;
        }
        tick_r(&mut dut);
    }
    assert_eq!(
        dut.rd_slot_ready, 0b10,
        "committed line ready on fast reader"
    );

    for x in 0..LINE_WIDTH {
        dut.rd_en = 1;
        dut.rd_slot = 1;
        dut.rd_x = x;
        tick_r(&mut dut);
        dut.rd_en = 0;
        tick_r(&mut dut);
        assert_eq!(dut.rd_pixel_valid, 1);
        assert_eq!(dut.rd_pixel_rgb, pixel(7, 1, x));
    }

    dut.rd_line_release = 1;
    dut.rd_slot = 1;
    tick_r(&mut dut);
    dut.rd_line_release = 0;
    assert_eq!(dut.rd_slot_ready, 0);
    for _ in 0..4 {
        tick_w(&mut dut);
    }
    assert_eq!(dut.wr_slot_writable, 0b11);
    assert_eq!(dut.wr_overflow, 0);
    assert_eq!(dut.rd_underrun, 0);
}

#[test]
fn test_video_line_buffer_reset_mid_line_safety() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");
    reset_sync(&mut dut);

    // Commit line in slot 0, start partial writes to slot 1, and start reading
    // slot 0 before asserting reset.
    write_line_sync(&mut dut, 0, 8, true);
    wait_for_rd_ready_sync(&mut dut, 0);
    write_pixel_sync(&mut dut, 1, 0, pixel(9, 1, 0));
    write_pixel_sync(&mut dut, 1, 1, pixel(9, 1, 1));

    // Assert reset with clocks running.
    reset_sync(&mut dut);
    assert_eq!(
        dut.wr_slot_writable, 0b11,
        "reset restores writer ownership"
    );
    assert_eq!(dut.rd_slot_ready, 0, "reset clears reader ownership");
    assert_eq!(dut.rd_pixel_valid, 0);
    assert_eq!(dut.wr_overflow, 0);
    assert_eq!(dut.rd_underrun, 0);

    // Old RAM contents are still present, but ownership flags prevent use.
    dut.rd_en = 1;
    dut.rd_slot = 0;
    dut.rd_x = 0;
    tick_sync(&mut dut);
    tick_sync(&mut dut);
    tick_sync(&mut dut);
    dut.rd_en = 0;
    assert_eq!(
        dut.rd_pixel_valid, 0,
        "stale pixels must never be marked valid"
    );
    assert_eq!(dut.rd_underrun, 1, "read of unowned slot flags underrun");

    // Reset again clears the sticky underrun and normal operation resumes,
    // overwriting stale storage with fresh data.
    reset_sync(&mut dut);
    assert_eq!(dut.rd_underrun, 0);
    write_line_sync(&mut dut, 0, 10, true);
    wait_for_rd_ready_sync(&mut dut, 0);
    let data = read_line_sync(&mut dut, 0);
    for (x, &rgb) in data.iter().enumerate() {
        assert_eq!(rgb, pixel(10, 0, x as u8));
    }
    assert_eq!(dut.wr_overflow, 0);
    assert_eq!(dut.rd_underrun, 0);
}

#[test]
fn test_video_line_buffer_overflow_and_underrun_status() {
    let runtime = create_video_line_buffer_runtime().expect("Failed to create line buffer runtime");
    let mut dut = runtime
        .create_model_simple::<VideoLineBufferTestWrapper>()
        .expect("Failed to create line buffer model");

    // Illegal read and release of an unready slot.
    reset_sync(&mut dut);
    dut.rd_en = 1;
    dut.rd_slot = 0;
    dut.rd_x = 0;
    tick_sync(&mut dut);
    dut.rd_en = 0;
    assert_eq!(dut.rd_underrun, 1);
    tick_sync(&mut dut);
    tick_sync(&mut dut);
    assert_eq!(
        dut.rd_pixel_valid, 0,
        "underrun read must not produce valid pixel"
    );

    reset_sync(&mut dut);
    dut.rd_line_release = 1;
    dut.rd_slot = 1;
    tick_sync(&mut dut);
    dut.rd_line_release = 0;
    assert_eq!(dut.rd_underrun, 1);
    assert_eq!(
        dut.wr_slot_writable, 0b11,
        "invalid release must not change ownership"
    );
    assert_eq!(dut.rd_slot_ready, 0);

    // Out-of-range write on a writable slot.
    reset_sync(&mut dut);
    write_pixel_sync(&mut dut, 0, 15, 0xAB_CDEF);
    assert_eq!(dut.wr_overflow, 1);
    assert_eq!(dut.wr_slot_writable, 0b11, "out-of-range write ignored");

    // Writing/committing a slot owned by reader is rejected and does not
    // corrupt the committed line.
    reset_sync(&mut dut);
    write_line_sync(&mut dut, 0, 11, true);
    wait_for_rd_ready_sync(&mut dut, 0);
    assert_eq!(dut.wr_slot_writable & 0b01, 0);

    dut.wr_valid = 1;
    dut.wr_slot = 0;
    dut.wr_x = 0;
    dut.wr_rgb = 0xDEADBE;
    tick_sync(&mut dut);
    dut.wr_valid = 0;
    dut.wr_line_commit = 1;
    dut.wr_slot = 0;
    tick_sync(&mut dut);
    dut.wr_line_commit = 0;
    assert_eq!(
        dut.wr_overflow, 1,
        "overflow latched on illegal write/commit"
    );

    let data = read_line_sync(&mut dut, 0);
    assert_eq!(data[0], pixel(11, 0, 0), "owned line must not be corrupted");
    for (x, &rgb) in data.iter().enumerate() {
        assert_eq!(rgb, pixel(11, 0, x as u8));
    }
    assert_eq!(dut.rd_underrun, 0);

    // Out-of-range read on a ready slot is suppressed and flagged.
    reset_sync(&mut dut);
    write_line_sync(&mut dut, 0, 12, true);
    wait_for_rd_ready_sync(&mut dut, 0);
    dut.rd_en = 1;
    dut.rd_slot = 0;
    dut.rd_x = 12;
    tick_sync(&mut dut);
    dut.rd_en = 0;
    tick_sync(&mut dut);
    assert_eq!(dut.rd_pixel_valid, 0, "out-of-range read suppressed");
    tick_sync(&mut dut);
    assert_eq!(dut.rd_underrun, 1);

    // Sticky flags clear only on reset; legal reads still work afterwards.
    let data = read_line_sync(&mut dut, 0);
    for (x, &rgb) in data.iter().enumerate() {
        assert_eq!(rgb, pixel(12, 0, x as u8));
    }
    assert_eq!(dut.rd_underrun, 1, "underrun is sticky until reset");
    reset_sync(&mut dut);
    assert_eq!(dut.rd_underrun, 0);
    assert_eq!(dut.wr_overflow, 0);
}
