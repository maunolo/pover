//! Price check and poe.ninja prices: the state behind the price check overlay and the Economy page.
//!
//! Price check: a hotkey (or the item popup's Price button) copies the item, the default search is built from
//! the trade site's reference data (downloaded once a day, see [`crate::net`]) and run at once. The player
//! can then change filters and search again. Searches are remembered for 5 minutes, poe.ninja tables for 30.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::Context;
use pover_core::augment;
use pover_core::item::ParsedItem;
use pover_core::item_lang::{self, PtDicts};
use pover_core::ninja::{self, History, NinjaItem, NinjaLeague, Rates, TabletPrice};
use pover_core::pob::{self, Request};
use pover_core::price_log::PriceRecord;
use pover_core::tr;
use pover_core::trade::{
    self, Estimate, ExchangeResult, FETCH_PAGE, Filter, ListedWithin, Listing, ListingFilter, ListingStatus,
    PriceQuery, PricedIn, SearchResult,
};
use pover_core::trade_data::{ExchangeItem, TradeData, pick_league};

use crate::images::{Images, Picture};
use crate::net::{self, Answer, Api, Net, NetError, Reference, Ticket, Want};
use crate::overlay::{Placement, SIDE_GAP, Slot};
use crate::state::{Pover, now_ms};
use crate::win32::window as native;

const SEARCH_CACHE: Duration = Duration::from_secs(300);
const NINJA_MAX_AGE: Duration = Duration::from_secs(1800);
/// A price check with lines the trade data does not know (a new league's modifiers?) loads the data again when
/// it is older than this.
const UNKNOWN_LINES_REFRESH: Duration = Duration::from_secs(3600);
/// The clipboard change that follows a price check hotkey must come within this.
const PENDING_COPY: Duration = Duration::from_secs(2);
/// An unpinned price check closes when the cursor moves this far (physical pixels) from where it opened.
const PRICE_MOVE_CLOSE: i32 = 320;

#[derive(Debug, Clone, PartialEq)]
pub enum Load {
    Idle,
    Loading,
    Failed(String),
}

pub struct Market {
    pub net: Net,
    dir: PathBuf,
    pub data: Option<Arc<TradeData>>,
    pub data_load: Load,
    /// When the trade data was downloaded.
    pub data_fetched: Option<SystemTime>,
    pub ninja_leagues: Vec<NinjaLeague>,
    /// poe.ninja tables per category, with when they were loaded.
    pub tables: HashMap<String, (Instant, Vec<NinjaItem>)>,
    pub tables_loading: HashSet<String>,
    /// League of the tables and histories.
    pub tables_league: String,
    pub ninja_error: Option<String>,
    /// Exchange groups tried on poe.ninja that it has no prices for.
    pub ninja_missing: HashSet<String>,
    pub rates: Option<Rates>,
    /// poe.ninja's tablet prices by type and rarity, for the Tablets builder.
    pub tablets: Vec<TabletPrice>,
    /// League and time they were last asked for (a failure waits like an answer).
    tablets_asked: Option<(String, Instant)>,
    /// The Tablets builder was opened: they follow the league.
    tablets_wanted: bool,
    /// Item histories by details id.
    pub history: HashMap<String, Result<History, String>>,
    pub history_loading: HashSet<String>,
    searches: HashMap<String, CachedSearch>,
    /// Tells every search from the others, whatever check it was for: an answer that comes after the player moved on
    /// to another item never lands in that item's check.
    generation: u64,
    /// The trade site answered that bulk offers need an account: poe.ninja's price is shown at once instead.
    pub exchange_login: bool,
    /// What it takes to read items copied on a Portuguese client.
    pub pt: Option<Arc<PtDicts>>,
    pub pt_load: Load,
    /// Pictures of currency and item bases.
    pub images: Images,
}

impl Market {
    pub fn new(config_dir: PathBuf) -> Self {
        let dir = net::cache_dir(&config_dir);
        Self {
            net: Net::start(),
            images: Images::new(&dir),
            dir,
            data: None,
            data_load: Load::Idle,
            data_fetched: None,
            ninja_leagues: Vec::new(),
            tables: HashMap::new(),
            tables_loading: HashSet::new(),
            tables_league: String::new(),
            ninja_error: None,
            ninja_missing: HashSet::new(),
            rates: None,
            tablets: Vec::new(),
            tablets_asked: None,
            tablets_wanted: false,
            history: HashMap::new(),
            history_loading: HashSet::new(),
            searches: HashMap::new(),
            generation: 0,
            exchange_login: false,
            pt: None,
            pt_load: Load::Idle,
        }
    }

    pub fn ninja_item(&self, id: &str) -> Option<&NinjaItem> {
        self.tables.values().flat_map(|(_, items)| items).find(|i| i.id == id)
    }

    /// A gem's entry in poe.ninja's lineage gems: `Some(Some)` it is one, `Some(None)` it isn't (or the prices
    /// could not be loaded), `None` while they load.
    pub fn lineage_gem(&self, item: &ParsedItem) -> Option<Option<NinjaItem>> {
        if item.rarity != "Gem" {
            return Some(None);
        }
        match self.tables.get(ninja::LINEAGE_GEMS) {
            Some((_, items)) => Some(items.iter().find(|i| i.name == item.name).cloned()),
            None if self.tables_loading.contains(ninja::LINEAGE_GEMS) => None,
            None => Some(None),
        }
    }

    /// Value in divine orbs of an exchange id.
    pub fn divine_value(&self, id: &str) -> Option<f64> {
        if id == "divine" {
            return Some(1.0);
        }
        self.ninja_item(id).map(|i| i.divine).filter(|v| *v > 0.0)
    }

    /// Value in divine orbs of an item poe.ninja lists, by its English name ("Greater Exalted Orb").
    pub fn divine_by_name(&self, name: &str) -> Option<f64> {
        if name == "Divine Orb" {
            return Some(1.0);
        }
        self.tables
            .values()
            .flat_map(|(_, items)| items)
            .find(|i| i.name == name)
            .map(|i| i.divine)
            .filter(|v| *v > 0.0)
    }

    /// An amount of some currency in exalted orbs.
    pub fn to_exalted(&self, amount: f64, currency: &str) -> Option<f64> {
        if currency == "exalted" {
            return Some(amount);
        }
        let ex = self.divine_value("exalted")?;
        Some(amount * self.divine_value(currency)? / ex)
    }

    pub fn loaded_at(&self) -> Option<Instant> {
        self.tables.values().map(|(t, _)| *t).min()
    }
}

/// A search of the last minutes, with the listings read so far: asked again, it shows at once.
struct CachedSearch {
    at: Instant,
    result: SearchResult,
    listings: Vec<Listing>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// Waiting for the reference data.
    Waiting,
    Searching,
    Done,
    Failed(String),
    /// A private league: the site searches it only for its logged-in members, so the search opens in the
    /// browser.
    Private,
}

/// The lines a check started with, from the player's build.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BuildPick {
    /// The usual lines: no build calculated, or nothing on the item helps it.
    #[default]
    Usual,
    /// Path of Building is weighing the lines.
    Asking,
    /// The lines that matter to the build.
    Picked,
    /// Path of Building answered after the search went out: a click searches with the build's lines.
    Ready,
}

/// How long the first search waits for Path of Building's answer, when it is running. While it starts (it stops
/// after a while unused) the search doesn't wait at all.
const BUILD_PICK_WAIT: Duration = Duration::from_millis(700);

/// The item's sockets and the augments the check prices it with.
#[derive(Debug, Clone, Default)]
pub struct AugmentEdit {
    /// What each socket holds (indexes into `augment::all()`, None when empty), when Pover could tell.
    pub found: Option<Vec<Option<usize>>>,
    /// What each socket holds for the price check.
    pub picks: Vec<Option<usize>>,
    /// The picks differ from the item.
    pub changed: bool,
    /// The socket whose list is open.
    pub open: Option<usize>,
}

