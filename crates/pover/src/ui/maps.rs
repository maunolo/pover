//! Maps page: waystone risk and farm profiles (skulls and stars per modifier), the waystone search built from
//! them, and the endgame map run log read from `Client.txt`.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, div, px, rgb, rgba,
};
use pover_core::atlas::{LEVEL_FILTERS, boss_label, format_mss};
use pover_core::config::{BuilderPicks, MapInfoConfig, SavedSearch, WaystonePicks};
use pover_core::data::{GameData, MapModType};
use pover_core::item_search::saved_search;
use pover_core::map::{MAP_PROPS, interest, is_current_mod, short_label, skulls};
use pover_core::map_profiles::{
    self as profiles, Farm, FarmTemplate, ProfileKind, Risk, export_farm, export_risk, import_farm, import_risk,
};
use pover_core::map_search::{self, SEARCH_LIMIT};
use pover_core::tr;

use crate::theme;
use crate::ui::main_window::{MainWindow, MapsTab, ProfileForm, RegexView, flip};
use crate::ui::widgets::{
    button, chip, choice, icon_button, icon_choice, link, panel, primary_button, regex_text, section_title, stat_card, tip, toggle,
};

thread_local! {
    /// The profile list that is open: Some(true) the risk one, Some(false) the farm one.
    static PROFILE_MENU: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The "⋯" menu of a profile (Import, Export, Rename, Delete) that is open, the same way.
    static PROFILE_MORE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The catalog was opened or closed by hand: until then it starts open while the profiles rate only a few
    /// modifiers (the catalog is where most ratings are made, and the page has the room).
    static CATALOG_TOUCHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The Profiles tab's scroll.
    static PROFILES_SCROLL: gpui::ScrollHandle = gpui::ScrollHandle::new();
    /// The bench's "maps-catalog" shows the catalog scrolled into view, once.
    #[cfg(debug_assertions)]
    static DEMO_SCROLLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The catalog's place among the Profiles tab's parts (see `maps_profiles`): where the bench scrolls to.
#[cfg(debug_assertions)]
const CATALOG_ITEM: usize = 1;

/// Up to this many modifiers rated in the two profiles together, the catalog starts open.
const FEW_RATINGS: usize = 8;

/// The Map runs list's first row: every map together.
const ALL_MAPS: &str = "*all";

/// Every modifier id the profiles can rate: properties first, then the game's modifiers.
/// Key of the name box of the waystone builder.
const WAYSTONE_NAME_KEY: &str = "ws-name";

/// Name of a waystone search: "Waystones — Currency" (the farm profile), with the dash the other builders' names use.
fn waystone_name(cfg: &MapInfoConfig) -> String {
    format!("{} — {}", tr!("Waystones"), cfg.farm_profile)
}

fn all_ids(data: &GameData) -> Vec<String> {
    MAP_PROPS.iter().map(|(id, _)| id.to_string()).chain(data.map_mods.iter().map(|m| m.id.clone())).collect()
}

/// A waystone property keeps the game's capitalisation ("Item Rarity") everywhere on the page, as the catalog and
/// the waystone's tooltip write it.
fn label(data: &GameData, id: &str) -> String {
    game_prop_name(id)
        .or_else(|| short_label(id))
        .map(str::to_string)
        .unwrap_or_else(|| example(data, id).unwrap_or_else(|| id.to_string()))
}

/// The game text of a modifier ("Monsters deal #% of Damage as Extra Fire").
fn example(data: &GameData, id: &str) -> Option<String> {
    data.map_mods.iter().find(|m| m.id == id).and_then(|m| m.game_text())
}

/// A waystone property as the waystone's tooltip names it ("Waystone Drop Chance"), for the catalog; the short name
/// stays on the tiles.
fn game_prop_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "p-rarity" => tr!("Item Rarity"),
        "p-quantity" => tr!("Item Quantity"),
        "p-pack" => tr!("Monster Pack Size"),
        "p-monsterRarity" => tr!("Monster Rarity"),
        "p-waystones" => tr!("Waystone Drop Chance"),
        "p-effectiveness" => tr!("Monster Effectiveness"),
        _ => return None,
    })
}

fn kind_of(data: &GameData, id: &str) -> MapModType {
    if id.starts_with("p-") {
        return MapModType::Props;
    }
    data.map_mods.iter().find(|m| m.id == id).map_or(MapModType::Area, |m| m.kind)
}

fn kind_label(kind: MapModType) -> &'static str {
    match kind {
        MapModType::Props => tr!("Property"),
        MapModType::Player => tr!("Player"),
        MapModType::Monsters => tr!("Monsters"),
        MapModType::Bosses => tr!("Bosses"),
        MapModType::Area => tr!("Area"),
    }
}

fn skull_color(n: u8) -> u32 {
    match n {
        1 => theme::warn(),
        2 => 0xfb923c,
        _ => theme::danger(),
    }
}

/// Three skull buttons: clicking the current count clears it.
fn skull_buttons(id: &str, current: u8, cx: &Context<MainWindow>) -> Div {
    div().flex().flex_none().gap(px(3.)).children((1..=3u8).map(|n| {
        let mod_id = id.to_string();
        let on = n <= current;
        div()
            .id(ElementId::Name(format!("skull:{id}:{n}").into()))
            .w(px(20.))
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .rounded(px(3.))
            .text_size(px(15.))
            .font_family(theme::FONT_SYMBOL)
            // Every skull sits in the same small box, so the three read as one rating: a given one is outlined and
            // tinted with the rating's colour, one not given is plain grey. (A lone grey box beside two bare
            // coloured skulls read as a focus ring.)
            .border_1()
            .border_color(rgb(if on { skull_color(current) } else { theme::border_hi() }))
            .when(on, |d| d.bg(rgba((skull_color(current) << 8) | 0x2e)))
            .text_color(rgb(if on { skull_color(current) } else { theme::muted() }))
            .hover(|d| d.text_color(rgb(skull_color(n))).border_color(rgb(skull_color(n))))
            .child("☠")
            .tooltip(tip(vec![skull_meaning(n).into()]))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.edit_maps(cx, |c| profiles::set_skulls(c, &mod_id, if current == n { 0 } else { n }));
            }))
    }))
}

/// What a number of skulls means, on the skull's hover and in the legend.
fn skull_meaning(n: u8) -> &'static str {
    match n {
        1 => tr!("1 skull: careful"),
        2 => tr!("2 skulls: risky"),
        _ => tr!("3 skulls: never run it"),
    }
}

/// What a number of stars means.
fn star_meaning(n: u8) -> &'static str {
    match n {
        1 => tr!("1 star: nice to have"),
        2 => tr!("2 stars: wanted"),
        _ => tr!("3 stars: most wanted"),
    }
}

/// Three star buttons: clicking the current count clears it.
fn star_buttons(id: &str, current: u8, cx: &Context<MainWindow>) -> Div {
    div().flex().flex_none().gap(px(3.)).children((1..=3u8).map(|n| {
        let mod_id = id.to_string();
        let on = n <= current;
        div()
            .id(ElementId::Name(format!("star:{id}:{n}").into()))
            .w(px(17.))
            .flex()
            .justify_center()
            .cursor_pointer()
            .text_size(px(16.))
            .text_color(rgb(if on { theme::gold() } else { theme::muted() }))
            .hover(|d| d.text_color(rgb(theme::gold())))
            .child(if on { "★" } else { "☆" })
            .tooltip(tip(vec![star_meaning(n).into()]))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.edit_maps(cx, |c| profiles::set_stars(c, &mod_id, if current == n { 0 } else { n }));
            }))
    }))
}

/// Where marks can't be given (the skulls of a waystone property): a neutral dash as wide as the three buttons, with
/// why on hover, so it reads neither as three marks not given yet nor as something the player could still rate.
fn muted_marks(id: String, w: f32, why: Vec<SharedString>) -> Stateful<Div> {
    div()
        .id(ElementId::Name(id.into()))
        .w(px(w * 3. + 6.))
        .flex()
        .justify_center()
        .whitespace_nowrap()
        .text_size(px(12.))
        .text_color(rgb(theme::faint()))
        .child("—")
        .tooltip(tip(why))
}

