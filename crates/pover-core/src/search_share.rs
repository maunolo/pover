//! Saved searches as text to share: the collection format of Guia do Exilado, so collections go both ways.
//! `{"app":"pover","kind":"regex-collection","items":[{"name":..,"category":..,"variants":[..],"fav":..}]}`

use serde_json::{Value, json};

use crate::config::SavedSearch;

const KIND: &str = "regex-collection";
/// At most this many searches from one paste, with Guia do Exilado's limits on each.
const MAX_ITEMS: usize = 200;
const MAX_NAME: usize = 80;
const MAX_CATEGORY: usize = 40;
const MAX_VARIANTS: usize = 10;
const MAX_VARIANT: usize = 500;

/// Every search as one line of text.
pub fn export(searches: &[SavedSearch]) -> String {
    let items: Vec<Value> = searches
        .iter()
        .map(|s| {
            let mut item = json!({ "name": s.name, "category": s.category, "variants": s.variants, "fav": s.fav });
            // Pover only: the regex builder's picks, to open the search in the builder.
            if let Some(b) = s.builder.as_ref().and_then(|b| serde_json::to_value(b).ok()) {
                item["builder"] = b;
            }
            item
        })
        .collect();
    json!({ "app": "pover", "kind": KIND, "items": items }).to_string()
}

#[derive(Debug)]
pub struct Imported {
    /// New searches, in the collection's order.
    pub added: Vec<SavedSearch>,
    /// Searches already saved (the same text).
    pub skipped: usize,
}

/// The searches of an exported collection that are not saved yet.
pub fn import(text: &str, have: &[SavedSearch]) -> Result<Imported, &'static str> {
    let bad = crate::tr!("Invalid text: paste searches exported by Pover or Guia do Exilado.");
    let v: Value = serde_json::from_str(text.trim()).map_err(|_| bad)?;
    if v["kind"] != KIND {
        return Err(bad);
    }
    let items = v["items"].as_array().ok_or(bad)?;
    let clip = |s: &str, max: usize| s.trim().chars().take(max).collect::<String>();
    let found: Vec<SavedSearch> = items
        .iter()
        .take(MAX_ITEMS)
        .filter_map(|i| {
            let name = clip(i["name"].as_str()?, MAX_NAME);
            let variants: Vec<String> = i["variants"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
                .map(|t| clip(t, MAX_VARIANT))
                .filter(|t| !t.is_empty())
                .take(MAX_VARIANTS)
                .collect();
            if variants.is_empty() {
                return None;
            }
            let category = clip(i["category"].as_str().unwrap_or_default(), MAX_CATEGORY);
            Some(SavedSearch {
                name: if name.is_empty() { crate::tr!("Imported search").into() } else { name },
                category: if category.is_empty() { SavedSearch::default().category } else { category },
                variants,
                fav: i["fav"].as_bool().unwrap_or(false),
                builder: i.get("builder").and_then(|b| serde_json::from_value(b.clone()).ok()),
                ..Default::default()
            })
        })
        .collect();
    if found.is_empty() {
        return Err(crate::tr!("No search in that text."));
    }
    let mut seen: Vec<&[String]> = have.iter().map(|s| s.variants.as_slice()).collect();
    let mut added = Vec::new();
    let mut skipped = 0;
    for s in &found {
        if seen.contains(&s.variants.as_slice()) {
            skipped += 1;
        } else {
            seen.push(&s.variants);
            added.push(s.clone());
        }
    }
    Ok(Imported { added, skipped })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(name: &str, variants: &[&str], fav: bool) -> SavedSearch {
        SavedSearch {
            name: name.into(),
            category: "Builder".into(),
            variants: variants.iter().map(|v| v.to_string()).collect(),
            fav,
            ..Default::default()
        }
    }

    #[test]
    fn round_trip() {
        let mine = vec![search("Boots", &[r#""s: boo" "ment s""#], true), search("Rings", &["a", "b"], false)];
        let text = export(&mine);
        assert!(!text.contains('\n'));
        // Into an empty list: both, with their names, categories, variants and stars; new ids.
        let got = import(&text, &[]).unwrap();
        assert_eq!(got.skipped, 0);
        assert_eq!(got.added.len(), 2);
        for (a, b) in got.added.iter().zip(&mine) {
            assert_eq!((&a.name, &a.category, &a.variants, a.fav), (&b.name, &b.category, &b.variants, b.fav));
            assert_ne!(a.id, b.id);
        }
        // Again into the same list: nothing new.
        let again = import(&text, &mine).unwrap();
        assert_eq!((again.added.len(), again.skipped), (0, 2));
    }

    #[test]
    fn builder_picks_travel_along() {
        let mut built = search("Boots", &["x"], true);
        built.builder = Some(crate::config::BuilderPicks {
            types: vec!["boots".into()],
            picks: [(
                "boots".to_string(),
                vec![crate::config::BuilderMod { text: "+# to maximum Life".into(), min: Some(80) }],
            )]
            .into(),
            item_level: Some(75),
            ..Default::default()
        });
        let got = import(&export(std::slice::from_ref(&built)), &[]).unwrap();
        assert_eq!(got.added[0].builder, built.builder);
        // Garbage in the field is dropped, the search kept.
        let text = r#"{"kind":"regex-collection","items":[{"name":"A","variants":["a"],"builder":{"types":5}}]}"#;
        let got = import(text, &[]).unwrap();
        assert_eq!(got.added.len(), 1);
        assert_eq!(got.added[0].builder, None);
    }

    #[test]
    fn guia_do_exilado_collections() {
        // Their export: ids, builder choices and other fields are ignored; empty variants dropped.
        let text = r#"{"app":"guia-do-exilado","kind":"regex-collection","items":[
            {"name":"Tablets","category":"Tablet","variants":["\"tab\" \"uses rem\"",""],"fav":true,"kind":"tablet","sel":{}},
            {"name":"","variants":["x"]},
            {"name":"Empty","variants":[""]},
            {"name":"Twice","variants":["x"]},
            {"name":42,"variants":["y"]}]}"#;
        let got = import(text, &[]).unwrap();
        let names: Vec<&str> = got.added.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Tablets", "Imported search"]);
        assert_eq!(got.skipped, 1);
        assert_eq!(got.added[0].variants, [r#""tab" "uses rem""#]);
        assert_eq!(got.added[1].category, "Vendor");
        assert!(got.added[0].fav && !got.added[1].fav);
        assert!(import("not json", &[]).is_err());
        assert!(import(r#"{"kind":"map-profile","items":[]}"#, &[]).is_err());
        assert!(import(r#"{"kind":"regex-collection","items":[]}"#, &[]).is_err());
    }
}
