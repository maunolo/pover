"""Rebuilds data/base-art.json: the pictures and item classes of the bases the crafting data doesn't have (flasks
and charms), from poe2db's base lists. The Build page's inventory shows them.

    python tools/gen_base_art.py            # downloads poe2db's Life_Flasks, Mana_Flasks and Charms pages
    python tools/gen_base_art.py <dir>      # or reads saved copies (<dir>/Life_Flasks.html, ...)

{"Ultimate Life Flask": ["Life Flasks", "Art/2DItems/Flasks/Basetypes/FlaskLife09.webp"], ...}: the class as the
trade site names it, and the path on poe2db's image server (https://cdn.poe2db.tw/image/).
"""

import html
import json
import re
import sys
import urllib.request
from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "data" / "base-art.json"
PREFIX = "https://cdn.poe2db.tw/image/"
# poe2db's page, the item class, and where the bases' pictures are.
PAGES = [
    ("Life_Flasks", "Life Flasks", "Art/2DItems/Flasks/"),
    ("Mana_Flasks", "Mana Flasks", "Art/2DItems/Flasks/"),
    ("Charms", "Charms", "Art/2DItems/Charms/"),
]

# A base's card: its picture, then its name.
CARD = re.compile(
    r'<a class="whiteitem[^"]*"[^>]*><img[^>]*src="' + re.escape(PREFIX) + r'(Art/2DItems/[^"]+)"[^>]*/></a></div>'
    r'<div class="flex-grow-1 ms-2"><a class="whiteitem[^"]*"[^>]*>([^<]+)</a>',
)


def parse(page: str, cls: str, folder: str) -> dict[str, list[str]]:
    out: dict[str, list[str]] = {}
    for path, name in CARD.findall(page):
        name = re.sub(r"\s+", " ", html.unescape(name)).strip()
        if name and path.startswith(folder) and "/Uniques/" not in path:
            out.setdefault(name, [cls, path])
    return out


def main() -> None:
    art: dict[str, list[str]] = {}
    for page_name, cls, folder in PAGES:
        if len(sys.argv) > 1:
            page = (Path(sys.argv[1]) / f"{page_name}.html").read_text(encoding="utf-8")
        else:
            req = urllib.request.Request(f"https://poe2db.tw/us/{page_name}", headers={"User-Agent": "poe2-overlay"})
            with urllib.request.urlopen(req, timeout=60) as r:
                page = r.read().decode("utf-8")
        found = parse(page, cls, folder)
        if len(found) < 5:
            sys.exit(f"only {len(found)} bases on {page_name}: the page changed?")
        art.update(found)
    OUT.write_text(json.dumps(dict(sorted(art.items())), ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{len(art)} bases -> {OUT}")


if __name__ == "__main__":
    main()
