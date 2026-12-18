"""One HTML page summing up a benchmark run: every page group's score (with its history across the earlier runs),
the reviewer's summary, top improvements and bugs, and every screenshot of the group.

    python bench/summary.py <runs folder> <run name> [--memory <memory.py output file>]

Writes <runs folder>/<run name>/summary.html. Screenshots are linked relative to the run folder, so open the page
from there in a browser.
"""

import html
import json
import re
import sys
from pathlib import Path


def load_reviews(run: Path) -> dict:
    pages = {}
    for f in sorted((run / "reviews").glob("*.json")):
        try:
            data = json.loads(f.read_text(encoding="utf-8-sig"))
        except (OSError, ValueError):
            continue
        for p in data.get("pages", []):
            pages[p["group"]] = p
    return pages


def round_number(name: str) -> int:
    m = re.fullmatch(r"r(\d+)", name)
    return int(m.group(1)) if m else -1


def esc(text) -> str:
    return html.escape(str(text))


def uri(path: Path) -> str:
    """Next to summary.html, so a relative link works wherever the run folder is opened."""
    return path.name


def sparkline(points: list, width=180, height=36) -> str:
    """Scores 5–10 as a small line, with the 9 target dashed."""
    if len(points) < 2:
        return ""
    lo, hi = 5.0, 10.0
    step = width / (len(points) - 1)
    y = lambda v: height - (min(max(v, lo), hi) - lo) / (hi - lo) * height
    line = " ".join(f"{i * step:.1f},{y(v):.1f}" for i, v in enumerate(points))
    return (
        f'<svg width="{width}" height="{height}" class="spark">'
        f'<line x1="0" x2="{width}" y1="{y(9):.1f}" y2="{y(9):.1f}" class="target"/>'
        f'<polyline points="{line}"/>'
        f'<circle cx="{(len(points) - 1) * step:.1f}" cy="{y(points[-1]):.1f}" r="3"/></svg>'
    )


