//! The player's characters on pathofexile.com, read with Path of Building's sign-in and imported into their
//! builds the way PoB imports them, so the build PoB has saved is the one Pover shows.
//!
//! PoB keeps its sign-in (Import/Export Build › Authorize) in its `Settings.xml`. Pover uses it as it is and, once
//! it has expired, renews it and saves the renewed one back, so PoB stays signed in too. Renewing waits until PoB
//! is closed: PoB would save its old sign-in over the new one when it closes. The tokens go to pathofexile.com
//! only, never to the log.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::channel::oneshot;
use gpui::Context;
use pover_core::pob::{Imported, Request, Selection};
use pover_core::pob_account::{self as account, Character, Login};
use pover_core::tr;

use super::Pob;
use crate::state::Pover;
use crate::win32::shell;

/// A generic client name, as for the trade site.
const USER_AGENT: &str = concat!("poe2-overlay/", env!("CARGO_PKG_VERSION"));

/// One request to pathofexile.com at a time: two renewals at once would spend the same refresh token.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
/// pathofexile.com asked to wait until then.
static WAIT_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Debug, Clone, PartialEq)]
pub enum AccountError {
    /// PoB isn't signed in to pathofexile.com.
    NoLogin,
    /// PoB's sign-in was refused (expired or revoked).
    SignInAgain,
    /// The sign-in needs renewing while PoB is open.
    PobOpen,
    /// Too many requests: retry after this many seconds.
    Busy(u64),
    NotFound,
    Status(u16),
    Failed(String),
}

impl AccountError {
    pub fn message(&self) -> String {
        match self {
            Self::NoLogin => tr!(
                "Path of Building isn't signed in to pathofexile.com: sign in there once (Import/Export Build › Authorize), then try again"
            )
            .to_string(),
            Self::SignInAgain => tr!(
                "Path of Building's sign-in to pathofexile.com has expired: sign in there again (Import/Export Build › Authorize), then try again"
            )
            .to_string(),
            Self::PobOpen => tr!(
                "Path of Building's sign-in to pathofexile.com needs renewing, which waits until Path of Building is closed: close it and try again"
            )
            .to_string(),
            Self::Busy(s) => tr!("Too many requests: try again in {}s", s),
            Self::NotFound => tr!("pathofexile.com doesn't have this character anymore").to_string(),
            Self::Status(code) => tr!("pathofexile.com answered {}", code),
            Self::Failed(e) => tr!("No answer: {}", e),
        }
    }
}

/// Where PoB is and where it keeps its settings.
#[derive(Debug, Clone)]
pub struct PobPlace {
    pub dir: PathBuf,
    pub settings: PathBuf,
}

impl PobPlace {
    /// PoB is running (any program in its folder but its updater and uninstaller).
    pub fn open(&self) -> bool {
        let names: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| {
                let n = n.to_lowercase();
                n.ends_with(".exe") && n != "update.exe" && n != "uninstall.exe"
            })
            .collect();
        shell::running(&names)
    }
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Writes a file whole: to a temporary name first, then in place of the old one.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = path.as_os_str().to_owned();
    part.push(".pover-part");
    let part = PathBuf::from(part);
    std::fs::write(&part, text)?;
    std::fs::rename(&part, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

fn busy() -> Result<(), AccountError> {
    let until = *WAIT_UNTIL.lock().unwrap_or_else(|e| e.into_inner());
    match until.map(|t| t.saturating_duration_since(Instant::now())) {
        Some(wait) if !wait.is_zero() => Err(AccountError::Busy(wait.as_secs() + 1)),
        _ => Ok(()),
    }
}

fn wait(response: &ureq::http::Response<ureq::Body>) -> AccountError {
    let secs = response
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(60);
    *WAIT_UNTIL.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_secs(secs));
    AccountError::Busy(secs)
}

fn body(response: &mut ureq::http::Response<ureq::Body>) -> Result<String, AccountError> {
    response
        .body_mut()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| AccountError::Failed(e.to_string()))
}

