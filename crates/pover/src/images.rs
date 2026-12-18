//! Pictures of currency and item bases: downloaded once into the cache folder (`cache/images`), then shown from
//! there. Currency pictures come from the official image server, at the addresses the trade site lists; item art
//! from poe2db's (`pover_core::craft::KindDef::art`).
//!
//! GPUI keeps every picture it has drawn decoded, at its full size, for as long as Pover runs. Menus and lists show
//! pictures small (18 to 48 pixels) but many of them, so they get a copy made once at most [`SMALL_SIDE`] pixels on
//! a side (`cache/images/small`): a base's art is then about 20 KB in memory instead of 300.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::Context;
use pover_core::craft;
use pover_core::trade_data::TradeData;

use crate::state::Pover;

const OFFICIAL: &str = "https://web.poecdn.com";
/// The longest side of a small picture's copy: enough for 48 pixels at 200% scale.
const SMALL_SIDE: u32 = 96;
const POE2DB: &str = "https://cdn.poe2db.tw/image/";

/// The address of a picture the trade site lists ("/gen/image/…png").
/// Items the trade site lists without a picture (they can't be traded on the exchange): their art on poe2db.
const UNLISTED: [(&str, &str); 2] = [
    ("Albino Rhoa Feather", "Art/2DItems/Currency/CurrencyRhoaFeather.webp"),
    ("Exotic Coinage", "Art/2DItems/Currency/Expedition/BarterRefreshCurrency.webp"),
];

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
    /// A picture at this address (poe.ninja's own, for an item the trade site has none of).
    Url(String),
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
    /// Picture file → the file to show it small from (itself when it is small already).
    small: HashMap<PathBuf, PathBuf>,
    /// Pictures whose small copy is being made.
    shrinking: HashSet<PathBuf>,
}

impl Images {
    pub fn new(cache_dir: &Path) -> Self {
        Self {
            dir: cache_dir.join("images"),
            ready: HashMap::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
            currency: None,
            small: HashMap::new(),
            shrinking: HashSet::new(),
        }
    }

    fn url(&mut self, picture: &Picture, data: Option<&Arc<TradeData>>) -> Option<String> {
        match picture {
            Picture::Art(path) => Some(format!("{POE2DB}{path}")),
            Picture::Url(url) => url.starts_with("https://").then(|| url.clone()),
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
                    .or_else(|| UNLISTED.iter().find(|(n, _)| n == name).map(|(_, path)| format!("{POE2DB}{path}")))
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

/// The file the small copy of `file` is kept in.
fn small_file(file: &Path) -> PathBuf {
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    file.with_file_name("small").join(format!("{stem}.png"))
}

/// Makes the small copy of a picture, if it is larger than [`SMALL_SIDE`]: the file to show it small from.
fn shrink(file: &Path) -> anyhow::Result<PathBuf> {
    let reader = || image::ImageReader::open(file)?.with_guessed_format();
    let (w, h) = reader()?.into_dimensions()?;
    if w.max(h) <= SMALL_SIDE {
        return Ok(file.to_path_buf());
    }
    let small = reader()?.decode()?.thumbnail(SMALL_SIDE, SMALL_SIDE);
    let out = small_file(file);
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Written aside, then renamed: a copy cut short is never shown.
    let part = out.with_extension("part");
    small.save_with_format(&part, image::ImageFormat::Png)?;
    std::fs::rename(&part, &out)?;
    Ok(out)
}

impl Pover {
    /// A currency's picture, or `fallback` (an address) when the trade site's list has none for that name.
    pub fn currency_picture(&mut self, name: &str, fallback: Option<&str>) -> Picture {
        let picture = Picture::Currency(name.to_string());
        let data = self.market.data.clone();
        match (self.market.images.url(&picture, data.as_ref()), fallback) {
            (None, Some(url)) => Picture::Url(url.to_string()),
            _ => picture,
        }
    }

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

    /// Like [`Self::pictures`], for pictures shown small (menus, lists, slots): their small copies. A copy not made
    /// yet is made in the background, and the windows redraw when it's there.
    pub fn small_pictures(&mut self, wanted: &[Picture], cx: &mut Context<Self>) -> HashMap<Picture, PathBuf> {
        let full = self.pictures(wanted, cx);
        let mut out = HashMap::new();
        for (picture, file) in full {
            let images = &mut self.market.images;
            if let Some(small) = images.small.get(&file) {
                out.insert(picture, small.clone());
                continue;
            }
            if images.shrinking.contains(&file) {
                continue;
            }
            let made = small_file(&file);
            if made.is_file() {
                images.small.insert(file, made.clone());
                out.insert(picture, made);
                continue;
            }
            images.shrinking.insert(file.clone());
            cx.spawn(async move |this, cx| {
                let source = file.clone();
                let result = cx.background_executor().spawn(async move { shrink(&source) }).await;
                let _ = this.update(cx, |s, cx| {
                    let images = &mut s.market.images;
                    images.shrinking.remove(&file);
                    let show = result.unwrap_or_else(|err| {
                        // Shown from the picture itself, as before.
                        log::warn!("small copy of {}: {err}", file.display());
                        file.clone()
                    });
                    images.small.insert(file, show);
                    cx.notify();
                });
            })
            .detach();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_pictures_get_a_small_copy() {
        let dir = std::env::temp_dir().join(format!("pover-small-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tall = dir.join("0011223344556677.png");
        image::RgbaImage::new(212, 420).save(&tall).unwrap();
        let small = shrink(&tall).unwrap();
        assert_eq!(small, dir.join("small").join("0011223344556677.png"));
        let (w, h) = image::ImageReader::open(&small).unwrap().into_dimensions().unwrap();
        assert_eq!((w.max(h), h > w), (SMALL_SIDE, true));
        // A picture small already is shown as it is.
        let icon = dir.join("8899aabbccddeeff.png");
        image::RgbaImage::new(64, 64).save(&icon).unwrap();
        assert_eq!(shrink(&icon).unwrap(), icon);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
