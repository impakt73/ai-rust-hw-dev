#!/usr/bin/env python3

import argparse
import json
import re
import sys
from pathlib import Path
from typing import List, NamedTuple, Optional, Set


SCRIPT_DIR = Path(__file__).resolve().parent
MIN_PYTHON = (3, 10)
WNS_SEARCH_WINDOW = 8
ECP5_ICEPI_ZERO_REQUIRED_CLOCK = "sys_clk"
ECP5_ICEPI_ZERO_REQUIRED_FREQUENCY_MHZ = 100.0
ECP5_ICEPI_ZERO_REQUIRED_SLACK_NS = 1.0

if sys.version_info < MIN_PYTHON:
    version = ".".join(str(part) for part in MIN_PYTHON)
    sys.stderr.write(
        f"ERROR: fpga_timing_check.py requires Python {version} or higher.\n"
    )
    raise SystemExit(1)


class Ecp5TimingResult(NamedTuple):
    path: Path
    clock_name: str
    max_frequency_mhz: float
    status: str
    target_frequency_mhz: float


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Fail the FPGA build when timing constraints are not met."
    )
    parser.add_argument(
        "--target",
        choices=(
            "ecp5_icepi_zero",
            "artix7_alchitry_au",
            "cyclonev_analogue_pocket",
            "gowin_tang_primer_25k",
        ),
        required=True,
        help="FPGA target to validate.",
    )
    parser.add_argument(
        "--build-dir",
        help="Override the build directory. Defaults to rtl/fpga/build/<target>.",
    )
    return parser.parse_args()


def fail(message: str) -> None:
    sys.stderr.write(f"ERROR: {message}\n")
    raise SystemExit(1)


