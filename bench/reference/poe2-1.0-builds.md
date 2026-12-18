# Path of Exile 2 1.0.0: builds, gems, passives, Path of Building

The tags mean the same as in `poe2-1.0-overview.md`.

## Gems
- **Skills come from gems, not from items.** The exception is weapons and some uniques that *grant* a skill: staves grant a spell, and many 1.0 reworked uniques grant skills such as Werewolf Pack, Flamewalker or Guillotine. **[official/data]**
- **Uncut gems.** Skill gems are made by "cutting" an **Uncut Skill Gem** of a given level into any skill of that level or lower that you choose. **Uncut Support Gems** and **Uncut Spirit Gems** work the same way for supports and Spirit (persistent) skills. **[community]** New in 1.0: **the Hooded One can reshape** skill and support gems **for gold**, turning them back into an uncut gem of the matching type and level. **[official]**
- **Gem levels.** Skill gems normally go up to **level 20**. Higher levels come from +level modifiers and corruption. In 1.0, staff and wand +level modifiers are capped lower (see the crafting file). **[official/community]**
- **Gem quality** is raised with the Gemcutter's Prism.
- **Support sockets live on the skill gem**, not on items. A skill gem starts with a few support sockets. **Lesser / Greater / Perfect Jeweller's Orbs** set it to **3 / 4 / 5** support sockets. **[data]** Supports are "socketed into" skills in the Skills panel.
- **Support gem rules.** A support only fits skills with matching tags. Each support gem can only be used once across your skills (one copy rule) **[community; unverified for 1.0 edge cases]**. Many supports come in **tiers named with Roman numerals** (I, II, III). 1.0 renamed many of them, for example Rupture → **Compound Fracture**, Ambush → **Find Weakness**, Overcharge → **Overamplification**, Pin I → **Pin**, Fresh Clip II → **Rapid Clip**, Elemental Armament III → **Elemental Conflux** (see the patch-notes file). **[official]**
- **Lineage supports** are named, drop-only support gems (for example Sin's Lament, Darktongue's Reproach, Greatwolf's Bane, Hyrri's Draw, Innocence's Ambition, Lundara's Gale, Meginord's Pride, Ngamahu's Fire, Sevira's Devotion, Sevira's Malice, Silas' Hunger, Solerai's Spite, Viridi's Lead, all new in 1.0). They are traded and priced like uniques; poe.ninja has a table for them. **[official/community]**
- **Spirit**: a resource reserved by persistent skills (auras, heralds, minions, buffs). It comes from quests and gear (for example sceptres and some implicits). The 1.0 keystone **Embrace the Night** sets Spirit to zero in exchange for **Nightguard**. **[official]** How much Spirit each campaign reward gives in Acts 5–6 is **[unverified]**.
- **Meta gems** (for example Cast on … / Invocation-style skills) and **Kalguuran** skill gems exist. Kalguuran gems are levelled with **Thaumaturgic Flux**. **[data]**
- 1.0 skill renames to check in an app: **Galvanic Shards → Shockburst Shards**, **Shockburst Rounds → Galvanic Rounds** (the two names swapped), **Mirage Archer → Projected Mirage**. **[official]**
- New skills: Duelist sword skills (Cyclone, Rain of Steel, Worldcutter, Charged Slash, Earthrend, Rending Dash, …) and Shadow dagger and trap skills (Blade Vortex, Ethereal Knives, Fire Trap, Freezing Trap, Cobra Lash, Viper Strike, Whirling Blades, Shroud, …). The **Volatility** buff and its supports were **deleted**. **[official]**

## Passive tree
- There is one shared passive tree. Each class starts at its own spot, and pairs of classes share an area: Duelist/Mercenary, Shadow/Monk, Ranger/Huntress, Witch/Sorceress, Warrior (and Druid). 1.0 added 140 Duelist passives and 166 Shadow passives. **[official]**
- **Every character got a free full passive refund in 1.0.** **[official]**
- **Jewel sockets**: now **63**, placed behind notables. They are no longer on attribute "highways". **[official]**
- **New keystones in 1.0:** Emergency Aid, Trarthan Ingenuity, Arcane Archery, Withering Disintegration, Indomitable Will, Embrace the Night. **Reworked:** Pain Attunement, Unwavering Stance. **Dance with Death was removed** (the 11 Dec update first said it was reworked, then removed it; items that had it now have Withering Disintegration). **[official]**
- Almost all **increased critical hit chance**, bleed/poison chance, and Armour Break, Blind, Daze and Impale sources were **removed from the tree**. Max-charge sources were cut down to +1 notables. **[official]**
- **Weapon sets and weapon-set passive points.** The character has two weapon sets (I/II). Some passive points can be assigned to only one weapon set ("weapon set passive points"), and they apply while that set is active. Campaign skill books give these points along with regular ones (logs show "2 Weapon Set Passive Skill Points"). The **Master at Arms** node **Manifold Master** "Gain an additional Weapon Set" adds a third set. **[community/data]**
- Exact totals at level 100 (regular points from levels plus quest books, and weapon-set points) are **[unverified]** for 1.0. Don't fail an app on a total unless it is clearly impossible.
- **Ascendancy points** come from the ascendancy trials (Trial of the Sekhemas, Trial of Chaos, and others). Every class has 2–4 ascendancies (see the overview table). 1.0 shows multi-choice ascendancy nodes as a list, and characters had to pick again. **[official]**

## Path of Building (PoB) for PoE2
- The community tool is **Path of Building Community for PoE2** ("PathOfBuilding-PoE2"). It is separate from PoE1's PoB.
  - **v0.25.0 (2026-12-11)** added the 1.0 tree (tree version **`1_0`**). Weapon sets are stored as `weaponSet` 1–3.
  - **v0.26.0 (2026-12-14)** added the 1.0 skills (Duelist, Shadow, traps; about 279 gems).
  - An app reading builds from older PoB versions may lack 1.0 skills. **[community]**
- **Sharing builds:**
  - **PoB code**: a long base64-style string. It is zlib-compressed PoB XML, made URL-safe with `-` and `_`.
  - **Paste sites**: **pobb.in** (the usual one), also pastebin.com. PoB can import from those links.
  - **poe.ninja builds** (`poe.ninja/poe2/builds`): ladder snapshots of characters, which can be exported to PoB.
  - **Maxroll** and **Mobalytics** planners/guides with their own build links. Maxroll planners can be imported into PoB. **[community]**
- Import from the game account (character import) needs the profile's characters tab to be public. **[community]**

## Character stats commonly shown
- **Life**, **Mana**, **Energy Shield (ES)**, **Spirit**, **Runic Ward** (a newer defence; Alloys and runes refer to it), and **Nightguard** (Embrace the Night only).
- **Armour**, **Evasion Rating**, **Deflection Rating**, **Block chance**, **Stun/Ailment Threshold**.
- **Resistances**: Fire, Cold, Lightning, **Chaos**. The default **maximum is 75%** for each. "Maximum resistance" modifiers can raise it; **90%** is the usual hard ceiling. The endgame penalty brings displayed resistances down by **60%** (see the overview). An app saying "capped" should mean at the character's current maximum, normally 75%. **[community/data]**
- **Exposure** lowers enemy resistances by **−30%** by default in 1.0 (was −20%). **[official]**
- **Charm slots**: up to 6 in 1.0.
- **DPS**: PoB's "Total DPS", "Hit DPS" and damage-over-time numbers are estimates under PoB's configuration. They depend on toggles such as enemy type, charges and buffs. The in-game Skills panel also shows damage estimates; 1.0 fixed those to account for things like Lucky/"cannot crit". Two tools showing different DPS doesn't by itself mean one is wrong. **[community/official]**
- 1.0 combat changes that affect stat readouts: Poison base duration **4 s**, Bleeding magnitude **30%** of the hit's physical damage per second (8 s on monsters), Ignite **5 s**, Arcane Surge **8 s**, Critical Weakness gives **+1% total** crit per stack with up to 10 stacks, Fully Broken Armour gives **+25%** physical damage taken, Impale is limited to **20** stacks by default. **[official]**
