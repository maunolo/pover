# Path of Exile 2 1.0.0: overview

Reference for checking game terms in a third-party overlay. Compiled 2026-12-17.

How sure each statement is:
- **[official]**: from the 1.0.0 patch notes (pathofexile2.com/community/post/683, including its dated "Updates for …" sections).
- **[data]**: from poe2db.tw, which reads the game's own data files. Item descriptions are quoted as the game writes them.
- **[community]**: common player knowledge or third-party tools. These are reliable but not official, so be a little more lenient when judging them.
- **[unverified]**: plausible but not confirmed for 1.0. Don't fail the app on these alone.

## Release and league
- Content Update 1.0.0, "Path of Exile 2: Full Release", launched 2026-12-11 (19:00 UTC per community trackers). **[official]**
- The challenge league is **Conquerors of Wraeclast**. It comes in Standard, Hardcore and Solo Self-Found (SSF) versions, and private leagues can be made from each. If you die in Hardcore Conquerors of Wraeclast, the character moves to Standard Conquerors of Wraeclast. The permanent leagues are **Standard** and **Hardcore**. **[official]**
- The Early Access leagues are closed to new characters, but existing EA characters and items can still be played. **[official]**
- The exact league IDs the trade site uses (for example a "HC"/"SSF" prefix) are **[unverified]**. The app should take them from the trade site's league list rather than hard-coding them.
- The league mechanic: Varric and his mercenaries, troops recruited at points of interest in the campaign, supply caches, and battles. In the endgame you build a stronghold and choose one of **three factions**, each with its own fortress and troops. Castles have treasury rooms that drop a new crafting material, the **Forgemarks/Bloodmarks** (see the crafting file). Commanders can run Waystones for you in real time. After the endgame storyline there is also a global faction war over 100+ castles. **[official]**
- Challenge rewards: pieces of the Lordsworn Armour Set at 2, 4, 6 and 8 challenges, and a Totem Pole hideout decoration. **[official]**
- Hotfixes: a 1.0.0 hotfix (crash fixes) came out around launch, and community trackers report a **1.0.0b** on about 2026-12-14 (Conquerors battle fixes). **[unverified details]**
- New platforms: macOS (standalone and Steam). New language: Turkish. There is also an option to show English item names when playing in another language. **[official]**

## Campaign
- There are **six acts**. 1.0 adds **Acts 5 and 6** (24 areas in total, set in Oriath; the story ends with the Twilight Order and the Beast). **[official]**
- **The Interludes have been removed**, and their content moved elsewhere. EA characters who were in the Interludes were moved to **Kingsmarch, the Act 4 town**. Removed quests: Recruit the Ezomytes, Recruit the Maraketh, Recruit the Vaal, Clearing the Way, Howling Winds, Siege of Oriath. An app that still mentions "Interludes" or "Act 4 → Interlude" for 1.0 is out of date. **[official]**
- After Act 6 you go to the endgame town and the Atlas.
- Elemental resistance penalty by level, from poe2db's table: 0 at level 1, −10 at 16, −20 at 33, −30 at 45, −40 at 54, −50 at 60, **−60 at 65** (endgame). **[data]** Earlier versions tied the penalty to act completion. Exactly how 1.0 applies it is **[unverified]**.

## Classes and ascendancies (1.0)
There are 10 playable classes. 1.0 adds **Duelist** and **Shadow**. **[official]**

| Class | Ascendancies |
|---|---|
| Warrior | Titan, Warbringer, Smith of Kitava |
| Mercenary | Tactician, Witchhunter, Gemling Legionnaire |
| Ranger | Deadeye, Pathfinder |
| Huntress | Amazon, Spirit Walker, Ritualist |
| Witch | Infernalist, Blood Mage, Lich, Abyssal Lich |
| Sorceress | Stormweaver, Chronomancer, Disciple of Varashta |
| Monk | Invoker, Acolyte of Chayula, Martial Artist |
| Druid | Oracle, Shaman |
| **Duelist** (new) | **Knight**, **Master at Arms** |
| **Shadow** (new) | **Assassin**, **Infiltrator** |

Source: the poe2db ascendancy list **[data]**. The patch notes have section headings for most of these. The game data also lists **Marauder** and **Templar**, but with no ascendancies, and nothing in 1.0 makes them playable. An app offering them as 1.0 classes is wrong.

Spelling: the game writes "Witchhunter" in skill text, while the patch-note heading says "Witch Hunter". Both are seen.

