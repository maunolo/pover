//! Path of Building (PoE2): finding the player's install and their builds, and the messages Pover's PoB worker
//! answers. Pover runs the player's own PoB, headless, to calculate their build: the main skill's hit damage on
//! maps, its DPS against bosses, and what an item would change.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// The folder PoB's installer uses, under `%APPDATA%`.
pub const FOLDER_NAME: &str = "Path of Building Community (PoE2)";
/// PoB's folder under Documents: its settings and, by default, the builds.
pub const USER_FOLDER: &str = "Path of Building (PoE2)";

/// A Path of Building (PoE2) install Pover can run.
#[derive(Debug, Clone, PartialEq)]
pub struct Install {
    pub dir: PathBuf,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InstallError {
    /// No `Launch.lua` or `lua51.dll`: not a PoB folder.
    NotPob,
    /// Path of Building for Path of Exile 1.
    Poe1,
}

/// Checks that `dir` holds Path of Building for PoE2 and reads its version.
pub fn check_install(dir: &Path) -> Result<Install, InstallError> {
    let launch = std::fs::read_to_string(dir.join("Launch.lua")).map_err(|_| InstallError::NotPob)?;
    if !dir.join("lua51.dll").is_file() || !dir.join("Modules").join("Main.lua").is_file() {
        return Err(InstallError::NotPob);
    }
    if !launch.contains("(PoE2)") {
        return Err(InstallError::Poe1);
    }
    let manifest = std::fs::read_to_string(dir.join("manifest.xml")).unwrap_or_default();
    let version = attr(&manifest, "Version", "number").unwrap_or_else(|| "?".into());
    Ok(Install { dir: dir.to_path_buf(), version })
}

/// Where PoB's installer and its portable zip usually end up, most likely first.
pub fn usual_dirs(env: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = env("APPDATA") {
        dirs.push(d.join(FOLDER_NAME));
    }
    if let Some(d) = env("LOCALAPPDATA") {
        dirs.push(d.join("Programs").join(FOLDER_NAME));
        dirs.push(d.join(FOLDER_NAME));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramData"] {
        if let Some(d) = env(var) {
            dirs.push(d.join(FOLDER_NAME));
        }
    }
    dirs
}

/// The install in `chosen` (picked by the player) or else in the usual folders.
pub fn find_install(chosen: Option<&Path>) -> Option<Install> {
    if let Some(dir) = chosen {
        return check_install(dir).ok();
    }
    usual_dirs(|v| std::env::var_os(v).map(PathBuf::from)).iter().find_map(|d| check_install(d).ok())
}

/// The folder PoB saves builds in: its "Build save path" setting, or `Documents\Path of Building (PoE2)\Builds`.
pub fn builds_dir(documents: &Path) -> PathBuf {
    let user = documents.join(USER_FOLDER);
    let settings = std::fs::read_to_string(user.join("Settings.xml")).unwrap_or_default();
    match attr(&settings, "Misc", "buildPath").filter(|p| !p.trim().is_empty()) {
        Some(path) => PathBuf::from(path),
        None => user.join("Builds"),
    }
}

/// A build saved by PoB.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildFile {
    pub path: PathBuf,
    /// The file's name without `.xml`.
    pub name: String,
    /// The subfolder inside the builds folder ("" at the top).
    pub folder: String,
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    pub level: Option<u32>,
    pub modified: SystemTime,
}

/// Every build in `dir` and its subfolders, most recently saved first.
pub fn list_builds(dir: &Path) -> Vec<BuildFile> {
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    out
}

fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<BuildFile>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            if depth < 4 {
                walk(root, &path, depth + 1, out);
            }
            continue;
        }
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("xml")) {
            continue;
        }
        let Some(name) = path.file_stem().map(|s| s.to_string_lossy().into_owned()) else { continue };
        let folder = path
            .parent()
            .and_then(|p| p.strip_prefix(root).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let head = read_head(&path);
        let class = attr(&head, "Build", "className").filter(|c| c != "None");
        let ascendancy = attr(&head, "Build", "ascendClassName").filter(|c| c != "None");
        let level = attr(&head, "Build", "level").and_then(|l| l.parse().ok());
        if !head.contains("<PathOfBuilding") {
            continue;
        }
        out.push(BuildFile {
            path,
            name,
            folder,
            class,
            ascendancy,
            level,
            modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        });
    }
}

/// The start of a build file: enough for its `<Build>` element.
fn read_head(path: &Path) -> String {
    use std::io::Read;
    let mut buf = vec![0u8; 4096];
    let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// The value of `name` on the first `<element ...>` in `xml`, unescaped.
pub(crate) fn attr(xml: &str, element: &str, name: &str) -> Option<String> {
    let open = format!("<{element} ");
    let start = xml.find(&open)? + open.len();
    let tag = &xml[start..start + xml[start..].find('>')?];
    let key = format!("{name}=\"");
    let mut from = 0;
    while let Some(i) = tag[from..].find(&key) {
        let at = from + i;
        // A whole attribute name, not the end of a longer one.
        if at == 0 || tag.as_bytes()[at - 1].is_ascii_whitespace() {
            let value = &tag[at + key.len()..];
            let value = &value[..value.find('"')?];
            return Some(unescape(value));
        }
        from = at + key.len();
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// The bytes of a PoB build code (what "Export" / "Generate" gives: base64, URL-safe or plain, of the zlib-compressed
/// build XML). `None` when it isn't base64.
pub fn code_bytes(code: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(code.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in code.trim().bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    (out.len() > 2).then_some(out)
}

/// A PoB build code from the zlib-compressed build XML: base64, URL-safe, as PoB's "Generate" writes it.
pub fn code_text(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n =
            (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Item classes a character wears (as the English client names them): the ones worth comparing with a build.
pub const EQUIPMENT: [&str; 32] = [
    "Helmets",
    "Body Armours",
    "Gloves",
    "Boots",
    "Shields",
    "Tower Shields",
    "Crest Shields",
    "Targes",
    "Bucklers",
    "Foci",
    "Quivers",
    "Amulets",
    "Rings",
    "Belts",
    "Bows",
    "Crossbows",
    "Daggers",
    "One Hand Swords",
    "Two Hand Swords",
    "One Hand Maces",
    "Two Hand Maces",
    "Quarterstaves",
    "Spears",
    "Talismans",
    "Traps",
    "Wands",
    "Staves",
    "Sceptres",
    "Jewels",
    "Life Flasks",
    "Mana Flasks",
    "Charms",
];

pub fn is_equipment(item_class: &str) -> bool {
    EQUIPMENT.contains(&item_class)
}

/// The kind of boss the boss numbers are against (PoB's "Is the enemy a Boss?").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BossKind {
    /// A map boss.
    Boss,
    /// A guardian or pinnacle boss (PoB's default).
    #[default]
    Pinnacle,
    /// An uber pinnacle boss.
    Uber,
}

impl BossKind {
    pub const ALL: [BossKind; 3] = [BossKind::Boss, BossKind::Pinnacle, BossKind::Uber];
}

/// What an upgrade should improve: how PoB weighs the mods searched and how the items found are ranked. A weapon
/// set can be there for its speed (to build up a skill) and the other for its damage and crits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpgradeFocus {
    /// Damage, and half as much effective HP: PoB's own trade weighting.
    #[default]
    Balanced,
    Damage,
    /// Attack or cast speed.
    Speed,
    /// Critical hit chance and critical damage bonus.
    Crit,
    /// Effective HP.
    Defence,
}

impl UpgradeFocus {
    /// What a slot's upgrades look for until the player picks: damage for the main-hand weapon (a weapon upgrade is
    /// about its damage), damage and defence for the rest.
    pub fn default_for(slot: &str) -> Self {
        if matches!(slot, "Weapon 1" | "Weapon 1 Swap") { UpgradeFocus::Damage } else { UpgradeFocus::Balanced }
    }

    pub const ALL: [UpgradeFocus; 5] =
        [UpgradeFocus::Balanced, UpgradeFocus::Damage, UpgradeFocus::Speed, UpgradeFocus::Crit, UpgradeFocus::Defence];
}

/// Picks what the worker calculates; unset fields stay as they are.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Selection {
    /// The main skill's group (PoB's socket group index) and the skill in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loadout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spec: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_set: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_set: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boss: Option<BossKind>,
    /// The weapon set in use, 1 to 3 (PoB's "Weapon Set" switch: its weapons and its weapon set passives).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weapon_set: Option<u8>,
    /// The character's level (a guide's step opened at its levels).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
}

impl Selection {
    /// `self` with the fields `later` sets taken from it. Picking a loadout resets the sets it chose.
    pub fn merge(&mut self, later: &Selection) {
        if later.loadout.is_some() {
            self.spec = None;
            self.item_set = None;
            self.skill_set = None;
        }
        // Another item set has its own weapon set in use.
        if (later.loadout.is_some() || later.item_set.is_some()) && later.weapon_set.is_none() {
            self.weapon_set = None;
        }
        macro_rules! take {
            ($($f:ident),*) => { $(if later.$f.is_some() { self.$f = later.$f.clone(); })* };
        }
        take!(group, skill, loadout, spec, item_set, skill_set, boss, weapon_set, level);
    }
}

/// What Pover asks the worker.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    /// Loads a build from its XML (the worker never opens the player's files itself).
    Load {
        xml: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        boss: Option<BossKind>,
    },
    Summary,
    Set(Selection),
    /// An item's text, as the game copies it (English client), in every slot it fits or only in `slot`.
    Compare {
        item: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        slot: Option<String>,
    },
    /// How much each trade mod a slot can roll would add to the build ([`Weights`]), for what an upgrade should
    /// improve.
    Weights {
        slot: String,
        focus: UpgradeFocus,
    },
    /// How much each of an item's lines would add to the build, alone on a blank rare of the item's base
    /// ([`LineGains`]). A line with several stats is one text with line breaks.
    Lines {
        base: String,
        lines: Vec<String>,
    },
    /// Imports a character from pathofexile.com into a build as PoB's Import/Export tab does (passive tree and
    /// jewels, then items and skills, with PoB's default options), answering the build's XML for Pover to save
    /// ([`Imported`]). `xml` is the build imported into, none for a new one. The worker's build is then gone:
    /// the next calculation loads one again.
    Import {
        #[serde(skip_serializing_if = "Option::is_none")]
        xml: Option<String>,
        name: String,
        character: serde_json::Value,
        /// The sets and main skill picked in Pover: imported into, and saved as PoB's own picks.
        selection: Selection,
    },
    /// PoB's names for the classes the character list gives (the game's own names, like "Witch1").
    Classes {
        names: Vec<String>,
    },
    /// The build's own gems with these changes, in order (none: as the build has them), answering the new
    /// [`Summary`]. Nothing is saved.
    Gems {
        edits: Vec<GemEdit>,
    },
    /// One skill group's gems and what each support adds ([`SkillGems`]); the main skill's group when none.
    Skill {
        #[serde(skip_serializing_if = "Option::is_none")]
        group: Option<u32>,
    },
    /// The supports that could go in a group in place of gem `gem` (from 1; one past the last adds one), ranked by
    /// the main skill's boss DPS ([`SupportChoices`]).
    Supports {
        group: u32,
        gem: u32,
    },
    /// A gem change tried without keeping it, as an item's comparison ([`SlotCompare`]).
    TryGems {
        edit: GemEdit,
    },
    /// The build as PoB would save it, gem and passive changes in ([`Exported`]): for a build code.
    Export,
    /// The passive tree's drawing, for the build's tree version ([`TreeData`]).
    Tree,
    /// The passive tree's drawing for a tree version, no build needed (a build guide's): PoB's latest for a version
    /// it doesn't have ([`TreeData`]).
    TreeOf {
        version: String,
    },
    /// The tree as it is now, Pover's changes in ([`TreeState`]).
    TreeState,
    /// The tree's own passives with these changes, in order (none: as the build has them), answering the new
    /// [`Summary`]. Nothing is saved.
    Passives {
        edits: Vec<PassiveEdit>,
    },
    /// The same changes as [`Request::Passives`], answering the tree with them at once ([`TreeState`]): the build
    /// isn't calculated again until [`Request::Summary`], so the tree shows a change before the numbers.
    PlanPassives {
        edits: Vec<PassiveEdit>,
    },
    /// A passive tried without keeping it ([`PassiveTry`]): allocated with the way to it (`mode`, `attribute` as
    /// [`PassiveEdit::Alloc`]'s), or, allocated, refunded with the passives only it connects.
    TryPassive {
        node: u32,
        mode: u8,
        attribute: Attribute,
    },
    /// The build's own items with these changes, in order (none: as the build has them), answering the new
    /// [`Summary`]. Nothing is saved.
    Items {
        edits: Vec<ItemEdit>,
    },
    /// Pover's changes, to write over the build's own items, tree and skill set in its file ([`SavedBuild`]).
    SaveBuild,
}

/// A change to an item worn, tried in Pover only: the item in `slot` (PoB's slot name), or `raw` (an item's text, as
/// the game copies it) in its place, with what is given changed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ItemEdit {
    pub slot: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    /// PoB's rarity ("RARE").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rarity: Option<String>,
    /// Every explicit line, in order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explicits: Option<Vec<ExplicitLine>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<u32>,
    /// How many augment sockets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sockets: Option<u32>,
    /// The augment in each socket (its name; "" for none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runes: Option<Vec<String>>,
}

/// An explicit line of an item, as PoB keeps it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExplicitLine {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub fractured: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub desecrated: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub crafted: bool,
}

