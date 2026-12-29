#!/usr/bin/env python3
"""Report ranked setup timing paths from a nextpnr-ecp5 SDF file.

nextpnr's built-in report only prints the single worst path per clock domain.
This script reconstructs the post-route timing graph from nextpnr's SDF output
and reports the worst path per timing endpoint, threshold counts, and optional
module-level summaries.

The SDF records already contain routed interconnect delays, cell IOPATH arcs,
and SETUPHOLD checks, so no Liberty model or OpenSTA installation is required.
"""

import argparse
import collections
import re
import sys
from pathlib import Path
from typing import Dict, List, NamedTuple, Optional, Tuple


SCRIPT_DIR = Path(__file__).resolve().parent
MIN_PYTHON = (3, 10)

if sys.version_info < MIN_PYTHON:
    version = ".".join(str(part) for part in MIN_PYTHON)
    sys.stderr.write(
        f"ERROR: fpga_sdf_top_paths.py requires Python {version} or higher.\n"
    )
    raise SystemExit(1)

INTERCONNECT_RE = re.compile(
    r"\(INTERCONNECT\s+([^\s()]+)\s+([^\s()]+)\s+\(([^()]*)\)\s+\(([^()]*)\)\)"
)
IOPATH_RE = re.compile(
    r"\(IOPATH\s+(\S+)\s+(\S+)\s+\(([^()]*)\)\s+\(([^()]*)\)\)"
)
SETUPHOLD_RE = re.compile(
    r"\(SETUPHOLD\s+\((?:posedge|negedge)\s+([^\s()]+)\)\s+"
    r"\((?:posedge|negedge)\s+([^\s()]+)\)\s+\(([^()]*)\)\s+\(([^()]*)\)\)"
)
CELLTYPE_RE = re.compile(r'\(CELLTYPE "([^"]+)"\)')
INSTANCE_RE = re.compile(r"\(INSTANCE ([^\n]*)\)")


class CellInfo(NamedTuple):
    cell_type: str
    iopaths: List[Tuple[str, str, float]]
    setups: List[Tuple[str, str, float, float]]


class EndpointResult(NamedTuple):
    slack: float
    path_delay: float
    setup: float
    inst: str
    port: str
    pin: str


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Rank setup timing endpoints from a nextpnr-ecp5 SDF file using the "
            "clock domain and period of interest."
        )
    )
    parser.add_argument(
        "--sdf",
        type=Path,
        default=SCRIPT_DIR / "build/ecp5_icepi_zero/riscv_fpga.sdf",
        help=(
            "Path to nextpnr SDF file. Defaults to "
            "rtl/fpga/build/ecp5_icepi_zero/riscv_fpga.sdf."
        ),
    )
    parser.add_argument(
        "--clock-pattern",
        default="sys_clk",
        help="Substring of the SDF clock driver net to analyze (default: sys_clk).",
    )
    parser.add_argument(
        "--period-ns",
        type=float,
        default=10.0,
        help="Target clock period in nanoseconds (default: 10.0 ns / 100 MHz).",
    )
    parser.add_argument(
        "--top",
        type=int,
        default=20,
        help="Number of ranked endpoint paths to print (default: 20).",
    )
    parser.add_argument(
        "--slack-less-than",
        type=float,
        default=None,
        help="Only list endpoints with slack below this value.",
    )
    parser.add_argument(
        "--thresholds",
        type=float,
        nargs="+",
        default=[0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0],
        help="Slack thresholds in ns for endpoint count table.",
    )
    parser.add_argument(
        "--module-summary",
        action="store_true",
        help="Print module-level endpoint breakdown for each threshold.",
    )
    return parser.parse_args()


def normalize_name(name: str) -> str:
    # nextpnr SDF escapes characters such as '$' and '[' with backslashes.
    return name.replace("\\", "")


def parse_tuple_max(value: str) -> float:
    values = [int(part) for part in value.split(":") if part.strip() != ""]
    return max(values) / 1000.0 if values else 0.0


def parse_pair_max(rise: str, fall: str) -> float:
    return max(parse_tuple_max(rise), parse_tuple_max(fall))


