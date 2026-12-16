# Third-party notices

Pover reuses data files from other open-source projects. They live in `data/` and are embedded in the binary.

| File | Source | License |
|---|---|---|
| `data/guide.json`, `data/en/guide.json` | [Guia do Exilado](https://github.com/zahduk/guia-do-exilado) campaign guide | MIT |
| `data/campaign-bonuses.json`, `data/en/campaign-bonuses.json` | Guia do Exilado (community guide checked against poe2db); Acts 5–6 written for Pover from 1.0 guides and where the game logged each book | MIT |
| `data/areas.json` | Guia do Exilado, derived from [Exile-UI](https://github.com/Lailloken/Exile-UI) (original data from Path of Building and poedb); 1.0's area levels and Acts 5–6 from the game's own log, by `tools/gen_areas.py` | MIT; game text © Grinding Gear Games |
| `data/map-mods.json` | Guia do Exilado, patterns derived from Exile-UI; Portuguese patterns from the Portuguese trade site | MIT |
| `data/names-pt.json` | Guia do Exilado: Portuguese names of item classes, bases, uniques and items from [poe2db](https://poe2db.tw/pt/) (1.0's two-hand swords and a few other bases added from its /pt/ pages) | MIT; game text © Grinding Gear Games |
| `data/atlas-maps.json` | Guia do Exilado, derived from Exile-UI (endgame maps and their bosses) | MIT |
| `data/stash-tabs.json` | Guia do Exilado, from Exile-UI's stash-ninja (where each slot of the special stash tabs sits, and its poe.ninja id) | MIT |
| `data/runeshape-rewards.json` | Guia do Exilado: the Remnant rewards poe.ninja prices, from [poe2db](https://poe2db.tw/us/Runeshape_Combinations); categories set from the trade site's exchange groups | MIT; game text © Grinding Gear Games |
| `data/item-mods.json` | Modifier texts per item class from [poe2db](https://poe2db.tw/us/Modifiers), checked against the trade site's stat list; built by `tools/gen_item_mods.py` | Game text © Grinding Gear Games |
| `data/craft-mods.json` | Prefixes and suffixes per item kind with their levels, families, spawn weights and roll ranges, the Abyssal Lords' desecrated modifiers, the essences and the paths of the bases' pictures, from [poe2db](https://poe2db.tw/us/Modifiers)'s modifier calculator, and the paths of the currency pictures from the trade site's static list; built by `tools/gen_craft_mods.py` | Game text © Grinding Gear Games |
| `data/augments.json` | Augments (runes, soul cores, idols...) and their effects per item group from [poe2db](https://poe2db.tw/us/Augment); built by `tools/gen_augments.py` | Game text © Grinding Gear Games |
| `data/base-stats.json` | The bases' armour, evasion, energy shield, Runic Ward, block chance, augment socket limit and quality, for the bases of `data/craft-mods.json`, from the base data [Path of Building Community (PoE2)](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2) ships (`src/Data/Bases/*.lua`); built by `tools/gen_base_stats.py` | MIT; game data © Grinding Gear Games |
| `data/unique-art.json` | The paths of the uniques' pictures on poe2db's image server, from [poe2db](https://poe2db.tw/us/Unique_item)'s unique item list; built by `tools/gen_unique_art.py` | Game art © Grinding Gear Games |
| `data/gem-art.json` | The paths of the skill, spirit, support and lineage gems' icons on poe2db's image server, from [poe2db](https://poe2db.tw/us/Gem)'s gem list; built by `tools/gen_gem_art.py` | Game art © Grinding Gear Games |
| `data/base-art.json` | The item classes of the flask and charm bases and the paths of their pictures on poe2db's image server, from [poe2db](https://poe2db.tw/us/Life_Flasks)'s Life_Flasks, Mana_Flasks and Charms pages; built by `tools/gen_base_art.py` | Game art © Grinding Gear Games |
| `data/stat-wordings.json` | The game's other wordings of stats the trade site lists in one wording, from the stat descriptions [Path of Building Community (PoE2)](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2) ships (`src/Data/StatDescriptions/stat_descriptions.lua`), checked against the trade site's stat list; built by `tools/gen_stat_wordings.py` | MIT; game text © Grinding Gear Games |
| `data/regex/*.json` | Bases, tablet and relic types and their modifiers, in English and Portuguese, from Guia do Exilado; generated from [poe2db](https://poe2db.tw/us/) by its `dataParser/import-poe2db-regex.mjs`; 1.0's bases from `data/craft-mods.json`, their Portuguese names from the Portuguese trade site, by `tools/gen_regex_bases.py` | MIT; game text © Grinding Gear Games |

Parts of the logic (campaign auto-advance, timer rules, level ranges, waystone rating, item text parsing) are ports of
the Guia do Exilado TypeScript code to Rust, as are the stash tab slot layout (itself a port of Exile-UI's
`Init_stash()`), the map run log, the regex library searches, the item base,
tablet and relic search builders and the reading of items copied on a Portuguese client. The text input widget is
adapted from the `input` example of
[GPUI](https://github.com/zed-industries/zed) (Apache-2.0).

The icons of item classes, tablet and relic types and the regex page's tabs (`assets/icons/`, fetched by
`tools/gen_type_icons.py`) are from [game-icons.net](https://game-icons.net), by Lorc, Delapouite, Carl Olsen, Lucas
and Willdabeast, under [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). Pover keeps only their shapes (the
black background square is removed) and tints them with its theme.

The Build page runs the player's own install of [Path of Building Community (PoE2)](https://github.com/PathOfBuildingCommunity/PathOfBuilding-PoE2)
(MIT), which is not part of Pover. `crates/pover/src/pob/headless.lua` is adapted from PoB's `src/HeadlessWrapper.lua`
(MIT, Copyright (c) 2016 David Gowor; license below); the idea of running PoB headless
through its own LuaJIT comes from Guia do Exilado. The Passive tree tab draws the tree from the player's PoB (its
copy of the game's tree data, read while running, never shipped with Pover): close up, each passive's icon and frame
and each socketed jewel's picture are read from that PoB's `TreeData` folder (game art © Grinding Gear Games, not part
of Pover), sized and dimmed as PoB's `PassiveTreeView.lua` draws them; further away, plain shapes. Its curved lines
bend as `PassiveTreeView.lua` draws them.

The Crafting page shows pictures of currency and item bases. They are not part of Pover: it downloads them while
running, from the official image server and from poe2db's, and keeps them in its cache folder. Game art © Grinding
Gear Games.

Path of Exile is a trademark of Grinding Gear Games. This project is not affiliated with GGG.

## Guia do Exilado (MIT)

```
MIT License

Copyright (c) 2026 Guia do Exilado contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Exile-UI (MIT)

```
MIT License

Copyright (c) 2022 Lailloken

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Path of Building Community (MIT)

```
Copyright (c) 2016 David Gowor

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
