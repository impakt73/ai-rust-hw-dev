use riscv_core::{
    create_tile_index_pipe_runtime, AsDynamicVerilatedModel, TileIndexPipeMemLatency1TestWrapper,
    TileIndexPipeMemLatency3TestWrapper, TileIndexPipeTestWrapper,
};

const ACTIVE_WIDTH: u8 = 16;
const ACTIVE_HEIGHT: u8 = 16;
const SCROLL_X_MASK: u8 = ACTIVE_WIDTH - 1;
const SCROLL_Y_MASK: u8 = ACTIVE_HEIGHT - 1;
const CHAR_MAP: [u8; 4] = [1, 2, 3, 4];
const FONT_ROWS: [[u8; 8]; 5] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
    [0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00],
    [0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0, 0xF0],
    [0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x0F],
];

struct StepOutcome {
    resp_valid: bool,
    resp_index: u8,
    resp_sideband: u8,
}

fn clock_cycle(dut: &mut TileIndexPipeTestWrapper) {
    dut.clk = 0;
    dut.eval();
    dut.clk = 1;
    dut.eval();
    dut.clk = 0;
    dut.eval();
}

fn reset_dut(dut: &mut TileIndexPipeTestWrapper) {
    dut.rst = 1;
    dut.req_valid = 0;
    dut.req_x = 0;
    dut.req_y = 0;
    dut.req_scroll_x = 0;
    dut.req_scroll_y = 0;
    dut.req_sideband = 0;
    for _ in 0..4 {
        clock_cycle(dut);
    }
    dut.rst = 0;
    dut.clk = 0;
    dut.eval();
}

fn step(dut: &mut TileIndexPipeTestWrapper, req: Option<(u8, u8, u8, u8)>) -> StepOutcome {
    match req {
        Some((x, y, scroll_x, scroll_y)) => {
            dut.req_valid = 1;
            dut.req_x = x;
            dut.req_y = y;
            dut.req_scroll_x = scroll_x;
            dut.req_scroll_y = scroll_y;
        }
        None => {
            dut.req_valid = 0;
        }
    }

    dut.clk = 0;
    dut.eval();

    let resp_valid = dut.resp_valid != 0;
    let resp_index = dut.resp_index;
    let resp_sideband = dut.resp_sideband;

    dut.clk = 1;
    dut.eval();
    dut.clk = 0;
    dut.eval();

    StepOutcome {
        resp_valid,
        resp_index,
        resp_sideband,
    }
}

fn expected_index(x: u8, y: u8) -> u8 {
    let tile_x = usize::from(x / 8);
    let tile_y = usize::from(y / 8);
    let glyph = usize::from(CHAR_MAP[(tile_y * 2) + tile_x]);
    let glyph_row = FONT_ROWS[glyph][usize::from(y % 8)];
    if ((glyph_row >> (7 - (x % 8))) & 1) != 0 {
        0xFF
    } else {
        0x00
    }
}

fn expected_scrolled_index(x: u8, y: u8, scroll_x: u8, scroll_y: u8) -> u8 {
    expected_index(
        (x.wrapping_add(scroll_x)) & SCROLL_X_MASK,
        (y.wrapping_add(scroll_y)) & SCROLL_Y_MASK,
    )
}

fn stream_requests(dut: &mut TileIndexPipeTestWrapper, requests: &[(u8, u8, u8, u8)]) -> Vec<u8> {
    let mut responses = Vec::with_capacity(requests.len());
    for &(x, y, sx, sy) in requests {
        let outcome = step(dut, Some((x, y, sx, sy)));
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
        }
    }
    for _ in 0..(requests.len() + 64) {
        if responses.len() == requests.len() {
            break;
        }
        let outcome = step(dut, None);
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
        }
    }
    assert_eq!(
        responses.len(),
        requests.len(),
        "every streaming request must produce exactly one response"
    );
    responses
}

