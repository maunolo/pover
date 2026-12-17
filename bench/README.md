# UX benchmark

Screenshots of every page, sub-state and in-game overlay of Pover, taken from off-screen debug instances with
recorded web answers, for review by the `ux-reviewer` agent (`.claude/agents/ux-reviewer.md`).

Nothing here reaches the network after the one recording run, and the debug Pover it starts never takes a
hotkey, shows a tray icon or shows a window on screen: it can run while you play.

## Run it

```powershell
bench\prepare.ps1                       # once: local inputs (Client.txt tail without chat, latest PoB build, a loot filter)
bench\run.ps1 -Mode record              # once: records each web answer the scenarios need (sequential, one request each)
cargo build; bench\run.ps1 -Run r2      # any time after: replay only, 4 in parallel, ~4 minutes
bench\run.ps1 -Only '^craft' -Run c1    # a subset, by scenario id (regex)
python bench\scores.py <run> [<earlier run> ...]   # the reviews' scoreboard
```

Everything it writes lives in `%LOCALAPPDATA%\pover-bench` (never in the repo: the recorded trade listings carry
other players' account names):

- `inputs\` - what `prepare.ps1` copied;
- `fixtures\` - recorded answers, `<key>.json` (URL, body, status, text) and `<key>.bin` (pictures); a request
  with no recording fails and is listed in `fixtures\misses.log`;
- `runs\<run>\` - `<id>.png` (main window), `<id>~<kind>.png` (overlay: price, item, menu, hud, card, notice, stash,
  strip), `<id>.log`, `index.md` (the reviewers' table of contents), `app-features.md` (README's feature
  description) and `reviews\*.json`.

## How it works

- `scenarios.json`: each scenario is a `POVER_DEMO` spec (`page:craft-reveal`, `price,pin`, `page:build,theme:abyss`
  ...; see `crates/pover/src/demo.rs` and `MainWindow::demo_page`), a window size and a minimum wait.
- `run.ps1` starts each scenario in a fresh settings home with `POVER_BENCH_*` and `POVER_NET_*` set.
- `crates/pover/src/bench.rs` (debug builds only): recorded answers for `net.rs`, the settings overrides, and the
  capture - once no request is out and no build is being calculated, it saves the main window and every overlay
  that is placed (PrintWindow), then quits.

## Review

`reference\` holds the Path of Exile 2 1.0 reference the reviewer checks game facts against (rules, items, crafting,
builds, regex, economy, patch notes; every point tagged official / data / community / unverified). Ask for a review
with the agent, giving it the run folder, the reference folder, the page groups of `index.md` and a JSON file to
write; `scores.py` adds them up.