/// A line's bounds before a click on its min or max box.
#[derive(Debug, Clone, Copy)]
pub struct BoundUndo {
    pub line: usize,
    pub max_box: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub enabled: bool,
}

pub struct PriceCheck {
    pub item: ParsedItem,
    /// When it opened: tells it from the next check.
    pub(crate) opened: Instant,
    /// The lines it started with, from the player's build.
    pub build_pick: BuildPick,
    /// The build's lines that came after the search went out ([`BuildPick::Ready`]).
    late_picks: Vec<(usize, bool)>,
    /// What the same item was worth the last time it was checked, shown while it is searched again.
    pub last_check: Option<PriceRecord>,
    /// The steps to connect Path of Building are open.
    pub pob_help: bool,
    /// Stays open until closed (Ctrl+Alt+D, or the pin).
    pub locked: bool,
    pub cursor: (i32, i32),
    pub placement: Placement,
    pub query: Option<PriceQuery>,
    /// Sold in bulk: priced on the exchange.
    pub bulk: Option<ExchangeItem>,
    /// A lineage gem: priced by poe.ninja, not searched on the trade site.
    pub lineage: Option<NinjaItem>,
    /// Exchange: what the price is paid in.
    pub pay: String,
    pub status: ListingStatus,
    pub listed: ListedWithin,
    pub priced: PricedIn,
    /// Percent below the item's rolls where filters start.
    pub spread: u32,
    pub phase: Phase,
    pub result: Option<SearchResult>,
    pub listings: Vec<Listing>,
    pub offers: Option<ExchangeResult>,
    pub loading_more: bool,
    /// Filters changed since the last search.
    pub dirty: bool,
    /// Listing whose item is shown (clicked), and the one under the mouse.
    pub expanded: Option<String>,
    pub hovered: Option<String>,
    /// A min or max box before its last click: a double click types a number instead, so the click is undone.
    pub bound_undo: Option<BoundUndo>,
    /// Augment sockets (items that have some).
    pub augments: Option<AugmentEdit>,
    /// The league searched last (for the trade site link).
    pub league: String,
    /// The trade data was loaded again for this check (lines it did not know).
    refreshed: bool,
    /// Every poe.ninja table was loaded for this bulk check: its item is not in its trade site group's.
    ninja_everywhere: bool,
    generation: u64,
    /// The running search's place in the queue: given up when the check closes or searches again.
    ticket: Ticket,
    /// When the running search was asked for, and answered.
    asked: Instant,
    /// Its row on the History page (0 before its first search ends): searching again updates it.
    history_id: i64,
}

impl PriceCheck {
    /// Which listings the search returns.
    pub fn listing_filter(&self) -> ListingFilter {
        ListingFilter { status: self.status, listed: self.listed, priced: self.priced }
    }

    /// This check on the trade site, for the browser: the search Pover ran, or, when the site refused it (rate
    /// limit) or the filters changed since, the current search inside the link. None before the first search.
    pub fn trade_page(&self) -> Option<String> {
        if self.league.is_empty() {
            return None;
        }
        if let Some(bulk) = &self.bulk {
            if let Some(o) = self.offers.as_ref().filter(|o| !o.id.is_empty() && !self.dirty) {
                return Some(trade::exchange_page(&self.league, &o.id));
            }
            let body = trade::exchange_body(&bulk.id, &[self.pay.as_str()], self.status);
            return Some(trade::exchange_link(&self.league, &body));
        }
        if let Some(r) = self.result.as_ref().filter(|r| !r.id.is_empty() && !self.dirty) {
            return Some(trade::search_page(&self.league, &r.id));
        }
        let q = self.query.as_ref()?;
        Some(trade::search_link(&self.league, &q.search_body(self.listing_filter())))
    }

    /// The listing shown beside the window: the one clicked, else the one under the mouse.
    pub fn shown_listing(&self) -> Option<&Listing> {
        let find = |id: &Option<String>| id.as_ref().and_then(|id| self.listings.iter().find(|l| &l.id == id));
        find(&self.expanded).or_else(|| find(&self.hovered))
    }

    /// An item sold in bulk with no offers to show, as the trade site lists them only to players logged in.
    pub fn only_ninja(&self, market: &Market) -> bool {
        self.bulk.is_some() && self.offers.is_none() && market.exchange_login
    }

    pub fn more_to_load(&self) -> bool {
        self.result.as_ref().is_some_and(|r| self.listings.len() < r.ids.len())
    }

    /// The value from the listings found (not the player's own), or from the exchange offers, in exalted orbs.
    pub fn estimate(&self, market: &Market) -> Option<Estimate> {
        if self.phase != Phase::Done {
            return None;
        }
        let prices: Vec<f64> = if self.bulk.is_some() {
            let offers = self.offers.as_ref()?.offers.iter();
            offers.filter_map(|o| market.to_exalted(o.rate(), &o.pay_currency)).collect()
        } else {
            self.listings
                .iter()
                .filter(|l| !l.own)
                .filter_map(|l| l.price.as_ref().and_then(|pr| market.to_exalted(pr.amount, &pr.currency)))
                .collect()
        };
        trade::estimate(&prices)
    }

    /// The check for the History page, once its search is done. The link holds the search itself, so it works
    /// after the site forgets the search id.
    fn record(&self, market: &Market) -> Option<PriceRecord> {
        let private = self.phase == Phase::Private;
        if self.phase != Phase::Done && !private {
            return None;
        }
        // The search's settings as they were, in words, so the History page can say what this check asked.
        let listings = tr!("Listings: {}", self.status.label());
        let (url, listed, lines, searched) = match (&self.bulk, &self.query) {
            (Some(bulk), _) => {
                let body = trade::exchange_body(&bulk.id, &[self.pay.as_str()], self.status);
                let listed = self.offers.as_ref().map_or(0, |o| o.total);
                (trade::exchange_link(&self.league, &body), listed, vec![tr!("Paid in {}", self.pay)], vec![listings])
            }
            (None, Some(q)) => {
                let url = trade::search_link(&self.league, &q.search_body(self.listing_filter()));
                let lines: Vec<String> = q.filters.iter().filter(|f| f.enabled).map(filter_line).collect();
                let mut searched = Vec::new();
                if q.name.is_none() {
                    if q.by_base || q.category.is_none() {
                        searched.push(tr!("Base: {}", q.base));
                    } else {
                        searched.push(tr!("Any base of {}", self.item.item_class));
                    }
                }
                match q.rarity {
                    Some("nonunique") => searched.push(tr!("Rarity: any but unique").to_string()),
                    Some("magic") => searched.push(tr!("Rarity: magic").to_string()),
                    Some("normal") => searched.push(tr!("Rarity: normal").to_string()),
                    _ => {}
                }
                searched.push(listings);
                searched.push(tr!("Listed: {}", self.listed.label()));
                searched.push(tr!("Priced in: {}", self.priced.label()));
                if q.filters.iter().any(|f| f.enabled && f.min.is_some()) {
                    searched.push(if self.spread == 0 {
                        tr!("Filters at the item's exact rolls").to_string()
                    } else {
                        tr!("Filters start {}% under the item's rolls", self.spread)
                    });
                }
                (url, self.result.as_ref().map_or(0, |r| r.total), lines, searched)
            }
            (None, None) => return None,
        };
        let e = self.estimate(market);
        let item = &self.item;
        let bulk_value =
            self.bulk.as_ref().filter(|_| self.only_ninja(market)).and_then(|b| market.to_exalted(1.0, &b.id));
        Some(PriceRecord {
            name: if item.name.is_empty() { item.base.clone() } else { item.name.clone() },
            base: item.base.clone(),
            rarity: item.rarity.clone(),
            item_class: item.item_class.clone(),
            item_level: item.item_level,
            league: self.league.clone(),
            value: e.map(|e| e.value).or(bulk_value),
            low: e.map(|e| e.low),
            high: e.map(|e| e.high),
            div_rate: market.divine_value("exalted").filter(|v| *v > 0.0).map(|v| 1.0 / v),
            listed,
            confidence: e.map(|e| e.confidence),
            bulk: self.bulk.is_some(),
            private,
            url,
            lines,
            searched,
            stack: stack_size(item),
            ..Default::default()
        })
    }
}