impl MainWindow {
    /// Changes the waystone settings and saves them.
    pub(crate) fn edit_maps(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut MapInfoConfig)) {
        self.state.update(cx, |s, cx| {
            f(&mut s.config.map_info);
            s.config_changed(cx);
        });
    }

    pub(crate) fn maps_page(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        let tab = self.pages.maps_tab;
        #[cfg(debug_assertions)]
        if tab == MapsTab::Profiles
            && !DEMO_SCROLLED.with(|d| d.replace(true))
            && std::env::var("POVER_DEMO").is_ok_and(|d| d.contains("page:maps-catalog"))
        {
            // After the first layout: a scroll asked for before it is lost.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                let _ = this.update(cx, |_, cx| {
                    PROFILES_SCROLL.with(|h| h.scroll_to_top_of_item(CATALOG_ITEM));
                    cx.notify();
                });
            })
            .detach();
        }
        let tabs = div().flex().gap(px(4.)).children(
            [
                (MapsTab::Profiles, "library", tr!("Profiles")),
                (MapsTab::Search, "waystones", tr!("Waystone search")),
                (MapsTab::Runs, "stat-attack-speed", tr!("Map runs")),
            ]
            .into_iter()
            .enumerate()
            // Tabs as the Regex page draws its own: icon, label, filled when open.
            .map(|(n, (t, ic, label))| {
                icon_choice(
                    ("maps-tab", n),
                    crate::ui::icons::icon(ic),
                    label,
                    tab == t,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.maps_tab = t;
                        this.pages.picker = None;
                        cx.notify();
                    }),
                )
            }),
        );
        let body: AnyElement = match tab {
            // Its parts are the scrolled list's items: the bench scrolls to the catalog (`CATALOG_ITEM`).
            MapsTab::Profiles => self
                .maps_profiles(cx)
                .id("maps-body")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .track_scroll(&PROFILES_SCROLL.with(|h| h.clone()))
                .into_any_element(),
            MapsTab::Search => div()
                .id("maps-body")
                .flex_1()
                .min_h(px(0.))
                .overflow_y_scroll()
                .child(self.maps_search(cx))
                .into_any_element(),
            MapsTab::Runs => self.maps_runs(cx).into_any_element(),
        };
        div()
            .id("maps-page")
            .size_full()
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().text_size(px(15.)).font_weight(FontWeight::BOLD).child(tr!("Maps")))
                    .child(tabs),
            )
            .child(body)
    }

    // ------------------------------------------------------------------ profiles

    /// The profiles' parts, in order: the cards (0), the catalog (1). The bench scrolls to it.
    fn maps_profiles(&mut self, cx: &mut Context<Self>) -> Div {
        let avoid = self.profile_column(true, cx);
        let find = self.profile_column(false, cx);
        let catalog = self.catalog(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pb(px(30.))
            // The two cards as tall as each other (stretched); what the ratings do closes the Avoid card.
            .child(div().flex().gap(px(8.)).child(avoid).child(find))
            .child(catalog)
    }

    /// The profile in use as a dropdown (its name and a chevron); the other profiles open under it. The same on
    /// the Profiles and the Waystone search tabs.
    fn profile_dropdown(&mut self, risk: bool, cx: &mut Context<Self>) -> Div {
        let s = self.state.read(cx);
        let cfg = &s.config.map_info;
        let (names, active) = if risk {
            (profiles::names::<Risk>(cfg), cfg.profile.clone())
        } else {
            (profiles::names::<Farm>(cfg), cfg.farm_profile.clone())
        };
        // A dropdown: the profile in use with a chevron; the others open under it.
        let menu_open = PROFILE_MENU.with(|m| m.get()) == Some(risk);
        let picker = div()
            .id(ElementId::Name(format!("pf-pick:{risk}").into()))
            .h(px(22.))
            .px(px(8.))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .rounded(px(3.))
            .border_1()
            .border_color(rgb(if menu_open { theme::accent() } else { theme::border_hi() }))
            .bg(rgb(theme::panel_hi()))
            .cursor_pointer()
            .hover(|d| d.border_color(rgb(theme::accent())))
            .child(div().text_size(px(12.)).text_color(rgb(theme::text())).child(active.clone()))
            .child(div().text_size(px(10.)).text_color(rgb(theme::muted())).child(if menu_open {
                "▴"
            } else {
                "▾"
            }))
            .tooltip(tip(vec![tr!("Switch profile").into(), tr!("{} profiles", names.len()).into()]))
            .on_click(cx.listener(move |_, _, _, cx| {
                PROFILE_MENU.with(|m| m.set(if m.get() == Some(risk) { None } else { Some(risk) }));
                cx.notify();
            }));
        let menu = menu_open.then(|| {
            div()
                .flex()
                .flex_col()
                .p(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::bg()))
                .children(names.iter().enumerate().map(|(n, name)| {
                    let target = name.clone();
                    let on = *name == active;
                    div()
                        .id(ElementId::Name(format!("pf:{risk}:{n}").into()))
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(rgb(if on { theme::accent_hi() } else { theme::text() }))
                        .hover(|d| d.bg(rgb(theme::panel_hi())))
                        .child(if on { format!("✓ {name}") } else { format!("   {name}") })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            PROFILE_MENU.with(|m| m.set(None));
                            this.edit_maps(cx, |c| {
                                if risk {
                                    profiles::switch::<Risk>(c, &target);
                                } else {
                                    profiles::switch::<Farm>(c, &target);
                                }
                            });
                            this.drop_inputs("min:");
                            cx.notify();
                        }))
                }))
                .when(names.len() == 1, |d| {
                    d.child(
                        div()
                            .px(px(6.))
                            .py(px(3.))
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(tr!("The only one so far: New adds another to switch to.")),
                    )
                })
        });
        div().flex().flex_col().gap(px(4.)).child(div().flex().child(picker)).children(menu)
    }

    /// Profile chips, actions and the inline form of one column.
    fn profile_bar(&mut self, risk: bool, cx: &mut Context<Self>) -> Div {
        let form = self.pages.profile_form.filter(|(r, _)| *r == risk).map(|(_, f)| f);
        let key = if risk { "pf-risk" } else { "pf-farm" };
        let input = form.map(|f| {
            let placeholder = match f {
                ProfileForm::Import => tr!("Paste an exported profile here"),
                _ => tr!("Profile name (e.g. My build)"),
            };
            self.search_input(key, placeholder, cx)
        });
        let chips = self.profile_dropdown(risk, cx);
        let s = self.state.read(cx);
        let cfg = &s.config.map_info;
        let (names, active) = if risk {
            (profiles::names::<Risk>(cfg), cfg.profile.clone())
        } else {
            (profiles::names::<Farm>(cfg), cfg.farm_profile.clone())
        };
        let can_delete = names.len() > 1;
        let del_key = format!("pf-del:{risk}");
        let del_armed = self.armed(&del_key);

        let open_form = move |f: ProfileForm| {
            move |this: &mut MainWindow, cx: &mut Context<MainWindow>| {
                if this.pages.profile_form == Some((risk, f)) {
                    this.pages.profile_form = None;
                } else {
                    this.pages.profile_form = Some((risk, f));
                    let text = if f == ProfileForm::Rename {
                        let c = &this.state.read(cx).config.map_info;
                        if risk { c.profile.clone() } else { c.farm_profile.clone() }
                    } else {
                        String::new()
                    };
                    this.set_query(key, &text, cx);
                }
                cx.notify();
            }
        };
        let (on_new, on_import, on_rename) =
            (open_form(ProfileForm::New), open_form(ProfileForm::Import), open_form(ProfileForm::Rename));
        // New beside the picker; the rest of what a profile can do in a "⋯" menu under it.
        let more_open = PROFILE_MORE.with(|m| m.get()) == Some(risk);
        let item = |id: (&'static str, usize),
                    label: SharedString,
                    on_click: Box<dyn Fn(&mut MainWindow, &mut Context<MainWindow>)>| {
            div()
                .id(id)
                .px(px(8.))
                .py(px(3.))
                .rounded(px(3.))
                .cursor_pointer()
                .text_size(px(12.))
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    PROFILE_MORE.with(|m| m.set(None));
                    on_click(this, cx);
                }))
        };
        let delete_item = if can_delete {
            item(
                ("pf-del", risk as usize),
                if del_armed { tr!("Delete \"{}\"? Click again", active).into() } else { tr!("Delete").into() },
                Box::new(move |this, cx| {
                    if this.confirmed(&del_key, cx) {
                        this.edit_maps(cx, |c| {
                            if risk {
                                let name = c.profile.clone();
                                profiles::delete::<Risk>(c, &name);
                            } else {
                                let name = c.farm_profile.clone();
                                profiles::delete::<Farm>(c, &name);
                            }
                        });
                        this.drop_inputs("min:");
                    } else {
                        // Armed: the menu stays open for the second click.
                        PROFILE_MORE.with(|m| m.set(Some(risk)));
                    }
                }),
            )
            .text_color(rgb(theme::danger()))
        } else {
            // Always there; with one profile left it says why it can't.
            div()
                .id(("pf-del-no", risk as usize))
                .px(px(8.))
                .py(px(3.))
                .text_size(px(12.))
                .text_color(rgb(theme::faint()))
                .child(tr!("Delete"))
                .tooltip(tip(vec![tr!("The last profile can't be deleted. New adds another.").into()]))
        };
        let more_menu = more_open.then(|| {
            div()
                .flex()
                .flex_col()
                .p(px(4.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border()))
                .bg(rgb(theme::bg()))
                .child(item(
                    ("pf-imp", risk as usize),
                    tr!("Import").into(),
                    Box::new(move |this, cx| on_import(this, cx)),
                ))
                .child(item(
                    ("pf-exp", risk as usize),
                    tr!("Export (copy it to share)").into(),
                    Box::new(move |this, cx| {
                        let c = &this.state.read(cx).config.map_info;
                        let text = if risk { export_risk(c) } else { export_farm(c) };
                        this.state.update(cx, |s, _| s.copy_text(text));
                        this.toast(tr!("Profile copied. Paste it wherever you want to share it."), theme::good(), cx);
                    }),
                ))
                .child(item(
                    ("pf-ren", risk as usize),
                    tr!("Rename").into(),
                    Box::new(move |this, cx| on_rename(this, cx)),
                ))
                .child(delete_item)
        });
        let new_button =
            button(("pf-new", risk as usize), tr!("New"), cx.listener(move |this, _, _, cx| on_new(this, cx)))
                .tooltip(tip(vec![tr!("A new profile to switch to").into()]));
        let more_button = button(
            ("pf-more", risk as usize),
            "⋯",
            cx.listener(move |_, _, _, cx| {
                PROFILE_MORE.with(|m| m.set(if m.get() == Some(risk) { None } else { Some(risk) }));
                cx.notify();
            }),
        )
        .tooltip(tip(vec![tr!("Import, export, rename or delete this profile").into()]));

        let mut bar = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    // The same label, in the same style, as the pickers on the Waystone search tab.
                    .child(div().pt(px(5.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(if risk {
                        tr!("Risk profile")
                    } else {
                        tr!("Farm profile")
                    }))
                    .child(chips)
                    .child(new_button)
                    .child(more_button),
            )
            .children(more_menu.map(|m| div().flex().justify_end().child(m)));

        if let (Some(f), Some(input)) = (form, input) {
            let template = self.pages.farm_template;
            let templates = (!risk && f == ProfileForm::New).then(|| {
                div().flex().flex_wrap().gap(px(4.)).children(
                    FarmTemplate::ALL
                        .iter()
                        .map(|t| t.label())
                        .chain([tr!("Copy the current profile")])
                        .enumerate()
                        .map(|(n, label)| {
                            choice(
                                ("pf-tpl", n),
                                label,
                                template == n,
                                cx.listener(move |this, _, _, cx| {
                                    this.pages.farm_template = n;
                                    cx.notify();
                                }),
                            )
                        }),
                )
            });
            let ok_label = if f == ProfileForm::Import { tr!("Import") } else { "OK" };
            bar = bar.child(
                div()
                    .p(px(8.))
                    .rounded(px(4.))
                    .bg(rgb(theme::bg()))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(input)
                    .children(templates)
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(primary_button(
                                ("pf-ok", risk as usize),
                                ok_label,
                                cx.listener(move |this, _, _, cx| this.submit_profile_form(risk, f, cx)),
                            ))
                            .child(button(
                                ("pf-cancel", risk as usize),
                                tr!("Cancel"),
                                cx.listener(|this, _, _, cx| {
                                    this.pages.profile_form = None;
                                    cx.notify();
                                }),
                            )),
                    ),
            );
        }
        bar
    }

    fn submit_profile_form(&mut self, risk: bool, form: ProfileForm, cx: &mut Context<Self>) {
        let text = self.query(if risk { "pf-risk" } else { "pf-farm" }, cx);
        let template = self.pages.farm_template;
        let mut outcome: Result<String, &'static str> = Err("");
        self.edit_maps(cx, |c| {
            outcome = match form {
                ProfileForm::New => {
                    let ok = if risk {
                        let copy = Risk::take(c);
                        Risk::put(c, copy.clone());
                        profiles::create::<Risk>(c, &text, copy)
                    } else {
                        let data = match FarmTemplate::ALL.get(template) {
                            Some(t) => t.profile(),
                            None => {
                                let copy = Farm::take(c);
                                Farm::put(c, copy.clone());
                                copy
                            }
                        };
                        profiles::create::<Farm>(c, &text, data)
                    };
                    if ok {
                        Ok(String::new())
                    } else {
                        Err(tr!("Pick another name: this one is empty or already used."))
                    }
                }
                ProfileForm::Rename => {
                    let ok = if risk {
                        let old = c.profile.clone();
                        profiles::rename::<Risk>(c, &old, &text)
                    } else {
                        let old = c.farm_profile.clone();
                        profiles::rename::<Farm>(c, &old, &text)
                    };
                    if ok {
                        Ok(String::new())
                    } else {
                        Err(tr!("Pick another name: this one is empty or already used."))
                    }
                }
                ProfileForm::Import => {
                    let name = if risk { import_risk(c, &text) } else { import_farm(c, &text) };
                    name.map(|n| tr!("Profile \"{}\" imported.", n))
                        .ok_or(tr!("Invalid text: paste a profile exported by Pover or Guia do Exilado."))
                }
            };
        });
        match outcome {
            Ok(msg) => {
                self.pages.profile_form = None;
                self.drop_inputs("min:");
                if !msg.is_empty() {
                    self.toast(msg, theme::good(), cx);
                }
            }
            Err(err) => self.toast(err, theme::warn(), cx),
        }
        cx.notify();
    }

    fn profile_column(&mut self, risk: bool, cx: &mut Context<Self>) -> Div {
        let bar = self.profile_bar(risk, cx);
        let picker_open = self.pages.picker == Some(risk);
        let picker_input = picker_open.then(|| self.search_input("picker", tr!("Search modifier…"), cx));
        let picker_q = self.query("picker", cx).trim().to_lowercase();
        let legacy = self.pages.catalog_legacy;

        // What the rows need, read before the min inputs are made.
        let (rows, candidates, farm_name, mins, unknown) = {
            let s = self.state.read(cx);
            let data = s.data;
            let cfg = &s.config.map_info;
            let ids = all_ids(data);
            let mut rows: Vec<(String, String, u8, Option<String>)> = ids
                .iter()
                // Lines Pover can't read have a row of their own, under the Avoid list.
                .filter(|id| id.as_str() != pover_core::map::UNKNOWN_MOD)
                .map(|id| {
                    let v = if risk { skulls(pover_core::map::rank(cfg, id)) } else { interest(cfg, id) };
                    let name = label(data, id);
                    // Under a short name, the line as the game writes it, as in the catalog.
                    let line = (!id.starts_with("p-"))
                        .then(|| example(data, id))
                        .flatten()
                        .filter(|e| *e != name)
                        .map(|e| tr!("In game: {}", e));
                    (id.clone(), name, v, line)
                })
                .filter(|(id, _, v, _)| *v > 0 && (!risk || !id.starts_with("p-")))
                .collect();
            // Avoid: the most feared first. Find: in the catalog's order, so the two read alike side by side.
            if risk {
                rows.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
            } else {
                let at = |id: &str| ids.iter().position(|i| i == id).unwrap_or(usize::MAX);
                rows.sort_by_key(|r| at(&r.0));
            }
            let mut candidates: Vec<(String, String, MapModType)> = if picker_open {
                ids.iter()
                    .filter(|id| !(risk && id.starts_with("p-")))
                    .filter(|id| legacy || is_current_mod(id))
                    .filter(|id| !rows.iter().any(|(r, _, _, _)| r == *id))
                    .map(|id| (id.clone(), label(data, id), kind_of(data, id)))
                    .filter(|(_, l, _)| picker_q.is_empty() || l.to_lowercase().contains(&picker_q))
                    .collect()
            } else {
                Vec::new()
            };
            candidates.sort_by(|a, b| a.1.cmp(&b.1));
            candidates.truncate(80);
            let unknown = skulls(pover_core::map::rank(cfg, pover_core::map::UNKNOWN_MOD));
            (rows, candidates, cfg.farm_profile.clone(), cfg.mins.clone(), unknown)
        };

        let mut list = div().flex().flex_col().gap(px(1.));
        if rows.is_empty() {
            list = list.child(div().py(px(6.)).text_size(px(12.)).text_color(rgb(theme::muted())).child(if risk {
                tr!("No modifier to avoid. Use Add.")
            } else {
                tr!("No modifier to find. Use Add.")
            }));
        }
        for (id, name, v, line) in &rows {
            let min_input = (!risk && id.starts_with("p-")).then(|| {
                let key = id.trim_start_matches("p-");
                let initial = mins.get(key).map(|m| m.to_string()).unwrap_or_default();
                let mod_id = id.clone();
                self.input(
                    format!("min:{farm_name}:{id}"),
                    // Empty: any value.
                    tr!("min"),
                    &initial,
                    Box::new(move |s, t| {
                        let digits: String = t.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
                        profiles::set_min(&mut s.config.map_info, &mod_id, digits.parse().unwrap_or(0));
                    }),
                    cx,
                )
            });
            let remove_id = id.clone();
            list =
                list.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(4.))
                        .py(px(2.))
                        .rounded(px(3.))
                        .hover(|d| d.bg(rgb(theme::panel_hi())))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .child(div().truncate().text_size(px(12.)).child(name.clone()))
                                .children(line.clone().map(|l| {
                                    div().truncate().text_size(px(10.)).text_color(rgb(theme::faint())).child(l)
                                })),
                        )
                        // The same slot on every Find row, the input and its unit together, so the stars line up
                        // whether a modifier takes a minimum or not.
                        .when(!risk, |d| {
                            d.child(
                                div()
                                    .w(px(74.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .when_some(min_input, |d, input| {
                                        d.child(div().w(px(60.)).flex_none().font_family(theme::FONT_MONO).child(input))
                                            .child(div().text_size(px(11.)).text_color(rgb(theme::muted())).child("%"))
                                    }),
                            )
                        })
                        .child(if risk { skull_buttons(id, *v, cx) } else { star_buttons(id, *v, cx) })
                        .child(icon_button(
                            ElementId::Name(format!("rm:{risk}:{id}").into()),
                            "✕",
                            cx.listener(move |this, _, _, cx| {
                                this.edit_maps(cx, |c| {
                                    if risk {
                                        profiles::set_skulls(c, &remove_id, 0);
                                    } else {
                                        profiles::make_neutral(c, &remove_id);
                                    }
                                });
                            }),
                        )),
                );
        }

        let picker = picker_input.map(|input| {
            let rows = candidates.into_iter().map(|(id, name, kind)| {
                let add = id.clone();
                div()
                    .id(ElementId::Name(format!("pick:{risk}:{id}").into()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(3.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(12.)).child(name))
                    .child(div().text_size(px(10.)).text_color(rgb(theme::faint())).child(kind_label(kind)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.edit_maps(cx, |c| {
                            if risk {
                                profiles::set_skulls(c, &add, 1);
                            } else {
                                profiles::set_stars(c, &add, 1);
                            }
                        });
                    }))
            });
            let rows: Vec<_> = rows.collect();
            div()
                .p(px(6.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(theme::border_hi()))
                .bg(rgb(theme::bg()))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(input)
                .child(if rows.is_empty() {
                    div().p(px(4.)).text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!("Nothing found."))
                } else {
                    div().child(
                        div()
                            .id(ElementId::Name(format!("picker-list:{risk}").into()))
                            .max_h(px(190.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                })
        });

        panel()
            .flex_1()
            .min_w(px(0.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .font_family(theme::FONT_SYMBOL)
                            .text_color(rgb(if risk { theme::danger() } else { theme::gold() }))
                            .child(if risk { "☠" } else { "★" }),
                    )
                    .child(div().text_size(px(13.)).font_weight(FontWeight::BOLD).child(if risk {
                        tr!("Avoid modifiers")
                    } else {
                        tr!("Find modifiers")
                    })),
            )
            .child(bar)
            .child(list)
            .child(div().flex().child(button(
                ("add", risk as usize),
                if picker_open { tr!("Done") } else { tr!("+ Add") },
                cx.listener(move |this, _, _, cx| {
                    this.pages.picker = if this.pages.picker == Some(risk) { None } else { Some(risk) };
                    cx.notify();
                }),
            )))
            .children(picker)
            // Not a modifier: a setting for the lines a patch adds before Pover knows them.
            .when(risk, |d| {
                d.child(
                    div()
                        .id("unknown-row")
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(4.))
                        .pt(px(6.))
                        .border_t_1()
                        .border_color(rgb(theme::border()))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(theme::muted()))
                                .child(tr!("Unknown new modifiers count as")),
                        )
                        .child(skull_buttons(pover_core::map::UNKNOWN_MOD, unknown, cx))
                        // The value in words too: colour alone told 2 from 3.
                        .child(
                            div()
                                .w(px(118.))
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(rgb(if unknown > 0 { skull_color(unknown) } else { theme::faint() }))
                                .child(if unknown > 0 { skull_meaning(unknown) } else { tr!("0 skulls: neutral") }),
                        )
                        .tooltip(tip(vec![
                            tr!("Modifiers new in a patch").into(),
                            tr!("A patch can add waystone modifiers before Pover knows them. Each one on a waystone counts in the verdict with these skulls.").into(),
                        ])),
                )
                .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                    "Other modifiers stay neutral. Copy a waystone in game to see its verdict with these ratings."
                )))
            })
            // What the marks mean, under the marks.
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .when(risk, |d| d.font_family(theme::FONT_SYMBOL))
                    .child(if risk {
                        tr!("☠ 1 careful · 2 risky · 3 never run it")
                    } else {
                        tr!("★ 1 nice to have · 2 wanted · 3 most wanted · Min %: the lowest value that counts (empty: any)")
                    }),
            )
    }

    fn catalog(&mut self, cx: &mut Context<Self>) -> Div {
        let few = {
            let s = self.state.read(cx);
            let cfg = &s.config.map_info;
            all_ids(s.data)
                .iter()
                .filter(|id| skulls(pover_core::map::rank(cfg, id)) > 0 || interest(cfg, id) > 0)
                .count()
                <= FEW_RATINGS
        };
        let open = self.pages.catalog_open || (few && !CATALOG_TOUCHED.with(|t| t.get()));
        let header = div()
            .id("catalog-h")
            .flex()
            .items_center()
            .gap(px(6.))
            .cursor_pointer()
            .child(div().text_color(rgb(theme::faint())).child(if open { "▾" } else { "▸" }))
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr!("Full modifier catalog")))
            .on_click(cx.listener(move |this, _, _, cx| {
                CATALOG_TOUCHED.with(|t| t.set(true));
                this.pages.catalog_open = !open;
                cx.notify();
            }));
        if !open {
            return panel().child(header);
        }
        let filter_input = self.search_input("catalog", tr!("Filter modifiers…"), cx);
        let q = self.query("catalog", cx).trim().to_lowercase();
        let kind = self.pages.catalog_kind;
        let legacy = self.pages.catalog_legacy;
        let s = self.state.read(cx);
        let data = s.data;
        let cfg = s.config.map_info.clone();

        let kinds = div().flex().flex_wrap().gap(px(4.)).children(
            [
                (None, tr!("All")),
                (Some(MapModType::Props), tr!("Waystone properties")),
                (Some(MapModType::Player), tr!("Player")),
                (Some(MapModType::Monsters), tr!("Monsters")),
                (Some(MapModType::Area), tr!("Area")),
            ]
            .into_iter()
            .enumerate()
            .map(|(n, (k, l))| {
                choice(
                    ("cat-kind", n),
                    l,
                    kind == k,
                    cx.listener(move |this, _, _, cx| {
                        this.pages.catalog_kind = k;
                        cx.notify();
                    }),
                )
            }),
        );

        let rows = all_ids(data)
            .into_iter()
            .filter(|id| id != pover_core::map::UNKNOWN_MOD && (legacy || is_current_mod(id)))
            .filter(|id| kind.is_none_or(|k| kind_of(data, id) == k))
            // Named as the waystone's tooltip names it; under it, the line as the game writes it.
            .map(|id| {
                let name = game_prop_name(&id).map_or_else(|| label(data, &id), str::to_string);
                let line = match game_prop_name(&id) {
                    Some(p) => Some(tr!("In game: {}", format!("{p}: +#%"))),
                    None => example(data, &id).map(|e| tr!("In game: {}", e)),
                };
                (name, line, id)
            })
            .filter(|(l, ex, _)| {
                q.is_empty()
                    || l.to_lowercase().contains(&q)
                    || ex.as_ref().is_some_and(|e| e.to_lowercase().contains(&q))
            })
            .map(|(l, ex, id)| {
                let prop = id.starts_with("p-");
                let sk = if prop { 0 } else { skulls(pover_core::map::rank(&cfg, &id)) };
                let st = interest(&cfg, &id);
                let hidden = cfg.hidden.get(&id).copied().unwrap_or(false);
                let (neutral_id, eye_id) = (id.clone(), id.clone());
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(4.))
                    .py(px(3.))
                    .border_b_1()
                    .border_color(rgb(theme::border()))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(if hidden { theme::faint() } else { theme::text() }))
                                    .child(l),
                            )
                            .children(
                                ex.map(|e| {
                                    div().truncate().text_size(px(10.)).text_color(rgb(theme::faint())).child(e)
                                }),
                            ),
                    )
                    // A waystone property only helps: the skulls are there, faded, and say why on hover.
                    .child(div().w(px(64.)).flex_none().child(if prop {
                        muted_marks(
                            format!("norisk:{id}"),
                            20.,
                            if id == "p-effectiveness" {
                                vec![
                                    tr!("Monster Effectiveness makes monsters tougher.").into(),
                                    tr!("It is a waystone property: a search can't leave it out, so it takes no skulls. Mind it with a weak build.").into(),
                                ]
                            } else {
                                vec![
                                    tr!("A waystone property: a search can't leave it out, so it takes no skulls.").into(),
                                    tr!("Rate how much you want it under Find.").into(),
                                ]
                            },
                        )
                        .into_any_element()
                    } else {
                        skull_buttons(&id, sk, cx).into_any_element()
                    }))
                    .child(div().w(px(56.)).flex_none().child(star_buttons(&id, st, cx)))
                    // Clear sits by the marks it clears, not under the popup column.
                    .child(div().w(px(40.)).flex_none().when(sk > 0 || st > 0, |d| {
                        d.child(
                            link(
                                ElementId::Name(format!("neutral:{id}").into()),
                                tr!("Clear"),
                                cx.listener(move |this, _, _, cx| {
                                    this.edit_maps(cx, |c| profiles::make_neutral(c, &neutral_id))
                                }),
                            )
                            .text_size(px(11.)),
                        )
                    }))
                    .child(
                        div()
                            .w(px(100.))
                            .flex_none()
                            .flex()
                            .text_size(px(11.))
                            .whitespace_nowrap()
                            // Shown and Hidden switch on a click. A waystone property is always listed: its
                            // cell says so, quietly, with why on hover (an empty cell read as missing data).
                            .when(prop, |d| {
                                d.child(
                                    div()
                                        .id(ElementId::Name(format!("eye-always:{id}").into()))
                                        .h(px(20.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .text_color(rgb(theme::faint()))
                                        .child(tr!("Always shown"))
                                        .tooltip(tip(vec![tr!(
                                            "Waystone properties are always listed in the popup."
                                        )
                                        .into()])),
                                )
                            })
                            .when(!prop, |d| {
                                // A small select of two: Shown or Hidden, the chevron says it changes.
                                d.child(
                                    div()
                                        .id(ElementId::Name(format!("eye:{id}").into()))
                                        .cursor_pointer()
                                        .h(px(20.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .rounded(px(3.))
                                        .border_1()
                                        .border_color(rgb(theme::border_hi()))
                                        .bg(rgb(theme::panel_hi()))
                                        .text_color(rgb(if hidden { theme::faint() } else { theme::text() }))
                                        .hover(|d| d.border_color(rgb(theme::accent())))
                                        .child(if hidden { tr!("Hidden") } else { tr!("Shown") })
                                        .child(div().text_size(px(9.)).text_color(rgb(theme::muted())).child("▾"))
                                        .tooltip(tip(vec![
                                            tr!("Shown or Hidden in the waystone popup").into(),
                                            tr!("Click to switch. Hidden: left out of the popup, and it adds no risk.")
                                                .into(),
                                        ]))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.edit_maps(cx, |c| profiles::toggle_hidden(c, &eye_id))
                                        })),
                                )
                            }),
                    )
            })
            .collect::<Vec<_>>();

        let restore_armed = self.armed("cat-restore");
        panel()
            .child(header)
            .child(div().flex().items_center().gap(px(8.)).child(div().flex_1().child(filter_input)).child(toggle(
                "cat-legacy",
                tr!("Modifiers from older versions"),
                legacy,
                cx.listener(|this, _, _, cx| {
                    this.pages.catalog_legacy = !this.pages.catalog_legacy;
                    cx.notify();
                }),
            )))
            .child(kinds)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .px(px(4.))
                    .text_size(px(10.))
                    .text_color(rgb(theme::faint()))
                    .child(div().flex_1().child(tr!("MODIFIER")))
                    .child(
                        div()
                            .id("cat-avoid-h")
                            .w(px(64.))
                            // Centred over the skulls and the "—" under it, as the cells are.
                            .flex()
                            .justify_center()
                            .whitespace_nowrap()
                            .child(tr!("AVOID ⓘ"))
                            .tooltip(tip(vec![
                                tr!("Avoid: how much your risk profile fears it").into(),
                                tr!("☠ 1 careful · 2 risky · 3 never run it").into(),
                            ])),
                    )
                    .child(
                        div()
                            .id("cat-find-h")
                            .w(px(56.))
                            .flex()
                            .justify_center()
                            .whitespace_nowrap()
                            .child(tr!("FIND ⓘ"))
                            .tooltip(tip(vec![
                                tr!("Find: how much your farm profile wants it").into(),
                                tr!("★ 1 nice to have · 2 wanted · 3 most wanted").into(),
                            ])),
                    )
                    .child(div().w(px(40.)))
                    .child(
                        div()
                            .id("cat-popup-h")
                            .w(px(100.))
                            .child(tr!("WAYSTONE POPUP ⓘ"))
                            .tooltip(tip(vec![
                                tr!("In the waystone popup").into(),
                                tr!("Shown: the popup lists the modifier. Hidden: left out, and it adds no risk. Waystone properties are always listed.").into(),
                            ])),
                    ),
            )
            .children(rows)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().text_size(px(11.)).text_color(rgb(theme::faint())).child(
                        tr!("In popup: click Shown or Hidden to keep a modifier in the waystone popup or leave it out (it then adds no risk). Waystone properties always show."),
                    ))
                    .child(button(
                        "cat-restore",
                        if restore_armed { tr!("Reset ratings? Click again") } else { tr!("Reset ratings") },
                        cx.listener(|this, _, _, cx| {
                            if this.confirmed("cat-restore", cx) {
                                this.edit_maps(cx, profiles::restore_risk_defaults);
                            }
                        }),
                    )),
            )
    }

    // ------------------------------------------------------------------ waystone search

    /// Maps → Waystone search: the same search as Regex → Waystones, saved to the library the same way.
    fn maps_search(&mut self, cx: &mut Context<Self>) -> Div {
        // One search, two doors: said so, so it isn't taken for a second one.
        let save = self.waystone_save_row(cx).child(
            div()
                .text_size(px(11.))
                .text_color(rgb(theme::faint()))
                .child(tr!("The same search as Regex → Waystones. Saved, it joins your Regex library.")),
        );
        self.waystone_search(Some(save), cx)
    }

    /// The waystone search from the profiles, with `extra` (saving it) at the top of the result.
    fn waystone_search(&mut self, extra: Option<Div>, cx: &mut Context<Self>) -> Div {
        let st = self.state.clone();
        let show = self.pages.show_search;
        let (risk_pick, farm_pick) = (self.profile_dropdown(true, cx), self.profile_dropdown(false, cx));
        let s = self.state.read(cx);
        let data = s.data;
        let cfg = s.config.map_info.clone();
        let o = cfg.search.clone();
        let result = map_search::build(&cfg, &data.map_mods, data.map_tokens());
        let avoid = map_search::avoid_ids(&cfg, &data.map_mods);
        // Shown in the catalog's order, as the Profiles tab's Find card lists them (the search itself still puts the
        // most wanted first, so a long search keeps those).
        let order: std::collections::HashMap<String, usize> =
            all_ids(data).into_iter().enumerate().map(|(i, id)| (id, i)).collect();
        let at = |id: &String| order.get(id).copied().unwrap_or(usize::MAX);
        let mut want = map_search::want_ids(&cfg, &data.map_mods);
        want.sort_by_key(|id| at(id));
        let names = |ids: &[String]| ids.iter().map(|id| label(data, id)).collect::<Vec<_>>();
        let name_chips = |ids: &[String], color: u32| {
            div().flex().flex_wrap().gap(px(4.)).children(names(ids).into_iter().map(move |n| chip(n, color)))
        };
        // The profile the search is built from, with the same dropdown as on the Profiles tab.
        let profile_row = |what: &'static str, pick: Div| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(what))
                .child(pick)
        };

        let skull_chips = div().flex().gap(px(4.)).children((1..=3u8).map(|n| {
            choice(
                ("sk", n as usize),
                // A count, said in words: "☠ 2+ skulls" (3 is the most a modifier has).
                match n {
                    1 => tr!("☠ 1+ skull").to_string(),
                    2 => tr!("☠ 2+ skulls").to_string(),
                    _ => tr!("☠ 3 skulls").to_string(),
                },
                o.avoid_skulls == n,
                cx.listener(move |this, _, _, cx| {
                    this.edit_maps(cx, |c| c.search.avoid_skulls = n);
                }),
            )
            .font_family(theme::FONT_SYMBOL)
        }));
        let star_chips = div().flex().gap(px(4.)).children((1..=3u8).map(|n| {
            choice(
                ("st", n as usize),
                if n < 3 { format!("★ {n}+") } else { format!("★ {n}") },
                o.min_stars == n,
                cx.listener(move |this, _, _, cx| {
                    this.edit_maps(cx, |c| c.search.min_stars = n);
                }),
            )
        }));
        let mode_chips = div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .child(choice(
                "mode-any",
                tr!("At least one wanted modifier"),
                !o.all,
                cx.listener(|this, _, _, cx| {
                    this.edit_maps(cx, |c| c.search.all = false);
                }),
            ))
            .child(choice(
                "mode-all",
                tr!("All wanted modifiers"),
                o.all,
                cx.listener(|this, _, _, cx| {
                    this.edit_maps(cx, |c| c.search.all = true);
                }),
            ));

        let avoid_box = panel()
            .flex_1()
            .min_w(px(0.))
            .child(toggle("s-avoid", tr!("Avoid waystones"), o.avoid, flip(&st, |c| &mut c.map_info.search.avoid)))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("Leaves out waystones with modifiers that hurt your build.")),
            )
            .child(profile_row(tr!("Risk profile"), risk_pick))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(12.)).child(tr!("Exclude from")))
                    .child(skull_chips),
            )
            .child(if avoid.is_empty() {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("No modifier with that many skulls. Mark them in Profiles."))
            } else {
                // Light text, the red only around it: red on dark red is hard to read.
                div().flex().flex_wrap().gap(px(4.)).children(
                    names(&avoid).into_iter().map(|n| chip(n, theme::danger()).text_color(rgb(theme::text()))),
                )
            });
        let find_box = panel()
            .flex_1()
            .min_w(px(0.))
            .child(toggle("s-find", tr!("Find waystones"), o.find, flip(&st, |c| &mut c.map_info.search.find)))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("Looks for the modifiers that matter to your farm.")),
            )
            .child(profile_row(tr!("Farm profile"), farm_pick))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().text_size(px(12.)).child(tr!("Count modifiers with")))
                    .child(star_chips),
            )
            .child(mode_chips)
            .child(if want.is_empty() {
                div()
                    .text_size(px(12.))
                    .text_color(rgb(theme::muted()))
                    .child(tr!("No modifier with that many stars. Mark them in Profiles."))
            } else {
                name_chips(&want, theme::gold())
            });

        let mut summary = Vec::new();
        if o.avoid {
            // 3 skulls is the most a modifier has: "3-skull modifiers", not "3 or more".
            summary.push(match o.avoid_skulls {
                1 => tr!("✓ Waystones without modifiers of 1 skull or more.").to_string(),
                3 => tr!("✓ Waystones without 3-skull modifiers.").to_string(),
                n => tr!("✓ Waystones without modifiers of {} skulls or more.", n),
            });
        }
        if o.find {
            summary.push(match (o.all, o.min_stars) {
                (true, 1) => tr!("✓ With all the modifiers marked with 1 star or more.").to_string(),
                (true, 3) => tr!("✓ With all the 3-star modifiers.").to_string(),
                (true, n) => tr!("✓ With all the modifiers marked with {} stars or more.", n),
                (false, 1) => tr!("✓ With at least one of the modifiers marked with 1 star or more.").to_string(),
                (false, 3) => tr!("✓ With at least one of the 3-star modifiers.").to_string(),
                (false, n) => tr!("✓ With at least one of the modifiers marked with {} stars or more.", n),
            });
        }
        if summary.is_empty() {
            summary.push(tr!("Turn on at least one criterion above.").into());
        }
        let left_out: Vec<String> = names(&result.no_token).into_iter().chain(names(&result.cut)).collect();
        let len = result.text.chars().count();
        // Each piece beside the modifier it stands for: what a short piece like "!emp" leaves out is easy to check.
        let avoided: std::collections::HashSet<&String> = result.avoid_used.iter().collect();
        // The avoided pieces first, as built (most feared first); then the wanted ones in the chips' order.
        let mut shown: Vec<&(String, String)> = result.pieces.iter().collect();
        shown.sort_by_key(|(id, _)| if avoided.contains(id) { (0, 0) } else { (1, at(id)) });
        let pieces = div().flex().flex_col().gap(px(2.)).children(shown.into_iter().map(|(id, tok)| {
            let avoid = avoided.contains(id);
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(11.))
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .font_family(theme::FONT_MONO)
                        .text_color(rgb(if avoid { theme::danger() } else { theme::gold() }))
                        .child(if avoid { format!("!{tok}") } else { tok.clone() }),
                )
                .child(div().text_color(rgb(theme::muted())).child(label(data, id)))
        }));
        let text = result.text.clone();
        let empty = text.is_empty();
        // Like the other builders' searches: its length and Copy at the top right, always in view. As there, Save is
        // the accent button and Copy the plain one (only alone, without the save row, is Copy the accent one).
        let copy = if empty {
            button("s-copy", tr!("Copy"), |_, _, _| {}).opacity(0.5).into_any_element()
        } else if extra.is_some() {
            button(
                "s-copy",
                if len > SEARCH_LIMIT { tr!("Copy anyway") } else { tr!("Copy") },
                cx.listener(move |this, _, _, cx| this.copy_search(text.clone(), cx)),
            )
            .into_any_element()
        } else {
            primary_button(
                "s-copy",
                if len > SEARCH_LIMIT { tr!("Copy anyway") } else { tr!("Copy") },
                cx.listener(move |this, _, _, cx| this.copy_search(text.clone(), cx)),
            )
            .into_any_element()
        };
        let result_box = panel()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(section_title(tr!("Search summary"))))
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_size(px(10.))
                            .text_color(rgb(if len > SEARCH_LIMIT { theme::danger() } else { theme::muted() }))
                            .child(format!("{len}/{SEARCH_LIMIT}")),
                    )
                    .child(copy),
            )
            // The name and Save (or Update, Save as new and Cancel) under the title, above what the search is, as on
            // the other builders.
            .children(extra)
            .children(summary.into_iter().map(|l| div().text_size(px(12.)).child(l)))
            .child(div().flex().child(link(
                "s-show",
                if show { tr!("</> Hide the search") } else { tr!("</> See the search") },
                cx.listener(|this, _, _, cx| {
                    this.pages.show_search = !this.pages.show_search;
                    cx.notify();
                }),
            )))
            .when(show, |d| {
                d.child(
                    div()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(4.))
                        .bg(rgb(theme::bg()))
                        .font_family(theme::FONT_MONO)
                        .text_size(px(12.))
                        .text_color(rgb(if empty { theme::faint() } else { theme::accent_hi() }))
                        .child(if empty {
                            div().child(tr!("Nothing to search yet…"))
                        } else {
                            regex_text(&result.text)
                        }),
                )
                .when(!left_out.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::warn()))
                            .child(tr!("Left out (no unique text, or over the limit): {}.", left_out.join(", "))),
                    )
                })
                .when(!result.pieces.is_empty(), |d| {
                    d.child(section_title(tr!("What each piece finds"))).child(pieces).child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(theme::faint()))
                            .child(tr!("Each piece is a bit of text only that modifier has among waystone modifiers.")),
                    )
                })
                .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!(
                    "In the stash, the map device or at a vendor: Ctrl+F and paste. Waystones that match light up."
                )))
            });

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pb(px(30.))
            .child(div().flex().gap(px(8.)).child(avoid_box).child(find_box))
            .child(result_box)
    }

    // ------------------------------------------------------------------ waystone regex builder

    /// Regex → Waystones: the waystone search, to copy or keep in the library.
    pub(crate) fn waystone_view(&mut self, cx: &mut Context<Self>) -> Div {
        let save = self.waystone_save_row(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                "Built from your waystone profiles: rate the modifiers in Maps → Profiles. Copy and paste in the stash, map device or vendor search (Ctrl+F, Ctrl+V), or save it."
            )))
            .child(self.waystone_search(Some(save), cx))
    }

    /// The saved search opened in the waystone builder, if it still exists.
    fn waystone_editing(&self, cx: &gpui::App) -> Option<SavedSearch> {
        let id = self.pages.waystone_editing.as_deref()?;
        self.state.read(cx).config.regex.saved.iter().find(|s| s.id == id).cloned()
    }

    /// Name, Save (or Update and Save as new when a saved search is open here).
    fn waystone_save_row(&mut self, cx: &mut Context<Self>) -> Div {
        let name_input = self.search_input(WAYSTONE_NAME_KEY, tr!("Name (optional)"), cx);
        let suggested = waystone_name(&self.state.read(cx).config.map_info);
        name_input.update(cx, |i, cx| i.set_placeholder(suggested, cx));
        let editing = self.waystone_editing(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .pt(px(4.))
            .when_some(editing.as_ref(), |d, old| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(4.))
                        .bg(rgba(theme::with_alpha(theme::accent(), 0.12)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(11.))
                                .text_color(rgb(theme::accent_hi()))
                                .child(tr!("Editing \"{}\" from the library.", old.name)),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(div().flex_1().min_w(px(0.)).child(name_input))
                    .when(editing.is_some(), |d| {
                        d.child(primary_button(
                            "ws-update",
                            tr!("Update"),
                            cx.listener(|this, _, _, cx| this.waystone_save(true, cx)),
                        ))
                        .child(button(
                            "ws-save",
                            tr!("Save as new"),
                            cx.listener(|this, _, _, cx| this.waystone_save(false, cx)),
                        ))
                        .child(button(
                            "ws-cancel",
                            tr!("Cancel"),
                            cx.listener(|this, _, _, cx| {
                                this.pages.waystone_editing = None;
                                cx.notify();
                            }),
                        ))
                    })
                    .when(editing.is_none(), |d| {
                        d.child(primary_button(
                            "ws-save",
                            tr!("Save"),
                            cx.listener(|this, _, _, cx| this.waystone_save(false, cx)),
                        ))
                    }),
            )
    }

    /// Saves the waystone search with the profiles and options it came from, or (`update`) replaces the one open.
    pub(crate) fn waystone_save(&mut self, update: bool, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        let cfg = s.config.map_info.clone();
        let text = map_search::build(&cfg, &s.data.map_mods, s.data.map_tokens()).text;
        if text.is_empty() {
            self.toast(tr!("Nothing to search yet…"), theme::warn(), cx);
            return;
        }
        let typed = self.query(WAYSTONE_NAME_KEY, cx);
        let name = if typed.trim().is_empty() { waystone_name(&cfg) } else { typed.trim().to_string() };
        let picks = WaystonePicks {
            risk_profile: cfg.profile.clone(),
            farm_profile: cfg.farm_profile.clone(),
            search: cfg.search.clone(),
        };
        let builder = Some(BuilderPicks { waystone: Some(picks), ..Default::default() });
        if update && let Some(old) = self.waystone_editing(cx) {
            self.state.update(cx, |s, cx| {
                if let Some(x) = s.config.regex.saved.iter_mut().find(|x| x.id == old.id) {
                    x.name = name;
                    x.variants = vec![text];
                    x.builder = builder;
                }
                s.config_changed(cx);
            });
            self.toast(tr!("Updated \"{}\" in the library.", old.name), theme::good(), cx);
            return;
        }
        let mut new = saved_search(&name, vec![text]);
        new.category = "Waystones".into();
        new.builder = builder;
        self.state.update(cx, |s, cx| {
            s.config.regex.saved.insert(0, new);
            s.config_changed(cx);
        });
        self.toast(tr!("Saved to the library."), theme::good(), cx);
    }

    /// Opens a saved waystone search: its profiles (those that still exist) and options come back; Update then
    /// replaces it.
    pub(crate) fn waystone_open(&mut self, search: &SavedSearch, picks: WaystonePicks, cx: &mut Context<Self>) {
        self.edit_maps(cx, |c| {
            if profiles::names::<Risk>(c).contains(&picks.risk_profile) {
                profiles::switch::<Risk>(c, &picks.risk_profile);
            }
            if profiles::names::<Farm>(c).contains(&picks.farm_profile) {
                profiles::switch::<Farm>(c, &picks.farm_profile);
            }
            c.search = picks.search.clone();
        });
        self.drop_inputs("min:");
        self.pages.waystone_editing = Some(search.id.clone());
        self.search_input(WAYSTONE_NAME_KEY, tr!("Name (optional)"), cx);
        self.set_query(WAYSTONE_NAME_KEY, &search.name, cx);
        self.pages.regex_view = RegexView::Waystones;
        cx.notify();
    }

    // ------------------------------------------------------------------ map runs

    fn maps_runs(&mut self, cx: &mut Context<Self>) -> Div {
        let search = self.search_input("atlas", tr!("Search map or boss…"), cx);
        let q = self.query("atlas", cx).trim().to_lowercase();
        let follow = self.pages.atlas_follow;
        let level = self.pages.atlas_level;
        let clear_armed = self.armed("atlas-clear");
        let s = self.state.read(cx);
        let data = s.data;
        let current = s.maps.current.clone();
        // Until a map is picked (or the one you're in is followed): every map together.
        let selected = (if follow { current.clone() } else { None })
            .or_else(|| self.pages.atlas_pick.clone())
            .unwrap_or_else(|| ALL_MAPS.to_string());
        let selected = Some(selected);

        let all_on = selected.as_deref() == Some(ALL_MAPS);
        let all_row = (q.is_empty()).then(|| {
            div()
                .id("atlas:all")
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .py(px(6.))
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::panel_hi())))
                .when(all_on, |d| {
                    d.bg(rgba(theme::with_alpha(theme::accent(), 0.10))).border_l_2().border_color(rgb(theme::accent()))
                })
                .child(div().flex_1().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(tr!("All maps")))
                // No runs yet: said once here, rather than a "0" on every map under it.
                .child(match s.maps.stats_all(0).runs {
                    0 => div().text_size(px(10.)).text_color(rgb(theme::faint())).child(tr!("No runs yet")),
                    n => div()
                        .font_family(theme::FONT_MONO)
                        .text_size(px(10.))
                        .text_color(rgb(theme::muted()))
                        .child(format!("{n}")),
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pages.atlas_pick = None;
                    this.pages.atlas_follow = false;
                    cx.notify();
                }))
        });

        // Once there are runs, the maps played come first (most run on top) and the others are faded, so the ones
        // played stand out; before any, no counts at all (the "All maps" row says there are none).
        let any_runs = s.maps.stats_all(0).runs > 0;
        let mut maps: Vec<_> = data
            .atlas
            .iter()
            .filter(|m| {
                q.is_empty() || m.name.to_lowercase().contains(&q) || m.boss.as_ref().is_some_and(|b| b.contains(&q))
            })
            .map(|m| (m, s.maps.stats(&m.id, 0).runs))
            .collect();
        maps.sort_by_key(|(_, runs)| std::cmp::Reverse(*runs));
        let list = maps
            .into_iter()
            .map(|(m, runs)| {
                let id = m.id.clone();
                let on = selected.as_deref() == Some(m.id.as_str());
                let here = current.as_deref() == Some(m.id.as_str());
                div()
                    .id(ElementId::Name(format!("atlas:{}", m.id).into()))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(theme::panel_hi())))
                    .when(on, |d| {
                        d.bg(rgba(theme::with_alpha(theme::accent(), 0.10)))
                            .border_l_2()
                            .border_color(rgb(theme::accent()))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(if any_runs && runs == 0 { theme::muted() } else { theme::text() }))
                                    .child(m.name.clone()),
                            )
                            .child(div().truncate().text_size(px(10.)).text_color(rgb(theme::faint())).child(
                                m.boss.as_deref().map(boss_label).unwrap_or_else(|| tr!("No fixed boss").into()),
                            )),
                    )
                    .when(here, |d| d.child(chip(tr!("You are here"), theme::good())))
                    // Its run count, as on "All maps" (0 faint), once there are runs at all.
                    .when(any_runs, |d| {
                        d.child(
                            div()
                                .id(ElementId::Name(format!("atlas-n:{}", m.id).into()))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(10.))
                                .text_color(rgb(if runs > 0 { theme::muted() } else { theme::faint() }))
                                .child(format!("{runs}"))
                                .tooltip(tip(vec![tr!("{} runs", runs).into()])),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pages.atlas_pick = Some(id.clone());
                        this.pages.atlas_follow = false;
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();

        let left = div()
            .w(px(250.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(search)
            .child(toggle(
                "atlas-follow",
                tr!("Follow the map I am in"),
                follow,
                cx.listener(|this, _, _, cx| {
                    this.pages.atlas_follow = !this.pages.atlas_follow;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .id("atlas-list")
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(all_row)
                    .children(list),
            );

        let level_chips = div().flex().gap(px(4.)).children(LEVEL_FILTERS.iter().enumerate().map(|(n, l)| {
            let l = *l;
            choice(
                ("lvl", n),
                // With the waystone tier players think in (tier 1 is area level 65, tier 16 is 80, the highest).
                match l {
                    0 => tr!("All").to_string(),
                    80 => "80 · T16".to_string(),
                    l => format!("{l}+ · T{}+", l - 64),
                },
                level == l,
                cx.listener(move |this, _, _, cx| {
                    this.pages.atlas_level = l;
                    cx.notify();
                }),
            )
        }));
        let numbers = |stats: &pover_core::atlas::MapStats| {
            div()
                .flex()
                .gap(px(6.))
                .child(stat_card(format!("{}", stats.runs), tr!("Runs"), theme::text()))
                .child(stat_card(
                    if stats.runs > 0 { format_mss(stats.avg_secs) } else { "—".into() },
                    tr!("Average time"),
                    theme::text(),
                ))
                .child(stat_card(
                    if stats.runs > 0 { format_mss(stats.best_secs) } else { "—".into() },
                    tr!("Best time"),
                    if stats.runs > 0 { theme::good() } else { theme::text() },
                ))
                .child(stat_card(
                    if stats.runs > 0 { format!("{}%", stats.death_rate()) } else { "—".into() },
                    tr!("Runs with a death"),
                    if stats.death_runs > 0 { theme::danger() } else { theme::text() },
                ))
        };
        let map = selected.as_deref().and_then(|id| data.atlas_map(id));
        let right = match map {
            None if all_on => {
                let stats = s.maps.stats_all(level);
                let by_map = s.maps.stats_by_map(level);
                let name = |id: &str| data.atlas_map(id).map(|m| m.name.clone()).unwrap_or_else(|| id.to_string());
                let top = |title: &'static str,
                           mut rows: Vec<(String, pover_core::atlas::MapStats)>,
                           value: &dyn Fn(&pover_core::atlas::MapStats) -> String| {
                    rows.truncate(5);
                    div().flex_1().min_w(px(0.)).flex().flex_col().gap(px(2.)).child(section_title(title)).children(
                        rows.into_iter().map(|(id, st)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .text_size(px(12.))
                                .child(div().flex_1().min_w(px(0.)).truncate().child(name(&id)))
                                .child(
                                    div()
                                        .font_family(theme::FONT_MONO)
                                        .text_color(rgb(theme::muted()))
                                        .child(value(&st)),
                                )
                                .child(
                                    div()
                                        .w(px(52.))
                                        .flex()
                                        .justify_end()
                                        .font_family(theme::FONT_MONO)
                                        .text_size(px(11.))
                                        .text_color(rgb(theme::faint()))
                                        .child(tr!("{} runs", st.runs)),
                                )
                        }),
                    )
                };
                let mut slow = by_map.clone();
                slow.sort_by_key(|(_, st)| std::cmp::Reverse(st.avg_secs));
                let mut deadly: Vec<_> = by_map.into_iter().filter(|(_, st)| st.death_runs > 0).collect();
                deadly.sort_by_key(|(_, st)| std::cmp::Reverse(st.death_rate()));
                div()
                    .id("atlas-detail")
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).child(tr!("All maps")))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(section_title(tr!("Your runs")))
                            .child(div().flex_1())
                            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Area level")))
                            .child(level_chips),
                    )
                    .child(numbers(&stats))
                    .child(if stats.runs == 0 {
                        // A plain message: nothing that looks like it is still loading.
                        div()
                            .p(px(10.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(rgb(theme::border()))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tr!("No map run recorded yet")))
                            .child(div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!(
                                "Run a map to start: Pover notes each map's time and deaths on its own when you enter it. Your slowest and deadliest maps then show here."
                            )))
                            // Where they will show: each list's title and one line, no made-up rows.
                            .child(
                                div().mt(px(8.)).flex().gap(px(16.)).children(
                                    [
                                        (tr!("Slowest maps"), tr!("Your 3 slowest maps, by average time, after your first runs.")),
                                        (tr!("Deadliest maps"), tr!("The maps you die in most often, after your first runs.")),
                                    ]
                                    .into_iter()
                                    .map(|(title, what)| {
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .child(section_title(title))
                                            .child(div().text_size(px(12.)).text_color(rgb(theme::faint())).child(what))
                                    }),
                                ),
                            )
                    } else {
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(top(tr!("Slowest maps"), slow, &|st| format_mss(st.avg_secs)))
                            .child(if deadly.is_empty() {
                                div().flex_1().child(section_title(tr!("Deadliest maps"))).child(
                                    div().text_size(px(12.)).text_color(rgb(theme::muted())).child(tr!("No death so far.")),
                                )
                            } else {
                                top(tr!("Deadliest maps"), deadly, &|st| format!("{}%", st.death_rate()))
                            })
                    })
                    .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(
                        tr!("Time only counts inside the map, adding up your portal trips. Deaths count while you are inside."),
                    ))
                    .into_any_element()
            }
            None => {
                div().flex_1().text_color(rgb(theme::muted())).child(tr!("Pick a map on the left.")).into_any_element()
            }
            Some(m) => {
                let stats = s.maps.stats(&m.id, level);
                let recent: Vec<_> = s.maps.recent(&m.id, 8).into_iter().cloned().collect();
                let cards = numbers(&stats);
                let recent_list = if recent.is_empty() {
                    div().text_size(px(12.)).text_color(rgb(theme::muted())).child(
                        tr!("Nothing recorded on this map yet. Pover notes time and deaths on its own when you enter the map."),
                    )
                } else {
                    div().flex().flex_col().gap(px(1.)).child(section_title(tr!("Latest runs"))).children(
                        recent.into_iter().map(|r| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(4.))
                                .py(px(2.))
                                .font_family(theme::FONT_MONO)
                                .text_size(px(12.))
                                .child(
                                    div()
                                        .w(px(46.))
                                        .text_color(rgb(theme::faint()))
                                        .child(crate::win32::shell::day_month(r.at)),
                                )
                                .child(div().w(px(70.)).text_color(rgb(theme::muted())).child(tr!("Level {}", r.level)))
                                .child(div().w(px(56.)).child(format_mss(r.secs)))
                                .when(r.deaths > 0, |d| {
                                    d.child(
                                        div()
                                            .font_family(theme::FONT_SYMBOL)
                                            .text_color(rgb(theme::danger()))
                                            .child(format!("☠ {}", r.deaths)),
                                    )
                                })
                        }),
                    )
                };
                div()
                    .id("atlas-detail")
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(section_title(tr!("Map")))
                    .child(div().text_size(px(20.)).font_weight(FontWeight::BOLD).child(m.name.clone()))
                    .child(div().text_size(px(13.)).text_color(rgb(theme::muted())).child(match &m.boss {
                        Some(b) => tr!("Boss: {}", boss_label(b)),
                        None => tr!("No fixed boss").into(),
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .pt(px(6.))
                            .child(section_title(tr!("Your runs")))
                            .child(div().flex_1())
                            .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(tr!("Area level")))
                            .child(level_chips),
                    )
                    .child(cards)
                    .child(recent_list)
                    .child(div().text_size(px(11.)).text_color(rgb(theme::faint())).child(
                        tr!("Time only counts inside the map, adding up your portal trips. Deaths count while you are inside."),
                    ))
                    .when(!s.maps.history.runs.is_empty(), |d| {
                        d.child(div().flex().child(link(
                            "atlas-clear",
                            if clear_armed { tr!("Delete the whole run history? Click again") } else { tr!("Clear run history") },
                            cx.listener(|this, _, _, cx| {
                                if this.confirmed("atlas-clear", cx) {
                                    this.state.update(cx, |s, cx| s.clear_map_runs(cx));
                                }
                            }),
                        )))
                    })
                    .into_any_element()
            }
        };

        div().flex_1().min_h(px(0.)).flex().gap(px(12.)).child(left).child(right)
    }
}
