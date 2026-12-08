//! The changes tried in Pover, the Skills tab's gems and the Passive tree tab's passives, as one list for the changes
//! bar: undone in the order they were made, reset together, and kept as a build code or as new sets in the build's
//! file (a new tree, a new skill set) beside the build's own.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::Context;
use pover_core::pob::{NewSets, Request, Selection, Summary};
use pover_core::tr;

use super::Pob;
use crate::state::Pover;

/// Which tab a change was made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Gem,
    Passive,
}

/// What new sets are named after the build's own (PoB's names are the game's, in English).
pub const SUFFIX: &str = " (Pover)";

/// Backups kept of each build Pover wrote to.
const BACKUPS: usize = 5;

impl Pover {
    /// How many changes are in, and the last one's label.
    pub fn pob_changes(&self) -> (usize, Option<String>) {
        let count = self.pob.skills.edits.len() + self.pob.tree.edits.len();
        let last = match self.pob.changes.last() {
            Some(Change::Gem) => self.pob.skills.edits.last().map(|e| e.label.clone()),
            Some(Change::Passive) => self.pob.tree.edits.last().map(|e| e.label.clone()),
            None => None,
        };
        (count, last)
    }

    /// The order of the changes, made to agree with the changes in: a change PoB refused is dropped, one undone
    /// that came back is put back.
    pub(crate) fn pob_fix_changes(&mut self) {
        let (mut gems, mut passives) = (self.pob.skills.edits.len(), self.pob.tree.edits.len());
        let mut order = Vec::new();
        for c in &self.pob.changes {
            let left = match c {
                Change::Gem => &mut gems,
                Change::Passive => &mut passives,
            };
            if *left > 0 {
                *left -= 1;
                order.push(*c);
            }
        }
        order.extend(std::iter::repeat_n(Change::Gem, gems));
        order.extend(std::iter::repeat_n(Change::Passive, passives));
        self.pob.changes = order;
    }

    /// Takes the last change back (a passive one even while PoB calculates: it goes once PoB is done).
    pub fn pob_undo(&mut self, cx: &mut Context<Self>) {
        match self.pob.changes.last() {
            Some(Change::Gem) if !self.pob.busy => {
                self.pob.changes.pop();
                let mut edits = self.pob.skills.edits.clone();
                edits.pop();
                self.pob_skill_send(edits, cx);
            }
            Some(Change::Passive) => {
                self.pob.changes.pop();
                let mut edits = self.pob.tree.edits.clone();
                edits.pop();
                self.pob_tree_send(edits, cx);
            }
            _ => {}
        }
    }

