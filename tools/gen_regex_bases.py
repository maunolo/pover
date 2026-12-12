"""Brings the base lists of the Regex page (data/regex/*.json, "bases") up to date with the bases of the Crafting
page's data (data/craft-mods.json, from poe2db), with their Portuguese names from the trade site's item lists.

    python tools/gen_regex_bases.py EN_ITEMS PT_ITEMS            # shows changes
    python tools/gen_regex_bases.py EN_ITEMS PT_ITEMS --write    # writes them

EN_ITEMS and PT_ITEMS are the trade site's item lists in English and Portuguese, saved to files:
https://www.pathofexile.com/api/trade2/data/items (Pover keeps a copy in %APPDATA%\\pover\\cache\\trade-items.json) and
https://br.pathofexile.com/api/trade2/data/items.

- A class's list becomes the crafting data's bases (each class's attribute kinds in the order str, dex, int, str_dex,
  str_int, dex_int, then the rest), keeping only those the trade site lists or the file already had (the crafting
  data also has bases that can't drop).
- The Portuguese name: the first of the file's own, names-pt.json's and the trade site's that the Portuguese trade
  site lists (names change: Bladed Spear was Sword Spear), else the first of them there is. The two item lists have
  the same order with a few entries more or fewer, so the known names anchor them and the entries between two
  anchors pair up when both gaps are the same size. A base without one is left out and listed.
- The attribute ("sub") a base already had is kept; a new base takes its kind's (none for str_dex_int, which the
  page has no filter for).
- Classes the crafting data has no 1.0 bases for are left as they are: shields (poe2db has no 1.0 page for them yet),
  flasks, charms, jewels, relics and tablets.
"""

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGEX = ROOT / "data" / "regex"
CRAFT = ROOT / "data" / "craft-mods.json"
NAMES_PT = ROOT / "data" / "names-pt.json"

# Regex file -> crafting kinds (an id, or a prefix for the attribute kinds).
FILES = {
    "amulets": ["amulets"],
    "belts": ["belts"],
    "rings": ["rings"],
    "body": ["body_armours_"],
    "boots": ["boots_"],
    "gloves": ["gloves_"],
    "helmets": ["helmets_"],
    "bucklers": ["bucklers"],
    "foci": ["foci"],
    "quivers": ["quivers"],
    "bows": ["bows"],
    "crossbows": ["crossbows"],
    "daggers": ["daggers"],
    "maces1": ["one_hand_maces"],
    "maces2": ["two_hand_maces"],
    "qstaves": ["quarterstaves"],
    "sceptres": ["sceptres"],
    "spears": ["spears"],
    "staves": ["staves"],
    "swords1": ["one_hand_swords"],
    "swords2": ["two_hand_swords"],
    "talismans": ["talismans"],
    "traps": ["traps"],
    "wands": ["wands"],
}
ATTRS = ["str", "dex", "int", "str_dex", "str_int", "dex_int"]


def plain_types(group: dict) -> list:
    """Base types of a trade item group, in order, without the uniques."""
    return [e["type"] for e in group["entries"] if "type" in e and not e.get("flags", {}).get("unique")]


def increasing(anchors: list) -> list:
    """The longest chain of anchors increasing on both sides."""
    best, prev = [], [None] * len(anchors)
    tails = []  # index into anchors of the chain's last entry, by length - 1
    for k, (_, j) in enumerate(anchors):
        lo, hi = 0, len(tails)
        while lo < hi:
            mid = (lo + hi) // 2
            if anchors[tails[mid]][1] < j:
                lo = mid + 1
            else:
                hi = mid
        prev[k] = tails[lo - 1] if lo else None
        if lo == len(tails):
            tails.append(k)
        else:
            tails[lo] = k
    k = tails[-1] if tails else None
    while k is not None:
        best.append(anchors[k])
        k = prev[k]
    return best[::-1]