def parse_sdf(
    sdf_path: Path,
) -> Tuple[
    Dict[str, CellInfo],
    Dict[str, List[Tuple[str, float]]],
    Dict[str, List[Tuple[str, float]]],
]:
    text = sdf_path.read_text(encoding="utf-8", errors="replace")
    parts = text.split("\n  (CELL\n")

    cells: Dict[str, CellInfo] = {}
    top_part: Optional[str] = None

    for part in parts[1:]:
        cell_type_match = CELLTYPE_RE.search(part)
        instance_match = INSTANCE_RE.search(part)
        if cell_type_match is None or instance_match is None:
            continue

        cell_type = cell_type_match.group(1)
        instance_raw = instance_match.group(1)
        instance = normalize_name(instance_raw) if instance_raw else ""

        if cell_type == "top":
            top_part = part
            continue

        iopaths: List[Tuple[str, str, float]] = []
        for match in IOPATH_RE.finditer(part):
            iopaths.append(
                (
                    normalize_name(match.group(1)),
                    normalize_name(match.group(2)),
                    parse_pair_max(match.group(3), match.group(4)),
                )
            )

        # SDF emits posedge and negedge timing checks for the same data pin.
        # Keep one setup check per (data pin, clock pin), using the max setup.
        setups_by_pin: Dict[Tuple[str, str], Tuple[float, float]] = {}
        for match in SETUPHOLD_RE.finditer(part):
            key = (normalize_name(match.group(1)), normalize_name(match.group(2)))
            setup = parse_tuple_max(match.group(3))
            hold = parse_tuple_max(match.group(4))
            old_setup, old_hold = setups_by_pin.get(key, (-1.0, -1.0))
            setups_by_pin[key] = (max(old_setup, setup), max(old_hold, hold))

        setups = [
            (data, clk, setup, hold)
            for (data, clk), (setup, hold) in setups_by_pin.items()
        ]
        cells[instance] = CellInfo(cell_type, iopaths, setups)

    if top_part is None:
        raise ValueError(f"Unable to find top CELL block in SDF: {sdf_path}")

    in_edges: Dict[str, List[Tuple[str, float]]] = collections.defaultdict(list)
    out_edges: Dict[str, List[Tuple[str, float]]] = collections.defaultdict(list)
    for match in INTERCONNECT_RE.finditer(top_part):
        src = normalize_name(match.group(1))
        dst = normalize_name(match.group(2))
        delay = parse_pair_max(match.group(3), match.group(4))
        out_edges[src].append((dst, delay))
        in_edges[dst].append((src, delay))

    return cells, in_edges, out_edges


def clock_driver(
    pin: str, in_edges: Dict[str, List[Tuple[str, float]]]
) -> Optional[str]:
    drivers = in_edges.get(pin, [])
    if len(drivers) != 1:
        return None
    return drivers[0][0]


def analyze(
    cells: Dict[str, CellInfo],
    in_edges: Dict[str, List[Tuple[str, float]]],
    out_edges: Dict[str, List[Tuple[str, float]]],
    clock_pattern: str,
    period_ns: float,
) -> Tuple[List[EndpointResult], Dict[str, Tuple[str, Optional[str]]]]:
    endpoints: List[Tuple[str, str, str, float]] = []
    for instance, cell in cells.items():
        for data_pin, clk_pin, setup, _hold in cell.setups:
            driver = clock_driver(f"{instance}/{clk_pin}", in_edges)
            if driver is not None and clock_pattern in driver:
                endpoints.append((instance, data_pin, clk_pin, setup))

    # Sequential cell clock-to-output arcs are launch points for this domain.
    launch: Dict[str, float] = {}
    for instance, cell in cells.items():
        clk_pins = {clk_pin for (_data, clk_pin, _setup, _hold) in cell.setups}
        for src, dst, delay in cell.iopaths:
            if src not in clk_pins:
                continue
            driver = clock_driver(f"{instance}/{src}", in_edges)
            if driver is not None and clock_pattern in driver:
                pin = f"{instance}/{dst}"
                launch[pin] = max(launch.get(pin, 0.0), delay)

    # Combined data graph: net edges and non-clock cell arcs.
    adjacency: Dict[str, List[Tuple[str, float, str]]] = collections.defaultdict(
        list
    )
    for src, destinations in out_edges.items():
        for dst, delay in destinations:
            adjacency[src].append((dst, delay, "net"))

    for instance, cell in cells.items():
        clk_pins = {clk_pin for (_data, clk_pin, _setup, _hold) in cell.setups}
        for src, dst, delay in cell.iopaths:
            if src in clk_pins:
                continue
            adjacency[f"{instance}/{src}"].append(
                (f"{instance}/{dst}", delay, "cell")
            )

    # Restrict to nodes reachable from this clock domain's launch points.
    reachable = set(launch)
    stack = list(launch)
    while stack:
        node = stack.pop()
        for dst, _delay, _kind in adjacency.get(node, []):
            if dst not in reachable:
                reachable.add(dst)
                stack.append(dst)

    indegree: Dict[str, int] = collections.Counter()
    for src in reachable:
        for dst, _delay, _kind in adjacency.get(src, []):
            if dst in reachable:
                indegree[dst] += 1

    ready = collections.deque(
        node for node in reachable if indegree.get(node, 0) == 0
    )
    arrival: Dict[str, float] = {}
    predecessor: Dict[str, Tuple[str, str]] = {}

    for pin, delay in launch.items():
        if pin in reachable:
            arrival[pin] = delay
            predecessor[pin] = (pin, "__LAUNCH__")

    processed = 0
    while ready:
        node = ready.popleft()
        processed += 1
        node_arrival = arrival.get(node, float("-inf"))
        for dst, delay, kind in adjacency.get(node, []):
            if dst not in reachable:
                continue
            candidate = (
                node_arrival + delay
                if node_arrival > float("-inf")
                else float("-inf")
            )
            if candidate > arrival.get(dst, float("-inf")):
                arrival[dst] = candidate
                predecessor[dst] = (node, kind)
            indegree[dst] -= 1
            if indegree[dst] == 0:
                ready.append(dst)

    if processed != len(reachable):
        remaining = sum(1 for node in reachable if indegree.get(node, 0) > 0)
        sys.stderr.write(
            f"WARNING: {remaining} pins remained in combinational cycles and were ignored.\n"
        )

    results: List[EndpointResult] = []
    for instance, data_pin, _clk_pin, setup in endpoints:
        pin = f"{instance}/{data_pin}"
        data_arrival = arrival.get(pin)
        if data_arrival is None:
            continue
        path_delay = data_arrival + setup
        results.append(
            EndpointResult(
                slack=period_ns - path_delay,
                path_delay=path_delay,
                setup=setup,
                inst=instance,
                port=data_pin,
                pin=pin,
            )
        )

    results.sort(key=lambda result: result.slack)
    return results, predecessor