#[test]
fn test_tile_index_pipe_single_request_one_cycle_valid() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let outcome = step(&mut dut, Some((3, 4, 0, 0)));
    assert!(!outcome.resp_valid, "no response should appear immediately");
    assert!(!step(&mut dut, None).resp_valid);

    let mut responses = Vec::new();
    for _ in 0..32 {
        let outcome = step(&mut dut, None);
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
        }
    }

    assert_eq!(
        responses,
        vec![expected_scrolled_index(3, 4, 0, 0)],
        "exactly one correct response must be produced for one accepted request"
    );
}

#[test]
fn test_tile_index_pipe_back_to_back_full_throughput() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let requests: Vec<(u8, u8, u8, u8)> = (0u8..16)
        .map(|index| {
            (
                index,
                (index * 3) & SCROLL_Y_MASK,
                (index * 5) & SCROLL_X_MASK,
                (index * 7) & SCROLL_Y_MASK,
            )
        })
        .collect();
    let expected: Vec<u8> = requests
        .iter()
        .map(|&(x, y, sx, sy)| expected_scrolled_index(x, y, sx, sy))
        .collect();

    let mut responses = Vec::new();
    let mut response_cycles = Vec::new();

    for cycle in 0..128 {
        let request = requests.get(cycle).copied();
        let outcome = step(&mut dut, request);
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
            response_cycles.push(cycle);
        }
        if cycle >= requests.len() && responses.len() == requests.len() {
            break;
        }
    }

    assert_eq!(
        responses, expected,
        "streamed responses must match in order"
    );
    for pair in response_cycles.windows(2) {
        assert_eq!(
            pair[1],
            pair[0] + 1,
            "pipeline must sustain one response per cycle after fill"
        );
    }
}

#[test]
fn test_tile_index_pipe_request_gaps_preserve_order() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let requests = [
        (0u8, 0u8, 0u8, 0u8),
        (15u8, 0u8, 1u8, 0u8),
        (1u8, 8u8, 0u8, 7u8),
        (8u8, 15u8, 9u8, 15u8),
        (7u8, 7u8, 14u8, 3u8),
    ];
    let gaps = [0usize, 2, 1, 3, 0];
    let expected: Vec<u8> = requests
        .iter()
        .map(|&(x, y, sx, sy)| expected_scrolled_index(x, y, sx, sy))
        .collect();

    let mut responses = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        let outcome = step(&mut dut, Some(*request));
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
        }
        for _ in 0..gaps[index] {
            let outcome = step(&mut dut, None);
            if outcome.resp_valid {
                responses.push(outcome.resp_index);
            }
        }
    }

    for _ in 0..64 {
        if responses.len() == requests.len() {
            break;
        }
        let outcome = step(&mut dut, None);
        if outcome.resp_valid {
            responses.push(outcome.resp_index);
        }
    }

    assert_eq!(
        responses, expected,
        "requests separated by arbitrary gaps must not drop or reorder"
    );

    for _ in 0..8 {
        assert!(
            !step(&mut dut, None).resp_valid,
            "no extra response may appear after gaps drain"
        );
    }
}

#[test]
fn test_tile_index_pipe_all_coordinates_and_per_request_scroll_wrap() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let mut requests = Vec::new();
    let mut expected = Vec::new();
    for y in 0..ACTIVE_HEIGHT {
        for x in 0..ACTIVE_WIDTH {
            let scroll_x = (x.wrapping_mul(3)).wrapping_add(1) & SCROLL_X_MASK;
            let scroll_y = (y.wrapping_mul(5)).wrapping_add(7) & SCROLL_Y_MASK;
            requests.push((x, y, scroll_x, scroll_y));
            expected.push(expected_scrolled_index(x, y, scroll_x, scroll_y));
        }
    }

    let responses = stream_requests(&mut dut, &requests);
    assert_eq!(
        responses, expected,
        "all coordinates, edge cases, and per-request scroll wraparound must match lookup semantics"
    );
}

