`default_nettype none
// Dual-Clock Ping-Pong Video Line Buffer
//
// Standalone reusable line-buffer primitive intended for scanout/renderer
// hand-off. Two independent line buffers (slots 0 and 1) each hold LINE_WIDTH
// 24-bit RGB pixels. Storage is implemented with two dual-clock simple
// dual-port RAMs (sync_dpram), so the write (renderer) and read (scanout)
// clock domains may be tied to the same clock or run asynchronously at any
// frequency ratio.
//
// Ownership model (per slot):
//   - Ownership is represented by a commit/release toggle pair per slot.
//     Initially commit_toggle=0 and release_toggle=0, so the write domain owns
//     both slots (empty/free) and the read domain owns neither.
//   - Writer commits a completed line by pulsing wr_line_commit for wr_slot.
//     This toggles commit_toggle[wr_slot] and transfers ownership to the read
//     domain. The toggle is synchronized into rclk with ff_sync.
//   - Reader sees rd_slot_ready[slot] only after the synchronized commit
//     toggle differs from the pair's release toggle. This guarantees pixel
//     storage has been stable for multiple rclk cycles before consumption.
//   - Reader releases a consumed line with rd_line_release for rd_slot. This
//     toggles release_toggle[rd_slot], immediately clearing rd_slot_ready and
//     (after synchronization into wclk) restoring wr_slot_writable.
//   - Reset clears both toggles in both domains, so neither slot is ready to
//     read after reset even though pixel RAM contents are intentionally not
//     reset (walking the valid/ownership flags is sufficient to qualify data).
//
// Request handshake:
//   - The scanout domain may request a specific slot and source line_y to be
//     prepared next via the rd_req_valid/rd_req_ready/rd_req_slot/
//     rd_req_line_y source interface. The request is transferred to the write
//     domain through cdc_handshake (WIDTH=1+LINE_Y_WIDTH) and appears as
//     wr_req_valid/wr_req_ready/wr_req_slot/wr_req_line_y. The request payload
//     is held stable while wr_req_valid is asserted until the renderer
//     accepts it.
//
// Read pipeline:
//   - sync_dpram has a fixed two-rclk read latency. rd_pixel_valid and
//     rd_pixel_rgb are aligned to that latency. Illegal read attempts (slot
//     not ready, or address out of range) are suppressed (rd_pixel_valid stays
//     low) and latch rd_underrun.
//
// Error/status signals:
//   - wr_overflow is sticky-until-reset: set when a pixel write or line commit
//     targets a slot not owned by the writer, or when a pixel address is out
//     of range. Illegal writes are ignored and never modify owned-by-reader
//     storage.
//   - rd_underrun is sticky-until-reset: set when a pixel read or line release
//     targets a slot that is not ready, or when a pixel address is out of
//     range. Illegal reads are suppressed and illegal releases are ignored.
//   - wr_slot_writable[1:0] is the write-domain ownership view.
//   - rd_slot_ready[1:0] is the read-domain ownership/valid view.
//
// Timing/interface notes:
//   - All control and ownership flags are registered. The combinational
//     status outputs wr_slot_writable / rd_slot_ready are shallow equality
//     checks between local and synchronized toggle registers, and the
//     ready/valid handshake outputs follow the existing cdc_handshake contract
//     (combinational within the owning domain where required by the handshake).
//   - wr_rst and rd_rst are synchronous active-high resets for the write and
//     read clock domains respectively. Each domain uses its own synchronized
//     reset so reset assertion/deassertion is never asynchronous to its local
//     clock. Both resets must be asserted together to clear slot ownership.
//     Internal submodules use active-high synchronous reset.
//   - Pixel data registers/pipelines are not reset; valid/ownership flags
//     guarantee unowned or stale payloads are never consumed.

module video_line_buffer #(
    parameter int unsigned LINE_WIDTH = 256,
    parameter int unsigned LINE_Y_WIDTH = 8,
    parameter int unsigned SYNC_STAGES = 2
) (
    input wire logic wclk,
    input wire logic rclk,
    input wire logic wr_rst,
    input wire logic rd_rst,

    // Renderer (write) domain
    input wire logic wr_valid,
    input wire logic wr_slot,
    input wire logic [((LINE_WIDTH <= 1) ? 1 : $clog2(LINE_WIDTH))-1:0] wr_x,
    input wire logic [23:0] wr_rgb,
    input wire logic wr_line_commit,
    output logic [1:0] wr_slot_writable,
    output logic wr_overflow,

    // Write-domain request interface (from scanout domain)
    output logic wr_req_valid,
    input wire logic wr_req_ready,
    output logic wr_req_slot,
    output logic [LINE_Y_WIDTH-1:0] wr_req_line_y,

    // Scanout (read) domain
    input wire logic rd_en,
    input wire logic rd_slot,
    input wire logic [((LINE_WIDTH <= 1) ? 1 : $clog2(LINE_WIDTH))-1:0] rd_x,
    output logic rd_pixel_valid,
    output logic [23:0] rd_pixel_rgb,
    input wire logic rd_line_release,
    output logic [1:0] rd_slot_ready,
    output logic rd_underrun,

    // Read-domain request interface (to renderer domain)
    input wire logic rd_req_valid,
    output logic rd_req_ready,
    input wire logic rd_req_slot,
    input wire logic [LINE_Y_WIDTH-1:0] rd_req_line_y
);

    localparam int unsigned X_WIDTH = (LINE_WIDTH <= 1) ? 1 : $clog2(LINE_WIDTH);
    localparam int unsigned ADDR_WIDTH = (LINE_WIDTH <= 1) ? 1 : $clog2(LINE_WIDTH);
    // One extra bit so the limit is representable even when LINE_WIDTH is a
    // power of two (e.g. X_WIDTH=8, LINE_WIDTH=256 -> 9'd256).
    localparam int unsigned LIMIT_WIDTH = X_WIDTH + 1;
    localparam logic [X_WIDTH:0] LINE_WIDTH_LIMIT = LIMIT_WIDTH'(LINE_WIDTH);

`ifndef SYNTHESIS
    initial begin
        if (LINE_WIDTH < 1) begin
            $fatal(1, "video_line_buffer: LINE_WIDTH must be >= 1, got %0d", LINE_WIDTH);
        end
        if (LINE_Y_WIDTH < 1) begin
            $fatal(1, "video_line_buffer: LINE_Y_WIDTH must be >= 1, got %0d", LINE_Y_WIDTH);
        end
        if (SYNC_STAGES < 2) begin
            $fatal(1, "video_line_buffer: SYNC_STAGES must be >= 2, got %0d", SYNC_STAGES);
        end
    end
