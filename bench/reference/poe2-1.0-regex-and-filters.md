# Path of Exile 2 1.0.0: in-game search (regex) and loot filters

The tags mean the same as in `poe2-1.0-overview.md`. Nothing in the 1.0.0 patch notes changes the stash search syntax. Everything below is long-standing behaviour that PoE2 shares with PoE1 **[community]**, unless tagged otherwise.

## Where the search box is
- In the **stash**, **vendor windows** and other item grids, press **Ctrl+F** or click the search field. Matching items are highlighted and the rest are dimmed. The search changes nothing; it only highlights.
- Separate searches exist for the **passive tree** and the **Atlas**. In 1.0, non-English clients can also search those trees with English terms. **[official]** The **Endgame map search** highlights maps on the world map.

## What the search matches
- It matches the item's **full tooltip text**: name, base type, item class, rarity line, properties, requirements, modifiers (including implicits, enchants and runes), and flags such as `corrupted` and `unidentified`.
- **Case-insensitive.**
- **Language:** it matches the client's language. A Portuguese client needs Portuguese text, unless the English-names option covers names (1.0 added an option to show English item names; whether search then matches English modifier text is **[unverified]**).

## Syntax (a regex subset)
| Form | Meaning |
|---|---|
| `word other` | space-separated terms are **AND** (each term must match) |
| `"two words"` | **quotes** make one term that includes spaces |
| `"a\|b"` | **`\|` means OR** inside a term (`a\|b` without spaces needs no quotes) |
| `!term` / `"!a\|b"` | **`!` negates** (excludes items that match). Inside quotes it negates the whole OR group. |
| `.` `*` `+` `?` | regex wildcards and quantifiers |
| `\d` | a digit, for example `\d\d% inc` |
| `[2-9]`, `[a-z]` | character classes |
| `^` `$` | line start / end anchors (**[unverified]** how reliably they work per tooltip line) |
| `( )` | grouping, for example `(fire\|cold) res` |

- **Length limit:** the community regex tools for PoE2 (and Pover-style overlays) work to **250 characters**. This figure is widely cited but appears in **no official 1.0 text**, and guides from mid-2026 disagree (some say 50, "to be raised to 250"). Treat **250 as the expected 1.0 limit [unverified]**. If an app enforces 250 and shows a counter (for example "137/250"), that is consistent. Anything over the limit is cut off or ignored by the game.
- Because of the limit, tools shorten modifier text to the **shortest unique fragment**. For example `"rs: \d"` style fragments, or `nt sp` for "movement speed". A fragment is only valid if it doesn't also match other modifiers you didn't mean to catch.

## Common uses
- **Vendor shopping for boots with movement speed:** `"\d\d% increased movement"` (two-digit values only, so 10% or more) or a looser fragment such as `"movement sp"` (any value). Players often OR in resistance or rarity terms.
- **Finding gems or items by name:** `"cyclone|blade vortex|fire trap"`.
- **Waystone sorting:** match good modifiers (item rarity, pack size, "waystones found") and exclude dangerous ones with `!`, for example `"!reflect|no regen"`. Waystone modifier wording in 1.0 should be checked against the current game. Popular tools are **poe2.re** and in-overlay generators.
- **Tablet and jewel sorting:** the same idea with OR lists.
- **Item classes after 1.0:** searching `shield` still highlights Tower/Crest Shields (substring match), but **not Targes or Bucklers**. Those need their own words.

## Loot filters
- **Files:** a plain-text **`.filter`** file in `Documents\My Games\Path of Exile 2\`. Pick it in the game options (Game → Item Filter). Filters can also be **followed online** from pathofexile.com account settings; those show up in the same list. **[community]**
- **Structure:** blocks, read top to bottom; **the first matching block wins**, unless it uses `Continue`.
  ```
  Show
      Class "Boots"
      Rarity Rare
      ItemLevel >= 80
      SetTextColor 255 255 119
      SetBorderColor 255 255 119
      SetFontSize 40
      PlayAlertSound 2 300
      MinimapIcon 1 Yellow Circle
      PlayEffect Yellow
  Hide
      Class "Life Flasks"
      AreaLevel >= 65
  ```
- **Common conditions:** `Class`, `BaseType`, `Rarity`, `ItemLevel`, `AreaLevel`, `DropLevel`, `Quality`, `Sockets`, `StackSize`, `WaystoneTier`, `Corrupted`, `Identified`, `HasExplicitMod`, `UnidentifiedItemTier`. `Class` and `BaseType` match **substrings** unless you use `==`.
- **Actions:** `SetTextColor`, `SetBorderColor`, `SetBackgroundColor` (R G B [A]), `SetFontSize`, `PlayAlertSound`, `CustomAlertSound`, `MinimapIcon`, `PlayEffect`, `DisableDropSound`.
- **1.0 shield split:** a filter line `Class "Shields"` still catches "Tower Shields" and "Crest Shields" by substring, but **misses "Targes" and "Bucklers"**. 1.0-ready filters list all four. **[official]**
- **NeverSink / FilterBlade style:** NeverSink's community filter, customised through **FilterBlade** (filterblade.xyz), comes in **strictness levels** (Soft, Regular, Semi-Strict, Strict, Very Strict, Uber Strict, Uber Plus Strict). Items are sorted into **tiers** (for example S/A/B/C/D… for currency, uniques and bases), each with its own colours, sounds and beams. A "tier" in an app that reads filters normally means the filter's own block or tier name, which can differ from modifier tiers. FilterBlade can sync the filter to the account for online use. **[community]**
- An overlay can read a local `.filter` file to explain why an item is shown or hidden. After a file changes, the game uses the new version once the filter is reloaded or picked again in the options. **[community]**
