"""Writes data/campaign-names-pt.json: the Portuguese (pt-BR client) names of the campaign's areas, and of the bosses,
NPCs, quests, items and places the levelling guide names in English.

    python tools/gen_campaign_names_pt.py            # writes the file and lists what it left out
    python tools/gen_campaign_names_pt.py --check    # only lists, writes nothing

Sources, read once and kept in %LOCALAPPDATA%\\pover-bench\\names-cache (delete a file there to fetch it again):
- poe2db.tw, which shows the game's own data: the /pt/ and /us/ pages of Acts 1-6, paired by the links' targets (areas,
  bosses, monsters, NPCs, quests, quest items) and by the order of each area's map labels; the Keywords page for
  "waypoint" and "checkpoint"; and, for a name the act pages don't pair, its own /pt/ page (its title), found by the
  link poe2db gives that name or by the page name the English makes when the /us/ page there has that very name.
- Guia do Exilado (github.com/zahduk/guia-do-exilado, MIT), renderer/public/data/names-pt.json at a fixed commit:
  areas, bosses and items, taken by that project from poe2db's /pt/ pages. Used where poe2db gives no name.

The English names are those of data/areas.json (areas, by id) and the proper names found in data/guide.json (titles,
notes, optional texts, reward quests and givers) and data/campaign-bonuses.json (title, where, how, options, warn).
A name no source gives is left out and listed; nothing is translated by hand. Derived from a source's name:
- a short form the guide uses ("Draven" for "Draven, the Eternal Praetor") takes the matching part of the full name's
  Portuguese ("Draven, o Pretor Eterno"); a one-word name the client keeps in a longer name ("Tawhoa's Test" ->
  "Teste de Tawhoa") stays as it is;
- a guide name that differs from the game's only by a "the" or an "The" takes the game name's;
- "Waypoint" and "Checkpoint" at the start of a sentence take the client's word with a capital.
"""

import hashlib
import html
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "campaign-names-pt.json"
AREAS = ROOT / "data" / "areas.json"
GUIDE = ROOT / "data" / "guide.json"
BONUSES = ROOT / "data" / "campaign-bonuses.json"
CACHE = Path(os.environ.get("LOCALAPPDATA") or Path.home() / ".cache") / "pover-bench" / "names-cache"

GUIA_COMMIT = "7d63fae255efd324d58904aa3d0a152befd9b363"
GUIA_RAW = f"https://raw.githubusercontent.com/zahduk/guia-do-exilado/{GUIA_COMMIT}/"
POE2DB = "https://poe2db.tw/"
ACTS = range(1, 7)

# Game terms the guide writes in English, and the poe2db Keywords entry whose Portuguese text gives the client's word.
# The keyword titles are plural ("Pontos de Rota"); the singular is read from the entry's own description.
TERMS = {"waypoint": "Waypoints", "checkpoint": "Checkpoints"}

# Capitalised Portuguese words the guide's texts start sentences with or use as common nouns: never part of a name.
PT_WORDS = set("""
A Abra Acampamento Anote Ao Aproveite Arsenal As Ative Atravesse Ato Bônus Cabana Cada Chefes Coloque Complete
Conclua Confira Dá Depois Derrote Destrua Ele Em Encontre Entre Entregue Escolha Explore Faça Fale Fim Habilidade
Interaja Invoque Leve Liberte Mate Missão Na Navegue No Nos Os Passe Passiva Pegue Poção Pontos Prepare-se Procure
Quebre Riquezas Ritual Ruína Siga Suba Tesouro Tesouros Use Viaje Volte Você Árvore Túmulo
""".split())
# English words the guide uses that aren't names.
IGNORE = {"NPCs"}
# Game words the guide uses as common nouns ("pegar o Orb garantido"): no page names them (poe2db's "Orb" page is a
# skill tag), so they are only listed.
GENERIC = {"Basket", "Charm", "Charm Slot", "Flask", "Lesson", "Orb"}
# Lowercase English words allowed inside a name ("Heart of the Tribe", "The King in the Mists", "Pleasure and Pain").
LINKERS = {"of", "the", "in", "and", "to"}

