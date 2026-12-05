//! Named waystone profiles: risk profiles (skulls per modifier, hidden modifiers) and farm profiles (stars per
//! modifier, property minimums). One of each is active; its data sits in the top-level fields of
//! [`MapInfoConfig`] and the others wait in the profile maps. Profiles travel as JSON text (export / import),
//! in the same format as Guia do Exilado.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::config::{FarmProfile, MapInfoConfig, RiskProfile};
use crate::map::{MAP_PROPS, rank};
use crate::tr;

pub const DEFAULT_RISK: &str = "Default";
pub const DEFAULT_FARM: &str = "Currency";
/// Profile names are cut to this many characters.
pub const NAME_MAX: usize = 40;
/// Property minimums go up to this value.
pub const MIN_MAX: u32 = 199;

/// What a profile list needs to know about where its data lives.
pub trait ProfileKind {
    type Data: Clone + Default;
    fn active(cfg: &MapInfoConfig) -> &str;
    fn stored(cfg: &MapInfoConfig) -> &BTreeMap<String, Self::Data>;
    fn parts(cfg: &mut MapInfoConfig) -> (&mut String, &mut BTreeMap<String, Self::Data>);
    /// Moves the active data out.
    fn take(cfg: &mut MapInfoConfig) -> Self::Data;
    fn put(cfg: &mut MapInfoConfig, data: Self::Data);
}

pub struct Risk;
pub struct Farm;

impl ProfileKind for Risk {
    type Data = RiskProfile;
    fn active(cfg: &MapInfoConfig) -> &str {
        &cfg.profile
    }
    fn stored(cfg: &MapInfoConfig) -> &BTreeMap<String, RiskProfile> {
        &cfg.profiles
    }
    fn parts(cfg: &mut MapInfoConfig) -> (&mut String, &mut BTreeMap<String, RiskProfile>) {
        (&mut cfg.profile, &mut cfg.profiles)
    }
    fn take(cfg: &mut MapInfoConfig) -> RiskProfile {
        RiskProfile { ranks: std::mem::take(&mut cfg.ranks), hidden: std::mem::take(&mut cfg.hidden) }
    }
    fn put(cfg: &mut MapInfoConfig, data: RiskProfile) {
        cfg.ranks = data.ranks;
        cfg.hidden = data.hidden;
    }
}

impl ProfileKind for Farm {
    type Data = FarmProfile;
    fn active(cfg: &MapInfoConfig) -> &str {
        &cfg.farm_profile
    }
    fn stored(cfg: &MapInfoConfig) -> &BTreeMap<String, FarmProfile> {
        &cfg.farm_profiles
    }
    fn parts(cfg: &mut MapInfoConfig) -> (&mut String, &mut BTreeMap<String, FarmProfile>) {
        (&mut cfg.farm_profile, &mut cfg.farm_profiles)
    }
    fn take(cfg: &mut MapInfoConfig) -> FarmProfile {
        FarmProfile { interest: std::mem::take(&mut cfg.interest), mins: std::mem::take(&mut cfg.mins) }
    }
    fn put(cfg: &mut MapInfoConfig, data: FarmProfile) {
        cfg.interest = data.interest;
        cfg.mins = data.mins;
    }
}

fn clean_name(name: &str) -> String {
    name.trim().chars().take(NAME_MAX).collect()
}

/// Every profile name, sorted (the active one included).
pub fn names<K: ProfileKind>(cfg: &MapInfoConfig) -> Vec<String> {
    let mut names: Vec<String> = K::stored(cfg).keys().cloned().collect();
    names.push(K::active(cfg).to_string());
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names
}

fn taken<K: ProfileKind>(cfg: &MapInfoConfig, name: &str) -> bool {
    K::active(cfg) == name || K::stored(cfg).contains_key(name)
}

/// Makes `name` active, keeping the current one. An unknown name starts empty.
pub fn switch<K: ProfileKind>(cfg: &mut MapInfoConfig, name: &str) -> bool {
    if K::active(cfg) == name {
        return false;
    }
    let current = K::take(cfg);
    let (active, stored) = K::parts(cfg);
    let old = std::mem::replace(active, name.to_string());
    stored.insert(old, current);
    let next = stored.remove(name).unwrap_or_default();
    K::put(cfg, next);
    true
}

