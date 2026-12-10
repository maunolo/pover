//! The Guide page's work: build guides imported from a link, a code or one of the player's Path of Building builds,
//! kept in the app's folder (`guides\<id>.json`, one file each), and the step the character's level reaches.
//!
//! A site is only asked when the player clicks Import or Update: one download for a build code, two for a Maxroll
//! guide (its page names its planner).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use pover_core::build_guide::link::{self, MAXROLL_PLANNER_API, Target};
use pover_core::build_guide::pob_data::PobLookup;
use pover_core::build_guide::{self as bg, Guide, Site, Source, Step, keep_levels, maxroll, pob_xml};
use pover_core::data::GameData;
use pover_core::{pob, tr};

use crate::net::{Api, NetError};
use crate::state::{Pover, now_ms};

/// What the last import did, shown on the page.
#[derive(Debug, Clone, PartialEq)]
pub enum GuideMessage {
    /// Imported (or updated): its name, its steps, the steps without a level.
    Imported {
        name: String,
        steps: usize,
        missing: usize,
        updated: bool,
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
}

/// A guide read, before it is kept.
struct Read {
    name: String,
    class: Option<String>,
    ascendancy: Option<String>,
    notes: String,
    steps: Vec<Step>,
}

impl Guides {
    /// The guides kept in `dir`.
    pub fn load(dir: &Path) -> Self {
        let mut list: Vec<Guide> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let text = std::fs::read_to_string(e.path()).ok()?;
                serde_json::from_str::<Guide>(&text)
                    .map_err(|err| log::warn!("guide {}: {err}", e.path().display()))
                    .ok()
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
    })
}

fn read_planner(json: &str, lookup: &PobLookup, data: &GameData) -> Result<Read, String> {
    let p = maxroll::read(json, lookup, data).map_err(|_| tr!("That Maxroll planner couldn't be read.").to_string())?;
    Ok(Read { name: p.name, class: p.class, ascendancy: None, notes: p.notes, steps: p.steps })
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

    /// The step of the followed guide the character's level reaches.
    pub fn guide_step_now(&self) -> Option<usize> {
        let guide = self.guide_followed()?;
        bg::current_step(&guide.steps, self.game.char_level?)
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
        let source = Source { site: Site::PobFile, link: None, file: Some(path.to_string_lossy().into_owned()) };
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
        let source =
            Source { site: target.site().unwrap_or(Site::Code), link: target.link().map(String::from), file: None };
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
                let old = update.as_ref().and_then(|id| self.guides.list.iter().position(|g| &g.id == id));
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
                    notes: r.notes,
                    steps: r.steps,
                };
                self.guide_save(&guide);
                let missing = guide.steps.iter().filter(|s| s.start().is_none()).count();
                self.guides.message = Some(GuideMessage::Imported {
                    name: guide.name.clone(),
                    steps: guide.steps.len(),
                    missing,
                    updated: old.is_some(),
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
        let source = Source { site: Site::Pobbin, link: Some("https://pobb.in/demo".into()), file: None };
        let read = read_build(xml, self.data);
        self.guide_done(source, None, read, cx);
        self.guides.message = None;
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
                source: Source { site: Site::Code, link: None, file: None },
                imported_ms: ms,
                notes: String::new(),
                steps: vec![Step::default()],
            };
            write_whole(&dir.join(format!("{id}.json")), &serde_json::to_string(&g).unwrap()).unwrap();
        }
        std::fs::write(dir.join("broken.json"), "{").unwrap();
        let g = Guides::load(&dir);
        assert_eq!(g.list.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(), ["g2", "g1"]);
        assert!(!dir.join("g1.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