/// PoB's sign-in, renewed first when it has expired (or `renew`, when pathofexile.com refused it).
fn login(agent: &ureq::Agent, place: &PobPlace, renew: bool) -> Result<Login, AccountError> {
    let settings = std::fs::read_to_string(&place.settings).map_err(|_| AccountError::NoLogin)?;
    let login = account::read_login(&settings).ok_or(AccountError::NoLogin)?;
    if !renew && login.fresh(now()) {
        return Ok(login);
    }
    if login.refresh.is_empty() {
        return Err(AccountError::SignInAgain);
    }
    if place.open() {
        return Err(AccountError::PobOpen);
    }
    let asked = now();
    let mut response = agent
        .post(account::TOKEN_URL)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(account::refresh_form(&login).as_str())
        .map_err(|e| AccountError::Failed(e.to_string()))?;
    let status = response.status().as_u16();
    if status == 429 {
        return Err(wait(&response));
    }
    if matches!(status, 400 | 401 | 403) {
        log::info!("pathofexile.com refused Path of Building's sign-in ({status})");
        return Err(AccountError::SignInAgain);
    }
    if !(200..300).contains(&status) {
        return Err(AccountError::Status(status));
    }
    let renewed = account::refreshed(&body(&mut response)?, &login, asked).ok_or(AccountError::SignInAgain)?;
    // Saved for PoB at once: the old refresh token may already be spent. Read again, as PoB may have saved since.
    let settings = std::fs::read_to_string(&place.settings).unwrap_or(settings);
    match account::write_login(&settings, &renewed) {
        Some(text) => match write_whole(&place.settings, &text) {
            Ok(()) => log::info!("Path of Building's sign-in renewed and saved"),
            Err(e) => log::warn!("Could not save Path of Building's renewed sign-in: {e}"),
        },
        None => log::warn!("Could not save Path of Building's renewed sign-in: no <Accounts> in its settings"),
    }
    Ok(renewed)
}

/// A page of pathofexile.com's API, with PoB's sign-in.
fn get(place: &PobPlace, url: &str) -> Result<String, AccountError> {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    busy()?;
    // The benchmark never reaches the network.
    #[cfg(debug_assertions)]
    if crate::bench::offline() {
        return Err(AccountError::Failed("benchmark: offline".into()));
    }
    let agent = agent();
    let mut login = login(&agent, place, false)?;
    let mut renewed = false;
    loop {
        let mut response = agent
            .get(url)
            .header("Authorization", &format!("Bearer {}", login.token))
            .header("Accept", "application/json")
            .call()
            .map_err(|e| AccountError::Failed(e.to_string()))?;
        match response.status().as_u16() {
            200..=299 => return body(&mut response),
            401 if !renewed => {
                renewed = true;
                login = self::login(&agent, place, true)?;
            }
            401 => return Err(AccountError::SignInAgain),
            404 => return Err(AccountError::NotFound),
            429 => return Err(wait(&response)),
            status => return Err(AccountError::Status(status)),
        }
    }
}

/// The characters of the account PoB is signed in to.
pub fn list_characters(place: &PobPlace) -> Result<Vec<Character>, AccountError> {
    account::characters(&get(place, account::CHARACTERS_URL)?).map_err(AccountError::Failed)
}

/// One character, whole: passive tree, jewels, items and skills.
pub fn fetch_character(place: &PobPlace, name: &str) -> Result<serde_json::Value, AccountError> {
    account::character(&get(place, &account::character_url(name))?).map_err(AccountError::Failed)
}

/// Runs `f` on a thread of its own.
fn off_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
    let (tx, rx) = oneshot::channel();
    let spawned = thread::Builder::new().name("pob-account".into()).spawn(move || {
        let _ = tx.send(f());
    });
    if let Err(e) = spawned {
        log::error!("pob-account thread: {e}");
    }
    rx
}