/// A change to the build's gems, tried in Pover only. `group` is PoB's skill group, `gem` the gem's place in it
/// (from 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GemEdit {
    /// A support gem (PoB's gem id) in place of the gem there, or added after the last.
    Support {
        group: u32,
        gem: u32,
        id: String,
    },
    Remove {
        group: u32,
        gem: u32,
    },
    Level {
        group: u32,
        gem: u32,
        value: u32,
    },
    Quality {
        group: u32,
        gem: u32,
        value: u32,
    },
}

impl GemEdit {
    pub fn group(&self) -> u32 {
        match self {
            GemEdit::Support { group, .. }
            | GemEdit::Remove { group, .. }
            | GemEdit::Level { group, .. }
            | GemEdit::Quality { group, .. } => *group,
        }
    }
}

/// What an attribute passive gives: PoE2's "+5 to any Attribute" passives take one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attribute {
    #[default]
    Str,
    Dex,
    Int,
}

/// A change to the passive tree, tried in Pover only. `node` is the passive's id in PoB's tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PassiveEdit {
    /// The passive and the passives on the way to it, with the tree's points (`mode` 0) or a weapon set's (1 to 3).
    /// Attribute passives taken on the way give `attribute`.
    Alloc { node: u32, mode: u8, attribute: Attribute },
    /// The passive and the passives only it connects to the tree, refunded.
    Refund { node: u32 },
    /// An allocated attribute passive switched to another attribute.
    Attribute { node: u32, attribute: Attribute },
}

impl PassiveEdit {
    pub fn node(&self) -> u32 {
        match self {
            PassiveEdit::Alloc { node, .. } | PassiveEdit::Refund { node } | PassiveEdit::Attribute { node, .. } => {
                *node
            }
        }
    }
}

/// A passive's kind, as Pover draws it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Normal,
    Notable,
    Keystone,
    Socket,
    /// A class's start (where its passives begin).
    Class,
    /// An ascendancy's start.
    AscendancyStart,
}

/// A passive in the tree's drawing, at its place in PoB's tree space.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TreeNode {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub kind: NodeKind,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub stats: Vec<String>,
    /// The ascendancy it belongs to (PoB's id for it, as [`TreeState::ascendancy`]).
    #[serde(default)]
    pub ascendancy: Option<String>,
    /// An attribute passive ("+5 to any Attribute"): it gives the attribute picked for it.
    #[serde(default)]
    pub attribute: bool,
    /// A class start's classes.
    #[serde(default)]
    pub classes: Vec<String>,
    /// Its icon, by its name in the tree's sheets ([`TreeData::sheets`]).
    #[serde(default)]
    pub icon: Option<String>,
    /// Its frame not allocated, on the way to a passive, and allocated.
    #[serde(default)]
    pub frames: Option<[String; 3]>,
    /// How big PoB draws its icon and its frame: half their width, in tree units.
    #[serde(default)]
    pub size: f32,
    #[serde(default)]
    pub frame_size: f32,
}

/// The passive tree's drawing for one tree version.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TreeData {
    pub version: String,
    pub nodes: Vec<TreeNode>,
    /// Two passives joined, and the orbit the line follows: an arc of that orbit's radius, bending to the side of
    /// its sign, or a straight line for 0 (or an orbit with no radius).
    pub edges: Vec<(u32, u32, i64)>,
    /// Each orbit's radius, from orbit 0.
    pub radii: Vec<f32>,
    /// The tree's pictures: their folder in PoB's ("TreeData/0_5"), and in each of its sheets (a file of pictures)
    /// where each picture is.
    pub folder: String,
    pub sheets: HashMap<String, HashMap<String, ArtPlace>>,
    /// The icons passives take with a choice (an attribute picked).
    pub more_icons: Vec<String>,
    /// The tree's ascendancies.
    pub ascendancies: Vec<TreeAscendancy>,
}

/// Where a picture is in a sheet of the tree's pictures: a layer of a DDS texture array (from 1; a WebP sheet has
/// only 1), all of it or a part (`rect`: x, y, width and height, in pixels of the layer's full size). Layer 0: a
/// place Pover can't read, the picture left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(from = "RawArtPlace")]
pub struct ArtPlace {
    pub layer: u32,
    pub rect: Option<[u32; 4]>,
}

/// PoB's two ways of saying it: the layer, or `[x, y, width, height, layer]`.
#[derive(Deserialize)]
#[serde(untagged)]
enum RawArtPlace {
    Layer(u32),
    Part(Vec<u32>),
    Other(serde::de::IgnoredAny),
}

