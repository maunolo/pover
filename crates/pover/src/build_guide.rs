//! The Guide page's work: build guides imported from a link, a code or one of the player's Path of Building builds,
//! kept in the app's folder (`guides\<id>.json`, one file each), and the step the character's level reaches.
//!
//! A site is only asked when the player clicks Import or Update: one download for a build code, two for a Maxroll
//! guide (its page names its planner).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use pover_core::build_guide::link::{self, MAXROLL_PLANNER_API, Target};
use pover_core::build_guide::pob_data::PobLookup;
use pover_core::build_guide::{self as bg, Guide, GuideChanges, Site, Source, Step, keep_levels, maxroll, pob_xml};
use pover_core::config::LeftCharacter;
use pover_core::data::GameData;
use pover_core::pob::{Request, Selection, TreeData};
use pover_core::{pob, tr};

use crate::net::{Api, NetError};
use crate::pob::tree::Drawing;
use crate::state::{Pover, now_ms};

/// What the last import did, shown on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum GuideMessage {
    /// Imported (or updated): its name, its steps, the steps without a level; for an update, what it changed
    /// (nothing: the guide was up to date).
    Imported {
        name: String,
        steps: usize,
        missing: usize,
        changes: Option<GuideChanges>,
    },
    Failed(String),
}

#[derive(Default)]
pub struct Guides {
    /// Newest first.
    pub list: Vec<Guide>,
    /// The site being downloaded from, while an import runs.
    pub importing: Option<String>,
    pub message: Option<GuideMessage>,
    /// Path of Building's data, read the first time a planner needs it.
    lookup: Option<Arc<PobLookup>>,
    /// The passive trees drawn for steps, by tree version ("" for Path of Building's latest).
    pub trees: HashMap<String, GuideTree>,
    /// In game: the notice of a step, the one coming (Try it in Settings), the steps whose area notice was shown.
    pub notice: Option<crate::guide_game::StepNotice>,
    pub notice_due: Option<std::time::Instant>,
    pub told: HashSet<(String, usize)>,
    /// In game: the step's card (its hotkey).
    pub card: Option<crate::guide_game::StepCard>,
    /// Debug demo: the card and the notice stay at the parking spot, where they are captured.
    pub park: bool,
    /// The step last opened in Build (Open in Build), while the Build page shows that build.
    pub opened: Option<OpenedStep>,
}

/// A guide's step opened on the Build page: the guide and step, and the build's name once Path of Building loaded it
/// (another build loaded there after it ends the link).
#[derive(Clone)]
pub struct OpenedStep {
    pub guide: String,
    pub step: usize,
    pub build_name: Option<String>,
}

/// A tree version's drawing, asked of Path of Building for the steps' trees.
pub enum GuideTree {
    Loading,
    /// Drawn; its pictures come in after (in the Build page's store, `PobState::art`).
    Ready(Arc<Drawing>),
    Failed(String),
}

/// A guide read, before it is kept.
struct Read {
    name: String,
    class: Option<String>,
    ascendancy: Option<String>,
    notes: String,
    steps: Vec<Step>,
    /// The Path of Building code it was read from.
    code: Option<String>,
}

impl Guides {
    /// The guides kept in `dir`, their steps brought up to date with the game data ([`bg::refresh_levels`]). One saved
    /// by an older Pover is read again from its code or file for what it didn't keep ([`upgrade`]), and saved.
    pub fn load(dir: &Path, data: &GameData) -> Self {
        let mut list: Vec<Guide> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                let mut g = serde_json::from_str::<Guide>(&text)
                    .map_err(|err| log::warn!("guide {}: {err}", e.path().display()))
                    .ok()?;
                if g.format < bg::FORMAT {
                    upgrade(&mut g, data);
                    match serde_json::to_string_pretty(&g) {
                        Ok(text) => {
                            if let Err(err) = write_whole(&e.path(), &text) {
                                log::warn!("guide {}: {err}", e.path().display());
                            }
                        }
                        Err(err) => log::warn!("guide {}: {err}", g.id),
                    }
                }
                bg::refresh_levels(&mut g.steps, data);
                Some(g)
            })
            .collect();
        list.sort_by_key(|g| std::cmp::Reverse(g.imported_ms));
        Self { list, ..Default::default() }
    }
}