_last_fetch = [0.0]


def fetch(url: str) -> str:
    """The text at url, from the cache when it has it; else one polite request, kept in the cache. A page that
    doesn't exist is "" (and cached as such)."""
    CACHE.mkdir(parents=True, exist_ok=True)
    tail = re.sub(r"[^A-Za-z0-9._-]+", "_", urllib.parse.unquote(url.split("://", 1)[1]))[-80:]
    path = CACHE / f"{hashlib.sha1(url.encode()).hexdigest()[:10]}-{tail}"
    if path.exists():
        return path.read_text(encoding="utf-8")
    wait = 2.0 - (time.monotonic() - _last_fetch[0])
    if wait > 0:
        time.sleep(wait)
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (compatible; campaign-names-generator)"})
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            data = r.read().decode("utf-8")
    except urllib.error.HTTPError as e:
        if e.code != 404:
            raise
        data = ""
    finally:
        _last_fetch[0] = time.monotonic()
    path.write_text(data, encoding="utf-8")
    return data


def page_title(page: str) -> str:
    """The name a poe2db page is about: its og:title, else an NPC page's dialogue heading. "" for a page with neither
    (poe2db answers any name with a page, empty or a list of things tagged with it)."""
    m = re.search(r'<meta property="og:title" content="([^"]*)"', page) or re.search(
        r'<h4 data-tabname="NPCTalk">([^<]+)<', page)
    return html.unescape(m.group(1)).strip() if m else ""


def slug(name: str) -> str:
    """poe2db's page name for an English name: Odyg,_the_Watch_Sergeant -> Odyg%2C_the_Watch_Sergeant."""
    return urllib.parse.quote(re.sub(r"['’]", "", name).replace(" ", "_"), safe="_-")


def text(fragment: str) -> str:
    return re.sub(r"\s+", " ", html.unescape(re.sub(r"<[^>]+>", "", fragment))).strip()


def page_body(page: str) -> str:
    """The page's own content: no navigation, and no Community Wiki tab (written in English on every language)."""
    page = re.sub(r"<script.*?</script>", "", page, flags=re.S)
    page = page[page.find('class="page poe2"'):]
    wiki = page.find('data-tabname="Community Wiki"')
    if wiki >= 0:
        page = page[: page.rfind("<div", 0, page.rfind('class="tab-pane', 0, wiki))]
    return page


LINK = re.compile(r"<a\b([^>]*)>(.*?)</a>", re.S)


def act_links(page: str) -> dict:
    """(link target, kind) -> names shown, for the page's areas, monsters, NPCs, quests and items."""
    out = defaultdict(set)
    for attrs, inner in LINK.findall(page_body(page)):
        href = re.search(r'href="([^"]*)"', attrs)
        if not href or href.group(1).startswith(("#", "http")):
            continue
        cls = (re.search(r'class="([^"]*)"', attrs) or [None, ""])[1]
        hover = (re.search(r'data-hover="([^"]*)"', attrs) or [None, ""])[1]
        kind = "Monster" if "MonsterVarieties" in cls + hover else cls.split()[0] if cls else ""
        name = text(inner)
        if kind and name and kind not in ("dropdown-item", "nav-link"):
            out[(re.sub(r"^/(pt|us)/", "", href.group(1)), kind)].add(name)
    return out


ROW = re.compile(r'<tr><td><a class="WorldAreas"[^>]*href="([^"]+)">.*?</tr>', re.S)
LABEL = re.compile(r'<div class="[^"]*"><span style="vertical-align: top;"><img src="([^"]+)"[^>]*/>(.*?)</span>', re.S)


