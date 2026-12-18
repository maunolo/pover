"""Rebuilds data/augments.json: every augment (runes, soul cores, idols...) with what it does on each kind of item,
from poe2db's Augment page. The price check uses it to price an item with other augments in its sockets.

    python tools/gen_augments.py              # downloads https://poe2db.tw/us/Augment (one request)
    python tools/gen_augments.py page.html    # or reads a saved copy

Each augment: {"name", "kind", "level", "effects": [{"on": "Martial Weapon", "lines": ["16% increased Physical
Damage"]}]}. "on" is poe2db's item group ("Martial Weapon", "Wand or Staff", "Armour", "Helmets", "Bows"...).
Bonded effects (they need a bond) are left out.
"""

import html
import json
import re
import sys
import urllib.request
from pathlib import Path

URL = "https://poe2db.tw/us/Augment"
OUT = Path(__file__).resolve().parent.parent / "data" / "augments.json"
KINDS = ["Rune", "Soul Core", "Idol", "Abyssal Eye", "Other"]


def kind_of(name: str) -> str:
    if "Rune" in name:
        return "Rune"
    if "Soul Core" in name or "Thesis" in name:
        return "Soul Core"
    if "Idol" in name:
        return "Idol"
    if name.endswith("Gaze"):
        return "Abyssal Eye"
    return "Other"


def text_of(fragment: str) -> str:
    text = re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", "", fragment))).strip()
    # The page fills the game's "an additional Arrow" template with a number: "1 additional Arrows".
    return re.sub(r"\b1 additional (\w+?)s\b", r"an additional \1", text)


def split_stats(effect: str) -> list[str]:
    """poe2db joins an effect's stats with ", ". A part with no number continues the previous stat ("Armour,
    Evasion and Energy Shield")."""
    lines: list[str] = []
    for part in effect.split(", "):
        if lines and re.search(r"\d", part) and re.search(r"\d", lines[-1]):
            lines.append(part)
        elif lines:
            lines[-1] += ", " + part
        else:
            lines.append(part)
    return lines


def parse(page: str) -> list[dict]:
    found: dict[str, dict] = {}
    for block in page.split('<div class="d-flex border-top rounded">')[1:]:
        m = re.search(r'<a class="whiteitem [^"]*"[^>]*href="[^"]+">([^<]+)</a>', block)
        if not m:
            continue
        name = html.unescape(m.group(1)).strip()
        if name in found:
            continue
        level = re.search(r'class="requirements">.*?Level (\d+)', block)
        effects = []
        for raw in re.findall(r'<div class="implicitMod">(.*?)</div>', block):
            on, sep, effect = text_of(raw).partition(": ")
            if sep and effect:
                effects.append({"on": on, "lines": split_stats(effect)})
        if effects:
            found[name] = {
                "name": name,
                "kind": kind_of(name),
                "level": int(level.group(1)) if level else None,
                "effects": effects,
            }
    return sorted(found.values(), key=lambda a: (KINDS.index(a["kind"]), a["name"]))


def main() -> None:
    if len(sys.argv) > 1:
        page = Path(sys.argv[1]).read_text(encoding="utf-8")
    else:
        req = urllib.request.Request(URL, headers={"User-Agent": "poe2-overlay"})
        with urllib.request.urlopen(req, timeout=60) as r:
            page = r.read().decode("utf-8")
    augments = parse(page)
    if len(augments) < 100:
        sys.exit(f"only {len(augments)} augments found: the page changed?")
    OUT.write_text(json.dumps(augments, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    groups = sorted({e["on"] for a in augments for e in a["effects"]})
    print(f"{len(augments)} augments -> {OUT}")
    print("item groups:", "; ".join(groups))


if __name__ == "__main__":
    main()
