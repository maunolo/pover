//! Regex library: ready-made searches to copy, or to star into the saved searches (and so the quick menu).

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb,
};
use pover_core::regex_library::{LibraryEntry, LibraryGroup, entries, is_favorite, matches, toggle_favorite};
use pover_core::tr;

use crate::theme;
use crate::ui::main_window::{LibFilter, MainWindow};
use crate::ui::widgets::{button, choice, panel, section_title};

impl MainWindow {
    pub(crate) fn library_view(&mut self, cx: &mut Context<Self>) -> Div {
        let search = self.search_input("library", tr!("Search the library…"), cx);
        let query = self.query("library", cx);
        let s = self.state.read(cx);
        let saved = s.config.regex.saved.clone();
        let all = entries();
        let any_fav = all.iter().any(|e| is_favorite(&saved, &e.text));
        let filter = self.pages.lib_filter.unwrap_or(if any_fav { LibFilter::Favorites } else { LibFilter::All });

        let chips = div().flex().gap(px(4.)).children(
            [
                (LibFilter::Favorites, tr!("★ Favorites")),
                (LibFilter::All, tr!("All")),
                (LibFilter::Essentials, LibraryGroup::Essentials.label()),
                (LibFilter::Weapons, LibraryGroup::Weapons.label()),
            ]
            .into_iter()
            .enumerate()
            .map(|(n, (f, label))| {
                choice(
                    ("lib-f", n),
                    label,
                    filter == f,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.lib_filter = Some(f);
                        cx.notify();
                    }),
                )
            }),
        );

        let shown: Vec<&LibraryEntry> = all
            .iter()
            .filter(|e| match filter {
                LibFilter::Favorites => is_favorite(&saved, &e.text),
                LibFilter::All => true,
                LibFilter::Essentials => e.group == LibraryGroup::Essentials,
                LibFilter::Weapons => e.group == LibraryGroup::Weapons,
            })
            .filter(|e| matches(e, &query))
            .collect();

        let mut body = div().flex().flex_col().gap(px(8.));
        if shown.is_empty() {
            body = body.child(div().py(px(16.)).text_size(px(12.)).text_color(rgb(theme::MUTED)).child(
                if filter == LibFilter::Favorites && query.trim().is_empty() {
                    tr!("No favorites yet. Tap the star on a search to see it here and in the quick menu.")
                } else {
                    tr!("No modifier matches this filter.")
                },
            ));
        } else {
            for group in [LibraryGroup::Essentials, LibraryGroup::Weapons] {
                let in_group: Vec<&&LibraryEntry> = shown.iter().filter(|e| e.group == group).collect();
                if in_group.is_empty() {
                    continue;
                }
                body = body.child(section_title(group.label())).child(div().flex().flex_wrap().gap(px(8.)).children(
                    in_group.into_iter().map(|e| {
                        let fav = is_favorite(&saved, &e.text);
                        self.library_card(e, fav, cx)
                    }),
                ));
            }
        }

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(rgb(theme::MUTED)).child(tr!(
                "Ready-made searches. Copy one and paste it in the stash or vendor search (Ctrl+F, Ctrl+V), or star it: it joins your saved searches and the quick menu."
            )))
            .child(div().flex().items_center().gap(px(8.)).child(chips).child(div().flex_1().child(search)))
            .child(body)
    }

    fn library_card(&self, e: &LibraryEntry, fav: bool, cx: &Context<Self>) -> Div {
        let (copy_text, star_entry) = (e.text.clone(), e.clone());
        let id = e.id.clone();
        panel()
            .w(px(340.))
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id(gpui::ElementId::Name(format!("lib-star:{id}").into()))
                            .text_size(px(15.))
                            .cursor_pointer()
                            .text_color(rgb(if fav { theme::GOLD } else { theme::FAINT }))
                            .hover(|d| d.text_color(rgb(theme::GOLD)))
                            .child(if fav { "★" } else { "☆" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let added = this.state.update(cx, |s, cx| {
                                    let added = toggle_favorite(&mut s.config.regex.saved, &star_entry);
                                    s.config_changed(cx);
                                    added
                                });
                                if added {
                                    this.toast(tr!("Added to Saved (favorite)."), theme::GOOD, cx);
                                }
                            })),
                    )
                    .child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(e.name.clone()))
                    .child(button(
                        gpui::ElementId::Name(format!("lib-copy:{id}").into()),
                        tr!("Copy"),
                        cx.listener(move |this, _, _, cx| this.copy_search(copy_text.clone(), cx)),
                    )),
            )
            .child(div().text_size(px(11.)).text_color(rgb(theme::MUTED)).child(e.desc.clone()))
            .child(
                div()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(3.))
                    .bg(rgb(theme::BG))
                    .font_family(theme::FONT_MONO)
                    .text_size(px(11.))
                    .text_color(rgb(theme::ACCENT_HI))
                    .child(e.text.clone()),
            )
            .when(e.text.chars().count() > 250, |d| {
                d.child(div().text_color(rgb(theme::DANGER)).child(tr!("Too long")))
            })
    }
}
