#!/usr/bin/env python3
"""Regenerates data/item-mods.json, the item types and modifiers of the Regex -> Builder page, from poe2db.tw.

Run it before each league launch (and after big patches), then check the result with the tests:

    python tools/gen_item_mods.py
    cargo test -p pover-core item_search

What it does:
1. Reads https://poe2db.tw/us/Modifiers for every item class page with a modifier calculator. Attribute variants
   (Boots_str, Boots_dex...) are merged into one type; jewels become "Jewels" and "Time-Lost Jewels".
2. Per class it keeps the searchable modifiers (prefixes and suffixes, desecrated and essence modifiers) and every
   other line an item of that class can show (implicits, corruptions, runes and soul cores, properties, base names):
   the search snippets, computed by the app, must not match those.
3. Skips classes with no base on the trade site (in the game files, not in the game yet). They join on their own
   once released. Classes in UPCOMING are kept anyway (announced for the next league) and marked "upcoming", which
   the builder shows; the mark goes away on the first run after their release. Classes in LEFT_OUT (Claws,
   Flails, One and Two Hand Axes: not coming in 1.0) are left out altogether.
4. Checks the texts against the trade site stat list and prints the ones it does not know. Most are another
   wording of a value ("Loads # additional bolts" for "Loads an additional bolt"); a new league can rename stats.
5. Prints item classes it has no name and group for: add them to TYPES below (they still work, under "Other").

Options:
    --trade DIR   folder with trade-stats.json and trade-items.json (the app's cache folder); default: download them
    --cache DIR   where downloaded pages are kept between runs (default: a temp folder)
    --max-age H   hours a kept page stays good (default 12): a run on league day never reuses older pages
    --out FILE    default: data/item-mods.json next to this script

Only public pages are read, one every 1.5 s, with a generic User-Agent. Python 3.9+, standard library only.
"""

import argparse
import glob
import html
import json
import os
import re
import sys
import tempfile
import time
import urllib.request

UA = "Mozilla/5.0 (compatible; pover-data-tool)"
# Seconds a kept page stays good (--max-age).
MAX_AGE = 12 * 3600
POE2DB = "https://poe2db.tw/us/"
TRADE = "https://www.pathofexile.com/api/trade2/data/"

# Item class (as on the "Item Class:" line) -> (id, name shown, group). Order here is the order on the page.
TYPES = [
    ("Helmets", "helmets", "Helmets", "Armour"),
    ("Body Armours", "body", "Body Armours", "Armour"),
    ("Gloves", "gloves", "Gloves", "Armour"),
    ("Boots", "boots", "Boots", "Armour"),
    ("Shields", "shields", "Shields", "Off-hand"),
    # 1.0 split Shields into these three (all still Shields).
    ("Tower Shields", "towershields", "Tower Shields", "Off-hand"),
    ("Crest Shields", "crestshields", "Crest Shields", "Off-hand"),
    ("Targes", "targes", "Targes", "Off-hand"),
    ("Bucklers", "bucklers", "Bucklers", "Off-hand"),
    ("Foci", "foci", "Foci", "Off-hand"),
    ("Quivers", "quivers", "Quivers", "Off-hand"),
    ("Amulets", "amulets", "Amulets", "Jewellery"),
    ("Rings", "rings", "Rings", "Jewellery"),
    ("Belts", "belts", "Belts", "Jewellery"),
    ("Bows", "bows", "Bows", "Weapons"),
    ("Crossbows", "crossbows", "Crossbows", "Weapons"),
    ("Quarterstaves", "quarterstaves", "Quarterstaves", "Weapons"),
    ("Spears", "spears", "Spears", "Weapons"),
    ("One Hand Maces", "mace1", "One Hand Maces", "Weapons"),
    ("Two Hand Maces", "mace2", "Two Hand Maces", "Weapons"),
    ("Talismans", "talismans", "Talismans", "Weapons"),
    ("Wands", "wands", "Wands", "Weapons"),
    ("Staves", "staves", "Staves", "Weapons"),
    ("Sceptres", "sceptres", "Sceptres", "Weapons"),
    ("One Hand Swords", "sword1", "One Hand Swords", "Weapons"),
    ("Two Hand Swords", "sword2", "Two Hand Swords", "Weapons"),
    ("Daggers", "daggers", "Daggers", "Weapons"),
    ("Traps", "traps", "Traps", "Weapons"),
    ("Jewels", "jewels", "Jewels", "Jewels & flasks"),
    ("Time-Lost Jewels", "timelost", "Time-Lost Jewels", "Jewels & flasks"),
    ("Life Flasks", "lifeflasks", "Life Flasks", "Jewels & flasks"),
    ("Mana Flasks", "manaflasks", "Mana Flasks", "Jewels & flasks"),
    ("Charms", "charms", "Charms", "Jewels & flasks"),
]

