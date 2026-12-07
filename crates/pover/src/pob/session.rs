//! The Build page's state: the PoB install, the player's builds, the build loaded and its numbers, and the item
//! compared with it. The worker does the calculating; answers that come after the player moved on are dropped.

use std::io::Read;
use std::path::PathBuf;

use gpui::Context;
use pover_core::item_lang;
use pover_core::pob::{self, BuildFile, Compare, Install, InstallError, Request, Selection, Summary};
use pover_core::tr;

use super::Pob;
use crate::state::Pover;
use crate::win32::shell;

#[derive(Default)]
pub struct PobState {
    /// Looked for PoB and the builds (on the first visit to the Build page).
    pub checked: bool,
    pub install: Option<Install>,
    /// Why the folder picked isn't usable.
    pub install_error: Option<String>,
    client: Option<Pob>,
    pub builds_dir: Option<PathBuf>,
    pub builds: Vec<BuildFile>,
    /// The build shown: its name, and PoB's numbers once calculated.
    pub build_name: Option<String>,
    pub summary: Option<Summary>,
    /// A load or a new pick is being calculated.
    pub busy: bool,
    pub error: Option<String>,
    /// The item compared: its name as copied, then PoB's answer.
    pub compare_item: Option<String>,
    pub compare: Option<Result<Compare, String>>,
    pub comparing: bool,
    /// An item to compare once the build is calculated.
    pub pending_compare: Option<String>,
    /// Bumped by every load and pick: answers to an older one are dropped.
    generation: u64,
}

fn install_error(e: InstallError) -> String {
    match e {
        InstallError::NotPob => tr!("This folder doesn't have Path of Building in it").to_string(),
        InstallError::Poe1 => {
            tr!("This is Path of Building for Path of Exile 1: Pover needs the PoE2 one").to_string()
        }
    }
}

/// The build XML in a PoB build code.
fn code_xml(code: &str) -> Result<String, String> {
    let bad = || tr!("That isn't a Path of Building build code").to_string();
    let bytes = pob::code_bytes(code).ok_or_else(bad)?;
    let mut xml = String::new();
    flate2::read::ZlibDecoder::new(&bytes[..]).read_to_string(&mut xml).map_err(|_| bad())?;
    if !xml.contains("<PathOfBuilding") {
        return Err(bad());
    }
    Ok(xml)
}

impl Pover {
    /// The Build page opened: find PoB and the builds the first time, and calculate the last build again.
    pub fn pob_open(&mut self, cx: &mut Context<Self>) {
        if self.pob.checked {
            return;
        }
        self.pob.checked = true;
        self.pob_find(cx);
        if self.pob.summary.is_none()
            && !self.pob.busy
            && let Some(path) = self.config.pob.build.clone()
            && path.is_file()
        {
            self.pob_load_file(path, cx);
        }
    }

    /// Looks for PoB (in the folder picked, else where its installer puts it) and lists the builds.
    pub fn pob_find(&mut self, cx: &mut Context<Self>) {
        let chosen = self.config.pob.dir.clone();
        let found = match &chosen {
            Some(dir) => pob::check_install(dir).map_err(install_error),
            None => pob::find_install(None).ok_or_else(|| tr!("Path of Building (PoE2) not found").to_string()),
        };
        let same = matches!((&found, &self.pob.install), (Ok(a), Some(b)) if a.dir == b.dir);
        match found {
            Ok(install) => {
                if !same {
                    let documents = shell::documents();
                    self.pob.client = Some(Pob::new(install.dir.clone(), documents));
                    self.pob.summary = None;
                }
                self.pob.install = Some(install);
                self.pob.install_error = None;
            }
            Err(e) => {
                self.pob.install = None;
                self.pob.client = None;
                self.pob.summary = None;
                self.pob.install_error = Some(e);
            }
        }
        self.pob_list_builds();
        cx.notify();
    }

    pub fn pob_list_builds(&mut self) {
        let dir = shell::documents().map(|d| pob::builds_dir(&d));
        self.pob.builds = dir.as_deref().map(pob::list_builds).unwrap_or_default();
        self.pob.builds_dir = dir;
    }

    /// The player typed PoB's folder ("" = look for it again).
    pub fn pob_set_dir(&mut self, dir: &str, cx: &mut Context<Self>) {
        let dir = dir.trim().trim_matches('"');
        self.config.pob.dir = (!dir.is_empty()).then(|| PathBuf::from(dir));
        self.config_changed(cx);
        self.pob_find(cx);
        if self.pob.install.is_some()
            && self.pob.summary.is_none()
            && let Some(path) = self.config.pob.build.clone()
        {
            self.pob_load_file(path, cx);
        }
    }

