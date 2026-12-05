//! Finds the Path of Exile 2 `Client.txt` by looking at the usual install folders (GGG standalone, Steam, Epic).
//! Disk only: the game process is never queried.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use regex::Regex;

const LOG_NAMES: [&str; 3] = ["LatestClient.txt", "Client.txt", "KakaoClient.txt"];

#[derive(Debug, Clone)]
pub struct LogCandidate {
    pub file: PathBuf,
    pub modified: SystemTime,
    pub size: u64,
}

fn drives() -> Vec<PathBuf> {
    (b'C'..=b'Z').map(|c| PathBuf::from(format!("{}:\\", c as char))).filter(|d| d.exists()).collect()
}

static VDF_PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).unwrap());

fn steam_libraries(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut roots = BTreeSet::new();
    let mut candidates = vec![PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"C:\Program Files\Steam")];
    for d in drives {
        candidates.push(d.join("Steam"));
        candidates.push(d.join("SteamLibrary"));
    }
    for root in candidates {
        if root.join("steamapps").exists() {
            roots.insert(root.clone());
        }
        if let Ok(text) = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")) {
            for m in VDF_PATH.captures_iter(&text) {
                roots.insert(PathBuf::from(m[1].replace("\\\\", "\\")));
            }
        }
    }
    roots.into_iter().collect()
}

/// Folders where the game may be installed.
pub fn game_folders() -> Vec<PathBuf> {
    let drives = drives();
    let mut folders = Vec::new();
    for lib in steam_libraries(&drives) {
        folders.push(lib.join("steamapps").join("common").join("Path of Exile 2"));
    }
    for d in &drives {
        folders.push(d.join("Program Files (x86)").join("Grinding Gear Games").join("Path of Exile 2"));
        folders.push(d.join("Program Files").join("Grinding Gear Games").join("Path of Exile 2"));
        folders.push(d.join("Grinding Gear Games").join("Path of Exile 2"));
        folders.push(d.join("Games").join("Path of Exile 2"));
        folders.push(d.join("Program Files").join("Epic Games").join("PathOfExile2"));
        folders.push(d.join("Epic Games").join("PathOfExile2"));
    }
    let mut seen = BTreeSet::new();
    folders.retain(|f| seen.insert(f.clone()));
    folders
}

/// Log files found, most recently modified first.
pub fn find_client_logs() -> Vec<LogCandidate> {
    let mut found = Vec::new();
    for folder in game_folders() {
        for name in LOG_NAMES {
            let file = folder.join("logs").join(name);
            if let Ok(meta) = std::fs::metadata(&file)
                && meta.is_file()
            {
                found.push(LogCandidate {
                    file,
                    modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                    size: meta.len(),
                });
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.modified));
    found
}

/// The log to follow: the one the player chose (if it exists), else the newest one found.
pub fn resolve_log_file(manual: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = manual
        && p.is_file()
    {
        return Some(p.to_path_buf());
    }
    find_client_logs().into_iter().next().map(|c| c.file)
}
