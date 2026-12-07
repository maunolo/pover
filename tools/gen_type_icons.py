#!/usr/bin/env python3
"""Builds assets/icons/*.svg: one icon per item class, tablet and relic type, and regex page tab, shown next to
their names in the regex builders and the library. The icons come from game-icons.net (CC BY 3.0); each file is
named after what it stands for ("body-armours.svg", "breach-tablet.svg"), the app finds it by that name.

    python tools/gen_type_icons.py [--cache DIR]
"""

import argparse
import os
import re
import sys
import tempfile
import time
import urllib.request

SOURCE = "https://raw.githubusercontent.com/game-icons/icons/master/"
UA = "Mozilla/5.0 (compatible; pover-data-tool)"

# File name (the English name in lower case, spaces as dashes) -> game-icons "author/name".
ICONS = {
    # Item classes.
    "helmets": "lorc/visored-helm",
    "body-armours": "lorc/breastplate",
    "gloves": "delapouite/gauntlet",
    "boots": "lorc/leather-boot",
    "shields": "lorc/checked-shield",
    "bucklers": "willdabeast/round-shield",
    "foci": "lorc/crystal-ball",
    "quivers": "delapouite/quiver",
    "amulets": "lorc/gem-pendant",
    "rings": "delapouite/diamond-ring",
    "belts": "lucasms/belt",
    "bows": "lorc/pocket-bow",
    "crossbows": "carl-olsen/crossbow",
    "daggers": "lorc/plain-dagger",
    "one-hand-swords": "lorc/broadsword",
    "two-hand-swords": "lorc/relic-blade",
    "one-hand-axes": "delapouite/sharp-axe",
    "two-hand-axes": "lorc/battle-axe",
    "one-hand-maces": "delapouite/flanged-mace",
    "two-hand-maces": "delapouite/warhammer",
    "quarterstaves": "delapouite/wood-stick",
    "spears": "lorc/barbed-spear",
    "claws": "delapouite/wolverine-claws",
    "flails": "delapouite/flail",
    "talismans": "delapouite/totem",
    "traps": "lorc/wolf-trap",
    "wands": "lorc/crystal-wand",
    "staves": "lorc/wizard-staff",
    "sceptres": "delapouite/winged-scepter",
    "jewels": "lorc/cut-diamond",
    "time-lost-jewels": "lorc/gems",
    "life-flasks": "lorc/heart-bottle",
    "mana-flasks": "delapouite/magic-potion",
    "charms": "delapouite/tribal-pendant",
    # Tablet types.
    "abyss-tablet": "lorc/wind-hole",
    "breach-tablet": "lorc/magic-portal",
    "delirium-tablet": "delapouite/fog",
    "expedition-tablet": "lorc/dig-dug",
    "irradiated-tablet": "lorc/radioactive",
    "overseer-tablet": "lorc/crowned-skull",
    "ritual-tablet": "lorc/pentagram-rose",
    "temple-tablet": "delapouite/mayan-pyramid",
    # Relic types.
    "amphora-relic": "delapouite/amphora",
    "coffer-relic": "lorc/locked-chest",
    "incense-relic": "lorc/incense",
    "seal-relic": "lorc/wax-seal",
    "tapestry-relic": "delapouite/vertical-banner",
    "urn-relic": "delapouite/egyptian-urns",
    "vase-relic": "delapouite/porcelain-vase",
    # Regex page tabs.
    "library": "lorc/book-cover",
    "vendor": "delapouite/shop",
    "waystones": "lorc/rune-stone",
    "tablets": "lorc/stone-tablet",
    "relics": "delapouite/amphora",
    "item-bases": "lorc/anvil",
}


def fetch(url, path, max_age):
    if os.path.exists(path) and os.path.getsize(path) > 0 and time.time() - os.path.getmtime(path) < max_age:
        with open(path, encoding="utf-8") as f:
            return f.read()
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        text = r.read().decode("utf-8")
    time.sleep(0.5)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    return text


def shape_only(svg):
    """The icon without its black background square, its shape in one colour (the app tints it)."""
    svg = re.sub(r'<path d="M0 0h512v512H0z"\s*/>', "", svg)
    svg = re.sub(r'\s(fill|fill-opacity)="[^"]*"', "", svg)
    if "<path" not in svg or "M0 0h512v512H0z" in svg:
        raise ValueError("unexpected icon layout")
    return svg.strip() + "\n"


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    out_dir = os.path.join(here, "..", "assets", "icons")
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "pover-game-icons"))
    ap.add_argument("--max-age", type=float, default=24 * 30, help="hours a kept icon stays good")
    args = ap.parse_args()
    os.makedirs(args.cache, exist_ok=True)
    os.makedirs(out_dir, exist_ok=True)
    authors = set()
    for name, src in ICONS.items():
        raw = fetch(SOURCE + src + ".svg", os.path.join(args.cache, src.replace("/", "_") + ".svg"),
                    args.max_age * 3600)
        with open(os.path.join(out_dir, name + ".svg"), "w", encoding="utf-8", newline="\n") as f:
            f.write(shape_only(raw))
        authors.add(src.split("/")[0])
    known = {f"{n}.svg" for n in ICONS}
    for f in os.listdir(out_dir):
        if f.endswith(".svg") and f not in known:
            os.remove(os.path.join(out_dir, f))
    print(f"{len(ICONS)} icons by {', '.join(sorted(authors))}", file=sys.stderr)


if __name__ == "__main__":
    main()
