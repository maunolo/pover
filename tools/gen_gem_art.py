"""Rebuilds data/gem-art.json: each gem's icon (skill, spirit, support and lineage gems), from poe2db's gem list. The
Build page's Skills tab shows them.

    python tools/gen_gem_art.py              # downloads https://poe2db.tw/us/Gem (one request)
    python tools/gen_gem_art.py page.html    # or reads a saved copy

{"Ice Nova": "art/2dart/skillicons/4k/sorceressicenova.webp", ...}: paths on poe2db's image server
(https://cdn.poe2db.tw/image/), as the unique and base pictures are kept.
"""

import html
import json
import re
import sys
import urllib.request
from pathlib import Path

URL = "https://poe2db.tw/us/Gem"
OUT = Path(__file__).resolve().parent.parent / "data" / "gem-art.json"
PREFIX = "https://cdn.poe2db.tw/image/"

# A gem's link holds its picture in one place and its name in another: both are joined by the link.
PICTURE = re.compile(r'<a class="(?:gem\w*|item_\w+)"[^>]*href="(/us/[^"]+)"[^>]*><img[^>]*src="' + re.escape(PREFIX) + r'([^"]+)"')
NAME = re.compile(r'<a class="(?:gem\w*|item_\w+)"[^>]*href="(/us/[^"]+)"[^>]*>([^<]+)</a>')


def parse(page: str) -> dict[str, str]:
    pictures: dict[str, str] = {}
    for link, path in PICTURE.findall(page):
        # The small picture over the large ("4k") one when a gem has both.
        if link not in pictures or "/4k/" in pictures[link].lower():
            pictures[link] = path
    art: dict[str, str] = {}
    for link, name in NAME.findall(page):
        name = re.sub(r"\s+", " ", html.unescape(name)).strip()
        if name and link in pictures:
            art.setdefault(name, pictures[link])
    return dict(sorted(art.items()))


def main() -> None:
    if len(sys.argv) > 1:
        page = Path(sys.argv[1]).read_text(encoding="utf-8")
    else:
        req = urllib.request.Request(URL, headers={"User-Agent": "poe2-overlay"})
        with urllib.request.urlopen(req, timeout=60) as r:
            page = r.read().decode("utf-8")
    art = parse(page)
    if len(art) < 600:
        sys.exit(f"only {len(art)} gems found: the page changed?")
    OUT.write_text(json.dumps(art, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{len(art)} gems -> {OUT}")


if __name__ == "__main__":
    main()
