"""Brings data/areas.json up to date from the game's own log: the campaign areas a character played since a time
(say, a league launch), with their area levels and the names the game shows.

    python tools/gen_areas.py "C:/.../Path of Exile 2/logs/Client.txt" "2026/12/11 16:00:00"          # shows changes
    python tools/gen_areas.py "C:/.../Path of Exile 2/logs/Client.txt" "2026/12/11 16:00:00" --write  # writes them

The time is local, as the log writes it. Only the "Generating level N area" lines and the "[SCENE] Set Source" line
after each are read; nothing else in the log (chat, names) is.

- An area already in the data takes the levels it was generated at (towns and trials keep none: their level follows
  the player's).
- An area of an act the data doesn't have yet (Acts 5 and 6 in 1.0) is added, with its name as the game shows it,
  towns marked, in the order of its id. An area of the acts the data has that it doesn't know is only listed, except
  the trials.
- Areas not played are left as they are, so play the whole campaign before running it.
"""

import json
import re
import sys
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "data" / "areas.json"
# Their level follows the player's: the data never has one.
TRIALS = {"g2_13", "g3_10", "g4_4_3"}
GEN = re.compile(r'^(\d{4}/\d\d/\d\d \d\d:\d\d:\d\d) .*Generating level (\d+) area "([^"]+)"')
SCENE = re.compile(r"^(\d{4}/\d\d/\d\d \d\d:\d\d:\d\d) .*\[SCENE\] Set Source \[([^\]]+)\]")


def played(log: str, since: str) -> dict:
    """Campaign area id -> (levels, name), in the order first played."""
    seen, pending = {}, None
    with open(log, "rb") as f:
        for raw in f:
            line = raw.decode("utf-8", "replace")
            m = GEN.match(line)
            if m:
                if m.group(1) < since or not re.match(r"(?i)^g\d_", m.group(3)):
                    pending = None
                    continue
                aid = m.group(3).lower()
                levels, name = seen.setdefault(aid, (set(), [None]))
                levels.add(int(m.group(2)))
                pending = aid
                continue
            m = SCENE.match(line)
            if m and pending and m.group(2) != "(null)":
                name = seen[pending][1]
                name[0] = name[0] or m.group(2)
                pending = None
    return {aid: (sorted(levels), name[0]) for aid, (levels, name) in seen.items()}


def order(area: dict) -> list:
    """g5_1, g5_town, g5_2, g5_3_1, ...: the town after the first area, as the data has Acts 1-4."""
    parts = re.findall(r"\d+|[a-z]+", area["id"][3:])
    return [(0, int(p)) if p.isdigit() else ((0, 1.5) if p == "town" else (1, p)) for p in parts]


def main() -> None:
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    log, since = sys.argv[1], sys.argv[2]
    raw = OUT.read_text(encoding="utf-8")
    data = json.loads(raw)
    areas = data["areas"]
    by_id = {a["id"]: a for a in areas}
    known_acts = {a["act"] for a in areas}
    changes = []
    for aid, (levels, name) in played(log, since).items():
        act = int(aid[1])
        town = aid.endswith("_town")
        a = by_id.get(aid)
        if a is None:
            if act in known_acts and aid not in TRIALS:
                changes.append(f"not in the data, left out: {aid} {levels} {name}")
                continue
            a = {"id": aid, "act": act, "name": (name or aid).removeprefix("The ") if aid in TRIALS else name or aid}
            if town:
                a["town"] = True
            end = next(i for i, x in enumerate(areas) if x["act"] > act)
            areas.insert(end, a)
            by_id[aid] = a
            changes.append(f"added {aid} {a['name']}")
        if town or aid in TRIALS:
            continue
        lo, hi = levels[0], levels[-1]
        if (a.get("levelMin"), a.get("levelMax")) != (lo, hi):
            changes.append(f"{aid}: {a.get('levelMin')}-{a.get('levelMax')} -> {lo}-{hi}")
            a["levelMin"], a["levelMax"] = lo, hi
    for act in sorted({a["act"] for a in areas} - known_acts):
        idx = [i for i, a in enumerate(areas) if a["act"] == act]
        areas[idx[0]:idx[-1] + 1] = sorted((areas[i] for i in idx), key=order)
    note = "Níveis da 1.0 e Atos 5–6 lidos do Client.txt do jogo."
    if changes and note not in data.get("_source", ""):
        data["_source"] = f"{data.get('_source', '')} {note}".strip()
    for c in changes:
        print(c)
    print(f"{len(changes)} changes")
    if "--write" in sys.argv:
        out = json.dumps(data, indent=1, ensure_ascii=False)
        OUT.write_text(out + ("\n" if raw.endswith("\n") else ""), encoding="utf-8", newline="\n")
        print(f"-> {OUT}")


if __name__ == "__main__":
    main()
