# Pover

A lightweight Path of Exile 2 overlay for Windows, written in Rust with [GPUI](https://gpui.rs).
Inspired by [Guia do Exilado](https://github.com/zahduk/guia-do-exilado).

## Download

Get `pover.exe` from the [Releases](https://github.com/maunolo/pover/releases) page: one file, no installer, for
Windows 10 and 11 (64-bit). Run it and it sits in the tray. The exe is not code-signed, so Windows SmartScreen may say
"Windows protected your PC" the first time: choose **More info → Run anyway**.

## Features

**Campaign**
- **Step-by-step guide**: every act, with the objective, the destination, permanent bonuses and rewards. It moves
  forward on its own as you change areas (read from `Client.txt`). Use ‹ › to step by hand.
- **Progress inside an area**: permanent bonuses tick themselves when the game logs them (resistances, spirit,
  passive points, life...). When a bonus drops from the step's boss, or a boss says its last words (Count Geonor,
  Jamanra, the Queen of Filth), the step completes on the spot. Click a bonus or an optional to tick it by hand.
  The game does not log quests or waypoints, so those still move on with the next area.
- **Campaign HUD** over the game: the current step, the speedrun timer and your level against the area level.
  Drag it by its header; opacity, size and position are in Settings.
- **Speedrun timer**: total time and time per act, with splits and your best run, through Act 6 (the run ends in the
  endgame town). It pauses on its own when the game is not in front, when you are AFK, in the hideout or at the
  login screen.
- **Area level indicator**: green when your level fits the area, yellow or red when you are under or over.
- **Rewards page**: every permanent bonus of the campaign (passive points, spirit, resistances, life, mana, choices),
  where it is and how to get it. Search by name, place or act, see what you should have by now and what you may have
  missed, and jump to the guide step.
- **Runs page**: the timer with a table and a chart per act against your record, your past runs (delete what you do
  not want) and an export to a spreadsheet (`Documents\Pover\pover-runs.csv`, opens in Excel).
- **Vendor tip**: in town, the guide and the HUD remind you that your saved searches are one key away.

**Items**
- **Item popup**: copy an item in game (omnikey, CapsLock by default, sends Ctrl+Alt+C) to get links to the Wiki,
  PoE2DB, the modifier list and Craft of Exile. ESC or moving the mouse away closes it.
- **Waystone verdict**: copy a waystone to see its risk, the dangerous modifiers and how it fits your farm criteria.
  The popup names the risk and farm profiles it used; click one to switch to your next profile and judge it again.
- **Portuguese game client**: items copied on a Portuguese client are read too (popup, waystones and price checks).
  Pover turns them into the English client's text with the trade site's lists in both languages (the same modifier
  ids), downloaded once a day, and sets the game language in Settings from the first item copied.

**Prices**
- **Price check** (Ctrl+D over an item): Pover copies the item (one Ctrl+Alt+C) and searches the official trade
  site at once. The window shows the item like the game's tooltip, every line in its place: properties, requirements,
  augments, implicits, prefixes and suffixes with their tiers and roll ranges, and resistance and life totals. Rares
  start with their main modifiers and the item's own numbers (physical and elemental DPS, critical hit chance,
  attack speed, defences). Local modifiers those numbers already count are marked ("in eDPS") and left out. On
  armour only defences and block are the item's own: gloves' attack speed and accuracy are searched as the character's.
  A normal item starts with its base and its number of sockets, so an exceptional base is priced among its like. A
  waystone starts with its totals (Item Rarity, Monster Rarity, Pack Size, Waystone Drop Chance and Monster
  Effectiveness) and none of its modifiers.
  Uniques are searched by name. Currency, runes, omens and other bulk items show poe.ninja's price: the trade site
  lists bulk offers only to players logged in now, which Pover never is (it still asks once, and shows the offers if
  it gets them). Lineage gems show poe.ninja's value too, with links to poe.ninja and to the trade site.
- **How fast it is**: the trade site takes up to a second or so to search and as much again to send the listings, so a new item
  takes 1 to 3 seconds. Searched again within 5 minutes, it shows at once, and a rare or unique checked before shows
  its last value while it is searched. The site also limits how many searches fit in a minute; when Pover has to wait
  for that, the window counts down. Prices show the currency's picture instead of its name.
- Click a line to search for it or drop it. Picked lines show their min and max: scroll over one to change it, click
  it to set it to the item's value or clear it, or double-click it to type a number (the window takes the keyboard
  until Enter or ESC, then gives it back to the game). A fractured, desecrated or crafted line that can also roll
  as a normal modifier (not the Abyssal Lords' modifiers) is searched as that modifier of any type; click its tag
  to search it only fractured (desecrated, crafted), only as a normal modifier, or of any type again. Pick how far
  below the item's rolls the filters start (at its exact values by default; 5% to 30% below to find items with lower
  values, also in Settings), and search again.
- **The search's options**, all in one toolbar under the estimate (each with a tooltip; outlined in the accent when
  set to other than the default): a gem icon for the rarity, in the game's colours (grey normal, blue magic, gold
  rare, orange unique; an outline for any), a click for the next one; the **Vaal Orb** for corrupted items (grey:
  either, ringed red: only corrupted, struck through: only not corrupted), the **Fracturing Orb** for fractured items, the same way, on
  equipment and jewels; then short chips for the sellers
  (instant buyout by default; online sellers too, in person, or anyone), the listing age, the currency asked for,
  20% quality and the item's states (mirrored, sanctified...). **Click the item's name** to search its base only
  (a "same base" tag says so) or, again, any base of its kind; on a unique, a click searches any item on its base
  (its rarity can then change), and another the unique again.
- **The lines your build uses**: with a build picked on the Build page, a rare or magic piece of equipment starts
  with the modifiers that matter to that build, marked ⚔, and the others off. Path of Building weighs each line
  alone on a blank item of that base, in the slot it fits, as its own trade search does (DPS, and half as much
  effective HP); a line worth at least 8% of the best one is picked, and a resistance or life total is kept when a
  line it counts is. The item's own numbers (DPS, defences) stay as usual. If PoB isn't running yet, or hasn't
  answered within 0.7 seconds, the check starts with the usual lines instead of waiting, and a link under the item
  searches with your build's lines once PoB has them. The price check needs no
  PoB: without a build it works as always, and "How?" in the window shows how to connect PoB. Turn it off in
  Settings → Price check.
