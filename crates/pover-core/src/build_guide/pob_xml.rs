//! A Path of Building build's steps: its skill sets, trees and item sets, paired by title into steps (see
//! [`super::pair`]), and its notes. Items are read from Path of Building's own item text.

use std::collections::HashMap;

use roxmltree::{Document, Node};

use super::{PobSets, SkillGroup, Step, StepGem, StepItem, StepTree, fill_levels, order_steps, pair};
use crate::data::GameData;

/// A build read for its steps.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadBuild {
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    pub level: Option<u32>,
    /// The build's main skill (its main socket group's first skill gem).
    pub main_skill: Option<String>,
    pub notes: String,
    pub steps: Vec<Step>,
}

impl ReadBuild {
    /// A name for the build: its main skill and its ascendancy (or class).
    pub fn name(&self) -> String {
        let who = self.ascendancy.as_deref().or(self.class.as_deref()).unwrap_or_default();
        match self.main_skill.as_deref() {
            Some(skill) if !who.is_empty() => format!("{skill} {who}"),
            Some(skill) => skill.to_string(),
            None if !who.is_empty() => who.to_string(),
            None => String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    /// Not XML at all.
    Xml,
    /// XML, but not a Path of Building build.
    NotABuild,
}

fn yes(node: Node, name: &str) -> bool {
    node.attribute(name).is_none_or(|v| !v.eq_ignore_ascii_case("false"))
}

fn num(node: Node, name: &str) -> Option<u32> {
    node.attribute(name).and_then(|v| v.trim().parse().ok())
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.children().filter(move |n| n.has_tag_name(name))
}

/// "Metadata/Items/Gems/SupportGemChainTwo" → "Chain Two": a gem's name when nothing better says it.
pub fn humanize_gem_id(id: &str) -> String {
    let tail = id.rsplit('/').next().unwrap_or(id);
    let tail = tail.trim_start_matches("SkillGem").trim_start_matches("SupportGem");
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in tail.chars() {
        if let Some(p) = prev
            && (c.is_ascii_uppercase() || c.is_ascii_digit())
            && p.is_ascii_lowercase()
        {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out
}

fn group_of(skill: Node) -> Option<SkillGroup> {
    // Skills an item grants: not gems the player sockets.
    if skill.attribute("source").is_some_and(|s| !s.is_empty()) {
        return None;
    }
    let gems: Vec<StepGem> = children(skill, "Gem")
        .filter_map(|g| {
            let id = g.attribute("gemId").unwrap_or_default();
            let skill_id = g.attribute("skillId").unwrap_or_default();
            let name = g
                .attribute("nameSpec")
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from)
                .or_else(|| (!id.is_empty()).then(|| humanize_gem_id(id)))?;
            Some(StepGem {
                name,
                // PoE2's support gems are "SkillGem…Support" (an older id "SupportGem…"), their skill "Support…".
                support: id.contains("SupportGem") || id.ends_with("Support") || skill_id.starts_with("Support"),
                level: num(g, "level").unwrap_or(0),
                quality: num(g, "quality").unwrap_or(0),
                enabled: yes(g, "enabled"),
            })
        })
        .collect();
    (!gems.is_empty()).then(|| SkillGroup {
        label: skill.attribute("label").unwrap_or_default().trim().to_string(),
        enabled: yes(skill, "enabled"),
        gems,
    })
}

/// Reads a build's XML.
pub fn read(xml: &str, data: &GameData) -> Result<ReadBuild, ReadError> {
    let doc = Document::parse(xml).map_err(|_| ReadError::Xml)?;
    let root = doc.root_element();
    if !root.tag_name().name().starts_with("PathOfBuilding") {
        return Err(ReadError::NotABuild);
    }
    let section = |name: &str| root.children().find(|n| n.has_tag_name(name));
    let mut out = ReadBuild::default();
    let main_group = if let Some(build) = section("Build") {
        let named =
            |a: &str| build.attribute(a).map(str::trim).filter(|v| !v.is_empty() && *v != "None").map(String::from);
        out.class = named("className");
        out.ascendancy = named("ascendClassName");
        out.level = num(build, "level");
        num(build, "mainSocketGroup")
    } else {
        None
    };
    out.notes = section("Notes").map(|n| n.text().unwrap_or_default().trim().to_string()).unwrap_or_default();

    // Skill sets (an older build has its skills right under <Skills>).
    let mut skill_sets: Vec<(String, Vec<SkillGroup>)> = Vec::new();
    let mut skill_ids: Vec<Option<u32>> = Vec::new();
    let mut active_skills = 0;
    if let Some(skills) = section("Skills") {
        let sets: Vec<Node> = children(skills, "SkillSet").collect();
        if sets.is_empty() {
            let groups: Vec<SkillGroup> = children(skills, "Skill").filter_map(group_of).collect();
            if !groups.is_empty() {
                skill_sets.push((String::new(), groups));
                skill_ids.push(None);
            }
        } else {
            let active = skills.attribute("activeSkillSet");
            for (i, set) in sets.iter().enumerate() {
                if set.attribute("id") == active {
                    active_skills = i;
                }
                let groups = children(*set, "Skill").filter_map(group_of).collect();
                skill_sets.push((set.attribute("title").unwrap_or_default().trim().to_string(), groups));
                skill_ids.push(num(*set, "id"));
            }
        }
    }
    // The main skill: the main socket group of the active skill set (counted over every group, as Path of
    // Building counts them).
    if let (Some(main), Some(skills)) = (main_group, section("Skills")) {
        let set = children(skills, "SkillSet").nth(active_skills).unwrap_or(skills);
        out.main_skill = children(set, "Skill")
            .nth((main as usize).saturating_sub(1))
            .and_then(|s| children(s, "Gem").find(|g| !g.attribute("gemId").unwrap_or_default().contains("SupportGem")))
            .and_then(|g| g.attribute("nameSpec"))
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());
    }

    // Trees.
    let mut trees: Vec<(String, StepTree)> = Vec::new();
    if let Some(tree) = section("Tree") {
        for spec in children(tree, "Spec") {
            let ids = |list: &str| -> Vec<u32> { list.split(',').filter_map(|n| n.trim().parse().ok()).collect() };
            let nodes = ids(spec.attribute("nodes").unwrap_or_default());
            // The passives taken with a weapon set's points: `<WeaponSet1 nodes="…"/>`, `<WeaponSet2 …/>`.
            let mut weapon_sets = std::collections::BTreeMap::new();
            for child in spec.children().filter(|c| c.is_element()) {
                let set = child.tag_name().name().strip_prefix("WeaponSet").and_then(|n| n.parse::<u8>().ok());
                if let Some(set) = set.filter(|s| (1..=3).contains(s)) {
                    weapon_sets
                        .extend(ids(child.attribute("nodes").unwrap_or_default()).into_iter().map(|id| (id, set)));
                }
            }
            trees.push((
                spec.attribute("title").unwrap_or_default().trim().to_string(),
                StepTree {
                    version: spec.attribute("treeVersion").unwrap_or_default().to_string(),
                    class_id: num(spec, "classId").unwrap_or(0),
                    ascendancy_id: num(spec, "ascendClassId").unwrap_or(0),
                    // Path of Building's newer builds also name it by the game's id ("Ranger1"): the class and
                    // ascendancy numbers changed between tree versions.
                    ascendancy: spec.attribute("ascendancyInternalId").unwrap_or_default().trim().to_string(),
                    nodes,
                    weapon_sets,
                },
            ));
        }
    }

    // Item sets (an older build has its slots right under <Items>).
    let mut item_sets: Vec<(String, Vec<StepItem>)> = Vec::new();
    let mut item_ids: Vec<Option<u32>> = Vec::new();
    if let Some(items) = section("Items") {
        let texts: HashMap<&str, String> = children(items, "Item")
            .filter_map(|i| {
                let text: String = i.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect();
                Some((i.attribute("id")?, text.trim().to_string()))
            })
            .collect();
        let slots_of = |set: Node| -> Vec<StepItem> {
            children(set, "Slot")
                .filter_map(|s| {
                    let id = s.attribute("itemId").filter(|id| *id != "0")?;
                    let text = texts.get(id)?;
                    Some(parse_item(s.attribute("name")?, text))
                })
                .collect()
        };
        let sets: Vec<Node> = children(items, "ItemSet").collect();
        if sets.is_empty() {
            let slots = slots_of(items);
            if !slots.is_empty() {
                item_sets.push((String::new(), slots));
                item_ids.push(None);
            }
        } else {
            for set in sets {
                item_sets.push((set.attribute("title").unwrap_or_default().trim().to_string(), slots_of(set)));
                item_ids.push(num(set, "id"));
            }
        }
    }

    let titles = vec![
        skill_sets.iter().map(|s| s.0.clone()).collect::<Vec<_>>(),
        trees.iter().map(|s| s.0.clone()).collect(),
        item_sets.iter().map(|s| s.0.clone()).collect(),
    ];
    for (n, (title, picks)) in pair(&titles, data).into_iter().enumerate() {
        // The step's title: the driving set's, else another of its sets'.
        let named = |list: usize| picks[list].map(|i| titles[list][i].clone()).filter(|t| !t.is_empty());
        let title =
            Some(title).filter(|t| !t.is_empty()).or_else(|| named(0)).or_else(|| named(1)).or_else(|| named(2));
        out.steps.push(Step {
            title: title.unwrap_or_else(|| format!("Step {}", n + 1)),
            skills: picks[0].map(|i| skill_sets[i].1.clone()).unwrap_or_default(),
            tree: picks[1].map(|i| trees[i].1.clone()),
            items: picks[2].map(|i| item_sets[i].1.clone()).unwrap_or_default(),
            pob_sets: Some(PobSets {
                spec: picks[1].map(|i| i as u32 + 1),
                skill_set: picks[0].and_then(|i| skill_ids[i]),
                item_set: picks[2].and_then(|i| item_ids[i]),
            }),
            ..Default::default()
        });
    }
    // A build with one set of each is a guide of one step.
    if out.steps.len() == 1 && titles.iter().all(|t| t.len() <= 1) && out.steps[0].title.starts_with("Step ") {
        out.steps[0].title = "Build".into();
    }
    // In the order of their levels, then each given its level.
    order_steps(&mut out.steps, data);
    fill_levels(&mut out.steps, data);
    Ok(out)
}

// -------------------------------------------------------------------- item text

/// Lines of Path of Building's item text that are about the item, not its mods.
const ITEM_KEYS: [&str; 34] = [
    "Unique ID",
    "Item Level",
    "Quality",
    "Sockets",
    "LevelReq",
    "Level",
    "Implicits",
    "Variant",
    "Selected Variant",
    "Has Alt Variant",
    "Selected Alt Variant",
    "League",
    "Source",
    "Radius",
    "Limited to",
    "Prefix",
    "Suffix",
    "Armour",
    "Evasion",
    "Energy Shield",
    "Ward",
    "Spirit",
    "Requires",
    "Rune",
    "Catalyst",
    "CatalystQuality",
    "Talisman Tier",
    "ArmourBasePercentile",
    "EvasionBasePercentile",
    "EnergyShieldBasePercentile",
    "WardBasePercentile",
    "Cluster Jewel Skill",
    "Cluster Jewel Node Count",
    "Charm Slots",
];

/// Lines that only flag the item.
const ITEM_FLAGS: [&str; 9] = [
    "Corrupted",
    "Mirrored",
    "Unidentified",
    "Fractured Item",
    "Synthesised Item",
    "Desecrated Item",
    "Sanctified",
    "Split",
    "Crafted: true",
];

fn is_item_key(line: &str) -> bool {
    line.split_once(':').is_some_and(|(k, _)| ITEM_KEYS.contains(&k.trim())) || ITEM_FLAGS.contains(&line)
}

/// "{range:0.5}{crafted}+(10-20) to Strength" → its tags and the line without them.
fn tags(line: &str) -> (Vec<&str>, &str) {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(r) = rest.strip_prefix('{') {
        let Some(end) = r.find('}') else { break };
        out.push(&r[..end]);
        rest = &r[end + 1..];
    }
    (out, rest)
}

/// "(10-20)" in a line, rolled at `range` (0 to 1) as Path of Building rolls it.
fn roll(line: &str, range: f64) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')').map(|c| open + c) else { break };
        let inner = &rest[open + 1..close];
        let parsed = inner.rsplit_once('-').and_then(|(a, b)| {
            let (a, b) = (a.trim(), b.trim());
            Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?, a.contains('.') || b.contains('.')))
        });
        out.push_str(&rest[..open]);
        match parsed {
            Some((a, b, decimal)) => {
                let v = a + (b - a) * range;
                if decimal {
                    out.push_str(&format!("{}", (v * 10.).round() / 10.));
                } else {
                    out.push_str(&format!("{}", v.round() as i64));
                }
            }
            None => out.push_str(&rest[open..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// An item from Path of Building's text of it, in `slot`.
pub fn parse_item(slot: &str, text: &str) -> StepItem {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut item = StepItem { slot: slot.to_string(), text: text.to_string(), ..Default::default() };
    let mut i = 0;
    if let Some(r) = lines.first().and_then(|l| l.strip_prefix("Rarity:")) {
        item.rarity = super::Rarity::parse(r);
        i = 1;
    }
    let named = matches!(item.rarity, super::Rarity::Rare | super::Rarity::Unique);
    if let Some(first) = lines.get(i) {
        if named {
            item.name = first.to_string();
            item.base = lines.get(i + 1).map(|b| b.to_string()).unwrap_or_default();
            i += 2;
        } else {
            // A normal item is its base; a magic one's name has the base inside.
            item.name = first.to_string();
            if item.rarity == super::Rarity::Normal {
                item.base = first.to_string();
            }
            i += 1;
        }
    }
    let variants = lines.iter().filter(|l| l.starts_with("Variant:")).count();
    let selected: Option<usize> = lines
        .iter()
        .find_map(|l| l.strip_prefix("Selected Variant:"))
        .and_then(|v| v.trim().parse().ok())
        .or((variants > 0).then_some(variants));
    let mut implicits_left: Option<usize> = None;
    for line in &lines[i.min(lines.len())..] {
        if let Some(n) = line.strip_prefix("Implicits:") {
            implicits_left = n.trim().parse().ok();
            continue;
        }
        if is_item_key(line) {
            continue;
        }
        let (tags, text) = tags(line);
        if let Some(v) = tags.iter().find_map(|t| t.strip_prefix("variant:")) {
            let wanted = selected.map(|s| s.to_string());
            if !v.split(',').any(|x| Some(x.trim().to_string()) == wanted) {
                continue;
            }
        }
        let range = tags.iter().find_map(|t| t.strip_prefix("range:")).and_then(|r| r.parse().ok()).unwrap_or(0.5);
        let text = roll(text, range);
        if text.is_empty() {
            continue;
        }
        let implicit = match implicits_left.as_mut() {
            Some(n) if *n > 0 => {
                *n -= 1;
                true
            }
            _ => tags.iter().any(|t| *t == "enchant" || *t == "rune" || *t == "implicit"),
        };
        if implicit {
            item.implicits.push(text);
        } else {
            item.mods.push(text);
        }
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_guide::Rarity;

    fn data() -> &'static GameData {
        GameData::get(crate::i18n::Lang::En)
    }

    const BUILD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<PathOfBuilding2>
  <Build level="31" className="Ranger" ascendClassName="Deadeye" mainSocketGroup="1"/>
  <Skills activeSkillSet="2">
    <SkillSet id="1" title="Act 1">
      <Skill enabled="true" label="">
        <Gem nameSpec="Lightning Arrow" gemId="Metadata/Items/Gems/SkillGemLightningArrow" level="3" quality="0" enabled="true"/>
        <Gem nameSpec="Pierce I" gemId="Metadata/Items/Gems/SupportGemPierce" skillId="SupportPiercePlayer" level="1" enabled="true"/>
      </Skill>
      <Skill enabled="true" source="Item:3:Some Unique">
        <Gem nameSpec="Granted Skill" gemId="Metadata/Items/Gems/SkillGemGranted" level="10"/>
      </Skill>
    </SkillSet>
    <SkillSet id="2" title="Act 3 (lvl 24-35)">
      <Skill enabled="true">
        <Gem nameSpec="Lightning Arrow" gemId="Metadata/Items/Gems/SkillGemLightningArrow" level="11" quality="5" enabled="true"/>
        <Gem nameSpec="Chain I" gemId="Metadata/Items/Gems/SupportGemChain" level="1" enabled="true"/>
      </Skill>
      <Skill enabled="false">
        <Gem nameSpec="" gemId="Metadata/Items/Gems/SkillGemHeraldOfThunder" level="8"/>
      </Skill>
    </SkillSet>
  </Skills>
  <Tree activeSpec="2">
    <Spec title="Act 1" treeVersion="0_3" classId="2" ascendClassId="0" nodes="10,11,12"><URL>x</URL></Spec>
    <Spec title="Act 3 (lvl 24-35)" treeVersion="0_3" classId="2" ascendClassId="1" ascendancyInternalId="Ranger1" nodes="10,11,12,13,14,15"><URL>x</URL><WeaponSet1 nodes="13"/><WeaponSet2 nodes="14,15"/></Spec>
  </Tree>
  <Notes>
^xE05030Leveling^7
Use Lightning Arrow.
  </Notes>
  <Items activeItemSet="1">
    <Item id="1">
Rarity: RARE
Dread Shroud
Quilted Vest
Unique ID: abc
Item Level: 30
Quality: 20
Sockets: S S
LevelReq: 25
Implicits: 1
{enchant}+10% to Cold Resistance
{range:0.5}+(60-68) to maximum Life
{crafted}+22% to Lightning Resistance
Corrupted
<ModRange range="0.5" id="1"/>
    </Item>
    <Item id="2">
Rarity: UNIQUE
Some Boots
Laced Boots
Variant: Pre 0.2
Variant: Current
Selected Variant: 2
Implicits: 0
{variant:1}10% increased Movement Speed
{variant:2}{range:1}(20-30)% increased Movement Speed
    </Item>
    <ItemSet id="1" title="Default">
      <Slot name="Body Armour" itemId="1"/>
      <Slot name="Boots" itemId="2"/>
      <Slot name="Helmet" itemId="0"/>
    </ItemSet>
  </Items>
</PathOfBuilding2>"#;

    #[test]
    fn steps_of_a_build() {
        let b = read(BUILD, data()).unwrap();
        assert_eq!(b.class.as_deref(), Some("Ranger"));
        assert_eq!(b.ascendancy.as_deref(), Some("Deadeye"));
        assert_eq!(b.main_skill.as_deref(), Some("Lightning Arrow"));
        assert_eq!(b.name(), "Lightning Arrow Deadeye");
        assert!(b.notes.starts_with("^xE05030Leveling"));
        assert_eq!(b.steps.len(), 2);
        let (a, c) = (&b.steps[0], &b.steps[1]);
        assert_eq!(a.title, "Act 1");
        assert_eq!(a.level, Some(1));
        assert_eq!(c.title, "Act 3 (lvl 24-35)");
        assert_eq!(c.level, Some(24));
        // The item's skill is left out.
        assert_eq!(a.skills.len(), 1);
        assert_eq!(a.skills[0].gems[1].name, "Pierce I");
        assert!(a.skills[0].gems[1].support);
        assert!(!a.skills[0].gems[0].support);
        assert_eq!(c.skills[0].gems[0].quality, 5);
        assert!(c.skills[0].gems[1].support);
        assert!(!c.skills[1].enabled);
        assert_eq!(c.skills[1].gems[0].name, "Herald Of Thunder");
        assert_eq!(a.tree.as_ref().unwrap().nodes, [10, 11, 12]);
        assert_eq!(c.tree.as_ref().unwrap().ascendancy_id, 1);
        assert_eq!(c.tree.as_ref().unwrap().ascendancy, "Ranger1");
        assert_eq!(a.tree.as_ref().unwrap().ascendancy, "");
        // Passives taken with a weapon set's points, each with its set; the others take the tree's.
        let t = c.tree.as_ref().unwrap();
        assert_eq!(t.weapon_sets.iter().map(|(&n, &s)| (n, s)).collect::<Vec<_>>(), [(13, 1), (14, 2), (15, 2)]);
        assert_eq!((t.set_of(12), t.set_of(13), t.set_of(15)), (0, 1, 2));
        assert!(a.tree.as_ref().unwrap().weapon_sets.is_empty());
        // The one item set goes to both steps.
        assert_eq!(a.items.len(), 2);
        assert_eq!(c.items, a.items);
        // Their sets, for Open in Build: the tree's place, the sets' ids.
        assert_eq!(c.pob_sets, Some(PobSets { spec: Some(2), skill_set: Some(2), item_set: Some(1) }));
    }

    #[test]
    fn items_from_their_text() {
        let b = read(BUILD, data()).unwrap();
        let body = &b.steps[0].items[0];
        assert_eq!(body.slot, "Body Armour");
        assert_eq!(body.rarity, Rarity::Rare);
        assert_eq!(body.name, "Dread Shroud");
        assert_eq!(body.base, "Quilted Vest");
        assert_eq!(body.implicits, ["+10% to Cold Resistance"]);
        assert_eq!(body.mods, ["+64 to maximum Life", "+22% to Lightning Resistance"]);
        let boots = &b.steps[0].items[1];
        assert_eq!(boots.rarity, Rarity::Unique);
        assert_eq!(boots.mods, ["30% increased Movement Speed"]);
        let magic = parse_item("Ring 1", "Rarity: MAGIC\nShining Iron Ring of the Fox\n+12 to Dexterity");
        assert_eq!(magic.name, "Shining Iron Ring of the Fox");
        assert_eq!(magic.base, "");
        assert_eq!(magic.mods, ["+12 to Dexterity"]);
        assert_eq!(roll("Adds (3-5) to (20-24.5) Lightning Damage", 0.), "Adds 3 to 20 Lightning Damage");
    }

    #[test]
    fn not_a_build() {
        assert_eq!(read("<html></html>", data()), Err(ReadError::NotABuild));
        assert_eq!(read("not xml <", data()), Err(ReadError::Xml));
    }

    #[test]
    fn gem_names_from_ids() {
        assert_eq!(humanize_gem_id("Metadata/Items/Gems/SupportGemChainTwo"), "Chain Two");
        assert_eq!(humanize_gem_id("Metadata/Items/Gem/SkillGemLightningRod"), "Lightning Rod");
    }
}
