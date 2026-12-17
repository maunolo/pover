//! The changes tried in Pover, the Skills tab's gems, the Passive tree tab's passives and the Equipment tab's items,
//! as one list for the changes bar: undone in the order they were made, reset together, and kept as a build code or
//! written over the build's own items, tree and skill set in its file.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use gpui::Context;
use pover_core::pob::{Request, SavedBuild, Summary};
use pover_core::tr;

use super::Pob;
use crate::state::Pover;

/// Which tab a change was made in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Gem,
    Passive,
    Item,
}

/// Backups kept of each build Pover wrote to.
const BACKUPS: usize = 5;

impl Pover {
    /// How many changes are in, and the last one's label.
    pub fn pob_changes(&self) -> (usize, Option<String>) {
        let count = self.pob.skills.edits.len() + self.pob.tree.edits.len() + self.pob.items.edits.len();
        let last = match self.pob.changes.last() {
            Some(Change::Gem) => self.pob.skills.edits.last().map(|e| e.label.clone()),
            Some(Change::Passive) => self.pob.tree.edits.last().map(|e| e.label.clone()),
            Some(Change::Item) => self.pob.items.edits.last().map(|e| e.label.clone()),
            None => None,
        };
        (count, last)
    }

    /// The order of the changes, made to agree with the changes in: a change PoB refused is dropped, one undone
    /// that came back is put back.
    pub(crate) fn pob_fix_changes(&mut self) {
        let (mut gems, mut passives, mut items) =
            (self.pob.skills.edits.len(), self.pob.tree.edits.len(), self.pob.items.edits.len());
        let mut order = Vec::new();
        for c in &self.pob.changes {
            let left = match c {
                Change::Gem => &mut gems,
                Change::Passive => &mut passives,
                Change::Item => &mut items,
            };
            if *left > 0 {
                *left -= 1;
                order.push(*c);
            }
        }
        order.extend(std::iter::repeat_n(Change::Gem, gems));
        order.extend(std::iter::repeat_n(Change::Passive, passives));
        order.extend(std::iter::repeat_n(Change::Item, items));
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
            Some(Change::Item) if !self.pob.busy => {
                self.pob.changes.pop();
                let mut edits = self.pob.items.edits.clone();
                edits.pop();
                self.pob_item_send(edits, cx);
            }
            _ => {}
        }
    }

    /// Back to the build's own gems, passives and items.
    pub fn pob_reset_changes(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        let gems = !self.pob.skills.edits.is_empty();
        let passives = !self.pob.tree.edits.is_empty();
        let items = !self.pob.items.edits.is_empty();
        if self.pob.summary.is_none() || self.pob.busy || !(gems || passives || items) {
            return;
        }
        let (old_gems, old_passives, old_items) =
            (self.pob.skills.edits.clone(), self.pob.tree.edits.clone(), self.pob.items.edits.clone());
        let old_sent = std::mem::take(&mut self.pob.tree.sent);
        self.pob.skills.edits.clear();
        self.pob.tree.edits.clear();
        self.pob.items.edits.clear();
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
            if items && answer.as_ref().is_none_or(|a| a.is_ok()) {
                answer = Some(client.get(Request::Items { edits: Vec::new() }).await);
            }
            let answer = answer.unwrap_or_else(|| Err(tr!("Nothing to reset").to_string()));
            let _ = this.update(cx, |s, cx| {
                // PoB couldn't go back: the changes are still in.
                if answer.is_err() && generation == s.pob.generation {
                    s.pob.skills.edits = old_gems;
                    s.pob.tree.edits = old_passives;
                    s.pob.items.edits = old_items;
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

    /// The changes saved in the build's file: the build is loaded again, with them as its own.
    pub fn pob_saved_build(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.pob_load_file(path, cx);
    }
}

/// Pover's changes written over the build's own in its file (its items, the tree and the skill set shown), after
/// keeping a copy of the file in `backups`. The file must be as Pover loaded it (`loaded`: when it was last saved
/// then).
pub async fn save_build(
    client: Pob,
    path: PathBuf,
    loaded: Option<SystemTime>,
    backups: PathBuf,
) -> Result<SavedBuild, String> {
    let saved = client.get::<SavedBuild>(Request::SaveBuild).await?;
    if saved.items.is_none() && saved.spec.is_none() && saved.skill_set.is_none() {
        return Err(tr!("No changes to save").to_string());
    }
    write_build(&path, loaded, &saved, &backups)?;
    Ok(saved)
}

fn write_build(path: &Path, loaded: Option<SystemTime>, saved: &SavedBuild, backups: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| tr!("Could not save in the build: {}", e).to_string();
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).map_err(failed)?;
    if loaded != Some(modified) {
        return Err(
            tr!("The build file changed since Pover loaded it: try again once Pover loads it again").to_string()
        );
    }
    let xml = std::fs::read_to_string(path).map_err(failed)?;
    let out = overwrite(&xml, saved)?;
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

/// The build's XML with Pover's changes written over its own: its items (the `<Items>` start tag kept, so the item
/// set PoB opens on stays), the tree at `spec_index` of its tree list, the skill set of id `skill_set_id`. The rest is
/// as it was.
pub fn overwrite(xml: &str, saved: &SavedBuild) -> Result<String, String> {
    let crlf = xml.contains("\r\n");
    let mut out = xml.replace("\r\n", "\n");
    if let Some(items) = &saved.items {
        out = replace_items(&out, items).ok_or_else(|| tr!("The build has no item list").to_string())?;
    }
    if let (Some(spec), Some(index)) = (&saved.spec, saved.spec_index) {
        out = replace_spec(&out, index, spec).ok_or_else(|| tr!("The build has no tree list").to_string())?;
    }
    if let (Some(set), Some(id)) = (&saved.skill_set, saved.skill_set_id) {
        out = replace_skill_set(&out, id, set).ok_or_else(|| tr!("The build has no skill sets").to_string())?;
    }
    Ok(if crlf { out.replace('\n', "\r\n") } else { out })
}

/// Where the start tag `<name` begins, at `from` or after.
fn find_tag(xml: &str, name: &str, from: usize) -> Option<usize> {
    let pattern = format!("<{name}");
    let mut at = from;
    while let Some(i) = xml.get(at..)?.find(&pattern) {
        let start = at + i;
        let next = xml.as_bytes().get(start + pattern.len()).copied();
        if matches!(next, Some(b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>')) {
            return Some(start);
        }
        at = start + pattern.len();
    }
    None
}

/// The element `name` starting at `start`: where its start tag ends (past the `>`) and where it ends.
fn element(xml: &str, name: &str, start: usize) -> Option<(usize, usize)> {
    let tag_end = start + xml[start..].find('>')? + 1;
    if xml[..tag_end].ends_with("/>") {
        return Some((tag_end, tag_end));
    }
    let close = format!("</{name}>");
    let end = tag_end + xml[tag_end..].find(&close)? + close.len();
    Some((tag_end, end))
}

/// The spaces and tabs the line of `at` starts with.
fn indent_at(xml: &str, at: usize) -> &str {
    let line = xml[..at].rfind('\n').map_or(0, |i| i + 1);
    let lead = &xml[line..at];
    if lead.chars().all(|c| c == ' ' || c == '\t') { lead } else { "" }
}

/// `fragment` (written from column 0) for the place of an element whose line starts with `indent`: the lines after
/// the first indented as much, blank lines left out.
fn indented(fragment: &str, indent: &str) -> String {
    let lines: Vec<&str> = fragment.lines().filter(|l| !l.trim().is_empty()).collect();
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| if i == 0 { (*l).to_string() } else { format!("{indent}{l}") })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The build's items replaced by those of `fragment` (PoB's `<Items>`), the build's own `<Items>` start tag kept.
fn replace_items(xml: &str, fragment: &str) -> Option<String> {
    let start = find_tag(xml, "Items", 0)?;
    let (tag_end, end) = element(xml, "Items", start)?;
    let indent = indent_at(xml, start);
    let own_tag = &xml[start..tag_end];
    let open = own_tag.strip_suffix("/>").map(|t| format!("{}>", t.trim_end())).unwrap_or_else(|| own_tag.into());
    // The new items: what is inside the fragment's <Items>.
    let f_start = find_tag(fragment, "Items", 0)?;
    let (f_tag_end, f_end) = element(fragment, "Items", f_start)?;
    let inner = if f_tag_end == f_end { "" } else { &fragment[f_tag_end..f_end - "</Items>".len()] };
    let children: Vec<String> =
        inner.lines().filter(|l| !l.trim().is_empty()).map(|l| format!("{indent}{l}")).collect();
    let body = if children.is_empty() { String::new() } else { format!("{}\n", children.join("\n")) };
    Some(format!("{}{open}\n{body}{indent}</Items>{}", &xml[..start], &xml[end..]))
}

/// The tree at `index` (from 1) of the build's tree list replaced by `fragment` (PoB's `<Spec>`).
fn replace_spec(xml: &str, index: u32, fragment: &str) -> Option<String> {
    let tree = find_tag(xml, "Tree", 0)?;
    let (tree_tag_end, tree_end) = element(xml, "Tree", tree)?;
    let mut at = tree_tag_end;
    for n in 1..=index {
        let start = find_tag(xml, "Spec", at).filter(|&s| s < tree_end)?;
        let (_, end) = element(xml, "Spec", start)?;
        if n == index {
            let text = indented(fragment, indent_at(xml, start));
            return Some(format!("{}{text}{}", &xml[..start], &xml[end..]));
        }
        at = end;
    }
    None
}

/// The skill set of id `id` replaced by `fragment` (PoB's `<SkillSet>`).
fn replace_skill_set(xml: &str, id: u32, fragment: &str) -> Option<String> {
    let skills = find_tag(xml, "Skills", 0)?;
    let (skills_tag_end, skills_end) = element(xml, "Skills", skills)?;
    let want = format!(" id=\"{id}\"");
    let mut at = skills_tag_end;
    while let Some(start) = find_tag(xml, "SkillSet", at).filter(|&s| s < skills_end) {
        let (tag_end, end) = element(xml, "SkillSet", start)?;
        let tag = xml[start..tag_end].replace(['\t', '\n'], " ");
        if tag.contains(&want) {
            let text = indented(fragment, indent_at(xml, start));
            return Some(format!("{}{text}{}", &xml[..start], &xml[end..]));
        }
        at = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUILD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PathOfBuilding2>\n\t<Build level=\"90\"/>\n\t<Tree activeSpec=\"2\">\n\t\t<Spec title=\"Early\" nodes=\"1\"/>\n\t\t<Spec title=\"Mine\" nodes=\"1,2\">\n\t\t\t<Sockets/>\n\t\t</Spec>\n\t</Tree>\n\t<Items activeItemSet=\"1\" weaponSet=\"1\">\n\t\t<Item id=\"1\">\n\t\t\tRarity: RARE\n\t\t\tOld Ring\n\t\t\tGold Ring\n\t\t</Item>\n\t\t<ItemSet id=\"1\" weaponSet=\"1\">\n\t\t\t<Slot name=\"Ring 1\" itemId=\"1\"/>\n\t\t</ItemSet>\n\t</Items>\n\t<Skills activeSkillSet=\"2\">\n\t\t<SkillSet id=\"1\" title=\"Leveling\">\n\t\t</SkillSet>\n\t\t<SkillSet id=\"2\" title=\"Mine\">\n\t\t\t<Skill label=\"old\"/>\n\t\t</SkillSet>\n\t</Skills>\n</PathOfBuilding2>\n";

    #[test]
    fn writes_over_the_build_own_sets() {
        let saved = SavedBuild {
            items: Some("<Items activeItemSet=\"3\" weaponSet=\"2\">\n\t<Item id=\"1\">\n\t\tRarity: RARE\n\t\tNew Ring\n\t\tGold Ring\n\t</Item>\n\t<ItemSet id=\"1\" weaponSet=\"1\">\n\t\t<Slot name=\"Ring 1\" itemId=\"1\"/>\n\t</ItemSet>\n</Items>\n".into()),
            spec: Some("<Spec title=\"Mine\" nodes=\"1,2,3\">\n\t<Sockets/>\n</Spec>\n".into()),
            spec_index: Some(2),
            skill_set: Some("<SkillSet id=\"2\" title=\"Mine\">\n\t<Skill label=\"new\"/>\n</SkillSet>\n".into()),
            skill_set_id: Some(2),
        };
        let out = overwrite(BUILD, &saved).unwrap();
        // The items: the new ones, under the build's own <Items> tag.
        assert!(out.contains(
            "\t<Items activeItemSet=\"1\" weaponSet=\"1\">\n\t\t<Item id=\"1\">\n\t\t\tRarity: RARE\n\t\t\tNew Ring\n"
        ));
        assert!(!out.contains("Old Ring") && !out.contains("activeItemSet=\"3\""));
        // The second tree, the first as it was.
        assert!(out.contains("\t\t<Spec title=\"Early\" nodes=\"1\"/>\n\t\t<Spec title=\"Mine\" nodes=\"1,2,3\">\n\t\t\t<Sockets/>\n\t\t</Spec>\n\t</Tree>"));
        // Skill set 2, set 1 as it was.
        assert!(out.contains("\t\t<SkillSet id=\"1\" title=\"Leveling\">\n\t\t</SkillSet>\n\t\t<SkillSet id=\"2\" title=\"Mine\">\n\t\t\t<Skill label=\"new\"/>\n\t\t</SkillSet>\n\t</Skills>"));
        assert!(!out.contains("label=\"old\""));
        assert!(
            out.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<PathOfBuilding2>\n\t<Build level=\"90\"/>")
        );
        // Only what changed: the items alone leave the tree and skills.
        let items_only = overwrite(BUILD, &SavedBuild { items: saved.items.clone(), ..Default::default() }).unwrap();
        assert!(items_only.contains("nodes=\"1,2\"") && items_only.contains("label=\"old\""));
        // Line ends as the file had them.
        let crlf = overwrite(&BUILD.replace('\n', "\r\n"), &saved).unwrap();
        assert!(crlf.contains("\t\t</Item>\r\n") && !crlf.replace("\r\n", "").contains('\n'));
        // No such tree, or no item list: nothing is written.
        assert!(
            overwrite(BUILD, &SavedBuild { spec: saved.spec.clone(), spec_index: Some(3), ..Default::default() })
                .is_err()
        );
        assert!(overwrite("<PathOfBuilding2/>", &saved).is_err());
    }

    #[test]
    fn writes_items_into_an_empty_list() {
        let xml = "<PathOfBuilding2>\n\t<Items activeItemSet=\"1\"/>\n</PathOfBuilding2>\n";
        let saved = SavedBuild {
            items: Some("<Items>\n\t<Item id=\"1\">\n\t\tRarity: MAGIC\n\t</Item>\n</Items>".into()),
            ..Default::default()
        };
        assert_eq!(
            overwrite(xml, &saved).unwrap(),
            "<PathOfBuilding2>\n\t<Items activeItemSet=\"1\">\n\t\t<Item id=\"1\">\n\t\t\tRarity: MAGIC\n\t\t</Item>\n\t</Items>\n</PathOfBuilding2>\n"
        );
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
        let saved = SavedBuild { spec: Some("<Spec title=\"x\"/>".into()), spec_index: Some(1), ..Default::default() };
        // Saved again since it was loaded: not written.
        assert!(write_build(&build, Some(SystemTime::UNIX_EPOCH), &saved, &dir.join("backups")).is_err());
        let loaded = std::fs::metadata(&build).unwrap().modified().unwrap();
        write_build(&build, Some(loaded), &saved, &dir.join("backups")).unwrap();
        assert!(std::fs::read_to_string(&build).unwrap().contains("\t\t<Spec title=\"x\"/>\n\t\t<Spec title=\"Mine\""));
        assert!(!dir.join("b.xml.pover").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