/// A new profile with `data`, made active. Fails on an empty or taken name.
pub fn create<K: ProfileKind>(cfg: &mut MapInfoConfig, name: &str, data: K::Data) -> bool {
    let name = clean_name(name);
    if name.is_empty() || taken::<K>(cfg, &name) {
        return false;
    }
    let current = K::take(cfg);
    let (active, stored) = K::parts(cfg);
    let old = std::mem::replace(active, name);
    stored.insert(old, current);
    K::put(cfg, data);
    true
}

pub fn rename<K: ProfileKind>(cfg: &mut MapInfoConfig, old: &str, new: &str) -> bool {
    let new = clean_name(new);
    if new.is_empty() || new == old || taken::<K>(cfg, &new) {
        return false;
    }
    let (active, stored) = K::parts(cfg);
    if active == old {
        *active = new;
        return true;
    }
    match stored.remove(old) {
        Some(data) => {
            stored.insert(new, data);
            true
        }
        None => false,
    }
}

/// Deletes a profile; the last one stays. Deleting the active one switches to the first other name.
pub fn delete<K: ProfileKind>(cfg: &mut MapInfoConfig, name: &str) -> bool {
    let all = names::<K>(cfg);
    if all.len() < 2 || !all.iter().any(|n| n == name) {
        return false;
    }
    if K::active(cfg) == name {
        let Some(next) = all.iter().find(|n| *n != name).cloned() else { return false };
        let (active, stored) = K::parts(cfg);
        let data = stored.remove(&next).unwrap_or_default();
        *active = next;
        K::put(cfg, data);
    } else {
        K::parts(cfg).1.remove(name);
    }
    true
}

/// `base`, or `base (2)`, `base (2) (2)`... until the name is free.
fn free_name<K: ProfileKind>(cfg: &MapInfoConfig, base: &str) -> String {
    let mut name = clean_name(base);
    if name.is_empty() {
        name = "Imported".into();
    }
    while taken::<K>(cfg, &name) {
        name.push_str(" (2)");
    }
    name
}

// ------------------------------------------------------------------ modifiers of the active profiles

/// Rank for a number of skulls: 0 → neutral, 1 → 2 (caution), 2 → 3 (dangerous), 3 → 4 (avoid).
pub fn rank_of_skulls(skulls: u8) -> u8 {
    if skulls > 0 { skulls.min(3) + 1 } else { 0 }
}

/// Sets the skulls of a modifier. Zero is stored too (it overrides a default rating).
pub fn set_skulls(cfg: &mut MapInfoConfig, id: &str, skulls: u8) {
    cfg.ranks.insert(id.to_string(), rank_of_skulls(skulls));
}

pub fn set_stars(cfg: &mut MapInfoConfig, id: &str, stars: u8) {
    if stars == 0 {
        cfg.interest.remove(id);
    } else {
        cfg.interest.insert(id.to_string(), stars.min(3));
    }
}

/// Minimum of a property ("p-rarity"). A minimum on a property with no stars gives it one.
pub fn set_min(cfg: &mut MapInfoConfig, prop_id: &str, value: u32) {
    let key = prop_id.trim_start_matches("p-").to_string();
    let value = value.min(MIN_MAX);
    if value == 0 {
        cfg.mins.remove(&key);
        return;
    }
    cfg.mins.insert(key, value);
    if crate::map::interest(cfg, prop_id) == 0 {
        set_stars(cfg, prop_id, 1);
    }
}

pub fn toggle_hidden(cfg: &mut MapInfoConfig, id: &str) {
    let hidden = cfg.hidden.get(id).copied().unwrap_or(false);
    if hidden {
        cfg.hidden.remove(id);
    } else {
        cfg.hidden.insert(id.to_string(), true);
    }
}

/// No skulls, no stars, no minimum.
pub fn make_neutral(cfg: &mut MapInfoConfig, id: &str) {
    if id.starts_with("p-") {
        cfg.mins.remove(id.trim_start_matches("p-"));
    } else {
        set_skulls(cfg, id, 0);
    }
    cfg.interest.remove(id);
}