impl PriceCheck {
    /// The build's lines came after the first search: offered when they'd change it and the player hasn't yet.
    fn offer_build_lines(&mut self, picks: Vec<(usize, bool)>) {
        let Some(q) = self.query.as_ref().filter(|_| !self.dirty) else { return };
        let mut with = q.clone();
        let on = |q: &PriceQuery| q.filters.iter().map(|f| f.enabled).collect::<Vec<_>>();
        if with.pick_for_build(&picks) && on(&with) != on(q) {
            self.late_picks = picks;
            self.build_pick = BuildPick::Ready;
        }
    }

    /// The lines changed: the build's offer counted the old ones.
    fn forget_build_lines(&mut self) {
        self.late_picks.clear();
        if self.build_pick == BuildPick::Ready {
            self.build_pick = BuildPick::Usual;
        }
    }
}

/// How many items the copied stack holds, when more than one.
fn stack_size(item: &pover_core::item::ParsedItem) -> Option<u32> {
    item.property("Stack Size")
        .or_else(|| item.property("Tamanho da Pilha"))
        .and_then(|v| v.split('/').next())
        .and_then(|n| n.trim().replace([',', '.'], "").parse::<u32>().ok())
        .filter(|n| *n > 1)
}

/// A searched line for the History page: "+45 to maximum Life (40+)".
fn filter_line(f: &Filter) -> String {
    let n = |v: f64| trade::format_number(v);
    let bounds = match (f.min, f.max) {
        (Some(lo), Some(hi)) if lo == hi => format!(" ({})", n(lo)),
        (Some(lo), Some(hi)) => format!(" ({}–{})", n(lo), n(hi)),
        (Some(lo), None) => format!(" ({}+)", n(lo)),
        (None, Some(hi)) => format!(" (≤ {})", n(hi)),
        (None, None) => String::new(),
    };
    format!("{}{bounds}", f.label)
}

fn dropped<T>(r: Result<Answer, T>) -> Answer {
    r.unwrap_or_else(|_| Err(NetError::Failed(tr!("request dropped").into())))
}

/// poe.ninja categories that may price an exchange group ("Vaal" holds soul cores and idols).
fn ninja_categories_for(group: &str) -> Vec<String> {
    match group {
        "Vaal" => vec!["SoulCores".into(), "Idols".into()],
        "Misc" => Vec::new(),
        _ => vec![group.to_string()],
    }
}

/// Whether a bulk item's price is to be looked for in every poe.ninja table: its trade site group's tables are in
/// (or poe.ninja has none of that name) and no fresh table has it. poe.ninja files some items elsewhere: the trade
/// site's Ritual group holds fragments and idols, poe.ninja's Fragments and Idols.
fn ninja_elsewhere(
    tables: &HashMap<String, (Instant, Vec<NinjaItem>)>,
    missing: &HashSet<String>,
    item: &ExchangeItem,
) -> bool {
    let found =
        tables.values().any(|(at, items)| at.elapsed() < NINJA_MAX_AGE && items.iter().any(|i| i.id == item.id));
    !found && ninja_categories_for(&item.group).iter().all(|c| tables.contains_key(c) || missing.contains(c))
}

impl Market {
    /// poe.ninja's categories: the known ones, then exchange groups of the trade site it turned out to have prices
    /// for (a new league's).
    pub fn ninja_categories(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> =
            ninja::CATEGORIES.iter().map(|(k, _)| (k.to_string(), ninja::category_label(k).to_string())).collect();
        if let Some(d) = &self.data {
            for (id, label) in d.exchange_groups.iter().filter(|(id, _)| ninja::try_group(id)) {
                if self.tables.get(id).is_some_and(|(_, items)| !items.is_empty()) {
                    out.push((id.clone(), label.clone()));
                }
            }
        }
        out
    }

    /// Exchange groups to try on poe.ninja: the known categories and the trade site's other groups.
    fn ninja_to_load(&self) -> Vec<String> {
        let mut out: Vec<String> = ninja::CATEGORIES.iter().map(|(k, _)| k.to_string()).collect();
        if let Some(d) = &self.data {
            out.extend(
                d.exchange_groups
                    .iter()
                    .filter(|(id, _)| ninja::try_group(id) && !self.ninja_missing.contains(id))
                    .map(|(id, _)| id.clone()),
            );
        }
        out
    }

    /// A category's name: "Ritual" → "Omens", or the trade site's label of a group.
    pub fn category_label(&self, kind: &str) -> String {
        if !ninja::try_group(kind) {
            return ninja::category_label(kind).to_string();
        }
        self.data
            .as_ref()
            .and_then(|d| d.exchange_groups.iter().find(|(id, _)| id == kind))
            .map_or_else(|| kind.to_string(), |(_, label)| label.clone())
    }
}

impl Pover {
    // ---------------------------------------------------------------- league and reference data

    /// The trade league: a private league, else the player's pick, else the current challenge league.
    pub fn league(&self) -> String {
        let private = self.config.trade.private_league.trim();
        if !private.is_empty() {
            return private.to_string();
        }
        self.public_league()
    }

    /// Searches go to a private league (opened in the browser).
    pub fn private_league(&self) -> bool {
        !self.config.trade.private_league.trim().is_empty()
    }

    /// The public league: the player's pick, else the current challenge league. poe.ninja's prices come from it
    /// (it has none for private leagues). A pick the trade site no longer lists (the league ended) gives way to the
    /// current league, as with no pick.
    pub fn public_league(&self) -> String {
        let picked = self.config.trade.league.trim();
        if !picked.is_empty() && self.ended_league().is_none() {
            return picked.to_string();
        }
        let indexed: Vec<String> =
            self.market.ninja_leagues.iter().filter(|l| l.indexed && !l.hardcore).map(|l| l.name.clone()).collect();
        match &self.market.data {
            Some(d) => pick_league(&d.leagues, &indexed),
            None => indexed.first().cloned().unwrap_or_else(|| "Standard".into()),
        }
    }

    /// The league picked in Settings when the trade site no longer lists it: it ended (as the Early Access leagues
    /// did for new characters at 1.0).
    pub fn ended_league(&self) -> Option<&str> {
        let picked = self.config.trade.league.trim();
        let data = self.market.data.as_ref()?;
        (!picked.is_empty() && !data.leagues.iter().any(|l| l.id == picked)).then_some(picked)
    }

    /// poe.ninja's URL slug for the league.
    pub fn league_slug(&self) -> String {
        let league = self.public_league();
        self.market
            .ninja_leagues
            .iter()
            .find(|l| l.name == league)
            .map(|l| l.url.clone())
            .unwrap_or_else(|| league.to_lowercase().replace(' ', ""))
    }

    /// Loads the trade site's reference data (from the disk cache when fresh).
    pub fn ensure_trade_data(&mut self, refresh: bool, cx: &mut Context<Self>) {
        if self.market.data_load == Load::Loading || (self.market.data.is_some() && !refresh) {
            return;
        }
        self.market.data_load = Load::Loading;
        let (net, dir) = (self.market.net.clone(), self.market.dir.clone());
        let (tx, mut rx) = mpsc::unbounded();
        thread::spawn(move || {
            if refresh {
                let _ = tx.unbounded_send((net::load_reference(&net, &dir, Want::New), true));
                return;
            }
            // Yesterday's lists are used while today's download (the site's limits make that ten seconds).
            if let Ok(r) = net::load_reference(&net, &dir, Want::OnDisk) {
                let fresh = net::reference_fresh(&dir);
                let _ = tx.unbounded_send((Ok(r), fresh));
                if fresh {
                    return;
                }
            }
            let _ = tx.unbounded_send((net::load_reference(&net, &dir, Want::Fresh), true));
        });
        cx.spawn(async move |this, cx| {
            let mut done = false;
            while let Some((result, last)) = rx.next().await {
                done |= last;
                let _ = this.update(cx, |s, cx| s.on_reference(result, last, cx));
            }
            if !done {
                let stopped = Err(tr!("loading stopped").into());
                let _ = this.update(cx, |s, cx| s.on_reference(stopped, true, cx));
            }
        })
        .detach();
        cx.notify();
    }

