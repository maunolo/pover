#!/usr/bin/env python3
"""Regenerates data/craft-mods.json, the modifier pools of the Crafting page, from poe2db.tw.

Run it before each league launch (and after big patches), then check the result with the tests:

    python tools/gen_craft_mods.py
    cargo test -p pover-core craft

What it keeps, for every item kind with a modifier calculator on poe2db (Boots_str, Bows, Ruby...):
- its item class, attribute variant and base names, with each base's implicit modifiers ("-1 Prefix Modifier
  allowed" on an Absent Amulet; not the skill a few bases grant, one of a list at random);
- the prefixes and suffixes that can roll on it, each with its modifier level, family, spawn weight and text with
  its roll ranges ("+(5-8) to Strength");
- the desecrated modifiers only the Abyssal Lords give, and the essences, alloys and (on jewels) Liquid Emotions that
  work on it with the modifier each one adds (Perfect and corrupted essences, alloys and Liquid Emotions remove a
  modifier first);
- the enchantments a Vaal Orb can add to it, and what an Orb of Sacrifice upgrades each one into;
- its Bloodforged modifiers (1.0, Conquerors of Wraeclast): what a Bloodmark turns into when the item is reforged,
  each with the faction of the Bloodvial that marks it ("karui", "ezomyte", "maraketh", "vampire");
- for each resistance modifier, its equivalents in the other elements (what fluxes turn it into);
- its bases' pictures on poe2db's image server.

Every modifier keeps its tags ("life", "fire"...): catalyst quality enhances the modifiers of its tags.

And the pictures of currency, essences, alloys, fluxes, catalysts, Liquid Emotions, the crafting omens and abyssal bones
on the official image server, from the trade site's list (Pover uses the trade site's own list when it has it, these when not).

Only item classes the trade site has bases for are kept: the Crafting page shows what can be crafted in game now.

Modifiers are shared by many item kinds, so they are listed once ("mods") and each kind points to them by index.

Options:
    --cache DIR   where downloaded pages are kept between runs (default: a temp folder)
    --max-age H   hours a kept page stays good (default 12)
    --out FILE    default: data/craft-mods.json next to this script

Only public pages are read, one every 1.5 s, with a generic User-Agent. Python 3.9+, standard library only.
"""

import argparse
import html
import json
import os
import re
import sys
import tempfile
import time
import urllib.request

UA = "Mozilla/5.0 (compatible; pover-data-tool)"
MAX_AGE = 12 * 3600
POE2DB = "https://poe2db.tw/us/"

# Item class -> (group shown, most prefixes, most suffixes). Flasks and charms stay magic.
CLASSES = {
    "Helmets": ("Armour", 3, 3),
    "Body Armours": ("Armour", 3, 3),
    "Gloves": ("Armour", 3, 3),
    "Boots": ("Armour", 3, 3),
    "Shields": ("Off-hand", 3, 3),
    # 1.0 split Shields into these three (all still Shields).
    "Tower Shields": ("Off-hand", 3, 3),
    "Crest Shields": ("Off-hand", 3, 3),
    "Targes": ("Off-hand", 3, 3),
    "Bucklers": ("Off-hand", 3, 3),
    "Foci": ("Off-hand", 3, 3),
    "Quivers": ("Off-hand", 3, 3),
    "Amulets": ("Jewellery", 3, 3),
    "Rings": ("Jewellery", 3, 3),
    "Belts": ("Jewellery", 3, 3),
    "Bows": ("Weapons", 3, 3),
    "Crossbows": ("Weapons", 3, 3),
    "Quarterstaves": ("Weapons", 3, 3),
    "Spears": ("Weapons", 3, 3),
    "One Hand Maces": ("Weapons", 3, 3),
    "Two Hand Maces": ("Weapons", 3, 3),
    "Talismans": ("Weapons", 3, 3),
    "Wands": ("Weapons", 3, 3),
    "Staves": ("Weapons", 3, 3),
    "Sceptres": ("Weapons", 3, 3),
    "One Hand Swords": ("Weapons", 3, 3),
    "Two Hand Swords": ("Weapons", 3, 3),
    "One Hand Axes": ("Weapons", 3, 3),
    "Two Hand Axes": ("Weapons", 3, 3),
    "Daggers": ("Weapons", 3, 3),
    "Traps": ("Weapons", 3, 3),
    "Jewels": ("Jewels & flasks", 2, 2),
    "Life Flasks": ("Jewels & flasks", 1, 1),
    "Mana Flasks": ("Jewels & flasks", 1, 1),
    "Charms": ("Jewels & flasks", 1, 1),
}

