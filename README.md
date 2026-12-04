# Pover

A lightweight Path of Exile 2 overlay for Windows, written in Rust with [GPUI](https://gpui.rs).
Inspired by [Guia do Exilado](https://github.com/zahduk/guia-do-exilado).

## Features (first version)

- **Campaign guide**: step by step through the acts. It moves forward on its own as you change areas (read from `Client.txt`).
- **Campaign HUD** over the game: objective, destination, permanent bonuses, rewards, timer and area level.
- **Speedrun timer**: total and per act; pauses on its own outside the game, when AFK, in the hideout or at the login screen.
- **Area level indicator**: your level against the area level.
- **Item popup**: copy an item in game (omnikey, CapsLock by default) for links to the Wiki, PoE2DB and Craft of Exile.
- **Waystone check**: copy a waystone to see its risk and the modifiers that matter.
- **Quick regex menu** (F6): paste a saved search into the stash or vendor search with one key.
- **Chat macros** (F3 menu) and a `/hideout` key (F5).

## Game rules

Like Exile-UI, Exiled Exchange 2 and Guia do Exilado, Pover follows GGG's overlay rules:
one action per key press, no screen reading, no game memory access, no injected code.
It reads only `Client.txt`, the clipboard after you copy an item in game, and which window is in front.

## Building

Requires Rust (stable, MSVC toolchain) on Windows.

    cargo run -p pover            # debug
    cargo build -p pover --release
    cargo test -p pover-core      # game logic tests

## Layout

- `crates/pover-core`: game logic with no UI (log reader, guide engine, timer, item and waystone parsing, settings).
- `crates/pover`: the app (GPUI windows, Win32 integration, hotkeys, tray).
- `data/`: bundled game data (see [NOTICE.md](NOTICE.md)).