    /// The trade site's lists came in. `last`: no newer ones are on their way.
    fn on_reference(&mut self, result: Result<Reference, String>, last: bool, cx: &mut Context<Self>) {
        match result {
            Ok(r) => {
                self.market.data_fetched = Some(r.fetched);
                self.market.data = Some(Arc::new(r.data));
                if !r.ninja_leagues.is_empty() {
                    self.market.ninja_leagues = r.ninja_leagues;
                }
                self.market.data_load = if last { Load::Idle } else { Load::Loading };
                // The site is back: the Portuguese lists that could not load are tried again.
                if matches!(self.market.pt_load, Load::Failed(_)) {
                    self.market.pt_load = Load::Idle;
                    self.ensure_pt_dicts(cx);
                }
                self.reload_ninja_for_league(cx);
                if self.market.tablets_wanted {
                    self.ensure_tablet_prices(cx);
                }
                if self.price.as_ref().is_some_and(|p| p.phase == Phase::Waiting) {
                    if self.prepare_price(cx) {
                        self.price_start(cx);
                    }
                } else {
                    self.price_newly_known(cx);
                }
                // The usual currencies' pictures, ready before the first price shows them.
                let usual = ["Exalted Orb", "Divine Orb", "Chaos Orb"].map(|n| Picture::Currency(n.into()));
                self.small_pictures(&usual, cx);
            }
            Err(err) => {
                log::warn!("trade data: {err}");
                let waiting = self.price.as_ref().is_some_and(|p| p.phase == Phase::Waiting);
                if self.market.data.is_some() {
                    // Loading it again failed: the data at hand will do.
                    self.market.data_load = Load::Idle;
                    if waiting && self.prepare_price(cx) {
                        self.price_start(cx);
                    }
                } else {
                    if let Some(p) = self.price.as_mut().filter(|_| waiting) {
                        p.phase = Phase::Failed(tr!("Could not load the trade site's data: {}", err));
                    }
                    self.market.data_load = Load::Failed(err);
                }
            }
        }
        cx.notify();
    }

    /// Loads what it takes to read items copied on a Portuguese client (from the disk cache when fresh). A copy that
    /// came before it was ready is read then.
    pub fn ensure_pt_dicts(&mut self, cx: &mut Context<Self>) {
        if self.market.pt_load == Load::Loading || self.market.pt.is_some() {
            return;
        }
        self.market.pt_load = Load::Loading;
        let (net, dir) = (self.market.net.clone(), self.market.dir.clone());
        let (tx, mut rx) = mpsc::unbounded();
        thread::spawn(move || {
            // As for the trade site's lists: yesterday's while today's download.
            if let Ok(d) = net::load_pt(&net, &dir, Want::OnDisk) {
                let _ = tx.unbounded_send(Ok(d));
                if net::pt_fresh(&dir) {
                    return;
                }
            }
            let _ = tx.unbounded_send(net::load_pt(&net, &dir, Want::Fresh));
        });
        cx.spawn(async move |this, cx| {
            while let Some(result) = rx.next().await {
                let _ = this.update(cx, |s, cx| {
                    match result {
                        Ok(d) => {
                            s.market.pt = Some(Arc::new(d));
                            s.market.pt_load = Load::Idle;
                        }
                        // Yesterday's lists are in: they stay.
                        Err(err) if s.market.pt.is_some() => log::warn!("portuguese item text: {err}"),
                        Err(err) => {
                            // Labels and names are still read; the modifier lines stay in Portuguese.
                            log::warn!("portuguese item text: {err}");
                            s.market.pt_load = Load::Failed(err);
                        }
                    }
                    s.read_pending_pt_copy(cx);
                });
            }
        })
        .detach();
    }

    /// Demo runs: a Portuguese item's text in English, loading the lists right away (blocking).
    #[cfg(debug_assertions)]
    pub(crate) fn demo_pt_text(&mut self, raw: &str) -> String {
        if !item_lang::is_pt_item(raw) {
            return raw.to_string();
        }
        if self.market.pt.is_none() {
            match net::load_pt(&self.market.net, &self.market.dir, Want::Fresh) {
                Ok(d) => self.market.pt = Some(Arc::new(d)),
                Err(err) => log::warn!("demo: {err}"),
            }
        }
        let d = self.market.pt.clone();
        let en = item_lang::translate(raw, d.as_deref().unwrap_or(PtDicts::offline()));
        log::info!("demo: the item in English:\n{en}");
        en
    }

    /// The English text of an item copied on a Portuguese client, or `None` while what it takes is loading.
    pub(crate) fn translate_pt(&mut self, text: &str, cx: &mut Context<Self>) -> Option<String> {
        if let Some(d) = &self.market.pt {
            return Some(item_lang::translate(text, d));
        }
        if matches!(self.market.pt_load, Load::Failed(_)) {
            return Some(item_lang::translate(text, PtDicts::offline()));
        }
        self.ensure_pt_dicts(cx);
        None
    }

    // ---------------------------------------------------------------- price check

    /// Price check hotkey: ONE Ctrl+Alt+C so the game copies the item; the clipboard watch opens the check.
    pub fn price_hotkey(&mut self, locked: bool, cx: &mut Context<Self>) {
        if !self.game.raw_focused || !self.config.trade.enabled {
            return;
        }
        self.pending_price = Some((locked, Instant::now()));
        self.send_copy_keys();
        // Its window opens while the game copies, if it was closed (unused for a while).
        if let Some(slot) = &self.windows.price {
            slot.prepare(cx);
        }
        self.watch_copy(cx);
    }

    /// A price check hotkey waits for the game's copy.
    pub(crate) fn price_copy_expected(&self) -> bool {
        self.pending_price.is_some_and(|(_, at)| at.elapsed() < PENDING_COPY)
    }

    /// Forgets a price check hotkey whose copy never came, and says so in the log: a check that "does nothing" then
    /// leaves a trace (the game copied nothing under the pointer, or no item's text).
    pub(crate) fn expire_pending_price(&mut self) {
        if self.pending_price.is_some_and(|(_, at)| at.elapsed() >= PENDING_COPY) {
            self.pending_price = None;
            log::info!("price check: the game copied no item within {} s of the key", PENDING_COPY.as_secs());
        }
    }

    /// A copy right after a price check hotkey: `Some(locked)`.
    pub(crate) fn take_pending_price(&mut self) -> Option<bool> {
        self.pending_price.take().filter(|(_, at)| at.elapsed() < PENDING_COPY).map(|(locked, _)| locked)
    }

    /// The item popup's Price button.
    pub fn price_from_item(&mut self, cx: &mut Context<Self>) {
        if let Some(card) = &self.item {
            let item = card.item.clone();
            self.open_price_check(item, false, cx);
        }
    }