def trace_source(
    pin: str, predecessor: Dict[str, Tuple[str, str]]
) -> str:
    current = pin
    guard = 0
    while current in predecessor:
        node, kind = predecessor[current]
        if kind == "__LAUNCH__":
            return node
        current = node
        guard += 1
        if guard > 10000:
            return "?"
    return "?"


def module_name(instance: str) -> str:
    module = instance.rsplit(".", 1)[0] if "." in instance else instance
    for prefix in (
        "fpga_common_top_inst.cpu_inst.cpu_core.",
        "fpga_common_top_inst.cpu_inst.",
        "fpga_common_top_inst.",
    ):
        if module.startswith(prefix):
            return module[len(prefix) :]
    return module


def main() -> None:
    args = parse_args()
    sdf_path = args.sdf
    if not sdf_path.is_file():
        sys.stderr.write(f"ERROR: SDF file not found: {sdf_path}\n")
        raise SystemExit(1)

    cells, in_edges, out_edges = parse_sdf(sdf_path)
    results, predecessor = analyze(
        cells,
        in_edges,
        out_edges,
        args.clock_pattern,
        args.period_ns,
    )

    if not results:
        sys.stderr.write(
            f"ERROR: no timing endpoints found for clock pattern '{args.clock_pattern}'.\n"
        )
        raise SystemExit(1)

    worst = results[0]
    print(f"SDF: {sdf_path}")
    print(
        f"Clock pattern: '{args.clock_pattern}'  "
        f"Period: {args.period_ns:.3f} ns  "
        f"Endpoints: {len(results)}"
    )
    print(
        f"Worst path: delay={worst.path_delay:.3f} ns  "
        f"slack={worst.slack:.3f} ns  "
        f"Fmax={1000.0 / worst.path_delay:.2f} MHz"
    )
    print(f"  {worst.inst}/{worst.port}")

    print("\nSlack thresholds:")
    for threshold in sorted(args.thresholds):
        matching = [result for result in results if result.slack < threshold]
        unique_instances = {result.inst for result in matching}
        print(
            f"  slack < {threshold:4.2f} ns: "
            f"{len(matching):5d} endpoint pins / "
            f"{len(unique_instances):5d} unique endpoint cells"
        )
        if args.module_summary and matching:
            counts = collections.Counter(
                module_name(result.inst) for result in matching
            )
            for module, count in counts.most_common(10):
                print(f"      {count:4d}  {module}")

    filtered = results
    if args.slack_less_than is not None:
        filtered = [
            result for result in results if result.slack < args.slack_less_than
        ]

    print(f"\nRanked endpoint paths (showing {min(args.top, len(filtered))}):")
    for index, result in enumerate(filtered[: args.top], start=1):
        source = trace_source(result.pin, predecessor)
        print(
            f"{index:3d}  slack {result.slack:7.3f} ns  "
            f"delay {result.path_delay:7.3f} ns  "
            f"{source} -> {result.inst}/{result.port}"
        )


if __name__ == "__main__":
    main()