# Item classes in the game files that are not in the game and not coming in 1.0, and Shields, split in 1.0 into Tower
# Shields, Crest Shields and Targes (poe2db has their pages since mid-December 2026).
LEFT_OUT = {"Claws", "Flails", "Shields"}

LORDS = ("amanamu", "kurgal", "ulaman")
# The factions of the Bloodforged modifiers, as poe2db tags them ("conquerors_karui_mod").
FACTIONS = ("karui", "ezomyte", "maraketh", "vampire")

# The omens the Crafting page offers (`Omen` in crates/pover-core/src/craft.rs): the crafting omens a player can get
# in the current leagues. Greater Annulment and the Coronation and Alchemy omens stopped dropping in 0.3.0, the
# Homogenising ones are Standard-only since 0.4.0, and Omen of Corruption since 0.5.0.
OMENS = {
    "Omen of Sinistral Exaltation", "Omen of Dextral Exaltation", "Omen of Greater Exaltation",
    "Omen of Sinistral Erasure", "Omen of Dextral Erasure", "Omen of Whittling",
    "Omen of Sinistral Annulment", "Omen of Dextral Annulment", "Omen of Light",
    "Omen of Sinistral Crystallisation", "Omen of Dextral Crystallisation",
    "Omen of Sinistral Necromancy", "Omen of Dextral Necromancy",
    "Omen of the Sovereign", "Omen of the Liege", "Omen of the Blackblooded", "Omen of Abyssal Echoes",
    "Omen of Catalysing Exaltation", "Omen of Sanctification", "Omen of Putrefaction",
}
# Trade site groups whose pictures the page shows (orbs, essences, bones), and the items it shows of other groups:
# alloys, fluxes, catalysts, Liquid Emotions, and the Vaal currency that works on corrupted items.
PICTURE_GROUPS = ("Currency", "Essences", "Abyss")
PICTURE_ITEMS = {"Verisium": r" Alloy$", "Expedition": r"^(Blazing|Chilling|Crackling|Void) Flux$", "Breach": r" Catalyst$",
                 "Delirium": r"\bLiquid ", "Runes": r"^(Serle's Triumph|Astrid's Creativity)$",
                 "Vaal": r"^(Architect's Orb|\w+'s Orb of Sacrifice)$",
                 # Conquerors of Wraeclast (1.0): Forgemarks, Upgrading Forgemarks and Bloodmarks.
                 "Forgemarks": r"."}
# The fluxes' table of equivalent resistance modifiers: Fire, Cold, Lightning and Chaos columns.
FLUX_PAGE = "Blazing_Flux"
TRADE = "https://www.pathofexile.com/api/trade2/data/"


def fetch(url, path):
    if os.path.exists(path) and os.path.getsize(path) > 0 and time.time() - os.path.getmtime(path) < MAX_AGE:
        with open(path, encoding="utf-8") as f:
            return f.read()
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        text = r.read().decode("utf-8")
    time.sleep(1.5)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    return text


def strip(s):
    s = re.sub(r'<span class="ndash">[^<]*</span>', "-", s)
    s = s.replace("<br/>", "\n").replace("<br>", "\n")
    s = re.sub(r"<[^>]+>", "", s)
    s = html.unescape(s).replace("–", "-").replace("—", "-").replace("�", "-")
    return s