/// Back to the built-in ratings, nothing hidden (stars and minimums stay).
pub fn restore_risk_defaults(cfg: &mut MapInfoConfig) {
    cfg.ranks.clear();
    cfg.hidden.clear();
}

pub fn skulls_of(cfg: &MapInfoConfig, id: &str) -> u8 {
    crate::map::skulls(rank(cfg, id))
}

// ------------------------------------------------------------------ farm templates

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FarmTemplate {
    Currency,
    Sustain,
    Rares,
    Empty,
}

impl FarmTemplate {
    pub const ALL: [FarmTemplate; 4] = [Self::Currency, Self::Sustain, Self::Rares, Self::Empty];

    pub fn label(self) -> &'static str {
        match self {
            Self::Currency => tr!("Currency (quantity, rarity, rare monsters)"),
            Self::Sustain => tr!("Sustain (waystone chance, pack size)"),
            Self::Rares => tr!("Rares (rare monsters, extra modifiers on rares)"),
            Self::Empty => tr!("Empty"),
        }
    }

    pub fn profile(self) -> FarmProfile {
        let stars: &[(&str, u8)] = match self {
            Self::Currency => &[("p-quantity", 3), ("p-rarity", 2), ("p-monsterRarity", 2)],
            Self::Sustain => &[("p-waystones", 3), ("p-pack", 2)],
            Self::Rares => &[("p-monsterRarity", 3), ("013", 3), ("p-pack", 2)],
            Self::Empty => &[],
        };
        FarmProfile { interest: stars.iter().map(|(k, v)| (k.to_string(), *v)).collect(), mins: BTreeMap::new() }
    }
}

// ------------------------------------------------------------------ export / import

const APP: &str = "pover";

pub fn export_risk(cfg: &MapInfoConfig) -> String {
    json!({"app": APP, "kind": "map-profile", "name": cfg.profile, "ranks": cfg.ranks, "hidden": cfg.hidden})
        .to_string()
}

pub fn export_farm(cfg: &MapInfoConfig) -> String {
    json!({"app": APP, "kind": "farm-profile", "v": 2, "name": cfg.farm_profile, "interest": cfg.interest, "mins": cfg.mins})
        .to_string()
}

fn is_mod_id(k: &str) -> bool {
    k.len() == 3 && k.bytes().all(|b| b.is_ascii_digit())
}

fn int_in(v: &Value, max: u64) -> Option<u64> {
    v.as_u64().filter(|n| *n <= max)
}

/// Imports an exported risk profile (made active). Returns its name, or `None` for text that is not one.
pub fn import_risk(cfg: &mut MapInfoConfig, text: &str) -> Option<String> {
    let o: Value = serde_json::from_str(text.trim()).ok()?;
    if o.get("kind")?.as_str()? != "map-profile" {
        return None;
    }
    let ranks = o.get("ranks")?.as_object()?;
    let mut data = RiskProfile::default();
    for (k, v) in ranks {
        if is_mod_id(k)
            && let Some(n) = int_in(v, 4)
        {
            data.ranks.insert(k.clone(), n as u8);
        }
    }
    if let Some(hidden) = o.get("hidden").and_then(Value::as_object) {
        for (k, v) in hidden {
            if is_mod_id(k)
                && let Some(b) = v.as_bool()
            {
                data.hidden.insert(k.clone(), b);
            }
        }
    }
    let name = free_name::<Risk>(cfg, o.get("name").and_then(Value::as_str).unwrap_or(""));
    create::<Risk>(cfg, &name, data).then_some(name)
}

