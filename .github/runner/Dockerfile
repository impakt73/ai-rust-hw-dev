# .github/runner/Dockerfile
#
# Pre-baked CI runner image for the RISC-V hardware verification project.
#
# Base: ubuntu:26.04 — matches the `runs-on: ubuntu-26.04` CI job so the
# container and host runner share the same glibc / kernel ABI baseline.
#
# FPGA/simulation toolchain: pinned OSS CAD Suite release 20260727, matching
# the local development environment:
#   - Yosys 0.67+94 (git sha1 7defa5186)
#   - nextpnr-ecp5 0.10-100 (fb95bb8e)
#   - Project Trellis / ecppack (bundled with OSS CAD Suite)
#   - Verilator 5.051
# Apt packages for verilator/yosys/nextpnr/fpga-trellis are intentionally NOT
# installed so PATH resolution is unambiguous and matches local timing results.
#
# BUILD LOCALLY (for testing; run from the repository root):
#   docker build \
#     --build-arg REPO_URL=https://github.com/<org>/<repo> \
#     -t ghcr.io/<org>/<repo>/runner:test \
#     .github/runner          # context matches build-runner-image.yml
#
# USE IN A JOB (after image is pushed):
#   jobs:
#     test:
#       runs-on: ubuntu-26.04
#       container:
#         image: ghcr.io/<org>/<repo>/runner:latest
#         credentials:
#           username: ${{ github.actor }}
#           password: ${{ secrets.GITHUB_TOKEN }}
#
# See docs/research/custom-runner-image.md for the full migration guide and
# GitHub plan/runner requirements.

FROM ubuntu:26.04

# Pass the full repository URL at build time so the image is correctly attributed
# in GHCR.  The build-runner-image.yml workflow sets this automatically via
# docker/metadata-action.  For local builds, override with:
#   --build-arg REPO_URL=https://github.com/<org>/<repo>
ARG REPO_URL=https://github.com/impakt73/ai-rust-hw-dev
LABEL org.opencontainers.image.source="${REPO_URL}"
LABEL org.opencontainers.image.description="Pre-baked CI runner: OSS CAD Suite 20260727 (Yosys, nextpnr-ecp5, Verilator 5.051), RISC-V GCC, Rust stable"

ENV DEBIAN_FRONTEND=noninteractive

# ---------------------------------------------------------------------------
# System packages
# Keep only OS/runtime dependencies; all FPGA and Verilator tools come from the
# pinned OSS CAD Suite below.  In particular, do not install apt verilator,
# yosys, nextpnr-ecp5, fpga-trellis, or fpga-trellis-database.
# ---------------------------------------------------------------------------
RUN apt-get update && apt-get install -y --no-install-recommends \
    # ---------- Core build tools ----------
    build-essential \
    ca-certificates \
    curl \
    git \
    perl \
    pkg-config \
    python3 \
    zstd \
    # ---------- RISC-V cross-compiler ----------
    gcc-riscv64-unknown-elf \
    # ---------- Rust system dependencies ----------
    libasound2-dev \
    libudev-dev \
    && rm -rf /var/lib/apt/lists/*

# ---------------------------------------------------------------------------
# Pinned OSS CAD Suite (Yosys, nextpnr-ecp5, ecppack/trellis, Verilator 5.051)
# ---------------------------------------------------------------------------
ARG OSS_CAD_SUITE_RELEASE=20260727
ARG OSS_CAD_SUITE_URL=https://github.com/YosysHQ/oss-cad-suite-build/releases/download/2026-07-27/oss-cad-suite-linux-x64-20260727.tgz

RUN curl -fsSL -o /tmp/oss-cad-suite.tgz "${OSS_CAD_SUITE_URL}" \
    && tar -xzf /tmp/oss-cad-suite.tgz -C /opt \
    && rm -f /tmp/oss-cad-suite.tgz \
    && test "$(tr -d '\r\n' < /opt/oss-cad-suite/VERSION)" = "${OSS_CAD_SUITE_RELEASE}" \
    && test -x /opt/oss-cad-suite/bin/yosys \
    && test -x /opt/oss-cad-suite/bin/nextpnr-ecp5 \
    && test -x /opt/oss-cad-suite/bin/verilator \
    && test -x /opt/oss-cad-suite/bin/ecppack \
    && test -d /opt/oss-cad-suite/share/trellis

# ---------------------------------------------------------------------------
# Rust toolchain
# Installed system-wide (RUSTUP_HOME + CARGO_HOME under /usr/local) so that
# GitHub Actions container jobs — which run as root — can use cargo/rustc
# without sourcing a per-user .cargo/env file.
# ---------------------------------------------------------------------------
ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    VERILATOR_ROOT=/opt/oss-cad-suite/share/verilator \
    PATH=/usr/local/cargo/bin:/opt/oss-cad-suite/bin:/opt/oss-cad-suite/py3bin:${PATH}

RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --no-modify-path --default-toolchain stable \
    && rustup target add riscv32imafc-unknown-none-elf \
    # Smoke-test Rust install
    && rustc --version \
    && cargo --version \
    && rustup target list --installed | grep riscv32imafc-unknown-none-elf

# ---------------------------------------------------------------------------
# Smoke-test the pinned toolchain — fail the image build early if anything is
# missing, shadowed by an apt package, or at the wrong version.
# ---------------------------------------------------------------------------
RUN test "$(command -v yosys)" = /opt/oss-cad-suite/bin/yosys \
    && yosys --version | grep -F "Yosys 0.67+94" \
    && test "$(command -v nextpnr-ecp5)" = /opt/oss-cad-suite/bin/nextpnr-ecp5 \
    && nextpnr-ecp5 --version 2>&1 | grep -F "nextpnr-0.10-100-gfb95bb8e" \
    && test "$(command -v ecppack)" = /opt/oss-cad-suite/bin/ecppack \
    && test "$(command -v verilator)" = /opt/oss-cad-suite/bin/verilator \
    && verilator --version | grep -F "Verilator 5.051" \
    && test "$(command -v openFPGALoader)" = /opt/oss-cad-suite/bin/openFPGALoader \
    && riscv64-unknown-elf-gcc --version \
    && zstd --version