- **Augments**: an item with sockets shows what is in them (runes, soul cores, idols...). Click a socket to put
  another augment in it, or empty it, and the window prices the item as it would be: its augment lines, physical
  damage, added damage and defences are worked out again. "As copied" goes back.
- A **score** from 0 to 10 beside each modifier: how much it tends to add to the price, from the stat's weight on
  that kind of item (movement speed on boots, skill levels on weapons...) and how good the roll is (its tier, then
  where it sits in the range). A rough guide to pick lines with, not a measure of the market.
- Keep only recent listings (last day, 3 days, week...) and listings priced in a given currency (exalted or divine,
  exalted, divine, chaos); the defaults are in Settings. **At 20% quality** prices a weapon's DPS or an armour's
  defences as if it had 20% quality, for an item you can still improve.
  Under the item you get the estimate with its confidence, the cheapest listings and a Whisper button (one click,
  one chat message). "Trade site" opens the same search in your browser.
- Move the mouse over a listing to see its whole item in a window beside the price check (properties, DPS, every
  modifier with its tier), with yours still in view; click the listing to keep it there. Your own listings are marked "yours" and left out of the estimate: Pover
  learns your account when a listing of the character you play shows up (or set it in Settings).
- **Private leagues**: the trade site searches them only for their members, logged in, so with a private league set
  in Settings the window builds the search from the lines you pick and opens it in your browser. poe.ninja prices
  keep coming from the public league.
- **Leagues**: Pover prices in the current challenge league unless you pick another in Settings. When a league you
  picked ends (the trade site no longer lists it), Pover goes back to the current one and says so in Settings.
- Ctrl+Alt+D opens it pinned. Unpinned, it closes when the mouse moves away. The item popup has a Price button too.
- **Stash prices** (hold F7 with the stash open): each slot of a special stash tab (currency, fragments, essences,
  runes, soul cores, idols, delirium, breach, ritual, abyss, expedition) shows its poe.ninja price in exalted or
  divine orbs, and the three most valuable stand out. Nothing is read from the screen: these tabs' slots never move,
  so their places come from a table scaled to the game window, and you pick the tab you have open in the strip at
  the top (with "In a folder" when the tab sits in a stash folder). Settings → Price check hides cheap prices and
  nudges the tags if they sit off.
- **Remnant prices** (optional, reads the screen; off by default): with the Runeshape Combinations window open, the
  same key shows each reward line's price beside it (its quantity times the poe.ninja price), the most valuable in
  gold. It knows the currency, runes, uncut gems, alloys and 1.0's other Verisium and Expedition items (Starlit
  Ores, Crests, Liquid and Exceptional Verisium, fluxes, logbooks). Pover copies only the part of the screen where
  that window sits, once, when the key goes down, reads it with
  Windows' own text recognition (English or Portuguese game client) and drops the picture at once: nothing is kept
  or saved, and nothing leaves your PC. Without that window open, the key shows the stash prices as usual. Turn it
  on in Settings → Price check → Stash prices.
- **Economy page**: poe.ninja prices in every category it has (currency, runes, soul cores, omens, essences...,
  and a new league's own, found from the trade site's currency groups without updating Pover), with the 7-day
  trend, favorites, search, each item's history and its value in divine, exalted and chaos orbs. The converter turns
  an amount of divine, exalted or chaos orbs, or of the item you click, into the others.
- **Price checks page**: every price check you made, newest first and grouped by day, with the estimate of the time,
  its range and confidence, and the lines searched. "Trade site" opens the same search again; the last 1000 checks
  are kept.

