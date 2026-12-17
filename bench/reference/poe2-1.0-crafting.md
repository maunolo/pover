# Path of Exile 2 1.0.0: crafting reference

The tags **[official]**, **[data]**, **[community]** and **[unverified]** mean the same as in `poe2-1.0-overview.md`. Quoted currency texts are the game's own descriptions, as poe2db.tw shows them for 1.0.

## Affix rules
- **Magic** items: up to **1 prefix + 1 suffix**. **Rare** items: up to **3 prefixes + 3 suffixes** (6 modifiers). **[community]**
- **Jewels** (and, by most tools' reading, Tablets): up to **2 prefixes + 2 suffixes** on rares. **[community]** Some jewel modifiers change this: Potent Liquid Contempt adds **"+1 Prefix Modifier allowed"** or **"+1 Suffix Modifier allowed"**, and since 1.0 these count as **Fractured** modifiers. **[official]**
- **Implicit** modifiers (from the base type), **enchantments/corruption enchantments**, and augment (rune) effects don't count toward the prefix/suffix limits.
- **Modifier tiers.** Each modifier family has tiers with a required level. Higher tiers need a higher item level. Tools and the in-game Alt (advanced) description show the tier and the prefix/suffix name (for example "Runic", "of Unmaking"). Tier numbering conventions differ between tools: some count T1 as the best tier, others count from the lowest. Check that the app is consistent with itself. **[community]**
- **Modifier states**: **Fractured** (locked; can't be removed or changed by crafting), **Desecrated** (from abyss bones; can start **unrevealed**), **Crafted** (for example from essences), **Corrupted** implicits and enchants.

## Rarity upgrades
| Currency | Game text / effect |
|---|---|
| Orb of Transmutation | "Upgrades a Normal item to a Magic item with 1 modifier" |
| Greater / Perfect Orb of Transmutation | the same, with **Minimum Modifier Level 44 / 70** |
| Orb of Augmentation (+ Greater 44 / Perfect 70) | "Augments a Magic item with a new random modifier" |
| Regal Orb (+ Greater 35 / Perfect 50) | "Upgrades a Magic item to a Rare item, adding 1 modifier" |
| Orb of Alchemy | "Upgrades a Normal or Magic item to a Rare item with 4 random modifiers" (poe2db's crafting summary says Normal only; the item text says Normal or Magic) |
| Orb of Chance | "Unpredictably either upgrades a Normal item to Unique rarity or destroys it" |
| Exalted Orb (+ Greater 35 / Perfect 50) | "Augments a Rare item with a new random modifier" |
| Chaos Orb (+ Greater 35 / Perfect 50) | "**Removes a random modifier** and augments a Rare item with a new random modifier". **A PoE2 Chaos Orb swaps one modifier; it does not reroll the whole item like PoE1's.** |
| Orb of Annulment | "Removes a random modifier from an item" (Magic or Rare) |
| Divine Orb | "Randomises the numeric values of modifiers on an item". It is also how existing uniques are updated to new 1.0 value ranges where the notes say so. |
| Fracturing Orb | "Fracture a random modifier on a rare item with **at least 4 Fracturable modifiers**, locking it in place." |
| Hinekora's Lock | "Allows an item to foresee the result of the next Currency item used on it. Modifying the item in any way removes the ability to foresee" |
| Mirror of Kalandra | "Creates a Mirrored copy of an item" |
| Vaal Orb | "Modifies an item unpredictably and Corrupts it" |
| Artificer's Orb | "Adds an Augment Socket to a Martial Weapon, wand, staff or Armour" |
| Orb of Extraction | "Destroys an Equipment item, returning any non Socket-Bound Augments socketed in it" |
| Lesser / Greater / Perfect Jeweller's Orb | sets a **Skill Gem** to **3 / 4 / 5** support sockets |
| Gemcutter's Prism | quality on a skill gem |

"Minimum Modifier Level" means the new modifier is drawn only from modifiers of at least that level. It does not guarantee the top tier.

Fracturing Orb rules in 1.0 **[official]**:
- The item must have **at least 4 *fracturable*** modifiers. Before 1.0 it was any 4 modifiers.
- **Desecrated modifiers can't be fractured**, and the game now says so on them.
- **Essence of the Breach** applies **+20% to Maximum Quality** (jewellery) as a **Fractured** crafted modifier.

Interaction with Conquerors marks (reported from in-game testing, not in official text) **[unverified]**: an unrevealed Forgemark counts toward the 4 and can itself be fractured, and then the bench can no longer reforge it. Once a mark has been reforged into a fractured modifier, the item has fewer fracturable modifiers.

## Omens (meta-crafting)
"While this item is active in your inventory your next …" An Omen is used up by the next matching action. The crafting omens **[data]**:

| Omen | Effect on the next … |
|---|---|
| Omen of Whittling | Chaos Orb removes the **lowest level** modifier |
| Omen of Sinistral / Dextral Erasure | Chaos Orb removes only **prefixes / suffixes** |
| Omen of Sinistral / Dextral Alchemy | Orb of Alchemy gives the **maximum number of prefixes / suffixes** |
| Omen of Sinistral / Dextral Coronation | Regal Orb adds only a **prefix / suffix** |
| Omen of Homogenising Coronation | Regal Orb adds a modifier of the **same type** as an existing one |
| Omen of Greater Exaltation | Exalted Orb adds **two** modifiers |
| Omen of Sinistral / Dextral Exaltation | Exalted Orb adds only a **prefix / suffix** |
| Omen of Homogenising Exaltation | Exalted Orb adds a modifier of the same type as an existing one |
| Omen of Catalysing Exaltation | Exalted Orb uses up all Catalyst quality to raise the chance of the matching modifier type |
| Omen of Greater Annulment | Orb of Annulment removes **two** modifiers |
| Omen of Sinistral / Dextral Annulment | Annulment removes only a **prefix / suffix** |
| Omen of Light | Annulment removes only **Desecrated** modifiers |
| Omen of Sinistral / Dextral Crystallisation | the next **Alloy, Perfect or Corrupted Essence** removes only a **prefix / suffix** (1.0 added the wording "Alloys"; no change in behaviour) |
| Omen of the Blessed | Divine Orb rerolls only **implicit** modifiers |
| Omen of Sanctification | Divine Orb on a Rare **Sanctifies** it |
| Omen of Corruption | Vaal Orb always results in a change |
| Omen of Chance | Orb of Chance won't destroy the item |
| Omen of the Ancients | Orb of Chance upgrades to a random Unique of the same item class |
| Omen of Sinistral / Dextral Necromancy | Desecration adds only a **prefix / suffix** |
| Omen of Abyssal Echoes | when revealing Desecrated modifiers, you can reroll the options once |
| Omen of the Sovereign / Liege / Blackblooded | weapon or jewellery desecration guarantees an **Ulaman / Amanamu / Kurgal** modifier |
| Omen of Putrefaction | desecration replaces all modifiers, giving up to 6 unrevealed modifiers, and **corrupts** the item |

Removed in 1.0: **Omen of Chaotic Rarity, Chaotic Quantity, Chaotic Monsters and Chaotic Effectiveness** (Ritual omens for Waystones) can no longer be obtained. **[official]** Abyssal (Amanamu's) omens now only *have a chance* to drop and scale with quantity. **[official]**

Non-crafting omens include Omen of Refreshment, Resurgence, Amelioration (XP loss), Gambling, Bartering, Secret Compartments, Answered Prayers, the Hunt, Reinforcements, and the Sagas (Expedition logbooks).

## Essences
- **Lesser / normal / Greater Essences**: "Upgrades a **Magic** item to a **Rare** item, adding a guaranteed modifier". **[data]**
- **Perfect Essences** and the special essences (**Hysteria, Delirium, Horror, Insanity, the Abyss, the Breach**): "**Removes a random modifier** and augments a **Rare** item with a new guaranteed modifier". **[data]**
- Families: Body (Life), Mind (Mana), Enhancement (defences), Abrasion (physical), Flames, Ice, Electricity, Ruin (chaos resistance), Battle (accuracy), Sorcery (spell damage, which on wand/staff/focus is now a **"% more Spell Damage"** modifier in 1.0), Haste, the Infinite (attributes), Command, Opulence, Seeking, Alacrity, Grounding, Insulation, Thawing. **[data]**
- Examples: Perfect Essence of the Body gives a Body Armour "(8–10)% increased maximum Life". Essence of the Abyss gives "Mark of the Abyssal Lord". Essence of Insanity gives a Belt "On Corruption, Item gains two Enchantments". **[data]**
- Essence modifiers are crafted modifiers.

## Desecration (Abyss bones)
- Bones **desecrate** a Rare item, adding a **Desecrated** modifier that starts **unrevealed**. You reveal it by picking from offered options (Omen of Abyssal Echoes lets you reroll those options once). **[data]** The reveal is done at the Well of Souls **[community]**.
- **Jawbone**: rare weapon or quiver. **Rib**: rare armour. **Collarbone**: rare amulet, ring or belt. **Cranium**: rare jewel. **Vertebrae**: rare Waystone. **Altered Collarbone**: may give otherworldly modifiers.
- Tiers: **Gnawed** (Maximum Item Level 64), **Preserved**, **Ancient** (Minimum Modifier Level 40). **[data]**
- Desecrated modifier families are named after **Ulaman, Amanamu, Kurgal** (for example "of Amanamu", "Amanamu's"). In 1.0 the Focus "of Amanamu" +1–2 minion levels suffix became an **Amanamu's prefix** with +1. **[official]**

## Catalysts, fluxes, alloys, other
- **Catalysts** drop only from Breach. They add **quality that boosts one type of modifier** and replace any other quality type. **Ring/amulet catalysts**: Flesh (Life), Neural (Mana), Carapace (defences), Uul-Netol's (physical), Xoph's (fire), Tul's (cold), Esh's (lightning), Chayula's (chaos), Reaver (attack), Sibilant (caster), Skittering (speed), Adaptive (attributes), Necrotic (minion). **Jewel catalysts** are the "Refined …" versions. **[data]** The quality cap and amount per use are **[unverified]** here (usually 20% max).
- **Fluxes**: Blazing, Chilling and Crackling Flux turn a random resistance modifier of another element into the matching one. **Void Flux** turns fire, cold or lightning resistance into **chaos** resistance. **1.0 change: they turn a *single* random modifier and "can no longer create multiple modifiers of the same type".** **[official]** **Perfect Flux** upgrades the skills on an item to level 20. **Thaumaturgic Flux (Level N)** upgrades a **Kalguuran** skill gem to level N. **[data]**
- **Alloys** (Runic, Adaptive, Protective, Expansive, Swift, Cyclonic, Prismatic, Mystic, Sovereign, Celestial, Transcendent, Runebinder's, Runefather's): "Removes a random modifier and augments a Rare item with a new guaranteed modifier", with a fixed result per slot. 1.0 changes: **Celestial Alloy** on martial weapons now gives 5–8% increased **Critical Hit Chance** (was attack speed). **Swift Alloy** lost the flask-charge belt result. **[official]**
- **Liquid Emotions** (Delirium): add a guaranteed crafted modifier to a rare **Basic** jewel ("Ancient …" ones for **Time-Lost** jewels) after removing a random one. They can also be put on a map as Delirium modifiers. **[data]**

## Conquerors of Wraeclast: Forgemarks, Bloodmarks, Forgemaster's Bench
League text: castle treasuries drop "a new type of crafting material that lets you reforge your gear, **replacing unwanted modifiers with random fractured modifiers** which are then locked onto the item even when doing other crafts." **[official]**

- **Bench name:** "The **Reforging Bench** has been renamed to the **Forgemaster's Bench**." **[official]** The currency descriptions in the game data still say "Reforging Bench" **[data]**, so either name can appear in game text, but the bench's own UI and the patch notes use **Forgemaster's Bench**. The same bench does the **Three-to-One Reforge** recipes (3 Lesser Runes → 1 Rune, 3 Waystones Tier N → 1 Tier N+1, and so on). **[data]**
- **Forgemark currencies** (each "Applies a [grade] Forgemark in place of a modifier of your choice"):

| Slot | Forgemark | Greater Forgemark | Perfect Forgemark | Upgrading Forgemark |
|---|---|---|---|---|
| Weapon or Quiver | Crimson Iron | Sanguine Iron | Sovereign Iron | Sanguar Resin |
| Armour or Belt | Scarlet Hide | Incurable Hide | Undying Hide | Sanguar Thread |
| Amulet or Ring | Vermilion Gold | Auric Gold | Eternal Gold | Sanguar Oil |
| Jewel | Raw Bloodstone | – | – | – |

- **Upgrading Forgemark**: "Apply an Upgrading Forgemark to a modifier of your choice …, allowing you to **upgrade the tier** of the modifier at the Reforging Bench". **[data]**
- **Bloodmarks** ("Applies a Bloodmark **in place of a suffix** modifier of your choice"): **Bloodvial of Komaki** (Weapon), **Bloodvial of Eldra** (Armour), **Bloodvial of Rithva** (Amulet or Ring), **Bloodvial of Sevira** (Amulet or Belt). A reforged Bloodmark becomes a **Bloodforged** modifier. **[data]** The limit of one per item and the item level requirements are **[unverified]**.
- **How the marks work:** the mark takes a modifier's place. At the bench it is "reforged"/revealed into a random **fractured** modifier. Whether the new modifier is always the same affix side as the old one, and the minimum levels for Greater/Perfect marks, are **not stated** in game text **[unverified]**. Don't fail an app for stating a reasonable guess if it labels it as one.
- Other league items: **Mark of Silas** (puts a Bloodmoon on a Castle), **Bloodstone of Sevira**.

## Atziri's Temple Vaal crafting
See the overview: Architect's Orb, Crystallised Corruption, Core Destabiliser, Ancient Infuser, Vaal Cultivation Orb, the four Orbs of Sacrifice and the Vaal Infusers. 1.0 removed two mana-scaling caster modifiers from the Vaal Cultivation Orb pool. **[official]**

## 1.0 modifier changes
See `poe2-1.0-patch-notes.md`, "Items and crafting". The changes most likely to show up in a crafting tool:
- Spell-level modifiers on staves, wands and foci are now **prefixes**.
- Caster damage prefixes give **"% more Spell Damage"**.
- Martial crit modifiers are **"% increased"** (Tier 1 57–66%).
- Gloves can roll crit chance but no longer crit damage bonus.