    /// Back to the build's own gems and passives.
    pub fn pob_reset_changes(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        let gems = !self.pob.skills.edits.is_empty();
        let passives = !self.pob.tree.edits.is_empty();
        if self.pob.summary.is_none() || self.pob.busy || !(gems || passives) {
            return;
        }
        let (old_gems, old_passives) = (self.pob.skills.edits.clone(), self.pob.tree.edits.clone());
        let old_sent = std::mem::take(&mut self.pob.tree.sent);
        self.pob.skills.edits.clear();
        self.pob.tree.edits.clear();
        self.pob.tree.tried = None;
        self.pob.changes.clear();
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        cx.spawn(async move |this, cx| {
            let mut answer: Option<Result<Summary, String>> = None;
            if gems {
                answer = Some(client.get(Request::Gems { edits: Vec::new() }).await);
            }
            if passives && answer.as_ref().is_none_or(|a| a.is_ok()) {
                answer = Some(client.get(Request::Passives { edits: Vec::new() }).await);
            }
            let answer = answer.unwrap_or_else(|| Err(tr!("Nothing to reset").to_string()));
            let _ = this.update(cx, |s, cx| {
                // PoB couldn't go back: the changes are still in.
                if answer.is_err() && generation == s.pob.generation {
                    s.pob.skills.edits = old_gems;
                    s.pob.tree.edits = old_passives;
                    s.pob.tree.sent = old_sent;
                    s.pob_fix_changes();
                }
                s.pob_answer(generation, answer, cx);
                if let Some(text) = item {
                    s.pob_compare_text(text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Where the changes can be saved: the build's file, and when Pover loaded it (none for a build from a code).
    pub fn pob_save_target(&self) -> Option<(PathBuf, Option<SystemTime>)> {
        let path = self.config.pob.build.clone()?;
        Some((path, self.pob.build_modified))
    }

    /// The changes saved as new sets: Pover shows them (the build loaded again, the new tree and skill set picked).
    pub fn pob_saved_sets(&mut self, path: PathBuf, sets: &NewSets, cx: &mut Context<Self>) {
        let pick = Selection { spec: sets.spec_id, skill_set: sets.skill_set_id, ..Default::default() };
        self.config.pob.selection.merge(&pick);
        self.config_changed(cx);
        self.pob_load_file(path, cx);
    }
}

/// Pover's changes added to the build's file as new sets (its own sets stay as they are), after keeping a copy of the
/// file in `backups`. The file must be as Pover loaded it (`loaded`: when it was last saved then).
pub async fn save_sets(
    client: Pob,
    path: PathBuf,
    loaded: Option<SystemTime>,
    backups: PathBuf,
) -> Result<NewSets, String> {
    let sets = client.get::<NewSets>(Request::SaveSets { suffix: SUFFIX.into() }).await?;
    if sets.spec.is_none() && sets.skill_set.is_none() {
        return Err(tr!("No changes to save").to_string());
    }
    write_sets(&path, loaded, &sets, &backups)?;
    Ok(sets)
}

fn write_sets(path: &Path, loaded: Option<SystemTime>, sets: &NewSets, backups: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| tr!("Could not save in the build: {}", e).to_string();
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).map_err(failed)?;
    if loaded != Some(modified) {
        return Err(
            tr!("The build file changed since Pover loaded it: try again once Pover loads it again").to_string()
        );
    }
    let xml = std::fs::read_to_string(path).map_err(failed)?;
    let out = insert_sets(&xml, sets)?;
    backup(path, backups).map_err(failed)?;
    // Written beside it, then put in its place: the build is never half written.
    let temp = path.with_extension("xml.pover");
    std::fs::write(&temp, out).map_err(failed)?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        failed(e)
    })
}

/// A copy of the build in `dir`, named after it and the time; only the last few of each build are kept.
fn backup(path: &Path, dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    std::fs::copy(path, dir.join(format!("{stem}.{stamp}.xml")))?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            name.strip_prefix(&format!("{stem}.")).is_some_and(|rest| {
                rest.strip_suffix(".xml").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
        })
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(BACKUPS);
    for p in &old[..extra] {
        let _ = std::fs::remove_file(p);
    }
    Ok(())
}

/// The build's XML with the new sets in: the tree at the end of its tree list, the skill set at the end of its skill
/// sets.
pub fn insert_sets(xml: &str, sets: &NewSets) -> Result<String, String> {
    let mut out = xml.to_string();
    if let Some(spec) = &sets.spec {
        insert_before_last(&mut out, "</Tree>", spec).ok_or_else(|| tr!("The build has no tree list").to_string())?;
    }
    if let Some(set) = &sets.skill_set {
        insert_before_last(&mut out, "</Skills>", set).ok_or_else(|| tr!("The build has no skill sets").to_string())?;
    }
    Ok(out)
}

/// `fragment` put on the lines before the last `close` tag (which starts a line), one level further in.
fn insert_before_last(xml: &mut String, close: &str, fragment: &str) -> Option<()> {
    let at = xml.rfind(close)?;
    let line = xml[..at].rfind('\n').map_or(0, |i| i + 1);
    let indent = &xml[line..at];
    if !indent.chars().all(|c| c == ' ' || c == '\t') {
        return None;
    }
    let inner = format!("{indent}\t");
    let text: String = fragment.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{inner}{l}\n")).collect();
    xml.insert_str(line, &text);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PathOfBuilding2>\n\t<Build level=\"90\"/>\n\t<Tree activeSpec=\"1\">\n\t\t<Spec title=\"Mine\" nodes=\"1,2\"/>\n\t</Tree>\n\t<Skills activeSkillSet=\"1\">\n\t\t<SkillSet id=\"1\" title=\"Mine\">\n\t\t</SkillSet>\n\t</Skills>\n</PathOfBuilding2>\n";

    #[test]
    fn adds_sets_after_the_build_own() {
        let sets = NewSets {
            spec: Some("<Spec title=\"Mine (Pover)\" nodes=\"1,2,3\">\n\t<Sockets/>\n</Spec>\n".into()),
            skill_set: Some("<SkillSet id=\"2\" title=\"Mine (Pover)\"/>\n".into()),
            ..Default::default()
        };
        let out = insert_sets(BUILD, &sets).unwrap();
        assert!(out.contains(
            "\t\t<Spec title=\"Mine\" nodes=\"1,2\"/>\n\t\t<Spec title=\"Mine (Pover)\" nodes=\"1,2,3\">\n\t\t\t<Sockets/>\n\t\t</Spec>\n\t</Tree>"
        ));
        assert!(out.contains("\t\t</SkillSet>\n\t\t<SkillSet id=\"2\" title=\"Mine (Pover)\"/>\n\t</Skills>"));
        // The rest is as it was.
        assert!(out.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PathOfBuilding2>\n\t<Build level=\"90\"/>\n\t<Tree activeSpec=\"1\">"));
        // Only the tree: the skills stay.
        let tree_only = insert_sets(BUILD, &NewSets { spec: sets.spec.clone(), ..Default::default() }).unwrap();
        assert!(!tree_only.contains("SkillSet id=\"2\""));
        // No tree list: nothing is written.
        assert!(insert_sets("<PathOfBuilding2/>", &sets).is_err());
    }

    #[test]
    fn keeps_a_few_backups() {
        let dir = std::env::temp_dir().join(format!("pover-backups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let build = dir.join("My build.xml");
        std::fs::write(&build, BUILD).unwrap();
        let backups = dir.join("backups");
        std::fs::create_dir_all(&backups).unwrap();
        for stamp in 1..=7 {
            std::fs::write(backups.join(format!("My build.{stamp}.xml")), "old").unwrap();
        }
        std::fs::write(backups.join("Other.1.xml"), "other").unwrap();
        backup(&build, &backups).unwrap();
        let names: Vec<String> = std::fs::read_dir(&backups)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.iter().filter(|n| n.starts_with("My build.")).count(), BACKUPS);
        assert!(names.contains(&"Other.1.xml".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_only_the_file_loaded() {
        let dir = std::env::temp_dir().join(format!("pover-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let build = dir.join("b.xml");
        std::fs::write(&build, BUILD).unwrap();
        let sets = NewSets { spec: Some("<Spec title=\"x\"/>".into()), ..Default::default() };
        // Saved again since it was loaded: not written.
        assert!(write_sets(&build, Some(SystemTime::UNIX_EPOCH), &sets, &dir.join("backups")).is_err());
        let loaded = std::fs::metadata(&build).unwrap().modified().unwrap();
        write_sets(&build, Some(loaded), &sets, &dir.join("backups")).unwrap();
        assert!(std::fs::read_to_string(&build).unwrap().contains("\t\t<Spec title=\"x\"/>\n\t</Tree>"));
        assert!(!dir.join("b.xml.pover").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
