"""Validate trial coverage and render the only performance table in the README."""
import argparse
import csv
import itertools
import json
from pathlib import Path
from statistics import median
from run import FIELDS, KEYS, METHODS, SEEDS, SIZES, WORK

ROOT = Path(__file__).resolve().parents[1]
BEGIN = "<!-- measured:begin -->"
END = "<!-- measured:end -->"


def table(directory):
    meta = json.loads((directory / "environment.json").read_text(encoding="utf8"))
    assert meta["sizes"] == list(SIZES) and meta["seeds"] == list(SEEDS)
    assert meta["block_rows"] == 128 and meta["queries_per_batch"] == 1024
    assert meta["profile"] == "release" and meta["workers"] == 54
    with (directory / "trials.csv").open(newline="", encoding="utf8") as f:
        reader = csv.DictReader(f)
        assert reader.fieldnames == FIELDS
        rows = [{k: int(v) if k not in ("method", "keys", "workload", "operation") else v
                 for k, v in row.items()} for row in reader]
    expected = set(itertools.product(METHODS, SIZES, KEYS, SEEDS, WORK))
    phases = {}
    for r in rows:
        case = (r["method"], r["rows"], r["keys"], r["seed"])
        expected.remove((*case, (r["workload"], r["operation"])))
        assert r["queries"] == meta["queries_per_batch"]
        assert r["elapsed_ns"] > 0 and 0 <= r["p50_ns"] <= r["p99_ns"] <= r["elapsed_ns"]
        assert r["build_ns"] > 0 and r["open_ns"] >= 0
        assert 0 < r["build_peak_bytes"] <= r["open_peak_bytes"] <= r["process_peak_bytes"]
        stats = tuple(r[k] for k in FIELDS[6:11])
        assert phases.setdefault(case, stats) == stats
    assert not expected, "incomplete experiment matrix"
    lines = ["| Rows | Method | Build ms | Open ms | Peak MiB | Point q/s | p50 µs | p99 µs | Range q/s |",
             "| ---: | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"]
    for n, method in itertools.product(SIZES, METHODS):
        subset = [r for r in rows if r["rows"] == n and r["method"] == method
                  and r["keys"] == "regular" and r["workload"] == "uniform"]
        points = [r for r in subset if r["operation"] == "point"]
        ranges = [r for r in subset if r["operation"] == "range16"]
        def metric(k, scale):
            return median(r[k] / scale for r in points)
        def rate(batch):
            return median(r["queries"] * 1e9 / r["elapsed_ns"] for r in batch)
        lines.append(f"| {n:,} | {method} | {metric('build_ns', 1e6):.2f} | "
                     f"{metric('open_ns', 1e6):.2f} | {metric('process_peak_bytes', 2**20):.2f} | "
                     f"{rate(points):,.0f} | {metric('p50_ns', 1e3):.2f} | "
                     f"{metric('p99_ns', 1e3):.2f} | {rate(ranges):,.0f} |")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--write", action="store_true")
    parser.add_argument("--results", type=Path, default=ROOT / "benchmarks/results")
    args = parser.parse_args()
    path = ROOT / "README.md"
    source = path.read_text(encoding="utf8")
    assert source.count(BEGIN) == source.count(END) == 1
    prefix, middle = source.split(BEGIN)
    old, suffix = middle.split(END)
    new = "\n\n" + table(args.results) + "\n\n"
    if args.write:
        path.write_text(prefix + BEGIN + new + END + suffix, encoding="utf8")
    elif old != new:
        raise SystemExit("README measurements differ from committed trials")
    print("Trial matrix and README measurements agree")


if __name__ == "__main__":
    main()
