# Custom GitHub Runner Image — Research & Migration Guide

## Summary

This document records the investigation and migration to a pre-baked custom
runner image that eliminates per-job tool installation in the CI workflow.  The
image is built by `.github/workflows/build-runner-image.yml`, published to GHCR,
and consumed by `.github/workflows/ci.yml` via the `container:` key.

The image pins the same FPGA/simulation toolchain used by the local development
environment — **OSS CAD Suite release 20260727** — instead of the older Ubuntu
apt packages (`yosys` 0.52, `nextpnr-ecp5` 0.9-3, `fpga-trellis` 1.4-3,
`verilator` 5.032).  That version mismatch caused place-and-route results and
timing slack to diverge between local runs and CI, which broke the iCE Pi Zero
timing gate (100 MHz / 1.0 ns slack).

Pinned tool versions from OSS CAD Suite 20260727:

| Tool | Version |
|---|---|
| Yosys | `0.67+94` (git sha1 `7defa5186`) |
| nextpnr-ecp5 | `0.10-100` (`fb95bb8e`) |
| Project Trellis / ecppack | bundled (`1.4-79-g56bb170`) |
| Verilator | `5.051` (`devel rev v5.050-99-gf8fb1d664`) |

Source archive:
`https://github.com/YosysHQ/oss-cad-suite-build/releases/download/2026-07-27/oss-cad-suite-linux-x64-20260727.tgz`

---

## Problem Statement

CI previously ran directly on `ubuntu-26.04` and installed distro packages via
`awalsh128/cache-apt-pkgs-action`.  Those packages lag the local OSS CAD Suite
release, and small nextpnr/Yosys version differences change synthesis mapping
and place-and-route placement enough to change achievable Fmax and timing slack.

In addition to version drift:

- Every CI job and Copilot session paid the apt + Rust toolchain setup cost.
- `cache-apt-pkgs-action` misses (new cache key, first run, expiry) paid full
  install time.
- The devcontainer has its own separate tool list (Verilator from source, no
  FPGA tools), with no single source of truth.

### Why the first migration attempt was reverted

PR #553 (`de4b726`) switched `ci.yml` and `copilot-setup-steps.yml` to
`ghcr.io/impakt73/ai-rust-hw-dev/runner:latest`, but the runner image had never
been built: `build-runner-image.yml` had zero runs and the GHCR package did not
exist.  The switch was reverted in `e97e962` (which also reverted the `zstd`
addition).  The migration therefore requires building/publishing the image
**before** switching CI jobs to pull `:latest`.

---

## Chosen Approach: Docker Container Job (`container:` key)

### Why not GitHub Larger Runners with custom images?

GitHub's "custom AMI/image" feature for hosted runners requires the **Team or
Enterprise plan**.  The `container:` key works on **all GitHub plans** (Free,
Pro, Team, Enterprise) and does not require self-hosted runners.

### How it works

```yaml
jobs:
  test:
    runs-on: ubuntu-26.04
    container:
      image: ghcr.io/${{ github.repository }}/runner:latest
      credentials:
        username: ${{ github.actor }}
        password: ${{ secrets.GITHUB_TOKEN }}
    permissions:
      contents: read
      packages: read
```

GitHub spins up an `ubuntu-26.04` host, then runs every step inside the
specified container. This trades per-job package installation for a GHCR image
pull, making startup time predictable and moving tool setup work into a
separate image-build workflow.

### GHCR visibility and credentials

The image is published as a repository-linked GHCR package via
`docker/login-action` using `GITHUB_TOKEN` with `packages: write`.  Container
jobs authenticate with `github.actor` / `secrets.GITHUB_TOKEN` and request
`packages: read`.

If the package is kept private, same-repository workflows can pull it with
those credentials.  Making the package public (user/org Settings → Packages →
`runner` → Change visibility) allows fork PRs and local pulls without auth and
is recommended.  If a workflow adds a top-level `permissions:` block later,
include `packages: read` there as well.

---

## Toolchain Details

### Base OS

`ubuntu:26.04` matches the `runs-on: ubuntu-26.04` GitHub-hosted runner and the
CI environment.  Keeping the container base aligned with the host avoids
glibc/kernel ABI surprises.

### OSS CAD Suite instead of apt

The Dockerfile installs OSS CAD Suite 20260727 under `/opt/oss-cad-suite` and
puts `/opt/oss-cad-suite/bin` and `/opt/oss-cad-suite/py3bin` on `PATH` with
`VERILATOR_ROOT=/opt/oss-cad-suite/share/verilator`.

apt `verilator`, `yosys`, `nextpnr-ecp5`, `fpga-trellis`, and
`fpga-trellis-database` are **not installed**, so PATH resolution is
unambiguous.  The image build and the CI workflow both assert:

- `/opt/oss-cad-suite/VERSION` equals `20260727`
- `command -v` resolves `yosys`, `nextpnr-ecp5`, `ecppack`, `verilator`, and
  `openFPGALoader` to `/opt/oss-cad-suite/bin/...`
- exact version strings match Yosys `0.67+94`, nextpnr `0.10-100-gfb95bb8e`,
  and Verilator `5.051`

