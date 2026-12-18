//! The Build page's Skills tab: a skill group's gems and what each support adds, the supports that could go in a
//! socket ranked by what they add, and gem changes tried in Pover. The changes go to the worker's build only: the
//! whole list is sent every time, so undoing is sending it without its last change. They reach PoB's file only when
//! the player saves them as a new skill set ([`super::changes`]).

use std::io::Write;

use gpui::Context;
use pover_core::pob::{self, Exported, GemEdit, Request, SkillGems, SlotCompare, Summary, SupportChoices};

use super::Pob;
use crate::state::Pover;

/// A gem change in, and how the changes bar names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub edit: GemEdit,
    pub label: String,
}

#[derive(Default)]
pub struct Skills {
    /// The Skills tab is shown: its gems are asked for again after every calculation.
    pub open: bool,
    /// The gem changes in, in order.
    pub edits: Vec<Edit>,
    /// The group shown; the main skill's when none.
    pub group: Option<u32>,
    pub gems: Option<Result<SkillGems, String>>,
    pub loading: bool,
    /// The socket supports are looked for (group, gem place; one past the last adds a support), and the supports
    /// ranked for it.
    pub socket: Option<(u32, u32)>,
    pub choices: Option<Result<SupportChoices, String>>,
    pub ranking: bool,
    /// A change tried in the stats, and PoB's answer.
    pub trying: Option<Edit>,
    pub tried: Option<Result<SlotCompare, String>>,
    /// Debug demo: what to do once the gems, then the supports, are in ("pick", "try", "use").
    #[cfg(debug_assertions)]
    pub demo: Option<&'static str>,
}

impl Skills {
    /// What was found for the old calculation: dropped.
    fn forget(&mut self) {
        self.socket = None;
        self.choices = None;
        self.ranking = false;
        self.trying = None;
        self.tried = None;
    }
}

/// A PoB build code of a build's XML.
pub fn build_code(xml: &str) -> Result<String, String> {
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    Ok(pob::code_text(&z.finish().map_err(|e| e.to_string())?))
}

