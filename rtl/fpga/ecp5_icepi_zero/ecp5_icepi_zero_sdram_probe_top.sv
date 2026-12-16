`default_nettype none

module sdram_probe_reporter #(
    parameter int unsigned PROBE_STAGE = 0,
    parameter int unsigned CHIP_CLK_DEG = 180,
    parameter int unsigned SAMPLE_CLK_DEG = 0,
    parameter int unsigned EXTRA_READ_LATENCY_CYCLES = 0,
    parameter int unsigned CAS_LATENCY = 3
) (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        start,
    input  wire logic [4:0]  kind,
    input  wire logic [31:0] arg0,
    input  wire logic [31:0] arg1,
    input  wire logic [31:0] arg2,
    input  wire logic [31:0] arg3,
    output logic             busy,
    output logic [7:0]       tx_data,
    output logic             tx_valid,
    input  wire logic        tx_ready
);

    localparam logic [3:0] TOK_END   = 4'd0;
    localparam logic [3:0] TOK_LIT   = 4'd1;
    localparam logic [3:0] TOK_HEX8  = 4'd2;
    localparam logic [3:0] TOK_DEC   = 4'd4;

    localparam int LIT_PROBE_PREFIX   = 0;
    localparam int LIT_CHIPCLK        = 1;
    localparam int LIT_SAMPLE         = 2;
    localparam int LIT_EXTRA          = 3;
    localparam int LIT_CAS            = 4;
    localparam int LIT_CRLF           = 5;
    localparam int LIT_INIT_PASS      = 6;
    localparam int LIT_INIT_FAIL      = 7;
    localparam int LIT_SMOKE_SKIP     = 8;
    localparam int LIT_SMOKE_PASS     = 9;
    localparam int LIT_SMOKE_FAIL_ID  = 10;
    localparam int LIT_ADDR           = 11;
    localparam int LIT_GOT            = 12;
    localparam int LIT_EXP            = 13;
    localparam int LIT_READY          = 14;
    localparam int LIT_RESET          = 15;
    localparam int LIT_ERR_CMD        = 16;
    localparam int LIT_ERR_UART       = 17;
    localparam int LIT_ERR_NOPLL      = 18;
    localparam int LIT_STATUS_PREFIX  = 19;
    localparam int LIT_INIT_EQ        = 20;
    localparam int LIT_SMOKE_EQ       = 21;
    localparam int LIT_LASTFAIL_EQ    = 22;
    localparam int LIT_PHASE_EQ       = 23;
    localparam int LIT_TEST_S_START   = 24;
    localparam int LIT_TEST_S_PASS    = 25;
    localparam int LIT_TEST_S_FAIL_ID = 26;
    localparam int LIT_TEST_R_START   = 27;
    localparam int LIT_TEST_R_PASS    = 28;
    localparam int LIT_TEST_R_FAIL_ID = 29;
    localparam int LIT_TEST_F_PASS    = 30;
    localparam int LIT_TEST_F_FAIL_ID = 31;
    localparam int LIT_W_OK           = 32;
    localparam int LIT_W_FAIL         = 33;
    localparam int LIT_W_TIMEOUT      = 34;
    localparam int LIT_D_PREFIX       = 35;
    localparam int LIT_D_TIMEOUT      = 36;
    localparam int LIT_D_ERR_RANGE    = 37;
    localparam int LIT_SPACE          = 38;
    localparam int LIT_PHASE_PREFIX   = 39;
    localparam int LIT_SWEEP_PREFIX   = 40;
    localparam int LIT_SWEEP_PASS     = 41;
    localparam int LIT_SWEEP_FAIL     = 42;
    localparam int LIT_SWEEP_DONE_PFX = 43;

    localparam int K_PROBE        = 0;
    localparam int K_INIT_PASS    = 1;
    localparam int K_INIT_FAIL    = 2;
    localparam int K_SMOKE_SKIP   = 3;
    localparam int K_SMOKE_PASS   = 4;
    localparam int K_SMOKE_FAIL   = 5;
    localparam int K_READY        = 6;
    localparam int K_RESET        = 7;
    localparam int K_ERR_CMD      = 8;
    localparam int K_ERR_UART     = 9;
    localparam int K_ERR_NOPLL    = 10;
    localparam int K_STATUS       = 11;
    localparam int K_TEST_S_START = 12;
    localparam int K_TEST_S_PASS  = 13;
    localparam int K_TEST_S_FAIL  = 14;
    localparam int K_TEST_R_START = 15;
    localparam int K_TEST_R_PASS  = 16;
    localparam int K_TEST_R_FAIL  = 17;
    localparam int K_TEST_F_PASS  = 18;
    localparam int K_TEST_F_FAIL  = 19;
    localparam int K_W_OK         = 20;
    localparam int K_W_FAIL       = 21;
    localparam int K_W_TIMEOUT    = 22;
    localparam int K_D_OK         = 23;
    localparam int K_D_TIMEOUT    = 24;
    localparam int K_D_ERR_RANGE  = 25;
    localparam int K_PHASE        = 26;
    localparam int K_SWEEP_PASS   = 27;
    localparam int K_SWEEP_FAIL   = 28;
    localparam int K_SWEEP_DONE   = 29;

    typedef enum logic [2:0] {
        R_IDLE,
        R_FETCH,
        R_DECODE,
        R_LIT,
        R_HEX8,
        R_DEC_SUB,
        R_DEC_EMIT
    } rstate_t;

    rstate_t rstate;
    logic [4:0] kind_reg;
    logic [31:0] a0;
    logic [31:0] a1;
    logic [31:0] a2;
    logic [31:0] a3;
    logic [5:0] step;
    logic [5:0] str_id;
    logic [5:0] str_idx;
    logic [5:0] str_remaining;
    logic [31:0] hex_shift_reg;
    logic [3:0] hex_chars_remaining;
    logic [31:0] dec_rem;
    logic [3:0] dec_div_idx;
    logic [3:0] dec_digit;
    logic dec_started;
    logic [7:0] dec_out_char;

    logic [15:0] token_reg;
    logic [7:0] lit_char_out;

    function automatic logic [15:0] script_token(
        input logic [4:0] k,
        input logic [5:0] s
    );
        begin
            script_token = {TOK_END, 12'd0};
            case (32'(k))
                K_PROBE: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_PROBE_PREFIX)};
                        1: script_token = {TOK_DEC, 12'd4};
                        2: script_token = {TOK_LIT, 12'(LIT_CHIPCLK)};
                        3: script_token = {TOK_DEC, 12'd5};
                        4: script_token = {TOK_LIT, 12'(LIT_SAMPLE)};
                        5: script_token = {TOK_DEC, 12'd6};
                        6: script_token = {TOK_LIT, 12'(LIT_EXTRA)};
                        7: script_token = {TOK_DEC, 12'd7};
                        8: script_token = {TOK_LIT, 12'(LIT_CAS)};
                        9: script_token = {TOK_DEC, 12'd8};
                        10: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_INIT_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_INIT_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_INIT_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_INIT_FAIL)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SMOKE_SKIP: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SMOKE_SKIP)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SMOKE_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SMOKE_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SMOKE_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SMOKE_FAIL_ID)};
                        1: script_token = {TOK_DEC, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_ADDR)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_GOT)};
                        5: script_token = {TOK_HEX8, 12'd2};
                        6: script_token = {TOK_LIT, 12'(LIT_EXP)};
                        7: script_token = {TOK_HEX8, 12'd3};
                        8: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_READY: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_READY)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_RESET: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_RESET)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_ERR_CMD: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_ERR_CMD)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_ERR_UART: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_ERR_UART)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_ERR_NOPLL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_ERR_NOPLL)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_STATUS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_STATUS_PREFIX)};
                        1: script_token = {TOK_DEC, 12'd4};
                        2: script_token = {TOK_LIT, 12'(LIT_CHIPCLK)};
                        3: script_token = {TOK_DEC, 12'd5};
                        4: script_token = {TOK_LIT, 12'(LIT_SAMPLE)};
                        5: script_token = {TOK_DEC, 12'd6};
                        6: script_token = {TOK_LIT, 12'(LIT_EXTRA)};
                        7: script_token = {TOK_DEC, 12'd7};
                        8: script_token = {TOK_LIT, 12'(LIT_CAS)};
                        9: script_token = {TOK_DEC, 12'd8};
                        10: script_token = {TOK_LIT, 12'(LIT_INIT_EQ)};
                        11: script_token = {TOK_DEC, 12'd0};
                        12: script_token = {TOK_LIT, 12'(LIT_SMOKE_EQ)};
                        13: script_token = {TOK_DEC, 12'd1};
                        14: script_token = {TOK_LIT, 12'(LIT_LASTFAIL_EQ)};
                        15: script_token = {TOK_DEC, 12'd2};
                        16: script_token = {TOK_LIT, 12'(LIT_PHASE_EQ)};
                        17: script_token = {TOK_HEX8, 12'd3};
                        18: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_S_START: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_S_START)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_S_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_S_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_S_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_S_FAIL_ID)};
                        1: script_token = {TOK_DEC, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_ADDR)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_GOT)};
                        5: script_token = {TOK_HEX8, 12'd2};
                        6: script_token = {TOK_LIT, 12'(LIT_EXP)};
                        7: script_token = {TOK_HEX8, 12'd3};
                        8: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_R_START: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_R_START)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_R_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_R_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_R_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_R_FAIL_ID)};
                        1: script_token = {TOK_DEC, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_ADDR)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_GOT)};
                        5: script_token = {TOK_HEX8, 12'd2};
                        6: script_token = {TOK_LIT, 12'(LIT_EXP)};
                        7: script_token = {TOK_HEX8, 12'd3};
                        8: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_F_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_F_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_TEST_F_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_TEST_F_FAIL_ID)};
                        1: script_token = {TOK_DEC, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_ADDR)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_GOT)};
                        5: script_token = {TOK_HEX8, 12'd2};
                        6: script_token = {TOK_LIT, 12'(LIT_EXP)};
                        7: script_token = {TOK_HEX8, 12'd3};
                        8: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_W_OK: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_W_OK)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_SPACE)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_W_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_W_FAIL)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_SPACE)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_SPACE)};
                        5: script_token = {TOK_HEX8, 12'd2};
                        6: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_W_TIMEOUT: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_W_TIMEOUT)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_D_OK: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_D_PREFIX)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_SPACE)};
                        3: script_token = {TOK_HEX8, 12'd1};
                        4: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_D_TIMEOUT: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_D_TIMEOUT)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_D_ERR_RANGE: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_D_ERR_RANGE)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_PHASE: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_PHASE_PREFIX)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SWEEP_PASS: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SWEEP_PREFIX)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_SWEEP_PASS)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SWEEP_FAIL: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SWEEP_PREFIX)};
                        1: script_token = {TOK_HEX8, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_SWEEP_FAIL)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                K_SWEEP_DONE: begin
                    case (s)
                        0: script_token = {TOK_LIT, 12'(LIT_SWEEP_DONE_PFX)};
                        1: script_token = {TOK_DEC, 12'd0};
                        2: script_token = {TOK_LIT, 12'(LIT_CRLF)};
                        default: script_token = {TOK_END, 12'd0};
                    endcase
                end
                default: script_token = {TOK_END, 12'd0};
            endcase
        end
    endfunction

    function automatic logic [5:0] lit_len(input logic [5:0] id);
        begin
            case (32'(id))
                LIT_PROBE_PREFIX: lit_len = 6'd7;
                LIT_CHIPCLK: lit_len = 6'd9;
                LIT_SAMPLE: lit_len = 6'd8;
                LIT_EXTRA: lit_len = 6'd7;
                LIT_CAS: lit_len = 6'd5;
                LIT_CRLF: lit_len = 6'd2;
                LIT_INIT_PASS: lit_len = 6'd11;
                LIT_INIT_FAIL: lit_len = 6'd25;
                LIT_SMOKE_SKIP: lit_len = 6'd12;
                LIT_SMOKE_PASS: lit_len = 6'd12;
                LIT_SMOKE_FAIL_ID: lit_len = 6'd15;
                LIT_ADDR: lit_len = 6'd6;
                LIT_GOT: lit_len = 6'd5;
                LIT_EXP: lit_len = 6'd5;
                LIT_READY: lit_len = 6'd7;
                LIT_RESET: lit_len = 6'd7;
                LIT_ERR_CMD: lit_len = 6'd9;
                LIT_ERR_UART: lit_len = 6'd10;
                LIT_ERR_NOPLL: lit_len = 6'd10;
                LIT_STATUS_PREFIX: lit_len = 6'd14;
                LIT_INIT_EQ: lit_len = 6'd6;
                LIT_SMOKE_EQ: lit_len = 6'd7;
                LIT_LASTFAIL_EQ: lit_len = 6'd10;
                LIT_PHASE_EQ: lit_len = 6'd7;
                LIT_TEST_S_START: lit_len = 6'd14;
                LIT_TEST_S_PASS: lit_len = 6'd13;
                LIT_TEST_S_FAIL_ID: lit_len = 6'd15;
                LIT_TEST_R_START: lit_len = 6'd14;
                LIT_TEST_R_PASS: lit_len = 6'd13;
                LIT_TEST_R_FAIL_ID: lit_len = 6'd15;
                LIT_TEST_F_PASS: lit_len = 6'd13;
                LIT_TEST_F_FAIL_ID: lit_len = 6'd15;
                LIT_W_OK: lit_len = 6'd5;
                LIT_W_FAIL: lit_len = 6'd7;
                LIT_W_TIMEOUT: lit_len = 6'd10;
                LIT_D_PREFIX: lit_len = 6'd2;
                LIT_D_TIMEOUT: lit_len = 6'd10;
                LIT_D_ERR_RANGE: lit_len = 6'd13;
                LIT_SPACE: lit_len = 6'd1;
                LIT_PHASE_PREFIX: lit_len = 6'd6;
                LIT_SWEEP_PREFIX: lit_len = 6'd6;
                LIT_SWEEP_PASS: lit_len = 6'd7;
                LIT_SWEEP_FAIL: lit_len = 6'd7;
                LIT_SWEEP_DONE_PFX: lit_len = 6'd11;
                default: lit_len = 6'd0;
            endcase
        end
    endfunction

    function automatic logic [7:0] lit_char(
        input logic [5:0] id,
        input logic [5:0] idx
    );
        logic [8*32-1:0] s;
        integer len;
        integer k;
        begin
            s = '0;
            len = 0;
            case (32'(id))
                LIT_PROBE_PREFIX: begin s = "PROBE P"; len = 7; end
                LIT_CHIPCLK: begin s = " chipclk="; len = 9; end
                LIT_SAMPLE: begin s = " sample="; len = 8; end
                LIT_EXTRA: begin s = " extra="; len = 7; end
                LIT_CAS: begin s = " cas="; len = 5; end
                LIT_CRLF: begin s = "\r\n"; len = 2; end
                LIT_INIT_PASS: begin s = "INIT PASS\r\n"; len = 11; end
                LIT_INIT_FAIL: begin s = "INIT FAIL code=IF cycles="; len = 25; end
                LIT_SMOKE_SKIP: begin s = "SMOKE SKIP\r\n"; len = 12; end
                LIT_SMOKE_PASS: begin s = "SMOKE PASS\r\n"; len = 12; end
                LIT_SMOKE_FAIL_ID: begin s = "SMOKE FAIL id="; len = 15; end
                LIT_ADDR: begin s = " addr="; len = 6; end
                LIT_GOT: begin s = " got="; len = 5; end
                LIT_EXP: begin s = " exp="; len = 5; end
                LIT_READY: begin s = "READY\r\n"; len = 7; end
                LIT_RESET: begin s = "RESET\r\n"; len = 7; end
                LIT_ERR_CMD: begin s = "ERR CMD\r\n"; len = 9; end
                LIT_ERR_UART: begin s = "ERR UART\r\n"; len = 10; end
                LIT_ERR_NOPLL: begin s = "ERR NOPLL\r\n"; len = 10; end
                LIT_STATUS_PREFIX: begin s = "STATUS stage=P"; len = 14; end
                LIT_INIT_EQ: begin s = " init="; len = 6; end
                LIT_SMOKE_EQ: begin s = " smoke="; len = 7; end
                LIT_LASTFAIL_EQ: begin s = " lastfail="; len = 10; end
                LIT_PHASE_EQ: begin s = " phase="; len = 7; end
                LIT_TEST_S_START: begin s = "TEST S START\r\n"; len = 14; end
                LIT_TEST_S_PASS: begin s = "TEST S PASS\r\n"; len = 13; end
                LIT_TEST_S_FAIL_ID: begin s = "TEST S FAIL id="; len = 15; end
                LIT_TEST_R_START: begin s = "TEST R START\r\n"; len = 14; end
                LIT_TEST_R_PASS: begin s = "TEST R PASS\r\n"; len = 13; end
                LIT_TEST_R_FAIL_ID: begin s = "TEST R FAIL id="; len = 15; end
                LIT_TEST_F_PASS: begin s = "TEST F PASS\r\n"; len = 13; end
                LIT_TEST_F_FAIL_ID: begin s = "TEST F FAIL id="; len = 15; end
                LIT_W_OK: begin s = "W OK "; len = 5; end
                LIT_W_FAIL: begin s = "W FAIL "; len = 7; end
                LIT_W_TIMEOUT: begin s = "W TIMEOUT "; len = 10; end
                LIT_D_PREFIX: begin s = "D "; len = 2; end
                LIT_D_TIMEOUT: begin s = "D TIMEOUT "; len = 10; end
                LIT_D_ERR_RANGE: begin s = "D ERR RANGE\r\n"; len = 13; end
                LIT_SPACE: begin s = " "; len = 1; end
                LIT_PHASE_PREFIX: begin s = "PHASE "; len = 6; end
                LIT_SWEEP_PREFIX: begin s = "SWEEP "; len = 6; end
                LIT_SWEEP_PASS: begin s = " PASS\r\n"; len = 7; end
                LIT_SWEEP_FAIL: begin s = " FAIL\r\n"; len = 7; end
                LIT_SWEEP_DONE_PFX: begin s = "SWEEP DONE "; len = 11; end
                default: begin s = '0; len = 0; end
            endcase
            k = len - 1 - int'(idx);
            if (k >= 0 && k < 32) begin
                lit_char = s[k*8 +: 8];
            end else begin
                lit_char = 8'h00;
            end
        end
    endfunction

    function automatic logic [31:0] slot_value(input logic [3:0] slot);
        begin
            case (slot)
                4'd0: slot_value = a0;
                4'd1: slot_value = a1;
                4'd2: slot_value = a2;
                4'd3: slot_value = a3;
                4'd4: slot_value = 32'(PROBE_STAGE);
                4'd5: slot_value = 32'(CHIP_CLK_DEG);
                4'd6: slot_value = 32'(SAMPLE_CLK_DEG);
                4'd7: slot_value = 32'(EXTRA_READ_LATENCY_CYCLES);
                4'd8: slot_value = 32'(CAS_LATENCY);
                default: slot_value = 32'd0;
            endcase
        end
    endfunction

    function automatic logic [31:0] pow10(input logic [3:0] idx);
        begin
            case (idx)
                4'd0: pow10 = 32'd1;
                4'd1: pow10 = 32'd10;
                4'd2: pow10 = 32'd100;
                4'd3: pow10 = 32'd1000;
                4'd4: pow10 = 32'd10000;
                4'd5: pow10 = 32'd100000;
                4'd6: pow10 = 32'd1000000;
                4'd7: pow10 = 32'd10000000;
                4'd8: pow10 = 32'd100000000;
                4'd9: pow10 = 32'd1000000000;
                default: pow10 = 32'd0;
            endcase
        end
    endfunction

    function automatic logic [7:0] hex_digit(input logic [3:0] nibble);
        begin
            if (nibble < 4'd10) begin
                hex_digit = 8'h30 + {4'b0000, nibble};
            end else begin
                hex_digit = 8'h61 + {4'b0000, nibble} - 8'd10;
            end
        end
    endfunction

    assign lit_char_out = lit_char(str_id, str_idx);

    always_comb begin
        tx_valid = 1'b0;
        tx_data = 8'h00;
        case (rstate)
            R_LIT: begin
                if (str_remaining != 6'd0) begin
                    tx_valid = 1'b1;
                    tx_data = lit_char_out;
                end
            end
            R_HEX8: begin
                tx_valid = 1'b1;
                tx_data = hex_digit(hex_shift_reg[31:28]);
            end
            R_DEC_EMIT: begin
                tx_valid = 1'b1;
                tx_data = dec_out_char;
            end
            default: begin
                tx_valid = 1'b0;
                tx_data = 8'h00;
            end
        endcase
    end

    always_ff @(posedge clk) begin
        if (rst) begin
            rstate <= R_IDLE;
            busy <= 1'b0;
            token_reg <= 16'd0;
            kind_reg <= 5'd0;
            a0 <= 32'd0;
            a1 <= 32'd0;
            a2 <= 32'd0;
            a3 <= 32'd0;
            step <= 6'd0;
            str_id <= 6'd0;
            str_idx <= 6'd0;
            str_remaining <= 6'd0;
            hex_shift_reg <= 32'd0;
            hex_chars_remaining <= 4'd0;
            dec_rem <= 32'd0;
            dec_div_idx <= 4'd0;
            dec_digit <= 4'd0;
            dec_started <= 1'b0;
            dec_out_char <= 8'd0;
        end else begin
            case (rstate)
                R_IDLE: begin
                    busy <= 1'b0;
                    if (start) begin
                        kind_reg <= kind;
                        a0 <= arg0;
                        a1 <= arg1;
                        a2 <= arg2;
                        a3 <= arg3;
                        step <= 6'd0;
                        busy <= 1'b1;
                        rstate <= R_FETCH;
                    end
                end

                R_FETCH: begin
                    token_reg <= script_token(kind_reg, step);
                    rstate <= R_DECODE;
                end

                R_DECODE: begin
                    case (token_reg[15:12])
                        TOK_END: begin
                            busy <= 1'b0;
                            rstate <= R_IDLE;
                        end
                        TOK_LIT: begin
                            str_id <= token_reg[5:0];
                            str_idx <= 6'd0;
                            str_remaining <= lit_len(token_reg[5:0]);
                            rstate <= R_LIT;
                        end
                        TOK_HEX8: begin
                            hex_shift_reg <= slot_value(token_reg[3:0]);
                            hex_chars_remaining <= 4'd8;
                            rstate <= R_HEX8;
                        end
                        TOK_DEC: begin
                            dec_rem <= slot_value(token_reg[3:0]);
                            dec_div_idx <= 4'd9;
                            dec_digit <= 4'd0;
                            dec_started <= 1'b0;
                            rstate <= R_DEC_SUB;
                        end
                        default: begin
                            step <= step + 1'b1;
                            rstate <= R_FETCH;
                        end
                    endcase
                end

                R_LIT: begin
                    if (str_remaining == 6'd0) begin
                        step <= step + 1'b1;
                        rstate <= R_FETCH;
                    end else if (tx_valid && tx_ready) begin
                        str_idx <= str_idx + 1'b1;
                        str_remaining <= str_remaining - 1'b1;
                        if (str_remaining == 6'd1) begin
                            step <= step + 1'b1;
                            rstate <= R_FETCH;
                        end
                    end
                end

                R_HEX8: begin
                    if (tx_valid && tx_ready) begin
                        hex_shift_reg <= {hex_shift_reg[27:0], 4'h0};
                        if (hex_chars_remaining == 4'd1) begin
                            hex_chars_remaining <= 4'd0;
                            step <= step + 1'b1;
                            rstate <= R_FETCH;
                        end else begin
                            hex_chars_remaining <= hex_chars_remaining - 1'b1;
                        end
                    end
                end

                R_DEC_SUB: begin
                    if (dec_rem >= pow10(dec_div_idx)) begin
                        dec_rem <= dec_rem - pow10(dec_div_idx);
                        dec_digit <= dec_digit + 1'b1;
                    end else if ((dec_digit != 4'd0) || dec_started || (dec_div_idx == 4'd0)) begin
                        dec_out_char <= 8'h30 + {4'b0000, dec_digit};
                        dec_started <= 1'b1;
                        rstate <= R_DEC_EMIT;
                    end else begin
                        dec_div_idx <= dec_div_idx - 1'b1;
                        dec_digit <= 4'd0;
                    end
                end

                R_DEC_EMIT: begin
                    if (tx_valid && tx_ready) begin
                        if (dec_div_idx == 4'd0) begin
                            step <= step + 1'b1;
                            rstate <= R_FETCH;
                        end else begin
                            dec_div_idx <= dec_div_idx - 1'b1;
                            dec_digit <= 4'd0;
                            rstate <= R_DEC_SUB;
                        end
                    end
                end

                default: rstate <= R_IDLE;
            endcase
        end
    end

endmodule

module sdram_probe_word_master #(
    parameter int unsigned TIMEOUT_CYCLES = 1000
) (
    input  wire logic        clk,
    input  wire logic        rst,
    input  wire logic        start,
    input  wire logic        is_write,
    input  wire logic [23:0] addr,
    input  wire logic [31:0] wdata,
    output logic             word_rd,
    output logic             word_wr,
    output logic [23:0]      word_addr,
    output logic [31:0]      word_data,
    input  wire logic [31:0] word_q,
    input  wire logic        word_busy,
    output logic             busy,
    output logic             done,
    output logic             timed_out,
    output logic [31:0]      rdata
);

    localparam int unsigned TIMER_WIDTH = (TIMEOUT_CYCLES <= 1) ? 1 : $clog2(TIMEOUT_CYCLES);

    typedef enum logic [2:0] {
        W_IDLE,
        W_ASSERT,
        W_DEASSERT,
        W_WAIT_BUSY,
        W_WAIT_DONE
    } wstate_t;

    wstate_t wstate;
    logic is_write_l;
    logic [TIMER_WIDTH-1:0] timer;

    always_ff @(posedge clk) begin
        if (rst) begin
            wstate <= W_IDLE;
            word_rd <= 1'b0;
            word_wr <= 1'b0;
            word_addr <= 24'd0;
            word_data <= 32'd0;
            busy <= 1'b0;
            done <= 1'b0;
            timed_out <= 1'b0;
            rdata <= 32'd0;
            is_write_l <= 1'b0;
            timer <= '0;
        end else begin
            done <= 1'b0;
            case (wstate)
                W_IDLE: begin
                    busy <= 1'b0;
                    word_rd <= 1'b0;
                    word_wr <= 1'b0;
                    if (start) begin
                        is_write_l <= is_write;
                        word_addr <= addr;
                        word_data <= wdata;
                        busy <= 1'b1;
                        timed_out <= 1'b0;
                        timer <= '0;
                        wstate <= W_ASSERT;
                    end
                end

                W_ASSERT: begin
                    if (is_write_l) begin
                        word_wr <= 1'b1;
                    end else begin
                        word_rd <= 1'b1;
                    end
                    wstate <= W_DEASSERT;
                end

                W_DEASSERT: begin
                    word_rd <= 1'b0;
                    word_wr <= 1'b0;
                    timer <= '0;
                    wstate <= W_WAIT_BUSY;
                end

                W_WAIT_BUSY: begin
                    if (word_busy) begin
                        timer <= '0;
                        wstate <= W_WAIT_DONE;
                    end else if (timer == TIMER_WIDTH'(TIMEOUT_CYCLES - 1)) begin
                        done <= 1'b1;
                        timed_out <= 1'b1;
                        busy <= 1'b0;
                        wstate <= W_IDLE;
                    end else begin
                        timer <= timer + 1'b1;
                    end
                end

                W_WAIT_DONE: begin
                    if (!word_busy) begin
                        rdata <= word_q;
                        done <= 1'b1;
                        timed_out <= 1'b0;
                        busy <= 1'b0;
                        wstate <= W_IDLE;
                    end else if (timer == TIMER_WIDTH'(TIMEOUT_CYCLES - 1)) begin
                        done <= 1'b1;
                        timed_out <= 1'b1;
                        busy <= 1'b0;
                        wstate <= W_IDLE;
                    end else begin
                        timer <= timer + 1'b1;
                    end
                end

                default: wstate <= W_IDLE;
            endcase
        end
    end

endmodule

module ecp5_icepi_zero_sdram_probe_top #(
    parameter int unsigned PROBE_STAGE = 0,
    parameter bit CHIP_CLK_INVERT = 1'b0,
    parameter bit SAMPLE_CLK_INVERTED = 1'b0,
    parameter int unsigned CHIP_PHASE_DEG = 90,
    parameter int unsigned SAMPLE_PHASE_DEG = 270,
    parameter int unsigned EXTRA_READ_LATENCY_CYCLES = 0,
    parameter int unsigned BASE_READ_CAPTURE_STAGES = 0,
    parameter int unsigned CAS_LATENCY = 3,
    parameter int unsigned BAUD_RATE = 115_200
) (
    input  wire logic        clk,
    input  wire logic        rst_n_btn,
    input  wire logic        usb_rx,
    output logic             usb_tx,
    output logic [12:0]      sdram_a,
    inout  wire logic [15:0] sdram_dq,
    output logic [1:0]       sdram_ba,
    output logic [1:0]       sdram_dqm,
    output logic             sdram_csn,
    output logic             sdram_cke,
    output logic             sdram_clk,
    output logic             sdram_wen,
    output logic             sdram_casn,
    output logic             sdram_rasn
);

    localparam int unsigned BOARD_CLK_FREQ_HZ = 50_000_000;
    localparam int unsigned CONTROLLER_CLK_FREQ_HZ =
        (PROBE_STAGE == 0) ? 50_000_000 : 100_000_000;
    localparam int unsigned BUTTON_DEBOUNCE_US = 10_000;
    localparam logic [17:0] INIT_TIMEOUT_CYCLES = 18'd100_000;
    localparam int unsigned OP_TIMEOUT_CYCLES = 1000;
    localparam logic [16:0] SOFT_RESET_CYCLES = 17'd50_000;
    localparam logic [19:0] REFRESH_PERSIST_CYCLES = 20'd500_000;
    localparam int unsigned CHIP_PHASE_EFF_DEG = CHIP_PHASE_DEG % 360;
    localparam int unsigned SAMPLE_PHASE_EFF_DEG = SAMPLE_PHASE_DEG % 360;
    localparam int unsigned CHIP_CLK_DEG =
        (PROBE_STAGE == 0) ?
            (CHIP_CLK_INVERT ? 0 : 180) :
            (CHIP_CLK_INVERT ? ((CHIP_PHASE_EFF_DEG + 180) % 360) : CHIP_PHASE_EFF_DEG);
    localparam int unsigned SAMPLE_CLK_DEG =
        (PROBE_STAGE == 0) ?
            (SAMPLE_CLK_INVERTED ? 180 : 0) :
            (SAMPLE_CLK_INVERTED ? ((SAMPLE_PHASE_EFF_DEG + 180) % 360) : SAMPLE_PHASE_EFF_DEG);
    localparam logic [31:0] PATTERN_A = 32'hA5A5_5A5A;
    localparam logic [31:0] PATTERN_B = 32'h5A5A_A5A5;

    localparam logic [3:0] OP_STATUS = 4'd0;
    localparam logic [3:0] OP_S      = 4'd1;
    localparam logic [3:0] OP_R      = 4'd2;
    localparam logic [3:0] OP_F      = 4'd3;
    localparam logic [3:0] OP_W      = 4'd4;
    localparam logic [3:0] OP_D      = 4'd5;
    localparam logic [3:0] OP_X      = 4'd6;
    localparam logic [3:0] OP_PINC   = 4'd7;
    localparam logic [3:0] OP_PDEC   = 4'd8;
    localparam logic [3:0] OP_SWEEP  = 4'd9;
    localparam logic [3:0] OP_ERR    = 4'd10;

    localparam int K_PROBE        = 0;
    localparam int K_INIT_PASS    = 1;
    localparam int K_INIT_FAIL    = 2;
    localparam int K_SMOKE_SKIP   = 3;
    localparam int K_SMOKE_PASS   = 4;
    localparam int K_SMOKE_FAIL   = 5;
    localparam int K_READY        = 6;
    localparam int K_RESET        = 7;
    localparam int K_ERR_CMD      = 8;
    localparam int K_ERR_UART     = 9;
    localparam int K_ERR_NOPLL    = 10;
    localparam int K_STATUS       = 11;
    localparam int K_TEST_S_START = 12;
    localparam int K_TEST_S_PASS  = 13;
    localparam int K_TEST_S_FAIL  = 14;
    localparam int K_TEST_R_START = 15;
    localparam int K_TEST_R_PASS  = 16;
    localparam int K_TEST_R_FAIL  = 17;
    localparam int K_TEST_F_PASS  = 18;
    localparam int K_TEST_F_FAIL  = 19;
    localparam int K_W_OK         = 20;
    localparam int K_W_FAIL       = 21;
    localparam int K_W_TIMEOUT    = 22;
    localparam int K_D_OK         = 23;
    localparam int K_D_TIMEOUT    = 24;
    localparam int K_D_ERR_RANGE  = 25;
    localparam int K_PHASE        = 26;
    localparam int K_SWEEP_PASS   = 27;
    localparam int K_SWEEP_FAIL   = 28;
    localparam int K_SWEEP_DONE   = 29;

    // Board reset: synchronize and debounce the active-low pushbutton.
    logic rst_n_btn_sync2;
    logic rst_n_btn_debounced;
    logic rst_board;

    ff_sync #(
        .WIDTH(1)
    ) rst_n_btn_sync_inst (
        .clk(clk),
        .rst(1'b0),
        .din(rst_n_btn),
        .dout(rst_n_btn_sync2)
    );

    debouncer #(
        .CLK_FREQ_HZ(BOARD_CLK_FREQ_HZ),
        .STABLE_TIME_US(BUTTON_DEBOUNCE_US)
    ) rst_n_btn_debouncer_inst (
        .clk(clk),
        .rst(~rst_n_btn_sync2),
        .din(rst_n_btn_sync2),
        .dout(rst_n_btn_debounced)
    );

    assign rst_board = ~rst_n_btn_debounced;

    logic ctrl_clk;
    logic sample_clk;
    logic ctrl_rst;
    logic pll_phasedir;
    logic pll_phasestep;
    logic pll_phaseloadreg;
    logic probe_reset_clean;
    logic soft_reset_trigger;
    logic [16:0] soft_reset_counter;
    logic soft_reset_active;
    logic probe_rst;

    assign soft_reset_active = (soft_reset_counter != 17'd0);
    assign probe_rst = probe_reset_clean | soft_reset_active;

    generate
        if (PROBE_STAGE == 0) begin : gen_direct_clocking
            assign ctrl_clk = clk;
            assign sample_clk = SAMPLE_CLK_INVERTED ? ~clk : clk;
            assign ctrl_rst = probe_rst;
            assign probe_reset_clean = rst_board;

            ODDRX1F sdram_clk_oddr (
                .SCLK(clk),
                .RST(probe_rst),
                .D0(CHIP_CLK_INVERT ? 1'b1 : 1'b0),
                .D1(CHIP_CLK_INVERT ? 1'b0 : 1'b1),
                .Q(sdram_clk)
            );
        end else begin : gen_pll_clocking
            logic [3:0] pll_clk_o;
            logic pll_locked;
            logic pll_locked_board_sync;
            logic ctrl_rst_sync;

            ff_sync #(
                .STAGES(2),
                .WIDTH(1)
            ) pll_locked_sync_inst (
                .clk(clk),
                .rst(1'b0),
                .din(pll_locked),
                .dout(pll_locked_board_sync)
            );

            ecp5pll #(
                .in_hz(50_000_000),
                .out0_hz(100_000_000),
                .out0_deg(0),
                .out1_hz(100_000_000),
                .out1_deg(CHIP_PHASE_DEG),
                .out2_hz(100_000_000),
                .out2_deg(SAMPLE_PHASE_DEG),
                .out3_hz(0),
                .dynamic_en(1)
            ) pll_inst (
                .clk_i(clk),
                .clk_o(pll_clk_o),
                .reset(1'b0),
                .standby(1'b0),
                .phasesel(2'd1),
                .phasedir(pll_phasedir),
                .phasestep(pll_phasestep),
                .phaseloadreg(pll_phaseloadreg),
                .locked(pll_locked)
            );

            assign ctrl_clk = pll_clk_o[0];
            assign sample_clk =
                SAMPLE_CLK_INVERTED ? ~pll_clk_o[2] : pll_clk_o[2];
            assign probe_reset_clean = rst_board | ~pll_locked_board_sync;
            ff_sync #(
                .STAGES(2),
                .WIDTH(1),
                .RESET_VALUE(1'b1)
            ) ctrl_rst_sync_inst (
                .clk(ctrl_clk),
                .rst(probe_rst),
                .din(1'b0),
                .dout(ctrl_rst_sync)
            );
            assign ctrl_rst = ctrl_rst_sync;

            ODDRX1F sdram_clk_oddr (
                .SCLK(pll_clk_o[1]),
                .RST(probe_rst),
                .D0(CHIP_CLK_INVERT ? 1'b0 : 1'b1),
                .D1(CHIP_CLK_INVERT ? 1'b1 : 1'b0),
                .Q(sdram_clk)
            );
        end
    endgenerate

    always_ff @(posedge clk) begin
        if (probe_reset_clean) begin
            soft_reset_counter <= '0;
        end else if (soft_reset_trigger) begin
            soft_reset_counter <= SOFT_RESET_CYCLES;
        end else if (soft_reset_active) begin
            soft_reset_counter <= soft_reset_counter - 1'b1;
        end
    end

    logic [7:0] uart_tx_data;
    logic uart_tx_valid;
    logic uart_tx_ready;
    logic [7:0] uart_rx_data;
    logic uart_rx_valid;
    logic uart_rx_ready;
    logic uart_rx_error;
    logic uart_rx_error_clr;

    assign uart_rx_ready = 1'b1;

    uart #(
        .CLK_FREQ_HZ(BOARD_CLK_FREQ_HZ),
        .BAUD_RATE(BAUD_RATE)
    ) uart_inst (
        .clk(clk),
        .rst(probe_reset_clean),
        .tx_data(uart_tx_data),
        .tx_valid(uart_tx_valid),
        .tx_ready(uart_tx_ready),
        .rx_data(uart_rx_data),
        .rx_valid(uart_rx_valid),
        .rx_ready(uart_rx_ready),
        .rx_error(uart_rx_error),
        .rx_error_clr(uart_rx_error_clr),
        .tx_out(usb_tx),
        .rx_in(usb_rx)
    );

    logic r_start;
    logic [4:0] r_kind;
    logic [31:0] r_arg0;
    logic [31:0] r_arg1;
    logic [31:0] r_arg2;
    logic [31:0] r_arg3;
    logic r_busy;

    sdram_probe_reporter #(
        .PROBE_STAGE(PROBE_STAGE),
        .CHIP_CLK_DEG(CHIP_CLK_DEG),
        .SAMPLE_CLK_DEG(SAMPLE_CLK_DEG),
        .EXTRA_READ_LATENCY_CYCLES(EXTRA_READ_LATENCY_CYCLES),
        .CAS_LATENCY(CAS_LATENCY)
    ) reporter_inst (
        .clk(clk),
        .rst(probe_reset_clean),
        .start(r_start),
        .kind(r_kind),
        .arg0(r_arg0),
        .arg1(r_arg1),
        .arg2(r_arg2),
        .arg3(r_arg3),
        .busy(r_busy),
        .tx_data(uart_tx_data),
        .tx_valid(uart_tx_valid),
        .tx_ready(uart_tx_ready)
    );

    logic word_rd;
    logic word_wr;
    logic [23:0] word_addr;
    logic [31:0] word_data;
    logic [31:0] word_q;
    logic word_busy;

    logic ctrl_word_rd;
    logic ctrl_word_wr;
    logic [23:0] ctrl_word_addr;
    logic [31:0] ctrl_word_data;
    logic [31:0] ctrl_word_q;
    logic ctrl_word_busy;

    sdram_controller #(
        .CONTROLLER_CLK_FREQ_HZ(CONTROLLER_CLK_FREQ_HZ),
        .CAS_LATENCY(CAS_LATENCY),
        .EXTRA_READ_LATENCY_CYCLES(EXTRA_READ_LATENCY_CYCLES),
        .BASE_READ_CAPTURE_STAGES(BASE_READ_CAPTURE_STAGES),
        .INIT_DELAY_US(200),
        .BANK_ADDR_BITS(2),
        .ROW_ADDR_BITS(13),
        .COL_WORD_BITS(8),
        .USE_EXTENDED_MODE_REG(1'b0),
        .INIT_REFRESH_COUNT(8),
        .INIT_DQM_HIGH(1'b1),
        .AUTO_PRECHARGE_LAST(1'b1),
        .T_RAS_NS(42),
        .T_RC_NS(60)
    ) sdram_controller_inst (
        .controller_clk(ctrl_clk),
        .sample_clk(sample_clk),
        .rst(ctrl_rst),
        .phy_cke(sdram_cke),
        .phy_cas(sdram_casn),
        .phy_ras(sdram_rasn),
        .phy_we(sdram_wen),
        .phy_ba(sdram_ba),
        .phy_a(sdram_a),
        .phy_dq(sdram_dq),
        .phy_dqm(sdram_dqm),
        .word_rd(ctrl_word_rd),
        .word_wr(ctrl_word_wr),
        .word_addr(ctrl_word_addr),
        .word_data(ctrl_word_data),
        .word_q(ctrl_word_q),
        .word_busy(ctrl_word_busy)
    );

    generate
        if (PROBE_STAGE == 0) begin : gen_direct_word_path
            assign ctrl_word_rd = word_rd;
            assign ctrl_word_wr = word_wr;
            assign ctrl_word_addr = word_addr;
            assign ctrl_word_data = word_data;
            assign word_q = ctrl_word_q;
            assign word_busy = ctrl_word_busy;
        end else begin : gen_cdc_word_path
            logic word_req_toggle;
            logic word_req_is_write;
            logic [23:0] word_req_addr;
            logic [31:0] word_req_data;
            logic ctrl_req_sync1;
            logic ctrl_req_sync2;
            logic ctrl_req_seen;
            logic ctrl_word_rd_reg;
            logic ctrl_word_wr_reg;
            logic [23:0] ctrl_word_addr_reg;
            logic [31:0] ctrl_word_data_reg;

            always_ff @(posedge clk) begin
                if (probe_rst) begin
                    word_req_toggle <= 1'b0;
                    word_req_is_write <= 1'b0;
                    word_req_addr <= 24'd0;
                    word_req_data <= 32'd0;
                end else if (word_rd || word_wr) begin
                    word_req_toggle <= ~word_req_toggle;
                    word_req_is_write <= word_wr;
                    word_req_addr <= word_addr;
                    word_req_data <= word_data;
                end
            end

            always_ff @(posedge ctrl_clk) begin
                if (ctrl_rst) begin
                    ctrl_req_sync1 <= 1'b0;
                    ctrl_req_sync2 <= 1'b0;
                    ctrl_req_seen <= 1'b0;
                    ctrl_word_rd_reg <= 1'b0;
                    ctrl_word_wr_reg <= 1'b0;
                    ctrl_word_addr_reg <= 24'd0;
                    ctrl_word_data_reg <= 32'd0;
                end else begin
                    ctrl_req_sync1 <= word_req_toggle;
                    ctrl_req_sync2 <= ctrl_req_sync1;
                    ctrl_word_rd_reg <= 1'b0;
                    ctrl_word_wr_reg <= 1'b0;
                    if (ctrl_req_sync2 != ctrl_req_seen) begin
                        ctrl_req_seen <= ctrl_req_sync2;
                        ctrl_word_rd_reg <= ~word_req_is_write;
                        ctrl_word_wr_reg <= word_req_is_write;
                        ctrl_word_addr_reg <= word_req_addr;
                        ctrl_word_data_reg <= word_req_data;
                    end
                end
            end

            assign ctrl_word_rd = ctrl_word_rd_reg;
            assign ctrl_word_wr = ctrl_word_wr_reg;
            assign ctrl_word_addr = ctrl_word_addr_reg;
            assign ctrl_word_data = ctrl_word_data_reg;

            ff_sync #(
                .STAGES(2),
                .WIDTH(1),
                .RESET_VALUE(1'b1)
            ) word_busy_sync_inst (
                .clk(clk),
                .rst(probe_rst),
                .din(ctrl_word_busy),
                .dout(word_busy)
            );

            ff_sync #(
                .STAGES(2),
                .WIDTH(32)
            ) word_q_sync_inst (
                .clk(clk),
                .rst(probe_rst),
                .din(ctrl_word_q),
                .dout(word_q)
            );
        end
    endgenerate

    assign sdram_csn = 1'b0;

    logic op_start;
    logic op_is_write;
    logic [23:0] op_addr;
    logic [31:0] op_wdata;
    logic op_busy;
    logic op_done;
    logic op_timeout;
    logic [31:0] op_rdata;

    sdram_probe_word_master #(
        .TIMEOUT_CYCLES(OP_TIMEOUT_CYCLES)
    ) word_master_inst (
        .clk(clk),
        .rst(probe_rst),
        .start(op_start),
        .is_write(op_is_write),
        .addr(op_addr),
        .wdata(op_wdata),
        .word_rd(word_rd),
        .word_wr(word_wr),
        .word_addr(word_addr),
        .word_data(word_data),
        .word_q(word_q),
        .word_busy(word_busy),
        .busy(op_busy),
        .done(op_done),
        .timed_out(op_timeout),
        .rdata(op_rdata)
    );

    // UART command parser.
    localparam int MAX_CMD_LEN = 32;
    logic [7:0] cmd_buf [0:MAX_CMD_LEN-1];
    logic [5:0] line_len;
    logic line_overflow;
    logic cmd_pending;
    logic [3:0] cmd_opcode;
    logic [31:0] cmd_addr;
    logic [31:0] cmd_data;
    logic [31:0] cmd_arg;
    logic pending_x;
    logic uart_err_active;
    logic uart_err_pending;
    logic cmd_ack;
    logic x_ack;
    logic uart_err_ack;
    logic control_idle;

    logic parsed_valid;
    logic [3:0] parsed_opcode;
    logic [31:0] parsed_addr;
    logic [31:0] parsed_data;
    logic [31:0] parsed_arg;
    logic [32:0] parsed_hex_a;
    logic [32:0] parsed_hex_b;
    logic [32:0] parsed_dec;
    logic [31:0] rx_dec_accum;
    logic [5:0] rx_dec_count;
    logic rx_dec_ok;

    function automatic logic [32:0] parse_hex8_at(input logic [5:0] start_idx);
        logic ok;
        logic [31:0] val;
        logic [7:0] ch;
        logic [3:0] nib;
        begin
            ok = 1'b1;
            val = 32'd0;
            for (int i = 0; i < 8; i++) begin
                ch = cmd_buf[int'(start_idx) + i];
                if (ch >= "0" && ch <= "9") begin
                    nib = 4'(ch - "0");
                end else if (ch >= "a" && ch <= "f") begin
                    nib = 4'(ch - "a" + 8'd10);
                end else if (ch >= "A" && ch <= "F") begin
                    nib = 4'(ch - "A" + 8'd10);
                end else begin
                    nib = 4'd0;
                    ok = 1'b0;
                end
                val = {val[27:0], nib};
            end
            parse_hex8_at = {ok, val};
        end
    endfunction

    always_comb begin
        parsed_hex_a = parse_hex8_at(6'd2);
        parsed_hex_b = parse_hex8_at(6'd11);
        parsed_dec = {rx_dec_ok && (rx_dec_count != 6'd0), rx_dec_accum};

        parsed_valid = 1'b0;
        parsed_opcode = OP_ERR;
        parsed_addr = 32'd0;
        parsed_data = 32'd0;
        parsed_arg = 32'd0;

        if (!line_overflow) begin
            if (line_len == 6'd1) begin
                case (cmd_buf[0])
                    "?": begin parsed_valid = 1'b1; parsed_opcode = OP_STATUS; end
                    "S": begin parsed_valid = 1'b1; parsed_opcode = OP_S; end
                    "R": begin parsed_valid = 1'b1; parsed_opcode = OP_R; end
                    "F": begin parsed_valid = 1'b1; parsed_opcode = OP_F; end
                    "X": begin parsed_valid = 1'b1; parsed_opcode = OP_X; end
                    default: begin parsed_valid = 1'b0; parsed_opcode = OP_ERR; end
                endcase
            end else if (line_len == 6'd2 && cmd_buf[0] == "P" &&
                         (cmd_buf[1] == "+" || cmd_buf[1] == "-")) begin
                parsed_valid = 1'b1;
                parsed_opcode = (cmd_buf[1] == "+") ? OP_PINC : OP_PDEC;
            end else if (line_len == 6'd10 && cmd_buf[0] == "D" && cmd_buf[1] == " ") begin
                if (parsed_hex_a[32]) begin
                    parsed_valid = 1'b1;
                    parsed_opcode = OP_D;
                    parsed_addr = parsed_hex_a[31:0];
                end
            end else if (line_len == 6'd19 && cmd_buf[0] == "W" && cmd_buf[1] == " " &&
                         cmd_buf[10] == " ") begin
                if (parsed_hex_a[32] && parsed_hex_b[32]) begin
                    parsed_valid = 1'b1;
                    parsed_opcode = OP_W;
                    parsed_addr = parsed_hex_a[31:0];
                    parsed_data = parsed_hex_b[31:0];
                end
            end else if (line_len >= 6'd3 && line_len <= 6'd13 &&
                         cmd_buf[0] == "A" && cmd_buf[1] == " " && parsed_dec[32]) begin
                parsed_valid = 1'b1;
                parsed_opcode = OP_SWEEP;
                parsed_arg = parsed_dec[31:0];
            end
        end
    end

    always_ff @(posedge clk) begin
        if (probe_reset_clean) begin
            line_len <= 6'd0;
            line_overflow <= 1'b0;
            cmd_pending <= 1'b0;
            cmd_opcode <= OP_ERR;
            cmd_addr <= 32'd0;
            cmd_data <= 32'd0;
            cmd_arg <= 32'd0;
            pending_x <= 1'b0;
            uart_err_active <= 1'b0;
            uart_err_pending <= 1'b0;
            uart_rx_error_clr <= 1'b0;
            rx_dec_accum <= 32'd0;
            rx_dec_count <= 6'd0;
            rx_dec_ok <= 1'b1;
            for (int i = 0; i < MAX_CMD_LEN; i++) begin
                cmd_buf[i] <= 8'h00;
            end
        end else begin
            uart_rx_error_clr <= 1'b0;
            if (cmd_ack) begin
                cmd_pending <= 1'b0;
            end
            if (x_ack) begin
                pending_x <= 1'b0;
                cmd_pending <= 1'b0;
            end
            if (uart_err_ack) begin
                uart_err_pending <= 1'b0;
            end

            if (uart_rx_error) begin
                if (!uart_err_active) begin
                    uart_err_active <= 1'b1;
                    uart_err_pending <= 1'b1;
                    uart_rx_error_clr <= 1'b1;
                    line_len <= 6'd0;
                    line_overflow <= 1'b0;
                    rx_dec_accum <= 32'd0;
                    rx_dec_count <= 6'd0;
                    rx_dec_ok <= 1'b1;
                end
            end else begin
                uart_err_active <= 1'b0;
            end

            if (uart_rx_valid && uart_rx_ready) begin
                if (uart_rx_data == 8'h0D || uart_rx_data == 8'h0A) begin
                    if (line_overflow || line_len != 6'd0) begin
                        if (!line_overflow && parsed_valid &&
                            parsed_opcode == OP_X) begin
                            pending_x <= 1'b1;
                        end else if (control_idle) begin
                            cmd_pending <= 1'b1;
                            if (!line_overflow && parsed_valid) begin
                                cmd_opcode <= parsed_opcode;
                                cmd_addr <= parsed_addr;
                                cmd_data <= parsed_data;
                                cmd_arg <= parsed_arg;
                            end else begin
                                cmd_opcode <= OP_ERR;
                                cmd_addr <= 32'd0;
                                cmd_data <= 32'd0;
                                cmd_arg <= 32'd0;
                            end
                        end
                    end
                    line_len <= 6'd0;
                    line_overflow <= 1'b0;
                    rx_dec_accum <= 32'd0;
                    rx_dec_count <= 6'd0;
                    rx_dec_ok <= 1'b1;
                end else if (line_len < 6'(MAX_CMD_LEN)) begin
                    cmd_buf[int'(line_len)] <= uart_rx_data;
                    line_len <= line_len + 1'b1;
                    if (line_len == 6'd0) begin
                        rx_dec_accum <= 32'd0;
                        rx_dec_count <= 6'd0;
                        rx_dec_ok <= 1'b1;
                    end else if (line_len >= 6'd2) begin
                        if (uart_rx_data >= "0" && uart_rx_data <= "9") begin
                            rx_dec_accum <=
                                (rx_dec_accum << 3) + (rx_dec_accum << 1) +
                                {24'd0, uart_rx_data - 8'h30};
                            rx_dec_count <= rx_dec_count + 1'b1;
                        end else begin
                            rx_dec_ok <= 1'b0;
                        end
                    end
                end else begin
                    line_overflow <= 1'b1;
                end
            end

            if (soft_reset_trigger) begin
                line_len <= 6'd0;
                line_overflow <= 1'b0;
                rx_dec_accum <= 32'd0;
                rx_dec_count <= 6'd0;
                rx_dec_ok <= 1'b1;
            end
        end
    end

    typedef enum logic [5:0] {
        C_BOOT_PROBE,
        C_INIT_WAIT,
        C_BOOT_AFTER_INIT_PASS,
        C_BOOT_SMOKE_SKIP,
        C_BOOT_READY_REPORT,
        C_IDLE,
        C_S_CMD_START,
        C_OP_ISSUE,
        C_OP_WAIT,
        C_RPT_SEND,
        C_RPT_WAIT_BUSY,
        C_RPT_WAIT_DONE,
        C_SMOKE_DISPATCH,
        C_SMOKE_WRITE_DONE,
        C_SMOKE_READ_DONE,
        C_SMOKE_FINISH,
        C_ROW_CMD_START,
        C_ROW_DISPATCH,
        C_ROW_WRITE_DONE,
        C_ROW_READ_DONE,
        C_ROW_FINISH,
        C_F_WRITE_DISPATCH,
        C_F_WRITE_DONE,
        C_F_WAIT,
        C_F_READ_DISPATCH,
        C_F_READ_DONE,
        C_F_FINISH,
        C_W_WRITE_DONE,
        C_W_READ_DONE,
        C_D_READ_DONE,
        C_X_WAIT_IDLE,
        C_X_TRIGGER,
        C_X_TRIGGER_WAIT,
        C_PHASE_WAIT,
        C_SWEEP_AFTER_SMOKE
    } cstate_t;

    cstate_t cstate;
    cstate_t report_return_state;
    cstate_t op_return_state;

    logic init_status;
    logic [1:0] smoke_status;
    logic [31:0] lastfail_id;
    logic [31:0] phase_counter;
    logic [17:0] init_timer;

    localparam logic [1:0] SMOKE_CTX_BOOT  = 2'd0;
    localparam logic [1:0] SMOKE_CTX_CMD   = 2'd1;
    localparam logic [1:0] SMOKE_CTX_SWEEP = 2'd2;

    logic [1:0] smoke_context;
    logic [2:0] smoke_phase;
    logic [5:0] smoke_idx;
    logic smoke_failed;
    logic [31:0] smoke_fail_id;
    logic [31:0] smoke_fail_addr;
    logic [31:0] smoke_fail_got;
    logic [31:0] smoke_fail_exp;

    logic [1:0] row_bank;
    logic [12:0] row_idx;
    logic row_failed;
    logic [31:0] row_fail_id;
    logic [31:0] row_fail_addr;
    logic [31:0] row_fail_got;
    logic [31:0] row_fail_exp;

    logic [1:0] f_index;
    logic [19:0] f_wait_counter;
    logic f_failed;
    logic [31:0] f_fail_id;
    logic [31:0] f_fail_addr;
    logic [31:0] f_fail_got;
    logic [31:0] f_fail_exp;

    logic [31:0] active_addr;
    logic [31:0] active_data;
    logic last_op_timeout;
    logic [31:0] last_op_rdata;

    logic [31:0] sweep_remaining;
    logic [31:0] sweep_pass_count;
    logic [31:0] sweep_step_value;
    logic phase_step_req;
    logic phase_step_dir;
    logic phase_step_done;
    logic phase_sweep_flag;

    localparam int unsigned PHASE_SETTLE_CYCLES = 32;
    typedef enum logic [1:0] {
        PHS_IDLE,
        PHS_SETUP,
        PHS_PULSE,
        PHS_SETTLE
    } phs_t;

    phs_t phs_state;
    logic [4:0] phs_wait;

    always_ff @(posedge clk) begin
        if (probe_rst) begin
            phs_state <= PHS_IDLE;
            phs_wait <= 5'd0;
            pll_phasedir <= 1'b0;
            pll_phasestep <= 1'b0;
            pll_phaseloadreg <= 1'b0;
            phase_step_done <= 1'b0;
        end else begin
            phase_step_done <= 1'b0;
            case (phs_state)
                PHS_IDLE: begin
                    pll_phasestep <= 1'b0;
                    pll_phaseloadreg <= 1'b0;
                    if (phase_step_req) begin
                        pll_phasedir <= phase_step_dir;
                        phs_wait <= 5'd2;
                        phs_state <= PHS_SETUP;
                    end
                end
                PHS_SETUP: begin
                    if (phs_wait == 5'd0) begin
                        pll_phasestep <= 1'b1;
                        phs_wait <= 5'd1;
                        phs_state <= PHS_PULSE;
                    end else begin
                        phs_wait <= phs_wait - 1'b1;
                    end
                end
                PHS_PULSE: begin
                    pll_phasestep <= 1'b0;
                    phs_wait <= 5'(PHASE_SETTLE_CYCLES);
                    phs_state <= PHS_SETTLE;
                end
                PHS_SETTLE: begin
                    if (phs_wait == 5'd0) begin
                        phase_step_done <= 1'b1;
                        phs_state <= PHS_IDLE;
                    end else begin
                        phs_wait <= phs_wait - 1'b1;
                    end
                end
                default: phs_state <= PHS_IDLE;
            endcase
        end
    end

    function automatic logic [23:0] boundary_addr(input logic [3:0] idx);
        begin
            case (idx)
                4'd0: boundary_addr = 24'h000000;
                4'd1: boundary_addr = 24'h0000FF;
                4'd2: boundary_addr = 24'h000100;
                4'd3: boundary_addr = 24'h00FFFF;
                4'd4: boundary_addr = 24'h010000;
                4'd5: boundary_addr = 24'h1FFFFF;
                4'd6: boundary_addr = 24'h200000;
                4'd7: boundary_addr = 24'h400000;
                4'd8: boundary_addr = 24'h600000;
                default: boundary_addr = 24'h7FFFFF;
            endcase
        end
    endfunction

    function automatic logic [23:0] smoke_addr(
        input logic [2:0] phase,
        input logic [5:0] idx
    );
        begin
            if (phase < 3'd4) begin
                smoke_addr = boundary_addr(idx[3:0]);
            end else begin
                smoke_addr = 24'h000020;
            end
        end
    endfunction

    function automatic logic [31:0] smoke_expect(
        input logic [2:0] phase,
        input logic [5:0] idx
    );
        logic [23:0] addr;
        logic [31:0] pattern;
        begin
            addr = smoke_addr(phase, idx);
            if (phase == 3'd4) begin
                smoke_expect = 32'd1 << idx;
            end else if (phase == 3'd5) begin
                smoke_expect = ~(32'd1 << idx);
            end else begin
                pattern = (phase >= 3'd2) ? PATTERN_B : PATTERN_A;
                smoke_expect = {8'd0, addr} ^ pattern;
            end
        end
    endfunction

    function automatic logic [31:0] smoke_id(
        input logic [2:0] phase,
        input logic [5:0] idx
    );
        begin
            case (phase)
                3'd0: smoke_id = 32'd1 + 32'(idx);
                3'd1: smoke_id = 32'd11 + 32'(idx);
                3'd2: smoke_id = 32'd21 + 32'(idx);
                3'd3: smoke_id = 32'd31 + 32'(idx);
                3'd4: smoke_id = 32'd41 + 32'(idx);
                default: smoke_id = 32'd73 + 32'(idx);
            endcase
        end
    endfunction

    function automatic logic [5:0] smoke_last_idx(input logic [2:0] phase);
        begin
            if (phase <= 3'd3) begin
                smoke_last_idx = 6'd9;
            end else begin
                smoke_last_idx = 6'd31;
            end
        end
    endfunction

    function automatic logic [23:0] row_addr(
        input logic [1:0] bank,
        input logic [12:0] row
    );
        logic [7:0] col;
        begin
            col = row[0] ? 8'hFF : 8'h00;
            row_addr = {1'b0, bank, row, col};
        end
    endfunction

    function automatic logic [31:0] row_expect(
        input logic [1:0] bank,
        input logic [12:0] row
    );
        begin
            row_expect = {8'd0, row_addr(bank, row)} ^ PATTERN_A;
        end
    endfunction

    function automatic logic [31:0] row_id(
        input logic [1:0] bank,
        input logic [12:0] row
    );
        begin
            row_id = 32'd2000 + (32'(bank) << 13) + 32'(row);
        end
    endfunction

    function automatic logic [23:0] f_addr(input logic [1:0] idx);
        begin
            case (idx)
                2'd0: f_addr = 24'h000040;
                2'd1: f_addr = 24'h000400;
                default: f_addr = 24'h200000;
            endcase
        end
    endfunction

    function automatic logic [31:0] f_expect(input logic [1:0] idx);
        begin
            f_expect = {8'd0, f_addr(idx)} ^ PATTERN_A;
        end
    endfunction

    function automatic logic [31:0] f_id(input logic [1:0] idx);
        begin
            f_id = 32'd3000 + 32'(idx);
        end
    endfunction

    assign control_idle = (cstate == C_IDLE);

    always_ff @(posedge clk) begin
        if (probe_rst) begin
            cstate <= C_BOOT_PROBE;
            report_return_state <= C_IDLE;
            op_return_state <= C_IDLE;
            r_start <= 1'b0;
            r_kind <= 5'd0;
            r_arg0 <= 32'd0;
            r_arg1 <= 32'd0;
            r_arg2 <= 32'd0;
            r_arg3 <= 32'd0;
            op_start <= 1'b0;
            op_is_write <= 1'b0;
            op_addr <= 24'd0;
            op_wdata <= 32'd0;
            cmd_ack <= 1'b0;
            x_ack <= 1'b0;
            uart_err_ack <= 1'b0;
            soft_reset_trigger <= 1'b0;
            init_status <= 1'b0;
            smoke_status <= 2'd0;
            lastfail_id <= 32'd0;
            if (probe_reset_clean) begin
                phase_counter <= 32'd0;
            end
            init_timer <= 18'd0;
            smoke_context <= SMOKE_CTX_BOOT;
            smoke_phase <= 3'd0;
            smoke_idx <= 6'd0;
            smoke_failed <= 1'b0;
            smoke_fail_id <= 32'd0;
            smoke_fail_addr <= 32'd0;
            smoke_fail_got <= 32'd0;
            smoke_fail_exp <= 32'd0;
            row_bank <= 2'd0;
            row_idx <= 13'd0;
            row_failed <= 1'b0;
            row_fail_id <= 32'd0;
            row_fail_addr <= 32'd0;
            row_fail_got <= 32'd0;
            row_fail_exp <= 32'd0;
            f_index <= 2'd0;
            f_wait_counter <= 20'd0;
            f_failed <= 1'b0;
            f_fail_id <= 32'd0;
            f_fail_addr <= 32'd0;
            f_fail_got <= 32'd0;
            f_fail_exp <= 32'd0;
            active_addr <= 32'd0;
            active_data <= 32'd0;
            last_op_timeout <= 1'b0;
            last_op_rdata <= 32'd0;
            sweep_remaining <= 32'd0;
            sweep_pass_count <= 32'd0;
            sweep_step_value <= 32'd0;
            phase_step_req <= 1'b0;
            phase_step_dir <= 1'b0;
            phase_sweep_flag <= 1'b0;
        end else begin
            r_start <= 1'b0;
            op_start <= 1'b0;
            phase_step_req <= 1'b0;
            cmd_ack <= 1'b0;
            x_ack <= 1'b0;
            uart_err_ack <= 1'b0;
            soft_reset_trigger <= 1'b0;

            if (pending_x && cstate != C_X_WAIT_IDLE &&
                cstate != C_X_TRIGGER && cstate != C_X_TRIGGER_WAIT &&
                cstate != C_PHASE_WAIT) begin
                x_ack <= 1'b1;
                cstate <= C_X_WAIT_IDLE;
            end else begin
                case (cstate)
                    C_BOOT_PROBE: begin
                        init_timer <= 18'd0;
                        r_kind <= 5'(K_PROBE);
                        report_return_state <= C_INIT_WAIT;
                        cstate <= C_RPT_SEND;
                    end

                    C_INIT_WAIT: begin
                        if (word_busy == 1'b0) begin
                            init_status <= 1'b1;
                            r_kind <= 5'(K_INIT_PASS);
                            report_return_state <= C_BOOT_AFTER_INIT_PASS;
                            cstate <= C_RPT_SEND;
                        end else if (init_timer == (INIT_TIMEOUT_CYCLES - 1'b1)) begin
                            init_status <= 1'b0;
                            r_kind <= 5'(K_INIT_FAIL);
                            r_arg0 <= 32'(init_timer) + 32'd1;
                            report_return_state <= C_BOOT_SMOKE_SKIP;
                            cstate <= C_RPT_SEND;
                        end else begin
                            init_timer <= init_timer + 1'b1;
                        end
                    end

                    C_BOOT_AFTER_INIT_PASS: begin
                        smoke_context <= SMOKE_CTX_BOOT;
                        smoke_phase <= 3'd0;
                        smoke_idx <= 6'd0;
                        smoke_failed <= 1'b0;
                        cstate <= C_SMOKE_DISPATCH;
                    end

                    C_BOOT_SMOKE_SKIP: begin
                        r_kind <= 5'(K_SMOKE_SKIP);
                        report_return_state <= C_BOOT_READY_REPORT;
                        cstate <= C_RPT_SEND;
                    end

                    C_BOOT_READY_REPORT: begin
                        r_kind <= 5'(K_READY);
                        report_return_state <= C_IDLE;
                        cstate <= C_RPT_SEND;
                    end

                    C_IDLE: begin
                        if (uart_err_pending) begin
                            uart_err_ack <= 1'b1;
                            r_kind <= 5'(K_ERR_UART);
                            report_return_state <= C_IDLE;
                            cstate <= C_RPT_SEND;
                        end else if (cmd_pending) begin
                            cmd_ack <= 1'b1;
                            active_addr <= cmd_addr;
                            active_data <= cmd_data;
                            case (cmd_opcode)
                                OP_STATUS: begin
                                    r_kind <= 5'(K_STATUS);
                                    r_arg0 <= {31'd0, init_status};
                                    r_arg1 <= {30'd0, smoke_status};
                                    r_arg2 <= lastfail_id;
                                    r_arg3 <= phase_counter;
                                    report_return_state <= C_IDLE;
                                    cstate <= C_RPT_SEND;
                                end
                                OP_S: begin
                                    r_kind <= 5'(K_TEST_S_START);
                                    report_return_state <= C_S_CMD_START;
                                    cstate <= C_RPT_SEND;
                                end
                                OP_R: begin
                                    r_kind <= 5'(K_TEST_R_START);
                                    report_return_state <= C_ROW_CMD_START;
                                    cstate <= C_RPT_SEND;
                                end
                                OP_F: begin
                                    f_index <= 2'd0;
                                    f_failed <= 1'b0;
                                    cstate <= C_F_WRITE_DISPATCH;
                                end
                                OP_W: begin
                                    if (cmd_addr[31:23] != 9'd0) begin
                                        r_kind <= 5'(K_W_FAIL);
                                        r_arg0 <= cmd_addr;
                                        r_arg1 <= 32'd0;
                                        r_arg2 <= cmd_data;
                                        report_return_state <= C_IDLE;
                                        cstate <= C_RPT_SEND;
                                    end else begin
                                        active_addr <= cmd_addr;
                                        active_data <= cmd_data;
                                        op_is_write <= 1'b1;
                                        op_addr <= cmd_addr[23:0];
                                        op_wdata <= cmd_data;
                                        op_return_state <= C_W_WRITE_DONE;
                                        cstate <= C_OP_ISSUE;
                                    end
                                end
                                OP_D: begin
                                    if (cmd_addr[31:23] != 9'd0) begin
                                        r_kind <= 5'(K_D_ERR_RANGE);
                                        report_return_state <= C_IDLE;
                                        cstate <= C_RPT_SEND;
                                    end else begin
                                        active_addr <= cmd_addr;
                                        active_data <= 32'd0;
                                        op_is_write <= 1'b0;
                                        op_addr <= cmd_addr[23:0];
                                        op_wdata <= 32'd0;
                                        op_return_state <= C_D_READ_DONE;
                                        cstate <= C_OP_ISSUE;
                                    end
                                end
                                OP_PINC, OP_PDEC: begin
                                    if (PROBE_STAGE == 0) begin
                                        r_kind <= 5'(K_ERR_NOPLL);
                                        report_return_state <= C_IDLE;
                                        cstate <= C_RPT_SEND;
                                    end else begin
                                        phase_sweep_flag <= 1'b0;
                                        phase_step_dir <= (cmd_opcode == OP_PINC);
                                        phase_step_req <= 1'b1;
                                        cstate <= C_PHASE_WAIT;
                                    end
                                end
                                OP_SWEEP: begin
                                    if (PROBE_STAGE == 0) begin
                                        r_kind <= 5'(K_ERR_NOPLL);
                                        report_return_state <= C_IDLE;
                                        cstate <= C_RPT_SEND;
                                    end else if (cmd_arg == 32'd0) begin
                                        r_kind <= 5'(K_SWEEP_DONE);
                                        r_arg0 <= 32'd0;
                                        report_return_state <= C_IDLE;
                                        cstate <= C_RPT_SEND;
                                    end else begin
                                        sweep_remaining <= cmd_arg;
                                        sweep_pass_count <= 32'd0;
                                        phase_sweep_flag <= 1'b1;
                                        phase_step_dir <= 1'b1;
                                        phase_step_req <= 1'b1;
                                        cstate <= C_PHASE_WAIT;
                                    end
                                end
                                default: begin
                                    r_kind <= 5'(K_ERR_CMD);
                                    report_return_state <= C_IDLE;
                                    cstate <= C_RPT_SEND;
                                end
                            endcase
                        end
                    end

                    C_S_CMD_START: begin
                        smoke_context <= SMOKE_CTX_CMD;
                        smoke_phase <= 3'd0;
                        smoke_idx <= 6'd0;
                        smoke_failed <= 1'b0;
                        cstate <= C_SMOKE_DISPATCH;
                    end

                    C_OP_ISSUE: begin
                        if (!op_busy) begin
                            op_start <= 1'b1;
                            cstate <= C_OP_WAIT;
                        end
                    end

                    C_OP_WAIT: begin
                        if (op_done) begin
                            last_op_timeout <= op_timeout;
                            last_op_rdata <= op_rdata;
                            cstate <= op_return_state;
                        end
                    end

                    C_RPT_SEND: begin
                        r_start <= 1'b1;
                        cstate <= C_RPT_WAIT_BUSY;
                    end

                    C_RPT_WAIT_BUSY: begin
                        if (r_busy) begin
                            cstate <= C_RPT_WAIT_DONE;
                        end
                    end

                    C_RPT_WAIT_DONE: begin
                        if (!r_busy) begin
                            cstate <= report_return_state;
                        end
                    end

                    C_SMOKE_DISPATCH: begin
                        if (smoke_phase == 3'd6) begin
                            cstate <= C_SMOKE_FINISH;
                        end else begin
                            op_addr <= smoke_addr(smoke_phase, smoke_idx);
                            if (smoke_phase == 3'd0 || smoke_phase == 3'd2 ||
                                smoke_phase == 3'd4 || smoke_phase == 3'd5) begin
                                op_is_write <= 1'b1;
                                op_wdata <= smoke_expect(smoke_phase, smoke_idx);
                                op_return_state <= C_SMOKE_WRITE_DONE;
                            end else begin
                                op_is_write <= 1'b0;
                                op_wdata <= 32'd0;
                                op_return_state <= C_SMOKE_READ_DONE;
                            end
                            cstate <= C_OP_ISSUE;
                        end
                    end

                    C_SMOKE_WRITE_DONE: begin
                        if (last_op_timeout) begin
                            smoke_failed <= 1'b1;
                            smoke_fail_id <= smoke_id(smoke_phase, smoke_idx);
                            smoke_fail_addr <= {8'd0, smoke_addr(smoke_phase, smoke_idx)};
                            smoke_fail_got <= 32'd0;
                            smoke_fail_exp <= smoke_expect(smoke_phase, smoke_idx);
                            cstate <= C_SMOKE_FINISH;
                        end else if (smoke_idx == smoke_last_idx(smoke_phase)) begin
                            smoke_idx <= 6'd0;
                            smoke_phase <= smoke_phase + 1'b1;
                            cstate <= C_SMOKE_DISPATCH;
                        end else begin
                            smoke_idx <= smoke_idx + 1'b1;
                            cstate <= C_SMOKE_DISPATCH;
                        end
                    end

                    C_SMOKE_READ_DONE: begin
                        if (last_op_timeout ||
                            (last_op_rdata != smoke_expect(smoke_phase, smoke_idx))) begin
                            smoke_failed <= 1'b1;
                            smoke_fail_id <= smoke_id(smoke_phase, smoke_idx);
                            smoke_fail_addr <= {8'd0, smoke_addr(smoke_phase, smoke_idx)};
                            smoke_fail_got <= last_op_rdata;
                            smoke_fail_exp <= smoke_expect(smoke_phase, smoke_idx);
                            cstate <= C_SMOKE_FINISH;
                        end else if (smoke_idx == smoke_last_idx(smoke_phase)) begin
                            smoke_idx <= 6'd0;
                            smoke_phase <= smoke_phase + 1'b1;
                            cstate <= C_SMOKE_DISPATCH;
                        end else begin
                            smoke_idx <= smoke_idx + 1'b1;
                            cstate <= C_SMOKE_DISPATCH;
                        end
                    end

                    C_SMOKE_FINISH: begin
                        if (smoke_context == SMOKE_CTX_BOOT) begin
                            if (smoke_failed) begin
                                smoke_status <= 2'd2;
                                lastfail_id <= smoke_fail_id;
                                r_kind <= 5'(K_SMOKE_FAIL);
                                r_arg0 <= smoke_fail_id;
                                r_arg1 <= smoke_fail_addr;
                                r_arg2 <= smoke_fail_got;
                                r_arg3 <= smoke_fail_exp;
                                report_return_state <= C_BOOT_READY_REPORT;
                            end else begin
                                smoke_status <= 2'd1;
                                lastfail_id <= 32'd0;
                                r_kind <= 5'(K_SMOKE_PASS);
                                report_return_state <= C_BOOT_READY_REPORT;
                            end
                        end else if (smoke_context == SMOKE_CTX_CMD) begin
                            if (smoke_failed) begin
                                smoke_status <= 2'd2;
                                lastfail_id <= smoke_fail_id;
                                r_kind <= 5'(K_TEST_S_FAIL);
                                r_arg0 <= smoke_fail_id;
                                r_arg1 <= smoke_fail_addr;
                                r_arg2 <= smoke_fail_got;
                                r_arg3 <= smoke_fail_exp;
                            end else begin
                                smoke_status <= 2'd1;
                                lastfail_id <= 32'd0;
                                r_kind <= 5'(K_TEST_S_PASS);
                            end
                            report_return_state <= C_IDLE;
                        end else begin
                            if (smoke_failed) begin
                                smoke_status <= 2'd2;
                                lastfail_id <= smoke_fail_id;
                                r_kind <= 5'(K_SWEEP_FAIL);
                            end else begin
                                smoke_status <= 2'd1;
                                sweep_pass_count <= sweep_pass_count + 1'b1;
                                r_kind <= 5'(K_SWEEP_PASS);
                            end
                            r_arg0 <= sweep_step_value;
                            report_return_state <= C_SWEEP_AFTER_SMOKE;
                        end
                        cstate <= C_RPT_SEND;
                    end

                    C_ROW_CMD_START: begin
                        row_bank <= 2'd0;
                        row_idx <= 13'd0;
                        row_failed <= 1'b0;
                        cstate <= C_ROW_DISPATCH;
                    end

                    C_ROW_DISPATCH: begin
                        op_is_write <= 1'b1;
                        op_addr <= row_addr(row_bank, row_idx);
                        op_wdata <= row_expect(row_bank, row_idx);
                        op_return_state <= C_ROW_WRITE_DONE;
                        cstate <= C_OP_ISSUE;
                    end

                    C_ROW_WRITE_DONE: begin
                        if (last_op_timeout) begin
                            row_failed <= 1'b1;
                            row_fail_id <= row_id(row_bank, row_idx);
                            row_fail_addr <= {8'd0, row_addr(row_bank, row_idx)};
                            row_fail_got <= 32'd0;
                            row_fail_exp <= row_expect(row_bank, row_idx);
                            cstate <= C_ROW_FINISH;
                        end else begin
                            op_is_write <= 1'b0;
                            op_addr <= row_addr(row_bank, row_idx);
                            op_wdata <= 32'd0;
                            op_return_state <= C_ROW_READ_DONE;
                            cstate <= C_OP_ISSUE;
                        end
                    end

                    C_ROW_READ_DONE: begin
                        if (last_op_timeout ||
                            (last_op_rdata != row_expect(row_bank, row_idx))) begin
                            row_failed <= 1'b1;
                            row_fail_id <= row_id(row_bank, row_idx);
                            row_fail_addr <= {8'd0, row_addr(row_bank, row_idx)};
                            row_fail_got <= last_op_rdata;
                            row_fail_exp <= row_expect(row_bank, row_idx);
                            cstate <= C_ROW_FINISH;
                        end else if (row_bank == 2'd3 && row_idx == 13'h1FFF) begin
                            cstate <= C_ROW_FINISH;
                        end else if (row_idx == 13'h1FFF) begin
                            row_idx <= 13'd0;
                            row_bank <= row_bank + 1'b1;
                            cstate <= C_ROW_DISPATCH;
                        end else begin
                            row_idx <= row_idx + 1'b1;
                            cstate <= C_ROW_DISPATCH;
                        end
                    end

                    C_ROW_FINISH: begin
                        if (row_failed) begin
                            lastfail_id <= row_fail_id;
                            r_kind <= 5'(K_TEST_R_FAIL);
                            r_arg0 <= row_fail_id;
                            r_arg1 <= row_fail_addr;
                            r_arg2 <= row_fail_got;
                            r_arg3 <= row_fail_exp;
                        end else begin
                            lastfail_id <= 32'd0;
                            r_kind <= 5'(K_TEST_R_PASS);
                        end
                        report_return_state <= C_IDLE;
                        cstate <= C_RPT_SEND;
                    end

                    C_F_WRITE_DISPATCH: begin
                        op_is_write <= 1'b1;
                        op_addr <= f_addr(f_index);
                        op_wdata <= f_expect(f_index);
                        op_return_state <= C_F_WRITE_DONE;
                        cstate <= C_OP_ISSUE;
                    end

                    C_F_WRITE_DONE: begin
                        if (last_op_timeout) begin
                            f_failed <= 1'b1;
                            f_fail_id <= f_id(f_index);
                            f_fail_addr <= {8'd0, f_addr(f_index)};
                            f_fail_got <= 32'd0;
                            f_fail_exp <= f_expect(f_index);
                            cstate <= C_F_FINISH;
                        end else if (f_index == 2'd2) begin
                            f_wait_counter <= REFRESH_PERSIST_CYCLES;
                            cstate <= C_F_WAIT;
                        end else begin
                            f_index <= f_index + 1'b1;
                            cstate <= C_F_WRITE_DISPATCH;
                        end
                    end

                    C_F_WAIT: begin
                        if (f_wait_counter == 20'd0) begin
                            f_index <= 2'd0;
                            cstate <= C_F_READ_DISPATCH;
                        end else begin
                            f_wait_counter <= f_wait_counter - 1'b1;
                        end
                    end

                    C_F_READ_DISPATCH: begin
                        op_is_write <= 1'b0;
                        op_addr <= f_addr(f_index);
                        op_wdata <= 32'd0;
                        op_return_state <= C_F_READ_DONE;
                        cstate <= C_OP_ISSUE;
                    end

                    C_F_READ_DONE: begin
                        if (last_op_timeout ||
                            (last_op_rdata != f_expect(f_index))) begin
                            f_failed <= 1'b1;
                            f_fail_id <= f_id(f_index);
                            f_fail_addr <= {8'd0, f_addr(f_index)};
                            f_fail_got <= last_op_rdata;
                            f_fail_exp <= f_expect(f_index);
                            cstate <= C_F_FINISH;
                        end else if (f_index == 2'd2) begin
                            cstate <= C_F_FINISH;
                        end else begin
                            f_index <= f_index + 1'b1;
                            cstate <= C_F_READ_DISPATCH;
                        end
                    end

                    C_F_FINISH: begin
                        if (f_failed) begin
                            lastfail_id <= f_fail_id;
                            r_kind <= 5'(K_TEST_F_FAIL);
                            r_arg0 <= f_fail_id;
                            r_arg1 <= f_fail_addr;
                            r_arg2 <= f_fail_got;
                            r_arg3 <= f_fail_exp;
                        end else begin
                            lastfail_id <= 32'd0;
                            r_kind <= 5'(K_TEST_F_PASS);
                        end
                        report_return_state <= C_IDLE;
                        cstate <= C_RPT_SEND;
                    end

                    C_W_WRITE_DONE: begin
                        if (last_op_timeout) begin
                            r_kind <= 5'(K_W_TIMEOUT);
                            r_arg0 <= active_addr;
                            report_return_state <= C_IDLE;
                            cstate <= C_RPT_SEND;
                        end else begin
                            op_is_write <= 1'b0;
                            op_addr <= active_addr[23:0];
                            op_wdata <= 32'd0;
                            op_return_state <= C_W_READ_DONE;
                            cstate <= C_OP_ISSUE;
                        end
                    end

                    C_W_READ_DONE: begin
                        if (last_op_timeout) begin
                            r_kind <= 5'(K_W_TIMEOUT);
                            r_arg0 <= active_addr;
                        end else if (last_op_rdata != active_data) begin
                            r_kind <= 5'(K_W_FAIL);
                            r_arg0 <= active_addr;
                            r_arg1 <= last_op_rdata;
                            r_arg2 <= active_data;
                        end else begin
                            r_kind <= 5'(K_W_OK);
                            r_arg0 <= active_addr;
                            r_arg1 <= active_data;
                        end
                        report_return_state <= C_IDLE;
                        cstate <= C_RPT_SEND;
                    end

                    C_D_READ_DONE: begin
                        if (last_op_timeout) begin
                            r_kind <= 5'(K_D_TIMEOUT);
                            r_arg0 <= active_addr;
                        end else begin
                            r_kind <= 5'(K_D_OK);
                            r_arg0 <= active_addr;
                            r_arg1 <= last_op_rdata;
                        end
                        report_return_state <= C_IDLE;
                        cstate <= C_RPT_SEND;
                    end

                    C_PHASE_WAIT: begin
                        if (phase_step_done) begin
                            if (phase_step_dir) begin
                                phase_counter <= phase_counter + 1'b1;
                            end else begin
                                phase_counter <= phase_counter - 1'b1;
                            end
                            if (phase_sweep_flag) begin
                                sweep_step_value <=
                                    phase_step_dir ?
                                        (phase_counter + 1'b1) :
                                        (phase_counter - 1'b1);
                                smoke_context <= SMOKE_CTX_SWEEP;
                                smoke_phase <= 3'd0;
                                smoke_idx <= 6'd0;
                                smoke_failed <= 1'b0;
                                cstate <= C_SMOKE_DISPATCH;
                            end else begin
                                r_kind <= 5'(K_PHASE);
                                r_arg0 <=
                                    phase_step_dir ?
                                        (phase_counter + 1'b1) :
                                        (phase_counter - 1'b1);
                                report_return_state <= C_IDLE;
                                cstate <= C_RPT_SEND;
                            end
                        end
                    end

                    C_SWEEP_AFTER_SMOKE: begin
                        if (sweep_remaining == 32'd1) begin
                            phase_sweep_flag <= 1'b0;
                            r_kind <= 5'(K_SWEEP_DONE);
                            r_arg0 <= sweep_pass_count;
                            report_return_state <= C_IDLE;
                            cstate <= C_RPT_SEND;
                        end else begin
                            sweep_remaining <= sweep_remaining - 1'b1;
                            phase_sweep_flag <= 1'b1;
                            phase_step_dir <= 1'b1;
                            phase_step_req <= 1'b1;
                            cstate <= C_PHASE_WAIT;
                        end
                    end

                    C_X_WAIT_IDLE: begin
                        if (!r_busy) begin
                            r_kind <= 5'(K_RESET);
                            report_return_state <= C_X_TRIGGER;
                            cstate <= C_RPT_SEND;
                        end
                    end

                    C_X_TRIGGER: begin
                        soft_reset_trigger <= 1'b1;
                        cstate <= C_X_TRIGGER_WAIT;
                    end

                    C_X_TRIGGER_WAIT: begin
                    end

                    default: cstate <= C_BOOT_PROBE;
                endcase
            end
        end
    end

endmodule

`default_nettype wire