    /// Loads a build file (again). The main skill and sets picked are kept for the same build, reset for another.
    pub fn pob_load_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let xml = match std::fs::read_to_string(&path) {
            Ok(xml) => xml,
            Err(e) => {
                self.pob.error = Some(tr!("Could not read the build: {}", e));
                cx.notify();
                return;
            }
        };
        if self.config.pob.build.as_ref() != Some(&path) {
            let boss = self.config.pob.selection.boss;
            self.config.pob.selection = Selection { boss, ..Default::default() };
        }
        self.config.pob.build = Some(path);
        self.config_changed(cx);
        self.pob_load(xml, name, cx);
    }

    /// Loads a build from a code exported by PoB.
    pub fn pob_load_code(&mut self, code: &str, cx: &mut Context<Self>) {
        match code_xml(code) {
            Ok(xml) => {
                let boss = self.config.pob.selection.boss;
                self.config.pob.selection = Selection { boss, ..Default::default() };
                self.config.pob.build = None;
                self.config_changed(cx);
                self.pob_load(xml, tr!("Imported build").to_string(), cx);
            }
            Err(e) => {
                self.pob.error = Some(e);
                cx.notify();
            }
        }
    }

    fn pob_load(&mut self, xml: String, name: String, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.build_name = Some(name.clone());
        self.pob.summary = None;
        self.pob.compare = None;
        self.pob.compare_item = None;
        self.pob.error = None;
        self.pob.busy = true;
        let selection = self.config.pob.selection.clone();
        cx.spawn(async move |this, cx| {
            let mut answer = client.get::<Summary>(Request::Load { xml, name, boss: selection.boss }).await;
            // The main skill and sets picked last time for this build.
            let rest = Selection { boss: None, ..selection };
            if answer.is_ok() && rest != Selection::default() {
                answer = client.get::<Summary>(Request::Set(rest)).await.or(answer);
            }
            let _ = this.update(cx, |s, cx| s.pob_answer(generation, answer, cx));
        })
        .detach();
        cx.notify();
    }

    /// The player picked a main skill, a set or the boss kind.
    pub fn pob_select(&mut self, pick: Selection, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() {
            return;
        }
        self.config.pob.selection.merge(&pick);
        self.config_changed(cx);
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old picks: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Summary>(Request::Set(pick)).await;
            let _ = this.update(cx, |s, cx| {
                s.pob_answer(generation, answer, cx);
                if let Some(text) = item {
                    s.pob_compare_text(text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn pob_answer(&mut self, generation: u64, answer: Result<Summary, String>, cx: &mut Context<Self>) {
        if generation != self.pob.generation {
            return;
        }
        self.pob.busy = false;
        match answer {
            Ok(summary) => {
                self.pob.summary = Some(summary);
                self.pob.error = None;
                if let Some(text) = self.pob.pending_compare.take() {
                    self.pob_compare_text(text, cx);
                }
            }
            Err(e) => self.pob.error = Some(e),
        }
        cx.notify();
    }

    /// Compares the item on the clipboard (copied in game with Ctrl+C) with the build.
    pub fn pob_compare_clipboard(&mut self, cx: &mut Context<Self>) {
        match crate::win32::clipboard::read_text().filter(|t| pover_core::item::looks_like_item(t)) {
            Some(text) => self.pob_compare_text(text, cx),
            None => {
                self.pob.compare_item = None;
                self.pob.compare =
                    Some(Err(tr!("No item on the clipboard: hover one in game and press Ctrl+C").to_string()));
                cx.notify();
            }
        }
    }

    /// Compares an item's text with the build. Items copied on a Portuguese client are read in English first.
    pub fn pob_compare_text(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() || self.pob.busy {
            // Compared once the build is calculated.
            self.pob.pending_compare = Some(text);
            return;
        }
        let english = if item_lang::is_pt_item(&text) {
            match self.translate_pt(&text, cx) {
                Some(en) => en,
                None => {
                    self.pob.compare = Some(Err(tr!("Reading the Portuguese item… try again in a moment").to_string()));
                    cx.notify();
                    return;
                }
            }
        } else {
            text.clone()
        };
        let generation = self.pob.generation;
        self.pob.compare_item = Some(text);
        self.pob.comparing = true;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Compare>(Request::Compare { item: english }).await;
            let _ = this.update(cx, |s, cx| {
                if generation != s.pob.generation {
                    return;
                }
                s.pob.comparing = false;
                s.pob.compare = Some(answer);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
