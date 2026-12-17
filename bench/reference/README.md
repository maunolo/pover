# PoE2 1.0.0 reference for UX review

A self-contained reference for checking whether a third-party Path of Exile 2 overlay uses correct game terms, rules and numbers for **version 1.0.0** (launched 2026-12-11, league **Conquerors of Wraeclast**). Compiled 2026-12-17.

| File | Contents |
|---|---|
| [poe2-1.0-overview.md](poe2-1.0-overview.md) | League, campaign (Acts 1–6, no Interludes), classes and ascendancies, endgame (Atlas, Waystones T1–16, Tablets; Relics are Trial items), trade and economy, rarity colours, item classes (1.0 shield split, Bladed Spear), item level, quality, augment sockets, corruption and Vaal currency |
| [poe2-1.0-crafting.md](poe2-1.0-crafting.md) | Every main crafting currency with its in-game text, the Fracturing Orb's 1.0 rules, Omens, Essences, Desecration, Catalysts, Fluxes, Alloys, Forgemarks/Bloodmarks and the Forgemaster's Bench, affix limits, 1.0 modifier changes |
| [poe2-1.0-builds.md](poe2-1.0-builds.md) | Gems (uncut, levels, support sockets, lineage supports, renames), passive tree and weapon sets, Path of Building for PoE2 and build sharing, common character stats and resistance caps |
| [poe2-1.0-regex-and-filters.md](poe2-1.0-regex-and-filters.md) | Stash/vendor search syntax and length limit, common regex uses, loot filter basics and the effect of the 1.0 class changes |
| [poe2-1.0-patch-notes.md](poe2-1.0-patch-notes.md) | The main 1.0.0 patch-note points, including the dated "Updates for …" sections, renames and removals |

## How to use the tags
- **[official]**: from GGG's 1.0.0 patch notes (pathofexile2.com/community/post/683). An app that contradicts it is wrong.
- **[data]**: from game data as shown on poe2db.tw. It is quoted game text, so treat it as authoritative.
- **[community]**: standard player knowledge or third-party tools. Contradicting it is probably an error, but check the context.
- **[unverified]**: not confirmed for 1.0. **Don't mark an app wrong on these alone.** At most, flag them as "check".

## Things that vary and must not be judged against fixed numbers
- Currency exchange rates (Exalted / Chaos / Divine), item prices, poe.ninja values, and the number of listings.
- Trade site league IDs and the availability of private leagues.
- DPS and defence totals. These depend on Path of Building's configuration and version (PoB for PoE2 0.25.0 added the 1.0 tree; 0.26.0 added the 1.0 skills).

## Known gaps
- poe2wiki.net blocks automated fetches (an anti-bot check), so nothing here was taken from it.
- These details are not in any official text and are marked [unverified]:
  - the in-game search's 250-character limit;
  - exact socket limits per base;
  - the side and level rules for Forgemarks;
  - total passive and weapon-set points at level 100;
  - Spirit from the Acts 5–6 rewards;
  - catalyst quality caps.
- The trade site and poe.ninja APIs were deliberately not queried.
