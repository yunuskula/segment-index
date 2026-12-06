"""Run isolated release-mode trials with native process high-water memory readings."""
import argparse
import csv
import ctypes
import itertools
import json
import os
import platform
import random
import subprocess
import sys
import tempfile
from pathlib import Path

FIELDS = ("method rows keys seed workload operation build_ns open_ns build_peak_bytes "
          "open_peak_bytes process_peak_bytes queries elapsed_ns p50_ns p99_ns").split()
SIZES = (4096, 65536, 524288)
SEEDS = (17, 41, 73)
METHODS = ("sparse", "flat", "btree")
KEYS = ("regular", "clustered")
WORK = list(itertools.product(("uniform", "hot"), ("point", "range16")))


def peak(pid):
    if sys.platform.startswith("linux"):
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return int(line.split()[1]) * 1024
        raise RuntimeError("VmHWM unavailable")
    if sys.platform != "win32":
        raise RuntimeError("peak memory sampler supports Windows and Linux")
    from ctypes import wintypes as w

    class Counters(ctypes.Structure):
        _fields_ = [("cb", w.DWORD), ("faults", w.DWORD)] + [
            (name, ctypes.c_size_t) for name in
            "peak_ws ws peak_page page peak_nonpage nonpage pagefile peak_pagefile".split()
        ]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
    kernel.OpenProcess.restype = w.HANDLE
    kernel.CloseHandle.argtypes = [w.HANDLE]
    psapi.GetProcessMemoryInfo.argtypes = [w.HANDLE, ctypes.POINTER(Counters), w.DWORD]
    handle = kernel.OpenProcess(0x0400 | 0x0010, False, pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        info = Counters()
        info.cb = ctypes.sizeof(info)
        if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(info), info.cb):
            raise ctypes.WinError(ctypes.get_last_error())
        return info.peak_ws
    finally:
        kernel.CloseHandle(handle)


def trial(binary, case, queries):
    method, n, keys, seed = case
    with tempfile.TemporaryDirectory() as temp:
        args = [binary, method, str(n), keys, str(seed), str(queries), Path(temp) / "index"]
        with subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              text=True) as p:
            times, memory, samples = {}, {}, []
            try:
                for line in p.stdout:
                    kind, *fields = line.split()
                    if kind == "phase":
                        label, ns = fields
                        times[label] = int(ns)
                        memory[label] = peak(p.pid)
                        p.stdin.write("ok\n")
                        p.stdin.flush()
                    elif kind == "stats":
                        samples.append(list(map(int, fields)))
                    else:
                        raise RuntimeError(line)
            finally:
                if "queries" not in times:
                    p.kill()
            if p.wait() or len(samples) != len(WORK):
                raise RuntimeError(f"incomplete worker {case}")
    return [[*case, *work, times["build"], times["open"], memory["build"],
             memory["open"], memory["queries"], *stats]
            for work, stats in zip(WORK, samples, strict=True)]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    dest = args.destination
    dest.mkdir(parents=True, exist_ok=True)
    sizes = SIZES if not args.smoke else SIZES[:1]
    seeds = SEEDS if not args.smoke else SEEDS[:1]
    queries = 1024 if not args.smoke else 32
    cases = list(itertools.product(METHODS, sizes, KEYS, seeds))
    random.Random(251).shuffle(cases)
    rows = []
    for case in cases:
        rows.extend(trial(args.binary.resolve(), case, queries))
    with (dest / "trials.csv").open("w", newline="", encoding="utf8") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(FIELDS)
        writer.writerows(rows)
    meta = {"system": platform.system(), "release": platform.release(),
            "machine": platform.machine(), "processor": platform.processor(),
            "logical_cpus": os.cpu_count(), "python": platform.python_version(),
            "rustc": subprocess.check_output(["rustc", "-Vv"], text=True).splitlines(),
            "block_rows": 128, "shuffle_seed": 251, "queries_per_batch": queries,
            "sizes": sizes, "seeds": seeds, "workers": len(cases), "profile": "release"}
    (dest / "environment.json").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf8")
    print(f"{len(rows)} measurements from {len(cases)} workers")


if __name__ == "__main__":
    main()