fn read_build(text: &str, data: &GameData) -> Result<Read, String> {
    let text = text.trim();
    let xml = if text.starts_with('<') { Some(text.to_string()) } else { bg::code_xml(text) };
    let xml = xml.ok_or_else(|| tr!("The link didn't give a Path of Building build.").to_string())?;
    let b = pob_xml::read(&xml, data).map_err(|_| tr!("The link didn't give a Path of Building build.").to_string())?;
    let name = b.name();
    Ok(Read {
        name: if name.is_empty() { tr!("Imported build").to_string() } else { name },
        class: b.class,
        ascendancy: b.ascendancy,
        notes: b.notes,
        steps: b.steps,
        code: (!text.starts_with('<')).then(|| text.to_string()),
    })
}

/// A guide saved by an older Pover, brought to [`bg::FORMAT`]: its trees take their weapon set passives from the
/// Path of Building code (or build file) it was read from, read again. Nothing is downloaded: a guide with neither
/// keeps its trees as they are.
fn upgrade(g: &mut Guide, data: &GameData) {
    if g.format < 1 {
        let text =
            g.source.code.clone().or_else(|| g.source.file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()));
        if let Some(Ok(fresh)) = text.map(|t| read_build(&t, data))
            && bg::take_weapon_sets(&mut g.steps, &fresh.steps)
        {
            log::info!("guide {}: weapon set passives read again from its build", g.id);
        }
    }
    g.format = bg::FORMAT;
}

fn read_planner(json: &str, lookup: &PobLookup, data: &GameData) -> Result<Read, String> {
    let p = maxroll::read(json, lookup, data).map_err(|_| tr!("That Maxroll planner couldn't be read.").to_string())?;
    Ok(Read { name: p.name, class: p.class, ascendancy: None, notes: p.notes, steps: p.steps, code: None })
}

fn net_error(e: NetError) -> String {
    tr!("Couldn't download the build: {}", e)
}

/// Writes a file whole: to a temporary name first, so a half-written guide is never read.
fn write_whole(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = file.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, file)
}

impl Pover {
    fn guides_dir(&self) -> PathBuf {
        self.data_dir.join("guides")
    }

    /// The guide followed: the one picked, else the newest.
    pub fn guide_followed(&self) -> Option<&Guide> {
        let id = &self.config.build_guide.follow;
        self.guides.list.iter().find(|g| &g.id == id).or(self.guides.list.first())
    }

    /// The step of the followed guide the character's level reaches: the first while waiting for a new character.
    pub fn guide_step_now(&self) -> Option<usize> {
        let guide = self.guide_followed()?;
        if self.new_character.is_some() {
            return (!guide.steps.is_empty()).then_some(0);
        }
        bg::current_step(&guide.steps, self.game.char_level?)
    }

    /// Start over for a new character: the guide goes back to its first step, and Pover stops following the
    /// character played. It follows the next character to level up (a new one, from its first level), ignoring
    /// this one's levels in the game's log until then, after a restart too.
    pub fn guide_start_over(&mut self, cx: &mut Context<Self>) {
        let name = self.game.character.take().unwrap_or_default();
        let level = self.game.char_level.take().unwrap_or(0);
        self.game.class_name = None;
        // Settings pinned to that character: the reader would skip every other one, the new one too.
        if !name.is_empty() && self.config.log.character.to_lowercase() == name.to_lowercase() {
            self.config.log.character.clear();
            self.config_changed(cx);
        }
        self.new_character = Some(LeftCharacter { name, level });
        self.mark_state_dirty();
        cx.notify();
    }

    /// Back to the character left behind (Start over undone), until its next level comes from the log.
    pub fn guide_start_over_undo(&mut self, cx: &mut Context<Self>) {
        let Some(left) = self.new_character.take() else { return };
        if !left.name.is_empty() {
            self.game.character = Some(left.name);
            self.game.char_level = (left.level > 0).then_some(left.level);
        }
        self.mark_state_dirty();
        cx.notify();
    }

