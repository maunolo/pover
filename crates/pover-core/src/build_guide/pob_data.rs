//! Names from Path of Building's own data, for sources that give game ids instead of names (a Maxroll planner): a
//! gem's name by its game id, a mod's lines by its mod id.

use std::collections::HashMap;
use std::path::Path;

/// PoB's mod files read for mod ids.
const MOD_FILES: [&str; 7] = [
    "ModItem.lua",
    "ModItemExclusive.lua",
    "ModFlask.lua",
    "ModCharm.lua",
    "ModJewel.lua",
    "ModCorrupted.lua",
    "ModRunes.lua",
];

#[derive(Debug, Clone, Default)]
pub struct PobLookup {
    /// By the last part of the game id ("SupportGemMartialTempo"): name, support.
    gems: HashMap<String, (String, bool)>,
    /// Mod id → its lines, with their ranges ("+(10-19) to maximum Life").
    mods: HashMap<String, Vec<String>>,
}

fn tail(id: &str) -> &str {
    id.rsplit('/').next().unwrap_or(id)
}

impl PobLookup {
    /// Reads Path of Building's data in its install folder. Files it can't read are left out.
    pub fn load(pob_dir: &Path) -> Self {
        let mut out = Self::default();
        let data = pob_dir.join("Data");
        if let Ok(text) = std::fs::read_to_string(data.join("Gems.lua")) {
            out.add_gems(&text);
        }
        for file in MOD_FILES {
            if let Ok(text) = std::fs::read_to_string(data.join(file)) {
                out.add_mods(&text);
            }
        }
        log::info!("build guide: {} gem and {} mod names from Path of Building", out.gems.len(), out.mods.len());
        out
    }

    pub fn is_empty(&self) -> bool {
        self.gems.is_empty() && self.mods.is_empty()
    }

    /// Gems.lua: each gem's `name = "…"` and `gameId = "…"`.
    pub fn add_gems(&mut self, lua: &str) {
        let mut name: Option<&str> = None;
        for line in lua.lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("name = \"") {
                name = v.strip_suffix("\",");
            } else if let Some(v) = line.strip_prefix("gameId = \"") {
                if let (Some(n), Some(id)) = (name.take(), v.strip_suffix("\",")) {
                    let support = id.contains("SupportGem");
                    self.gems.entry(tail(id).to_string()).or_insert((clean_gem_name(n), support));
                }
            } else if line.starts_with("},") || line == "}" {
                name = None;
            }
        }
    }

    /// A mod file: `["Id"] = { type = "…", affix = "…", "line", "line", statOrder = …`.
    pub fn add_mods(&mut self, lua: &str) {
        for line in lua.lines() {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix("[\"") else { continue };
            let Some((id, rest)) = rest.split_once("\"]") else { continue };
            let Some(body) = rest.trim_start().strip_prefix('=').map(str::trim_start).and_then(|r| r.strip_prefix('{'))
            else {
                continue;
            };
            let body = body.split("statOrder =").next().unwrap_or(body);
            let lines = positional_strings(body);
            if !lines.is_empty() {
                self.mods.entry(id.to_string()).or_insert(lines);
            }
        }
    }

    /// A gem's name and whether it is a support, by its game id ("Metadata/Items/Gems/SupportGemMartialTempo").
    pub fn gem(&self, id: &str) -> Option<(&str, bool)> {
        self.gems.get(tail(id)).map(|(n, s)| (n.as_str(), *s))
    }

    pub fn mod_lines(&self, id: &str) -> Option<&[String]> {
        self.mods.get(id).map(Vec::as_slice)
    }
}

/// A gem's name without the blank Path of Building leaves for what it names ("Companion: {0}" → "Companion").
fn clean_gem_name(name: &str) -> String {
    let mut out = name.to_string();
    while let Some(open) = out.find('{') {
        let Some(close) = out[open..].find('}') else { break };
        out.replace_range(open..=open + close, "");
    }
    out.trim().trim_end_matches(':').trim().to_string()
}

/// The strings of a Lua table body that are not a field's value (`type = "Prefix"`), in order.
fn positional_strings(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        // A field's value has "= " before it.
        let before = body[..i].trim_end();
        let field = before.ends_with('=');
        let mut s = String::new();
        let mut j = i + 1;
        while j < bytes.len() && bytes[j] != b'"' {
            if bytes[j] == b'\\' && j + 1 < bytes.len() {
                j += 1;
            }
            let c = body[j..].chars().next().unwrap_or('"');
            s.push(c);
            j += c.len_utf8();
        }
        if !field && !s.is_empty() {
            out.push(s);
        }
        i = j + 1;
    }
    out
}