/// The characters, with PoB's names for their classes.
async fn characters(place: PobPlace, client: Option<Pob>) -> Result<Vec<Character>, String> {
    let mut list = off_thread(move || list_characters(&place))
        .await
        .map_err(|_| tr!("request dropped").to_string())?
        .map_err(|e| e.message())?;
    if list.is_empty() {
        return Err(tr!("The account Path of Building is signed in to has no characters").to_string());
    }
    if let Some(client) = client {
        let mut names: Vec<String> = list.iter().map(|c| c.class.clone()).collect();
        names.sort();
        names.dedup();
        if let Ok(classes) = client.get::<HashMap<String, String>>(Request::Classes { names }).await {
            for c in &mut list {
                if let Some(name) = classes.get(&c.class) {
                    c.class = name.clone();
                }
            }
        }
    }
    Ok(list)
}

/// The account's characters, and a character imported into its build.
#[derive(Debug, Default)]
pub struct Characters {
    /// The account's characters (PoB's class names), once listed.
    pub list: Option<Vec<Character>>,
    pub listing: bool,
    /// The character being imported.
    pub importing: Option<String>,
    pub error: Option<String>,
    /// The last import: the build saved, and whether PoB was open (it keeps the build it has loaded).
    pub saved: Option<(String, bool)>,
}

/// Which character to import.
enum Who {
    Name(String),
    /// The character a build was imported from (PoB keeps its name's hash).
    Hash(String),
}

impl Pover {
    fn pob_place(&self) -> Option<PobPlace> {
        let dir = self.pob.install.as_ref()?.dir.clone();
        let settings = shell::documents()?.join(pover_core::pob::USER_FOLDER).join("Settings.xml");
        Some(PobPlace { dir, settings })
    }

