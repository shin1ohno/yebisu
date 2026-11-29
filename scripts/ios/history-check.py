#!/usr/bin/env python3
"""Validate the iPad evidence bundle of the terminal scrollback ship gate.

The gate (docs/scrollback.md): four attached panes at 200 columns, each
filled to a full 50,000-row local history while its connection is kept, measured
full (rows, markers, memory), then 20 tab returns. The bundle is
written by the operator from physical-device observations (Instruments,
devicectl, the app's own marker readout). This script measures nothing: it
checks that the bundle is complete, names the build under test, and meets the
gate. A missing or ill-typed field fails; nothing defaults to zero.

    python3 scripts/ios/history-check.py BUNDLE.json --app-sha SHA [--fork-sha SHA]

Exit 0: the bundle passes. Exit 1: it does not (the reason is printed).
Exit 2: usage.
"""
import argparse
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[2]
SCHEMA = 2
BUNDLE_ID = "com.shin1ohno.yebisu"
# The owner's ship condition: the peak may exceed the pre-history baseline of
# the same app by at most 1 GiB, in one metric.
LIMIT_BYTES = 1_073_741_824
# The gate's fixture and return count.
PANES = 4
COLUMNS = 200
FILLED_ROWS = 50_000
MIN_RETURNS = 20
# A tab return replays this many history rows (the attach request, C).
RETURN_ROWS = 10_000
# Allocator noise allowed between the early and the late returns; growth past
# it is a leak (`docs/scrollback.md`: a proposal, not an owner decision).
GROWTH_TOLERANCE_BYTES = 16 * 1024 * 1024
# Returns per window of the early/late median comparison.
WINDOW = 5
SHA = re.compile(r"[0-9a-f]{40}\Z")


def need(parent, key, where):
    if not isinstance(parent, dict) or key not in parent:
        raise ValueError(f"missing {where}{key}")
    return parent[key]


def section(parent, key, where=""):
    value = need(parent, key, where)
    if not isinstance(value, dict):
        raise ValueError(f"{where}{key} is not an object")
    return value


def text(parent, key, where):
    value = need(parent, key, where)
    if not isinstance(value, str) or not value.strip():
        raise ValueError(f"{where}{key} is empty")
    return value


def integer(parent, key, where, minimum=0):
    value = need(parent, key, where)
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"{where}{key} is not an integer")
    if value < minimum:
        raise ValueError(f"{where}{key} is below {minimum}")
    return value


def flag(parent, key, where, expected):
    value = need(parent, key, where)
    if not isinstance(value, bool):
        raise ValueError(f"{where}{key} is not a boolean")
    if value != expected:
        raise ValueError(f"{where}{key} is {value}")


def revision(parent, key, where, expected):
    value = text(parent, key, where)
    if not SHA.fullmatch(value):
        raise ValueError(f"{where}{key} is not a 40-character revision")
    if value != expected:
        raise ValueError(f"{where}{key} {value} is not the build under test {expected}")


def check_identity(bundle, app_sha, fork_sha):
    if need(bundle, "schema", "") != SCHEMA:
        raise ValueError(f"schema is not {SCHEMA}")
    device = section(bundle, "device")
    if text(device, "kind", "device.") != "physical":
        raise ValueError("device.kind is not physical: a Simulator is not the gate")
    for key in ("name", "model", "os"):
        text(device, key, "device.")
    app = section(bundle, "app")
    if text(app, "bundle_id", "app.") != BUNDLE_ID:
        raise ValueError(f"app.bundle_id is not {BUNDLE_ID}")
    revision(app, "git_sha", "app.", app_sha)
    revision(section(bundle, "fork"), "revision", "fork.", fork_sha)
    host = section(bundle, "host")
    text(host, "name", "host.")
    value = need(host, "history_mb", "host.")
    if isinstance(value, bool) or not isinstance(value, (int, float)) or value <= 0:
        raise ValueError("host.history_mb is not a positive number")


def check_scenario(bundle):
    scenario = section(bundle, "scenario")
    for key, expected in (("panes", PANES), ("columns", COLUMNS), ("filled_rows", FILLED_ROWS)):
        if integer(scenario, key, "scenario.") != expected:
            raise ValueError(f"scenario.{key} is not {expected}")


def check_fill(bundle):
    """The four panes were filled to the B cap while attached, and measured full."""
    fill = section(bundle, "fill")
    flag(fill, "connection_kept", "fill.", True)
    memory = integer(fill, "memory_bytes", "fill.", 1)
    panes = need(fill, "panes", "fill.")
    if not isinstance(panes, list) or len(panes) != PANES:
        raise ValueError(f"fill.panes does not list the {PANES} measured panes")
    terminals = set()
    for number, pane in enumerate(panes, 1):
        where = f"fill.panes[{number}]."
        if not isinstance(pane, dict):
            raise ValueError(f"{where[:-1]} is not an object")
        terminals.add(text(pane, "terminal", where))
        if integer(pane, "columns", where, 1) != COLUMNS:
            raise ValueError(f"{where}columns is not {COLUMNS}")
        if integer(pane, "history_rows", where, 1) != FILLED_ROWS:
            raise ValueError(f"{where}history_rows is not {FILLED_ROWS}: the pane was not measured full")
        for side in ("oldest", "newest"):
            expected = text(pane, side + "_expected", where)
            if text(pane, side + "_seen", where) != expected:
                raise ValueError(f"{where}{side}_seen is not {expected}")
        flag(pane, "contiguous", where, True)
        if integer(pane, "duplicates", where) != 0:
            raise ValueError(f"{where}a marker was replayed twice")
    if len(terminals) != PANES:
        raise ValueError("fill.panes measures the same terminal twice")
    return memory


