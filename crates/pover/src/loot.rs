//! The Loot filter page's work: the filter imported, the player's edits on it, and saving it where the game reads
//! filters. Pover only reads the game's own files (its settings, the filters it downloaded); it writes a filter of
//! its own (`Pover - <name>.filter`) and nothing else there.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use gpui::Context;
use pover_core::filter::{self, Change, Filter, FilterFile, SaveError, TierList};
use pover_core::tr;

use crate::state::{Pover, now_ms};

pub struct LootWork {
    /// Where the game reads filters (`Documents\My Games\Path of Exile 2`); `None` when Windows doesn't say.
    pub folder: Option<PathBuf>,
    /// The filters there.
    pub files: Vec<FilterFile>,
    /// The filter the game uses, as its settings name it.
    pub active: Option<String>,
    /// The copy imported, as read.
    pub source: Option<Filter>,
    /// That copy with the player's edits.
    pub edited: Option<Filter>,
    pub lists: Vec<TierList>,
    /// Edits that no longer fit the filter (a newer copy changed it), with why.
    pub failed: Vec<(Change, &'static str)>,
    /// What went wrong last (reading, saving).
    pub error: Option<String>,
    /// The text of the filter Pover saved for this one, as it is in the game's folder.
    on_disk: Option<String>,
    /// The edited filter is not what Pover saved (or it was never saved).
    pub unsaved: bool,
}

/// Where the game reads filters. `POVER_GAME_FOLDER` points somewhere else (tests).
fn game_folder() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("POVER_GAME_FOLDER") {
        return Some(PathBuf::from(dir));
    }
    crate::win32::shell::documents().map(|d| filter::game_folder(&d))
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

impl Pover {
    fn filters_dir(&self) -> PathBuf {
        self.data_dir.join("filters")
    }

    fn source_file(&self) -> PathBuf {
        self.filters_dir().join("source.filter")
    }

    /// The page opens: the filters in the game's folder and the one in use are read again, and the copy imported
    /// before, once.
    pub fn loot_open(&mut self, cx: &mut Context<Self>) {
        let folder = game_folder();
        let files = folder.as_deref().map(filter::list).unwrap_or_default();
        let active = folder.as_deref().and_then(filter::active);
        match &mut self.loot {
            Some(w) => {
                w.folder = folder;
                w.files = files;
                w.active = active;
                self.loot_read_disk();
                self.loot_edit();
            }
            None => {
                let mut w = LootWork {
                    folder,
                    files,
                    active,
                    source: None,
                    edited: None,
                    lists: Vec::new(),
                    failed: Vec::new(),
                    error: None,
                    on_disk: None,
                    unsaved: true,
                };
                if !self.config.loot.name.is_empty() {
                    match std::fs::read(self.source_file()) {
                        Ok(bytes) => w.source = Some(Filter::parse(&String::from_utf8_lossy(&bytes))),
                        Err(err) => {
                            log::warn!("loot filter copy: {err}");
                            w.error = Some(tr!("Pover's copy of the filter is gone: import it again.").to_string());
                        }
                    }
                }
                self.loot = Some(w);
                self.loot_read_disk();
                self.loot_edit();
            }
        }
        cx.notify();
    }

    /// Reads the filter Pover saved for the one imported, to tell whether the edits since are saved.
    fn loot_read_disk(&mut self) {
        let file = filter::saved_name(&self.config.loot.name);
        let Some(w) = &mut self.loot else { return };
        w.on_disk = w
            .folder
            .as_ref()
            .map(|f| f.join(&file))
            .filter(|p| filter::made_by_pover(p))
            .and_then(|p| std::fs::read(p).ok())
            .map(|b| String::from_utf8_lossy(&b).into_owned());
    }

    /// The edited filter as Pover saves it: its file's name and text.
    fn loot_file(&self) -> Option<(String, String)> {
        let loot = &self.config.loot;
        let edited = self.loot.as_ref()?.edited.as_ref()?;
        let version = edited.online.as_ref().map(|h| h.filter_version.as_str()).unwrap_or_default();
        let about =
            format!("from \"{}\" {version} with {} edits, on its Loot filter page", loot.name, loot.changes.len());
        Some((filter::saved_name(&loot.name), edited.to_file(&about.replace("  ", " "))))
    }

