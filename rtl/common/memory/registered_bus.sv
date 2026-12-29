`default_nettype none
module registered_bus #(
    parameter int unsigned NUM_MASTERS = 1,
    parameter int unsigned NUM_SLAVES = 2
) (
    input wire logic                                 clk,
    input wire logic                                 rst,

    // Master A channels (input)
    input wire logic [NUM_MASTERS*32-1:0]            master_mem_a_addr,
    input wire logic [NUM_MASTERS*32-1:0]            master_mem_a_wdata,
    input wire logic [NUM_MASTERS-1:0]               master_mem_a_we,
    input wire logic [NUM_MASTERS*2-1:0]             master_mem_a_size,
    input wire logic [NUM_MASTERS-1:0]               master_mem_a_valid,
    output logic [NUM_MASTERS-1:0]                   master_mem_a_ready,

    // Master D channels (output/input)
    output logic [NUM_MASTERS*32-1:0]                master_mem_d_rdata,
    output logic [NUM_MASTERS-1:0]                   master_mem_d_valid,
    input wire logic [NUM_MASTERS-1:0]               master_mem_d_ready,

    // Slave address map.
    // Decode matches top nibble (addr[31:28]) against slave_base_addr[i][31:28].
    // slave_addr_size is used as an enable: zero disables a slave entry.
    input wire logic [NUM_SLAVES*32-1:0]             slave_base_addr,
    input wire logic [NUM_SLAVES*32-1:0]             slave_addr_size,

    // Slave A channels (output/input)
    output logic [NUM_SLAVES*32-1:0]                 slave_mem_a_addr,
    output logic [NUM_SLAVES*32-1:0]                 slave_mem_a_wdata,
    output logic [NUM_SLAVES-1:0]                    slave_mem_a_we,
    output logic [NUM_SLAVES*2-1:0]                  slave_mem_a_size,
    output logic [NUM_SLAVES-1:0]                    slave_mem_a_valid,
    input wire logic [NUM_SLAVES-1:0]                slave_mem_a_ready,

    // Slave D channels (input/output)
    input wire logic [NUM_SLAVES*32-1:0]             slave_mem_d_rdata,
    input wire logic [NUM_SLAVES-1:0]                slave_mem_d_valid,
    output logic [NUM_SLAVES-1:0]                    slave_mem_d_ready
);

    localparam int unsigned MASTER_IDX_W = (NUM_MASTERS <= 1) ? 1 : $clog2(NUM_MASTERS);
    localparam int unsigned SLAVE_IDX_W = (NUM_SLAVES <= 1) ? 1 : $clog2(NUM_SLAVES);

    logic [31:0]                                     master_mem_a_addr_int [NUM_MASTERS];
    logic [31:0]                                     master_mem_a_wdata_int [NUM_MASTERS];
    logic [1:0]                                      master_mem_a_size_int [NUM_MASTERS];
    logic [31:0]                                     master_mem_d_rdata_int [NUM_MASTERS];

    logic [31:0]                                     slave_base_addr_int [NUM_SLAVES];
    logic [31:0]                                     slave_addr_size_int [NUM_SLAVES];
    logic [31:0]                                     slave_mem_a_addr_int [NUM_SLAVES];
    logic [31:0]                                     slave_mem_a_wdata_int [NUM_SLAVES];
    logic [1:0]                                      slave_mem_a_size_int [NUM_SLAVES];
    logic [31:0]                                     slave_mem_d_rdata_int [NUM_SLAVES];

    logic [NUM_MASTERS-1:0]                          master_mem_d_valid_r;
    logic [NUM_SLAVES-1:0]                           slave_mem_a_we_r;
    logic [NUM_SLAVES-1:0]                           slave_mem_a_valid_r;

    logic                                            pending_req_valid;
    logic [MASTER_IDX_W-1:0]                         pending_req_master_idx;
    logic [31:0]                                     pending_req_addr;
    logic [31:0]                                     pending_req_wdata;
    logic                                            pending_req_we;
    logic [1:0]                                      pending_req_size;

    logic [SLAVE_IDX_W-1:0]                          decoded_slave_idx;
    logic                                            decoded_slave_valid;
    logic [NUM_SLAVES-1:0]                           decoded_slave_oh;
    logic [NUM_SLAVES-1:0]                           slave_req_load_vec;
    logic [3:0]                                      selected_master_addr_nibble;

    logic [NUM_SLAVES-1:0]                           slave_response_pending;
    logic [NUM_SLAVES-1:0]                           resp_select_eligible;
    logic [NUM_SLAVES-1:0]                           resp_select_grant;
    logic [NUM_SLAVES*MASTER_IDX_W-1:0]              slave_response_master_idx;

    logic                                            selected_master_valid;
    logic [MASTER_IDX_W-1:0]                         selected_master_idx;
    logic                                            selected_resp_slave_valid;
    logic [SLAVE_IDX_W-1:0]                          selected_resp_slave_idx;
    logic [MASTER_IDX_W-1:0]                         selected_resp_master_idx;
    logic [MASTER_IDX_W-1:0]                         next_selected_resp_master_idx;
    logic [SLAVE_IDX_W-1:0]                          active_slave_req_idx;
    logic [MASTER_IDX_W-1:0]                         active_master_resp_idx;

    logic                                            next_selected_master_valid;
    logic [MASTER_IDX_W-1:0]                         next_selected_master_idx;
    logic                                            next_decoded_slave_valid;
    logic [SLAVE_IDX_W-1:0]                          next_decoded_slave_idx;
    logic                                            next_selected_resp_slave_valid;
    logic [SLAVE_IDX_W-1:0]                          next_selected_resp_slave_idx;

    logic                                            master_select_load;
    logic                                            master_req_accept;
    logic                                            slave_req_load;
    logic                                            slave_req_accept;
    logic                                            active_slave_req_ready;
    logic                                            active_master_resp_ready;
    logic                                            unmapped_req_accept;
    logic                                            resp_select_load;
    logic                                            slave_resp_accept;
    logic                                            master_resp_accept;
    logic                                            slave_req_output_active;
    logic                                            master_resp_output_active;
    logic                                            unmapped_req_ready_cond;
    logic                                            slave_resp_ready;
    logic [31:0]                                     selected_slave_rdata;
    genvar                                           master_idx;
    genvar                                           slave_idx;

    generate
        for (master_idx = 0; master_idx < NUM_MASTERS; master_idx = master_idx + 1) begin : gen_master_bus_vectors
            assign master_mem_a_addr_int[master_idx] = master_mem_a_addr[(master_idx*32) +: 32];
            assign master_mem_a_wdata_int[master_idx] = master_mem_a_wdata[(master_idx*32) +: 32];
            assign master_mem_a_size_int[master_idx] = master_mem_a_size[(master_idx*2) +: 2];
            assign master_mem_d_rdata[(master_idx*32) +: 32] = master_mem_d_rdata_int[master_idx];
        end

        for (slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx = slave_idx + 1) begin : gen_slave_bus_vectors
            assign slave_base_addr_int[slave_idx] = slave_base_addr[(slave_idx*32) +: 32];
            assign slave_addr_size_int[slave_idx] = slave_addr_size[(slave_idx*32) +: 32];
            assign slave_mem_a_addr[(slave_idx*32) +: 32] = slave_mem_a_addr_int[slave_idx];
            assign slave_mem_a_wdata[(slave_idx*32) +: 32] = slave_mem_a_wdata_int[slave_idx];
            assign slave_mem_a_size[(slave_idx*2) +: 2] = slave_mem_a_size_int[slave_idx];
            assign slave_mem_d_rdata_int[slave_idx] = slave_mem_d_rdata[(slave_idx*32) +: 32];
        end
    endgenerate

    assign master_mem_d_valid = master_mem_d_valid_r;
    assign slave_mem_a_we = slave_mem_a_we_r;
    assign slave_mem_a_valid = slave_mem_a_valid_r;

    // Use explicit per-index loops for index-dependent selects and captures
    // so synthesis does not build dynamic-index mux chains on timed paths.
    always_comb begin
        next_selected_resp_master_idx = '0;
        selected_slave_rdata = 32'h0;
        for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
            if (next_selected_resp_slave_idx == SLAVE_IDX_W'(slave_idx)) begin
                next_selected_resp_master_idx =
                    slave_response_master_idx[(slave_idx*MASTER_IDX_W) +: MASTER_IDX_W];
            end
            if (selected_resp_slave_idx == SLAVE_IDX_W'(slave_idx)) begin
                selected_slave_rdata = slave_mem_d_rdata_int[slave_idx];
            end
        end
    end

    always_comb begin
        next_selected_master_idx = '0;
        next_selected_master_valid = 1'b0;

        // Fixed-priority arbitration: lowest index master wins each cycle.
        for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
            if (!next_selected_master_valid && master_mem_a_valid[master_idx]) begin
                next_selected_master_idx = MASTER_IDX_W'(master_idx);
                next_selected_master_valid = 1'b1;
            end
        end
    end

    always_comb begin
        selected_master_addr_nibble = 4'h0;
        for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
            if (selected_master_idx == MASTER_IDX_W'(master_idx)) begin
                selected_master_addr_nibble = master_mem_a_addr_int[master_idx][31:28];
            end
        end
    end

    always_comb begin
        next_decoded_slave_idx = '0;
        next_decoded_slave_valid = 1'b0;

        for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
            if (!next_decoded_slave_valid
                && (slave_addr_size_int[slave_idx] != 32'h0)
                && (selected_master_addr_nibble == slave_base_addr_int[slave_idx][31:28])) begin
                next_decoded_slave_idx = SLAVE_IDX_W'(slave_idx);
                next_decoded_slave_valid = 1'b1;
            end
        end
    end

    always_comb begin
        for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
            resp_select_eligible[slave_idx] =
                slave_response_pending[slave_idx] && slave_mem_d_valid[slave_idx];
        end

        // Fixed-priority arbitration: lowest index slave response wins each
        // cycle. Isolate the lowest eligible bit with x & (~x + 1) so the index
        // encode is a parallel OR instead of a serial priority mux chain on the
        // ECP5 timed response-capture path.
        resp_select_grant =
            resp_select_eligible & (~resp_select_eligible + NUM_SLAVES'(1'b1));

        next_selected_resp_slave_valid = |resp_select_eligible;
        for (int unsigned bit_idx = 0; bit_idx < SLAVE_IDX_W; bit_idx++) begin
            next_selected_resp_slave_idx[bit_idx] = 1'b0;
            for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                if (((slave_idx >> bit_idx) & 1) != 0) begin
                    next_selected_resp_slave_idx[bit_idx] =
                        next_selected_resp_slave_idx[bit_idx] | resp_select_grant[slave_idx];
                end
            end
        end
    end

    always_comb begin
        master_mem_a_ready = '0;
        slave_mem_d_ready = '0;

        if (selected_master_valid && !pending_req_valid) begin
            for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
                if (selected_master_idx == MASTER_IDX_W'(master_idx)) begin
                    master_mem_a_ready[master_idx] = 1'b1;
                end
            end
        end

        if (slave_resp_ready) begin
            for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                if (selected_resp_slave_idx == SLAVE_IDX_W'(slave_idx)) begin
                    slave_mem_d_ready[slave_idx] = 1'b1;
                end
            end
        end
    end

    assign master_select_load = !selected_master_valid && !pending_req_valid && next_selected_master_valid;
    // Masters hold their address-channel valid high until ready handshakes
    // (ready only asserts after the registered selection stage), so the
    // selected master is already known-valid here; avoid re-muxing the master
    // valid vector on the request-capture enable path.
    assign master_req_accept = selected_master_valid
                               && !pending_req_valid;

    always_comb begin
        for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
            slave_req_load_vec[slave_idx] =
                pending_req_valid && decoded_slave_valid && !slave_req_output_active &&
                decoded_slave_oh[slave_idx] && !slave_response_pending[slave_idx];
        end
    end

    assign slave_req_load = |slave_req_load_vec;
    always_comb begin
        active_slave_req_ready = 1'b0;
        active_master_resp_ready = 1'b0;
        for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
            if (active_slave_req_idx == SLAVE_IDX_W'(slave_idx)) begin
                active_slave_req_ready = slave_mem_a_ready[slave_idx];
            end
        end
        for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
            if (active_master_resp_idx == MASTER_IDX_W'(master_idx)) begin
                active_master_resp_ready = master_mem_d_ready[master_idx];
            end
        end
    end

    assign slave_req_accept = slave_req_output_active && active_slave_req_ready;

    assign unmapped_req_accept = unmapped_req_ready_cond && !master_resp_output_active;

    // selected_resp_slave_valid only becomes set after a pending slave response
    // was observed valid, and slaves must hold valid/payload until the ready
    // handshake. Do not re-select slave_mem_d_valid here; that removes the long
    // slave-valid -> registered_bus response-capture combinational path.
    assign unmapped_req_ready_cond = pending_req_valid
                                     && !decoded_slave_valid
                                     && !slave_req_output_active;
    assign slave_resp_ready = selected_resp_slave_valid
                              && !master_resp_output_active
                              && !unmapped_req_ready_cond;

    assign resp_select_load = !selected_resp_slave_valid
                              && !master_resp_output_active
                              && next_selected_resp_slave_valid;
    assign slave_resp_accept = slave_resp_ready;
    assign master_resp_accept = master_resp_output_active
                                && active_master_resp_ready;

    always_ff @(posedge clk) begin
        if (rst) begin
            selected_master_valid <= 1'b0;
            pending_req_valid <= 1'b0;
            decoded_slave_valid <= 1'b0;
            decoded_slave_idx <= '0;
            decoded_slave_oh <= '0;
            selected_resp_slave_valid <= 1'b0;
            slave_response_pending <= '0;
            master_mem_d_valid_r <= '0;
            master_resp_output_active <= 1'b0;
            slave_mem_a_valid_r <= '0;
            slave_req_output_active <= 1'b0;
        end else begin
            if (slave_resp_accept || unmapped_req_accept) begin
                master_resp_output_active <= 1'b1;
            end else if (master_resp_accept) begin
                master_resp_output_active <= 1'b0;
            end

            if (slave_req_load) begin
                slave_req_output_active <= 1'b1;
            end else if (slave_req_accept) begin
                slave_req_output_active <= 1'b0;
            end

            if (master_select_load) begin
                selected_master_valid <= 1'b1;
                selected_master_idx <= next_selected_master_idx;
            end else if (master_req_accept) begin
                selected_master_valid <= 1'b0;
            end

            if (master_req_accept) begin
                pending_req_valid <= 1'b1;
                pending_req_master_idx <= selected_master_idx;
                for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
                    if (selected_master_idx == MASTER_IDX_W'(master_idx)) begin
                        pending_req_addr <= master_mem_a_addr_int[master_idx];
                        pending_req_wdata <= master_mem_a_wdata_int[master_idx];
                        pending_req_we <= master_mem_a_we[master_idx];
                        pending_req_size <= master_mem_a_size_int[master_idx];
                    end
                end
                decoded_slave_valid <= next_decoded_slave_valid;
                decoded_slave_idx <= next_decoded_slave_idx;
                decoded_slave_oh <= '0;
                for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                    if (next_decoded_slave_valid &&
                        (next_decoded_slave_idx == SLAVE_IDX_W'(slave_idx))) begin
                        decoded_slave_oh[slave_idx] <= 1'b1;
                    end
                end
            end

            if (pending_req_valid && !slave_req_output_active) begin
                // Payload registers are ignored until valid_r is asserted for the
                // selected slave; refresh all slaves from local enable state so
                // the long decode/response-pending check only gates valid_r.
                for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                    slave_mem_a_addr_int[slave_idx] <= pending_req_addr;
                    slave_mem_a_wdata_int[slave_idx] <= pending_req_wdata;
                    slave_mem_a_we_r[slave_idx] <= pending_req_we;
                    slave_mem_a_size_int[slave_idx] <= pending_req_size;
                end
            end

            if (slave_req_load) begin
                active_slave_req_idx <= decoded_slave_idx;
                for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                    if (slave_req_load_vec[slave_idx]) begin
                        slave_mem_a_valid_r[slave_idx] <= 1'b1;
                    end
                end
            end

            if (slave_req_accept) begin
                pending_req_valid <= 1'b0;
                for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                    if (active_slave_req_idx == SLAVE_IDX_W'(slave_idx)) begin
                        slave_mem_a_valid_r[slave_idx] <= 1'b0;
                        slave_response_pending[slave_idx] <= 1'b1;
                        slave_response_master_idx[(slave_idx*MASTER_IDX_W) +: MASTER_IDX_W] <=
                            pending_req_master_idx;
                    end
                end
            end

            if (unmapped_req_accept) begin
                pending_req_valid <= 1'b0;
                active_master_resp_idx <= pending_req_master_idx;
                for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
                    if (pending_req_master_idx == MASTER_IDX_W'(master_idx)) begin
                        master_mem_d_rdata_int[master_idx] <= 32'h0;
                        master_mem_d_valid_r[master_idx] <= 1'b1;
                    end
                end
            end

            if (resp_select_load) begin
                selected_resp_slave_valid <= 1'b1;
                selected_resp_slave_idx <= next_selected_resp_slave_idx;
                selected_resp_master_idx <= next_selected_resp_master_idx;
            end else if (slave_resp_accept) begin
                selected_resp_slave_valid <= 1'b0;
            end

            if (slave_resp_accept) begin
                active_master_resp_idx <= selected_resp_master_idx;
                for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
                    if (selected_resp_master_idx == MASTER_IDX_W'(master_idx)) begin
                        master_mem_d_rdata_int[master_idx] <= selected_slave_rdata;
                        master_mem_d_valid_r[master_idx] <= 1'b1;
                    end
                end
                for (int unsigned slave_idx = 0; slave_idx < NUM_SLAVES; slave_idx++) begin
                    if (selected_resp_slave_idx == SLAVE_IDX_W'(slave_idx)) begin
                        slave_response_pending[slave_idx] <= 1'b0;
                    end
                end
            end else if (master_resp_accept) begin
                for (int unsigned master_idx = 0; master_idx < NUM_MASTERS; master_idx++) begin
                    if (active_master_resp_idx == MASTER_IDX_W'(master_idx)) begin
                        master_mem_d_valid_r[master_idx] <= 1'b0;
                    end
                end
            end
        end
    end
endmodule
`default_nettype wire