impl From<RawArtPlace> for ArtPlace {
    fn from(raw: RawArtPlace) -> Self {
        match raw {
            RawArtPlace::Layer(layer) => ArtPlace { layer, rect: None },
            RawArtPlace::Part(v) => match v[..] {
                [x, y, w, h, layer] if w > 0 && h > 0 => ArtPlace { layer, rect: Some([x, y, w, h]) },
                _ => ArtPlace::default(),
            },
            RawArtPlace::Other(_) => ArtPlace::default(),
        }
    }
}

/// An ascendancy of the tree: its class and place in it (PoB's ids, as a build's tree has them), the name its passives
/// go by ([`TreeNode::ascendancy`]), and the game's id for it ("Ranger1").
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TreeAscendancy {
    pub class_id: u32,
    pub id: u32,
    pub key: String,
    pub name: String,
    pub internal: String,
    pub class: String,
}

/// The points a tree uses, as PoB counts them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TreePoints {
    pub used: i64,
    pub max: i64,
    /// Weapon set passives, each set's, and how many each set has.
    pub set1: i64,
    pub set2: i64,
    pub set3: i64,
    pub set_max: i64,
    pub ascendancy: i64,
    pub ascendancy_max: i64,
}

impl TreePoints {
    /// The weapon set passives that don't take the tree's points: a passive allocated for every set is paid once, so
    /// only the most used set's count.
    pub fn shared(&self) -> i64 {
        self.set1 + self.set2 + self.set3 - self.set1.max(self.set2).max(self.set3)
    }
}

/// The passive tree now, Pover's changes in.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct TreeState {
    pub version: String,
    /// The tree's name in the build.
    pub title: String,
    pub class: Option<String>,
    /// The ascendancy (PoB's id for it, as [`TreeNode::ascendancy`]) and a second one, when the tree has it.
    pub ascendancy: Option<String>,
    pub secondary: Option<String>,
    /// The passives allocated, each with its points: 0 the tree's, 1 to 3 a weapon set's.
    pub alloc: Vec<(u32, u8)>,
    /// Passives an item allocates ("Allocates …", as an amulet's anointment) and the tree doesn't: PoB counts them as
    /// allocated, but they aren't the tree's to refund.
    pub granted: Vec<u32>,
    /// With passives changed in Pover: the build's own.
    pub own: Option<Vec<(u32, u8)>>,
    /// The way to each passive not allocated that can be: the next passive on it, 0 when it touches the tree.
    pub paths: Vec<(u32, u32)>,
    /// An allocated passive, then the passives only it connects to the tree (refunded with it).
    pub depends: Vec<Vec<u32>>,
    /// Attribute passives with an attribute picked: its name and what it gives.
    pub attributes: Vec<(u32, String, Vec<String>)>,
    /// Attribute passives with an attribute picked: the icon it takes.
    pub icons: Vec<(u32, String)>,
    /// Jewel sockets with a jewel: its name.
    pub sockets: Vec<(u32, String)>,
    /// Jewel sockets with a jewel: its picture in the tree's sheets.
    pub jewels: Vec<(u32, String)>,
    pub points: TreePoints,
}

/// A passive tried: the numbers before and after (as an item's comparison) and the passives it takes or gives back.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PassiveTry {
    #[serde(flatten)]
    pub compare: SlotCompare,
    #[serde(default)]
    pub nodes: Vec<u32>,
}

/// Pover's changes, to write over the build's own in its file, for what was changed: the items (PoB's `<Items>`), the
/// tree shown (`<Spec>`, at `spec_index` in the tree list, from 1) and the skill set shown (`<SkillSet>` of id
/// `skill_set_id`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct SavedBuild {
    pub items: Option<String>,
    pub spec: Option<String>,
    pub spec_index: Option<u32>,
    pub skill_set: Option<String>,
    pub skill_set_id: Option<u32>,
}

/// The build as PoB saves it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Exported {
    pub xml: String,
}

/// A gem in a skill group.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Gem {
    /// Its place in the group, from 1.
    pub index: u32,
    /// PoB's gem id (none for a skill an item grants).
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub support: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub level: Option<u32>,
    #[serde(default)]
    pub max_level: Option<u32>,
    #[serde(default)]
    pub quality: u32,
    /// The attribute it is coloured by: "str", "dex" or "int".
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub lineage: bool,
    /// A support's share of the main skill's boss DPS and map DPS, in percent: how much less without it.
    #[serde(default)]
    pub adds_dps: Option<f64>,
    #[serde(default)]
    pub adds_map: Option<f64>,
    /// The skill an item or a passive grants ("item", "passive"): PoB sets its level, so it can't be changed.
    #[serde(default)]
    pub granted: Option<String>,
}

/// One skill group's gems.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SkillGems {
    pub group: u32,
    #[serde(default)]
    pub label: String,
    /// Its gems can be changed, but for a granted skill itself. Not when the skill takes no supports, nor in a
    /// granted skill's group with a Path of Building older than 0.26, which made those groups again on every
    /// calculation.
    #[serde(default)]
    pub editable: bool,
    /// The skill takes no supports.
    #[serde(default)]
    pub no_supports: bool,
    #[serde(default)]
    pub gems: Vec<Gem>,
}

impl SkillGems {
    pub fn supports(&self) -> impl Iterator<Item = &Gem> {
        self.gems.iter().filter(|g| g.support)
    }

    /// The skill gems (not supports).
    pub fn skills(&self) -> impl Iterator<Item = &Gem> {
        self.gems.iter().filter(|g| !g.support)
    }
}

/// A support that could go in a socket.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SupportChoice {
    pub id: String,
    pub name: String,
    /// The main skill's boss DPS with it, and the change in percent.
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub change: Option<f64>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub lineage: bool,
    /// Another skill group that has one of its kind.
    #[serde(default)]
    pub elsewhere: Option<String>,
}

/// The supports that could go in a socket, best first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SupportChoices {
    pub group: u32,
    pub gem: u32,
    /// The gem there now.
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub dps: Option<f64>,
    #[serde(default)]
    pub choices: Vec<SupportChoice>,
}

/// A character imported into a build.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Imported {
    pub xml: String,
}

/// One line to the worker.
pub fn request_line(id: u64, request: &Request) -> String {
    #[derive(Serialize)]
    struct Envelope<'a> {
        id: u64,
        #[serde(flatten)]
        request: &'a Request,
    }
    serde_json::to_string(&Envelope { id, request }).expect("requests serialize")
}

/// One answer from the worker.
#[derive(Debug, Clone, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub id: Option<u64>,
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default)]
    pub error: Option<String>,
}

/// PoB's output numbers ("Hit", "Dps", "Life", "TotalEHP", "FireResist"...); missing when PoB has none.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(transparent)]
pub struct Stats(pub HashMap<String, f64>);

impl Stats {
    pub fn get(&self, key: &str) -> Option<f64> {
        self.0.get(key).copied()
    }

    /// The main skill's average hit (attacks: the main hand's).
    pub fn hit(&self) -> Option<f64> {
        self.get("Hit")
    }

    /// The main skill's DPS, damage over time and ailments included.
    pub fn dps(&self) -> Option<f64> {
        self.get("Dps")
    }
}

/// A skill group the player can pick as the main skill.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SkillGroup {
    pub index: u32,
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// The active skills in the group; `active` (from 1) is the one calculated.
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default = "first")]
    pub active: u32,
    /// The support gems in it, enabled.
    #[serde(default)]
    pub supports: u32,
    /// Gems in it Path of Building doesn't know (renamed or removed since the build was made): they add nothing.
    #[serde(default)]
    pub unknown: u32,
    /// A buff, aura or other persistent skill that doesn't deal damage itself.
    #[serde(default)]
    pub buff: bool,
    /// Each skill a buff, aura, banner or one that reserves spirit (a herald), as `skills`: faint in the list.
    #[serde(default)]
    pub buffs: Vec<bool>,
    /// Path of Building's id of each skill ("TriggeredLivingLightningAttackPlayerTwo"), as `skills`.
    #[serde(default)]
    pub ids: Vec<String>,
}