    /// The edited filter again, from the copy and every edit.
    fn loot_edit(&mut self) {
        let changes = self.config.loot.changes.clone();
        let Some(w) = &mut self.loot else { return };
        let Some(source) = &w.source else {
            w.edited = None;
            w.lists.clear();
            w.failed.clear();
            return;
        };
        let mut edited = source.clone();
        w.failed = edited.apply(&changes);
        w.lists = edited.tier_lists();
        w.edited = Some(edited);
        let text = self.loot_file().map(|(_, text)| text);
        if let Some(w) = &mut self.loot {
            w.unsaved = text.is_none() || text != w.on_disk;
        }
    }

    /// Imports a filter from the game's folder (a filter it downloaded, or one of the player's). The edits made so
    /// far stay when it is the same filter again (a newer copy); another filter starts with none.
    pub fn loot_import(&mut self, file: &FilterFile, cx: &mut Context<Self>) {
        let store = self.source_file();
        let same = self.config.loot.from.as_deref() == Some(file.path.as_path()) || self.config.loot.name == file.name;
        match filter::import(&file.path, &store) {
            Ok(source) => {
                let loot = &mut self.config.loot;
                if !same {
                    loot.changes.clear();
                }
                // A file is known by its name (one with an account filter's header in it too: "New" would be
                // FilterBlade's default); an account filter by the name the game lists it under.
                loot.name = if file.online {
                    source.online.as_ref().map(|h| h.name.clone()).unwrap_or_else(|| file.name.clone())
                } else {
                    file.name.clone()
                };
                loot.from = Some(file.path.clone());
                loot.from_modified = modified_ms(&file.path);
                loot.imported = now_ms();
                if let Some(w) = &mut self.loot {
                    w.source = Some(source);
                    w.error = None;
                }
                self.loot_read_disk();
                self.loot_edit();
                self.config_changed(cx);
            }
            Err(err) => {
                log::warn!("loot filter import: {err}");
                if let Some(w) = &mut self.loot {
                    w.error = Some(tr!("Could not read that filter: {}", err));
                }
                cx.notify();
            }
        }
    }

    /// A newer copy of the filter imported is in the game's folder (the game downloaded it again, or the player
    /// saved it again).
    pub fn loot_newer(&self) -> Option<FilterFile> {
        let from = self.config.loot.from.as_deref()?;
        let w = self.loot.as_ref()?;
        let file = w.files.iter().find(|f| f.path == from)?;
        (modified_ms(from) > self.config.loot.from_modified).then(|| file.clone())
    }

    pub fn loot_change(&mut self, change: Change, cx: &mut Context<Self>) {
        filter::add_change(&mut self.config.loot.changes, change);
        self.loot_edit();
        self.config_changed(cx);
    }

    /// Takes back an edit (by its place in the list).
    pub fn loot_undo(&mut self, at: usize, cx: &mut Context<Self>) {
        if at < self.config.loot.changes.len() {
            self.config.loot.changes.remove(at);
            self.loot_edit();
            self.config_changed(cx);
        }
    }

    pub fn loot_reset(&mut self, cx: &mut Context<Self>) {
        self.config.loot.changes.clear();
        self.loot_edit();
        self.config_changed(cx);
    }

    /// Saves the edited filter in the game's folder. Returns the file's name.
    pub fn loot_save(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let backups = self.filters_dir().join("backups");
        let (file, text) = self.loot_file()?;
        let w = self.loot.as_mut()?;
        let folder = w.folder.clone()?;
        let now = now_ms();
        let stamp = crate::win32::shell::local_time(now)
            .map(|(y, mo, d, h, mi)| format!("{y}-{mo:02}-{d:02} {h:02}.{mi:02}.{:02}", now / 1000 % 60))
            .unwrap_or_else(|| now.to_string());
        let result = filter::save(&text, &folder, &file, &backups, &stamp);
        w.error = match result {
            Ok(_) => None,
            Err(SaveError::NotOurs) => Some(tr!(
                "{} is already in the game's folder and Pover didn't make it: rename that file to save here.",
                file
            )),
            Err(SaveError::Io(err)) => {
                log::warn!("loot filter save: {err}");
                Some(tr!("Could not save the filter: {}", err))
            }
        };
        let ok = w.error.is_none();
        if ok {
            w.on_disk = Some(text);
            w.unsaved = false;
        }
        w.files = filter::list(&folder);
        w.active = filter::active(&folder);
        cx.notify();
        ok.then_some(file)
    }
}