def map_labels(page: str) -> dict:
    """Area link target -> [(icon, label)] of the map labels the area table shows for it, in order."""
    out = defaultdict(list)
    for row in ROW.finditer(page_body(page)):
        out[row.group(1)] += [(os.path.basename(icon), text(label)) for icon, label in LABEL.findall(row.group(0))]
    return out


def keywords(page: str) -> dict:
    found = re.findall(r'<a href="([^"]+)" class="strong fontinSmallCaps">(.*?)</a><div class="fontinRegular">(.*?)</div>',
                       page, re.S)
    return {href: (text(name), text(desc)) for href, name, desc in found}


class Names:
    """English -> Portuguese, from several sources in order of trust; disagreements kept for the report."""

    def __init__(self):
        self.pt, self.source, self.conflicts = {}, {}, []

    def add(self, en: str, pt: str, source: str):
        if not en or not pt:
            return
        if en not in self.pt:
            self.pt[en], self.source[en] = pt, source
        elif self.pt[en] != pt and (en, pt) not in [(c[0], c[3]) for c in self.conflicts]:
            self.conflicts.append((en, self.pt[en], self.source[en], pt, source))


def strip_the(name: str) -> str:
    return re.sub(r"^The ", "", re.sub(r", the ", ", ", name))


def gather() -> tuple:
    """(names, area names, terms) from every source."""
    names, areas = Names(), Names()
    us_slugs = {}
    for act in ACTS:
        pt_page, us_page = fetch(f"{POE2DB}pt/Act_{act}"), fetch(f"{POE2DB}us/Act_{act}")
        pt, us = act_links(pt_page), act_links(us_page)
        for key in sorted(us):
            for en in sorted(us[key]):
                us_slugs.setdefault(en, key[0])
                for p in sorted(pt.get(key, ())):
                    (areas if key[1] == "WorldAreas" else names).add(en, p, f"poe2db Act {act}")
        # Wiki links name more bosses and NPCs than the tables: their targets, for the entity pages below.
        for attrs, inner in LINK.findall(us_page):
            href = re.search(r'href="(?:/us/)?([A-Z][^"#]*)"', attrs)
            if href and text(inner):
                us_slugs.setdefault(text(inner), href.group(1))
        pt_labels, us_labels = map_labels(pt_page), map_labels(us_page)
        for slug, labels in sorted(us_labels.items()):
            other = pt_labels.get(slug, [])
            if [i for i, _ in labels] != [i for i, _ in other]:
                # Lists of different lengths: pair only the labels whose icon appears once in both.
                once = lambda lst: {i for i, _ in lst if [j for j, _ in lst].count(i) == 1}
                common = once(labels) & once(other)
                labels = [x for x in labels if x[0] in common]
                other = sorted((x for x in other if x[0] in common), key=lambda x: [i for i, _ in labels].index(x[0]))
            for (_, en), (_, p) in zip(labels, other):
                names.add(en, p, f"poe2db Act {act} map")
    guia = json.loads(fetch(GUIA_RAW + "renderer/public/data/names-pt.json"))
    for section, into in (("areas", areas), ("monsters", names), ("items", names)):
        # Under poe2db's English when it differs only by a "The" (Guia's "Molten Vault" is poe2db's "The Molten
        # Vault"), so a disagreement shows.
        same = {strip_the(en): en for en in into.pt}
        for en, p in sorted(guia[section].items()):
            into.add(same.get(strip_the(en), en), p, "Guia do Exilado")
    pt_kw, us_kw = keywords(fetch(POE2DB + "pt/Keywords")), keywords(fetch(POE2DB + "us/Keywords"))
    terms = {}
    for term, href in TERMS.items():
        if href in pt_kw and us_kw.get(href, ("",))[0] == href:
            plural = pt_kw[href][0]
            # The singular as the description writes it ("um ponto de rota"), lowercase like the guide's text.
            single = re.search(r"\b(?:um|uma|o|a) (" + re.escape(plural.lower()).replace("pontos", "ponto") + r")\b",
                               pt_kw[href][1])
            terms[href] = plural
            if single:
                # As the guide writes it inside a sentence, and at the start of one ("Waypoint para The Grim Tangle").
                terms[term] = single.group(1)
                terms[term.capitalize()] = single.group(1)[0].upper() + single.group(1)[1:]
    return names, areas, terms, us_slugs