    pub fn open_price_check(&mut self, item: ParsedItem, locked: bool, cx: &mut Context<Self>) {
        self.hide_item();
        self.close_menu();
        let cursor = native::cursor();
        let placement = Placement::Beside { x: cursor.0, y: cursor.1, gap: 28 };
        let last_check = self.last_check_of(&item);
        self.price = Some(PriceCheck {
            late_picks: Vec::new(),
            last_check,
            ticket: Ticket::default(),
            asked: Instant::now(),
            item,
            opened: Instant::now(),
            build_pick: BuildPick::Usual,
            pob_help: false,
            locked,
            cursor,
            placement,
            query: None,
            bulk: None,
            lineage: None,
            pay: self.config.trade.exchange_currency.clone(),
            status: self.config.trade.status,
            listed: self.config.trade.listed,
            priced: self.config.trade.priced_in,
            spread: self.config.trade.spread,
            phase: Phase::Waiting,
            result: None,
            listings: Vec::new(),
            offers: None,
            loading_more: false,
            dirty: false,
            expanded: None,
            hovered: None,
            bound_undo: None,
            augments: None,
            league: String::new(),
            refreshed: false,
            ninja_everywhere: false,
            generation: 0,
            history_id: 0,
        });
        if let Some(slot) = &self.windows.price {
            slot.show(placement, cx);
        }
        self.ensure_ninja("Currency", cx);
        let gem = self.price.as_ref().is_some_and(|p| p.item.rarity == "Gem");
        if gem {
            self.ensure_ninja(ninja::LINEAGE_GEMS, cx);
        }
        if self.prepare_price(cx) {
            self.price_start(cx);
        } else if self.market.data.is_none() {
            self.ensure_trade_data(false, cx);
        }
        cx.notify();
    }