#[test]
fn test_tile_index_pipe_sideband_tracks_full_pipeline_latency() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let total_cycles = 64usize;
    let requests: Vec<Option<(u8, u8, u8, u8)>> = (0..total_cycles)
        .map(|cycle| {
            if cycle % 3 == 0 {
                Some((
                    (cycle & 0xf) as u8,
                    ((cycle * 3) & 0xf) as u8,
                    ((cycle * 5) & 0xf) as u8,
                    ((cycle * 7) & 0xf) as u8,
                ))
            } else {
                None
            }
        })
        .collect();
    let sideband_inputs: Vec<u8> = (0..total_cycles)
        .map(|cycle| {
            let free_bits = ((cycle * 5 + 3) & 0x6) as u8;
            free_bits | u8::from(requests[cycle].is_some())
        })
        .collect();

    let mut outcomes = Vec::with_capacity(total_cycles);
    for cycle in 0..total_cycles {
        dut.req_sideband = sideband_inputs[cycle];
        outcomes.push(step(&mut dut, requests[cycle]));
    }

    let first_response_cycle = outcomes
        .iter()
        .position(|outcome| outcome.resp_valid)
        .expect("expected at least one sideband-aligned response");
    assert!(first_response_cycle >= 1);

    for (cycle, outcome) in outcomes.iter().enumerate() {
        let expected_sideband = if cycle < first_response_cycle {
            0
        } else {
            sideband_inputs[cycle - first_response_cycle]
        };
        assert_eq!(
            outcome.resp_sideband, expected_sideband,
            "sideband must remain aligned with the fixed pipeline latency at cycle {cycle}"
        );
        assert_eq!(
            outcome.resp_valid,
            (outcome.resp_sideband & 0x1) != 0,
            "response valid must stay aligned with the sideband de bit at cycle {cycle}"
        );

        if outcome.resp_valid {
            let request_cycle = cycle - first_response_cycle;
            let (x, y, scroll_x, scroll_y) =
                requests[request_cycle].expect("response must correspond to an accepted request");
            assert_eq!(
                outcome.resp_index,
                expected_scrolled_index(x, y, scroll_x, scroll_y),
                "pixel index response and sideband must share the same latency at cycle {cycle}"
            );
        }
    }
}

macro_rules! test_tile_index_pipe_mem_latency {
    ($test_name:ident, $wrapper:ty, $mem_read_latency:expr) => {
        #[test]
        fn $test_name() {
            let runtime = create_tile_index_pipe_runtime()
                .expect("Failed to create tile_index_pipe runtime");
            let mut dut = runtime
                .create_model_simple::<$wrapper>()
                .expect("Failed to create tile_index_pipe model");

            dut.rst = 1;
            dut.req_valid = 0;
            dut.req_x = 0;
            dut.req_y = 0;
            dut.req_scroll_x = 0;
            dut.req_scroll_y = 0;
            dut.req_sideband = 0;
            for _ in 0..4 {
                dut.clk = 0;
                dut.eval();
                dut.clk = 1;
                dut.eval();
                dut.clk = 0;
                dut.eval();
            }
            dut.rst = 0;
            dut.clk = 0;
            dut.eval();

            let total_cycles = 48usize;
            let requests: Vec<Option<(u8, u8, u8, u8)>> = (0..total_cycles)
                .map(|cycle| {
                    if cycle % 2 == 0 {
                        Some((
                            (cycle & 0xf) as u8,
                            ((cycle * 3) & 0xf) as u8,
                            ((cycle * 5) & 0xf) as u8,
                            ((cycle * 7) & 0xf) as u8,
                        ))
                    } else {
                        None
                    }
                })
                .collect();
            let sideband_inputs: Vec<u8> = (0..total_cycles)
                .map(|cycle| {
                    let free_bits = ((cycle * 5 + 3) & 0x6) as u8;
                    free_bits | u8::from(requests[cycle].is_some())
                })
                .collect();

            let mut outcomes = Vec::with_capacity(total_cycles);
            for cycle in 0..total_cycles {
                dut.req_sideband = sideband_inputs[cycle];
                match requests[cycle] {
                    Some((x, y, scroll_x, scroll_y)) => {
                        dut.req_valid = 1;
                        dut.req_x = x;
                        dut.req_y = y;
                        dut.req_scroll_x = scroll_x;
                        dut.req_scroll_y = scroll_y;
                    }
                    None => {
                        dut.req_valid = 0;
                    }
                }

                dut.clk = 0;
                dut.eval();
                let outcome = (
                    dut.resp_valid != 0,
                    dut.resp_index,
                    dut.resp_sideband,
                );
                dut.clk = 1;
                dut.eval();
                dut.clk = 0;
                dut.eval();
                outcomes.push(outcome);
            }

            let expected_latency = 2 + (2 * $mem_read_latency);
            let first_response_cycle = outcomes
                .iter()
                .position(|&(resp_valid, _, _)| resp_valid)
                .expect("expected at least one response");
            assert_eq!(
                first_response_cycle, expected_latency,
                "mem_read_latency={} must produce a {}-cycle pipeline",
                $mem_read_latency, expected_latency
            );

            for (cycle, &(resp_valid, resp_index, resp_sideband)) in outcomes.iter().enumerate() {
                let expected_sideband = if cycle < expected_latency {
                    0
                } else {
                    sideband_inputs[cycle - expected_latency]
                };
                assert_eq!(
                    resp_sideband, expected_sideband,
                    "sideband misaligned at cycle {cycle} for mem_read_latency={}",
                    $mem_read_latency
                );
                assert_eq!(
                    resp_valid,
                    (resp_sideband & 0x1) != 0,
                    "response valid misaligned with sideband de at cycle {cycle} for mem_read_latency={}",
                    $mem_read_latency
                );
                if resp_valid {
                    let request_cycle = cycle - expected_latency;
                    let (x, y, scroll_x, scroll_y) = requests[request_cycle]
                        .expect("response must correspond to an accepted request");
                    assert_eq!(
                        resp_index,
                        expected_scrolled_index(x, y, scroll_x, scroll_y),
                        "pixel index response latency mismatch at cycle {cycle} for mem_read_latency={}",
                        $mem_read_latency
                    );
                }
            }
        }
    };
}