def check_memory(bundle, filled):
    memory = section(bundle, "memory")
    text(memory, "metric", "memory.")
    text(memory, "tool", "memory.")
    integer(memory, "arm64_cell_bytes", "memory.", 1)
    integer(memory, "arm64_row_bytes", "memory.", 1)
    baseline = integer(memory, "baseline_bytes", "memory.", 1)
    peak = integer(memory, "peak_bytes", "memory.", 1)
    if peak < baseline:
        raise ValueError("memory.peak_bytes is below memory.baseline_bytes")
    if peak - baseline > LIMIT_BYTES:
        raise ValueError(f"memory grew by {peak - baseline} bytes, over {LIMIT_BYTES}")
    if filled < baseline:
        raise ValueError("fill.memory_bytes is below memory.baseline_bytes")
    if filled > peak:
        raise ValueError("fill.memory_bytes is above memory.peak_bytes")
    return peak


def check_returns(bundle, peak):
    returns = need(bundle, "returns", "")
    if not isinstance(returns, list) or len(returns) < MIN_RETURNS:
        raise ValueError(f"fewer than {MIN_RETURNS} tab returns")
    for number, sample in enumerate(returns, 1):
        where = f"returns[{number}]."
        if integer(sample, "index", where, 1) != number:
            raise ValueError(f"{where}index is out of order")
        if integer(sample, "history_rows", where, 1) < RETURN_ROWS:
            raise ValueError(f"{where}history_rows is below the {RETURN_ROWS} rows a return replays")
        integer(sample, "memory_bytes", where, 1)
        integer(sample, "transfer_bytes", where, 1)
        flag(sample, "markers_ok", where, True)
        if sample["memory_bytes"] > peak:
            raise ValueError(f"{where}memory_bytes is above memory.peak_bytes")
    if len({sample["history_rows"] for sample in returns}) != 1:
        raise ValueError("returns compare different history sizes, not like for like")
    check_stable([sample["memory_bytes"] for sample in returns])
    return sum(sample["transfer_bytes"] for sample in returns)


def median(values):
    ordered = sorted(values)
    return ordered[len(ordered) // 2]


def check_stable(memory):
    """Returns of one full history must not keep raising memory.

    Two readings of the same series: the late half's peak against the early
    half's, and the median of the last WINDOW returns against the first
    WINDOW (an early spike cannot hide a later rise).
    """
    half = len(memory) // 2
    peak_growth = max(memory[half:]) - max(memory[:half])
    median_growth = median(memory[-WINDOW:]) - median(memory[:WINDOW])
    growth = max(peak_growth, median_growth)
    if growth > GROWTH_TOLERANCE_BYTES:
        raise ValueError(f"memory kept growing across returns by {growth} bytes")


def check_markers(bundle):
    markers = section(bundle, "markers")
    for side in ("oldest", "newest"):
        expected = text(markers, side + "_expected", "markers.")
        if text(markers, side + "_seen", "markers.") != expected:
            raise ValueError(f"markers.{side}_seen is not {expected}")
    flag(markers, "contiguous", "markers.", True)
    if integer(markers, "duplicates", "markers.") != 0:
        raise ValueError("a marker was replayed twice")


def check_transfer(bundle, returned):
    transfer = section(bundle, "transfer")
    integer(transfer, "attaches", "transfer.", MIN_RETURNS)
    if integer(transfer, "total_bytes", "transfer.", 1) < returned:
        raise ValueError("transfer.total_bytes is below the sum of the returns")


def check_crash(bundle):
    crash = section(bundle, "crash")
    flag(crash, "terminated", "crash.", False)
    flag(crash, "jetsam", "crash.", False)
    if integer(crash, "crash_reports", "crash.") != 0:
        raise ValueError("the device holds a crash report of the run")


def validate(bundle, app_sha, fork_sha):
    """Raises ValueError naming the first thing the bundle gets wrong."""
    check_identity(bundle, app_sha, fork_sha)
    check_scenario(bundle)
    filled = check_fill(bundle)
    peak = check_memory(bundle, filled)
    returned = check_returns(bundle, peak)
    check_markers(bundle)
    check_transfer(bundle, returned)
    check_crash(bundle)
    memory = bundle["memory"]
    return memory["peak_bytes"] - memory["baseline_bytes"]


def pinned_fork():
    sys.path.insert(0, str(ROOT / "scripts"))
    from fork_manifest import fork_dependencies

    revisions = {dep.get("rev") for dep in fork_dependencies((ROOT / "Cargo.toml").read_text())}
    if len(revisions) != 1:
        raise ValueError("the fork dependencies do not share one revision")
    return revisions.pop()


def refuse_constant(name):
    raise ValueError(f"{name} is not a measurement")


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("bundle", type=Path)
    parser.add_argument("--app-sha", required=True)
    parser.add_argument("--fork-sha")
    args = parser.parse_args(argv[1:])
    try:
        bundle = json.loads(args.bundle.read_text(), parse_constant=refuse_constant)
        increase = validate(bundle, args.app_sha, args.fork_sha or pinned_fork())
    except (OSError, ValueError) as error:
        print(f"history evidence rejected: {error}", file=sys.stderr)
        return 1
    print(f"history evidence accepted: peak {increase} bytes over baseline")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