def guide_texts() -> list:
    """Every text of the guide and the bonuses a name can appear in."""
    out = []
    for act in json.loads(GUIDE.read_text(encoding="utf-8"))["acts"]:
        for step in act["steps"]:
            out += [step["title"], *step.get("notes", [])]
            for opt in step.get("optionals", []):
                out.append(opt["text"])
                out += [opt["reward"].get("quest", ""), opt["reward"].get("from", "")] if "reward" in opt else []
            for reward in step.get("rewards", []):
                out += [reward.get("quest", ""), reward.get("from", "")]
    for bonus in json.loads(BONUSES.read_text(encoding="utf-8"))["bonuses"]:
        out += [bonus["title"], bonus["where"], bonus["how"], bonus.get("warn", "")]
        # An option names its pick before a colon ("Kaom's Lesson: 30% increased ..."); the rest is stat text, and so
        # are options without one.
        out += [o.split(":")[0] for o in bonus.get("options", []) if ":" in o]
    return [t for t in out if t]


WORD = r"[A-ZÀ-Ý][\w'’-]*"
CANDIDATE = re.compile(rf"{WORD}(?:(?:,? (?:the |of )?|(?: (?:{'|'.join(sorted(LINKERS))}))+ ){WORD})*")


def trim(words: str, known: set) -> str:
    """A run without the Portuguese words before the name ("Derrote The Crowbell"), unless the run is a known name
    ("A Crown of Stone")."""
    tokens = words.split(" ")
    while tokens and tokens[-1] in LINKERS:
        tokens.pop()
    for i in range(len(tokens)):
        name = " ".join(tokens[i:])
        if name in known or tokens[i] not in PT_WORDS:
            return name
    return ""


def extract(texts: list, known: set) -> list:
    """The English proper names in the texts: runs of capitalised words (with "of", "the" and the like between them,
    and "X, the Y" titles), less the Portuguese words that start sentences. A run with a comma that isn't a known name
    is two names ("Tavakai, Asala e Doryani")."""
    found = set()
    for t in texts:
        t = re.sub(r"\{[^}]*\}", " ", t)  # {g:cold_res} placeholders
        for m in CANDIDATE.finditer(t):
            name = trim(m.group(0), known)
            parts = [name] if name in known else [trim(p, known) for p in re.split(r", (?=[A-ZÀ-Ý])", name)]
            for part in parts:
                if part and part not in IGNORE and not re.fullmatch(r"[IVX]+", part):
                    found.add(part)
    return sorted(found)