Remaining apt packages are core build tooling (`build-essential`, `perl`,
`python3`, `zstd`, etc.), `gcc-riscv64-unknown-elf`, and Rust system
dependencies (`libasound2-dev`, `libudev-dev`).

### Verilator

Verilator now comes from OSS CAD Suite 5.051, matching the local development
environment and satisfying the marlin harness requirements (`--lib-create`,
`-j 0`).  This also removes the previous discrepancy where the devcontainer
built Verilator from source while CI used an older apt version.

---

## Files

### `.github/runner/Dockerfile`

Single source of truth for CI tooling:

- `ubuntu:26.04` base
- pinned OSS CAD Suite 20260727 (Yosys, nextpnr-ecp5, ecppack/trellis,
  Verilator 5.051, openFPGALoader)
- no apt FPGA/Verilator packages
- RISC-V GCC cross-compiler
- Rust installed system-wide (`RUSTUP_HOME=/usr/local/rustup`,
  `CARGO_HOME=/usr/local/cargo`) with `riscv32imafc-unknown-none-elf`
- build-time smoke test asserting exact tool paths and versions

### `.github/workflows/build-runner-image.yml`

Builds and pushes `ghcr.io/impakt73/ai-rust-hw-dev/runner:latest` (plus a
`sha-<short-sha>` tag) whenever the Dockerfile or build workflow changes on
`main`, or on manual `workflow_dispatch`.  Manual dispatch also publishes
`:latest`, so a branch image can be built and validated before the CI workflow
migration is merged.

### `.github/workflows/ci.yml`

- Runs the `test` job in `ghcr.io/${{ github.repository }}/runner:latest`
  with `GITHUB_TOKEN` credentials and `packages: read`.
- Removes all apt/Rust/cross-compiler setup steps.
- Verifies exact toolchain paths/versions before building.
- Uses `/usr/local/cargo/...` paths for Cargo caching.
- Bumps `FPGA_TOOL_CACHE_VERSION` to
  `v6-oss-cad-suite-20260727` and includes the suite release in the Cargo cache
  key and the Dockerfile in the FPGA cache hash so stale bitstreams/Cargo
  artifacts from the old apt toolchain are not reused.

### `.github/workflows/copilot-setup-steps.yml`

Left unchanged.  The project now uses local agents for Copilot-style workflows,
so migrating the Copilot setup workflow is no longer tracked.

---

## Activation & Validation

The image must exist in GHCR before (or immediately after) the CI workflow
switch lands.  Recommended sequence:

1. Build and push the image from the branch with the Dockerfile changes:

   ```bash
   gh workflow run build-runner-image.yml --ref <branch>
   gh run watch
   ```

   Confirm the `:latest` and `:sha-...` tags were pushed.  If GHCR package
   visibility is private, make it public or rely on the `GITHUB_TOKEN`
   credentials configured in the job.

2. Run the migrated CI workflow on the PR and verify:
   - version verification step prints Yosys `0.67+94`, nextpnr
     `0.10-100-gfb95bb8e`, and Verilator `5.051`
   - all Rust/Verilator tests pass with Verilator 5.051
   - default iCE Pi Zero synthesis timing matches local results (including the
     100 MHz / 1.0 ns slack gate)

3. Local validation (no Docker daemon required for these checks):

   ```bash
   verilator --version
   yosys --version
   nextpnr-ecp5 --version
   cargo test
   (cd rtl/fpga && make)
   ```

Local image build equivalent (when Docker is available):

```bash
docker build \
  --build-arg REPO_URL=https://github.com/impakt73/ai-rust-hw-dev \
  -t ghcr.io/impakt73/ai-rust-hw-dev/runner:test \
  .github/runner

docker run --rm ghcr.io/impakt73/ai-rust-hw-dev/runner:test bash -c "
  yosys --version
  nextpnr-ecp5 --version
  verilator --version
  riscv64-unknown-elf-gcc --version
  rustc --version
  cargo --version
"
```

---

## GitHub Plan & Runner Requirements

| Requirement | Satisfied by |
|---|---|
| `container:` key support | All GitHub Plans (Free+) |
| GHCR private package pull | `GITHUB_TOKEN` with `packages: read` |
| Docker available on runner | Yes — all `ubuntu-*` hosted runners have Docker |
| Self-hosted runner | Not required |
| Larger Runner subscription | Not required |

---

## Future Improvements

- **Pin image by digest** in workflow files instead of `:latest` for full
  reproducibility (`image: ghcr.io/impakt73/ai-rust-hw-dev/runner@sha256:...`).
- **Nightly rebuild workflow** — schedule `build-runner-image.yml` weekly to
  pick up Ubuntu security patches without waiting for a Dockerfile edit.
- **Multi-platform image** — add `platforms: linux/amd64,linux/arm64` to
  `build-push-action` if ARM-based runners are ever needed.
- **Devcontainer unification** — consider rebasing `.devcontainer/Dockerfile`
  on `.github/runner/Dockerfile` and pinning the same OSS CAD Suite release.