    /// Lists the account's characters; `again` asks pathofexile.com again.
    pub fn pob_characters(&mut self, again: bool, cx: &mut Context<Self>) {
        let c = &self.pob.characters;
        if c.listing || c.importing.is_some() || (c.list.is_some() && !again) {
            return;
        }
        let Some(place) = self.pob_place() else { return };
        let client = self.pob.client.clone();
        self.pob.characters.listing = true;
        self.pob.characters.error = None;
        cx.spawn(async move |this, cx| {
            let list = characters(place, client).await;
            let _ = this.update(cx, |s, cx| {
                let c = &mut s.pob.characters;
                c.listing = false;
                match list {
                    Ok(list) => c.list = Some(list),
                    Err(e) => c.error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Imports a character into its build: the build shown when it is that character's, else the character's own
    /// build in PoB's builds folder (new the first time).
    pub fn pob_import_character(&mut self, name: String, cx: &mut Context<Self>) {
        self.pob_import(Who::Name(name), cx);
    }

    /// The build shown, imported again from its character.
    pub fn pob_update_character(&mut self, cx: &mut Context<Self>) {
        if let Some(hash) = self.pob.character_hash.clone() {
            self.pob_import(Who::Hash(hash), cx);
        }
    }

    fn pob_import(&mut self, who: Who, cx: &mut Context<Self>) {
        let c = &self.pob.characters;
        if c.listing || c.importing.is_some() {
            return;
        }
        let Some(place) = self.pob_place() else { return };
        let client = self.pob.client.clone();
        let known = self.pob.characters.list.clone();
        self.pob.characters.importing = Some(match &who {
            Who::Name(name) => name.clone(),
            Who::Hash(_) => String::new(),
        });
        self.pob.characters.error = None;
        self.pob.characters.saved = None;
        cx.spawn(async move |this, cx| {
            let name = match who {
                Who::Name(name) => Ok(name),
                Who::Hash(hash) => {
                    let list = match known {
                        Some(list) => Ok(list),
                        None => characters(place.clone(), client).await,
                    };
                    list.and_then(|list| {
                        let found =
                            list.iter().find(|c| account::character_hash(&c.name) == hash).map(|c| c.name.clone());
                        let _ = this.update(cx, |s, _| {
                            s.pob.characters.list.get_or_insert(list);
                        });
                        found.ok_or_else(|| {
                            tr!("This build's character isn't on the account Path of Building is signed in to")
                                .to_string()
                        })
                    })
                }
            };
            let got = match name {
                Ok(name) => {
                    let asked = name.clone();
                    let character = off_thread(move || fetch_character(&place, &asked))
                        .await
                        .map_err(|_| tr!("request dropped").to_string())
                        .and_then(|r| r.map_err(|e| e.message()));
                    character.map(|c| (name, c))
                }
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |s, cx| s.pob_import_got(got, cx));
        })
        .detach();
        cx.notify();
    }

    fn pob_import_failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.pob.characters.importing = None;
        self.pob.characters.error = Some(error);
        cx.notify();
    }

    /// Where a character's import is saved: the build shown when it is that character's, else the character's own
    /// build file. With the build's XML when there is one, and whether it is the build shown.
    fn pob_import_target(&self, name: &str) -> Result<(PathBuf, Option<String>, bool), String> {
        let hash = account::character_hash(name);
        if let Some(path) = self.config.pob.build.clone()
            && self.pob.character_hash.as_deref() == Some(hash.as_str())
        {
            let xml = std::fs::read_to_string(&path).map_err(|e| tr!("Could not read the build: {}", e))?;
            return Ok((path, Some(xml), true));
        }
        let dir =
            self.pob.builds_dir.clone().ok_or_else(|| tr!("Path of Building's builds folder not found").to_string())?;
        let base = account::file_name(name);
        for n in 1..100 {
            let path = dir.join(if n == 1 { format!("{base}.xml") } else { format!("{base} ({n}).xml") });
            match std::fs::read_to_string(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((path, None, false)),
                Err(e) => return Err(tr!("Could not read the build: {}", e)),
                // That character's build: imported into again.
                Ok(xml) if account::build_character(&xml).as_deref() == Some(hash.as_str()) => {
                    return Ok((path, Some(xml), false));
                }
                // Another build of the same name: left alone.
                Ok(_) => {}
            }
        }
        Err(tr!("Path of Building's builds folder not found").to_string())
    }

    /// The character downloaded: imported by PoB into its build, saved, and loaded.
    fn pob_import_got(&mut self, got: Result<(String, serde_json::Value), String>, cx: &mut Context<Self>) {
        let (name, character) = match got {
            Ok(got) => got,
            Err(e) => return self.pob_import_failed(e, cx),
        };
        self.pob.characters.importing = Some(name.clone());
        let Some(client) = self.pob.client.clone() else {
            return self.pob_import_failed(tr!("Path of Building stopped").to_string(), cx);
        };
        let (path, xml, shown) = match self.pob_import_target(&name) {
            Ok(target) => target,
            Err(e) => return self.pob_import_failed(e, cx),
        };
        // Into the sets and main skill shown, which PoB saves as its own picks.
        let selection =
            if shown { Selection { boss: None, ..self.config.pob.selection.clone() } } else { Selection::default() };
        let build_name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let open = self.pob_place().is_some_and(|p| p.open());
        // The worker's build is replaced meanwhile: nothing else is calculated until the import is loaded.
        self.pob.generation += 1;
        self.pob.busy = true;
        cx.spawn(async move |this, cx| {
            let answer = client.get::<Imported>(Request::Import { xml, name: build_name, character, selection }).await;
            let _ = this.update(cx, |s, cx| {
                s.pob.busy = false;
                let saved = answer.and_then(|imported| {
                    write_whole(&path, &account::crlf(&imported.xml))
                        .map_err(|e| tr!("Could not save the build: {}", e))
                });
                if let Err(e) = saved {
                    return s.pob_import_failed(e, cx);
                }
                log::info!("Character imported and saved by Path of Building");
                let c = &mut s.pob.characters;
                c.importing = None;
                c.saved = Some((path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), open));
                if shown {
                    // The build has the picks now.
                    let boss = s.config.pob.selection.boss;
                    s.config.pob.selection = Selection { boss, ..Default::default() };
                }
                s.pob_list_builds();
                s.pob_load_file(path, cx);
            });
        })
        .detach();
        cx.notify();
    }
}