impl SkillGroup {
    /// Its skills' names to show. A name the group has twice (Living Lightning, triggered by attacks and by spells)
    /// takes the word its id has and the other's hasn't: "Living Lightning (Attack)", "Living Lightning (Spell)";
    /// "War Banner", "War Banner (reservation)". Without one, a number: "Living Lightning (2)".
    pub fn skill_labels(&self) -> Vec<String> {
        // "TriggeredLivingLightningAttackPlayerTwo" → its words, less those every skill id has.
        let words = |id: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for c in id.chars() {
                if c.is_uppercase() || out.is_empty() {
                    out.push(String::new());
                }
                if let Some(w) = out.last_mut() {
                    w.push(c);
                }
            }
            out.retain(|w| !matches!(w.as_str(), "Player" | "Two" | "Three" | "Triggered" | "Support"));
            out
        };
        self.skills
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let same: Vec<usize> = (0..self.skills.len()).filter(|&j| self.skills[j] == *name).collect();
                if same.len() < 2 {
                    return name.clone();
                }
                let mine = words(self.ids.get(i).map_or("", String::as_str));
                let others: Vec<Vec<String>> = same
                    .iter()
                    .filter(|&&j| j != i)
                    .map(|&j| words(self.ids.get(j).map_or("", String::as_str)))
                    .collect();
                let own: Vec<&String> = mine.iter().filter(|w| others.iter().all(|o| !o.contains(w))).collect();
                if !own.is_empty() {
                    let suffix = own.iter().map(|w| w.as_str()).collect::<Vec<_>>().join(" ");
                    return format!("{name} ({})", skill_word(&suffix));
                }
                // The other one has a word of its own: this one is the plain one.
                let all_told = others.iter().all(|o| o.iter().any(|w| !mine.contains(w)));
                let ids_known = same.iter().all(|&j| self.ids.get(j).is_some_and(|id| !id.is_empty()));
                if ids_known && all_told {
                    return name.clone();
                }
                let n = same.iter().position(|&j| j == i).unwrap_or_default();
                if n == 0 { name.clone() } else { format!("{name} ({})", n + 1) }
            })
            .collect()
    }
}

/// A word of a skill's id that tells it from another of the same name, in Pover's language, capitalised as the game
/// writes its own variants ("Living Bolt (Attack)").
fn skill_word(word: &str) -> String {
    match word {
        "Attack" => crate::tr!("Attack").to_string(),
        "Spell" => crate::tr!("Spell").to_string(),
        "Active" => crate::tr!("Active").to_string(),
        "Reservation" => crate::tr!("Reservation").to_string(),
        other => other.to_string(),
    }
}

fn yes() -> bool {
    true
}

fn first() -> u32 {
    1
}

/// An item set, tree or skill set.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BuildSet {
    pub id: u32,
    pub title: String,
    #[serde(default)]
    pub active: bool,
}

/// The loaded build and its numbers in both contexts.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Summary {
    pub class: Option<String>,
    pub ascendancy: Option<String>,
    pub level: Option<u32>,
    pub main_skill: Option<String>,
    pub main_group: Option<u32>,
    pub groups: Vec<SkillGroup>,
    pub loadouts: Vec<String>,
    pub specs: Vec<BuildSet>,
    pub item_sets: Vec<BuildSet>,
    pub skill_sets: Vec<BuildSet>,
    /// The equipment worn that upgrades can be searched for.
    pub gear: Vec<GearSlot>,
    /// Every item worn, for the inventory.
    pub worn: Vec<WornItem>,
    /// The weapon set calculated (1 to 3), and how many the build uses: 2 with weapons in the second or weapon set
    /// passives, 3 when it has a third (the Master at Arms' Manifold Master grants it).
    pub weapon_set: Option<u8>,
    pub weapon_sets: u8,
    /// The main skill attacks ("attack") or casts ("spell"): what its speed is.
    pub speed_kind: Option<String>,
    /// The main skill hits once per use (PoB's "average damage" skills): its "DPS" is the damage of one use.
    pub per_use: bool,
    pub boss_kind: BossKind,
    /// Against a normal monster at the character's level.
    pub map: Stats,
    /// Against the boss kind picked.
    pub boss: Stats,
    /// With gems changed in Pover: the build's own numbers.
    pub original: Option<Original>,
}

impl Summary {
    /// The enabled groups, each skill once. A skill a passive or an item grants comes as a group of its own beside
    /// the one the player put supports in (Herald of Chayula from the tree, Tear Through Reality from a sword): one
    /// row per name, the main group first choice, then the one with the most supports, then PoB's first.
    pub fn listed_groups(&self) -> Vec<&SkillGroup> {
        let enabled: Vec<&SkillGroup> = self.groups.iter().filter(|g| g.enabled).collect();
        let rank = |g: &SkillGroup| (self.main_group == Some(g.index), g.supports);
        enabled
            .iter()
            .copied()
            .filter(|g| {
                // Kept unless another group of this name ranks higher (an earlier one wins a tie).
                !enabled.iter().any(|o| {
                    o.index != g.index
                        && o.label == g.label
                        && (rank(o) > rank(g) || (rank(o) == rank(g) && o.index < g.index))
                })
            })
            .collect()
    }
}

/// The build's own numbers, before the gems changed in Pover.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Original {
    pub map: Stats,
    pub boss: Stats,
}

/// A stat PoB shows that an item changes, as PoB words it ("+1,944 Effective Hit Pool").
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StatChange {
    pub label: String,
    /// The change, signed and formatted by PoB.
    pub diff: String,
    /// The change in percent, for the stats PoB compares that way.
    #[serde(default)]
    pub percent: Option<f64>,
    pub better: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct BeforeAfter {
    pub before: Stats,
    pub after: Stats,
}

/// PoB's label of a slot, with its weapons named as the game does: "Weapon 1" is the main hand of the first weapon
/// set, "Weapon 2 Swap" the off hand of the second.
pub fn nice_slot_label(label: &str) -> String {
    match label {
        "Weapon 1" => crate::tr!("Main hand").to_string(),
        "Weapon 2" => crate::tr!("Off hand").to_string(),
        "Weapon 1 Swap" => crate::tr!("Main hand (set II)").to_string(),
        "Weapon 2 Swap" => crate::tr!("Off hand (set II)").to_string(),
        _ => label.to_string(),
    }
}

fn slot_label<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    String::deserialize(d).map(|l| nice_slot_label(&l))
}

/// The item equipped in one slot it fits.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SlotCompare {
    /// PoB's slot name ("Ring 1", "Weapon 1", "Jewel 26725").
    pub slot: String,
    #[serde(deserialize_with = "slot_label")]
    pub label: String,
    /// The item it would replace.
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub map: BeforeAfter,
    #[serde(default)]
    pub boss: BeforeAfter,
    #[serde(default)]
    pub map_changes: Vec<StatChange>,
    #[serde(default)]
    pub boss_changes: Vec<StatChange>,
}

/// An item compared with what the build wears.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Compare {
    pub name: Option<String>,
    pub base: Option<String>,
    pub rarity: Option<String>,
    /// PoB's item type ("Ring", "Body Armour").
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Every slot it fits, in PoB's slot order; empty when the build can't use it.
    pub slots: Vec<SlotCompare>,
}

impl Compare {
    /// The slot where the item helps most: the biggest boss DPS gain, then map hit, then life and ES.
    pub fn best_slot(&self) -> Option<&SlotCompare> {
        self.slots.iter().max_by(|a, b| a.score().total_cmp(&b.score()))
    }
}

impl SlotCompare {
    /// How much the item helps in this slot: the boss DPS change in percent, plus half the map DPS's and a
    /// quarter of the effective HP's.
    pub fn score(&self) -> f64 {
        self.score_for(UpgradeFocus::Balanced)
    }

    /// How much the item helps in this slot for what an upgrade should improve, in percent: for damage, the boss
    /// DPS and half the map DPS (the map hit when PoB has no DPS), plus a quarter of the effective HP's change when balanced; the speed; the crit
    /// chance and crit bonus; the effective HP.
    pub fn score_for(&self, focus: UpgradeFocus) -> f64 {
        let boss = |k: &str| change(self.boss.before.get(k), self.boss.after.get(k)).unwrap_or(0.0);
        let dps = change(self.boss.before.dps(), self.boss.after.dps()).unwrap_or(0.0);
        let map = change(self.map.before.dps(), self.map.after.dps())
            .or_else(|| change(self.map.before.hit(), self.map.after.hit()))
            .unwrap_or(0.0);
        match focus {
            UpgradeFocus::Balanced => dps + map * 0.5 + boss("TotalEHP") * 0.25,
            UpgradeFocus::Damage => dps + map * 0.5,
            UpgradeFocus::Speed => boss("Speed"),
            UpgradeFocus::Crit => boss("CritChance") + boss("CritMultiplier"),
            UpgradeFocus::Defence => boss("TotalEHP"),
        }
    }
}

// ---------------------------------------------------------------- upgrades on trade

/// A piece of equipment worn that upgrades can be searched for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GearSlot {
    /// PoB's slot name ("Ring 1", "Weapon 1").
    pub slot: String,
    #[serde(deserialize_with = "slot_label")]
    pub label: String,
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub base: Option<String>,
    /// PoB's rarity ("RARE", "UNIQUE").
    #[serde(default)]
    pub rarity: Option<String>,
    /// The trade site's category ("accessory.ring", "weapon.bow", "jewel").
    pub category: String,
    /// A jewel socketed in the tree (named after the jewel: its sockets have no names).
    #[serde(default)]
    pub jewel: bool,
}

