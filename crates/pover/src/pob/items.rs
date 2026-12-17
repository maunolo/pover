//! Item changes tried in the Build page: an item copied in game put in a slot, and items changed by hand with the
//! Crafting page's editor. Each change is an item's new state in its slot, on top of the changes before; the whole
//! list is sent every time, so undoing is sending it without its last change. They reach PoB's file only when the
//! player saves the build ([`super::changes`]).

use gpui::Context;
use pover_core::pob::{ItemEdit, Request, Summary};

use crate::state::Pover;

/// An item change in, and how the changes bar names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub edit: ItemEdit,
    pub label: String,
}

#[derive(Default)]
pub struct Items {
    /// The item changes in, in order.
    pub edits: Vec<Edit>,
}

impl Pover {
    /// Keeps an item change: the build is calculated with it.
    pub fn pob_item_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let mut edits = self.pob.items.edits.clone();
        edits.push(edit);
        self.pob.changes.push(super::changes::Change::Item);
        self.pob_item_send(edits, cx);
    }

    /// The build calculated with these item changes. When PoB can't make one, the changes before stay.
    pub(crate) fn pob_item_send(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let Some(client) = self.pob.client.clone() else { return };
        if self.pob.summary.is_none() || self.pob.busy {
            self.pob_fix_changes();
            return;
        }
        let before = std::mem::replace(&mut self.pob.items.edits, edits.clone());
        self.pob.generation += 1;
        let generation = self.pob.generation;
        self.pob.busy = true;
        // The item compared was calculated against the old items: compare it again.
        let item = self.pob.compare.is_some().then(|| self.pob.compare_item.clone()).flatten();
        let list = |e: &[Edit]| e.iter().map(|x| x.edit.clone()).collect::<Vec<_>>();
        let (now, then) = (list(&edits), list(&before));
        cx.spawn(async move |this, cx| {
            let (answer, failed) = match client.get::<Summary>(Request::Items { edits: now }).await {
                Ok(summary) => (Ok(summary), None),
                // PoB is back to the build's own items: the changes before go in again.
                Err(e) => (client.get::<Summary>(Request::Items { edits: then }).await, Some(e)),
            };
            let _ = this.update(cx, |s, cx| {
                if failed.is_some() && generation == s.pob.generation {
                    s.pob.items.edits = before;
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

    /// Puts the item compared (copied in game) in `slot`, in place of what is there. Items copied on a Portuguese
    /// client go in English.
    pub fn pob_put_on(&mut self, slot: String, label: String, cx: &mut Context<Self>) {
        let Some(text) = self.pob.compare_item.clone() else { return };
        let english = if pover_core::item_lang::is_pt_item(&text) {
            match self.translate_pt(&text, cx) {
                Some(en) => en,
                None => return,
            }
        } else {
            text
        };
        let edit = ItemEdit { slot, raw: Some(english), ..Default::default() };
        self.pob_item_edit(Edit { edit, label }, cx);
    }

    /// Another build, or another item set: the item changes are gone.
    pub(crate) fn pob_items_reset(&mut self) {
        self.pob.items = Items::default();
        self.pob_fix_changes();
    }
}

#[cfg(test)]
mod tests {
    use pover_core::build_item::BuildItem;
    use pover_core::craft::{PREFIX, Rarity, SUFFIX};
    use pover_core::pob::{self, ExplicitLine, ItemEdit, Request, SavedBuild, Summary, WornItem};

    use super::super::Pob;

    fn worn<'a>(summary: &'a Summary, slot: &str) -> &'a WornItem {
        summary.worn.iter().find(|w| w.slot == slot).expect("the slot's item")
    }

    /// Item changes on a build, with the PoB installed (prints slots, bases and numbers only):
    /// `POVER_WORKER_EXE=target/debug/pover.exe POVER_TEST_BUILD=<build.xml> cargo test -p pover item_commands --
    /// --ignored --nocapture`
    #[test]
    #[ignore]
    fn item_commands() {
        let install = pob::find_install(None).expect("Path of Building installed");
        let client = Pob::new(install.dir.clone(), crate::win32::shell::documents());
        let xml = std::fs::read_to_string(std::env::var("POVER_TEST_BUILD").expect("POVER_TEST_BUILD")).unwrap();
        futures::executor::block_on(async {
            let own: Summary =
                client.get(Request::Load { xml: xml.clone(), name: "test".into(), boss: None }).await.unwrap();
            println!("boss DPS {:?}, life {:?}", own.boss.dps(), own.boss.get("Life"));
            for w in &own.worn {
                let explicit = w.lines.iter().filter(|l| l.explicit).count();
                println!(
                    "  {} {:?} {:?} ilvl {:?} q {:?} sockets {:?} {:?}, {} explicit of {}",
                    w.slot,
                    w.rarity,
                    w.base,
                    w.item_level,
                    w.quality,
                    w.sockets,
                    w.runes,
                    explicit,
                    w.lines.len()
                );
            }
            let target = own
                .worn
                .iter()
                .find(|w| {
                    w.active
                        && w.rarity.as_deref() == Some("RARE")
                        && w.lines.iter().filter(|l| l.explicit).count() >= 2
                        && !w.slot.contains("Jewel")
                        && !w.slot.contains("Weapon")
                })
                .expect("a rare with explicit lines");
            let slot = target.slot.clone();
            let lines: Vec<ExplicitLine> = target
                .lines
                .iter()
                .filter(|l| l.explicit)
                .skip(1)
                .map(|l| ExplicitLine { text: l.text.clone(), fractured: l.kind == "fractured", ..Default::default() })
                .chain([ExplicitLine { text: "+100 to maximum Life".into(), ..Default::default() }])
                .collect();
            let edit = ItemEdit {
                slot: slot.clone(),
                explicits: Some(lines.clone()),
                quality: Some(20),
                sockets: Some(2),
                runes: Some(vec!["Iron Rune".into(), String::new()]),
                ..Default::default()
            };
            let edited: Summary = client.get(Request::Items { edits: vec![edit.clone()] }).await.unwrap();
            let original = edited.original.clone().expect("the build's own numbers");
            println!("edited {slot}: life {:?} (own {:?})", edited.boss.get("Life"), original.boss.get("Life"));
            assert_eq!(original.boss.dps(), own.boss.dps());
            let w = worn(&edited, &slot);
            println!("  now q {:?} sockets {:?} {:?}", w.quality, w.sockets, w.runes);
            for l in &w.lines {
                println!(
                    "    {} [{}{}]",
                    l.text,
                    l.kind,
                    l.affix.as_deref().map(|a| format!(" {a}")).unwrap_or_default()
                );
            }
            assert_eq!((w.quality, w.sockets), (Some(20), Some(2)));
            assert_eq!(w.runes, vec!["Iron Rune".to_string(), String::new()]);
            assert!(w.lines.iter().any(|l| l.explicit && l.text == "+100 to maximum Life"));
            assert_eq!(w.lines.iter().filter(|l| l.explicit).count(), lines.len());

            // Saved over the build's own items: loaded again, the item is as changed.
            let saved: SavedBuild = client.get(Request::SaveBuild).await.unwrap();
            assert!(saved.items.is_some() && saved.spec.is_none() && saved.skill_set.is_none());
            let written = crate::pob::changes::overwrite(&xml, &saved).unwrap();
            println!("written: {} characters (was {})", written.len(), xml.len());
            let again: Summary =
                client.get(Request::Load { xml: written, name: "test".into(), boss: None }).await.unwrap();
            let w = worn(&again, &slot);
            assert_eq!((w.quality, w.sockets), (Some(20), Some(2)));
            assert!(again.original.is_none());
            assert_eq!(again.boss.get("Life"), edited.boss.get("Life"));

            // Back to the build's own: reset.
            let _: Summary =
                client.get(Request::Load { xml: xml.clone(), name: "test".into(), boss: None }).await.unwrap();
            let _: Summary = client.get(Request::Items { edits: vec![edit] }).await.unwrap();
            let reset: Summary = client.get(Request::Items { edits: Vec::new() }).await.unwrap();
            assert_eq!(reset.boss.dps(), own.boss.dps());
            assert!(reset.original.is_none());
            assert_eq!(worn(&reset, &slot).quality, target.quality);

            // Read for the hand editor, made magic (a prefix and a suffix kept): PoB reads it back alike.
            let item = BuildItem::read(worn(&reset, &slot)).expect("an item Pover reads");
            println!("read: {} modifiers, {} lines kept as they are", item.craft.mods.len(), item.others.len());
            let mut magic = item.craft.clone();
            loop {
                let over = [PREFIX, SUFFIX].into_iter().find(|&g| magic.count(g) > 1);
                let Some(g) = over else { break };
                let at = magic.mods.iter().rposition(|m| m.affix == g).unwrap();
                magic = magic.without_mod(at).unwrap();
            }
            let magic = magic.with_rarity(Rarity::Magic).unwrap();
            let edit = item.edit(&magic);
            assert_eq!(edit.rarity.as_deref(), Some("MAGIC"));
            let made: Summary = client.get(Request::Items { edits: vec![edit] }).await.unwrap();
            let w = worn(&made, &slot);
            println!("magic: {:?} {:?} {:?}", w.rarity, w.name.as_ref().map(|n| n == w.base.as_ref().unwrap()), w.base);
            assert_eq!(w.rarity.as_deref(), Some("MAGIC"));
            let again = BuildItem::read(w).unwrap();
            assert_eq!(again.craft.mods.len(), magic.mods.len());
            assert_eq!(again.others.len(), item.others.len());
            let _: Summary = client.get(Request::Items { edits: Vec::new() }).await.unwrap();

            // An item copied in game, put on.
            let ring = "Item Class: Rings\nRarity: Rare\nGale Coil\nGold Ring\n--------\nItem Level: 80\n--------\n12% increased Rarity of Items found (implicit)\n--------\n+90 to maximum Life\n+40% to Fire Resistance\n";
            let put = ItemEdit { slot: "Ring 1".into(), raw: Some(ring.into()), ..Default::default() };
            let on: Summary = client.get(Request::Items { edits: vec![put] }).await.unwrap();
            let w = worn(&on, "Ring 1");
            println!("put on: {:?} {:?}, life {:?}", w.rarity, w.base, on.boss.get("Life"));
            assert_eq!(w.base.as_deref(), Some("Gold Ring"));
            let bad = client
                .get::<Summary>(Request::Items {
                    edits: vec![ItemEdit {
                        slot: "Ring 1".into(),
                        raw: Some("not an item".into()),
                        ..Default::default()
                    }],
                })
                .await;
            println!("bad change: {:?}", bad.err());
        });
    }

    /// An item made on the Crafting page, compared and put on, with the PoB installed (prints slots, bases, numbers
    /// and the crafted item's lines only): `POVER_WORKER_EXE=target/debug/pover.exe POVER_TEST_BUILD=<build.xml>
    /// cargo test -p pover crafted_item_in_the_build -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn crafted_item_in_the_build() {
        use pover_core::craft::{self, Action, CraftItem, Grade, Rng};
        let kinds = &craft::data().kinds;
        let k = kinds.iter().position(|k| k.id == "boots_str").expect("strength boots");
        let base = kinds[k].bases.last().expect("a base").clone();
        let none = std::collections::BTreeSet::new();
        let mut rng = Rng::new(7);
        let mut it = CraftItem::new(k, &base, 82);
        let steps = [
            Action::Transmutation(Grade::Normal),
            Action::Augmentation(Grade::Normal),
            Action::Regal(Grade::Normal),
            Action::Exalted(Grade::Normal),
            Action::Exalted(Grade::Normal),
            Action::Fracturing,
            Action::Artificer,
            Action::Artificer,
            Action::Rune("Iron Rune".into()),
        ];
        for a in steps {
            if let Ok(o) = it.apply(&a, &none, &mut rng) {
                it = o.item;
            }
        }
        it = it.with_quality(20).unwrap();
        assert!(it.mods.iter().any(|m| m.fractured) && it.sockets.len() == 2);
        let text = pover_core::build_item::pob_text(&it);
        println!(
            "{text}
"
        );

        let install = pob::find_install(None).expect("Path of Building installed");
        let client = Pob::new(install.dir.clone(), crate::win32::shell::documents());
        let xml = std::fs::read_to_string(std::env::var("POVER_TEST_BUILD").expect("POVER_TEST_BUILD")).unwrap();
        futures::executor::block_on(async {
            let _: Summary = client.get(Request::Load { xml, name: "test".into(), boss: None }).await.unwrap();
            let compare: pob::Compare = client.get(Request::Compare { item: text.clone(), slot: None }).await.unwrap();
            println!("compared: {:?} {:?} {:?}", compare.name, compare.base, compare.rarity);
            for s in &compare.slots {
                println!("  {} ({} changes)", s.slot, s.boss_changes.len());
            }
            assert_eq!(compare.name.as_deref(), Some(pover_core::build_item::CRAFTED_NAME));
            assert_eq!(compare.base.as_deref(), Some(base.as_str()));
            assert!(compare.slots.iter().any(|s| s.slot == "Boots"));

            let edit = ItemEdit { slot: "Boots".into(), raw: Some(text), ..Default::default() };
            let put: Summary = client.get(Request::Items { edits: vec![edit] }).await.unwrap();
            let w = worn(&put, "Boots");
            for l in &w.lines {
                println!("    {} [{}]", l.text, l.kind);
            }
            assert_eq!((w.quality, w.sockets, w.item_level), (Some(20), Some(2), Some(82)));
            assert_eq!(w.runes, vec!["Iron Rune".to_string(), String::new()]);
            assert!(w.lines.iter().any(|l| l.kind == "rune"), "the Iron Rune's line");
            assert!(w.lines.iter().any(|l| l.kind == "fractured"));
            let lines: usize = it.mods.iter().map(|m| it.lines_of(m).len()).sum();
            assert_eq!(w.lines.iter().filter(|l| l.explicit).count(), lines);
            // The Build page reads it back as the same modifiers.
            let back = BuildItem::read(w).expect("the boots' pool");
            assert_eq!(back.craft.mods.len(), it.mods.len());
            assert!(back.others.is_empty());

            // A ring: its base's implicit with a roll range, an essence's crafted modifier, corrupted.
            let k = kinds.iter().position(|k| k.id == "rings").expect("rings");
            let base = kinds[k]
                .bases
                .iter()
                .find(|b| kinds[k].implicits_of(b).iter().any(|l| l.contains('(')))
                .expect("a ring with a ranged implicit")
                .clone();
            let essence = kinds[k].essence_names(craft::Rarity::Rare, craft::Crafted::Essence)[0].to_string();
            let steps = [
                Action::Transmutation(Grade::Normal),
                Action::Regal(Grade::Normal),
                Action::Essence(essence),
                Action::Vaal,
            ];
            // The first seed whose Vaal Orb adds an enchantment.
            let ring = (1..200)
                .find_map(|seed| {
                    let mut rng = Rng::new(seed);
                    let mut ring = CraftItem::new(k, &base, 82);
                    for a in &steps {
                        ring = ring.apply(a, &none, &mut rng).ok()?.item;
                    }
                    (!ring.enchants.is_empty()).then_some(ring)
                })
                .expect("a ring with an essence and an enchantment");
            let text = pover_core::build_item::pob_text(&ring);
            println!(
                "
{text}
"
            );
            let edit = ItemEdit { slot: "Ring 1".into(), raw: Some(text), ..Default::default() };
            let put: Summary = client.get(Request::Items { edits: vec![edit] }).await.unwrap();
            let w = worn(&put, "Ring 1");
            for l in &w.lines {
                println!("    {} [{}]", l.text, l.kind);
            }
            assert_eq!(w.base.as_deref(), Some(base.as_str()));
            assert_eq!(w.corrupted, ring.corrupted);
            assert!(w.lines.iter().any(|l| l.kind == "implicit" && !l.text.contains('(')), "rolled by PoB");
            assert!(w.lines.iter().any(|l| l.kind == "crafted"), "the essence's modifier");
            assert!(w.lines.iter().any(|l| l.kind == "enchant"), "the corruption's enchantment");
        });
    }
}
