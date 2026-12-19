//! Regex library: the searches you keep (made in a builder, typed by hand, imported or ready-made), one line each
//! with its icon. The star puts a search in the quick menu (F6); Edit opens the builder it was made in, or the
//! text of one typed by hand. The ready-made searches are below, to copy or star into the library.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, rgb, rgba,
};
use pover_core::config::SavedSearch;
use pover_core::i18n::Lang;
use pover_core::item_search::catalog;
use pover_core::mod_regex::{ModKind, base_class};
use pover_core::regex_library::{LibraryEntry, LibraryGroup, entries, entry_of, toggle_favorite};
use pover_core::tr;

use crate::theme;
use crate::ui::icons::icon;
use crate::ui::main_window::{LibFilter, MainWindow, RegexView, flip};
use crate::ui::widgets::{
    button, choice, disabled_button, icon_button, link, one_line, panel, primary_button, section_title, tip, toggle,
    type_icon,
};

thread_local! {
    /// The search typed by hand that is open, as it was when opened.
    static ORIGINAL: std::cell::RefCell<Option<SavedSearch>> = const { std::cell::RefCell::new(None) };
    /// The search "+ Type a search" made, until it is saved: Cancel takes it away.
    static NEW: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The builder a saved search was made in; `Library` when it was typed by hand, imported without its picks, or
/// ready-made.
pub(crate) fn search_view(s: &SavedSearch) -> RegexView {
    match &s.builder {
        Some(b) if b.waystone.is_some() => RegexView::Waystones,
        Some(b) => b.mod_regex.as_ref().map_or(RegexView::Vendor, |sel| RegexView::of_kind(sel.kind)),
        None => RegexView::Library,
    }
}

/// The icon of what a saved search looks for: its first item type, class, tablet or relic, or waystones.
pub(crate) fn search_icon(s: &SavedSearch) -> Option<&'static str> {
    let Some(b) = &s.builder else {
        return entry_of(s).and_then(|e| e.class).and_then(icon);
    };
    if b.waystone.is_some() {
        return icon("waystones");
    }
    if let Some(sel) = &b.mod_regex {
        let first = |kind: &str| icon(sel.bases.first().map_or(kind, String::as_str));
        return match sel.kind {
            ModKind::Base => base_class(&sel.cls).and_then(|c| icon(c.name(Lang::En))),
            ModKind::Tablet => first("tablets"),
            ModKind::Relic => first("relics"),
        };
    }
    b.types.first().and_then(|t| catalog().get(t)).and_then(|t| icon(&t.name))
}

/// A search split into its terms, at the spaces outside quotes: `"s: boo" "o maximum l|res"` → two terms. A line
/// shown term by term never breaks inside one.
pub(crate) fn regex_terms(text: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
        }
        if c == ' ' && !quoted {
            if !cur.is_empty() {
                terms.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        terms.push(cur);
    }
    terms
}

/// What a saved search is, on its line: the builder's name, or "Typed".
fn kind_label(view: RegexView) -> &'static str {
    match view {
        RegexView::Library => tr!("Typed by hand"),
        v => v.label(),
    }
}

/// A saved search's tile: the icon of what it looks for, or "</>" for one typed by hand.
fn search_tile(path: Option<&'static str>) -> Div {
    let tile = div()
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(rgb(theme::panel_hi()));
    match path {
        Some(p) => tile.child(type_icon(Some(p), 16., theme::muted())),
        None => tile.font_family(theme::FONT_MONO).text_size(px(10.)).text_color(rgb(theme::faint())).child("</>"),
    }
}