def main() -> None:
    sys.stdout.reconfigure(encoding="utf-8")
    check = "--check" in sys.argv
    names, area_names, terms, us_slugs = gather()

    # Areas, by id: the game name as areas.json has it, or with/without a leading "The".
    area_pt, missing_areas = {}, []
    by_stripped = defaultdict(list)
    for en in area_names.pt:
        by_stripped[strip_the(en)].append(en)
    area_list = json.loads(AREAS.read_text(encoding="utf-8"))["areas"]
    for area in area_list:
        en = area["name"]
        key = en if en in area_names.pt else next(iter(by_stripped.get(strip_the(en), [])), None)
        if key:
            area_pt[area["id"]] = area_names.pt[key]
        else:
            missing_areas.append(f"{area['id']} {en}")
    area_en = {a["name"] for a in area_list}

    # Every known English name, areas included, so the extractor finds them whole.
    lookup = dict(area_names.pt)
    lookup.update(names.pt)
    stripped = defaultdict(set)
    for en, p in lookup.items():
        stripped[strip_the(en)].add(en)
    texts = guide_texts()
    extracted = [n for n in extract(texts, set(lookup) | set(stripped) | set(us_slugs)) if n not in area_en]

    def resolve(en: str):
        """(Portuguese, how) for an English name of the guide, or None."""
        if en in lookup:
            return lookup[en], ""
        if stripped.get(strip_the(en)):
            game = sorted(stripped[strip_the(en)])[0]
            return lookup[game], f"the game's {game!r}"
        # A short form: the part before the comma of a full name, or its first word when both languages keep it.
        hits = set()
        for full, p in lookup.items():
            if full.startswith(en + ", ") and p.count(", ") == 1 and full.count(", ") == 1:
                hits.add((p.split(", ")[0], full))
            elif full.startswith(en + " ") and " " not in en and p.split(" ")[0].rstrip(",") == en:
                hits.add((en, full))
        # A one-word name the client keeps as it is in a longer name ("Tawhoa's Test" -> "Teste de Tawhoa").
        if not hits and re.fullmatch(r"[A-Z][a-z]+", en):
            word = re.compile(rf"(?<![\w']){en}(?![\w])")
            hits = {(en, full) for full, p in lookup.items() if full != en and word.search(full) and word.search(p)}
        if len({h[0] for h in hits}) == 1:
            return next(iter(hits))[0], f"from {'; '.join(sorted(h[1] for h in hits))}"
        return None

    # A name no source pairs: its own poe2db page, under the link poe2db gives that name, else under the page name
    # the English name makes, if the /us/ page there has that very name.
    extracted = [n for n in extracted if n not in terms]
    for en in extracted:
        if en in GENERIC or resolve(en):
            continue
        linked = next((n for n in (en, "The " + en) if n in us_slugs), None)
        if linked:
            pt = page_title(fetch(f"{POE2DB}pt/{us_slugs[linked]}"))
        else:
            us = page_title(fetch(f"{POE2DB}us/{slug(en)}"))
            pt = page_title(fetch(f"{POE2DB}pt/{slug(en)}")) if us == en else ""
        if pt:
            lookup[en] = pt
            names.add(en, pt, "poe2db page")

    out_names, derived, missing = {}, [], []
    for en in extracted:
        found = resolve(en)
        if found:
            out_names[en] = found[0]
            if found[1]:
                derived.append(f"{en} -> {found[0]}  ({found[1]})")
        else:
            missing.append(en)
    for term, p in terms.items():
        out_names[term] = p

    source = (
        "poe2db.tw /pt/ and /us/ pages (Acts 1-6, Keywords, boss/NPC pages), which show the game's own pt-BR data, "
        "paired by link and map label; areas, bosses and items missing there from Guia do Exilado "
        f"(github.com/zahduk/guia-do-exilado, MIT, commit {GUIA_COMMIT[:7]}, renderer/public/data/names-pt.json, also "
        "from poe2db /pt/). Built by tools/gen_campaign_names_pt.py; names no source gives are left out."
    )
    data = {"_source": source, "areas": area_pt, "names": out_names}

    print(f"areas: {len(area_pt)}/{len(area_list)}; names: {len(out_names) - len(terms)}/{len(extracted)} (+{len(terms)} terms)")
    for title, rows in (("areas left out", missing_areas), ("names left out", missing), ("derived", derived)):
        print(f"\n{title} ({len(rows)}):")
        for row in rows:
            print("  " + row)
    print("\ndisagreements (kept first):")
    for en, a, sa, b, sb in names.conflicts + area_names.conflicts:
        if en in out_names or en in area_en:
            print(f"  {en}: {a!r} ({sa}) vs {b!r} ({sb})")
    if not check:
        OUT.write_text(json.dumps(data, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
        print(f"\nwrote {OUT}")


if __name__ == "__main__":
    main()