**Crafting**
- **Crafting simulator** (Crafting page): pick an item type and base from menus you can type in (the base menu
  shows the bases' pictures, one attribute at a time, or every attribute while you type) and the item level, or
  load the item you copied in game (**Use copied item**, or **Simulate crafting** in the item popup), and use currency on it without spending
  any: Transmutation, Augmentation, Regal, Alchemy, Exalted and Chaos orbs (plain, Greater or Perfect), Annulment,
  Divine, Fracturing and Vaal orbs, Hinekora's Lock, essences (Perfect and corrupted ones too), alloys, Liquid
  Emotions (jewels), abyssal bones, catalysts (rings, amulets and jewels), fluxes, the Artificer's Orb and every
  rune, soul core and idol (Serle's Triumph and Astrid's Creativity have their own icons; the others are in a list
  by group, each with what it adds on the item, and go in the first empty socket), the Architect's Orb and the Orbs of Sacrifice from Atziri's Temple, and the omens that change
  them (Sinistral, Dextral, Greater and Catalysing Exaltation, Erasure, Whittling, Annulment, Light,
  Crystallisation (on alloys too), Sanctification, Necromancy, the Abyssal Lords, Putrefaction and Abyssal Echoes),
  and the Conquerors of Wraeclast's Forgemarks and Bloodmarks (see below). Only what can
  be had in the current leagues is offered: omens that no longer drop (Greater Annulment, the Coronation, Alchemy
  and Homogenising omens, and Omen of Corruption) and item classes not released yet are left out. The Orb of Chance
  isn't simulated.
- The 1.0 rules apply: one crafted modifier per item (two with Astrid's Creativity) and one desecrated modifier;
  alloys replace a modifier like Perfect essences; a flux turns one random resistance modifier (never a fractured
  one) and never makes a second of its element; the Fracturing Orb needs 4 modifiers that aren't desecrated and
  never fractures a desecrated one; the Essence of the Breach's modifier comes fractured, and so does the "+1
  Prefix/Suffix Modifier allowed" of the Ancient Contempt emotions on time-lost jewels; the Artificer's Orb adds
  sockets up to the base's limit; a corrupted item takes only the Vaal currency from Atziri's Temple and augments in
  its empty sockets, and a sanctified one nothing (only their unrevealed modifiers are
  revealed). A copied corrupted or twice corrupted item loads with its corruption enchantments.
- **Change the item by hand**, to try a craft from a given step: click a modifier to change its tier, its values
  (Enter takes the ones typed; Lowest, Highest, Roll again) and whether it is fractured or desecrated, and ✕
  removes it. **+** on a tier of the pool puts it on the item, as a normal, fractured or desecrated modifier (**Add
  as**); the crafted modifiers of the item's essences, alloys and Liquid Emotions have their own section. The
  rarity, the quality (armour and weapons) and the augment sockets (up to the base's limit) are set by hand too,
  each socket with its rune, soul core or idol: Serle's Triumph and Astrid's Creativity go in a socket, and with
  Astrid's the item takes two crafted modifiers. Each change is one step to undo, and the usual limits hold (room
  for prefixes and suffixes, one modifier of a family, the crafted modifiers).
- **Defences**: the item shows its armour, evasion, energy shield, Runic Ward or block chance, the base's and with
  its modifiers, runes and quality, worked out as Path of Building does; each modifier, socket and the quality say
  how much they add ("+75 Armour"). **Use copied item** reads the item's quality, sockets and runes too.
- **Try in build** (equipment): opens the Build page with the item compared in each slot it fits, as Compare copied
  item does, and Put on puts it in the build. It goes to Path of Building as PoB keeps items: its runes by name, its
  fractured, desecrated and crafted modifiers marked, its enchantments, and the base's implicits with their roll
  ranges (PoB picks the value, as the simulator doesn't roll them). A rare one is named "Crafted Item".
- **Forgemarks and Bloodmarks** (Conquerors of Wraeclast): the treasury currencies that fit the item (Iron and
  Copper for weapons and quivers, Hide and Leather for armour, off-hands and belts, Gold and Silver for rings and
  amulets, Raw Bloodstone for jewels, and the Bloodvials whose faction has Bloodforged modifiers for it) go on a
  modifier of your choice: drag one onto it, or pick it and click the modifier. A Forgemark takes the modifier's
  place (Greater from modifier level 35, Perfect from 50), an Upgrading Forgemark makes it one tier better (items up
  to level 35), a Bloodmark takes a suffix's place (one per item, item level 65). **Reforge** (under the marks, and
  on the item card while it has one) turns every mark into a fractured modifier, and the pool shows the odds of each, with the Bloodforged modifiers in a section of their own.
  Rare items only, and none with a fractured modifier. A Fracturing Orb works between the marks and Reforge: a mark
  not yet reforged counts toward the 4 modifiers the orb needs and can be the one fractured: then it stays a mark
  the Reforging Bench can't reforge, as in game. If another modifier is fractured, after Reforge the item has two
  fractured modifiers. Once reforged, the mark is a fractured modifier and the orb no longer works. The game
  doesn't say whether a Forgemark keeps the side of the modifier it replaced, nor how likely each Bloodforged modifier is: the page assumes it does, and each as likely.
- **Base implicits**: the item card shows its base's implicit modifiers, and the ones that change the room count:
  an Absent Amulet ("-1 Prefix Modifier allowed", "-1 Suffix Modifier allowed") has room for 2 prefixes and 2
  suffixes when rare and none when magic, a Penumbra Ring for 5 prefixes and 1 suffix. The base menu shows the room
  of those bases, and picking one without room for the item's modifiers starts over.
- **Vaal Orb**: corrupts the item with one of four outcomes: nothing more, 1 to 3 modifiers replaced, an enchantment
  from the item class's list, or the item type's own (a socket, quality on wands and staves, or a modifier more or
  less on jewels). The game doesn't publish the odds; the page uses 25% each, the community's estimate.
- **Architect's Orb** (corrupted items): destroys the item or corrupts it twice, with one more corruption
  enchantment of another kind; 50% each, also a community estimate. A twice corrupted item takes only an Orb of
  Sacrifice. **Orbs of Sacrifice** (corrupted rare items; the one for the item type: Yaomac's for weapons and
  quivers, Kopec's for armour and off-hands, Kamasa's for jewellery, Yugul's for jewels): one of the corruption
  enchantments gets its larger version, and a random modifier (not fractured) is removed. Vaal infusers, the Vaal
  Siphoner, Vaal Cultivation Orbs, Crystallised Corruption, Core Destabilisers and Ancient Infusers aren't
  simulated (uniques, gems, soul cores and tablets aren't crafted here, and the infusers' odds aren't known).
- **Hinekora's Lock**: once used, pick a currency and the item card shows its result before you use it; that result
  stays the same until you use it.
- **Catalysts** fill the item's quality to 20%, or 40% with the Essence of the Breach's "+20% to Maximum Quality" (not
  counted in what you used), and show the enhanced values, fixed ones too (+3 to Level of all Spell Skills is +4 at
  40%); with Omen of Catalysing Exaltation the next Exalted Orb uses the quality up and favours its modifiers (5 times as likely
  at 20%, a community formula). **Omen of Sanctification** makes a Divine Orb multiply each value by 0.78 to 1.22;
  **Omen of Putrefaction** turns every modifier but the fractured ones into unrevealed desecrated ones and corrupts
  the item.
- The currency is on the left with its pictures, the item in the middle with its art, and its modifiers on the
  right. Click a currency to see its odds; **double-click** it, or **drag it onto the item**, to use it. Omens stay
  on until the step they change uses them up.
- **Undo** and **Redo** any step (Ctrl+Z and Ctrl+Y); undoing gives back the omens the step used. The page counts
  what you used and what it would have cost at poe.ninja's prices.
- **Repeat**: use the picked currency 10 times, or until the item has every target (up to 1000 tries), as one step
  to undo. Its omens are used again on each try and counted.
- **Odds**: every prefix and suffix the item can roll, by group with its tiers, levels and weights, and the chance
  the next orb adds it. Star a tier to make it a target (with the better tiers of its group) and the page gives the
  chance the next orb adds one, with about how many tries that takes from the item and what they'd cost. Modifier
  weights come from poe2db.
- **Abyssal bones**: pick a bone for the odds and the page gives the chance each modifier, the Abyssal Lords' own
  included, is among the three choices offered when the desecrated modifier is revealed, and the chance a target is,
  also with the choices rolled again (Omen of Abyssal Echoes). Those choices are a guess, since the game doesn't
  publish them.

**Build (Path of Building)**
- **Build page**: Pover calculates your build with your own Path of Building (PoE2), installed on your PC: the
  average hit of your main skill on maps (against normal monsters at your level) and its DPS against bosses (map,
  pinnacle or uber), its attacks or casts per second, crit chance and crit damage bonus, your movement speed, and
  your life, energy shield, effective HP, armour, evasion and resistances. The bar at the top picks the build (one
  PoB saved, or a pasted build code; the loadout or the tree, item and skill sets as in PoB), the main skill (with
  its support count; buffs and auras dimmed), the weapon set and the boss. The stats stay on the left; whatever you
  try (an upgrade found on trade, or an item copied in game) shows there as the old number struck out, the new one
  and the change, until you clear it. Nothing you try is saved to PoB unless you click Save in build. A build that swaps
  weapons is calculated with any of its weapon sets (I or II, as the game's swap, and III when a Master at Arms has
  Manifold Master), on its own skills and passives. Your build's own configuration is used; only the enemy changes. Pover loads the build again whenever PoB
  saves it. Until PoB is found and a build picked, the page shows how to connect it, in three steps. PoB runs
  hidden only while Pover needs it and stops after 15 minutes unused; without it, everything else works the same.
- **Your character**: import a character from pathofexile.com without opening PoB, with the sign-in PoB already has
  (Import/Export Build › Authorize, once). PoB itself imports it (passive tree and jewels, then items and skills,
  with its default options) and Pover saves the build in PoB's builds folder, so PoB opens the same build Pover
  shows. Sync with character (in the bar, for a build imported from a character) imports its character again, into
  that build (into the sets and main skill picked in Pover): your latest gear, skills and passive tree. Changes you
  haven't saved in the build would be lost, so with some it asks for a second click. "Import one of your
  characters…" (in the build menu) imports any of your characters into its own build. When
  PoB's sign-in has expired, Pover renews it and saves the renewed one back for PoB, so PoB stays signed in too;
  renewing waits until PoB is closed (it would save its old sign-in over the new one when it closes).
- **Compare an item**: copy an item in game (Ctrl+C) and click Compare copied item (or Try in build on the Crafting
  page, for the item made there): PoB puts it in each slot it
  fits, a card per slot shows what changes on maps and against bosses, and the stats show the best slot (click
  another slot's card to see it instead), with every stat PoB lists. Put on (on a slot's card) puts the item in that
  slot as a change: the build is calculated with it from then on, you can change it by hand like any item you wear,
  and Save in build keeps it. Items copied on a Portuguese client are read in English first.
- **In the item popup**: once you have picked a build, every piece of equipment you copy in game (omnikey) shows
  what it changes in its best slot: map hit, boss DPS and effective HP. Click it for the whole comparison. Turn it
  off on the Build page.
- **Your equipment**: the build's items laid out as the game's inventory shows them (the weapon sets, flasks and
  charms; a build with more than three charms gets a second row), with the jewels below: in the tree, and in items' own sockets. Each shows its picture (a unique its own,
  the others their base's); hover it for its mods, or click it to see them beside it, with Change by hand, what an
  upgrade should improve and Find upgrades. Click another set's weapon, or Weapon set I / II / III in the bar, to switch weapon
  sets. The set in use takes the big weapon slots; set III's weapons are listed below the inventory while another
  set is in use.
- **Change an item by hand**: Change by hand opens an item you wear in the Crafting page's editor, to see what a
  better (or different) item would do for the build. Click a modifier to pick its tier, type its values (or take the
  lowest, the highest or a new roll) and make it fractured or desecrated; ✕ takes it off; the pool beside it adds any
  modifier the base can have (open a group for its tiers), as normal, fractured or desecrated. The rarity, the quality
  and the augment sockets with their runes, soul cores and idols change too. Each change is calculated in the build at
  once: the stats compare it with your build's own, and the changes bar undoes it. Pover reads an item's lines as
  the modifiers of its base (a hybrid one, as the game shows it, when its values fit one of the hybrid's tiers);
  a line it can't read stays as it is, and its ✕ takes it off. A unique keeps its modifiers: its quality, sockets
  and runes change.
- **Upgrades on trade**: click an item you use (weapons, armour, jewellery, or a jewel that isn't unique) and
  search. PoB weighs every mod the slot can roll for your build, as its own trade search does (DPS, and
  half as much effective HP; Time-Lost jewels on their radius mods), then the trade
  site looks for rares with several of the mods that help most at a middling roll or better: as many damage and
  defence mods as it takes to match what your item gives, fewer if none has that many. No account or login is
  needed. "Look for" sets what an upgrade of that slot should improve: damage and defence (the default), damage,
  attack or cast speed, crit, or defence. It is kept for each slot, so a speed weapon set and a damage weapon set are
  each searched for what they are for. The upgrades take the inventory's place, as cards: the item you wear first,
  then each item found with what PoB says it changes in the slot (map hit, boss DPS and effective HP, or speed, or
  crit chance and bonus), best first by what you look for, the price, and the whisper to copy. Click a card to see
  its changes in the stats. Set a top price in exalted or divine orbs; the search uses
  your price check's league, seller status and listing age.
- **Skills**: the Skills tab shows a skill's gems, with their icons: the skill gem's level and quality (− and + try
  another), and each support with what it adds to the main skill's boss DPS (hover it for how much less without it,
  on bosses and maps). Click a support and every support that could go in its place is ranked by the boss DPS PoB
  calculates with it: the best tier your level allows, only higher tiers of the one there, none of a kind the skill
  already has, and "also in" when another skill has one. Click one to try it in the stats, then Use to keep it;
  "+ Add a support" ranks one more, up to five. "Gems of" shows another skill's gems (an aura or a buff), ranked by
  what they add to the main skill. A skill an item or a passive grants keeps the level they give it, but its
  supports change like any other's (with PoB 0.26 or later; older versions made those skills again on every
  calculation).
- **Passive tree**: the Passive tree tab draws PoB's passive tree with your passives (drag to move, the wheel to
  zoom; ◎ your tree, ✦ your ascendancy, ⤢ the whole tree). Passives show the game's icons and frames (and sockets
  their jewel) at any zoom, read from your PoB's own files. It follows the weapon set
  picked in the bar: that set's weapon set passives in its colour (I blue, II violet, III pink), the other sets'
  faded. A build guide's step draws every set's passives in its colour. Passives an item allocates (an
  amulet's anointment, a jewel socket from a helmet) show allocated too; hovering one shows what the build would lose
  without it. Hover a passive for what it gives and what planning it (with
  the passives on the way) or refunding it (with the ones that hang on it) changes: boss DPS, map hit and effective
  HP. Click to plan or refund it: the tree changes at once and the stats follow when PoB has calculated them (clicks
  made meanwhile are kept too); right-click an attribute passive you have to switch its attribute. "Tree points"
  or "Weapon set" picks which points the passives you plan take, and Str / Dex / Int what the attribute passives you
  plan give. The points used show under the tree (red when over), and "Find a passive…" rings the ones that match.
- **Changes kept**: the gems, passives and items you keep show in a bar above the stats, which compare them with
  your build's own: Undo, Reset, Copy build code to import them in PoB (Import/Export Build), or Save in build.
  Saving writes them over the build's own items, passive tree and skill set (the ones in use) in its file, and a copy
  of the file is kept first (in `%APPDATA%\pover\build-backups`, the last 5 of each build). For a build imported from
  a character, Sync with character brings back the character as it is in game. It only saves into the file Pover
  loaded, unchanged since; with PoB open, it asks first (if PoB has the build open, open it again there after saving,
  or PoB's next save undoes what Pover saved). Loading the build again (or PoB saving it) starts from its own gems,
  passives and items.
- PoB runs headless in a second Pover process, at low priority, started when something needs it (the Build page, or
  equipment copied or price-checked once you have picked a build) and stopped after 15 minutes unused. It never writes to PoB's folder, writes to a build only when you click Save in build (or import a character), never updates PoB and never goes online
  (upgrade searches go through Pover's own trade queue, within the site's rate limits; a character import is
  downloaded by Pover and the build PoB makes of it saved by Pover).
  It needs PoB for PoE2 (found where its installer puts it, or in a folder you give).

**Loot filter**
- **Your filter, edited**: the Loot filter page imports a filter you already use, NeverSink's made on FilterBlade or
  any other: one the game downloaded from your account (FilterBlade's "Save & Sync") or a `.filter` file in the
  game's filter folder (`Documents\My Games\Path of Exile 2`). Pover keeps its own copy; the one you imported stays
  as it is.
- **Tiers**: NeverSink's filters come in tier lists (currency, essences, uniques, socketables...). Pick a list to see
  its tiers, each with its label as the game draws it, its sound, minimap icon and beam, and its bases with their
  pictures. Click a base, then **Move here** on another tier; show or hide a tier; give a tier the look of another
  one, or take away its sound, icon or beam. Search finds a base in every list.
- **Your edits stay**: each edit is listed (take any one back, or all). When the game downloads a newer copy of the
  filter, **Update** imports it and does your edits again; one that no longer fits (a tier gone) is skipped and said.
- **Check an item**: copy an item in game and the page shows what the filter does with it: shown or hidden, its
  label, the tier that picks it (move its base to another tier from there), and the rules before it that hang on
  what a copy doesn't tell (an item's size, its drop level...).
- **Save for the game** writes `Pover - <name>.filter` into the game's filter folder, then pick it in Options → Game →
  Item Filter (pick it again after saving, for the game to read the changes). Pover writes only files it made, and
  keeps a copy of the one it writes over.

**Maps (endgame)**
- **Risk and farm profiles**: rate each waystone modifier from neutral to 3 skulls (how much you fear it) and from
  1 to 3 stars (how much you want it), with a minimum value for the numeric ones. Keep several profiles per build or
  strategy, start a farm profile from a template, and share them with export and import (Guia do Exilado's format).
- **Waystone search**: builds the stash search from your profiles: hide the waystones with the modifiers you fear,
  show the ones with what you want. It fits the game's 250-character limit and tells you what was left out.
- **Map runs**: each map you run is recorded from the log, with the time, deaths and area level. See your average
  and best time and how often you die per map, filtered by level.

**Quick actions**
- **Regex page**: a tab for each kind of search, each with its builder: **Vendor**, **Waystones** (from your
  waystone profiles), **Tablets**, **Relics** and **Item bases** (an item class, its bases, rarity, item level and
  modifiers). Every item class, tablet and relic type has an icon, so the one you want is quick to find. Copy a
  search, or save it to the library.
- **Tablets by strategy** (Regex → Tablets): one click fills the builder with the tablet type and modifiers 1.0
  farming guides ask for (Irradiated with Waystones and Effectiveness, Ritual with Favour rerolls, Delirium with
  Simulacrum Splinters, Abyss, Breach, Expedition, Temple), to copy as it is or change first. The picked types show poe.ninja's estimate for each rarity;
  no site prices tablets by modifier.
- **Library** (Regex → Library): every search you keep, one line each: star it to put it in the **quick menu** (F6:
  press 1–9, or the arrows and Enter, to paste it into the stash or vendor search), copy it, or **Edit** it: a search
  made in a builder opens there with its picks, **Update** replaces it in place and **Save as new** keeps both; one
  typed by hand opens its text. Ready-made searches (movement speed, resistances, weapon types and more) are below,
  to copy or star into the library. **Export** copies every search as one line of text to share, picks included;
  **Import** adds the ones you do not have yet (collections from Guia do Exilado work too).
- **Vendor builder** (Regex → Vendor): pick item types, then the modifiers you want on each, with an optional minimum
  value, plus a minimum item level and a maximum required level. Each type gets its own search (the game allows 250
  characters), or **Joined** puts them all in one search that still looks for each type's own modifiers, to paste
  once at a vendor. Save the searches as one (a variant per type, or the joined one) or one per type. Types
  announced for the next league (Traps for now) are marked "(new)": their modifiers come from the game files and may
  change at launch. Claws, flails and axes are left out: they are in the game files but not coming in 1.0.
- **Chat macros** (F3 menu, press 1–9) and a **`/hideout` key** (F5).
- **Hold ESC** in game to bring Pover's window over the game. A short ESC still reaches the game. Pover's window
  stays open when you go back to the game or to another program, behind it: only the overlays hide with the game.
  ESC in Pover's window closes it.

**App**
- Tray icon (left click opens Pover, right click for the menu), one instance only, optional start minimized.
- The window opens at 1280×800 (smaller on a small screen), or at the size you last left it at.
- All hotkeys can be changed in Settings: click one and press the keys you want (Esc cancels, Backspace clears it).
  Pover shows which ones are unknown, set twice or already taken by another program.
- Hotkeys are only active while the game is in front, so they never get in the way elsewhere.
- **Help page**: every hotkey as you set it, the other keys and clicks, and links.
- **Updates**: Pover looks for a new version on GitHub at start and every 6 hours. When one is out, "Update to x.y.z"
  in the title bar (or Settings → Updates) downloads it, checks it against GitHub's SHA-256, swaps the exe and
  restarts. The previous exe is deleted at the next start. Turn the check off in Settings.

## Game rules

Like Exile-UI, Exiled Exchange 2 and Guia do Exilado, Pover follows the macro and overlay rules of
[GGG's third-party policy](https://www.pathofexile.com/developer/docs) (its "Third-Party Policy" section): one
action per key press, the screen or clipboard read at most once per key press and only for what you know it is
used for, no game memory access, no injected code.
It reads only `Client.txt`, the clipboard right after you copy something while the game is in front,
and which window is in front.

One feature reads the screen, and only if you turn it on: the **Remnant prices** reader. It copies the part of the
screen where the Runeshape Combinations window sits, once, when you press its key, reads the reward names with
Windows' text recognition, and only draws prices: it never clicks or presses anything. GGG's overlay rules allow
reading the screen this way, but GGG doesn't promise that any tool stays allowed, so it is off by default and is
your choice. Everything else works without reading the screen.

Prices come from public data only: trade searches and listings from pathofexile.com and prices from poe.ninja. No
account or login is used, and requests stay within the trade site's rate limits (about 6 searches a minute over
5 minutes, more in short bursts). When the limit is near, Pover tells you how long to wait instead of retrying.
The only use of an account is importing your characters on the Build page, when you ask for it: with Path of
Building's own sign-in to pathofexile.com (from PoB's settings), sent to pathofexile.com only.
The Loot filter page reads the filters in the game's filter folder and the filter picked in the game's settings
file (`poe2_production_Config.ini`), and never writes either: it writes only its own `Pover - <name>.filter` there.
Nothing is uploaded to your account.
The update check is one request to GitHub's public API (no account either), with the same generic User-Agent.
The Crafting, Loot filter and Build pages download the pictures they show once, into the cache folder: currency
from the official image server (web.poecdn.com), item art from poe2db's (cdn.poe2db.tw). Menus and lists show them
from a small copy made once next to them (`images\small`), so the many pictures there take little memory.
Modifiers, item types, uniques, bulk items and leagues also come from the trade site, so a new league's are
picked up without updating Pover. That data is kept for a day; a price check with lines it doesn't know loads it
again in the background (at most once an hour), and searches again if the new data knows them.

If the game runs as administrator, Pover must too, or Windows blocks its hotkeys. The status bar warns about this.

## Settings and files

Everything lives in `%APPDATA%\pover`:

- `pover.db`: a SQLite database with everything you set and record. Saved regex searches, waystone profiles,
  guide ticks, campaign runs (with their act splits) and map runs (the last 2000) have their own tables; the other
  settings sit in `settings`, one JSON value per section. Versions up to 0.1.2 kept `config.json`, `state.json`
  and `maps.json`: the first start of 0.2 imports them and renames them to `*.json.bak`.
- `cache\`: the trade site's leagues, modifiers and item names, and poe.ninja's league list. Downloaded again once a
  day; delete the folder to force it.
- `pover.log`: what Pover did, for bug reports. It never holds item text or chat lines you did not send with a macro.
- `build-backups\`: a copy of a build's file from before each Save in build (the last 5 of each build).
- `filters\`: the Loot filter page's copy of the filter you imported (`source.filter`), and in `backups\` the last 5
  copies of the filter it saved for the game, from before each save.

`Client.txt` is found on its own (standalone, Steam and Epic installs). If not, set the path in Settings → Game log.
Pover reads items copied on the English or the Portuguese game client.

## Building

Requires Rust (stable, MSVC toolchain) on Windows. The Visual C++ runtime is linked into the exe
(`.cargo/config.toml`), so it runs without the VC++ Redistributable. The build script embeds the app icon and the
version in the exe with the Windows SDK's `rc.exe` (installed with the MSVC build tools).

    cargo run -p pover                 # debug
    cargo build -p pover --release     # target/release/pover.exe
    cargo test --workspace

### Development helpers

Debug builds only:

- `POVER_DEMO` opens overlays with sample content without the game, for checking the look. A comma-separated list of
  `hud`, `item`, `waystone`, `waystone-pt`, `price`, `price-bulk`, `price-pt`, `regex`, `macros`, `stash` and
  `stash-essences` (stash prices over a 1080p game, parked off screen; with `offscreen` only), `remnant` (the Remnant
  prices read from `POVER_DEMO_IMAGE`, a screenshot of the game with the Runeshape Combinations window open, instead
  of the screen; with `offscreen` only), `pt` (Pover in Portuguese), `game-pt` (a Portuguese game client), `size:<width>x<height>` (the main window's size,
  with `offscreen`) and `page:<name>` (Campaign is the default page), for example
  `POVER_DEMO=hud,waystone`. Nothing is saved in demo mode and no hotkey is taken. Page names:
  `campaign`, `rewards`, `runs`, `maps`, `maps-catalog`, `maps-search`, `maps-runs`, `regex` (the library),
  `regex-import`, `regex-built` (the library with a vendor, a tablet and a waystone search saved), `builder`,
  `builder-joined`, `builder-traps`, `builder-edit` (a saved vendor search opened again), `builder-bases`,
  `builder-tablets`, `builder-presets` (a ready-made tablet search), `builder-relics`, `builder-waystones`, `builder-edit-tablets`, `builder-edit-waystones`,
  `macros`, `economy`, `history` (with sample checks; `history-open` opens one), `craft` (a rare boots a few steps in,
  with targets), `craft-reveal` (a ring with a desecrated modifier to reveal), `craft-bone` (the odds of an abyssal
  bone), `craft-lock` (a ring with catalyst quality and Hinekora's Lock), `craft-vaal` (a corrupted body armour with an
  enchantment), `craft-temple` (a ring twice corrupted by an Architect's Orb, with an Orb of Sacrifice picked),
  `craft-type` (the item type menu, typed in), `craft-base` (the base menu), `craft-base-search` (the base
  menu searching every attribute), `build` (your most recent PoB build, calculated by your PoB; `POVER_DEMO_BUILD=<file>` loads that one), `build-compare` (and a sample ring
  compared with it), `build-missing` (a folder without PoB), `build-upgrades` (its first ring picked for upgrades),
  `build-upgrades-open` (a sample listing compared and tried in the stats, without searching), `build-upgrades-search` (a real
  upgrade search), `build-menu` (the build menu open), `build-skill` (the main skill's menu open), `build-item` (the
  gloves' card open), `build-hand` (the helmet changed by hand; `build-hand-edit` with a modifier taken off and
  another's editor open), `build-skills` (the Skills tab; `build-skills-pick` with the main skill's first support
  picked, `build-skills-try` its best replacement tried, `build-skills-edited` kept), `build-tree` (the Passive tree
  tab; `build-tree-hover` with the notable nearest the tree hovered, `build-tree-plan` with it planned: Save in build
  then writes the build's file, so point `POVER_DEMO_BUILD` at a copy), `build-characters` (made-up characters to import), `build-update-character` (updates the build
  from its character for real, with PoB's sign-in, and saves it: point `POVER_DEMO_BUILD` at a copy), `help`,
  `settings`.
- `price` runs a real price check on a sample bow; `POVER_DEMO_ITEM=<file>` prices the copied item text in that file
  (copied on an English or Portuguese client). `waystone-pt` and `price-pt` use samples copied on a Portuguese client;
  the log shows them in English.
  `q20` then turns on the listing age, currency and 20% quality options (without searching again); `pin` pins the
  first listing beside the window and marks the second as yours, `hover` only puts the mouse on it; `private` prices as if a private league were set; `augs`
  opens the first socket's augment list and `augset` puts an Iron Rune in it. `pobhelp` opens the steps to connect
  Path of Building in the price check; `pobwait` waits (up to a minute) for the `build` page's build to load first,
  so the check starts with the lines that build uses.
- `offscreen` in `POVER_DEMO` opens the main window off screen and without focus (overlays stay off, except the price
  check, which stays parked off screen), so it can be captured with `PrintWindow` while you play.
- With `POVER_HOME` set, a debug build runs beside the Pover you use instead of handing over to it.
- `tall` in `POVER_DEMO` makes the off-screen main window taller, to capture a long page.
- Updates: debug builds check only with `POVER_FAKE_VERSION` (an older version to pretend to be), install only into
  `POVER_UPDATE_EXE` (never themselves) and never restart; `POVER_UPDATE_AUTO` installs what the check finds.

All builds:

- `POVER_HOME` points to another settings folder, so tests do not touch your real settings.
- Settings → Window → streaming title (`window.gameTitle`) makes any window whose title contains that text count as
  the game. It is meant for streaming clients such as GeForce NOW, and also lets you test with Notepad.

## Before each league launch

The regex builder's item types and modifiers live in `data/item-mods.json`. Rebuild it when a league or a big patch
adds item types or modifiers, then run the tests, which check that every search snippet still matches only its own
modifier:

```
python tools/gen_item_mods.py
cargo test -p pover-core item_search
```

The script reads poe2db's modifier pages and the trade site's stat and item lists (public pages, one request every
1.5 s). It prints item classes it does not know yet (add them to `TYPES` in the script) and texts the trade site does
not have. `cargo test -p pover-core print_snippets -- --ignored --nocapture` lists every snippet to look over.

Item classes with no base on the trade site yet (in the game files, not released) are skipped, except the ones in
`UPCOMING` in the script, which are announced for the next league: they are kept and shown as "(new)" in the
builder. After the league starts, run the script again: their modifiers are checked against the trade site and the
"(new)" mark goes away on its own.

The Crafting page's modifier pools live in `data/craft-mods.json`, with the paths of the base and currency pictures,
the bases' implicit modifiers, the Vaal Orb's enchantments with their Orb of Sacrifice upgrades and the fluxes' table of equivalent resistances; rebuild them the same way (poe2db's
modifier calculator pages and its Blazing Flux page, one request every 1.5 s, and the trade site's item and static
lists; item classes with no base on the trade site yet are left out):

```
python tools/gen_craft_mods.py
cargo test -p pover-core craft
```

The price check's augments (runes, soul cores, idols and what they do on each kind of item) live in
`data/augments.json`; `python tools/gen_augments.py` rebuilds it from poe2db's Augment page (one request).
The Crafting page's base defences, augment socket limits and quality live in `data/base-stats.json`; after
`gen_craft_mods.py`, `python tools/gen_base_stats.py` rebuilds it from Path of Building's base data (21 files of
`src/Data/Bases` from its repository, or `--bases` with a PoB install's `Data\Bases` folder), then
`cargo test -p pover-core craft`.
The Build page's pictures of uniques live in `data/unique-art.json`; `python tools/gen_unique_art.py` rebuilds it
from poe2db's unique item list (one request). The flasks' and charms' pictures (bases the crafting data doesn't
have) live in `data/base-art.json`; `python tools/gen_base_art.py` rebuilds it from poe2db's flask and charm lists
(three requests). The Skills tab's gem icons live in `data/gem-art.json`; `python tools/gen_gem_art.py` rebuilds it
from poe2db's gem list (one request).

The price check finds a line's trade stat by its wording. The trade site lists one wording per stat, though, and
files the others under it with their value: "Loads 2 additional bolts" under "Loads an additional bolt", "Lose 5 Life
per enemy killed" under "Gain # Life per enemy killed", The Taming's three chances on four lines under the mean of
them. Those other wordings live in `data/stat-wordings.json`. Rebuild it when a patch changes stats:
`python tools/gen_stat_wordings.py --trade "%APPDATA%\pover\cache"` reads the game's stat descriptions from Path of
Building's repository (or `--descriptions` with a PoB install's `Data\StatDescriptions\stat_descriptions.lua`)
and the trade site's stat list from Pover's cache, then `cargo test -p pover-core trade_data`. Path of Building has
no stat descriptions for tablets and maps, so for lines no wording matches the matcher also reads counts in the
plural as the site's singular ("Unstable Breaches in Map spawn 2 additional Rare Monsters when Stabilised" under
"...spawn an additional Rare Monster...", "10 uses remaining" under "# use remaining"), "slower" as "faster" turned
round, and leaves out a note only the site writes ("#% increased Gold found in Map (Gold Piles)") when only one
stat has it.

Right after a launch poe2db may not have every item class's page yet (1.0's shields): `gen_item_mods.py` and
`gen_craft_mods.py` then keep that class's data from the last run and say so, so run them again once poe2db has it.

The campaign areas and their levels live in `data/areas.json`. When a league changes them (1.0 raised the area levels
and added Acts 5 and 6), play through the campaign and run `python tools/gen_areas.py <Client.txt> "<launch time>"`:
it reads the areas the game generated since then from the log (only those lines) and shows the changes; `--write`
saves them.

The Regex page's bases (`data/regex/*.json`, `"bases"`) follow the crafting data's. After `gen_craft_mods.py`, save
the trade site's item lists in English (Pover keeps one in `%APPDATA%\pover\cache\trade-items.json`) and Portuguese
(`https://br.pathofexile.com/api/trade2/data/items`) and run `python tools/gen_regex_bases.py <en> <pt>`: it shows
the bases added and removed, with their Portuguese names; `--write` saves them.

## Layout

- `crates/pover-core`: game logic with no UI (log reader, guide engine, timer, item and waystone parsing, map
  profiles, waystone search, map runs, regex library and builder snippets, price check queries, trade site and
  poe.ninja answers, rate limits, settings).
- `crates/pover`: the app (GPUI windows, Win32 integration, hotkeys, tray). `src/pob/` runs Path of Building:
  `host.rs` is the worker (`pover.exe --pob-worker <PoB folder>`, PoB's own LuaJIT `lua51.dll` loaded at run time,
  JSON lines on stdin and stdout), `headless.lua` starts PoB without its window and `bridge.lua` answers Pover;
  `session.rs` is the Build page's state, `upgrades.rs` the upgrade search, `skills.rs` the gem changes,
  `tree.rs` the passive tree and its changes, `art.rs` the tree's pictures (PoB's `TreeData` sheets: zstd-compressed
  DDS texture arrays up to the 0_5 tree, WebP pictures from 1_0), `changes.rs` the changes kept (undo, and saving them in the build) and
  `account.rs` the character import
  (PoB's sign-in, read from and renewed into its `Settings.xml`). `ui/build.rs` draws the Build page's bar and
  menus, `ui/build_stats.rs` its stats column, `ui/build_work.rs` its workspace (equipment, upgrades, the
  compared item), `ui/build_skills.rs` its Skills tab and `ui/build_tree.rs` its Passive tree tab;
  `ui/inventory.rs` draws the build's inventory,
  with `pover-core`'s `inventory.rs` placing each slot and finding each base's and unique's art. `stash.rs` and `ui/stash.rs`
  are the stash prices; the slot layout itself is `pover-core`'s `stash_tabs.rs`, from `data/stash-tabs.json`.
  The Remnant reader is `win32/capture.rs` (the screen copy) and `win32/ocr.rs` (Windows' text recognition), with
  `pover-core`'s `remnant.rs` finding the rewards in the lines read (`data/runeshape-rewards.json`).
  `cargo test -p pover reads_remnant -- --ignored --nocapture` with `POVER_OCR_PICTURES=<png>;<png>` prints what
  Windows reads in screenshots of that window. `cargo test -p pover gem_commands -- --ignored --nocapture`, with
  `POVER_WORKER_EXE` set to a built `pover.exe` and `POVER_TEST_BUILD` to a build's XML, runs the gem commands on
  that build with your PoB and prints the gems and the supports ranked; `granted_skill_supports` changes a support of
  a skill an item or a passive grants, through PoB's calculations. `cargo test -p pover reads_pobs_pictures --
  --ignored --nocapture`, with `POVER_WORKER_EXE` set and `POVER_TREES` to tree versions of your PoB (`0_5,1_0`),
  reads every picture the Passive tree tab draws from; `third_weapon_set` checks weapon set III on a Master at
  Arms.
- `data/`: bundled game data (see [NOTICE.md](NOTICE.md)).
- `assets/icons/`: the icons of the item classes, tablet and relic types and the regex tabs, from game-icons.net,
  embedded in the binary. Each file is named after what it stands for (`body-armours.svg`, `breach-tablet.svg`).
- `tools/gen_item_mods.py`: rebuilds `data/item-mods.json`; `tools/gen_craft_mods.py`: `data/craft-mods.json`;
  `tools/gen_augments.py`: `data/augments.json`; `tools/gen_base_stats.py`: `data/base-stats.json`;
  `tools/gen_unique_art.py`: `data/unique-art.json`;
  `tools/gen_base_art.py`: `data/base-art.json`; `tools/gen_gem_art.py`: `data/gem-art.json`;
  `tools/gen_areas.py`: `data/areas.json`, from the game's log (see above);
  `tools/gen_regex_bases.py`: the bases in `data/regex/*.json` (see above);
  `tools/gen_stat_wordings.py`: `data/stat-wordings.json` (see above);
  `tools/gen_type_icons.py`: `assets/icons/` (to change an
  icon, pick another on game-icons.net and put its name in the script's table).
- `assets/pover.ico`: the app icon (the exe's, the window's and the tray's), drawn by `tools/gen_app_icon.py`.
- `docs/mockups/`: the design directions. Pover uses D, "Slate Compact".

## License

Pover is released under the [MIT License](LICENSE). Data and code reused from other projects keep their own
licenses, listed in [NOTICE.md](NOTICE.md).
