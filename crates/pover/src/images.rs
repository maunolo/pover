//! Pictures of currency and item bases: downloaded once into the cache folder (`cache/images`), then shown from
//! there. Currency pictures come from the official image server, at the addresses the trade site lists; item art
//! from poe2db's (`pover_core::craft::KindDef::art`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use pover_core::craft;
use pover_core::trade_data::TradeData;

use crate::state::Pover;

const OFFICIAL: &str = "https://web.poecdn.com";
const POE2DB: &str = "https://cdn.poe2db.tw/image/";

/// The address of a picture the trade site lists ("/gen/image/…png").
fn official(image: &str) -> Option<String> {
    let url = if image.starts_with('/') { format!("{OFFICIAL}{image}") } else { image.to_string() };
    url.starts_with("https://").then_some(url)
}

/// A picture to show.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Picture {
    /// A currency item, essence, omen or abyssal bone, by its English name.
    Currency(String),
    /// An item base's art, by its path on poe2db's image server.
    Art(String),
}

pub struct Images {
    dir: PathBuf,
    /// Address → file, once on disk.
    ready: HashMap<String, PathBuf>,
    loading: HashSet<String>,
    /// Addresses that failed: tried again the next time Pover starts.
    failed: HashSet<String>,
    /// Currency name → address, from the trade site's list it was read from.
    currency: Option<(Arc<TradeData>, HashMap<String, String>)>,
}

impl Images {
    pub fn new(cache_dir: &Path) -> Self {
        Self {
            dir: cache_dir.join("images"),
            ready: HashMap::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
            currency: None,
        }
    }

    fn url(&mut self, picture: &Picture, data: Option<&Arc<TradeData>>) -> Option<String> {
        match picture {
            Picture::Art(path) => Some(format!("{POE2DB}{path}")),
            Picture::Currency(name) => {
                // The trade site's list when Pover has it (the newest), else the one kept with the pools.
                if let Some(data) = data
                    && self.currency.as_ref().is_none_or(|(d, _)| !Arc::ptr_eq(d, data))
                {
                    let names = data
                        .exchange
                        .iter()
                        .filter_map(|e| Some((e.text.clone(), official(e.image.as_deref()?)?)))
                        .collect();
                    self.currency = Some((data.clone(), names));
                }
                let live = self.currency.as_ref().and_then(|(_, names)| names.get(name).cloned());
                live.or_else(|| official(craft::data().pictures.get(name)?))
            }
        }
    }

    /// The file a picture is kept in: named by its address.
    fn file(&self, url: &str) -> PathBuf {
        // FNV-1a: stable across runs and versions, unlike the standard hasher.
        let hash =
            url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let ext = url.rsplit('/').next().and_then(|name| name.rsplit_once('.')).map(|(_, e)| e).unwrap_or("img");
        let ext = if ext.len() <= 4 && ext.chars().all(|c| c.is_ascii_alphanumeric()) { ext } else { "img" };
        self.dir.join(format!("{hash:016x}.{ext}"))
    }
}

impl Pover {
    /// The files of these pictures that are on disk. The others start downloading (once each), and the windows
    /// redraw as each one arrives.
    pub fn pictures(&mut self, wanted: &[Picture], cx: &mut Context<Self>) -> HashMap<Picture, PathBuf> {
        let data = self.market.data.clone();
        let mut out = HashMap::new();
        for picture in wanted {
            let images = &mut self.market.images;
            let Some(url) = images.url(picture, data.as_ref()) else { continue };
            if let Some(file) = images.ready.get(&url) {
                out.insert(picture.clone(), file.clone());
                continue;
            }
            if images.loading.contains(&url) || images.failed.contains(&url) {
                continue;
            }
            let file = images.file(&url);
            if file.is_file() {
                images.ready.insert(url, file.clone());
                out.insert(picture.clone(), file);
                continue;
            }
            images.loading.insert(url.clone());
            let rx = self.market.net.download(url.clone(), file.clone());
            cx.spawn(async move |this, cx| {
                let answer = rx.await;
                let _ = this.update(cx, |s, cx| {
                    let images = &mut s.market.images;
                    images.loading.remove(&url);
                    match answer {
                        Ok(Ok(_)) => {
                            images.ready.insert(url, file);
                            cx.notify();
                        }
                        Ok(Err(err)) => {
                            log::warn!("picture {url}: {err}");
                            images.failed.insert(url);
                        }
                        Err(_) => {
                            images.failed.insert(url);
                        }
                    }
                });
            })
            .detach();
        }
        out
    }
}