## Endgame
- **Atlas.** The **Core Atlas Tree** was rebuilt for 1.0 and needs **75 points** to fill. Points now come only from maps with icons in the fortress or from quest objectives. Killing a league pinnacle boss gives **3** points in that mechanic's Atlas tree (was 6), except Expedition. **[official]**
- **Waystones** are the map items, **Tier 1–16**, mapping to **area level 65–80** (T1 = 65 … T16 = 80). **[data]** 1.0 Waystone popups also show the area's monster level. **[official]** Waystones are Normal, Magic or Rare and are modified with the usual currency. Preserved Vertebrae desecrates a rare Waystone. **[data]** The 3-to-1 recipe at the Reforging/Forgemaster's Bench turns **3× Waystone (Tier N) into 1× Tier N+1** (3× T1 → T2 … 3× T14 → T15). **[data]**
- **Precursor Towers / Tablets.** Finishing a Precursor Tower map (activating the beacon after the boss) reveals the area around it and gives a **Tablet**. Tablets go in the Map Device to add mechanics to maps. The basic tablet types are Breach, Expedition, Delirium, Ritual, Irradiated, Overseer (empowers the map boss), Abyss and Temple (adds Vaal Beacons). Each has **"10 uses remaining"**; some unique tablets have 1 use. Tablets roll prefix and suffix modifiers. **[data]**
- **Relics are not an Atlas item.** Relics (Amphora, Vase, Seal, Tapestry, Incense, …) belong to the **Trial of the Sekhemas** ascendancy trial and are destroyed when applied to a trial. **[data]** An app that puts relics under Atlas or maps has this wrong.
- **Atziri's Temple** (Vaal content from the earlier "Fate of the Vaal" update) still exists in 1.0, with Temple Tablets and Atziri fixes in the 1.0 notes. **[official]**
- Ascendancy trials: Trial of the Sekhemas (Honour, Relics, Zarokh, the Temporal) and Trial of Chaos (Inscribed Ultimatum). **[data]**

## Trade and economy
- **Currency in use.** **Exalted Orb** is the everyday unit of trade, **Divine Orb** the high-value unit, and **Chaos Orb** sits in between. The rates **vary by league and over time** (they often move fast in the first days of a league). A reference doc can't fix them, so any rate the app shows must come from live data and be labelled as such. **[community]**
- **Mirror of Kalandra** is the rarest currency. It makes a Mirrored copy of an item. **[data]**
- **Currency Exchange**: an in-game order book for trading currency and stackables. The 1.0 notes mention its panel and a fix for rate text with decimals. **[official]**
- **In-game Trade Market**: an in-game panel for searching listings. 1.0 improved its quick search, focuses the search box automatically, and lets filters be toggled. **[official]**
- **Trade website: `https://www.pathofexile.com/trade2`** (PoE2's trade site, separate from PoE1's `/trade`). Searches are per league. The listing-status filter can show listings you can buy instantly versus in-person trades. **[community]**
- **poe.ninja** (`poe.ninja/poe2/...`) is a third-party site for prices (economy) and builds. At the 1.0 league start its PoE2 economy pages gave values in **Exalted Orbs**, with a Divine conversion. Its item categories don't always match the trade site's groups (for example Ritual fragments and Vaal orbs are filed differently). **[community]**
- **Gold** is a non-tradable currency used at vendors, for gambling and for some services (for example the Hooded One reshaping gems into uncut gems for gold, new in 1.0). **[official]**

## Item rarities and colours
| Rarity | Name colour (commonly used hex) |
|---|---|
| Normal | white / light grey (`#C8C8C8`) |
| Magic | blue (`#8888FF`) |
| Rare | yellow (`#FFFF77`) |
| Unique | orange-brown (`#AF6025`) |
| Gem | teal (`#1BA29B`) |
| Currency | light tan/beige (`#AA9E82`) |

The hex values are the long-standing in-game and loot-filter defaults shared with PoE1. **[community]** Small shade differences in an overlay are a style choice, not an error. Swapping colours (for example magic shown yellow) is an error.

Other text tags shown on items: **Corrupted** (red), **Mirrored**, **Unidentified**, **Fractured** modifiers (shown distinctly; 1.0 made crafted-and-fractured modifiers easier to tell apart), **Desecrated** modifiers, and **Sanctified** (from Omen of Sanctification). **[official/data]**

## Item classes (1.0)
From poe2db's 1.0 class list. **[data]**
- **One-handed weapons:** Claws, Daggers, Wands, One Hand Swords, One Hand Axes, One Hand Maces, Sceptres, Spears, Flails.
- **Two-handed weapons:** Bows, Staves, Two Hand Swords, Two Hand Axes, Two Hand Maces, Quarterstaves, Crossbows, Traps, Talismans.
- **Off-hand:** Quivers, **Tower Shields**, **Targes**, **Bucklers**, **Crest Shields**, Foci.
- **Armour:** Gloves, Boots, Body Armours, Helmets.
- **Jewellery:** Amulets, Rings, Belts.
- **Flasks:** Life Flasks, Mana Flasks. **Charms** are a separate class. Up to **6 charm slots** in 1.0 (was 3); belt implicits give +1–2. **[official]**
- **Other:** Jewels, Waystones, Tablets, Map Fragments, Relics, Vault Keys, Pinnacle Keys, Trial Coins, Inscribed Ultimatum, Omens, Essences, Catalysts, Augments (runes, soul cores, idols), Stackable Currency.