/// An item the build wears, in any slot: equipment of both weapon sets, flasks, charms and jewels.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct WornItem {
    /// PoB's slot name ("Weapon 1 Swap", "Charm 2", "Jewel 26725", "Gloves Jewel Socket 1").
    pub slot: String,
    pub name: Option<String>,
    pub base: Option<String>,
    /// PoB's rarity ("RARE", "UNIQUE").
    pub rarity: Option<String>,
    /// Its mod lines as PoB's tooltip shows them.
    pub lines: Vec<ItemLine>,
    /// In use: the weapon set active, a socket the build has.
    pub active: bool,
    pub item_level: Option<u32>,
    pub quality: Option<u32>,
    /// How many augment sockets.
    pub sockets: Option<u32>,
    /// The augment in each socket (its name; "" for none).
    pub runes: Vec<String>,
    pub corrupted: bool,
    /// A weapon's own DPS, as Path of Building's item tooltip has it.
    pub dps: Option<WeaponDps>,
}

/// A weapon's DPS: all of it, its physical and its elemental part.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct WeaponDps {
    pub total: f64,
    pub physical: f64,
    pub elemental: f64,
}

/// A mod line of an item, with its kind: "enchant", "rune", "implicit", "explicit", "fractured", "desecrated" or
/// "crafted".
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ItemLine {
    pub text: String,
    pub kind: String,
    /// One of the item's explicit lines (whatever its kind).
    pub explicit: bool,
    /// Its side ("prefix", "suffix"), when PoB knows it.
    pub affix: Option<String>,
    /// Path of Building doesn't calculate it (yet): it changes nothing in the build's numbers.
    pub unsupported: bool,
}

/// What each line of an item would add to the build, in the order asked ([`Request::Lines`]).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct LineGains {
    /// The slot PoB weighed them in ("Ring 1").
    pub slot: String,
    /// PoB's trade weighting of each line's gain (see [`ModWeight::gain`]).
    pub gains: Vec<f64>,
}

/// A line adds at least this much (PoB's weighting: 1000 for twice as good) to count for the build.
const LINE_MIN_GAIN: f64 = 2.0;
/// ...and at least this part of the best line's gain.
const LINE_SHARE: f64 = 0.08;

impl LineGains {
    /// The lines that matter to the build: a real gain, and not a crumb next to the best line. All false when no
    /// line helps (an item the build can't use): the price check then starts as usual.
    pub fn matter(&self) -> Vec<bool> {
        let best = self.gains.iter().copied().fold(0.0, f64::max);
        self.gains.iter().map(|g| *g >= LINE_MIN_GAIN && *g >= best * LINE_SHARE).collect()
    }
}

/// A trade mod and what it would add to the build.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModWeight {
    /// The trade site's stat id ("explicit.stat_3299347043").
    pub id: String,
    /// Its text on the trade site ("+# to maximum Life").
    pub text: String,
    /// The roll PoB tested (the middle of the mod's range for the slot).
    pub value: f64,
    /// PoB's trade weighting of the gain: full DPS plus half the effective hit pool, 1000 for twice as good.
    pub gain: f64,
    /// The two parts of the gain: the DPS's and the effective hit pool's.
    #[serde(default)]
    pub offence: f64,
    #[serde(default)]
    pub defence: f64,
}

impl ModWeight {
    /// It adds more damage than defence.
    pub fn is_offence(&self) -> bool {
        self.offence > self.defence
    }
}

/// The trade mods that would help the build in one slot, best first.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Weights {
    pub slot: String,
    pub label: String,
    /// The trade site's category.
    pub category: String,
    /// The item worn.
    pub item: Option<String>,
    pub mods: Vec<ModWeight>,
    /// What the mods of the item worn add, weighed the same way (what an upgrade has to beat), and its damage
    /// and defence parts.
    pub current_gain: Option<f64>,
    pub current_offence: Option<f64>,
    pub current_defence: Option<f64>,
}

/// The mods an upgrade search looks for, at most.
pub const UPGRADE_MODS: usize = 12;

/// The mods of an upgrade search that add damage, and the ones that add defence, with how many of each an item
/// needs.
#[derive(Debug, Clone, PartialEq)]
pub struct ModGroups<'a> {
    pub offence: Vec<&'a ModWeight>,
    pub defence: Vec<&'a ModWeight>,
    pub offence_count: usize,
    pub defence_count: usize,
}

impl Weights {
    /// The mods the upgrade search looks for: the best ones that add damage and the best ones that add defence,
    /// half each when both kinds help, [`UPGRADE_MODS`] in all; best first.
    pub fn searched(&self) -> Vec<&ModWeight> {
        let (offence, defence): (Vec<&ModWeight>, Vec<&ModWeight>) = self.mods.iter().partition(|m| m.is_offence());
        let half = UPGRADE_MODS / 2;
        let take_offence = offence.len().min(half.max(UPGRADE_MODS.saturating_sub(defence.len())));
        let take_defence = defence.len().min(UPGRADE_MODS - take_offence);
        let mut out: Vec<&ModWeight> =
            offence.into_iter().take(take_offence).chain(defence.into_iter().take(take_defence)).collect();
        out.sort_by(|a, b| b.gain.total_cmp(&a.gain));
        out
    }

    /// The fewest of them an item has to have: 3 (jewels 2), or all of them when fewer help.
    pub fn least(&self) -> usize {
        let least = if self.category.starts_with("jewel") { 2 } else { 3 };
        least.min(self.searched().len()).max(1)
    }

    /// How many of them an item needs to be worth about what the item worn adds, at middling rolls: from
    /// [`Weights::least`] up to 5 (jewels 3).
    pub fn needed(&self) -> usize {
        let mods = self.searched();
        let least = self.least();
        let Some(worn) = self.current_gain.filter(|g| *g > 0.0) else { return least };
        let mean = mods.iter().map(|m| m.gain).sum::<f64>() / mods.len().max(1) as f64;
        if mean <= 0.0 {
            return least;
        }
        let most = if self.category.starts_with("jewel") { 3 } else { 5 };
        ((worn / mean).ceil() as usize).clamp(least, most.max(least)).min(mods.len())
    }

    /// The mods searched in two groups, and how many of each `count` mods takes: as much damage against
    /// defence as the item worn adds (else as the mods searched).
    pub fn groups(&self, count: usize) -> ModGroups<'_> {
        let (offence, defence): (Vec<&ModWeight>, Vec<&ModWeight>) =
            self.searched().into_iter().partition(|m| m.is_offence());
        let worn = (self.current_offence.unwrap_or(0.0).max(0.0), self.current_defence.unwrap_or(0.0).max(0.0));
        let (off, def) = if worn.0 + worn.1 > 0.0 {
            worn
        } else {
            (offence.iter().map(|m| m.gain).sum(), defence.iter().map(|m| m.gain).sum())
        };
        let share = if off + def > 0.0 { off / (off + def) } else { 0.5 };
        let count = count.min(offence.len() + defence.len());
        let mut offence_count = ((count as f64 * share).round() as usize).min(offence.len());
        let defence_count = (count - offence_count).min(defence.len());
        offence_count = (count - defence_count).min(offence.len());
        ModGroups { offence, defence, offence_count, defence_count }
    }

    /// The trade search for upgrades without an account (the site's weighted sums need one): items of the
    /// slot's category, not unique, with `count` of the mods searched as [`Weights::groups`] splits them, each
    /// rolled at least as high as PoB tested it; the cheapest first. `price` is a top price: in exalted orbs'
    /// worth, or in the currency given. None when no mod helps.
    pub fn search_body(
        &self,
        count: usize,
        status: crate::trade::ListingStatus,
        listed: crate::trade::ListedWithin,
        price: Option<(f64, Option<&str>)>,
    ) -> Option<serde_json::Value> {
        let g = self.groups(count);
        let filters = |mods: &[&ModWeight]| -> Vec<serde_json::Value> {
            mods.iter()
                .map(|m| serde_json::json!({ "id": m.id, "value": { "min": m.value }, "disabled": false }))
                .collect()
        };
        let groups: Vec<(Vec<serde_json::Value>, usize)> =
            [(filters(&g.offence), g.offence_count), (filters(&g.defence), g.defence_count)]
                .into_iter()
                .filter(|(f, n)| !f.is_empty() && *n > 0)
                .collect();
        if groups.is_empty() {
            return None;
        }
        Some(crate::trade::upgrade_body(&self.category, groups, status, listed, price))
    }
}