/// A mod's lines with the values rolled (a planner gives a mod's id and its stats' values): each "(a-b)" takes the
/// first value left that fits it (as it is, or per second for a value per minute); one that fits none stays.
pub fn fill_ranges(lines: &[String], values: &[f64]) -> Vec<String> {
    let mut left: Vec<f64> = values.to_vec();
    lines
        .iter()
        .map(|line| {
            let mut out = String::new();
            let mut rest = line.as_str();
            while let Some(open) = rest.find('(') {
                let Some(close) = rest[open..].find(')').map(|c| open + c) else { break };
                let inner = &rest[open + 1..close];
                let range = inner
                    .rsplit_once('-')
                    .and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?)));
                out.push_str(&rest[..open]);
                let picked = range.and_then(|(a, b)| {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    let fits = |v: f64| v >= lo - 1e-9 && v <= hi + 1e-9;
                    left.iter()
                        .enumerate()
                        .find_map(|(k, &v)| [v, v.abs(), v / 60.].into_iter().find(|&x| fits(x)).map(|x| (k, x)))
                });
                match picked {
                    Some((k, v)) => {
                        left.remove(k);
                        if v.fract().abs() < 1e-9 {
                            out.push_str(&format!("{}", v as i64));
                        } else {
                            out.push_str(&format!("{}", (v * 100.).round() / 100.));
                        }
                    }
                    None => out.push_str(&rest[open..=close]),
                }
                rest = &rest[close + 1..];
            }
            out.push_str(rest);
            out.replace("+-", "-")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gems_and_mods_from_lua() {
        let mut l = PobLookup::default();
        l.add_gems(
            "\t[\"Metadata/Items/Gems/SkillGemRapidAttacksSupport\"] = {\n\t\tname = \"Rapid Attacks I\",\n\t\tgameId = \"Metadata/Items/Gems/SupportGemMartialTempo\",\n\t},\n\t[\"x\"] = {\n\t\tname = \"Lightning Rod\",\n\t\tgameId = \"Metadata/Items/Gem/SkillGemLightningRod\",\n\t},",
        );
        assert_eq!(l.gem("Metadata/Items/Gems/SupportGemMartialTempo"), Some(("Rapid Attacks I", true)));
        assert_eq!(l.gem("Metadata/Items/Gems/SkillGemLightningRod"), Some(("Lightning Rod", false)));
        l.add_gems(
            "	[\"y\"] = {
		name = \"Companion: {0}\",
		gameId = \"Metadata/Items/Gems/SkillGemCompanion\",
	},",
        );
        assert_eq!(l.gem("Metadata/Items/Gems/SkillGemCompanion"), Some(("Companion", false)));
        l.add_mods(
            "\t[\"LifeRegeneration2\"] = { type = \"Suffix\", affix = \"of the Lizard\", \"(2.1-3) Life Regeneration per second\", statOrder = { 1034 }, level = 5 },\n\t[\"BeltImplicit\"] = { affix = \"\", \"(20-30)% increased Life Recovery from Flasks\", \"+1 Charm Slot\", statOrder = { 1 } },",
        );
        assert_eq!(l.mod_lines("LifeRegeneration2").unwrap(), ["(2.1-3) Life Regeneration per second"]);
        assert_eq!(l.mod_lines("BeltImplicit").unwrap().len(), 2);
        assert!(l.mod_lines("Nope").is_none());
    }

    #[test]
    fn ranges_filled_with_rolls() {
        let lines = vec!["(2.1-3) Life Regeneration per second".to_string()];
        assert_eq!(fill_ranges(&lines, &[144.]), ["2.4 Life Regeneration per second"]);
        let lines = vec!["Adds (2-3) to (5-6) Lightning Damage".to_string()];
        assert_eq!(fill_ranges(&lines, &[2., 6.]), ["Adds 2 to 6 Lightning Damage"]);
        let lines = vec!["+(10-19) to maximum Life".to_string()];
        assert_eq!(fill_ranges(&lines, &[50.]), ["+(10-19) to maximum Life"]);
        let lines = vec!["(10-15)% reduced Mana Cost".to_string()];
        assert_eq!(fill_ranges(&lines, &[-12.]), ["12% reduced Mana Cost"]);
    }

    #[test]
    fn pob_install_read_when_there() {
        // Only on a machine with Path of Building (the developer's): its data has the gems a planner names.
        let Some(dir) = std::env::var_os("APPDATA").map(|a| Path::new(&a).join("Path of Building Community (PoE2)"))
        else {
            return;
        };
        if !dir.join("Data").join("Gems.lua").exists() {
            return;
        }
        let l = PobLookup::load(&dir);
        assert_eq!(l.gem("Metadata/Items/Gems/SupportGemMartialTempo").map(|g| g.0), Some("Rapid Attacks I"));
        assert!(l.mod_lines("BeltImplicitFlaskLifeRecovery1").is_some());
    }
}