    /// Path of Building saved the guide's build after Pover read it (a guide from one of the player's builds).
    pub fn guide_file_newer(guide: &Guide) -> bool {
        let Some(file) = guide.source.file.as_deref() else { return false };
        let modified = std::fs::metadata(file).and_then(|m| m.modified()).ok();
        let ms = modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
        ms.is_some_and(|ms| ms > guide.imported_ms.max(guide.checked_ms) + 2_000)
    }

    pub fn guide_follow(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.build_guide.follow = id.to_string();
        self.config_changed(cx);
    }

    fn guide_save(&self, guide: &Guide) {
        let file = self.guides_dir().join(format!("{}.json", guide.id));
        match serde_json::to_string_pretty(guide) {
            Ok(text) => {
                if let Err(e) = write_whole(&file, &text) {
                    log::error!("guide {}: {e}", file.display());
                }
            }
            Err(e) => log::error!("guide {}: {e}", guide.id),
        }
    }

    /// Imports what the player pasted: a link or a code.
    pub fn guide_import(&mut self, input: &str, cx: &mut Context<Self>) {
        let target = link::recognize(input);
        match target {
            Target::Unknown => {
                self.guides.message = Some(GuideMessage::Failed(
                    tr!("Pover doesn't know that link. Paste a Path of Building code, or a link from pobb.in, poe.ninja, Maxroll, poe2db, Pastebin or Rentry.")
                        .to_string(),
                ));
                cx.notify();
            }
            Target::Blocked(site) => {
                self.guides.message = Some(GuideMessage::Failed(tr!(
                    "{} asks for a browser check, so Pover can't read the page. Open it in your browser, use its Path of Building export and paste that code here.",
                    site.label()
                )));
                cx.notify();
            }
            target => self.guide_run(target, None, cx),
        }
    }

    /// Fetches the guide again from where it came from, keeping the levels the player set.
    pub fn guide_update(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(g) = self.guides.list.iter().find(|g| g.id == id) else { return };
        if let Some(file) = g.source.file.clone() {
            self.guide_from_file(Path::new(&file), Some(id.to_string()), cx);
            return;
        }
        let Some(target) = g.source.link.as_deref().map(link::recognize).filter(|t| t.link().is_some()) else { return };
        self.guide_run(target, Some(id.to_string()), cx);
    }

    /// One of the player's own Path of Building builds.
    pub fn guide_from_file(&mut self, path: &Path, update: Option<String>, cx: &mut Context<Self>) {
        let read = std::fs::read_to_string(path)
            .map_err(|e| tr!("Couldn't read the build: {}", e))
            .and_then(|xml| read_build(&xml, self.data));
        let read = read.map(|mut r| {
            if let Some(stem) = path.file_stem() {
                r.name = stem.to_string_lossy().into_owned();
            }
            r
        });
        let source =
            Source { site: Site::PobFile, link: None, file: Some(path.to_string_lossy().into_owned()), code: None };
        self.guide_done(source, update, read, cx);
    }

    /// Path of Building's install folder, for its data.
    fn guide_pob_dir(&self) -> Option<PathBuf> {
        let found = match &self.config.pob.dir {
            Some(dir) => pob::check_install(dir).ok(),
            None => pob::find_install(None),
        };
        found.map(|i| i.dir)
    }