/// A trade listing's item (the `item` of a fetch answer) as Path of Building's item text, written the way PoB's
/// own trade search writes it.
pub fn listing_item_text(item: &serde_json::Value) -> String {
    use crate::trade::clean_markup;
    let text = |v: &serde_json::Value| v.as_str().map(clean_markup).unwrap_or_default();
    let mut lines = vec![format!("Rarity: {}", text(&item["rarity"]))];
    let name = text(&item["name"]);
    if !name.is_empty() {
        lines.push(name);
    }
    lines.push(text(&item["typeLine"]));
    let mut props: HashMap<String, String> = HashMap::new();
    for p in item["properties"].as_array().into_iter().flatten() {
        if let Some(v) = p["values"][0][0].as_str() {
            props.insert(text(&p["name"]), v.to_string());
        }
    }
    for (prop, line) in [
        ("Charm Slots", "Charm Slots"),
        ("Spirit", "Spirit"),
        ("Armour", "Armour"),
        ("Evasion Rating", "Evasion"),
        ("Energy Shield", "Energy Shield"),
    ] {
        if let Some(v) = props.get(prop) {
            lines.push(format!("{line}: {v}"));
        }
    }
    if let Some(ilvl) = item["ilvl"].as_u64() {
        lines.push(format!("Item Level: {ilvl}"));
    }
    if let Some(q) = props.get("Quality") {
        lines.push(format!("Quality: {}", q.trim_matches(|c: char| c == '+' || c == '%')));
    }
    if let Some(sockets) = item["sockets"].as_array().filter(|s| !s.is_empty()) {
        lines.push(format!("Sockets: {}", vec!["S"; sockets.len()].join(" ")));
    }
    for r in item["requirements"].as_array().into_iter().flatten() {
        if text(&r["name"]) == "Level"
            && let Some(v) = r["values"][0][0].as_str()
        {
            lines.push(format!("LevelReq: {v}"));
        }
    }
    for (prop, line) in [("Radius", "Radius"), ("Limited to", "Limited to")] {
        if let Some(v) = props.get(prop) {
            lines.push(format!("{line}: {v}"));
        }
    }
    // Each modifier's lines (one modifier can be several lines), with PoB's tag for where it comes from.
    let mods = |key: &str, tag: &str| -> Vec<String> {
        item[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| m.as_str().or_else(|| m["description"].as_str()))
            .flat_map(|m| clean_markup(m).lines().map(|l| format!("{tag}{l}")).collect::<Vec<_>>())
            .filter(|l| !l.trim().is_empty())
            .collect()
    };
    let implicits: Vec<String> =
        [mods("enchantMods", "{enchant}"), mods("runeMods", "{enchant}{rune}"), mods("implicitMods", "")].concat();
    lines.push(format!("Implicits: {}", implicits.len()));
    lines.extend(implicits);
    lines.extend(mods("fracturedMods", "{fractured}"));
    lines.extend(mods("explicitMods", ""));
    lines.extend(mods("desecratedMods", ""));
    lines.extend(mods("craftedMods", "{crafted}"));
    if item["mirrored"].as_bool() == Some(true) {
        lines.push("Mirrored".into());
    }
    if item["corrupted"].as_bool() == Some(true) {
        lines.push("Corrupted".into());
    }
    lines.join("\n")
}

/// The PoB item text of each listing in a fetch answer, by listing id.
pub fn listing_item_texts(answer: &str) -> HashMap<String, String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(answer) else {
        return HashMap::new();
    };
    v["result"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r["id"].as_str()?.to_string(), listing_item_text(&r["item"]))))
        .collect()
}

/// The change from `before` to `after` in percent, when both are known and `before` isn't 0.
pub fn change(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (b, a) = (before?, after?);
    (b.abs() > f64::EPSILON).then(|| (a - b) / b.abs() * 100.0)
}

/// A big number the way PoB players read it: "845", "12.3K", "1.40M", "2.1B".
pub fn short_number(v: f64) -> String {
    let a = v.abs();
    let (n, unit) = if a >= 1e9 {
        (v / 1e9, "B")
    } else if a >= 1e6 {
        (v / 1e6, "M")
    } else if a >= 1e4 {
        (v / 1e3, "K")
    } else {
        return format!("{}", v.round() as i64);
    };
    let digits = if n.abs() >= 100.0 {
        0
    } else if n.abs() >= 10.0 {
        1
    } else {
        2
    };
    format!("{n:.digits$}{unit}")
}

#[cfg(test)]
mod skill_label_tests {
    use super::SkillGroup;

