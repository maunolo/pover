#!/usr/bin/env python3
"""Regenerates data/stat-wordings.json: the other wordings of stats the trade site lists in only one wording.

The game writes a stat in one of several wordings, chosen by its value: "Loads an additional bolt" and "Loads 2
additional bolts", "Gain 5 Life per enemy killed" and "Lose 5 Life per enemy killed", "Avoid Chaos Damage from Hits"
and "50% chance to Avoid Chaos Damage from Hits", or The Taming's three chances on four lines. The trade site lists
one wording per stat, but files every item under it with its value. The price check matches item lines by wording,
so without this table those lines show "not on the trade site".

Run it after each patch that changes stats, then check the result with the tests:

    python tools/gen_stat_wordings.py --trade "%APPDATA%/pover/cache"
    cargo test -p pover-core trade_data

What it does:
1. Reads the game's stat descriptions as Path of Building ships them (src/Data/StatDescriptions/
   stat_descriptions.lua): every stat with all its wordings, the values each wording is for, and the wordings that
   show the value turned round ("Lose {0}" shows -5 as 5).
2. Keeps the stats the trade site lists in one of their wordings (its stat list, `/api/trade2/data/stats`) and
   writes, for each other wording: the wording ("#" for numbers, lower case, as the app compares them), the site's
   wording, and how to get the site's value from the item's numbers:
     "n"     the number                    "Loads 2 additional bolts" → 2
     "-n"    the number turned round        "Lose 5 Life per enemy killed" → -5 for "Gain # Life per enemy killed"
     "mean"  the mean of the numbers        The Taming's three chances (the site files their mean)
     a number: the value the wording stands for   "Avoid Chaos Damage from Hits" → 100
3. Leaves out wordings of another stat of the same line (a Ruby Jewel socket for an Emerald one, Timeless Jewels'
   leaders): the site's wording would find other items.

Options:
    --descriptions FILE   stat_descriptions.lua (e.g. from a Path of Building install, Data/StatDescriptions);
                          default: download it from Path of Building's repository
    --trade DIR           folder with trade-stats.json (the app's cache folder); default: download it
    --out FILE            default: data/stat-wordings.json next to this script

Python 3.9+, standard library only.
"""

import argparse
import json
import os
import re
import sys
import urllib.request

UA = "Mozilla/5.0 (compatible; pover-data-tool)"
POB = ("https://raw.githubusercontent.com/PathOfBuildingCommunity/PathOfBuilding-PoE2/dev/src/Data/"
       "StatDescriptions/stat_descriptions.lua")
TRADE = "https://www.pathofexile.com/api/trade2/data/stats"

# Handlers that only mark a wording, and do not change the number it shows.
MARKS = {"canonical_line", "canonical_stat", "reminderstring"}


def fetch(url):
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read().decode("utf-8")


# ---- a reader for the Lua tables of the file

TOKEN = re.compile(r'\s+|--[^\n]*|"((?:[^"\\]|\\.)*)"|(-?\d+(?:\.\d+)?)|([A-Za-z_][A-Za-z_0-9]*)|([{}\[\]=,])')


def tokens(src):
    out = []
    pos = 0
    while pos < len(src):
        m = TOKEN.match(src, pos)
        if not m:
            raise ValueError(f"unexpected {src[pos:pos + 20]!r}")
        pos = m.end()
        if m.group(1) is not None:
            out.append(("s", bytes(m.group(1), "utf-8").decode("unicode_escape").encode("latin-1").decode("utf-8")))
        elif m.group(2) is not None:
            n = m.group(2)
            out.append(("n", float(n) if "." in n else int(n)))
        elif m.group(3) is not None:
            out.append(("w", m.group(3)))
        elif m.group(4) is not None:
            out.append(("p", m.group(4)))
    return out


class Reader:
    def __init__(self, toks):
        self.t = toks
        self.i = 0

    def peek(self):
        return self.t[self.i]

    def take(self, kind=None, value=None):
        tok = self.t[self.i]
        if (kind and tok[0] != kind) or (value is not None and tok[1] != value):
            raise ValueError(f"expected {value or kind}, got {tok}")
        self.i += 1
        return tok

    def value(self):
        kind, v = self.peek()
        if kind == "p" and v == "{":
            return self.table()
        self.i += 1
        if kind == "w":
            return {"true": True, "false": False, "nil": None}.get(v, v)
        return v

    def table(self):
        self.take("p", "{")
        out = {}
        n = 1
        while self.peek() != ("p", "}"):
            kind, v = self.peek()
            if kind == "p" and v == "[":
                self.take()
                key = self.value()
                self.take("p", "]")
                self.take("p", "=")
                out[key] = self.value()
            elif kind == "w" and self.t[self.i + 1] == ("p", "="):
                self.i += 2
                out[v] = self.value()
            else:
                out[n] = self.value()
                n += 1
            if self.peek() == ("p", ","):
                self.take()
        self.take("p", "}")
        return out