    /// The open check's first search: with the lines that matter to the player's build when Path of Building has
    /// it calculated (it weighs them first, for a moment at most), else at once.
    fn price_start(&mut self, cx: &mut Context<Self>) {
        let Some((client, request, lines)) = self.build_lines_request(cx) else {
            self.price_search(cx);
            return;
        };
        let Some(p) = self.price.as_mut() else { return };
        let opened = p.opened;
        let wait = if client.is_up() { BUILD_PICK_WAIT } else { Duration::ZERO };
        if wait.is_zero() {
            self.price_search(cx);
        } else {
            p.build_pick = BuildPick::Asking;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let mut ask = std::pin::pin!(client.get::<pob::LineGains>(request));
            let mut in_time = None;
            if !wait.is_zero() {
                let timer = std::pin::pin!(cx.background_executor().timer(wait));
                match futures::future::select(ask.as_mut(), timer).await {
                    futures::future::Either::Left((answer, _)) => in_time = Some(answer),
                    futures::future::Either::Right(_) => {
                        let _ = this.update(cx, |s, cx| {
                            if let Some(p) = s.price.as_mut().filter(|p| p.opened == opened) {
                                p.build_pick = BuildPick::Usual;
                                s.price_search(cx);
                            }
                        });
                    }
                }
            }
            let late = in_time.is_none();
            let answer = match in_time {
                Some(answer) => answer,
                None => ask.await,
            };
            let took = started.elapsed().as_millis();
            let _ = this.update(cx, |s, cx| {
                let Some(p) = s.price.as_mut().filter(|p| p.opened == opened) else { return };
                let picks: Vec<(usize, bool)> = match answer {
                    Ok(gains) => lines.into_iter().zip(gains.matter()).collect(),
                    Err(e) => {
                        log::info!("price check: the build's lines not weighed: {e}");
                        Vec::new()
                    }
                };
                log::info!("price check: the build's lines weighed in {took} ms{}", if late { " (late)" } else { "" });
                if late {
                    p.offer_build_lines(picks);
                    cx.notify();
                    return;
                }
                p.build_pick = BuildPick::Usual;
                if p.query.as_mut().is_some_and(|q| q.pick_for_build(&picks)) {
                    p.build_pick = BuildPick::Picked;
                }
                s.price_search(cx);
            });
        })
        .detach();
    }

    /// Searches again with the build's lines that came after the first search went out.
    pub fn price_build_lines(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.price.as_mut() else { return };
        let picks = std::mem::take(&mut p.late_picks);
        p.build_pick = BuildPick::Usual;
        if p.query.as_mut().is_some_and(|q| q.pick_for_build(&picks)) {
            p.build_pick = BuildPick::Picked;
            self.price_search(cx);
        }
        cx.notify();
    }

    /// The last check of the same item (a rare or unique), if it had a price.
    fn last_check_of(&self, item: &ParsedItem) -> Option<PriceRecord> {
        let now = PriceRecord {
            name: item.name.clone(),
            base: item.base.clone(),
            rarity: item.rarity.clone(),
            item_level: item.item_level,
            league: self.league(),
            ..Default::default()
        };
        self.price_log.iter().find(|r| r.value.is_some() && r.same_item(&now)).cloned()
    }

    /// New lists know lines of the open check the old ones didn't: its search is made again with them.
    fn price_newly_known(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.market.data.clone() else { return };
        let Some(p) = self.price.as_mut() else { return };
        let Some(old) = p.query.as_ref().filter(|q| !q.unmatched.is_empty()) else { return };
        let item = match &p.augments {
            Some(a) if a.changed => augment::with_augments(&p.item, &a.picks),
            _ => p.item.clone(),
        };
        let spread = p.spread as f64 / 100.0;
        let mut query = trade::build_query(&item, &data, spread);
        if query.unmatched.len() >= old.unmatched.len() {
            return;
        }
        query.carry_over(old, spread);
        p.query = Some(query);
        p.forget_build_lines();
        // The player is changing the search: it stays theirs to run.
        if !p.dirty {
            self.price_search(cx);
        }
        cx.notify();
    }

    /// What to ask Path of Building for the open check: rare or magic equipment, the setting on, and the build on
    /// the Build page calculated (started for the next check when it isn't). The filter index of each line asked.
    fn build_lines_request(&mut self, cx: &mut Context<Self>) -> Option<(crate::pob::Pob, Request, Vec<usize>)> {
        let p = self.price.as_ref()?;
        let q = p.query.as_ref()?;
        let kind = matches!(p.item.rarity.as_str(), "Rare" | "Magic");
        if !self.config.trade.build_lines || !kind || !pob::is_equipment(&p.item.item_class) || p.item.base.is_empty() {
            return None;
        }
        let ready = self.pob.client.is_some() && self.pob.summary.is_some() && !self.pob.busy;
        if !ready {
            if self.config.pob.build.is_some() && self.pob.summary.is_none() && !self.pob.busy {
                self.pob_open(cx);
            }
            return None;
        }
        let (index, lines): (Vec<usize>, Vec<String>) = q.build_lines().into_iter().unzip();
        if lines.is_empty() {
            return None;
        }
        let request = Request::Lines { base: p.item.base.clone(), lines };
        Some((self.pob.client.clone()?, request, index))
    }

    /// Builds the open check's search. False while there is no trade data yet; the search runs when it arrives.
    ///
    /// Lines the data does not know (a new league's modifiers?) load it again in the background, when it is over an
    /// hour old: the search doesn't wait for it ([`Pover::price_newly_known`]).
    ///
    /// A lineage gem takes poe.ninja's price instead (false while those prices load; the check goes on when they
    /// arrive). Its search is still built, for the trade site link.
    fn prepare_price(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(p) = &self.price {
            match self.market.lineage_gem(&p.item) {
                None => {
                    if let Some(p) = self.price.as_mut() {
                        p.phase = Phase::Waiting;
                    }
                    return false;
                }
                Some(Some(gem)) => {
                    let query =
                        self.market.data.as_ref().map(|d| trade::build_query(&p.item, d, p.spread as f64 / 100.0));
                    if let Some(p) = self.price.as_mut() {
                        p.lineage = Some(gem);
                        p.query = query;
                    }
                    return true;
                }
                Some(None) => {}
            }
        }
        let Some(data) = self.market.data.clone() else { return false };
        let stale =
            self.market.data_fetched.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > UNKNOWN_LINES_REFRESH);
        let Some(p) = self.price.as_mut() else { return false };
        if let Some(ex) = trade::exchange_item(&p.item, &data) {
            if p.pay == ex.id {
                p.pay = if ex.id == "divine" { "exalted".into() } else { "divine".into() };
            }
            p.bulk = Some(ex.clone());
            self.ensure_bulk_ninja(cx);
        } else {
            let query = trade::build_query(&p.item, &data, p.spread as f64 / 100.0);
            let unknown = query.unmatched.len();
            if p.item.sockets > 0 && !augment::choices(&p.item.item_class).is_empty() {
                let found = augment::guess(&p.item);
                let picks = found.clone().unwrap_or_else(|| vec![None; p.item.sockets as usize]);
                p.augments = Some(AugmentEdit { found, picks, changed: false, open: None });
            }
            p.query = Some(query);
            if unknown > 0 && stale && !p.refreshed {
                log::info!("price check: {unknown} lines the trade data does not know, loading it again meanwhile");
                p.refreshed = true;
                self.ensure_trade_data(true, cx);
            }
        }
        true
    }

    /// Opens or closes a socket's list of augments.
    pub fn price_augment_list(&mut self, socket: Option<usize>, cx: &mut Context<Self>) {
        if let Some(a) = self.price.as_mut().and_then(|p| p.augments.as_mut()) {
            a.open = if a.open == socket { None } else { socket };
        }
        cx.notify();
    }

    /// Prices the item with `pick` in a socket (None: empty), or as it is (`socket` None).
    pub fn price_set_augment(&mut self, socket: Option<usize>, pick: Option<usize>, cx: &mut Context<Self>) {
        let Some(data) = self.market.data.clone() else { return };
        let Some(p) = self.price.as_mut() else { return };
        let Some(a) = p.augments.as_mut() else { return };
        match socket {
            Some(n) => {
                // Augments Pover could not tell apart: the other sockets start empty.
                if a.found.is_none() && !a.changed {
                    a.picks = vec![None; a.picks.len()];
                }
                if let Some(slot) = a.picks.get_mut(n) {
                    *slot = pick;
                }
            }
            None => a.picks = a.found.clone().unwrap_or_else(|| vec![None; a.picks.len()]),
        }
        a.open = None;
        a.changed = socket.is_some() && a.found.as_ref() != Some(&a.picks);
        let item = if a.changed { augment::with_augments(&p.item, &a.picks) } else { p.item.clone() };
        let spread = p.spread as f64 / 100.0;
        let mut query = trade::build_query(&item, &data, spread);
        if let Some(old) = &p.query {
            query.carry_over(old, spread);
        }
        p.query = Some(query);
        p.dirty = true;
        p.forget_build_lines();
        cx.notify();
    }

    pub fn close_price(&mut self) {
        self.price = None;
        if let Some(slot) = &self.windows.price_side {
            slot.hide();
        }
        if let Some(slot) = &self.windows.price {
            slot.hide();
        }
    }

    /// Changes the open price check (filters, options). The search runs again on the Search button.
    pub fn price_edit(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut PriceCheck)) {
        if let Some(p) = &mut self.price {
            edit(p);
            p.dirty = true;
        }
        cx.notify();
    }

    /// Runs the search (or the exchange query) for the open price check.
    pub fn price_search(&mut self, cx: &mut Context<Self>) {
        let league = self.league();
        let private = self.private_league();
        let Some(p) = self.price.as_mut() else { return };
        self.market.generation += 1;
        let generation = self.market.generation;
        p.generation = generation;
        // Gives up the search before, if it still waits its turn.
        p.ticket = Ticket::default();
        p.asked = Instant::now();
        p.dirty = false;
        p.result = None;
        p.offers = None;
        p.listings.clear();
        p.expanded = None;
        p.hovered = None;
        p.loading_more = false;
        p.league = league.clone();
        if p.lineage.is_some() {
            // poe.ninja's price: nothing to search.
            p.phase = Phase::Done;
            cx.notify();
            return;
        }
        if private {
            p.phase = Phase::Private;
            self.record_price();
            cx.notify();
            return;
        }
        if p.bulk.is_some() && self.market.exchange_login {
            p.phase = Phase::Done;
            self.record_price();
            cx.notify();
            return;
        }
        if let Some(bulk) = &p.bulk {
            p.phase = Phase::Searching;
            let body = trade::exchange_body(&bulk.id, &[p.pay.as_str()], p.status).to_string();
            let rx = self.market.net.request_for(&p.ticket, Api::Exchange, trade::exchange_api(&league), Some(body));
            cx.spawn(async move |this, cx| {
                let answer = dropped(rx.await);
                let _ = this.update(cx, |s, cx| s.on_exchange(generation, answer, cx));
            })
            .detach();
            cx.notify();
            return;
        }
        let Some(q) = &p.query else {
            p.phase = Phase::Waiting;
            return;
        };
        p.phase = Phase::Searching;
        let body = q.search_body(p.listing_filter()).to_string();
        let key = format!("{league}\n{body}");
        if let Some(c) = self.market.searches.get(&key).filter(|c| c.at.elapsed() < SEARCH_CACHE) {
            p.listings = c.listings.clone();
            let cached = c.result.clone();
            self.on_search_result(generation, Ok(cached), cx);
            return;
        }
        let rx = self.market.net.request_for(&p.ticket, Api::Search, trade::search_api(&league), Some(body));
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| {
                let parsed = answer.map_err(|e| e.to_string()).and_then(|t| trade::parse_search(&t));
                if let Ok(r) = &parsed {
                    s.market.searches.retain(|_, c| c.at.elapsed() < SEARCH_CACHE);
                    let found = CachedSearch { at: Instant::now(), result: r.clone(), listings: Vec::new() };
                    s.market.searches.insert(key, found);
                }
                s.on_search_result(generation, parsed, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn on_search_result(&mut self, generation: u64, parsed: Result<SearchResult, String>, cx: &mut Context<Self>) {
        let stale =
            self.market.data_fetched.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > UNKNOWN_LINES_REFRESH);
        let Some(p) = self.price.as_mut().filter(|p| p.generation == generation) else { return };
        match parsed {
            Err(err) => {
                log::info!("price check: {} {} ({}): {err}", p.item.name, p.item.base, p.item.item_class);
                // An item the trade data doesn't list (new to the league, the data from before): the data loads
                // again first, once, and the check starts over with it (the exchange, if it lists the item now).
                if err.starts_with("Unknown item") && stale && !p.refreshed {
                    p.refreshed = true;
                    p.phase = Phase::Waiting;
                    p.query = None;
                    self.ensure_trade_data(true, cx);
                } else {
                    p.phase = Phase::Failed(err);
                }
            }
            Ok(r) => {
                // Nothing to read: none listed, or the listings are still known from the same search.
                let empty = r.ids.is_empty() || !p.listings.is_empty();
                p.result = Some(r);
                if empty {
                    p.phase = Phase::Done;
                    self.record_price();
                } else {
                    self.fetch_listings(cx);
                }
            }
        }
        cx.notify();
    }

    /// Fetches the next page of listings.
    fn fetch_listings(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.price.as_mut() else { return };
        let Some(r) = &p.result else { return };
        let start = p.listings.len();
        let ids: Vec<String> = r.ids.iter().skip(start).take(FETCH_PAGE).cloned().collect();
        if ids.is_empty() {
            p.phase = Phase::Done;
            return;
        }
        p.loading_more = true;
        let generation = p.generation;
        let rx = self.market.net.request_for(&p.ticket, Api::Fetch, trade::fetch_api(&ids, &r.id), None);
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| s.on_fetch(generation, answer, cx));
        })
        .detach();
    }

    fn on_fetch(&mut self, generation: u64, answer: Answer, cx: &mut Context<Self>) {
        let Some(p) = self.price.as_mut().filter(|p| p.generation == generation) else { return };
        p.loading_more = false;
        match answer.map_err(|e| e.to_string()).and_then(|t| trade::parse_fetch(&t)) {
            Ok(mut list) => {
                // The player's own listings: learn their account from a listing of the character they play.
                let me = self.game.character.as_deref().map(str::to_lowercase).unwrap_or_default();
                if self.config.trade.account.is_empty()
                    && !me.is_empty()
                    && let Some(l) =
                        list.iter().find(|l| l.character.as_deref().map(str::to_lowercase) == Some(me.clone()))
                {
                    log::info!("price check: found a listing of the character played; marking its account as yours");
                    self.config.trade.account = l.seller.clone();
                    self.mark_config_dirty();
                }
                let account = self.config.trade.account.to_lowercase();
                for l in &mut list {
                    l.own = (!account.is_empty() && l.seller.to_lowercase() == account)
                        || (!me.is_empty() && l.character.as_deref().map(str::to_lowercase) == Some(me.clone()));
                }
                let Some(p) = self.price.as_mut() else { return };
                let first = p.listings.is_empty();
                p.listings.extend(list);
                p.phase = Phase::Done;
                if first {
                    log::info!("price check: listings in {} ms", p.asked.elapsed().as_millis());
                }
                if let Some(r) = &p.result
                    && let Some(c) = self.market.searches.values_mut().find(|c| c.result.id == r.id)
                {
                    c.listings = p.listings.clone();
                }
                // The listing under the mouse shows beside the window: that window opens ahead, hidden.
                if let Some(slot) = &self.windows.price_side {
                    slot.prepare(cx);
                }
                self.record_price();
            }
            Err(err) if p.listings.is_empty() => p.phase = Phase::Failed(err),
            Err(err) => log::warn!("price check: more listings: {err}"),
        }
        cx.notify();
    }

    pub fn price_more(&mut self, cx: &mut Context<Self>) {
        if self.price.as_ref().is_some_and(|p| !p.loading_more && p.more_to_load()) {
            self.fetch_listings(cx);
            cx.notify();
        }
    }

    fn on_exchange(&mut self, generation: u64, answer: Answer, cx: &mut Context<Self>) {
        let Some(p) = self.price.as_mut().filter(|p| p.generation == generation) else { return };
        // Since the end of 2026 the site lists bulk offers only to players logged in, which Pover never is.
        if let Err(NetError::Status(401 | 403, _)) = &answer {
            log::info!("price check: the exchange needs an account now; poe.ninja's prices instead");
            p.phase = Phase::Done;
            self.market.exchange_login = true;
            self.record_price();
            cx.notify();
            return;
        }
        match answer.map_err(|e| e.to_string()).and_then(|t| trade::parse_exchange(&t)) {
            Ok(r) => {
                p.offers = Some(r);
                p.phase = Phase::Done;
                self.record_price();
            }
            Err(err) => {
                log::info!("price check: {} (exchange): {err}", p.item.name);
                p.phase = Phase::Failed(err);
            }
        }
        cx.notify();
    }

    /// Puts the open check on the History page, or updates its row after another search.
    fn record_price(&mut self) {
        let Some(p) = &self.price else { return };
        let Some(mut r) = p.record(&self.market) else { return };
        r.id = p.history_id;
        r.at = now_ms();
        log::info!("price check: {} {} ({} listed)", r.name, r.value_label(), r.listed);
        let id = self.save_price_record(r);
        if let Some(p) = &mut self.price {
            p.history_id = id;
        }
    }

    /// Sends a whisper from a listing: one click, one chat message.
    pub fn price_whisper(&mut self, text: &str) {
        self.run_chat(text, None);
    }

    /// Unpinned checks close when the cursor moves away; pinned ones only hide while the game is away.
    /// Returns true when the check closed.
    pub(crate) fn price_auto_hide(&mut self, cursor: (i32, i32)) -> bool {
        let Some(p) = &self.price else { return false };
        if self.demo {
            return false;
        }
        let over = |slot: &Option<Slot>, margin: i32| {
            slot.as_ref().and_then(Slot::rect).is_some_and(|r| {
                let (x, y) = (r.x - margin, r.y - margin);
                native::Rect { x, y, w: r.w + 2 * margin, h: r.h + 2 * margin }.contains(cursor.0, cursor.1)
            })
        };
        // The gap between the two windows counts as the side one.
        let hovered = over(&self.windows.price, 0) || over(&self.windows.price_side, SIDE_GAP + 2);
        let (dx, dy) = (cursor.0 - p.cursor.0, cursor.1 - p.cursor.1);
        let moved = dx * dx + dy * dy > PRICE_MOVE_CLOSE * PRICE_MOVE_CLOSE;
        if !p.locked && !hovered && (moved || !self.game.focused) {
            self.close_price();
            return true;
        }
        false
    }

    /// Shows the open check while the game is in front, at the spot the player dragged it to.
    pub(crate) fn update_price_window(&mut self, cx: &mut Context<Self>) {
        let Some(slot) = self.windows.price.clone() else { return };
        let Some(p) = self.price.as_mut() else { return };
        if let Some((x, y)) = slot.user_moved() {
            p.placement = Placement::At { x, y };
        }
        if self.game.focused || self.demo {
            slot.show(p.placement, cx);
        } else {
            slot.hide();
        }
        self.update_price_side(cx);
    }

    /// Shows the listing under the mouse (or the one clicked) in a window of its own beside the price check.
    pub(crate) fn update_price_side(&mut self, cx: &mut Context<Self>) {
        let Some(side) = self.windows.price_side.clone() else { return };
        let listing = self.price.as_ref().and_then(PriceCheck::shown_listing).is_some();
        let beside = self.windows.price.as_ref().and_then(Slot::rect).filter(|_| listing);
        match beside {
            Some(r) if self.game.focused || self.demo => side.show(Placement::SideOf(r), cx),
            _ => side.hide(),
        }
    }

    /// The mouse went on or off a listing, or one was clicked. Going from a row to the next leaves the first before
    /// it enters the second: the side window waits a moment before it closes, so it doesn't blink.
    pub(crate) fn price_listing_shown(&mut self, cx: &mut Context<Self>) {
        if self.price.as_ref().and_then(PriceCheck::shown_listing).is_some() {
            self.update_price_side(cx);
        } else {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(60)).await;
                let _ = this.update(cx, |s, cx| s.update_price_side(cx));
            })
            .detach();
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- poe.ninja

    /// Loads a poe.ninja table when missing or older than 30 minutes.
    pub fn ensure_ninja(&mut self, category: &str, cx: &mut Context<Self>) {
        let league = self.public_league();
        if self.market.tables_league != league {
            self.market.tables.clear();
            self.market.tables_loading.clear();
            self.market.history.clear();
            self.market.history_loading.clear();
            self.market.tables_league = league.clone();
        }
        let fresh = self.market.tables.get(category).is_some_and(|(at, _)| at.elapsed() < NINJA_MAX_AGE);
        if fresh || self.market.tables_loading.contains(category) || self.market.ninja_missing.contains(category) {
            return;
        }
        self.market.tables_loading.insert(category.to_string());
        let rx = self.market.net.request(Api::Ninja, ninja::overview_api(&league, category), None);
        let category = category.to_string();
        let league = league.clone();
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| {
                if s.market.tables_league != league {
                    return; // the league changed meanwhile
                }
                s.market.tables_loading.remove(&category);
                let parsed = answer.map_err(|e| e.to_string()).and_then(|t| ninja::parse_overview(&t, &category));
                // A trade site group poe.ninja may not have: tried once, quietly.
                if ninja::try_group(&category) && !parsed.as_ref().is_ok_and(|o| !o.items.is_empty()) {
                    log::info!("poe.ninja has no prices for {category}");
                    s.market.ninja_missing.insert(category);
                    s.ensure_bulk_ninja(cx);
                    cx.notify();
                    return;
                }
                let lineage = category == ninja::LINEAGE_GEMS;
                match parsed {
                    Ok(o) => {
                        if o.rates.is_some() {
                            s.market.rates = o.rates;
                        }
                        s.market.tables.insert(category, (Instant::now(), o.items));
                        s.market.ninja_error = None;
                        // Not after a failure: the bulk check would ask for the table again at once.
                        s.ensure_bulk_ninja(cx);
                    }
                    Err(err) => s.market.ninja_error = Some(err),
                }
                // A gem's check waited for these: poe.ninja's price, or the trade site when it isn't a lineage gem
                // (or the prices failed).
                let waiting = s.price.as_ref().is_some_and(|p| p.phase == Phase::Waiting && p.item.rarity == "Gem");
                if lineage && waiting && s.prepare_price(cx) {
                    s.price_start(cx);
                } else if lineage && waiting && s.market.data.is_none() {
                    s.ensure_trade_data(false, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Loads poe.ninja's tablet prices when missing, older than 30 minutes or another league's (the Tablets builder
    /// opened). The league comes from the trade data, so that loads first.
    pub fn ensure_tablet_prices(&mut self, cx: &mut Context<Self>) {
        if !self.config.trade.enabled {
            return;
        }
        if self.demo {
            // Sample prices: a demo asks no site.
            let price =
                |rarity: &str, divine| TabletPrice { base: "Delirium Tablet".into(), rarity: rarity.into(), divine };
            self.market.tablets = vec![price("normal", 0.2288), price("magic", 0.2314), price("rare", 1.25)];
            self.market.rates = self.market.rates.or(Some(Rates { exalted: 349.7, chaos: 21.6 }));
            return;
        }
        self.market.tablets_wanted = true;
        if self.market.data.is_none() {
            self.ensure_trade_data(false, cx);
            return;
        }
        let league = self.public_league();
        match &self.market.tablets_asked {
            Some((asked, at)) if *asked == league && at.elapsed() < NINJA_MAX_AGE => return,
            Some((asked, _)) if *asked == league => {}
            _ => self.market.tablets.clear(),
        }
        self.market.tablets_asked = Some((league.clone(), Instant::now()));
        let rx = self.market.net.request(Api::Ninja, ninja::tablets_api(&league), None);
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| {
                if s.market.tablets_asked.as_ref().is_none_or(|(asked, _)| *asked != league) {
                    return; // the league changed meanwhile
                }
                match answer.map_err(|e| e.to_string()).and_then(|t| ninja::parse_tablets(&t)) {
                    Ok((prices, rates)) => {
                        s.market.tablets = prices;
                        s.market.rates = rates.or(s.market.rates);
                    }
                    Err(err) => log::warn!("tablet prices: {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The Economy page opened: league list and every price table.
    pub fn economy_open(&mut self, cx: &mut Context<Self>) {
        if !self.config.trade.enabled {
            return;
        }
        self.ensure_trade_data(false, cx);
        self.ensure_all_ninja(cx);
    }

    /// The player picked a league ("" = automatic).
    pub fn set_trade_league(&mut self, league: String, cx: &mut Context<Self>) {
        self.config.trade.league = league;
        self.config_changed(cx);
        self.reload_ninja_for_league(cx);
        if self.market.tablets_wanted {
            self.ensure_tablet_prices(cx);
        }
    }

    /// Tables already shown were for another league: load them for the current one.
    fn reload_ninja_for_league(&mut self, cx: &mut Context<Self>) {
        let shown = !self.market.tables.is_empty() || !self.market.tables_loading.is_empty();
        if shown && self.market.tables_league != self.public_league() {
            self.ensure_all_ninja(cx);
        }
    }

    pub fn ensure_all_ninja(&mut self, cx: &mut Context<Self>) {
        for cat in self.market.ninja_to_load() {
            self.ensure_ninja(&cat, cx);
        }
    }

    /// poe.ninja's price for the open bulk check: the tables of its item's trade site group, then, when they don't
    /// have it, every table (once per check). Called again as each table arrives.
    fn ensure_bulk_ninja(&mut self, cx: &mut Context<Self>) {
        let Some(bulk) = self.price.as_ref().filter(|p| !p.ninja_everywhere).and_then(|p| p.bulk.clone()) else {
            return;
        };
        for cat in ninja_categories_for(&bulk.group) {
            self.ensure_ninja(&cat, cx);
        }
        if ninja_elsewhere(&self.market.tables, &self.market.ninja_missing, &bulk) {
            log::info!("price check: {} is not in poe.ninja's {}, loading its other tables", bulk.text, bulk.group);
            if let Some(p) = self.price.as_mut() {
                p.ninja_everywhere = true;
            }
            self.ensure_all_ninja(cx);
        }
    }

    /// Drops every table and loads them again.
    pub fn refresh_ninja(&mut self, cx: &mut Context<Self>) {
        self.market.tables.clear();
        self.market.history.clear();
        self.ensure_all_ninja(cx);
        cx.notify();
    }

    pub fn ensure_history(&mut self, category: &str, details_id: &str, cx: &mut Context<Self>) {
        if details_id.is_empty()
            || self.market.history.contains_key(details_id)
            || self.market.history_loading.contains(details_id)
        {
            return;
        }
        self.market.history_loading.insert(details_id.to_string());
        let league = self.public_league();
        let url = ninja::details_api(&league, category, details_id);
        let rx = self.market.net.request(Api::Ninja, url, None);
        let id = details_id.to_string();
        cx.spawn(async move |this, cx| {
            let answer = dropped(rx.await);
            let _ = this.update(cx, |s, cx| {
                if s.market.tables_league != league {
                    return;
                }
                s.market.history_loading.remove(&id);
                let parsed = answer.map_err(|e| e.to_string()).and_then(|t| ninja::parse_details(&t));
                s.market.history.insert(id, parsed);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_favorite_price(&mut self, id: &str, cx: &mut Context<Self>) {
        let favs = &mut self.config.economy.favorites;
        if let Some(i) = favs.iter().position(|f| f == id) {
            favs.remove(i);
        } else {
            favs.push(id.to_string());
        }
        self.config_changed(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(ids: &[&str]) -> (Instant, Vec<NinjaItem>) {
        let item = |id: &&str| NinjaItem {
            id: id.to_string(),
            name: id.to_string(),
            category: String::new(),
            details_id: id.to_string(),
            image: None,
            divine: 1.0,
            volume: 0.0,
            change: None,
            spark: Vec::new(),
        };
        (Instant::now(), ids.iter().map(item).collect())
    }

    /// The trade site's Ritual group holds An Audience with the King, which poe.ninja lists under Fragments.
    #[test]
    fn bulk_item_poe_ninja_files_elsewhere() {
        let king = ExchangeItem {
            id: "an-audience-with-the-king".into(),
            text: "An Audience with the King".into(),
            group: "Ritual".into(),
            image: None,
        };
        let mut tables = HashMap::new();
        let mut missing = HashSet::new();
        tables.insert("Currency".to_string(), table(&["exalted"]));
        // Its group's table not in yet: wait for it.
        assert!(!ninja_elsewhere(&tables, &missing, &king));
        // In, without it: every table.
        tables.insert("Ritual".to_string(), table(&["omen-of-light"]));
        assert!(ninja_elsewhere(&tables, &missing, &king));
        // Found in another one.
        tables.insert("Fragments".to_string(), table(&["an-audience-with-the-king"]));
        assert!(!ninja_elsewhere(&tables, &missing, &king));
        // A group poe.ninja has no table for (normal waystones): every table too.
        let waystone =
            ExchangeItem { id: "waystone-1".into(), text: "".into(), group: "Waystones".into(), image: None };
        assert!(!ninja_elsewhere(&tables, &missing, &waystone));
        missing.insert("Waystones".to_string());
        assert!(ninja_elsewhere(&tables, &missing, &waystone));
        // The trade site's Vaal group is poe.ninja's soul cores and idols: both tables first.
        let core = ExchangeItem { id: "soul-core-x".into(), text: "".into(), group: "Vaal".into(), image: None };
        tables.insert("SoulCores".to_string(), table(&["soul-core-x"]));
        assert!(!ninja_elsewhere(&tables, &missing, &core));
        let orb = ExchangeItem { id: "architects-orb".into(), ..core };
        assert!(!ninja_elsewhere(&tables, &missing, &orb));
        tables.insert("Idols".to_string(), table(&[]));
        assert!(ninja_elsewhere(&tables, &missing, &orb));
    }
}