def lines_of(entry):
    out = []
    for line in strip(entry.get("str", "")).split("\n"):
        line = re.sub(r"\s+", " ", line).strip()
        # Ranges as "(5-8)", with no spaces inside.
        line = re.sub(r"\(\s*(-?\d+(?:\.\d+)?)\s*-\s*(-?\d+(?:\.\d+)?)\s*\)", r"(\1-\2)", line)
        if line:
            out.append(line)
    return out


def implicits_of(body):
    """A base's implicit modifier lines ("-1 Prefix Modifier allowed"), without the skills it can grant (one of a
    list, at random) and the hidden ones the game doesn't show ("... [100]")."""
    out = []
    for inner in re.findall(r'<div class="implicitMod">(.*?)</div>', body, re.S):
        out += [l for l in lines_of({"str": inner}) if not l.startswith("Grants Skill:") and "[" not in l]
    return out


def art_path(url):
    """A picture's path on poe2db's image server ("Art/2DItems/Rings/Basetypes/IronRing.webp"), or ""."""
    prefix = "https://cdn.poe2db.tw/image/"
    return url[len(prefix):] if url.startswith(prefix + "Art/") else ""


def tags_of(entry):
    """The modifier's tags as poe2db shows them ("life", "fire"...), without the Abyssal Lords' own."""
    tags = [m.group(1) for h in entry.get("mod_no") or [] for m in [re.search(r'data-tag="([^"]+)"', h)] if m]
    return [t for t in tags if not t.endswith("_mod")]


def flux_rows(page):
    """The rows of the fluxes' equivalence table: [fire, cold, lightning, chaos] modifier texts."""
    i = page.find('id="ModEquivalencies"')
    if i < 0:
        return []
    body = page[i:page.find("</table>", i)]
    rows = []
    for tr in re.findall(r"<tr>(.*?)</tr>", body, re.S):
        cells = [lines_of({"str": td}) for td in re.findall(r"<td>(.*?)</td>", tr, re.S)]
        if len(cells) == 4 and all(len(c) == 1 for c in cells):
            rows.append([c[0] for c in cells])
    return rows


