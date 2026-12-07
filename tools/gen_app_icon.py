#!/usr/bin/env python3
"""Builds assets/pover.ico: Pover's icon (a teal rounded square with a dark "P", as the tray draws it) at every size
Windows asks for. It is embedded in pover.exe: the file's icon, and the window's and taskbar's.

    python tools/gen_app_icon.py
"""

import os

from PIL import Image, ImageDraw

TEAL = (0x2D, 0xD4, 0xBF, 255)
INK = (0x03, 0x21, 0x1D, 255)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
# Drawn this much larger, then scaled down: smooth edges at every size.
SUPER = 8


def draw(size):
    n = size * SUPER
    u = n / 32  # the tray's 32-pixel grid
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((0, 0, n - 1, n - 1), radius=7 * u, fill=TEAL)
    # The "P": a stem, and a bowl rounded on the right.
    d.rounded_rectangle((9 * u, 7 * u, 24 * u, 19 * u), radius=4 * u, fill=INK)
    d.rectangle((9 * u, 7 * u, 16 * u, 19 * u), fill=INK)
    d.rectangle((9 * u, 7 * u, 13 * u, 25 * u), fill=INK)
    d.rounded_rectangle((13 * u, 11 * u, 20 * u, 15 * u), radius=1 * u, fill=TEAL)
    return im.resize((size, size), Image.LANCZOS)


def main():
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "assets", "pover.ico")
    images = [draw(s) for s in SIZES]
    largest = images[-1]
    largest.save(out, format="ICO", sizes=[(s, s) for s in SIZES], append_images=images[:-1])
    print(f"wrote {os.path.normpath(out)}: {', '.join(map(str, SIZES))}")


if __name__ == "__main__":
    main()