def lua_list(t):
    return [t[i] for i in range(1, len(t) + 1) if i in t]


def descriptions(src):
    r = Reader(tokens(src))
    while r.peek() != ("w", "return"):
        r.i += 1
    r.take()
    top = r.table()
    for key, entry in top.items():
        if isinstance(key, int) and isinstance(entry, dict) and "stats" in entry and 1 in entry:
            yield lua_list(entry["stats"]), lua_list(entry[1])


# ---- wordings

NUMBER = re.compile(r"[+-]?\d+(?:\.\d+)?")
PLACEHOLDER = re.compile(r"\{(\d*)(?::[^}]*)?\}")


def template(text):
    """The app's template (trade_data.rs `template`): numbers as #, lower case, spaces and signs normalized."""
    t = NUMBER.sub("#", text)
    lines = [" ".join(line.split()).replace("+#", "#").lower() for line in t.split("\n")]
    return "\n".join(line for line in lines if line)


def placeholders(text):
    """Stat indices (0-based) the wording shows, in order."""
    out = []
    for m in PLACEHOLDER.finditer(text):
        out.append(int(m.group(1)) if m.group(1) else len(out))
    return out


NUMBERS = re.compile(PLACEHOLDER.pattern + "|" + NUMBER.pattern)


def wording(v):
    text = v.get("text", "")
    handlers = {}
    for h in lua_list(v):
        if isinstance(h, dict) and isinstance(h.get("k"), str) and h["k"] not in MARKS:
            handlers.setdefault(int(h.get("v", 1)) - 1, []).append(h["k"])
    numbers = [m.group(0).startswith("{") for m in NUMBERS.finditer(text)]
    return {
        # A number for each value, as the game writes it, then the app's template of that.
        "tpl": template(PLACEHOLDER.sub("1", text)),
        "shows": placeholders(text),
        # The first number of the line is a value (not a number of the text, "every 4 seconds").
        "value_first": bool(numbers) and numbers[0],
        "literal_numbers": not all(numbers),
        "limits": [lua_list(lim) if isinstance(lim, dict) else ["#", "#"] for lim in lua_list(v.get("limit", {}))],
        "handlers": handlers,
    }


def limit_range(lim):
    """(low, high, not_equal) of a limit; None for open ends."""
    lo, hi = (lim + ["#", "#"])[:2]
    if lo == "!":
        return (None, None, hi)
    return (None if lo == "#" else lo, None if hi == "#" else hi, None)


def limits_meet(a, b):
    lo_a, hi_a, ne_a = limit_range(a)
    lo_b, hi_b, ne_b = limit_range(b)
    if ne_a is not None and ne_b is not None:
        return True
    if ne_a is not None or ne_b is not None:
        # Only "not N" against an exact N fails.
        ne = ne_a if ne_a is not None else ne_b
        lo, hi = (lo_b, hi_b) if ne_a is not None else (lo_a, hi_a)
        return not (lo == hi == ne)
    lo = max(x for x in (lo_a, lo_b, float("-inf")) if x is not None)
    hi = min(x for x in (hi_a, hi_b, float("inf")) if x is not None)
    return lo <= hi


def fixed_value(lim):
    """The value a wording without a number stands for: its exact value, else the end of its range."""
    lo, hi, ne = limit_range(lim)
    if ne is not None:
        return None
    if lo is not None and hi is not None:
        return lo if lo == hi else None
    return lo if lo is not None else hi


def sign(w, i):
    return -1 if "negate" in w["handlers"].get(i, []) else 1


def scale(w, i):
    return [h for h in w["handlers"].get(i, []) if h != "negate"]


