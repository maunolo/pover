"""Rebuilds data/unique-art.json: each unique item's own picture, from poe2db's unique item list. The Build page's
inventory shows it in place of the base's picture.

    python tools/gen_unique_art.py              # downloads https://poe2db.tw/us/Unique_item (one request)
    python tools/gen_unique_art.py page.html    # or reads a saved copy

{"The Wicked Quill": "Art/2DItems/Weapons/OneHandWeapons/Wands/Uniques/TheWickedQuill.webp", ...}: paths on
poe2db's image server (https://cdn.poe2db.tw/image/), as the crafting data keeps the bases' pictures.
"""

import html
import json
import re
import sys
import urllib.request
from pathlib import Path

URL = "https://poe2db.tw/us/Unique_item"
OUT = Path(__file__).resolve().parent.parent / "data" / "unique-art.json"
PREFIX = "https://cdn.poe2db.tw/image/"

# A unique's card: its picture, then its name and base.
CARD = re.compile(
    r'<img[^>]*src="' + re.escape(PREFIX) + r'(Art/2DItems/[^"]+)"[^>]*/></a></div>'
    r'<div class="flex-grow-1 ms-2"><div><a class="UniqueItem"[^>]*>'
    r'<span class="uniqueName">(.*?)</span>',
    re.S,
)


def parse(page: str) -> dict[str, str]:
    art: dict[str, str] = {}
    for path, name in CARD.findall(page):
        name = re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", "", name))).strip()
        if name:
            art.setdefault(name, path)
    return dict(sorted(art.items()))


def main() -> None:
    if len(sys.argv) > 1:
        page = Path(sys.argv[1]).read_text(encoding="utf-8")
    else:
        req = urllib.request.Request(URL, headers={"User-Agent": "poe2-overlay"})
        with urllib.request.urlopen(req, timeout=60) as r:
            page = r.read().decode("utf-8")
    art = parse(page)
    if len(art) < 300:
        sys.exit(f"only {len(art)} uniques found: the page changed?")
    OUT.write_text(json.dumps(art, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{len(art)} uniques -> {OUT}")


if __name__ == "__main__":
    main()