    fn group(skills: &[&str], ids: &[&str]) -> SkillGroup {
        SkillGroup {
            index: 1,
            label: String::new(),
            enabled: true,
            skills: skills.iter().map(|s| s.to_string()).collect(),
            active: 1,
            supports: 0,
            unknown: 0,
            buff: false,
            buffs: Vec::new(),
            ids: ids.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn skills_of_one_name_are_told_apart_by_their_ids() {
        let g = group(
            &["Ethereal Knives", "Living Lightning", "Living Bolt (Attack)", "Living Lightning"],
            &[
                "EtherealKnivesPlayer",
                "TriggeredLivingLightningAttackPlayerTwo",
                "LivingLightningZapAttackTwo",
                "TriggeredLivingLightningSpellPlayerTwo",
            ],
        );
        assert_eq!(
            g.skill_labels(),
            ["Ethereal Knives", "Living Lightning (Attack)", "Living Bolt (Attack)", "Living Lightning (Spell)"]
        );
        let g = group(&["War Banner", "War Banner"], &["WarBannerPlayer", "WarBannerReservationPlayer"]);
        assert_eq!(g.skill_labels(), ["War Banner", "War Banner (Reservation)"]);
        // No ids (an older answer): numbered.
        let g = group(&["Convalescence", "Convalescence"], &[]);
        assert_eq!(g.skill_labels(), ["Convalescence", "Convalescence (2)"]);
    }

    #[test]
    fn a_granted_copy_of_a_skill_is_listed_once() {
        let mk = |index: u32, label: &str, supports: u32| SkillGroup {
            index,
            label: label.into(),
            supports,
            ..group(&[label], &[])
        };
        let summary = super::Summary {
            main_group: Some(2),
            groups: vec![
                mk(1, "Herald of Chayula", 5),
                mk(2, "Whirling Blades", 5),
                mk(3, "Whirling Blades", 0),
                mk(4, "Tear Through Reality", 0),
                mk(5, "Tear Through Reality", 2),
                mk(6, "Herald of Chayula", 0),
            ],
            ..Default::default()
        };
        let listed: Vec<u32> = summary.listed_groups().iter().map(|g| g.index).collect();
        assert_eq!(listed, [1, 2, 5]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_attributes() {
        let xml = r#"<?xml version="1.0"?><PathOfBuilding><Build mainSocketGroup="3" className="Ranger" ascendClassName="None" level="92" targetVersion="0_1"><PlayerStat/>"#;
        assert_eq!(attr(xml, "Build", "className").as_deref(), Some("Ranger"));
        assert_eq!(attr(xml, "Build", "level").as_deref(), Some("92"));
        // "className" is not the end of "ascendClassName".
        assert_eq!(
            attr(r#"<Build ascendClassName="Deadeye" className="Ranger">"#, "Build", "className").as_deref(),
            Some("Ranger")
        );
        assert_eq!(attr(r#"<Misc buildPath="C:/A &amp; B/"/>"#, "Misc", "buildPath").as_deref(), Some("C:/A & B/"));
        assert_eq!(attr(xml, "Build", "missing"), None);
        assert_eq!(attr(xml, "Items", "x"), None);
    }

    #[test]
    fn checks_installs() {
        let dir = std::env::temp_dir().join(format!("pover-pob-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Modules")).unwrap();
        assert_eq!(check_install(&dir), Err(InstallError::NotPob));
        std::fs::write(dir.join("Launch.lua"), "APP_NAME = \"Path of Building\"\n").unwrap();
        std::fs::write(dir.join("lua51.dll"), "").unwrap();
        std::fs::write(dir.join("Modules").join("Main.lua"), "").unwrap();
        assert_eq!(check_install(&dir), Err(InstallError::Poe1));
        std::fs::write(dir.join("Launch.lua"), "APP_NAME = \"Path of Building (PoE2)\"\n").unwrap();
        std::fs::write(dir.join("manifest.xml"), "<PoBVersion>\n\t<Version number=\"0.23.1\" branch=\"master\"/>")
            .unwrap();
        assert_eq!(check_install(&dir).unwrap().version, "0.23.1");
        let builds = dir.join("Builds");
        std::fs::create_dir_all(builds.join("League")).unwrap();
        std::fs::write(
            builds.join("League").join("Mine.xml"),
            r#"<?xml version="1.0"?><PathOfBuilding><Build className="Witch" ascendClassName="Infernalist" level="90">"#,
        )
        .unwrap();
        std::fs::write(builds.join("notes.txt"), "").unwrap();
        std::fs::write(builds.join("broken.xml"), "<html>").unwrap();
        let list = list_builds(&builds);
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].name.as_str(), list[0].folder.as_str()), ("Mine", "League"));
        assert_eq!(list[0].ascendancy.as_deref(), Some("Infernalist"));
        assert_eq!(list[0].level, Some(90));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn usual_dirs_start_with_the_installer() {
        let dirs = usual_dirs(|v| (v == "APPDATA").then(|| PathBuf::from(r"C:\Users\x\AppData\Roaming")));
        assert_eq!(dirs, vec![PathBuf::from(r"C:\Users\x\AppData\Roaming").join(FOLDER_NAME)]);
    }

    #[test]
    fn requests_are_json_lines() {
        assert_eq!(request_line(1, &Request::Ping), r#"{"id":1,"cmd":"ping"}"#);
        let set = Request::Set(Selection { group: Some(3), boss: Some(BossKind::Uber), ..Default::default() });
        assert_eq!(request_line(2, &set), r#"{"id":2,"cmd":"set","group":3,"boss":"Uber"}"#);
        let load = Request::Load { xml: "<x/>".into(), name: "a".into(), boss: None };
        assert_eq!(request_line(3, &load), r#"{"id":3,"cmd":"load","xml":"<x/>","name":"a"}"#);
        assert!(request_line(4, &Request::Compare { item: "a\nb".into(), slot: None }).contains(r#""item":"a\nb""#));
        let lines = Request::Lines { base: "Gold Ring".into(), lines: vec!["+10 to maximum Life".into()] };
        assert_eq!(
            request_line(5, &lines),
            r#"{"id":5,"cmd":"lines","base":"Gold Ring","lines":["+10 to maximum Life"]}"#
        );
    }

    #[test]
    fn lines_that_matter_to_the_build() {
        let gains: LineGains = serde_json::from_str(r#"{"slot":"Ring 1","gains":[120.5,0,35,4,1.5,9.8]}"#).unwrap();
        assert_eq!(gains.slot, "Ring 1");
        // At least 2, and at least 8% of the best (9.64): the life, the resistance and the 9.8.
        assert_eq!(gains.matter(), vec![true, false, true, false, false, true]);
        // Nothing helps (an item the build can't use): nothing is picked.
        let none = LineGains { slot: "Weapon 1".into(), gains: vec![0.0, 1.2, -3.0] };
        assert_eq!(none.matter(), vec![false, false, false]);
    }

    #[test]
    fn merges_selections() {
        let mut s = Selection { spec: Some(2), item_set: Some(3), group: Some(1), ..Default::default() };
        s.merge(&Selection { group: Some(4), ..Default::default() });
        assert_eq!((s.group, s.spec, s.item_set), (Some(4), Some(2), Some(3)));
        s.merge(&Selection { weapon_set: Some(2), ..Default::default() });
        assert_eq!((s.group, s.weapon_set), (Some(4), Some(2)));
        // Another loadout or item set has its own weapon set in use.
        s.merge(&Selection { loadout: Some("Endgame".into()), ..Default::default() });
        assert_eq!((s.spec, s.item_set, s.loadout.as_deref(), s.weapon_set), (None, None, Some("Endgame"), None));
        // Picks without a weapon set are sent as before.
        let json = serde_json::to_string(&Selection { group: Some(1), ..Default::default() }).unwrap();
        assert!(!json.contains("weapon_set"), "{json}");
    }

    #[test]
    fn reads_replies() {
        let reply: Reply = serde_json::from_str(
            r#"{"id":1,"ok":true,"result":{"level":92,"main_skill":"Lightning Arrow","groups":[{"index":2,"label":"Lightning Arrow","enabled":true,"skills":["Lightning Arrow"],"active":1}],"loadouts":[],"specs":[{"id":1,"title":"Default","active":true}],"item_sets":[],"skill_sets":[],"boss_kind":"Pinnacle","map":{"Hit":1200.5,"Dps":845127},"boss":{}}}"#,
        )
        .unwrap();
        let summary: Summary = serde_json::from_value(reply.result).unwrap();
        assert_eq!(summary.level, Some(92));
        assert_eq!(summary.groups[0].skills, ["Lightning Arrow"]);
        assert_eq!(summary.map.hit(), Some(1200.5));
        assert_eq!(summary.boss.dps(), None);
        let failed: Reply = serde_json::from_str(r#"{"id":2,"ok":false,"error":"no build loaded"}"#).unwrap();
        assert_eq!((failed.ok, failed.error.as_deref()), (false, Some("no build loaded")));
    }

    #[test]
    fn compares() {
        let stats = |hit: f64, dps: f64| Stats(HashMap::from([("Hit".into(), hit), ("Dps".into(), dps)]));
        let slot = |name: &str, dps: f64| SlotCompare {
            slot: name.into(),
            label: name.into(),
            current: None,
            map: BeforeAfter { before: stats(100.0, 1000.0), after: stats(100.0, 1000.0) },
            boss: BeforeAfter { before: stats(100.0, 1000.0), after: stats(100.0, dps) },
            map_changes: vec![],
            boss_changes: vec![],
        };
        let c = Compare { slots: vec![slot("Ring 1", 900.0), slot("Ring 2", 1100.0)], ..Default::default() };
        assert_eq!(c.best_slot().unwrap().slot, "Ring 2");
        // What an upgrade should improve ranks it: a faster item that does less damage is better for speed.
        let mut faster = slot("Weapon 1", 900.0);
        faster.boss.before.0.insert("Speed".into(), 2.0);
        faster.boss.after.0.insert("Speed".into(), 2.5);
        assert!(faster.score_for(UpgradeFocus::Damage) < 0.0);
        assert_eq!(faster.score_for(UpgradeFocus::Speed).round(), 25.0);
        assert_eq!(faster.score(), faster.score_for(UpgradeFocus::Balanced));
        let focus: UpgradeFocus = serde_json::from_str(r#""crit""#).unwrap();
        assert_eq!(focus, UpgradeFocus::Crit);
        assert_eq!(change(Some(1000.0), Some(1100.0)).map(|v| v.round()), Some(10.0));
        assert_eq!(change(Some(0.0), Some(5.0)), None);
        assert_eq!(change(None, Some(5.0)), None);
    }

    #[test]
    fn equipment_classes_are_item_types() {
        let types: Vec<&str> = crate::item_search::catalog().types.iter().map(|t| t.name.as_str()).collect();
        // The 1.0 shield classes come with the data made after 1.0; before, "Shields" covers them.
        for class in EQUIPMENT {
            assert!(types.iter().any(|t| crate::item::covers_class(t, class)), "{class}");
        }
        assert!(is_equipment("Rings") && !is_equipment("Waystones") && !is_equipment("Stackable Currency"));
    }

    #[test]
    fn decodes_build_codes() {
        // "PoB" in base64, both alphabets.
        assert_eq!(code_bytes("UG9C").as_deref(), Some(&b"PoB"[..]));
        assert_eq!(code_bytes(" UG9CPz8_\n").as_deref(), Some(&b"PoB???"[..]));
        assert_eq!(code_bytes("UG9CPz8/").as_deref(), Some(&b"PoB???"[..]));
        assert_eq!(code_bytes("https://pobb.in/abc"), None);
        assert_eq!(code_bytes("UG"), None);
    }

    #[test]
    fn writes_build_codes() {
        assert_eq!(code_text(b"PoB"), "UG9C");
        assert_eq!(code_text(b"PoB???"), "UG9CPz8_");
        assert_eq!(code_text(b"Po"), "UG8=");
        assert_eq!(code_text(b"P"), "UA==");
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(code_bytes(&code_text(&bytes)), Some(bytes));
    }

    #[test]
    fn gem_requests() {
        let edit = GemEdit::Support { group: 2, gem: 3, id: "Metadata/Items/Gems/SkillGemBrutalitySupport".into() };
        let line = request_line(
            7,
            &Request::Gems { edits: vec![edit.clone(), GemEdit::Level { group: 2, gem: 1, value: 20 }] },
        );
        assert_eq!(
            line,
            r#"{"id":7,"cmd":"gems","edits":[{"kind":"support","group":2,"gem":3,"id":"Metadata/Items/Gems/SkillGemBrutalitySupport"},{"kind":"level","group":2,"gem":1,"value":20}]}"#
        );
        assert_eq!(request_line(8, &Request::Skill { group: None }), r#"{"id":8,"cmd":"skill"}"#);
        assert!(request_line(9, &Request::TryGems { edit }).contains(r#""edit":{"kind":"support""#));
        assert_eq!(request_line(10, &Request::Export), r#"{"id":10,"cmd":"export"}"#);
    }

    #[test]
    fn passive_requests() {
        let edit = PassiveEdit::Alloc { node: 4242, mode: 1, attribute: Attribute::Dex };
        assert_eq!(
            request_line(3, &Request::Passives { edits: vec![edit, PassiveEdit::Refund { node: 7 }] }),
            r#"{"id":3,"cmd":"passives","edits":[{"kind":"alloc","node":4242,"mode":1,"attribute":"dex"},{"kind":"refund","node":7}]}"#
        );
        assert_eq!(request_line(4, &Request::TreeState), r#"{"id":4,"cmd":"tree_state"}"#);
        assert_eq!(
            request_line(9, &Request::TreeOf { version: "0_4".into() }),
            r#"{"id":9,"cmd":"tree_of","version":"0_4"}"#
        );
        assert_eq!(
            request_line(6, &Request::PlanPassives { edits: vec![PassiveEdit::Refund { node: 7 }] }),
            r#"{"id":6,"cmd":"plan_passives","edits":[{"kind":"refund","node":7}]}"#
        );
        assert_eq!(
            request_line(5, &Request::TryPassive { node: 9, mode: 0, attribute: Attribute::Int }),
            r#"{"id":5,"cmd":"try_passive","node":9,"mode":0,"attribute":"int"}"#
        );
        let tried: PassiveTry = serde_json::from_str(
            r#"{"slot":"","label":"Heavy Blade","nodes":[9,8],"boss":{"before":{"Dps":10},"after":{"Dps":12}}}"#,
        )
        .unwrap();
        assert_eq!(tried.nodes, vec![9, 8]);
        assert_eq!(tried.compare.boss.after.dps(), Some(12.0));
        let state: TreeState = serde_json::from_str(
            r#"{"version":"0_5","alloc":[[1,0],[2,1]],"paths":[[3,0]],"depends":[[1,2]],"attributes":[[2,"Dexterity",["+5 to Dexterity"]]],"points":{"used":2,"max":123}}"#,
        )
        .unwrap();
        assert_eq!(state.alloc, vec![(1, 0), (2, 1)]);
        assert_eq!(state.attributes[0].1, "Dexterity");
        assert!(state.own.is_none());
    }

    #[test]
    fn a_pictures_place_is_a_layer_or_a_part_of_one() {
        // PoB 0.25: a DDS sheet's layer, a part of a layer, and a WebP sheet's part; what Pover can't read is left out
        // without losing the tree.
        let tree: TreeData = serde_json::from_str(
            r#"{"version":"1_0","sheets":{"skills_64_64_BC1.dds.zst":{"Icon":3},"group-background_112_112_BC7.dds.zst":{"PSSkillFrame":[0,0,102,102,6]},"frame.webp":{"JewelFrameAllocated":[206,213,103,102,1],"Odd":"x","Short":[1,2]}}}"#,
        )
        .unwrap();
        assert_eq!(tree.sheets["skills_64_64_BC1.dds.zst"]["Icon"], ArtPlace { layer: 3, rect: None });
        assert_eq!(
            tree.sheets["group-background_112_112_BC7.dds.zst"]["PSSkillFrame"],
            ArtPlace { layer: 6, rect: Some([0, 0, 102, 102]) }
        );
        let frames = &tree.sheets["frame.webp"];
        assert_eq!(frames["JewelFrameAllocated"], ArtPlace { layer: 1, rect: Some([206, 213, 103, 102]) });
        assert_eq!((frames["Odd"].layer, frames["Short"].layer), (0, 0));
    }

    #[test]
    fn weapon_set_passives_in_every_set_take_the_trees_points_once() {
        let p = TreePoints { set1: 4, set2: 6, ..Default::default() };
        assert_eq!(p.shared(), 4);
        let p = TreePoints { set1: 4, set2: 6, set3: 5, ..Default::default() };
        assert_eq!(p.shared(), 9);
    }

    #[test]
    fn short_numbers() {
        assert_eq!(short_number(845.4), "845");
        assert_eq!(short_number(9999.0), "9999");
        assert_eq!(short_number(12_345.0), "12.3K");
        assert_eq!(short_number(845_127.0), "845K");
        assert_eq!(short_number(1_402_163.0), "1.40M");
        assert_eq!(short_number(-1_402_163.0), "-1.40M");
        assert_eq!(short_number(2_100_000_000.0), "2.10B");
    }

    /// `n` mods worth 100, 99, 98...: the even ones add damage, the odd ones defence.
    fn weights(category: &str, n: usize) -> Weights {
        Weights {
            slot: "Ring 1".into(),
            category: category.into(),
            mods: (0..n)
                .map(|i| {
                    let gain = 100.0 - i as f64;
                    ModWeight {
                        id: format!("explicit.stat_{i}"),
                        text: "+# to maximum Life".into(),
                        value: 10.0,
                        gain,
                        offence: if i % 2 == 0 { gain } else { 0.0 },
                        defence: if i % 2 == 0 { 0.0 } else { gain },
                    }
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn upgrade_search() {
        use crate::trade::{ListedWithin, ListingStatus};
        let mut w = weights("accessory.ring", 20);
        let ids = |mods: &[&ModWeight]| {
            mods.iter().map(|m| m.id.trim_start_matches("explicit.stat_").to_string()).collect::<Vec<_>>()
        };
        // The 6 best of each kind, best first.
        assert_eq!(ids(&w.searched()), ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11"]);
        // Only 2 mods add defence: 10 add damage.
        w.mods.iter_mut().skip(4).filter(|m| !m.is_offence()).for_each(|m| (m.offence, m.defence) = (m.gain, 0.0));
        assert_eq!(w.searched().iter().filter(|m| !m.is_offence()).count(), 2);
        let mut w = weights("accessory.ring", 20);
        assert_eq!(w.least(), 3);
        assert_eq!(weights("jewel", 5).least(), 2);
        assert_eq!(weights("accessory.ring", 2).least(), 2);

        // The mods searched are worth 94.5 on average: an item worn worth 300 takes 4 of them, 1000 at most 5.
        assert_eq!(w.needed(), 3);
        w.current_gain = Some(300.0);
        assert_eq!(w.needed(), 4);
        w.current_gain = Some(1000.0);
        assert_eq!(w.needed(), 5);

        // Split like the mods searched (about half each), or like the item worn.
        let g = w.groups(4);
        assert_eq!((g.offence.len(), g.defence.len(), g.offence_count, g.defence_count), (6, 6, 2, 2));
        (w.current_offence, w.current_defence) = (Some(200.0), Some(80.0));
        let g = w.groups(5);
        assert_eq!((g.offence_count, g.defence_count), (4, 1));
        (w.current_offence, w.current_defence) = (Some(200.0), Some(0.0));
        let g = w.groups(5);
        assert_eq!((g.offence_count, g.defence_count), (5, 0));

        let any = (ListingStatus::Available, ListedWithin::AnyTime);
        assert!(weights("accessory.ring", 0).search_body(3, any.0, any.1, None).is_none());
        (w.current_offence, w.current_defence) = (Some(200.0), Some(80.0));
        let body = w.search_body(4, ListingStatus::Securable, ListedWithin::Week, Some((50.0, None))).unwrap();
        let q = &body["query"];
        assert_eq!(q["status"]["option"], "securable");
        assert_eq!(q["stats"].as_array().unwrap().len(), 2);
        assert_eq!(q["stats"][0]["type"], "count");
        assert_eq!(q["stats"][0]["value"]["min"], 3);
        assert_eq!(q["stats"][0]["filters"].as_array().unwrap().len(), 6);
        assert_eq!(q["stats"][0]["filters"][0]["id"], "explicit.stat_0");
        assert_eq!(q["stats"][0]["filters"][0]["value"]["min"], 10.0);
        assert_eq!(q["stats"][1]["value"]["min"], 1);
        assert_eq!(q["stats"][1]["filters"][0]["id"], "explicit.stat_1");
        assert_eq!(q["filters"]["type_filters"]["filters"]["category"]["option"], "accessory.ring");
        assert_eq!(q["filters"]["type_filters"]["filters"]["rarity"]["option"], "nonunique");
        assert_eq!(q["filters"]["trade_filters"]["filters"]["price"], serde_json::json!({ "max": 50.0 }));
        assert_eq!(q["filters"]["trade_filters"]["filters"]["indexed"]["option"], "1week");
        assert_eq!(body["sort"], serde_json::json!({ "price": "asc" }));
        // A group no mod is needed from isn't sent.
        (w.current_offence, w.current_defence) = (Some(200.0), Some(0.0));
        let body = w.search_body(3, any.0, any.1, Some((2.0, Some("divine")))).unwrap();
        assert_eq!(body["query"]["stats"].as_array().unwrap().len(), 1);
        assert_eq!(
            body["query"]["filters"]["trade_filters"]["filters"]["price"],
            serde_json::json!({ "max": 2.0, "option": "divine" })
        );
        let body = w.search_body(3, any.0, any.1, None).unwrap();
        assert!(body["query"]["filters"].get("trade_filters").is_none());
    }

    #[test]
    fn listing_items_for_pob() {
        let answer = r#"{"result":[{"id":"abc","listing":{},"item":{
            "rarity":"Rare","name":"Gale Coil","typeLine":"Sapphire Ring","baseType":"Sapphire Ring","ilvl":81,
            "properties":[{"name":"[Quality]","values":[["+20%",1]]}],
            "requirements":[{"name":"Level","values":[["60",0]]},{"name":"[Intelligence|Int]","values":[["40",0]]}],
            "enchantMods":["Allocates Heavy Ammunition"],
            "implicitMods":["+[Resistances|25]% to [Cold] Resistance"],
            "fracturedMods":["+80 to maximum [Life|Life]"],
            "explicitMods":[{"description":"+30% to [Fire|Fire] Resistance"},"Adds 1 to 10 Lightning Damage\nto Attacks"],
            "corrupted":true}}]}"#;
        let texts = listing_item_texts(answer);
        let lines: Vec<&str> = texts["abc"].lines().collect();
        assert_eq!(
            lines,
            [
                "Rarity: Rare",
                "Gale Coil",
                "Sapphire Ring",
                "Item Level: 81",
                "Quality: 20",
                "LevelReq: 60",
                "Implicits: 2",
                "{enchant}Allocates Heavy Ammunition",
                "+25% to Cold Resistance",
                "{fractured}+80 to maximum Life",
                "+30% to Fire Resistance",
                "Adds 1 to 10 Lightning Damage",
                "to Attacks",
                "Corrupted",
            ]
        );
        assert!(listing_item_texts("not json").is_empty());
    }
}