def mods_view(page):
    i = page.index("new ModsView(") + len("new ModsView(")
    obj, _ = json.JSONDecoder().raw_decode(page[i:])
    return obj


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--trade", help="folder with trade-items.json and trade-static.json (the app's cache folder); "
                                    "default: download them")
    ap.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "pover-poe2db"))
    ap.add_argument("--out", default=os.path.join(here, "..", "data", "craft-mods.json"))
    ap.add_argument("--max-age", type=float, default=12, help="hours a kept page stays good")
    args = ap.parse_args()
    global MAX_AGE
    MAX_AGE = args.max_age * 3600
    os.makedirs(args.cache, exist_ok=True)

    if args.trade:
        with open(os.path.join(args.trade, "trade-items.json"), encoding="utf-8") as f:
            items = json.load(f)
        with open(os.path.join(args.trade, "trade-static.json"), encoding="utf-8") as f:
            statics = json.load(f)
    else:
        items = json.loads(fetch(TRADE + "items", os.path.join(args.cache, "trade-items.json")))
        statics = json.loads(fetch(TRADE + "static", os.path.join(args.cache, "trade-static.json")))
    trade_bases = {e.get("type") for g in items["result"] for e in g["entries"]}
    pictures = {}
    for g in statics["result"]:
        for e in g["entries"]:
            text, image = e.get("text"), e.get("image")
            mark = PICTURE_ITEMS.get(g["id"])
            wanted = g["id"] in PICTURE_GROUPS or text in OMENS or bool(mark and re.search(mark, text or ""))
            if text and image and wanted:
                pictures.setdefault(text, image)

    flux_table = flux_rows(fetch(POE2DB + FLUX_PAGE, os.path.join(args.cache, f"{FLUX_PAGE}.html")))
    print(f"{len(flux_table)} rows of equivalent resistances", file=sys.stderr)

    index = fetch(POE2DB + "Modifiers", os.path.join(args.cache, "Modifiers.html"))
    names = sorted(set(re.findall(r'href="/us/([^"#]+)#ModifiersCalc"', index)))
    print(f"{len(names)} pages", file=sys.stderr)

    mods, mod_index = [], {}

    def add_mod(rec):
        key = json.dumps(rec, sort_keys=True)
        if key not in mod_index:
            mod_index[key] = len(mods)
            mods.append(rec)
        return mod_index[key]

    kinds, report = [], []
    for name in names:
        page = fetch(POE2DB + name, os.path.join(args.cache, f"{name}.html"))
        if "new ModsView(" not in page:
            report.append(f"{name}: no modifier data")
            continue
        obj = mods_view(page)
        opt = obj.get("opt") or {}
        link = strip(obj["baseitem"].get("link_name", "")).strip()
        jewel = opt.get("ItemClassesCode") == "Jewel"
        cls = "Jewels" if jewel else link
        if cls in LEFT_OUT:
            continue
        if cls not in CLASSES:
            report.append(f"{name}: item class {cls!r} not in CLASSES, skipped")
            continue
        group, max_p, max_s = CLASSES[cls]
        attr = ""
        if not jewel and "_" in name:
            tail = name.split("_")
            parts = [p for p in tail if p in ("str", "dex", "int")]
            attr = "_".join(parts)

        panes = re.split(r'(?=<div id="[^"]*" class="tab-pane)', page)
        bases_html = "".join(p for p in panes if re.match(r'<div id="\w*(?:Base)?Item"', p))
        # Each base is listed twice, by its picture and by its name, both linking to its page. Its implicit
        # modifiers follow its name, up to the next base.
        bases, picture, page_of, implicit = [], {}, {}, {}
        anchor = r'<a class="whiteitem[^"]*"([^>]*)>(.*?)</a>'
        for m in re.finditer(anchor, bases_html, re.S):
            attrs, inner = m.groups()
            href = re.search(r'href="([^"]+)"', attrs)
            href = href.group(1) if href else ""
            src = re.search(r'<img[^>]*src="([^"]+)"', inner)
            if src:
                picture.setdefault(href, src.group(1))
                continue
            b = html.unescape(inner).strip()
            if not b or "<" in b:
                continue
            ends = [i for i in (bases_html.find('<div class="col">', m.end()), bases_html.find('<a class="whiteitem', m.end())) if i >= 0]
            lines = implicits_of(bases_html[m.end():min(ends, default=len(bases_html))])
            if b not in bases:
                bases.append(b)
                page_of[b] = href
            if not implicit.get(b):
                implicit[b] = lines
        art = [art_path(picture.get(page_of.get(b, ""), "")) for b in bases]
        implicits = [implicit.get(b, []) for b in bases]
        if jewel:
            bases = [link]
            og = re.search(r'<meta property="og:image" content="([^"]+)"', page)
            art = [art_path(og.group(1) if og else "")]
            implicits = [[]]

        pool = []
        for e in obj.get("normal") or []:
            w = int(float(e.get("DropChance") or 0))
            gen = int(e.get("ModGenerationTypeID") or 0)
            if w <= 0 or gen not in (1, 2):
                continue
            rec = {"name": strip(e.get("Name", "")).strip(), "gen": gen, "fam": e.get("ModFamilyList") or [],
                   "lvl": int(e.get("Level") or 0), "text": lines_of(e), "tags": tags_of(e)}
            if not rec["text"] or any("[" in t for t in rec["text"]):
                continue
            pool.append([add_mod(rec), w])

        desecrated = []
        for e in obj.get("desecrated") or []:
            gen = int(e.get("ModGenerationTypeID") or 0)
            if gen not in (1, 2):
                continue
            lord = next((l for l in LORDS if f"{l}_mod" in (e.get("fossil_no") or [])), "")
            rec = {"name": strip(e.get("Name", "")).strip(), "gen": gen, "fam": e.get("ModFamilyList") or [],
                   "lvl": int(e.get("Level") or 0), "text": lines_of(e), "lord": lord, "tags": tags_of(e)}
            if rec["text"] and not any("[" in t for t in rec["text"]):
                desecrated.append(add_mod(rec))

        # What a Bloodmark turns into when the item is reforged: suffixes of each faction, as likely each.
        bloodmarks = []
        for e in obj.get("bloodmark") or []:
            gen = int(e.get("ModGenerationTypeID") or 0)
            faction = next((f for f in FACTIONS if f"conquerors_{f}_mod" in (e.get("fossil_no") or [])), "")
            if gen not in (1, 2) or not faction:
                continue
            rec = {"name": strip(e.get("Name", "")).strip(), "gen": gen, "fam": e.get("ModFamilyList") or [],
                   "lvl": int(e.get("Level") or 0), "text": lines_of(e), "blood": faction, "tags": tags_of(e)}
            if rec["text"] and not any("[" in t for t in rec["text"]):
                bloodmarks.append(add_mod(rec))

        essences = []
        for grp in ("essence", "perfect_essence", "liquid"):
            for e in obj.get(grp) or []:
                gen = int(e.get("ModGenerationTypeID") or 0)
                ess = strip(e.get("Name", "")).strip()
                if gen not in (1, 2) or not ess:
                    continue
                rec = {"name": ess, "gen": gen, "fam": e.get("ModFamilyList") or [], "lvl": int(e.get("Level") or 0),
                       "text": lines_of(e), "essence": True, "tags": tags_of(e)}
                if not rec["text"] or any("[" in t for t in rec["text"]):
                    report.append(f"{name}: {ess}: no game text")
                    continue
                # Alloys and Liquid Emotions replace a modifier, as Perfect essences do.
                src = "liquid" if grp == "liquid" else "alloy" if e.get("IsAlloy") or ess.endswith(" Alloy") else ""
                entry = {"name": ess, "mod": add_mod(rec), "removes": bool(e.get("Removes")) or bool(src)}
                if src:
                    entry["src"] = src
                essences.append(entry)

        # What a Vaal Orb can enchant it with, each as likely.
        enchants = []
        for e in obj.get("corrupted") or []:
            rec = {"name": "", "gen": int(e.get("ModGenerationTypeID") or 0), "fam": e.get("ModFamilyList") or [],
                   "lvl": int(e.get("Level") or 0), "text": lines_of(e)}
            if rec["text"] and not any("[" in t for t in rec["text"]):
                enchants.append(add_mod(rec))
        # What an Orb of Sacrifice upgrades each of them into: the upgrade of the same family (None: no upgrade).
        upgrade_of = {}
        for e in obj.get("corruption_upgrade") or []:
            rec = {"name": "", "gen": int(e.get("ModGenerationTypeID") or 0), "fam": e.get("ModFamilyList") or [],
                   "lvl": int(e.get("Level") or 0), "text": lines_of(e)}
            if rec["text"] and not any("[" in t for t in rec["text"]):
                upgrade_of.setdefault(tuple(rec["fam"]), add_mod(rec))
        upgrades = [upgrade_of.get(tuple(mods[i]["fam"])) for i in enchants]

        # Each resistance modifier with its equivalents: [fire, cold, lightning, chaos], -1 where the kind has none.
        by_text = {}
        for i in [m for m, _ in pool] + desecrated:
            by_text.setdefault((mods[i]["gen"], tuple(mods[i]["text"])), i)
        flux = []
        for row in flux_table:
            for gen in (1, 2):
                ids = [by_text.get((gen, (t,)), -1) for t in row]
                if sum(i >= 0 for i in ids) >= 2 and ids not in flux:
                    flux.append(ids)

        if not pool:
            report.append(f"{name}: no spawn weights on poe2db, skipped")
            continue
        if not set(bases) & trade_bases:
            report.append(f"{name}: no base on the trade site (not released?), skipped")
            continue
        kinds.append({"id": name.lower(), "cls": cls, "group": group, "attr": attr, "tags": opt.get("tags", ""),
                      "prefixes": max_p, "suffixes": max_s, "bases": bases, "art": art, "implicits": implicits, "mods": pool,
                      "desecrated": desecrated, "essences": essences, "enchants": enchants, "upgrades": upgrades, "flux": flux,
                      "bloodmarks": bloodmarks})

    # A kind poe2db no longer has a modifier page for (mid-update after a launch: 1.0's shields) keeps the last run's
    # data, its modifiers added again, so it isn't lost until poe2db has it again.
    if os.path.exists(args.out):
        with open(args.out, encoding="utf-8") as f:
            last = json.load(f)
        have = {k["id"] for k in kinds}
        old_mods = last.get("mods", [])

        def again(i):
            return add_mod(old_mods[i]) if i is not None and i >= 0 else i

        for k in last.get("kinds", []):
            if k["id"] in have or k["cls"] in LEFT_OUT:
                continue
            k = dict(k)
            k["mods"] = [[again(i), w] for i, w in k["mods"]]
            for key in ("desecrated", "enchants", "upgrades", "bloodmarks"):
                k[key] = [again(i) for i in k.get(key, [])]
            k["essences"] = [dict(e, mod=again(e["mod"])) for e in k["essences"]]
            k["flux"] = [[again(i) for i in row] for row in k["flux"]]
            kinds.append(k)
            report.append(f"kept {k['id']} from the last run: poe2db has no modifier page for it now")
        kinds.sort(key=lambda k: k["id"])

    out = {
        "source": "Generated by tools/gen_craft_mods.py from poe2db.tw modifier calculator pages: the prefixes and "
                  "suffixes of each item kind with their spawn weights and tags, its bases' implicit modifiers, the "
                  "Abyssal Lords' desecrated "
                  "modifiers, the essences, alloys and Liquid Emotions, the Vaal Orb's enchantments with their Orb of "
                  "Sacrifice upgrades, the fluxes' equivalent resistances, and the Bloodforged modifiers.",
        "mods": mods,
        "kinds": kinds,
        "pictures": dict(sorted(pictures.items())),
    }
    # One modifier or item kind per line keeps the diffs readable.
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write("{\n")
        f.write(f' "source": {json.dumps(out["source"])},\n')
        f.write(' "mods": [\n')
        f.write(",\n".join("  " + json.dumps(m, ensure_ascii=False) for m in mods))
        f.write("\n ],\n")
        f.write(' "kinds": [\n')
        f.write(",\n".join("  " + json.dumps(k, ensure_ascii=False) for k in kinds))
        f.write("\n ],\n")
        f.write(' "pictures": {\n')
        f.write(",\n".join(f"  {json.dumps(k, ensure_ascii=False)}: {json.dumps(v)}" for k, v in out["pictures"].items()))
        f.write("\n }\n}\n")
    for r in report:
        print(r)
    for k in kinds:
        print(f"{k['id']:<26} {len(k['bases']):>3} bases {len(k['mods']):>4} mods {len(k['desecrated']):>3} "
              f"desecrated {len(k['essences']):>3} essences {len(k['enchants']):>3} enchants "
              f"{sum(u is not None for u in k['upgrades']):>3} upgrades {len(k['flux']):>3} flux "
              f"{len(k.get('bloodmarks', [])):>2} bloodforged")
    print(f"{len(mods)} distinct modifiers, {len(pictures)} currency pictures")


if __name__ == "__main__":
    main()