# Item classes kept before the trade site has their bases: announced for the next league.
UPCOMING = {"Traps"}

# Item classes in the game files that are not in the game and not coming in 1.0: left out, also from "classes".
LEFT_OUT = {"Claws", "Flails", "One Hand Axes", "Two Hand Axes"}

# Every other item class the game has, so a type's "Item Class" snippet is told apart from them. Classes found on
# poe2db are added on their own.
OTHER_CLASSES = [
    "Fishing Rods", "Stackable Currency", "Skill Gems", "Support Gems", "Uncut Skill Gems", "Uncut Support Gems",
    "Uncut Spirit Gems", "Meta Skill Gem", "Waystones", "Tablet", "Map Fragments", "Misc Map Items", "Pinnacle Keys",
    "Vault Keys", "Trial Coins", "Inscribed Ultimatum", "Relics", "Quest Items", "Incubators", "Expedition Logbooks",
    "Socketable", "Omen", "Breachstones", "Wombgifts", "Hideout Doodads", "Microtransactions", "Atlas Upgrade Items",
]

# Lines any item may show besides its modifiers ("#" = a number).
COMMON = [
    "Rarity: Normal", "Rarity: Magic", "Rarity: Rare", "Rarity: Unique", "Item Level: #", "Quality: +#%",
    "Requires: Level #, # Str, # Dex, # Int", "Requires: Level #", "Sockets: S S S", "Corrupted", "Mirrored",
    "Unidentified", "Unmodifiable", "Fractured Item", "Note: ~price # divine", "Note: ~b/o # exalted",
    "Armour: #", "Evasion Rating: #", "Energy Shield: #", "Block chance: #%", "Spirit: #", "Runic Ward: #",
    "Physical Damage: #-#", "Elemental Damage: #-#, #-#, #-#", "Chaos Damage: #-#", "Lightning Damage: #-#",
    "Fire Damage: #-#", "Cold Damage: #-#", "Critical Hit Chance: #%", "Attacks per Second: #", "Reload Time: #",
    "Charm Slots: #", "Limited to: #", "Radius: Small", "Radius: Medium", "Radius: Large", "Radius: Very Large",
    "Recovers # Life over # Seconds", "Recovers # Mana over # Seconds", "Consumes # of # Charges on use",
    "Currently has # Charges", "Lasts # Seconds", "Stack Size: #/#",
    "Right click to drink. Can only hold charges while in belt. Refill at Wells or by killing monsters.",
    "Used automatically when condition is met. Can only hold charges while in belt. Refill at Wells or by killing "
    "monsters.",
    "Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.",
    "Grants Skill: Level # Skill",
]

# Modifier groups of a page that can be searched for, and the ones that are only "other lines".
SEARCHABLE = [("normal", "n"), ("desecrated", "d"), ("essence", "e"), ("perfect_essence", "e")]
OTHER_GROUPS = ["corrupted", "corruption_upgrade", "socketable", "bonded", "chronomancy"]

VAL = "\x01"
# A rolled value or range; a sign before it stays ("-#% to Chaos Resistance").
NUM = r"\(\s*-?\d+(?:\.\d+)?\s*-\s*-?\d+(?:\.\d+)?\s*\)|\d+(?:\.\d+)?"


def fetch(url, path=None, delay=1.5):
    if path and os.path.exists(path) and os.path.getsize(path) > 0 and time.time() - os.path.getmtime(path) < MAX_AGE:
        with open(path, encoding="utf-8") as f:
            return f.read()
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        text = r.read().decode("utf-8")
    time.sleep(delay)
    if path:
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
    return text