    fn guide_run(&mut self, target: Target, update: Option<String>, cx: &mut Context<Self>) {
        if self.guides.importing.is_some() {
            return;
        }
        let site = target.site().map(Site::label).unwrap_or_default();
        self.guides.importing = Some(site.to_string());
        self.guides.message = None;
        cx.notify();
        let data = self.data;
        let pob_dir = self.guide_pob_dir();
        let lookup = self.guides.lookup.clone();
        let source = Source {
            site: target.site().unwrap_or(Site::Code),
            link: target.link().map(String::from),
            file: None,
            code: None,
        };
        cx.spawn(async move |this, cx| {
            // A download on the build sites' queue.
            let fetch = async |cx: &mut gpui::AsyncApp, url: String| -> Result<String, String> {
                let rx = this
                    .update(cx, |s, _| s.market.net.request(Api::Build, url, None))
                    .map_err(|_| tr!("request dropped").to_string())?;
                rx.await.unwrap_or_else(|_| Err(NetError::Failed(tr!("request dropped").into()))).map_err(net_error)
            };
            let planner = |id: &str| format!("{MAXROLL_PLANNER_API}{id}");
            let result: Result<Read, String> = match &target {
                Target::Code(code) => read_build(code, data),
                Target::Raw { url, .. } => match fetch(cx, url.clone()).await {
                    Ok(text) => cx.background_executor().spawn(async move { read_build(&text, data) }).await,
                    Err(e) => Err(e),
                },
                Target::MaxrollGuide { link } | Target::MaxrollPlanner { link, .. } => {
                    let id = match &target {
                        Target::MaxrollPlanner { id, .. } => Ok(id.clone()),
                        _ => fetch(cx, link.clone()).await.and_then(|html| {
                            link::maxroll_planner_id(&html)
                                .ok_or_else(|| tr!("Pover found no planner in that Maxroll page.").to_string())
                        }),
                    };
                    match id {
                        Ok(id) => match fetch(cx, planner(&id)).await {
                            Ok(json) => {
                                let read = cx
                                    .background_executor()
                                    .spawn(async move {
                                        let lookup = lookup.unwrap_or_else(|| {
                                            Arc::new(pob_dir.map(|d| PobLookup::load(&d)).unwrap_or_default())
                                        });
                                        (read_planner(&json, &lookup, data), lookup)
                                    })
                                    .await;
                                let _ = this.update(cx, |s, _| s.guides.lookup = Some(read.1));
                                read.0
                            }
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    }
                }
                Target::Blocked(_) | Target::Unknown => Err(String::new()),
            };
            let _ = this.update(cx, |s, cx| s.guide_done(source, update, result, cx));
        })
        .detach();
    }

    /// Keeps a guide read (a new one, or `update`'s new version).
    fn guide_done(
        &mut self,
        source: Source,
        update: Option<String>,
        read: Result<Read, String>,
        cx: &mut Context<Self>,
    ) {
        self.guides.importing = None;
        let read = read.and_then(|r| {
            if r.steps.iter().all(|s| s.skills.is_empty() && s.tree.is_none() && s.items.is_empty()) {
                Err(tr!("The build has no skills, trees or items to follow.").to_string())
            } else {
                Ok(r)
            }
        });
        match read {
            Ok(mut r) => {
                let mut source = source;
                if source.file.is_none() {
                    source.code = r.code.take();
                }
                let old = update.as_ref().and_then(|id| self.guides.list.iter().position(|g| &g.id == id));
                let changes = old.map(|i| {
                    let o = &self.guides.list[i];
                    bg::compare(&o.steps, &o.notes, &r.steps, &r.notes)
                });
                // Nothing new: the guide stays as it is, checked now.
                if let (Some(i), Some(c)) = (old, &changes)
                    && c.is_empty()
                {
                    let g = &mut self.guides.list[i];
                    g.checked_ms = now_ms();
                    let g = g.clone();
                    self.guide_save(&g);
                    let missing = g.steps.iter().filter(|s| s.start().is_none()).count();
                    self.guides.message = Some(GuideMessage::Imported {
                        name: g.name,
                        steps: g.steps.len(),
                        missing,
                        changes: changes.clone(),
                    });
                    cx.notify();
                    return;
                }
                if let Some(i) = old {
                    keep_levels(&mut r.steps, &self.guides.list[i].steps);
                }
                let id = update.clone().unwrap_or_else(|| format!("g{}", now_ms()));
                let guide = Guide {
                    id: id.clone(),
                    name: old.map(|i| self.guides.list[i].name.clone()).unwrap_or(r.name),
                    class: r.class,
                    ascendancy: r.ascendancy,
                    source,
                    imported_ms: now_ms(),
                    checked_ms: now_ms(),
                    notes: r.notes,
                    steps: r.steps,
                    format: bg::FORMAT,
                };
                self.guide_save(&guide);
                let missing = guide.steps.iter().filter(|s| s.start().is_none()).count();
                self.guides.message = Some(GuideMessage::Imported {
                    name: guide.name.clone(),
                    steps: guide.steps.len(),
                    missing,
                    changes,
                });
                if let Some(i) = old {
                    self.guides.list.remove(i);
                }
                self.guides.list.insert(0, guide);
                self.config.build_guide.follow = id;
                self.config_changed(cx);
            }
            Err(e) => {
                if !e.is_empty() {
                    self.guides.message = Some(GuideMessage::Failed(e));
                }
            }
        }
        cx.notify();
    }

    pub fn guide_remove(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(i) = self.guides.list.iter().position(|g| g.id == id) else { return };
        let g = self.guides.list.remove(i);
        let file = self.guides_dir().join(format!("{}.json", g.id));
        if let Err(e) = std::fs::remove_file(&file) {
            log::warn!("guide {}: {e}", file.display());
        }
        if self.config.build_guide.follow == id {
            self.config.build_guide.follow = self.guides.list.first().map(|g| g.id.clone()).unwrap_or_default();
            self.config_changed(cx);
        }
        self.guides.message = None;
        cx.notify();
    }

    /// The level a step starts at, as the player sets it (`None` puts back the guide's). The caller redraws.
    pub fn guide_set_level(&mut self, id: &str, step: usize, level: Option<u32>) {
        let Some(g) = self.guides.list.iter_mut().find(|g| g.id == id) else { return };
        let Some(s) = g.steps.get_mut(step) else { return };
        let level = level.filter(|l| (1..=100).contains(l));
        if s.level_set == level {
            return;
        }
        s.level_set = level;
        let g = g.clone();
        self.guide_save(&g);
    }

    /// Debug demo: a build read as if imported from a link.
    #[cfg(debug_assertions)]
    pub fn guide_demo(&mut self, xml: &str, cx: &mut Context<Self>) {
        let source = Source { site: Site::Pobbin, link: Some("https://pobb.in/demo".into()), file: None, code: None };
        let mut read = read_build(xml, self.data);
        // As a build code (Open in Build loads it).
        if let Ok(r) = &mut read {
            use std::io::Write;
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            r.code = z.write_all(xml.as_bytes()).ok().and_then(|_| z.finish().ok()).map(|b| pob::code_text(&b));
        }
        self.guide_done(source, None, read, cx);
        self.guides.message = None;
    }

    /// Asks Path of Building for a tree version's drawing (once): a step's tree is drawn on it. Path of Building is
    /// looked for first when the Build page hasn't been opened yet.
    pub fn guide_tree_want(&mut self, version: &str, cx: &mut Context<Self>) {
        if self.guides.trees.contains_key(version) {
            return;
        }
        if self.pob.install.is_none() && self.pob.client.is_none() {
            self.pob_find(cx);
        }
        let (Some(client), Some(_)) = (self.pob.client.clone(), self.pob.install.as_ref()) else {
            self.guides.trees.insert(
                version.to_string(),
                GuideTree::Failed(
                    tr!("The passive tree is drawn by Path of Building (PoE2): install it to see it.").to_string(),
                ),
            );
            return;
        };
        self.guides.trees.insert(version.to_string(), GuideTree::Loading);
        let version = version.to_string();
        cx.spawn(async move |this, cx| {
            let answer = client.get::<TreeData>(Request::TreeOf { version: version.clone() }).await;
            let drawing = match answer {
                Ok(data) => Arc::new(Drawing::new(data)),
                Err(e) => {
                    let _ = this.update(cx, |s, cx| {
                        s.guides.trees.insert(version, GuideTree::Failed(e));
                        cx.notify();
                    });
                    return;
                }
            };
            let _ = this.update(cx, |s, cx| {
                s.guides.trees.insert(version.clone(), GuideTree::Ready(drawing.clone()));
                // Its pictures, from Path of Building's folder: every passive's icon and frames, and the icons a
                // choice gives.
                let mut names: HashSet<String> = HashSet::new();
                for n in &drawing.data.nodes {
                    names.extend(n.icon.iter().cloned());
                    names.extend(n.frames.iter().flatten().cloned());
                }
                names.extend(drawing.data.more_icons.iter().cloned());
                s.tree_art_want(drawing, names, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A tree that couldn't be drawn is asked for again.
    pub fn guide_tree_retry(&mut self, version: &str, cx: &mut Context<Self>) {
        if matches!(self.guides.trees.get(version), Some(GuideTree::Failed(_))) {
            self.guides.trees.remove(version);
            self.guide_tree_want(version, cx);
        }
    }

    /// Opens a guide's build on the Build page (its file, or its code) with a step's tree and sets picked. False when
    /// the guide has neither (a planner).
    pub fn guide_open_in_build(&mut self, id: &str, step: usize, cx: &mut Context<Self>) -> bool {
        let Some(g) = self.guides.list.iter().find(|g| g.id == id) else { return false };
        let sets = g.steps.get(step).and_then(|s| s.pob_sets).unwrap_or_default();
        // At the step's last level (its first when the guide doesn't say where it ends), not the build's.
        let level =
            g.steps.get(step).and_then(|s| bg::title_end(s).or_else(|| bg::step_end(&g.steps, step)).or(s.start()));
        let (file, code, name) = (g.source.file.clone().map(PathBuf::from), g.source.code.clone(), g.name.clone());
        if file.as_ref().is_none_or(|f| !f.is_file()) && code.is_none() {
            return false;
        }
        if !self.pob.checked {
            self.pob.checked = true;
            self.pob_find(cx);
        }
        self.pob.next_pick = Some(Selection {
            spec: sets.spec,
            skill_set: sets.skill_set,
            item_set: sets.item_set,
            level,
            ..Default::default()
        });
        self.guides.opened = Some(OpenedStep { guide: id.to_string(), step, build_name: None });
        match (file.filter(|f| f.is_file()), code) {
            (Some(path), _) => self.pob_load_file(path, cx),
            (None, Some(code)) => self.pob_load_code_as(&code, name, cx),
            (None, None) => {}
        }
        true
    }

    /// The guide's step the Build page shows, if it still shows it: (guide, step). The first time the build is in,
    /// its name is kept; another build loaded after it (another name) ends the link.
    pub fn guide_opened_step(&mut self) -> Option<(&Guide, usize)> {
        let o = self.guides.opened.as_mut()?;
        if o.build_name.is_none() {
            if self.pob.busy || self.pob.next_pick.is_some() {
                return None;
            }
            o.build_name = Some(self.pob.build_name.clone()?);
        }
        if o.build_name != self.pob.build_name {
            self.guides.opened = None;
            return None;
        }
        let (id, step) = (o.guide.clone(), o.step);
        let g = self.guides.list.iter().find(|g| g.id == id).filter(|g| step < g.steps.len())?;
        Some((g, step))
    }

    /// Forgets the last message (the import box was edited).
    pub fn guide_clear_message(&mut self, cx: &mut Context<Self>) {
        if self.guides.message.take().is_some() {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pover_core::i18n::Lang;

    /// The Guide page's worker commands, with the Path of Building installed: a tree drawn without a build, and the
    /// demo build opened at a step (prints counts and the game's names only):
    /// `POVER_WORKER_EXE=target/debug/pover.exe cargo test -p pover guide_worker -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn guide_worker() {
        use pover_core::pob::{Request, Selection, Summary, TreeState};
        let install = pob::find_install(None).expect("Path of Building installed");
        let client = crate::pob::Pob::new(install.dir.clone(), crate::win32::shell::documents());
        futures::executor::block_on(async {
            let data: TreeData = client.get(Request::TreeOf { version: "0_5".into() }).await.unwrap();
            println!("tree {}: {} passives, {} ascendancies", data.version, data.nodes.len(), data.ascendancies.len());
            assert!(data.ascendancies.iter().any(|a| a.internal == "Huntress1" && a.class == "Huntress"));
            // An unknown version: Path of Building's latest.
            let latest: TreeData = client.get(Request::TreeOf { version: "9_9".into() }).await.unwrap();
            println!("unknown version drawn as {}", latest.version);
            assert!(!latest.nodes.is_empty());

            let xml = crate::ui::guide::DEMO_BUILD.to_string();
            let _: Summary = client.get(Request::Load { xml, name: "demo".into(), boss: None }).await.unwrap();
            let t: TreeState = client.get(Request::TreeState).await.unwrap();
            // A build Path of Building can read: no conversion popup, every section loaded.
            assert_eq!(t.class.as_deref(), Some("Huntress"));
            let pick = Selection { spec: Some(3), skill_set: Some(3), item_set: Some(2), ..Default::default() };
            let _: Summary = client.get(Request::Set(pick)).await.unwrap();
            let t: TreeState = client.get(Request::TreeState).await.unwrap();
            // The step's 23, and the class start.
            assert!(t.alloc.len() >= 23, "{}", t.alloc.len());
            assert_eq!(t.class.as_deref(), Some("Huntress"));
            assert_eq!(t.ascendancy.as_deref(), Some("Amazon"));
        });
    }

    /// A made-up build.
    const XML: &str = r#"<PathOfBuilding2><Build level="10" className="Ranger" ascendClassName="Deadeye" mainSocketGroup="1"/><Skills activeSkillSet="1"><SkillSet id="1" title="Act 1"><Skill enabled="true"><Gem nameSpec="Lightning Arrow" gemId="Metadata/Items/Gems/SkillGemLightningArrow" level="3" enabled="true"/></Skill></SkillSet></Skills></PathOfBuilding2>"#;

    #[test]
    fn builds_read_from_their_xml() {
        let data = GameData::get(Lang::En);
        let r = read_build(XML, data).unwrap();
        assert_eq!(r.name, "Lightning Arrow Deadeye");
        assert_eq!(r.steps.len(), 1);
        assert_eq!(r.steps[0].level, Some(1));
        assert!(read_build("just some text", data).is_err());
    }

    #[test]
    fn guides_kept_and_read_back_newest_first() {
        let dir = std::env::temp_dir().join(format!("pover-guides-test-{}", now_ms()));
        for (id, ms) in [("g1", 1), ("g2", 2)] {
            let g = Guide {
                id: id.into(),
                name: id.into(),
                class: None,
                ascendancy: None,
                source: Source { site: Site::Code, link: None, file: None, code: None },
                imported_ms: ms,
                checked_ms: 0,
                notes: String::new(),
                steps: vec![Step::default()],
                format: bg::FORMAT,
            };
            write_whole(&dir.join(format!("{id}.json")), &serde_json::to_string(&g).unwrap()).unwrap();
        }
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let g = Guides::load(&dir, GameData::get(Lang::En));
        assert_eq!(g.list.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["g2", "g1"]);
        assert!(!dir.join("g1.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn older_guides_take_their_weapon_sets_from_their_code() {
        let data = GameData::get(Lang::En);
        let xml = XML.replace(
            "</Skills>",
            r#"</Skills><Tree activeSpec="1"><Spec title="Act 1" treeVersion="0_5" classId="8" ascendClassId="0" nodes="1,2,3"><WeaponSet2 nodes="3"/></Spec></Tree>"#,
        );
        let mut steps = read_build(&xml, data).unwrap().steps;
        assert_eq!(steps[0].tree.as_ref().unwrap().set_of(3), 2);
        // Saved by an older Pover: no weapon sets, no format.
        steps[0].tree.as_mut().unwrap().weapon_sets.clear();
        let g = Guide {
            id: "old".into(),
            name: "old".into(),
            class: None,
            ascendancy: None,
            source: Source { site: Site::Code, link: None, file: None, code: Some(xml) },
            imported_ms: 1,
            checked_ms: 0,
            notes: String::new(),
            steps,
            format: 0,
        };
        let dir = std::env::temp_dir().join(format!("pover-guides-upgrade-{}", now_ms()));
        write_whole(&dir.join("old.json"), &serde_json::to_string(&g).unwrap()).unwrap();
        let loaded = Guides::load(&dir, data);
        let tree = loaded.list[0].steps[0].tree.as_ref().unwrap();
        assert_eq!((tree.set_of(3), tree.set_of(2)), (2, 0));
        // Saved again in this version's format: read once.
        let saved: Guide = serde_json::from_str(&std::fs::read_to_string(dir.join("old.json")).unwrap()).unwrap();
        assert_eq!(saved.format, bg::FORMAT);
        assert_eq!(saved.steps[0].tree.as_ref().unwrap().set_of(3), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
