# Pover

A lightweight Path of Exile 2 overlay for Windows, written in Rust with [GPUI](https://gpui.rs).
Inspired by [Guia do Exilado](https://github.com/zahduk/guia-do-exilado).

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
- **Speedrun timer**: total time and time per act, with splits and your best run. It pauses on its own when the game
  is not in front, when you are AFK, in the hideout or at the login screen.
- **Area level indicator**: green when your level fits the area, yellow or red when you are under or over.

**Items**
- **Item popup**: copy an item in game (omnikey, CapsLock by default, sends Ctrl+Alt+C) to get links to the Wiki,
  PoE2DB, the modifier list and Craft of Exile. ESC or moving the mouse away closes it.
- **Waystone verdict**: copy a waystone to see its risk, the dangerous modifiers and how it fits your farm criteria.

**Quick actions**
- **Saved regex searches** (Regex page) and a **quick menu** (F6): press 1–9, or the arrows and Enter, to paste a
  search into the stash or vendor search.
- **Chat macros** (F3 menu, press 1–9) and a **`/hideout` key** (F5).
- **Hold ESC** in game to bring Pover's window over the game. A short ESC still reaches the game.

**App**
- Tray icon (left click opens Pover, right click for the menu), one instance only, optional start minimized.
- All hotkeys can be changed in Settings. Pover shows which ones are unknown or already taken by another program.
- Hotkeys are only active while the game is in front, so they never get in the way elsewhere.

## Game rules

Like Exile-UI, Exiled Exchange 2 and Guia do Exilado, Pover follows GGG's overlay rules:
one action per key press, no screen reading, no game memory access, no injected code.
It reads only `Client.txt`, the clipboard right after you copy something while the game is in front,
and which window is in front.

If the game runs as administrator, Pover must too, or Windows blocks its hotkeys. The status bar warns about this.

## Settings and files

Everything lives in `%APPDATA%\pover`:

- `config.json`: settings (edited from the Settings page).
- `state.json`: guide progress and timer runs.
- `pover.log`: what Pover did, for bug reports. It never holds item text or chat lines you did not send with a macro.

`Client.txt` is found on its own (standalone, Steam and Epic installs). If not, set the path in Settings → Game log.
Only the English game client is supported for now.

## Building

Requires Rust (stable, MSVC toolchain) on Windows.

    cargo run -p pover                 # debug
    cargo build -p pover --release     # target/release/pover.exe
    cargo test --workspace

### Development helpers

Debug builds only:

- `POVER_DEMO` opens overlays with sample content without the game, for checking the look. A comma-separated list of
  `hud`, `item`, `waystone`, `regex`, `macros` and `page:<regex|macros|settings>` (Campaign is the default page), for example
  `POVER_DEMO=hud,waystone`. Nothing is saved in demo mode.

All builds:

- `POVER_HOME` points to another settings folder, so tests do not touch your real settings.
- Settings → Window → streaming title (`window.gameTitle`) makes any window whose title contains that text count as
  the game. It is meant for streaming clients such as GeForce NOW, and also lets you test with Notepad.

## Layout

- `crates/pover-core`: game logic with no UI (log reader, guide engine, timer, item and waystone parsing, settings).
- `crates/pover`: the app (GPUI windows, Win32 integration, hotkeys, tray).
- `data/`: bundled game data (see [NOTICE.md](NOTICE.md)).
- `docs/mockups/`: the design directions. Pover uses D, "Slate Compact".
