"""The memory side of the UX benchmark: what each scenario's Pover held when its screenshot was taken.

    python bench/memory.py <run> [<earlier run>]

A run is a folder under %LOCALAPPDATA%\\pover-bench\\runs (or a full path). Each scenario wrote <id>.mem.json
(crates/pover/src/memory.rs): Rust's heap now and at most, Pover's private bytes and working set, and the most the
Path of Building workers held. With an earlier run, each number is followed by its change.

Run it on a build close to release: `cargo build --profile bench-mem`, then
`bench\\run.ps1 -Exe target\\bench-mem\\pover.exe -Run <name>` (debug builds keep far more in the heap).
"""

import json
import os
import sys
from pathlib import Path

MB = 1024 * 1024


def run_dir(name):
    p = Path(name)
    if p.is_dir():
        return p
    return Path(os.environ["LOCALAPPDATA"]) / "pover-bench" / "runs" / name


def load(name):
    out = {}
    for f in sorted(run_dir(name).glob("*.mem.json")):
        d = json.loads(f.read_text(encoding="utf-8"))
        workers = d.get("workers") or []
        out[f.name[: -len(".mem.json")]] = {
            "heap": d["heap_live"] / MB,
            "heap peak": d["heap_peak"] / MB,
            "private": d["pover"]["private"] / MB,
            "working set": d["pover"]["working_set"] / MB,
            "PoB": sum(w["private"] for w in workers) / MB,
            "all, at most": d["private_total_max"] / MB,
        }
    return out


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return
    now = load(sys.argv[1])
    before = load(sys.argv[2]) if len(sys.argv) > 2 else {}
    if not now:
        print("no <id>.mem.json in", run_dir(sys.argv[1]))
        return
    cols = ["heap", "heap peak", "private", "working set", "PoB", "all, at most"]
    head = f"{'scenario':<26}" + "".join(f"{c:>22}" for c in cols)
    print(head.replace("scenario", "MB      ", 1))
    totals = {c: [] for c in cols}
    for sid in sorted(now):
        row = f"{sid:<26}"
        for c in cols:
            v = now[sid][c]
            totals[c].append(v)
            was = before.get(sid, {}).get(c)
            cell = f"{v:8.1f}" + (f" ({v - was:+7.1f})" if was is not None else " " * 10)
            row += f"{cell:>22}"
        print(row)
    n = len(now)
    row = f"{'average':<26}"
    for c in cols:
        avg = sum(totals[c]) / n
        olds = [before[s][c] for s in now if s in before]
        cell = f"{avg:8.1f}" + (f" ({avg - sum(olds) / len(olds):+7.1f})" if olds and len(olds) == n else " " * 10)
        row += f"{cell:>22}"
    print(row)


if __name__ == "__main__":
    main()