def main() -> int:
    sys.stdout.reconfigure(encoding="utf-8")
    args = sys.argv[1:]
    memory = None
    if "--memory" in args:
        i = args.index("--memory")
        memory = Path(args[i + 1]).read_text(encoding="utf-8")
        del args[i : i + 2]
    if len(args) != 2:
        print(__doc__)
        return 2
    runs, name = Path(args[0]), args[1]
    run = runs / name
    now = load_reviews(run)
    earlier = sorted(
        (d for d in runs.iterdir() if d.is_dir() and 0 < round_number(d.name) < round_number(name)),
        key=lambda d: round_number(d.name),
    )
    history = {d.name: load_reviews(d) for d in earlier}
    first = history.get("r1", {})
    index = json.loads((run / "index.json").read_text(encoding="utf-8-sig"))
    shots: dict = {}
    for s in index:
        shots.setdefault(s["group"], []).append(s)
    # theme-* scenarios belong to the page they show as well as to "themes".
    for s in index:
        if s["id"].startswith("theme-") and s["group"] != "themes":
            shots.setdefault("themes", []).append(s)

    groups = sorted(now, key=lambda g: (-now[g]["score"], g))
    average = sum(now[g]["score"] for g in groups) / len(groups)
    first_avg = sum(first[g]["score"] for g in groups if g in first) / max(1, sum(g in first for g in groups))
    bugs = sum(len(now[g].get("bugs", [])) for g in groups)
    serious = sum(b.get("severity") != "low" for g in groups for b in now[g].get("bugs", []))
    at_nine = sum(now[g]["score"] >= 9 for g in groups)

    # Bar chart: first round vs this one, per page, with the 9 target.
    bar_h, gap, label_w, chart_w = 22, 6, 150, 520
    x = lambda v: label_w + (v - 5) / 5 * chart_w
    rows = []
    for i, g in enumerate(groups):
        top = i * (bar_h + gap)
        s = now[g]["score"]
        f = first.get(g, {}).get("score")
        rows.append(f'<text x="{label_w - 8}" y="{top + 15}" class="lbl">{esc(g)}</text>')
        if f is not None:
            rows.append(f'<rect x="{label_w}" y="{top + 3}" width="{x(f) - label_w:.1f}" height="{bar_h - 6}" class="b1"/>')
        rows.append(f'<rect x="{label_w}" y="{top + 8}" width="{x(s) - label_w:.1f}" height="{bar_h - 6}" class="bn{" hit" if s >= 9 else ""}"/>')
        rows.append(f'<text x="{x(s) + 6:.1f}" y="{top + 18}" class="val">{s:.1f}</text>')
    height = len(groups) * (bar_h + gap)
    ticks = "".join(
        f'<line x1="{x(t):.1f}" x2="{x(t):.1f}" y1="0" y2="{height}" class="{"target" if t == 9 else "grid"}"/>'
        f'<text x="{x(t):.1f}" y="{height + 14}" class="tick">{t}</text>'
        for t in range(5, 11)
    )
    chart = f'<svg width="{label_w + chart_w + 40}" height="{height + 20}" class="chart">{ticks}{"".join(rows)}</svg>'

    cards = []
    for g in groups:
        p = now[g]
        points = [history[d.name][g]["score"] for d in earlier if g in history[d.name]] + [p["score"]]
        trail = " → ".join(f"{v:.1f}" for v in points[:1] + points[-3:-1]) if len(points) > 1 else ""
        improvements = "".join(
            f'<li><b>{esc(i["what"])}</b><br><span class="why">{esc(i["why"])}</span></li>'
            for i in sorted(p.get("improvements", []), key=lambda i: i.get("priority", 99))[:3]
        )
        bug_list = "".join(
            f'<li><span class="sev {esc(b["severity"])}">{esc(b["severity"])}</span> {esc(b["what"])}'
            f' <span class="why">({esc(b["screenshot"])})</span></li>'
            for b in p.get("bugs", [])
        )
        pictures = "".join(
            f'<figure><a href="{uri(run / f)}"><img loading="lazy" src="{uri(run / f)}"></a>'
            f'<figcaption>{esc(f)}<br><span class="why">{esc(s["note"])}</span></figcaption></figure>'
            for s in shots.get(g, [])
            for f in s.get("shots", [])
            if (run / f).exists()
        )
        cards.append(
            f'<section id="{esc(g)}"><h2>{esc(g)} <span class="score{" hit" if p["score"] >= 9 else ""}">{p["score"]:.1f}</span>'
            f'<span class="trail">{trail} → {p["score"]:.1f}</span>{sparkline(points)}</h2>'
            f'<p>{esc(p.get("summary", ""))}</p>'
            f'<div class="cols"><div><h3>Top improvements left</h3><ol>{improvements}</ol></div>'
            f'<div><h3>Bugs</h3>{"<ul>" + bug_list + "</ul>" if bug_list else "<p class=why>None found.</p>"}</div></div>'
            f'<div class="shots">{pictures}</div></section>'
        )

    nav = " · ".join(f'<a href="#{esc(g)}">{esc(g)}</a>' for g in groups)
    mem = f"<h2>Memory</h2><pre>{esc(memory)}</pre>" if memory else ""
    page = f"""<!DOCTYPE html><html><head><meta charset="utf-8"><title>Pover UX benchmark · {esc(name)}</title><style>
body{{background:#111216;color:#eceef1;font:14px/1.45 Segoe UI,sans-serif;margin:0 auto;max-width:1400px;padding:24px}}
a{{color:#5eead4}} h1{{margin:0 0 4px}} h2{{font-size:20px;display:flex;align-items:center;gap:12px;margin:0 0 6px}}
h3{{font-size:13px;text-transform:uppercase;color:#9ba1ac;margin:8px 0 4px}}
.kpis{{display:flex;gap:12px;margin:16px 0}} .kpi{{background:#17191d;border:1px solid #24262c;border-radius:8px;padding:12px 16px}}
.kpi b{{display:block;font-size:26px}} .why{{color:#9ba1ac}}
section{{background:#17191d;border:1px solid #24262c;border-radius:8px;padding:16px;margin:16px 0}}
.score{{background:#2b2e35;border-radius:6px;padding:2px 8px}} .score.hit{{background:#1f8f81}}
.trail{{color:#7d838e;font-size:13px;font-weight:400}} .cols{{display:grid;grid-template-columns:2fr 1fr;gap:24px}}
.sev{{border-radius:4px;padding:0 5px;font-size:11px;background:#3d3024;color:#fbbf24}} .sev.medium,.sev.high{{background:#4a1d1d;color:#f87171}}
.shots{{display:grid;grid-template-columns:repeat(auto-fill,minmax(300px,1fr));gap:12px;margin-top:12px}}
figure{{margin:0}} img{{width:100%;border:1px solid #33363d;border-radius:4px}} figcaption{{font-size:12px}}
.chart .lbl{{fill:#eceef1;font-size:12px;text-anchor:end}} .chart .val{{fill:#eceef1;font-size:12px}} .chart .tick{{fill:#7d838e;font-size:11px;text-anchor:middle}}
.chart .grid{{stroke:#24262c}} .target{{stroke:#f5c86a;stroke-dasharray:4 3}} .b1{{fill:#33363d}} .bn{{fill:#2dd4bf}} .bn.hit{{fill:#4ade80}}
.spark polyline{{fill:none;stroke:#2dd4bf;stroke-width:2}} .spark circle{{fill:#2dd4bf}}
pre{{background:#0d0e11;padding:12px;overflow:auto;font-size:11px}}
</style></head><body>
<h1>Pover UX benchmark · {esc(name)}</h1>
<p class="why">{len(index)} scenarios, each screenshotted from replayed real data; {len(groups)} page groups scored by independent reviewers who saw only the screenshots, the feature list and a PoE2 1.0 reference. Target: 9 on every page, no bugs.</p>
<div class="kpis"><div class="kpi"><b>{average:.2f}</b>average score (round 1: {first_avg:.2f})</div>
<div class="kpi"><b>{at_nine} of {len(groups)}</b>pages at 9 or more</div><div class="kpi"><b>{bugs}</b>bugs reported ({"all low" if not serious else f"{serious} medium or high"})</div>
<div class="kpi"><b>{len(earlier) + 1}</b>review rounds</div></div>
<h2>Scores: round 1 (grey) vs {esc(name)} (teal), target 9 dashed</h2>{chart}
<p>{nav}</p>{"".join(cards)}{mem}</body></html>"""
    out = run / "summary.html"
    out.write_text(page, encoding="utf-8")
    print(out)
    return 0


if __name__ == "__main__":
    sys.exit(main())