/// Imports an exported farm profile (made active). Old exports (no `"v": 2`) used a 0–2 scale.
pub fn import_farm(cfg: &mut MapInfoConfig, text: &str) -> Option<String> {
    let o: Value = serde_json::from_str(text.trim()).ok()?;
    if o.get("kind")?.as_str()? != "farm-profile" {
        return None;
    }
    let interest = o.get("interest")?.as_object()?;
    let old_scale = o.get("v").and_then(Value::as_u64) != Some(2);
    let mut data = FarmProfile::default();
    for (k, v) in interest {
        let id_ok = is_mod_id(k) || MAP_PROPS.iter().any(|(id, _)| id == k);
        if id_ok && let Some(n) = int_in(v, 3) {
            let n = if old_scale && n > 0 { (n + 1).min(3) } else { n };
            data.interest.insert(k.clone(), n as u8);
        }
    }
    if let Some(mins) = o.get("mins").and_then(Value::as_object) {
        for (k, v) in mins {
            if MAP_PROPS.iter().any(|(id, _)| id.trim_start_matches("p-") == k)
                && let Some(n) = int_in(v, MIN_MAX as u64)
            {
                data.mins.insert(k.clone(), n as u32);
            }
        }
    }
    let name = free_name::<Farm>(cfg, o.get("name").and_then(Value::as_str).unwrap_or(""));
    create::<Farm>(cfg, &name, data).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_switch_and_keep_their_data() {
        let mut cfg = MapInfoConfig::default();
        assert_eq!(names::<Risk>(&cfg), vec!["Default"]);
        set_skulls(&mut cfg, "026", 2);
        assert!(create::<Risk>(&mut cfg, "  Boss rush ", RiskProfile::default()));
        assert_eq!(cfg.profile, "Boss rush");
        assert_eq!(rank(&cfg, "026"), 0);
        assert_eq!(rank(&cfg, "048"), 4, "defaults still apply");
        assert!(!create::<Risk>(&mut cfg, "Default", RiskProfile::default()), "taken");
        assert!(switch::<Risk>(&mut cfg, "Default"));
        assert_eq!(rank(&cfg, "026"), 3);
        assert!(rename::<Risk>(&mut cfg, "Boss rush", "Bosses"));
        assert_eq!(names::<Risk>(&cfg), vec!["Bosses", "Default"]);
        assert!(delete::<Risk>(&mut cfg, "Default"));
        assert_eq!(cfg.profile, "Bosses");
        assert!(!delete::<Risk>(&mut cfg, "Bosses"), "the last profile stays");
    }

    #[test]
    fn export_and_import() {
        let mut cfg = MapInfoConfig::default();
        set_skulls(&mut cfg, "048", 0);
        toggle_hidden(&mut cfg, "013");
        let text = export_risk(&cfg);
        let name = import_risk(&mut cfg, &text).unwrap();
        assert_eq!(name, "Default (2)");
        assert_eq!(rank(&cfg, "048"), 0);
        assert!(import_risk(&mut cfg, "{\"kind\":\"farm-profile\"}").is_none());
        assert!(import_risk(&mut cfg, "not json").is_none());

        // An old Guia do Exilado export: 0–2 scale, Portuguese name.
        let old = r#"{"app":"guia-do-exilado","kind":"farm-profile","name":"Meu","interest":{"p-rarity":2,"026":1,"bad":3},"mins":{"rarity":50,"nope":5}}"#;
        assert_eq!(import_farm(&mut cfg, old).as_deref(), Some("Meu"));
        assert_eq!(cfg.interest.get("p-rarity"), Some(&3));
        assert_eq!(cfg.interest.get("026"), Some(&2));
        assert!(!cfg.interest.contains_key("bad"));
        assert_eq!(cfg.mins.get("rarity"), Some(&50));
        assert_eq!(cfg.mins.len(), 1);
        let back = export_farm(&cfg);
        assert!(back.contains("\"v\":2"));
    }

    #[test]
    fn minimums_star_their_property() {
        let mut cfg = MapInfoConfig::default();
        assert!(switch::<Farm>(&mut cfg, "Empty one"));
        assert!(cfg.interest.is_empty());
        set_min(&mut cfg, "p-pack", 40);
        assert_eq!(cfg.interest.get("p-pack"), Some(&1));
        assert_eq!(cfg.mins.get("pack"), Some(&40));
        make_neutral(&mut cfg, "p-pack");
        assert!(cfg.interest.is_empty() && cfg.mins.is_empty());
    }
}
