#!/usr/bin/env python3
"""Regenerates data/base-stats.json: the defences, sockets and quality of the bases the Crafting page knows.

For every base of data/craft-mods.json, from the game's base item data as Path of Building ships it
(src/Data/Bases/*.lua):
- armour, evasion, energy shield and Runic Ward ("ward"), and a shield's block chance;
- how many augment sockets it can have ("sockets", the base's socket limit);
- the most quality it takes from currency ("quality": 20 on armour and weapons);
- a weapon's damage ("phys", "fire", "cold", "lightning", "chaos": [min, max]), critical hit chance ("crit", in
  percent) and attacks per second ("aps").

Only the values a base has are written. Bases without any (rings, amulets, jewels...) are left out.

Run it after gen_craft_mods.py (it reads that file's bases), then check the result with the tests:

    python tools/gen_base_stats.py
    cargo test -p pover-core craft

Options:
    --bases DIR   a Path of Building install's Data/Bases folder; default: download the files from Path of
                  Building's repository
    --craft FILE  default: data/craft-mods.json next to this script
    --out FILE    default: data/base-stats.json next to this script

Python 3.9+, standard library only.
"""

import argparse
import json
import os
import re
import sys
import urllib.request

UA = "Mozilla/5.0 (compatible; pover-data-tool)"
POB = "https://raw.githubusercontent.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/dev/src/Data/Bases/"
# The files with armour, off-hands and weapons: the bases with defences, sockets or quality.
FILES = ["body", "helmet", "gloves", "boots", "shield", "focus", "quiver", "axe", "bow", "claw", "crossbow",
         "dagger", "flail", "mace", "sceptre", "spear", "staff", "sword", "talisman", "traptool", "wand"]
# PoB's keys → ours.
DEFENCES = {"Armour": "armour", "Evasion": "evasion", "EnergyShield": "es", "Ward": "ward", "BlockChance": "block"}
# A weapon's damage types in PoB ("PhysicalMin", "PhysicalMax"...) → ours.
DAMAGE = {"Physical": "phys", "Fire": "fire", "Cold": "cold", "Lightning": "lightning", "Chaos": "chaos"}


def fetch(url):
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read().decode("utf-8")


def number(text):
    v = float(text)
    return int(v) if v == int(v) else v


def read_bases(text):
    """name → stats, from one Data/Bases file."""
    out = {}
    for block in re.split(r'\nitemBases\["', text)[1:]:
        name = re.search(r'\n\s*name = "((?:[^"\\]|\\.)*)",', block)
        if not name:
            continue
        stats = {}
        armour = re.search(r"\n\s*armour = \{([^}]*)\}", block)
        if armour:
            for key, value in re.findall(r"(\w+) = (-?[\d.]+)", armour.group(1)):
                if key in DEFENCES and float(value) > 0:
                    stats[DEFENCES[key]] = number(value)
        weapon = re.search(r"\n\s*weapon = \{([^}]*)\}", block)
        if weapon:
            values = dict(re.findall(r"(\w+) = (-?[\d.]+)", weapon.group(1)))
            for key, ours in DAMAGE.items():
                lo, hi = values.get(key + "Min"), values.get(key + "Max")
                if lo and hi and float(hi) > 0:
                    stats[ours] = [number(lo), number(hi)]
            if values.get("CritChanceBase"):
                stats["crit"] = number(values["CritChanceBase"])
            if values.get("AttackRateBase"):
                stats["aps"] = number(values["AttackRateBase"])
        sockets = re.search(r"\n\s*socketLimit = (\d+),", block)
        if sockets and int(sockets.group(1)) > 0:
            stats["sockets"] = int(sockets.group(1))
        quality = re.search(r"\n\s*quality = (\d+),", block)
        if quality and int(quality.group(1)) > 0:
            stats["quality"] = int(quality.group(1))
        out.setdefault(name.group(1), stats)
    return out


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--bases", help="a Path of Building install's Data/Bases folder; default: download the files")
    ap.add_argument("--craft", default=os.path.join(here, "..", "data", "craft-mods.json"))
    ap.add_argument("--out", default=os.path.join(here, "..", "data", "base-stats.json"))
    args = ap.parse_args()

    with open(args.craft, encoding="utf-8") as f:
        craft = json.load(f)
    wanted = sorted({b for k in craft["kinds"] for b in k["bases"]})

    pob = {}
    for name in FILES:
        if args.bases:
            path = os.path.join(args.bases, f"{name}.lua")
            if not os.path.exists(path):
                print(f"{name}.lua: not in {args.bases}", file=sys.stderr)
                continue
            with open(path, encoding="utf-8") as f:
                text = f.read()
        else:
            text = fetch(POB + f"{name}.lua")
        for base, stats in read_bases(text).items():
            pob.setdefault(base, stats)

    bases = {b: pob[b] for b in wanted if pob.get(b)}
    unknown = [b for b in wanted if b not in pob]
    source = "Path of Building Community (PoE2), src/Data/Bases" + (" (local copy)" if args.bases else " (dev branch)")
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        json.dump({"source": source, "bases": bases}, f, ensure_ascii=False, indent=1, sort_keys=True)
        f.write("\n")
    print(f"{len(bases)} bases with stats written; {len(wanted) - len(bases)} without "
          f"({len(unknown)} not in Path of Building's data)", file=sys.stderr)
    for b in unknown[:40]:
        print(f"  not in PoB: {b}", file=sys.stderr)


if __name__ == "__main__":
    main()