Changes in 1.0 that apps often get wrong:
- **Shields split.** "Shields have been split into three different item classes: **Tower Shields, Crest Shields, and Targes**. All three, as well as **Bucklers**, are still considered Shields." Existing items were moved to the new classes. **Targes now grant Parry** instead of Raise Shield. **[official]** A 1.0 item never has the Item Class "Shields". Which Raise Shield/Parry skill the other shield classes grant is **[unverified]** beyond that sentence.
- **Sword Spear → Bladed Spear**, a base type rename within Spears. **[official]**
- New in 1.0: 20+ base types each for One and Two Hand Swords (Duelist), Daggers and Traps (Shadow), and 120+ new base types with Act 5–6 art. **[official]**
- **Stout Crossbow** can no longer be obtained. **[official]**
- Claws, Flails and Axes are in the game data, but the 1.0 notes don't announce them as obtainable. Whether their base items drop in 1.0 is **[unverified]**.
- Item names can start with **"Superior"** (normal items with quality) or **"Exceptional"**. These are not part of the base type. **"Runeforged …"** and **"Runemastered …"** *are* real base type names (for example "Runeforged Spiked Club"). **[data/community]**

## Item level, quality, sockets
- **Item level** (ilvl) sets which modifier tiers can roll: a tier can only roll if its level requirement is at or below the item level. It is separate from the **level requirement** to equip the item. **[community]** Some currencies have **"Minimum Modifier Level"** (Greater/Perfect orbs) or **"Maximum Item Level"** limits (Gnawed bones: 64). **[data]**
- **Quality.** Whetstone (martial weapons), Armourer's Scrap (armour), Arcanist's Etcher (wand/staff/sceptre), Glassblower's Bauble (flasks), Gemcutter's Prism (skill gems) and Catalysts (jewellery/jewels) all raise quality. Normal quality tops out at **20%**. The **Vaal Infusers** go up to **10% over** maximum quality, with a chance to Corrupt. In 1.0 the **hard cap on an item's own quality is 50%** (was 40%). **[official/data]**
- **Augment sockets** hold **Augments**: **Runes** (Lesser/normal/Greater tiers, plus special runes such as Rune of Liberation), **Soul Cores**, and **Idols**. Once socketed, an augment can be **replaced but not removed** (the Orb of Extraction destroys the item and gives back non-Socket-Bound augments). The **Artificer's Orb** adds an augment socket to a martial weapon, wand, staff or armour. Augments have a normal effect and a **"Bonded"** effect. **[data]** Maximum socket counts per base vary (higher on body armour and two-handers). Exact limits are **[unverified]** here.
- **1.0 augment changes:** Soul Core of Vizoma added. Rune of Acrobatics renamed **Rune of Liberation**. Legacy of a Worthy Foe renamed **Legacy of Eyes of the Runefather**. Aldur's Legacy runes are now Socket-Bound, and 7 new ones were added. Vision Runes can no longer be obtained. Legacy of Kingsguard disabled. Soul Core of Quipolatl is limited to 1. **[official]**

## Corruption and Vaal currency
- **Vaal Orb**: "Modifies an item unpredictably and Corrupts it". Corrupted items can't be changed by normal crafting currency. **Omen of Corruption** makes the next Vaal Orb always change something. **[data]**
- Corruption can add **Corruption Enchantments** (enchant-style lines).
- Atziri's Temple Vaal currency, all **[data]**:
  - **Architect's Orb**: changes a corrupted equipment or jewel item unpredictably, or destroys it.
  - **Crystallised Corruption**: changes a corrupted skill gem unpredictably, or destroys it.
  - **Core Destabiliser**: soul cores.
  - **Ancient Infuser**: changes a tablet unpredictably and corrupts it.
  - **Vaal Cultivation Orb**: replaces up to 2 mods on a corrupted Vaal unique, or turns another unique into a corrupted unique of the same class.
  - **Orbs of Sacrifice**: upgrade a corruption enchantment and remove a random modifier. Yaomac's is for weapons and quivers, Kopec's for armour, Kamasa's for amulets, rings and belts, Yugul's for jewels.
  - **Vaal Infusers**: quality over the maximum, as above.