`endif

    // Per-slot ownership toggles. commit_toggle lives in wclk, release_toggle
    // lives in rclk. Equality in the write domain means writer owns the slot;
    // inequality in the read domain means a committed line is ready.
    logic [1:0] commit_toggle;
    logic [1:0] release_toggle;
    logic [1:0] commit_toggle_sync_rd;
    logic [1:0] release_toggle_sync_wr;

    logic wr_overflow_reg;
    logic rd_underrun_reg;

    // Read pipeline valid/slot tracking aligned to the two-cycle sync_dpram
    // read latency. Slot selection is payload and is not reset; valid qualifies
    // it.
    logic [1:0] rd_valid_pipe;
    logic [1:0] rd_slot_pipe;

    logic [23:0] ram0_rdata;
    logic [23:0] ram1_rdata;

    logic wr_slot_ok;
    logic wr_addr_in_range;
    logic wr_do_write;
    logic wr_commit_ok;

    logic rd_slot_ok;
    logic rd_addr_in_range;
    logic rd_issue;

    logic [ADDR_WIDTH-1:0] wr_addr;
    logic [ADDR_WIDTH-1:0] rd_addr;

    logic [LINE_Y_WIDTH:0] req_data_src;
    logic [LINE_Y_WIDTH:0] req_data_dst;

    assign wr_slot_writable[0] = (commit_toggle[0] == release_toggle_sync_wr[0]);
    assign wr_slot_writable[1] = (commit_toggle[1] == release_toggle_sync_wr[1]);
    assign rd_slot_ready[0] = (commit_toggle_sync_rd[0] != release_toggle[0]);
    assign rd_slot_ready[1] = (commit_toggle_sync_rd[1] != release_toggle[1]);

    assign wr_overflow = wr_overflow_reg;
    assign rd_underrun = rd_underrun_reg;

    // Explicit two-slot selects avoid dynamic bit indexing on timed paths.
    assign wr_slot_ok = wr_slot ? wr_slot_writable[1] : wr_slot_writable[0];
    assign wr_addr_in_range = ({1'b0, wr_x} < LINE_WIDTH_LIMIT);
    assign wr_do_write = wr_valid && wr_slot_ok && wr_addr_in_range;
    assign wr_commit_ok = wr_line_commit && wr_slot_ok;
    assign wr_addr = ADDR_WIDTH'(wr_x);

    assign rd_slot_ok = rd_slot ? rd_slot_ready[1] : rd_slot_ready[0];
    assign rd_addr_in_range = ({1'b0, rd_x} < LINE_WIDTH_LIMIT);
    assign rd_issue = rd_en && rd_slot_ok && rd_addr_in_range;
    assign rd_addr = ADDR_WIDTH'(rd_x);

    assign rd_pixel_valid = rd_valid_pipe[1];
    assign rd_pixel_rgb = rd_slot_pipe[1] ? ram1_rdata : ram0_rdata;

    // Synchronize ownership toggles across clock domains.
    ff_sync #(
        .STAGES(SYNC_STAGES),
        .WIDTH(2)
    ) u_commit_sync (
        .clk(rclk),
        .rst(rd_rst),
        .din(commit_toggle),
        .dout(commit_toggle_sync_rd)
    );

    ff_sync #(
        .STAGES(SYNC_STAGES),
        .WIDTH(2)
    ) u_release_sync (
        .clk(wclk),
        .rst(wr_rst),
        .din(release_toggle),
        .dout(release_toggle_sync_wr)
    );

    // Scanout-to-renderer line request transfer {line_y, slot}.
    assign req_data_src = {rd_req_line_y, rd_req_slot};
    assign {wr_req_line_y, wr_req_slot} = req_data_dst;

    cdc_handshake #(
        .WIDTH(LINE_Y_WIDTH + 1),
        .SYNC_STAGES(SYNC_STAGES)
    ) u_req_handshake (
        .src_clk(rclk),
        .dst_clk(wclk),
        .src_rst(rd_rst),
        .dst_rst(wr_rst),
        .src_valid(rd_req_valid),
        .src_ready(rd_req_ready),
        .src_data(req_data_src),
        .dst_valid(wr_req_valid),
        .dst_ready(wr_req_ready),
        .dst_data(req_data_dst)
    );

    // Two line-buffer slots, each a 24-bit x LINE_WIDTH dual-clock RAM.
    // Slot ownership guarantees a slot is never written while the reader
    // consumes data from that same slot; the unselected RAM's read output on
    // a write cycle is discarded by rd_slot_pipe, so same-address collisions
    // are don't-care.
    sync_dpram #(
        .DATA_WIDTH(24),
        .ADDR_WIDTH(ADDR_WIDTH),
        .NO_RW_CHECK(1'b1)
    ) u_slot0_ram (
        .wclk(wclk),
        .rclk(rclk),
        .wrst(wr_rst),
        .we(wr_do_write && (wr_slot == 1'b0)),
        .waddr(wr_addr),
        .wdata(wr_rgb),
        .raddr(rd_addr),
        .rdata(ram0_rdata)
    );

    sync_dpram #(
        .DATA_WIDTH(24),
        .ADDR_WIDTH(ADDR_WIDTH),
        .NO_RW_CHECK(1'b1)
    ) u_slot1_ram (
        .wclk(wclk),
        .rclk(rclk),
        .wrst(wr_rst),
        .we(wr_do_write && (wr_slot == 1'b1)),
        .waddr(wr_addr),
        .wdata(wr_rgb),
        .raddr(rd_addr),
        .rdata(ram1_rdata)
    );

    always_ff @(posedge wclk) begin
        if (wr_rst) begin
            commit_toggle <= 2'b00;
            wr_overflow_reg <= 1'b0;
        end else begin
            if (wr_valid && !wr_slot_ok) begin
                wr_overflow_reg <= 1'b1;
            end
            if (wr_valid && !wr_addr_in_range) begin
                wr_overflow_reg <= 1'b1;
            end
            if (wr_line_commit && !wr_slot_ok) begin
                wr_overflow_reg <= 1'b1;
            end
            if (wr_commit_ok) begin
                // Explicit slot conditionals avoid dynamic indexing on the toggle path.
                if (wr_slot) begin
                    commit_toggle[1] <= ~commit_toggle[1];
                end else begin
                    commit_toggle[0] <= ~commit_toggle[0];
                end
            end
        end
    end

    always_ff @(posedge rclk) begin
        if (rd_rst) begin
            release_toggle <= 2'b00;
            rd_underrun_reg <= 1'b0;
            rd_valid_pipe <= 2'b00;
        end else begin
            if (rd_en && !(rd_slot_ok && rd_addr_in_range)) begin
                rd_underrun_reg <= 1'b1;
            end
            if (rd_line_release && !rd_slot_ok) begin
                rd_underrun_reg <= 1'b1;
            end
            if (rd_line_release && rd_slot_ok) begin
                if (rd_slot) begin
                    release_toggle[1] <= ~release_toggle[1];
                end else begin
                    release_toggle[0] <= ~release_toggle[0];
                end
            end
            rd_valid_pipe <= {rd_valid_pipe[0], rd_issue};
            // Slot selection is payload qualified by rd_valid_pipe; not reset.
            rd_slot_pipe <= {rd_slot_pipe[0], rd_slot};
        end
    end

endmodule
`default_nettype wire