impl Pover {
    /// The Skills tab opened or left.
    pub fn pob_skills_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.pob.skills.open = open;
        if open && self.pob.skills.gems.is_none() && !self.pob.skills.loading {
            self.pob_skill_refresh(cx);
        }
    }

    /// Shows another group's gems (none: the main skill's).
    pub fn pob_skill_group(&mut self, group: Option<u32>, cx: &mut Context<Self>) {
        self.pob.skills.group = group;
        self.pob.skills.forget();
        self.pob.skills.gems = None;
        self.pob_skill_refresh(cx);
    }

    /// Asks PoB for the gems of the group shown.
    pub(crate) fn pob_skill_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() {
            return;
        }
        let generation = self.pob.generation;
        let group = self.pob.skills.group;
        self.pob.skills.loading = true;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<SkillGems>(Request::Skill { group }).await;
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation || s.pob.skills.group != group {
                    return;
                }
                s.pob.skills.loading = false;
                #[cfg(debug_assertions)]
                let demo = answer.as_ref().ok().and_then(|g| {
                    let first = g.supports().next()?.index;
                    s.pob.skills.demo.is_some().then_some((g.group, first))
                });
                s.pob.skills.gems = Some(answer);
                #[cfg(debug_assertions)]
                if let Some((group, gem)) = demo
                    && s.pob.skills.socket.is_none()
                {
                    s.pob_skill_socket(group, gem, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Picks a socket (group, gem place; one past the last adds a support) and ranks the supports that could go in
    /// it; picking it again closes it.
    pub fn pob_skill_socket(&mut self, group: u32, gem: u32, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        let k = &mut self.pob.skills;
        if k.socket == Some((group, gem)) {
            k.forget();
            cx.notify();
            return;
        }
        k.forget();
        k.socket = Some((group, gem));
        k.ranking = true;
        let generation = self.pob.generation;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<SupportChoices>(Request::Supports { group, gem }).await;
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation || s.pob.skills.socket != Some((group, gem)) {
                    return;
                }
                s.pob.skills.ranking = false;
                #[cfg(debug_assertions)]
                let demo = answer.as_ref().ok().and_then(|c| {
                    let best = c.choices.first()?;
                    let edit = Edit {
                        edit: GemEdit::Support { group, gem, id: best.id.clone() },
                        label: pover_core::tr!("{} in place of {}", best.name, c.current.clone().unwrap_or_default()),
                    };
                    Some((s.pob.skills.demo.take()?, edit))
                });
                s.pob.skills.choices = Some(answer);
                #[cfg(debug_assertions)]
                match demo {
                    Some(("try", edit)) => s.pob_skill_try(edit, cx),
                    Some(("use", edit)) => s.pob_skill_edit(edit, cx),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Tries a change in the stats without keeping it; trying it again stops.
    pub fn pob_skill_try(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        let k = &mut self.pob.skills;
        if k.trying.as_ref() == Some(&edit) {
            k.trying = None;
            k.tried = None;
            cx.notify();
            return;
        }
        k.trying = Some(edit.clone());
        k.tried = None;
        let generation = self.pob.generation;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<SlotCompare>(Request::TryGems { edit: edit.edit.clone() }).await;
            let _ = this.update(cx, |s, cx| {
                if s.pob.generation != generation || s.pob.skills.trying.as_ref() != Some(&edit) {
                    return;
                }
                s.pob.skills.tried = Some(answer);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Stops trying a change.
    pub fn pob_skill_untry(&mut self) {
        self.pob.skills.trying = None;
        self.pob.skills.tried = None;
    }

    /// Keeps a change: the build is calculated with it.
    pub fn pob_skill_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let mut edits = self.pob.skills.edits.clone();
        edits.push(edit);
        self.pob.changes.push(super::changes::Change::Gem);
        self.pob_skill_send(edits, cx);
    }

    /// The build calculated with these changes. When PoB can't make one, the changes before stay.
    pub(crate) fn pob_skill_send(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() || self.pob.busy {
            self.pob_fix_changes();
            return;
        }
        let before = std::mem::replace(&mut self.pob.skills.edits, edits.clone());
        self.pob.skills.forget();
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old gems: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        let list = |e: &[Edit]| e.iter().map(|x| x.edit.clone()).collect::<Vec<_>>();
        let (now, then) = (list(&edits), list(&before));
        cx.spawn(async move |this, cx| {
            let (answer, failed) = match client.get::<Summary>(Request::Gems { edits: now }).await {
                Ok(summary) => (Ok(summary), None),
                // PoB is back to the build's own gems: the changes before go in again.
                Err(e) => (client.get::<Summary>(Request::Gems { edits: then }).await, Some(e)),
            };
            let _ = this.update(cx, |s, cx| {
                if failed.is_some() && generation == s.pob.generation {
                    s.pob.skills.edits = before;
                }
                s.pob_fix_changes();
                s.pob_answer(generation, answer, cx);
                if let Some(e) = failed {
                    s.pob.error = Some(e);
                }
                if let Some(text) = item {
                    s.pob_compare_text(text, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// A new calculation: what was ranked or tried is dropped, and the gems shown asked for again.
    pub(crate) fn pob_skills_recalculated(&mut self, cx: &mut Context<Self>) {
        self.pob.skills.forget();
        if self.pob.skills.open {
            self.pob_skill_refresh(cx);
        } else {
            self.pob.skills.gems = None;
        }
    }

    /// Another build, or another skill set: the changes are gone.
    pub(crate) fn pob_skills_reset(&mut self) {
        let open = self.pob.skills.open;
        self.pob.skills = Skills { open, ..Default::default() };
        self.pob_fix_changes();
    }

    /// The PoB client, to export the build with (for its code).
    pub fn pob_client(&self) -> Option<Pob> {
        self.pob.client.clone()
    }
}

/// The build in the worker, gem and passive changes in, as a PoB build code.
pub async fn export_code(client: Pob) -> Result<String, String> {
    let exported = client.get::<Exported>(Request::Export).await?;
    build_code(&exported.xml)
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::Instant;

    use pover_core::pob::{GemEdit, Request, SkillGems, SlotCompare, Summary, SupportChoices};

    use super::*;

    /// The gem commands on a build, with the PoB installed (prints gem names and numbers only):
    /// `POVER_WORKER_EXE=target/debug/pover.exe POVER_TEST_BUILD=<build.xml> cargo test -p pover gem_commands --
    /// --ignored --nocapture`
    #[test]
    #[ignore]
    fn gem_commands() {
        let install = pob::find_install(None).expect("Path of Building installed");
        let client = Pob::new(install.dir.clone(), crate::win32::shell::documents());
        let xml = std::fs::read_to_string(std::env::var("POVER_TEST_BUILD").expect("POVER_TEST_BUILD")).unwrap();
        futures::executor::block_on(async {
            let own: Summary = client.get(Request::Load { xml, name: "test".into(), boss: None }).await.unwrap();
            println!("boss DPS {:?}, map hit {:?}", own.boss.dps(), own.map.hit());
            let t = Instant::now();
            let gems: SkillGems = client.get(Request::Skill { group: None }).await.unwrap();
            println!("group {} ({:?}), editable {}, in {:?}", gems.group, gems.label, gems.editable, t.elapsed());
            for g in &gems.gems {
                println!(
                    "  {} {} {:?} level {:?}/{:?} quality {} adds {:?} / {:?}",
                    g.index, g.name, g.color, g.level, g.max_level, g.quality, g.adds_dps, g.adds_map
                );
            }
            let first = gems.supports().next().expect("a support").index;
            let t = Instant::now();
            let choices: SupportChoices =
                client.get(Request::Supports { group: gems.group, gem: first }).await.unwrap();
            println!("{} supports for {:?} in {:?}", choices.choices.len(), choices.current, t.elapsed());
            for c in choices.choices.iter().take(8) {
                println!("  {} {:?} lineage {} elsewhere {:?}", c.name, c.change, c.lineage, c.elsewhere);
            }
            let best = GemEdit::Support { group: gems.group, gem: first, id: choices.choices[0].id.clone() };
            let tried: SlotCompare = client.get(Request::TryGems { edit: best.clone() }).await.unwrap();
            println!("tried: boss DPS {:?} -> {:?}", tried.boss.before.dps(), tried.boss.after.dps());
            assert_eq!(tried.boss.before.dps(), own.boss.dps());
            // Trying changed nothing.
            let again: SkillGems = client.get(Request::Skill { group: None }).await.unwrap();
            assert_eq!(again.gems.len(), gems.gems.len());
            assert_eq!(again.gems[first as usize - 1].name, gems.gems[first as usize - 1].name);

            let skill = gems.skills().next().expect("a skill gem").index;
            let level = GemEdit::Level { group: gems.group, gem: skill, value: 1 };
            let edited: Summary = client.get(Request::Gems { edits: vec![best, level] }).await.unwrap();
            let original = edited.original.clone().expect("the build's own numbers");
            println!("edited: boss DPS {:?}, own {:?}", edited.boss.dps(), original.boss.dps());
            assert_eq!(original.boss.dps(), own.boss.dps());

            let code = export_code(client.clone()).await.unwrap();
            let mut back = String::new();
            flate2::read::ZlibDecoder::new(&pob::code_bytes(&code).unwrap()[..]).read_to_string(&mut back).unwrap();
            println!("code: {} characters, its build {} characters", code.len(), back.len());
            assert!(back.contains("<PathOfBuilding2"));

            let reset: Summary = client.get(Request::Gems { edits: Vec::new() }).await.unwrap();
            assert_eq!(reset.boss.dps(), own.boss.dps());
            assert!(reset.original.is_none());
            let bad =
                client.get::<Summary>(Request::Gems { edits: vec![GemEdit::Remove { group: 999, gem: 1 }] }).await;
            println!("bad change: {:?}", bad.err());
        });
    }

    /// A granted skill's group (an item's or a passive's skill), with the PoB installed (0.26 or later): its
    /// supports change and stay changed through PoB's calculations, its skill doesn't change. Prints gem names only:
    /// `POVER_WORKER_EXE=target/debug/pover.exe POVER_TEST_BUILD=<build.xml> cargo test -p pover
    /// granted_skill_supports -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn granted_skill_supports() {
        let install = pob::find_install(None).expect("Path of Building installed");
        let client = Pob::new(install.dir.clone(), crate::win32::shell::documents());
        let xml = std::fs::read_to_string(std::env::var("POVER_TEST_BUILD").expect("POVER_TEST_BUILD")).unwrap();
        let names = |gems: &SkillGems| gems.gems.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        futures::executor::block_on(async {
            let own: Summary = client.get(Request::Load { xml, name: "test".into(), boss: None }).await.unwrap();
            let mut found = None;
            for group in 1..=80 {
                let Ok(gems) = client.get::<SkillGems>(Request::Skill { group: Some(group) }).await else { break };
                if let Some(by) = gems.gems.first().and_then(|g| g.granted.clone()) {
                    println!("group {group} from {by}: {:?}, editable {}", names(&gems), gems.editable);
                    if found.is_none() && !gems.no_supports {
                        found = Some(gems);
                    }
                }
            }
            let gems = found.expect("a granted skill's group that takes supports");
            assert!(gems.editable);
            let level = GemEdit::Level { group: gems.group, gem: 1, value: 1 };
            assert!(client.get::<Summary>(Request::Gems { edits: vec![level] }).await.is_err());

            // The best support in place of the first one, or after the last.
            let at = gems.supports().next().map_or(gems.gems.len() as u32 + 1, |g| g.index);
            let choices: SupportChoices = client.get(Request::Supports { group: gems.group, gem: at }).await.unwrap();
            let pick = choices.choices.first().expect("a support that fits");
            println!("in place of {:?}: {} ({:?})", choices.current, pick.name, pick.change);
            let edit = GemEdit::Support { group: gems.group, gem: at, id: pick.id.clone() };
            let edited: Summary = client.get(Request::Gems { edits: vec![edit] }).await.unwrap();
            println!("boss DPS {:?} -> {:?}", own.boss.dps(), edited.boss.dps());
            let after: SkillGems = client.get(Request::Skill { group: Some(gems.group) }).await.unwrap();
            println!("after: {:?}", names(&after));
            assert_eq!(after.gems[0].name, gems.gems[0].name);
            assert_eq!(after.gems[at as usize - 1].name, pick.name);

            // Back to the build's own gems.
            let reset: Summary = client.get(Request::Gems { edits: Vec::new() }).await.unwrap();
            assert_eq!(reset.boss.dps(), own.boss.dps());
            let back: SkillGems = client.get(Request::Skill { group: Some(gems.group) }).await.unwrap();
            assert_eq!(names(&back), names(&gems));
        });
    }
}