def rule(item, site, n_stats):
    """How the site's value comes from the item's numbers, or None when the wording is not the same stat."""
    shows, site_shows = item["shows"], site["shows"]
    limit = lambda w, i: w["limits"][i] if i < len(w["limits"]) else ["#", "#"]
    # Stats neither wording shows pick the wording: they must allow both, or it is another stat of the line.
    for i in range(n_stats):
        if i not in shows and i not in site_shows and not limits_meet(limit(item, i), limit(site, i)):
            return None
    if not set(site_shows) <= set(shows):
        if shows or len(site_shows) != 1:
            return None
        # The item's wording has no number: the value it stands for, in the site's wording.
        i = site_shows[0]
        value = fixed_value(limit(item, i))
        if value is None or scale(site, i):
            return None
        return value * sign(site, i)
    if not shows or not item["value_first"]:
        return None
    if len(shows) == 1:
        i = shows[0]
        if scale(item, i) != scale(site, i):
            return None
        return "n" if sign(item, i) * sign(site, i) == 1 else "-n"
    if any(sign(item, i) != 1 or scale(item, i) != scale(item, shows[0]) for i in shows):
        return None
    if any(scale(site, i) != scale(item, i) for i in site_shows):
        return None
    if site_shows == shows:
        return "mean" if site["tpl"].startswith("adds # to #") else "n"
    # All the values of the line, of one kind (The Taming's three chances), on a site wording with one: the site
    # files their mean.
    if len(site_shows) <= 1 and len(shows) == n_stats and not item["literal_numbers"]:
        return "mean"
    return None


FLIPS = [(" increased ", " reduced "), (" reduced ", " increased "), (" more ", " less "), (" less ", " more ")]


def flipped(t):
    padded = f" {t} "
    for a, b in FLIPS:
        if a in padded:
            return padded.replace(a, b, 1).strip()
    return None


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--descriptions")
    ap.add_argument("--trade")
    ap.add_argument("--out", default=os.path.join(here, "..", "data", "stat-wordings.json"))
    args = ap.parse_args()
    sys.stdout.reconfigure(encoding="utf-8")

    if args.descriptions:
        src = open(args.descriptions, encoding="utf-8").read()
    else:
        print("downloading the stat descriptions from Path of Building's repository")
        src = fetch(POB)
    if args.trade:
        stats = json.load(open(os.path.join(args.trade, "trade-stats.json"), encoding="utf-8"))
    else:
        print("downloading the trade site's stat list")
        stats = json.loads(fetch(TRADE))

    on_site = set()
    for group in stats["result"]:
        for e in group["entries"]:
            t = template(e["text"])
            on_site.add(t)
            if t.endswith(" (local)"):
                on_site.add(t[: -len(" (local)")])

    out = []
    seen = set()
    counts = {"stats": 0, "wordings": 0, "other stat": 0}
    for stat_ids, variants in descriptions(src):
        words = [wording(v) for v in variants if isinstance(v, dict) and "text" in v]
        site = next((w for w in words if w["tpl"] in on_site), None)
        if site is None:
            continue
        added = False
        for w in words:
            t = w["tpl"]
            if t in on_site or flipped(t) in on_site or not t:
                continue
            r = rule(w, site, len(stat_ids))
            if r is None:
                counts["other stat"] += 1
                continue
            if (t, site["tpl"]) in seen:
                continue
            seen.add((t, site["tpl"]))
            out.append([t, site["tpl"], r])
            counts["wordings"] += 1
            added = True
        counts["stats"] += added

    out.sort(key=lambda e: (e[0], e[1]))
    data = {
        "source": "Generated by tools/gen_stat_wordings.py from the game's stat descriptions (as Path of Building "
                  "ships them) and the trade site's stat list: [item wording, site wording, value] for wordings the "
                  "site does not list. Value: \"n\" the number, \"-n\" the number turned round, \"mean\" the mean "
                  "of the numbers, or the value a wording without a number stands for.",
        "wordings": out,
    }
    with open(args.out, "w", encoding="utf-8", newline="\n") as f:
        f.write("{\n \"source\": " + json.dumps(data["source"], ensure_ascii=False) + ",\n \"wordings\": [\n")
        f.write(",\n".join("  " + json.dumps(e, ensure_ascii=False) for e in out))
        f.write("\n ]\n}\n")
    print(f"{counts['wordings']} wordings of {counts['stats']} stats; {counts['other stat']} left out (another stat)")
    print(f"wrote {os.path.normpath(args.out)}")


if __name__ == "__main__":
    main()