impl MainWindow {
    pub(crate) fn library_view(&mut self, cx: &mut Context<Self>) -> Div {
        let search = self.search_input("library", tr!("Search the library…"), cx);
        let query = self.query("library", cx).trim().to_lowercase();
        let s = self.state.read(cx);
        let saved: Vec<SavedSearch> = s.config.regex.saved.clone();
        let q = s.config.regex.quick.clone();
        let hotkey = s.config.hotkeys.regex_menu.clone();
        let st = self.state.clone();
        let ready = entries();

        // All, the starred ones, then each kind that has searches.
        let mut filters =
            vec![(LibFilter::All, tr!("All").to_string()), (LibFilter::Favorites, tr!("★ In quick menu").into())];
        // The chips name what the rows' tags say: a copy of a ready-made search is "Ready-made", not "Typed by hand".
        let ready_made = |s: &SavedSearch| search_view(s) == RegexView::Library && entry_of(s).is_some();
        for v in RegexView::ALL.into_iter().skip(1).chain([RegexView::Library]) {
            if saved.iter().any(|s| search_view(s) == v && !ready_made(s)) {
                filters.push((LibFilter::Of(v), kind_label(v).to_string()));
            }
        }
        if saved.iter().any(ready_made) {
            filters.push((LibFilter::Ready, tr!("Ready-made").to_string()));
        }
        let filter =
            Some(self.pages.lib_filter).filter(|f| filters.iter().any(|(x, _)| x == f)).unwrap_or(LibFilter::All);
        let chips =
            div().flex().flex_wrap().gap(px(4.)).children(filters.into_iter().enumerate().map(|(n, (f, label))| {
                choice(
                    ("lib-f", n),
                    label,
                    filter == f,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.lib_filter = f;
                        cx.notify();
                    }),
                )
            }));
        let shown: Vec<&SavedSearch> = saved
            .iter()
            .filter(|s| match filter {
                LibFilter::All => true,
                LibFilter::Favorites => s.fav,
                LibFilter::Ready => ready_made(s),
                LibFilter::Of(v) => search_view(s) == v && !ready_made(s),
            })
            .filter(|s| query.is_empty() || s.name.to_lowercase().contains(&query))
            .collect();

        let pasted = !self.query("rx-import", cx).trim().is_empty();
        let import = self.pages.regex_import.then(|| {
            let input = self.search_input("rx-import", tr!("Paste searches exported by Pover or Guia do Exilado"), cx);
            panel().child(section_title(tr!("Import searches"))).child(input).child(
                div()
                    .flex()
                    .gap(px(6.))
                    // Grey and inert until something is pasted.
                    .child(if pasted {
                        primary_button(
                            "rx-imp-ok",
                            tr!("Import"),
                            cx.listener(|this, _, _, cx| this.import_searches(cx)),
                        )
                        .into_any_element()
                    } else {
                        disabled_button("rx-imp-ok", tr!("Import"), tr!("Paste searches first").into())
                            .into_any_element()
                    })
                    .child(button(
                        "rx-imp-cancel",
                        tr!("Cancel"),
                        cx.listener(|this, _, _, cx| {
                            this.pages.regex_import = false;
                            cx.notify();
                        }),
                    )),
            )
        });
        let tools = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(chips)
            .child(div().flex_1().min_w(px(160.)).child(search))
            .child(link(
                "rx-imp",
                tr!("Import"),
                cx.listener(|this, _, _, cx| {
                    this.pages.regex_import = !this.pages.regex_import;
                    this.set_query("rx-import", "", cx);
                    cx.notify();
                }),
            ))
            .child(link("rx-exp", tr!("Export"), cx.listener(|this, _, _, cx| this.export_searches(cx))))
            .child(primary_button(
                "rx-new",
                tr!("+ Type a search"),
                cx.listener(|this, _, _, cx| this.library_new(cx)),
            ));

        let mut list = panel().gap(px(0.)).p(px(4.));
        if shown.is_empty() {
            list = list.child(div().p(px(10.)).text_size(px(12.)).text_color(rgb(theme::muted())).child(
                if saved.is_empty() {
                    tr!("No saved searches yet. Build one in the tabs above, or add a ready-made one below.")
                } else {
                    tr!("No saved search matches.")
                },
            ));
        }
        for s in shown {
            let open = self.pages.regex_edit.as_deref() == Some(s.id.as_str());
            list = list.child(self.library_row(s, open, cx));
        }

        let quick = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(14.))
            .gap_y(px(4.))
            .child(section_title(tr!("Quick menu")))
            .child(toggle(
                "q-fav",
                tr!("Only searches marked ★"),
                q.only_favorites,
                flip(&st, |c| &mut c.regex.quick.only_favorites),
            ))
            .child(toggle(
                "q-close",
                tr!("Close after a pick"),
                q.close_after,
                flip(&st, |c| &mut c.regex.quick.close_after),
            ))
            .child(toggle(
                "q-last",
                tr!("Start on the last pick"),
                q.remember,
                flip(&st, |c| &mut c.regex.quick.remember),
            ));

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Your saved searches. Mark the ones you want in the quick menu with ★: press {} in game with a stash or vendor open and pick one with 1–9. Edit opens the builder a search was made in.",
                if hotkey.is_empty() { tr!("the regex menu hotkey").to_string() } else { hotkey }
            )))
            .child(panel().child(quick))
            .child(tools)
            .children(import)
            .child(list)
            .child(self.library_ready(&ready, &saved, cx))
    }

    /// One saved search: star, icon, name and kind, then Copy, Edit and Delete. A search typed by hand opens its
    /// name and text below it.
    fn library_row(&mut self, s: &SavedSearch, open: bool, cx: &mut Context<Self>) -> Div {
        let id = s.id.clone();
        let view = search_view(s);
        let (fav_id, edit_id, del_id) = (id.clone(), id.clone(), id.clone());
        let first = s.variants.first().cloned().unwrap_or_default();
        let del_key = format!("rx-del:{id}");
        let asking = self.armed(&del_key);
        let star = div()
            .id(ElementId::Name(format!("rx-fav:{id}").into()))
            .w(px(18.))
            .flex_none()
            .text_size(px(15.))
            .cursor_pointer()
            .text_color(rgb(if s.fav { theme::gold() } else { theme::faint() }))
            .hover(|d| d.text_color(rgb(theme::gold())))
            .child(if s.fav { "★" } else { "☆" })
            .tooltip(tip(vec![
                if s.fav {
                    tr!("In the quick menu: click to take it out")
                } else {
                    tr!("Click to add it to the quick menu")
                }
                .into(),
            ]))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.update(cx, |s, cx| {
                    if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == fav_id) {
                        x.fav = !x.fav;
                    }
                    s.config_changed(cx);
                })
            }));
        let variants = s.variants.iter().filter(|v| !v.trim().is_empty()).count();
        let too_long = s.variants.iter().any(|v| v.chars().count() > 250);
        let length = s.variants.iter().map(|v| v.chars().count()).max().unwrap_or(0);
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(6.))
            .py(px(3.))
            .rounded(px(4.))
            .when(open, |d| d.bg(rgba(theme::with_alpha(theme::accent(), 0.08))))
            .hover(|d| d.bg(rgb(theme::panel_hi())))
            .child(star)
            .child(search_tile(search_icon(s)))
            // Its name, and under it what Copy and the quick menu paste (all of it on hover).
            .child(
                div()
                    .id(ElementId::Name(format!("rx-text:{id}").into()))
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        one_line(div())
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(if first.is_empty() { theme::faint() } else { theme::text() }))
                            .child(if s.name.trim().is_empty() {
                                tr!("(no name)").to_string()
                            } else {
                                s.name.clone()
                            }),
                    )
                    // Up to two lines (a long search was cut after a few words with no way to see the rest), the
                    // whole of it, every variant, on hover. Each quoted term is kept whole on its line (cut with
                    // "…" when it alone is too long): the text wrapping at a space or a "|" inside a term made one
                    // term read as two.
                    .child(
                        div()
                            .max_h(px(30.))
                            .overflow_hidden()
                            .flex()
                            .flex_wrap()
                            .gap_x(px(5.))
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(theme::faint()))
                            .children(if first.is_empty() {
                                vec![div().child(tr!("(empty)").to_string())]
                            } else {
                                regex_terms(&first)
                                    .into_iter()
                                    .map(|t| one_line(div()).max_w_full().child(t))
                                    .collect()
                            }),
                    )
                    .when(!first.is_empty(), |d| {
                        d.tooltip(tip(s
                            .variants
                            .iter()
                            .filter(|v| !v.trim().is_empty())
                            .map(|v| SharedString::from(v.clone()))
                            .collect()))
                    }),
            )
            .when(variants > 1, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("{} variants", variants)))
            })
            .when(too_long, |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(theme::danger())).child(tr!("Too long")))
            })
            .child(
                div()
                    .w(px(76.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    // A copy of a ready-made search (with its icon) says so, not "Typed".
                    .child(if view == RegexView::Library && entry_of(s).is_some() {
                        tr!("Ready-made")
                    } else {
                        kind_label(view)
                    })
                    // How much of the game's 250 it takes (the longest variant).
                    .when(length > 0, |d| {
                        d.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(if length > 250 {
                                    theme::danger()
                                } else if length >= 240 {
                                    theme::warn()
                                } else {
                                    theme::faint()
                                }))
                                .child(format!("{length}/250")),
                        )
                    })
                    // Amber says it in words too, as the builder's counter does.
                    .when(length == 250, |d| {
                        d.child(div().text_size(px(10.)).text_color(rgb(theme::warn())).child(tr!("at the limit")))
                    }),
            )
            .child(button(
                ElementId::Name(format!("rx-copy:{id}").into()),
                tr!("Copy"),
                cx.listener(move |this, _, _, cx| {
                    if first.is_empty() {
                        this.toast(tr!("This search is empty."), theme::warn(), cx);
                    } else {
                        this.copy_search(first.clone(), cx);
                    }
                }),
            ))
            // While it is open, its own Save / Save as new / Cancel are below; Edit keeps its place (hidden), so Copy
            // and ✕ stay in their columns.
            .child(div().when(open, |d| d.invisible()).child(button(
                ElementId::Name(format!("rx-edit:{id}").into()),
                tr!("Edit"),
                cx.listener(move |this, _, _, cx| {
                    if !open {
                        this.builder_open(&edit_id, cx)
                    }
                }),
            )))
            .child(if asking {
                div().text_color(rgb(theme::danger())).child(link(
                    ElementId::Name(format!("rx-del:{id}").into()),
                    tr!("Delete? Click again"),
                    cx.listener(move |this, _, _, cx| this.library_delete(&del_id, cx)),
                ))
            } else {
                div().child(icon_button(
                    ElementId::Name(format!("rx-del:{id}").into()),
                    "✕",
                    cx.listener(move |this, _, _, cx| this.library_delete(&del_id, cx)),
                ))
            });
        if !open {
            return row;
        }
        div().flex().flex_col().child(row).child(self.library_editor(s, cx))
    }

    /// The name and text of a search typed by hand: one line per variant (the quick menu pastes the first).
    fn library_editor(&mut self, search: &SavedSearch, cx: &mut Context<Self>) -> Div {
        let id = search.id.clone();
        // The example follows the game client: the search matches the item text as the game writes it.
        let example = if pover_core::i18n::game_lang() == Lang::Pt {
            "\"velocidade de movimento\""
        } else {
            "\"movement speed\""
        };
        let hint = tr!("Regex, e.g. {}", example);
        let name = {
            let id = id.clone();
            self.input(
                format!("rx:{id}:name"),
                tr!("Name"),
                &search.name,
                Box::new(move |s, t| {
                    if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == id) {
                        x.name = t.to_string();
                    }
                }),
                cx,
            )
        };
        let mut lines = div().flex().flex_col().gap(px(4.));
        for vi in 0..search.variants.len().max(1) {
            let text = search.variants.get(vi).cloned().unwrap_or_default();
            let input = {
                let id = id.clone();
                self.input(
                    format!("rx:{id}:v{vi}"),
                    &hint,
                    &text,
                    Box::new(move |s, t| {
                        if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == id) {
                            while x.variants.len() <= vi {
                                x.variants.push(String::new());
                            }
                            x.variants[vi] = t.to_string();
                        }
                    }),
                    cx,
                )
            };
            let ok = text.chars().count() <= 250;
            lines = lines.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .w(px(16.))
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(theme::faint()))
                            .child(format!("{}", vi + 1)),
                    )
                    .child(div().flex_1().font_family(theme::FONT_MONO).child(input))
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(if ok { theme::faint() } else { theme::danger() }))
                            .child(format!("{}/250", text.chars().count())),
                    ),
            );
        }
        let len = search.variants.len();
        let st = self.state.clone();
        // The search as it was when opened: Cancel puts it back, Save as new keeps it beside the copy.
        let before = ORIGINAL.with(|o| {
            let mut o = o.borrow_mut();
            if o.as_ref().is_none_or(|b| b.id != search.id) {
                *o = Some(search.clone());
            }
            o.clone()
        });
        let changed = before.as_ref().is_some_and(|b| b.name != search.name || b.variants != search.variants);
        // A new search is saved; one from the library is updated, in the builders' words.
        let is_new = NEW.with(|n| n.borrow().as_deref() == Some(search.id.as_str()));
        let actions = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().w(px(16.)))
            .child(primary_button(
                ElementId::Name(format!("rx-save:{id}").into()),
                if is_new { tr!("Save") } else { tr!("Update") },
                cx.listener(|this, _, _, cx| this.library_close(cx)),
            ))
            .when(changed, |d| {
                d.child(button(
                    ElementId::Name(format!("rx-save-new:{id}").into()),
                    tr!("Save as new"),
                    cx.listener(|this, _, _, cx| this.library_save_new(cx)),
                ))
            })
            .child(button(
                ElementId::Name(format!("rx-cancel:{id}").into()),
                tr!("Cancel"),
                cx.listener(|this, _, _, cx| this.library_cancel(cx)),
            ))
            .child(div().flex_1())
            .child(
                div()
                    .id(ElementId::Name(format!("rx-add-v-tip:{id}").into()))
                    .child(link(ElementId::Name(format!("rx-add-v:{id}").into()), tr!("+ Variant"), {
                        let id = id.clone();
                        move |_, _, cx| {
                            st.update(cx, |s, cx| {
                                if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == id) {
                                    x.variants.resize(len.max(1) + 1, String::new());
                                }
                                s.config_changed(cx);
                            })
                        }
                    }))
                    .tooltip(tip(vec![
                        tr!("+ Variant").into(),
                        tr!("Another line for the same search, e.g. one per item type. Copy and the quick menu paste the first; hover the search to see them all.").into(),
                    ])),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .ml(px(58.))
            .mr(px(6.))
            .mt(px(2.))
            .mb(px(8.))
            .child(div().flex().items_center().gap(px(6.)).child(div().w(px(16.))).child(
                div().text_size(px(11.)).text_color(rgb(theme::accent())).child(if is_new {
                    tr!("A new search: Save keeps it, Cancel removes it.").to_string()
                } else {
                    tr!(
                        "Editing \"{}\" from the library. Update keeps the changes, Cancel puts it back as it was.",
                        before.as_ref().map_or(search.name.as_str(), |b| b.name.as_str())
                    )
                }),
            ))
            .child(div().flex().items_center().gap(px(6.)).child(div().w(px(16.))).child(div().flex_1().child(name)))
            .child(lines)
            .child(actions)
    }

    /// Closes the search typed by hand, keeping its changes.
    fn library_close(&mut self, cx: &mut Context<Self>) {
        ORIGINAL.with(|o| o.borrow_mut().take());
        NEW.with(|n| n.borrow_mut().take());
        self.pages.regex_edit = None;
        self.state.update(cx, |s, cx| s.config_changed(cx));
        cx.notify();
    }

    /// Keeps the changes as a new search, and the one opened as it was.
    fn library_save_new(&mut self, cx: &mut Context<Self>) {
        let Some(before) = ORIGINAL.with(|o| o.borrow_mut().take()) else { return self.library_close(cx) };
        NEW.with(|n| n.borrow_mut().take());
        self.drop_inputs(&format!("rx:{}:", before.id));
        self.state.update(cx, |s, cx| {
            let saved = &mut s.config.regex.saved;
            if let Some(at) = saved.iter().position(|x| x.id == before.id) {
                let mut copy = saved[at].clone();
                copy.id = SavedSearch::default().id;
                saved[at] = before;
                saved.insert(at, copy);
            }
            s.config_changed(cx);
        });
        self.pages.regex_edit = None;
        cx.notify();
    }

    /// Puts the search typed by hand back as it was when opened (a new one that was never saved goes away).
    fn library_cancel(&mut self, cx: &mut Context<Self>) {
        let before = ORIGINAL.with(|o| o.borrow_mut().take());
        let id = self.pages.regex_edit.take();
        let new = NEW.with(|n| n.borrow_mut().take());
        let is_new = new.is_some() && new == id;
        self.state.update(cx, |s, cx| {
            let saved = &mut s.config.regex.saved;
            if is_new {
                saved.retain(|x| Some(&x.id) != id.as_ref());
            } else if let Some(b) = before
                && let Some(x) = saved.iter_mut().find(|x| x.id == b.id)
            {
                *x = b;
            }
            s.config_changed(cx);
        });
        // The inputs show the text put back.
        if let Some(id) = id {
            self.drop_inputs(&format!("rx:{id}:"));
        }
        cx.notify();
    }

    /// The ready-made searches, by group: + Library keeps one in the library (and the quick menu).
    fn library_ready(&mut self, ready: &[LibraryEntry], saved: &[SavedSearch], cx: &mut Context<Self>) -> Div {
        let mut p = panel().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(8.))
                .child(section_title(tr!("Ready-made searches")))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(theme::faint()))
                        .child(tr!("Click one to copy it; + adds it to your searches above, in the quick menu (★).")),
                ),
        );
        for group in [LibraryGroup::Essentials, LibraryGroup::Weapons, LibraryGroup::OffHand] {
            let items = ready.iter().filter(|e| e.group == group).map(|e| {
                // Not the library's star (that one puts a search in the quick menu): here it is in or not.
                let held = saved.iter().any(|s| s.variants.contains(&e.text));
                let (copy_text, star_entry) = (e.text.clone(), e.clone());
                // Four a row at the default size. The name and icon copy the search; the mark on the right adds it to
                // the library, or says it is there.
                let copy = div()
                    .id(ElementId::Name(format!("lib-copy:{}", e.id).into()))
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(6.))
                    .cursor_pointer()
                    .hover(|d| d.text_color(rgb(theme::accent_hi())))
                    // What it looks for: the item class, or the stat for the essentials.
                    .child(type_icon(e.class.and_then(icon), 14., theme::muted()))
                    .child(one_line(div().flex_1().min_w(px(0.))).text_size(px(12.)).child(e.name.clone()))
                    .tooltip(tip(vec![
                        e.name.clone().into(),
                        e.desc.clone().into(),
                        e.text.clone().into(),
                        tr!("Click to copy it.").into(),
                    ]))
                    .on_click(cx.listener(move |this, _, _, cx| this.copy_search(copy_text.clone(), cx)));
                div()
                    .w(px(255.))
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .pr(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(theme::border()))
                    .bg(rgb(theme::panel_hi()))
                    .hover(|d| d.border_color(rgb(theme::muted())))
                    .child(copy)
                    .child(if held {
                        div()
                            .id(ElementId::Name(format!("lib-held:{}", e.id).into()))
                            .flex_none()
                            .h(px(22.))
                            .px(px(4.))
                            .flex()
                            .items_center()
                            .text_size(px(11.))
                            .text_color(rgb(theme::muted()))
                            .child(tr!("In library"))
                            .tooltip(tip(vec![
                                tr!("Already in your searches above: mark it ★ or delete it there.").into(),
                            ]))
                    } else {
                        div()
                            .id(ElementId::Name(format!("lib-add-tip:{}", e.id).into()))
                            .child(icon_button(
                                ElementId::Name(format!("lib-star:{}", e.id).into()),
                                "+",
                                cx.listener(move |this, _, _, cx| {
                                    let added = this.state.update(cx, |s, cx| {
                                        let added = toggle_favorite(&mut s.config.regex.saved, &star_entry);
                                        s.config_changed(cx);
                                        added
                                    });
                                    if added {
                                        this.toast(tr!("Added to the library and the quick menu."), theme::good(), cx);
                                    }
                                }),
                            ))
                            .tooltip(tip(vec![tr!("Add it to your searches above, in the quick menu (★).").into()]))
                    })
            });
            p = p
                .child(div().pt(px(4.)).text_size(px(11.)).text_color(rgb(theme::faint())).child(group.label()))
                .child(div().flex().flex_wrap().gap(px(4.)).children(items));
        }
        p
    }

    /// A new search to type by hand, open for editing at the top of the library.
    fn library_new(&mut self, cx: &mut Context<Self>) {
        let search = SavedSearch {
            name: tr!("New search").into(),
            category: "Vendor".into(),
            variants: vec![String::new()],
            fav: true,
            ..Default::default()
        };
        let id = search.id.clone();
        NEW.with(|n| *n.borrow_mut() = Some(id.clone()));
        self.state.update(cx, |s, cx| {
            s.config.regex.saved.insert(0, search);
            s.config_changed(cx);
        });
        self.pages.regex_edit = Some(id);
        self.pages.lib_filter = LibFilter::All;
        self.set_query("library", "", cx);
        cx.notify();
    }

    /// Deletes a saved search on the second click.
    fn library_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.confirmed(&format!("rx-del:{id}"), cx) {
            return;
        }
        self.state.update(cx, |s, cx| {
            s.config.regex.saved.retain(|x| x.id != id);
            s.config_changed(cx);
        });
        if self.pages.regex_edit.as_deref() == Some(id) {
            self.pages.regex_edit = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::regex_terms;

    #[test]
    fn a_search_splits_at_the_spaces_outside_quotes() {
        assert_eq!(regex_terms(r#""s: boo" "o maximum l|res""#), vec![r#""s: boo""#, r#""o maximum l|res""#]);
        assert_eq!(regex_terms("ck sp  st sp"), vec!["ck", "sp", "st", "sp"]);
        assert_eq!(regex_terms(r#"!"rune(forged|mastered)" "s: rin""#).len(), 2);
    }
}
