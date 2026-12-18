"""Scoreboard of a benchmark run's reviews: every page group's score, bug count and top improvements.

    python bench/scores.py <run folder> [<earlier run folder> ...]

Reads <run>/reviews/*.json (written by the ux-reviewer agent) and prints one line per page group, with the score of
the same group in the earlier runs given (to see progress), then the bugs in full. Exit code 1 while any page is
under 9 or has a bug.
"""

import json
import sys
from pathlib import Path


def load(run: Path) -> dict:
    pages = {}
    for f in sorted((run / "reviews").glob("*.json")):
        try:
            data = json.loads(f.read_text(encoding="utf-8-sig"))
        except (OSError, ValueError) as err:
            print(f"! {f}: {err}")
            continue
        for p in data.get("pages", []):
            pages[p["group"]] = p
    return pages


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    runs = [Path(a) for a in sys.argv[1:]]
    if not runs:
        print(__doc__)
        return 2
    now = load(runs[0])
    before = [load(r) for r in runs[1:]]
    done = True
    print(f"{'page':<16} {'score':>5}  {'bugs':>4}  history")
    for group in sorted(now):
        p = now[group]
        bugs = p.get("bugs", [])
        history = " ".join(f"{b[group]['score']:.1f}" if group in b else "-" for b in reversed(before))
        mark = "ok" if p["score"] >= 9 and not bugs else ".."
        done &= mark == "ok"
        print(f"{group:<16} {p['score']:>5.1f}  {len(bugs):>4}  {history}  {mark}")
    print()
    for group in sorted(now):
        for b in now[group].get("bugs", []):
            print(f"[{group}] {b.get('severity', '?')}: {b.get('screenshot', '')} {b.get('where', '')}: {b.get('what', '')}")
    return 0 if done else 1


if __name__ == "__main__":
    sys.exit(main())