def load_text(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def unique_existing_paths(build_dir: Path, patterns: List[str]) -> List[Path]:
    paths: List[Path] = []
    seen: Set[Path] = set()
    for pattern in patterns:
        for candidate in sorted(build_dir.glob(pattern)):
            resolved = candidate.resolve()
            if not resolved.is_file() or resolved in seen:
                continue
            seen.add(resolved)
            paths.append(resolved)
    return paths


def first_matching_float(text: str, patterns: List[str]) -> Optional[float]:
    for pattern in patterns:
        match = re.search(pattern, text, flags=re.IGNORECASE)
        if match is not None:
            return float(match.group(1))
    return None


def parse_nextpnr_timing_results(
    path: Path, text: str
) -> List[Ecp5TimingResult]:
    pattern = re.compile(
        r"Max frequency for clock\s+'([^']+)':\s+([0-9.]+)\s+MHz\s+\((PASS|FAIL)\s+at\s+([0-9.]+)\s+MHz\)"
    )
    results = [
        Ecp5TimingResult(
            path=path,
            clock_name=match.group(1),
            max_frequency_mhz=float(match.group(2)),
            status=match.group(3),
            target_frequency_mhz=float(match.group(4)),
        )
        for match in pattern.finditer(text)
    ]
    if results:
        return results

    # nextpnr --report emits JSON with an "fmax" table keyed by clock name.
    try:
        report = json.loads(text)
    except json.JSONDecodeError:
        return []
    fmax = report.get("fmax") if isinstance(report, dict) else None
    if not isinstance(fmax, dict):
        return []
    for clock_name, entry in fmax.items():
        if not isinstance(entry, dict):
            continue
        achieved = entry.get("achieved")
        constraint = entry.get("constraint")
        if achieved is None or constraint is None:
            continue
        max_frequency_mhz = float(achieved)
        target_frequency_mhz = float(constraint)
        results.append(
            Ecp5TimingResult(
                path=path,
                clock_name=str(clock_name),
                max_frequency_mhz=max_frequency_mhz,
                status=(
                    "PASS" if max_frequency_mhz >= target_frequency_mhz else "FAIL"
                ),
                target_frequency_mhz=target_frequency_mhz,
            )
        )
    return results


def check_ecp5_icepi_zero(build_dir: Path) -> str:
    candidates = unique_existing_paths(
        build_dir, ["riscv_fpga_timing.rpt", "nextpnr.log"]
    )
    if not candidates:
        fail(f"No ECP5 timing artifacts found under {build_dir}")

    final_timing_by_clock = {}
    for path in candidates:
        for result in parse_nextpnr_timing_results(path, load_text(path)):
            final_timing_by_clock[result.clock_name] = result

    results = list(final_timing_by_clock.values())

    if not results:
        fail(
            f"Unable to parse nextpnr timing status from {', '.join(str(path) for path in candidates)}"
        )

    failing = [result for result in results if result.status == "FAIL"]
    if failing:
        fail(
            f"Timing failed for {failing[0].clock_name} in {failing[0].path}: "
            f"{failing[0].max_frequency_mhz:.2f} MHz < target {failing[0].target_frequency_mhz:.2f} MHz"
        )

    required_clock_results = [
        result
        for result in results
        if ECP5_ICEPI_ZERO_REQUIRED_CLOCK in result.clock_name.lower()
    ]
    if not required_clock_results:
        fail(
            f"Required ECP5 clock '{ECP5_ICEPI_ZERO_REQUIRED_CLOCK}' not found in timing results from "
            f"{', '.join(str(path) for path in candidates)}"
        )

    validated = []
    for result in results:
        is_required_clock = (
            ECP5_ICEPI_ZERO_REQUIRED_CLOCK in result.clock_name.lower()
        )
        target_frequency_mhz = (
            max(
                result.target_frequency_mhz,
                ECP5_ICEPI_ZERO_REQUIRED_FREQUENCY_MHZ,
            )
            if is_required_clock
            else result.target_frequency_mhz
        )
        if result.max_frequency_mhz < target_frequency_mhz:
            fail(
                f"Timing failed for {result.clock_name} in {result.path}: "
                f"{result.max_frequency_mhz:.2f} MHz < target {target_frequency_mhz:.2f} MHz"
            )
        if result.max_frequency_mhz <= 0.0:
            fail(
                f"Timing failed for {result.clock_name} in {result.path}: "
                f"invalid max frequency {result.max_frequency_mhz:.2f} MHz"
            )
        slack_ns = (
            1000.0 / target_frequency_mhz - 1000.0 / result.max_frequency_mhz
        )
        if slack_ns < ECP5_ICEPI_ZERO_REQUIRED_SLACK_NS:
            fail(
                f"Timing failed for {result.clock_name} in {result.path}: "
                f"{result.max_frequency_mhz:.2f} MHz at {target_frequency_mhz:.2f} MHz target "
                f"leaves {slack_ns:.3f} ns slack < required "
                f"{ECP5_ICEPI_ZERO_REQUIRED_SLACK_NS:.3f} ns"
            )
        validated.append((result, target_frequency_mhz, slack_ns))

    slowest, target_frequency_mhz, slack_ns = min(
        validated, key=lambda item: item[2]
    )
    return (
        f"Timing PASS for {slowest.clock_name} in {slowest.path}: "
        f"{slowest.max_frequency_mhz:.2f} MHz >= target {target_frequency_mhz:.2f} MHz, "
        f"slack {slack_ns:.2f} ns >= required {ECP5_ICEPI_ZERO_REQUIRED_SLACK_NS:.2f} ns"
    )


def parse_vivado_wns(text: str) -> Optional[float]:
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if "WNS(ns)" not in line:
            continue
        for candidate in lines[index + 1 : index + 1 + WNS_SEARCH_WINDOW]:
            if set(candidate.strip()) <= {"-", " "}:
                continue
            numbers = re.findall(r"-?\d+(?:\.\d+)?", candidate)
            if numbers:
                return float(numbers[0])
    return None


def check_artix7_alchitry_au(build_dir: Path) -> str:
    candidates = unique_existing_paths(
        build_dir, ["riscv_fpga_timing.rpt", "riscv_fpga_timing_summary.rpt"]
    )
    if not candidates:
        fail(f"No Vivado timing artifacts found under {build_dir}")

    for path in candidates:
        text = load_text(path)
        slack = first_matching_float(
            text,
            [r"Slack \((?:MET|VIOLATED)\)\s*:\s*(-?[0-9.]+)ns"],
        )
        if slack is None:
            slack = parse_vivado_wns(text)
        if slack is None:
            continue
        if slack < 0:
            fail(f"Timing failed in {path}: worst setup slack {slack:.3f} ns")
        return f"Timing PASS in {path}: worst setup slack {slack:.3f} ns"

    fail(
        f"Unable to parse Vivado timing status from {', '.join(str(path) for path in candidates)}"
    )


def evaluate_report(
    *,
    tool_name: str,
    path: Path,
    text: str,
    pass_patterns: List[str],
    fail_patterns: List[str],
    slack_patterns: List[str],
) -> Optional[str]:
    for pattern in fail_patterns:
        if re.search(pattern, text, flags=re.IGNORECASE):
            fail(f"Timing failed in {path} ({tool_name} reported an explicit violation)")

    slack = first_matching_float(text, slack_patterns)
    if slack is not None:
        if slack < 0:
            fail(f"Timing failed in {path}: worst setup slack {slack:.3f} ns")
        return f"Timing PASS in {path}: worst setup slack {slack:.3f} ns"

    for pattern in pass_patterns:
        if re.search(pattern, text, flags=re.IGNORECASE):
            return f"Timing PASS in {path}"

    return None


def check_cyclonev_analogue_pocket(build_dir: Path) -> str:
    candidates = unique_existing_paths(
        build_dir,
        [
            "riscv_fpga_timing.rpt",
            "riscv_fpga_timing_summary.rpt",
            "output_files/*.sta.rpt",
            "output_files/*.summary",
            "output_files/*.rpt",
        ],
    )
    if not candidates:
        fail(f"No Quartus timing artifacts found under {build_dir}")

    for path in candidates:
        result = evaluate_report(
            tool_name="Quartus",
            path=path,
            text=load_text(path),
            pass_patterns=[
                r"\ball timing requirements (?:were )?met\b",
                r"\btiming requirements (?:were )?met\b",
            ],
            fail_patterns=[
                r"\btiming requirements (?:were )?not met\b",
                r"\ball timing requirements (?:were )?not met\b",
                r"\bsetup requirements (?:were )?not met\b",
            ],
            slack_patterns=[
                r"Worst-?case setup slack(?: is)?\s*[:=]?\s*(-?[0-9.]+)",
                r"Slack \((?:MET|VIOLATED)\)\s*:\s*(-?[0-9.]+)ns",
                r"Setup Slack\s*[:=]\s*(-?[0-9.]+)\s*ns",
            ],
        )
        if result is not None:
            return result

    fail(
        f"Unable to determine Quartus timing status from {', '.join(str(path) for path in candidates)}"
    )


def check_gowin_tang_primer_25k(build_dir: Path) -> str:
    candidates = unique_existing_paths(
        build_dir,
        [
            "riscv_fpga_timing.rpt",
            "riscv_fpga_timing_summary.rpt",
            "project/**/*timing*.rpt",
            "project/**/*timing*.txt",
            "project/**/*summary*.rpt",
            "project/**/*summary*.txt",
        ],
    )
    if not candidates:
        fail(f"No Gowin timing artifacts found under {build_dir}")

    for path in candidates:
        result = evaluate_report(
            tool_name="Gowin",
            path=path,
            text=load_text(path),
            pass_patterns=[
                r"\bresult\s*:\s*pass\b",
                r"\btiming\s+passed\b",
                r"\ball constraints met\b",
            ],
            fail_patterns=[
                r"\bresult\s*:\s*fail\b",
                r"\btiming\s+failed\b",
                r"\btiming violations?\b",
                r"\bsetup violations?\b",
            ],
            slack_patterns=[
                r"Worst-?case setup slack(?: is)?\s*[:=]?\s*(-?[0-9.]+)",
                r"Setup slack\s*[:=]\s*(-?[0-9.]+)\s*ns",
                r"Slack \((?:MET|VIOLATED)\)\s*:\s*(-?[0-9.]+)ns",
            ],
        )
        if result is not None:
            return result

    fail(
        f"Unable to determine Gowin timing status from {', '.join(str(path) for path in candidates)}"
    )


def main() -> None:
    args = parse_args()
    build_dir = Path(args.build_dir) if args.build_dir else SCRIPT_DIR / "build" / args.target
    if not build_dir.exists():
        fail(f"Build directory does not exist: {build_dir}")

    if args.target == "ecp5_icepi_zero":
        message = check_ecp5_icepi_zero(build_dir)
    elif args.target == "artix7_alchitry_au":
        message = check_artix7_alchitry_au(build_dir)
    elif args.target == "cyclonev_analogue_pocket":
        message = check_cyclonev_analogue_pocket(build_dir)
    elif args.target == "gowin_tang_primer_25k":
        message = check_gowin_tang_primer_25k(build_dir)
    else:
        raise AssertionError(f"Unhandled target: {args.target}")

    sys.stdout.write(message + "\n")


if __name__ == "__main__":
    main()