def trade_pt(en_items: dict, pt_items: dict, known: dict) -> dict:
    """English base -> Portuguese base, from the two lists anchored by the names already known."""
    out = {}
    pt_groups = {g["id"]: g for g in pt_items["result"]}
    for g in en_items["result"]:
        if g["id"] not in pt_groups:
            continue
        en, pt = plain_types(g), plain_types(pt_groups[g["id"]])
        where = {}
        for j, p in enumerate(pt):
            where.setdefault(p, j)
        anchors = [(i, where[known[e]]) for i, e in enumerate(en) if known.get(e) in where]
        chain = [(-1, -1)] + increasing(anchors) + [(len(en), len(pt))]
        for (i0, j0), (i1, j1) in zip(chain, chain[1:]):
            if i0 >= 0:
                out.setdefault(en[i0], pt[j0])
            if i1 - i0 == j1 - j0:
                for k in range(1, i1 - i0):
                    out.setdefault(en[i0 + k], pt[j0 + k])
    return out


def main() -> None:
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    sys.stdout.reconfigure(encoding="utf-8")
    en_items = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
    pt_items = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8"))
    kinds = json.loads(CRAFT.read_text(encoding="utf-8"))["kinds"]
    names_pt = json.loads(NAMES_PT.read_text(encoding="utf-8")).get("bases", {})

    files = {}
    known = dict(names_pt)
    for stem in FILES:
        path = REGEX / f"{stem}.json"
        raw = path.read_text(encoding="utf-8")
        files[stem] = (path, raw, json.loads(raw))
        for b in files[stem][2]["bases"]:
            known[b["en"]] = b["pt"]
    on_trade = {t for g in en_items["result"] for t in plain_types(g)}
    pt_types = {t for g in pt_items["result"] for t in plain_types(g)}
    from_trade = trade_pt(en_items, pt_items, known)

    total = 0
    for stem, wanted in FILES.items():
        path, raw, data = files[stem]
        old = {b["en"]: b for b in data["bases"]}
        mine = [k for k in kinds if any(k["id"] == w or (w.endswith("_") and k["id"].startswith(w)) for w in wanted)]
        mine.sort(key=lambda k: ATTRS.index(k["attr"]) if k["attr"] in ATTRS else len(ATTRS))
        bases, seen, missing = [], set(), []
        for k in mine:
            for en in k["bases"]:
                if en in seen or (en not in on_trade and en not in old):
                    continue
                seen.add(en)
                names = [n for n in [(old.get(en) or {}).get("pt"), names_pt.get(en), from_trade.get(en)] if n]
                pt = next((n for n in names if n in pt_types), names[0] if names else None)
                if not pt:
                    missing.append(en)
                    continue
                sub = old[en]["sub"] if en in old else (k["attr"] if k["attr"] in ATTRS else "")
                bases.append({"en": en, "pt": pt, "sub": sub})
        if bases == data["bases"] and not missing:
            continue
        added = [b for b in bases if b["en"] not in old]
        removed = [en for en in old if en not in seen]
        total += 1
        print(f"{stem}: {len(data['bases'])} -> {len(bases)} bases")
        for b in added:
            print(f"   + {b['en']} = {b['pt']} {b['sub']}")
        for b in bases:
            if b["en"] in old and old[b["en"]]["pt"] != b["pt"]:
                print(f"   ~ {b['en']}: {old[b['en']]['pt']} -> {b['pt']}")
        for en in removed:
            print(f"   - {en}")
        for en in missing:
            print(f"   ? {en}: no Portuguese name, left out")
        data["bases"] = bases
        if "--write" in sys.argv:
            out = json.dumps(data, ensure_ascii=False, separators=(",", ":"))
            if raw.lstrip().startswith("{\n"):
                out = json.dumps(data, indent=1, ensure_ascii=False)
            path.write_text(out + ("\n" if raw.endswith("\n") else ""), encoding="utf-8", newline="\n")
    print(f"{total} files changed" + (" (written)" if "--write" in sys.argv else ""))


if __name__ == "__main__":
    main()
