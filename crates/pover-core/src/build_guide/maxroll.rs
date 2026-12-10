//! A Maxroll planner's steps. A planner has profiles ("Leveling", "Endgame"); a profile has skill steps, gear
//! variants and passive trees. Skill steps and gear variants are paired into steps like a Path of Building build's
//! sets ([`super::pair`]). Passive trees named after levels or acts are paired too; otherwise they are alternatives,
//! and the active one is taken in the order its points were planned, as many points as the step's last level gives
//! ([`super::passive_points`]).
//!
//! Planners name gems, items and mods by game ids; their names come from Path of Building's data ([`PobLookup`]).

use serde_json::Value;

use super::pob_data::{PobLookup, fill_ranges};
use super::pob_xml::humanize_gem_id;
use super::{
    Rarity, SkillGroup, Step, StepGem, StepItem, StepTree, fill_levels, pair, passive_points, step_end, title_level,
};
use crate::data::GameData;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Planner {
    pub name: String,
    pub class: Option<String>,
    pub notes: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// Not a planner (or one without profiles).
    NotAPlanner,
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// Maxroll's slots as Path of Building names them.
fn slot_name(slot: &str) -> Option<String> {
    Some(
        match slot {
            "Weapon" => "Weapon 1",
            "Offhand" => "Weapon 2",
            "Weapon2" => "Weapon 1 Swap",
            "Offhand2" => "Weapon 2 Swap",
            "Helm" => "Helmet",
            "BodyArmour" => "Body Armour",
            "Gloves" => "Gloves",
            "Boots" => "Boots",
            "Belt" => "Belt",
            "Amulet" => "Amulet",
            "Ring" | "Ring1" => "Ring 1",
            "Ring2" => "Ring 2",
            "Ring3" => "Ring 3",
            _ => {
                let (kind, n) = slot.split_at(slot.find(|c: char| c.is_ascii_digit())?);
                return matches!(kind, "Flask" | "Charm").then(|| format!("{kind} {n}"));
            }
        }
        .to_string(),
    )
}

/// Lexical rich text (Maxroll's notes) as plain text: a line per paragraph, "• " before list items.
pub fn rich_text(v: &Value) -> String {
    fn walk(node: &Value, out: &mut String, depth: usize) {
        if depth > 40 {
            return;
        }
        let kind = node.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind == "heading" {
            out.push_str("# ");
        }
        if kind == "linebreak" {
            out.push('\n');
        } else if let Some(t) = node.get("text").and_then(Value::as_str) {
            out.push_str(t);
        }
        if kind == "listitem" {
            out.push_str("• ");
        }
        for child in arr(node.get("children").unwrap_or(&Value::Null)) {
            walk(child, out, depth + 1);
        }
        if matches!(kind, "paragraph" | "heading" | "listitem" | "quote") {
            out.push('\n');
        }
    }
    if let Some(s) = v.as_str() {
        return s.trim().to_string();
    }
    let mut out = String::new();
    walk(v.get("root").unwrap_or(v), &mut out, 0);
    let mut lines: Vec<&str> = out.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

fn gems_of(step: &Value, lookup: &PobLookup) -> Vec<SkillGroup> {
    arr(&step["skills"])
        .iter()
        .filter_map(|s| {
            let gems: Vec<StepGem> = arr(&s["gems"])
                .iter()
                .filter_map(|g| {
                    let id = g["id"].as_str().filter(|id| !id.is_empty())?;
                    let (name, support) = match lookup.gem(id) {
                        Some((n, s)) => (n.to_string(), s),
                        None => (humanize_gem_id(id), id.contains("SupportGem")),
                    };
                    Some(StepGem {
                        name,
                        support,
                        level: g["level"].as_u64().unwrap_or(0) as u32,
                        quality: g["quality"].as_u64().unwrap_or(0) as u32,
                        enabled: true,
                    })
                })
                .collect();
            (!gems.is_empty()).then(|| SkillGroup { label: String::new(), enabled: true, gems })
        })
        .collect()
}

/// A mod group ({mod id: {stat: value}}) as lines; mods Path of Building doesn't know are left out.
fn mod_texts(group: &Value, lookup: &PobLookup) -> Vec<String> {
    let Some(map) = group.as_object() else { return Vec::new() };
    map.iter()
        .filter_map(|(id, stats)| {
            let lines = lookup.mod_lines(id)?;
            let values: Vec<f64> =
                stats.as_object().map(|o| o.values().filter_map(Value::as_f64).collect()).unwrap_or_default();
            Some(fill_ranges(lines, &values))
        })
        .flatten()
        .collect()
}

fn item_of(slot: String, it: &Value, lookup: &PobLookup) -> StepItem {
    let name = text(&it["name"]);
    let mods = &it["mods"];
    let implicits = ["enchant", "implicit", "rune"].iter().flat_map(|g| mod_texts(&mods[*g], lookup)).collect();
    let explicit =
        ["fractured", "explicit", "crafted", "desecrated"].iter().flat_map(|g| mod_texts(&mods[*g], lookup)).collect();
    StepItem {
        slot,
        rarity: Rarity::parse(it["rarity"].as_str().unwrap_or_default()),
        name: if name == "New Item" { String::new() } else { name },
        base: String::new(),
        implicits,
        mods: explicit,
        text: String::new(),
    }
}

/// The nodes of a passive variant's plan, in the order they were planned: its history is a list of node ids, or
/// of `{add: [...], remove: [...]}` steps; a node is `123` or `{id: 123, ...}`.
fn planned_nodes(variant: &Value) -> Vec<Vec<u32>> {
    let id = |n: &Value| n.as_u64().or_else(|| n["id"].as_u64()).map(|n| n as u32);
    let mut out: Vec<u32> = Vec::new();
    let mut snapshots = Vec::new();
    for h in arr(&variant["history"]) {
        if h.get("add").is_some() || h.get("remove").is_some() {
            for n in arr(&h["add"]).iter().filter_map(id) {
                if !out.contains(&n) {
                    out.push(n);
                }
                snapshots.push(out.clone());
            }
            for n in arr(&h["remove"]).iter().filter_map(id) {
                out.retain(|x| *x != n);
            }
            snapshots.push(out.clone());
        } else if let Some(n) = id(h) {
            if !out.contains(&n) {
                out.push(n);
            }
            snapshots.push(out.clone());
        }
    }
    snapshots
}

/// The plan as it was once `points` passives were taken: the last moment it had no more than that.
fn tree_at(snapshots: &[Vec<u32>], points: u32) -> Vec<u32> {
    snapshots.iter().rev().find(|s| s.len() as u32 <= points).or(snapshots.first()).cloned().unwrap_or_default()
}

fn steps_of(profile: &Value, items: &Value, lookup: &PobLookup, data: &GameData) -> (Vec<Step>, Option<Vec<Vec<u32>>>) {
    let group = text(&profile["name"]);
    let skill_steps = arr(&profile["skills"]["steps"]);
    let gear = arr(&profile["equipment"]["variants"]);
    let passives = arr(&profile["passives"]["variants"]);
    let titles = |list: &[Value]| list.iter().map(|v| text(&v["name"])).collect::<Vec<_>>();
    // Passive trees named after levels are steps; otherwise they are alternatives.
    let trees_are_steps =
        passives.len() > 1 && passives.iter().any(|v| title_level(&text(&v["name"]), data).start.is_some());
    let lists = vec![titles(skill_steps), titles(gear), if trees_are_steps { titles(passives) } else { Vec::new() }];
    let mut steps = Vec::new();
    let pairs = pair(&lists, data);
    for (n, (title, picks)) in pairs.iter().enumerate() {
        let mut step = Step {
            title: if title.is_empty() && pairs.len() == 1 {
                group.clone()
            } else if title.is_empty() {
                format!("Step {}", n + 1)
            } else {
                title.clone()
            },
            group: group.clone(),
            ..Default::default()
        };
        if let Some(i) = picks[0] {
            step.skills = gems_of(&skill_steps[i], lookup);
        }
        if let Some(i) = picks[1]
            && let Some(slots) = gear[i]["items"].as_object()
        {
            for (slot, id) in slots {
                let key = id.as_u64().map(|n| n.to_string()).or_else(|| id.as_str().map(String::from));
                if let (Some(slot), Some(it)) = (slot_name(slot), key.and_then(|k| items.get(&k))) {
                    step.items.push(item_of(slot, it, lookup));
                }
            }
        }
        if let Some(i) = picks[2] {
            let nodes = planned_nodes(&passives[i]).pop().unwrap_or_default();
            step.tree = Some(StepTree { nodes, ..Default::default() });
        }
        steps.push(step);
    }
    // The alternatives: the active one, taken by the points of each step's levels once the levels are known.
    let plan = (!trees_are_steps && !passives.is_empty()).then(|| {
        let active = profile["passives"]["active"].as_u64().unwrap_or(0) as usize;
        planned_nodes(&passives[active.min(passives.len() - 1)])
    });
    (steps, plan)
}

/// Reads a planner (the JSON of planners.maxroll.gg, whose "data" is JSON text).
pub fn read(json: &str, lookup: &PobLookup, data: &GameData) -> Result<Planner, ReadError> {
    let top: Value = serde_json::from_str(json).map_err(|_| ReadError::NotAPlanner)?;
    let inner: Value = match &top["data"] {
        Value::String(s) => serde_json::from_str(s).map_err(|_| ReadError::NotAPlanner)?,
        v => v.clone(),
    };
    let profiles = arr(&inner["profiles"]);
    if profiles.is_empty() {
        return Err(ReadError::NotAPlanner);
    }
    let items = &inner["items"];
    let mut steps = Vec::new();
    let mut plans = Vec::new();
    for profile in profiles {
        let (s, plan) = steps_of(profile, items, lookup, data);
        plans.push((steps.len()..steps.len() + s.len(), plan, text(&profile["ascendancy"])));
        steps.extend(s);
    }
    // One profile: no group to tell steps apart by.
    if profiles.len() == 1 {
        for s in &mut steps {
            s.group.clear();
        }
    }
    fill_levels(&mut steps, data);
    // Trees from the plans, by the points at each step's last level (the last step takes the whole plan).
    for (range, plan, ascendancy) in plans {
        if let Some(plan) = plan {
            for i in range.clone() {
                let nodes = match step_end(&steps, i) {
                    Some(end) => tree_at(&plan, passive_points(end, data)),
                    None => plan.last().cloned().unwrap_or_default(),
                };
                steps[i].tree = Some(StepTree { nodes, ..Default::default() });
            }
        }
        for step in &mut steps[range] {
            if let Some(t) = &mut step.tree {
                t.ascendancy = ascendancy.clone();
            }
        }
    }
    let class = text(&profiles[0]["ascendancy"]).trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let mut notes: Vec<String> = Vec::new();
    for key in ["intro", "summary"] {
        let n = rich_text(&inner["globalNotes"][key]);
        if !n.is_empty() && !notes.contains(&n) {
            notes.push(n);
        }
    }
    for p in profiles {
        let w = &p["widgetNotes"];
        for key in ["skills", "passives", "equipment"] {
            let n = rich_text(&w[key]);
            if !n.is_empty() && !notes.contains(&n) {
                notes.push(n);
            }
        }
    }
    let name = text(&top["name"]);
    let name = name.trim_end_matches(" Build Guide").trim_end_matches(" Guide").trim().to_string();
    Ok(Planner {
        name: if name.is_empty() { text(&profiles[0]["name"]) } else { name },
        class: (!class.is_empty()).then_some(class),
        notes: notes.join("\n\n"),
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> &'static GameData {
        GameData::get(crate::i18n::Lang::En)
    }

    fn lookup() -> PobLookup {
        let mut l = PobLookup::default();
        l.add_gems(
            "name = \"Rapid Attacks I\",\ngameId = \"Metadata/Items/Gems/SupportGemMartialTempo\",\n},\nname = \"Lightning Arrow\",\ngameId = \"Metadata/Items/Gems/SkillGemLightningArrow\",\n},",
        );
        l.add_mods("[\"LifeRegeneration2\"] = { type = \"Suffix\", affix = \"x\", \"(2.1-3) Life Regeneration per second\", statOrder = { 1 } },");
        l
    }

    fn planner() -> String {
        let data = serde_json::json!({
            "profiles": [{
                "name": "Campaign", "ascendancy": "Ranger1",
                "skills": {"steps": [
                    {"name": "Act 1", "skills": [{"gems": [
                        {"id": "Metadata/Items/Gems/SkillGemLightningArrow", "level": 20},
                        {"id": "Metadata/Items/Gems/SupportGemMartialTempo", "level": 20}]}]},
                    {"name": "Act 2", "skills": [{"gems": [{"id": "Metadata/Items/Gem/SkillGemLightningRod"}]}]},
                    {"name": "Endgame", "skills": []}
                ]},
                "equipment": {"variants": [
                    {"name": "Act 1", "items": {"BodyArmour": 1, "Charm1": 2, "Weird": 1}},
                    {"name": "Act 3", "items": {"BodyArmour": 2}}
                ]},
                "passives": {"active": 1, "variants": [
                    {"name": "Other", "history": [1, 2]},
                    {"name": "Damage First", "history": [{"add": [10, 11, 12, 13]}, {"add": [14, 15]}, {"add": [16], "remove": [10]}]}
                ]},
                "widgetNotes": {"skills": {"root": {"children": [{"type": "paragraph", "children": [{"type": "text", "text": "Use Lightning Arrow."}]}]}}}
            }],
            "items": {
                "1": {"rarity": "rare", "name": "Corpse Wrap", "mods": {"explicit": {"LifeRegeneration2": {"base_life_regeneration_rate_per_minute": 144}, "Unknown": {"x": 1}}}},
                "2": {"rarity": "magic", "mods": {}}
            },
            "globalNotes": {"intro": "Read the guide."}
        });
        serde_json::json!({"name": "Lightning Arrow Deadeye Leveling Build Guide", "data": data.to_string()})
            .to_string()
    }

    #[test]
    fn steps_of_a_planner() {
        let p = read(&planner(), &lookup(), data()).unwrap();
        assert_eq!(p.name, "Lightning Arrow Deadeye Leveling");
        assert_eq!(p.class.as_deref(), Some("Ranger"));
        assert!(p.notes.contains("Read the guide.") && p.notes.contains("Use Lightning Arrow."));
        let titles: Vec<_> = p.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Act 1", "Act 2", "Endgame"]);
        assert!(p.steps.iter().all(|s| s.group.is_empty()));
        assert_eq!(p.steps[0].level, Some(1));
        assert_eq!(p.steps[2].level, Some(super::super::MAPS_LEVEL));
        let g = &p.steps[0].skills[0].gems;
        assert_eq!((g[0].name.as_str(), g[0].support), ("Lightning Arrow", false));
        assert_eq!((g[1].name.as_str(), g[1].support), ("Rapid Attacks I", true));
        assert_eq!(p.steps[1].skills[0].gems[0].name, "Lightning Rod");
        // Gear: Act 1's for Acts 1 and 2; the slot Maxroll names oddly is left out.
        let body = &p.steps[0].items.iter().find(|i| i.slot == "Body Armour").unwrap();
        assert_eq!(body.name, "Corpse Wrap");
        assert_eq!(body.mods, ["2.4 Life Regeneration per second"]);
        assert!(p.steps[0].items.iter().any(|i| i.slot == "Charm 1" && i.rarity == Rarity::Magic));
        assert_eq!(p.steps[0].items.len(), 2);
        assert_eq!(p.steps[1].items, p.steps[0].items);
        // The active plan, by points: the last step takes it all (node 10 refunded).
        let last = p.steps[2].tree.as_ref().unwrap();
        assert_eq!(last.nodes, [11, 12, 13, 14, 15, 16]);
        assert!(p.steps[0].tree.as_ref().unwrap().nodes.len() <= p.steps[1].tree.as_ref().unwrap().nodes.len());
    }

    #[test]
    fn not_a_planner() {
        assert_eq!(read("{}", &lookup(), data()), Err(ReadError::NotAPlanner));
        assert_eq!(read("<html>", &lookup(), data()), Err(ReadError::NotAPlanner));
    }

    #[test]
    fn slots() {
        assert_eq!(slot_name("Charm2").as_deref(), Some("Charm 2"));
        assert_eq!(slot_name("Flask1").as_deref(), Some("Flask 1"));
        assert_eq!(slot_name("Offhand").as_deref(), Some("Weapon 2"));
        assert_eq!(slot_name("Weird"), None);
    }

    #[test]
    fn the_sample_planner_reads() {
        // A real planner saved by hand for development, when it is there.
        let Some(path) = std::env::var_os("POVER_MAXROLL_SAMPLE") else { return };
        let json = std::fs::read_to_string(path).unwrap();
        let l = std::env::var_os("APPDATA")
            .map(|a| PobLookup::load(&std::path::Path::new(&a).join("Path of Building Community (PoE2)")))
            .unwrap_or_default();
        let p = read(&json, &l, data()).unwrap();
        for s in &p.steps {
            let gems: Vec<_> = s.skills.iter().flat_map(|g| g.gems.iter().map(|x| x.name.as_str())).collect();
            println!(
                "{} [{}] lv {:?}: {} groups, {} items, {} nodes: {}",
                s.title,
                s.group,
                s.level,
                s.skills.len(),
                s.items.len(),
                s.tree.as_ref().map_or(0, |t| t.nodes.len()),
                gems.join(", ")
            );
            for it in &s.items {
                println!("   {} {:?} {:?} {:?} {:?}", it.slot, it.rarity, it.name, it.implicits, it.mods);
            }
        }
        assert!(!p.steps.is_empty());
    }
}