def strip(s):
    s = re.sub(r'<span class="ndash">[^<]*</span>', "-", s)
    # Rolled values are marked so only they become "#"; constants such as "within 2m" stay.
    s = re.sub(r"<span class='mod-value'>(.*?)</span>", lambda m: VAL + m.group(1) + VAL, s)
    s = s.replace("<br/>", "\n").replace("<br>", "\n")
    s = re.sub(r"<[^>]+>", "", s)
    return html.unescape(s)


def norm(line, all_numbers=False):
    """Rolled values (every number with `all_numbers`) become "#". Returns (text, has_decimal)."""
    line = line.replace("—", "-").replace("–", "-").replace("�", "-")
    vals = re.findall(VAL + "(.*?)" + VAL, line)
    dec = any(re.search(r"\d\.\d", v) for v in vals)
    line = re.sub(VAL + "(.*?)" + VAL, lambda m: re.sub(NUM, "#", m.group(1)), line)
    if all_numbers:
        line = re.sub(r"\d+(?:\.\d+)?", "#", line)
    return re.sub(r"\s+", " ", line).strip(), dec


def mod_lines(rows):
    for m in rows or []:
        for l in strip(m.get("str", "")).split("\n"):
            if l.strip():
                yield norm(l)


def mods_view(page):
    i = page.index("new ModsView(") + len("new ModsView(")
    obj, _ = json.JSONDecoder().raw_decode(page[i:])
    return obj