test_tile_index_pipe_mem_latency!(
    test_tile_index_pipe_mem_read_latency_1,
    TileIndexPipeMemLatency1TestWrapper,
    1
);
test_tile_index_pipe_mem_latency!(
    test_tile_index_pipe_mem_read_latency_3,
    TileIndexPipeMemLatency3TestWrapper,
    3
);

#[test]
fn test_tile_index_pipe_reset_clears_in_flight_requests_and_responses() {
    let runtime =
        create_tile_index_pipe_runtime().expect("Failed to create tile_index_pipe runtime");
    let mut dut = runtime
        .create_model_simple::<TileIndexPipeTestWrapper>()
        .expect("Failed to create tile_index_pipe model");
    reset_dut(&mut dut);

    let requests = [
        (1u8, 2u8, 0u8, 0u8),
        (9u8, 4u8, 3u8, 5u8),
        (14u8, 12u8, 7u8, 9u8),
    ];
    for request in requests {
        let outcome = step(&mut dut, Some(request));
        assert!(
            !outcome.resp_valid,
            "no response before reset while in flight"
        );
    }

    reset_dut(&mut dut);
    assert_eq!(dut.resp_valid, 0, "reset must clear response valid state");
    assert_eq!(dut.resp_sideband, 0, "reset must clear sideband state");

    for _ in 0..24 {
        let outcome = step(&mut dut, None);
        assert!(!outcome.resp_valid, "no stale response may survive reset");
        assert_eq!(outcome.resp_sideband, 0, "sideband must stay cleared");
    }

    let fresh = (6u8, 10u8, 2u8, 14u8);
    let outcome = step(&mut dut, Some(fresh));
    assert!(!outcome.resp_valid);

    let mut fresh_responses = Vec::new();
    for _ in 0..32 {
        let outcome = step(&mut dut, None);
        if outcome.resp_valid {
            fresh_responses.push(outcome.resp_index);
        }
    }
    assert_eq!(
        fresh_responses,
        vec![expected_scrolled_index(fresh.0, fresh.1, fresh.2, fresh.3)],
        "post-reset response must match the fresh request only"
    );
}