def trade_key(t):
    t = t.replace(" (Local)", "").replace("+#", "#").replace("-#", "#")
    t = t.replace(" reduced ", " increased ").replace(" less ", " more ").replace("metres", "metre")
    return t.lower()


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--trade", help="folder with trade-stats.json and trade-items.json")
    ap.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "pover-poe2db"))
    ap.add_argument("--out", default=os.path.join(here, "..", "data", "item-mods.json"))
    ap.add_argument("--max-age", type=float, default=12, help="hours a kept page stays good")
    args = ap.parse_args()
    global MAX_AGE
    MAX_AGE = args.max_age * 3600
    os.makedirs(args.cache, exist_ok=True)

    def trade_file(name):
        if args.trade:
            with open(os.path.join(args.trade, f"trade-{name}.json"), encoding="utf-8") as f:
                return json.load(f)
        return json.loads(fetch(TRADE + name, os.path.join(args.cache, f"trade-{name}.json"), delay=0.5))

    stats = trade_file("stats")
    trade_texts = {trade_key(part) for g in stats["result"] for e in g["entries"] for part in e["text"].split("\n")}
    trade_bases = {e.get("type") for g in trade_file("items")["result"] for e in g["entries"]}

    index = fetch(POE2DB + "Modifiers", os.path.join(args.cache, "Modifiers.html"))
    names = sorted(set(re.findall(r'href="/us/([^"#]+)#ModifiersCalc"', index)))
    print(f"{len(names)} class pages", file=sys.stderr)

    # Item class -> merged data of its pages.
    found = {}
    for name in names:
        page = fetch(POE2DB + name, os.path.join(args.cache, f"{name}.html"))
        if "new ModsView(" not in page:
            print(f"! {name}: no modifier data", file=sys.stderr)
            continue
        obj = mods_view(page)
        opt = obj.get("opt") or {}
        cls = strip(obj["baseitem"].get("link_name", "")).strip()
        if opt.get("ItemClassesCode") == "Jewel":
            cls = "Time-Lost Jewels" if cls.startswith("Time-Lost") else "Jewels"
        t = found.setdefault(cls, {"mods": {}, "other": set(), "bases": set(), "decimals": set()})
        for grp, src in SEARCHABLE:
            for text, dec in mod_lines(obj.get(grp)):
                if dec:
                    t["decimals"].add(text)
                if src == "n" or text not in t["mods"]:
                    t["mods"][text] = src
        for grp in OTHER_GROUPS:
            t["other"].update(text for text, _ in mod_lines(obj.get(grp)))
        # Base items only: the anointment and unique lists on the page are not on these items.
        panes = re.split(r'(?=<div id="[^"]*" class="tab-pane)', page)
        bases_html = "".join(p for p in panes if re.match(r'<div id="\w*(?:Base)?Item"', p))
        for x in re.findall(r'<div class="implicitMod">(.*?)</div>', bases_html):
            t["other"].update(norm(l, True)[0] for l in strip(x).split("\n") if l.strip())
        for x in re.findall(r'<div class="property">(.*?)</div>', bases_html):
            t["other"].add(norm(strip(x), True)[0])
        for x in re.findall(r'<a class="whiteitem [^"]*"[^>]*>([^<]+)</a>', bases_html):
            t["bases"].add(html.unescape(x).strip())
        if cls.endswith("Jewels"):
            t["bases"].add(strip(obj["baseitem"].get("link_name", "")).strip())

    known = {c: (i, tid, name, group) for i, (c, tid, name, group) in enumerate(TYPES)}
    out_types, decimals, report = [], set(), []
    for cls in sorted(found, key=lambda c: (known.get(c, (len(TYPES),))[0], c)):
        if cls in LEFT_OUT:
            continue
        t = found[cls]
        upcoming = not t["bases"] & trade_bases
        if upcoming and cls not in UPCOMING:
            report.append(f"skipped {cls}: no base on the trade site (not released?)")
            continue
        if upcoming:
            report.append(f"kept {cls} before its release (UPCOMING): its modifiers may change at launch")
        if cls not in known:
            report.append(f"NEW item class {cls!r}: listed under Other; add it to TYPES")
        _, tid, name, group = known.get(cls, (0, re.sub(r"[^a-z0-9]+", "", cls.lower()), cls, "Other"))
        mods, other = t["mods"], t["other"] | t["bases"]
        for text, src in list(mods.items()):
            if "[" in text:
                del mods[text]  # internal stat ids, no game text
            elif trade_key(text) not in trade_texts:
                report.append(f"{tid}: not on trade: {text!r} ({src})")
                if src == "e":
                    # Essence placeholders ("+# to Strength, Dexterity or Intelligence"): only other text.
                    del mods[text]
                    other.add(text)
        decimals |= {d for d in t["decimals"] if d in mods}
        other = {o for o in other - set(mods) if o and len(o) < 200}
        entry = {"id": tid, "name": name, "group": group, "class": "Jewels" if cls.endswith("Jewels") else cls}
        if cls == "Jewels":
            entry["not"] = "time-lost"
        if cls == "Time-Lost Jewels":
            entry["base"] = "time-lost"
        if upcoming:
            entry["upcoming"] = True
        entry["mods"] = sorted(m for m, s in mods.items() if s == "n")
        entry["desecrated"] = sorted(m for m, s in mods.items() if s == "d")
        entry["essence"] = sorted(m for m, s in mods.items() if s == "e")
        entry["other"] = sorted(other)
        out_types.append(entry)

    # A type poe2db no longer has a modifier page for (mid-update after a launch: 1.0's shields) keeps the last run's
    # data, so it isn't lost until poe2db has it again.
    if os.path.exists(args.out):
        with open(args.out, encoding="utf-8") as f:
            last = json.load(f)
        have = {t["id"] for t in out_types}
        for t in last.get("types", []):
            if t["id"] not in have and t["class"] not in LEFT_OUT:
                out_types.append(t)
                decimals |= set(last.get("decimals", [])) & set(t["mods"])
                report.append(f"kept {t['id']} from the last run: poe2db has no modifier page for {t['class']} now")
        out_types.sort(key=lambda t: (known.get(t["class"], (len(TYPES),))[0], t["class"]))

    classes = sorted(({c for c, *_ in TYPES if not c.endswith("Jewels")} | {"Jewels"} | set(OTHER_CLASSES)
                      | {c for c in found if not c.endswith("Jewels")}) - LEFT_OUT)
    data = {
        "source": "Generated by tools/gen_item_mods.py from poe2db.tw class pages: modifiers (prefixes, suffixes, "
                  "desecrated, essence) and other lines (implicits, corruptions, runes, properties, base names) of "
                  "each item class, checked against the trade site stat list. Numbers are '#'.",
        "classes": classes,
        "common": COMMON,
        "decimals": sorted(decimals),
        "types": out_types,
    }
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        json.dump(data, f, indent=1, ensure_ascii=False)
        f.write("\n")
    for r in report:
        print(r)
    for t in out_types:
        print(f"{t['id']:<14} {len(t['mods']):>4} mods {len(t['desecrated']):>3} desecrated "
              f"{len(t['essence']):>3} essence {len(t['other']):>4} other lines")


if __name__ == "__main__":
    main()
