//! Reader for the game's `Client.txt`.
//!
//! Only reads the log file the game itself writes to disk (the approach GGG accepts for overlays).
//! Nothing here touches the game process.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

/// How much of the end of the file is read on startup to recover the current area and level.
const BACKSCAN_BYTES: u64 = 3 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    /// Entered an area. `initial` = recovered from history when the reader started.
    Area {
        area_id: String,
        area_level: u32,
        seed: Option<String>,
        initial: bool,
    },
    Level {
        character: String,
        class_name: String,
        level: u32,
        initial: bool,
    },
    Death {
        character: String,
        initial: bool,
    },
    /// Back at the login / character selection screen (or the game just started).
    Login {
        initial: bool,
    },
    /// The character received a permanent bonus ("+10% to [Resistances|Cold Resistance]."). Older game versions
    /// leave out the character. `area` is where it happened.
    Bonus {
        character: Option<String>,
        area: Option<String>,
        text: String,
        initial: bool,
    },
    /// A boss said its dying words, which finish this guide step (see [`crate::progress`]).
    BossDefeated {
        step_id: String,
        initial: bool,
    },
}

impl LogEvent {
    pub fn is_initial(&self) -> bool {
        match self {
            LogEvent::Area { initial, .. }
            | LogEvent::Level { initial, .. }
            | LogEvent::Death { initial, .. }
            | LogEvent::Login { initial }
            | LogEvent::Bonus { initial, .. }
            | LogEvent::BossDefeated { initial, .. } => *initial,
        }
    }

    fn with_initial(mut self, value: bool) -> Self {
        match &mut self {
            LogEvent::Area { initial, .. }
            | LogEvent::Level { initial, .. }
            | LogEvent::Death { initial, .. }
            | LogEvent::Login { initial }
            | LogEvent::Bonus { initial, .. }
            | LogEvent::BossDefeated { initial, .. } => *initial = value,
        }
        self
    }
}

static RE_AREA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"Generating level (\d+) area "([^"]+)"(?: with seed (\d+))?"#).unwrap());
static RE_LEVEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] : (.+?) \(([^)]+)\) is now level (\d+)").unwrap());
static RE_DEATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\] : (.+?) (?:has been slain|has committed suicide).?$").unwrap());
static RE_BONUS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] : (?:(\S+) has|You have) received (.+)$").unwrap());
/// NPC speech: "] Count Geonor: After! All! ..." (system lines have no speaker: "] : ...").
static RE_SPEECH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\] ([^:\]]+): (.+)$").unwrap());
static RE_LOGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)connected to [^ ]*\.login\.|\*{5} LOG FILE OPENING").unwrap());

/// Area ids the game logs wrongly (same fix Exile-UI uses).
fn fix_area_id(raw: &str) -> String {
    let mut id = raw.to_lowercase();
    match id.as_str() {
        "c_g2_9_2_" => id = "c_g2_9_2".into(),
        "c_g3_16_" => id = "c_g3_16".into(),
        _ => {}
    }
    // Some areas show up with a "c_" prefix ("c_g1_1"); the data uses the id without it.
    let b = id.as_bytes();
    if b.len() > 3 && b.starts_with(b"c_") && matches!(b[2], b'g' | b'p') && b[3].is_ascii_digit() {
        id.drain(..2);
    }
    id
}

/// Parses one log line. Returned events have `initial = false`.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    if let Some(m) = RE_AREA.captures(line) {
        return Some(LogEvent::Area {
            area_id: fix_area_id(&m[2]),
            area_level: m[1].parse().unwrap_or(0),
            seed: m.get(3).map(|s| s.as_str().to_string()),
            initial: false,
        });
    }
    if let Some(m) = RE_LEVEL.captures(line) {
        return Some(LogEvent::Level {
            character: m[1].trim().to_string(),
            class_name: m[2].trim().to_string(),
            level: m[3].parse().unwrap_or(0),
            initial: false,
        });
    }
    if let Some(m) = RE_DEATH.captures(line) {
        return Some(LogEvent::Death { character: m[1].trim().to_string(), initial: false });
    }
    if let Some(m) = RE_BONUS.captures(line) {
        return Some(LogEvent::Bonus {
            character: m.get(1).map(|c| c.as_str().to_string()),
            area: None,
            text: m[2].trim().to_string(),
            initial: false,
        });
    }
    if let Some(m) = RE_SPEECH.captures(line)
        && crate::progress::is_tracked_speaker(&m[1])
    {
        return crate::progress::boss_defeated(&m[1], &m[2])
            .map(|step| LogEvent::BossDefeated { step_id: step.to_string(), initial: false });
    }
    if RE_LOGIN.is_match(line) {
        return Some(LogEvent::Login { initial: false });
    }
    None
}

/// Follows a `Client.txt` from its end, like `tail -f`.
pub struct LogTail {
    path: PathBuf,
    /// Byte offset already read. `None` = history not recovered yet (file was not readable).
    offset: Option<u64>,
    /// Bytes after the last newline (a line the game is still writing).
    partial: Vec<u8>,
    /// Tracked character, lowercase. Empty = any.
    character: String,
    /// Last area seen, for the bonuses received in it.
    area: Option<String>,
}

impl LogTail {
    pub fn new(path: impl Into<PathBuf>, character: &str) -> Self {
        Self {
            path: path.into(),
            offset: None,
            partial: Vec::new(),
            character: character.trim().to_lowercase(),
            area: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn is_tracked(&self, character: &str) -> bool {
        self.character.is_empty() || character.to_lowercase() == self.character
    }

    /// Whether an event is about another character than the tracked one.
    fn is_other_character(&self, ev: &LogEvent) -> bool {
        match ev {
            LogEvent::Level { character, .. } | LogEvent::Death { character, .. } => !self.is_tracked(character),
            LogEvent::Bonus { character: Some(c), .. } => !self.is_tracked(c),
            _ => false,
        }
    }

    /// Keeps track of the current area and tags bonuses with it.
    fn place(&mut self, ev: &mut LogEvent) {
        match ev {
            LogEvent::Area { area_id, .. } => self.area = Some(area_id.clone()),
            LogEvent::Bonus { area, .. } => area.clone_from(&self.area),
            _ => {}
        }
    }

    /// Recovers the current state from the end of the file and starts following from there.
    /// Only the last area, the last level of the tracked character, the bonuses received and a trailing login
    /// are returned.
    pub fn recover(&mut self) -> io::Result<Vec<LogEvent>> {
        let mut file = File::open(&self.path)?;
        let size = file.metadata()?.len();
        let start = size.saturating_sub(BACKSCAN_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut buf = Vec::with_capacity((size - start) as usize);
        file.take(size - start).read_to_end(&mut buf)?;
        self.offset = Some(size);
        self.partial.clear();

        let text = String::from_utf8_lossy(&buf);
        let mut last_area = None;
        let mut last_level = None;
        let mut bonuses = Vec::new();
        let mut login_after_area = false;
        self.area = None;
        for line in text.lines() {
            let Some(mut ev) = parse_line(line) else { continue };
            self.place(&mut ev);
            if self.is_other_character(&ev) {
                continue;
            }
            match ev {
                LogEvent::Area { .. } => {
                    last_area = Some(ev);
                    login_after_area = false;
                }
                LogEvent::Login { .. } => login_after_area = true,
                LogEvent::Level { .. } => last_level = Some(ev),
                LogEvent::Bonus { .. } => bonuses.push(ev),
                _ => {}
            }
        }
        let mut out = Vec::new();
        out.extend(last_level.map(|e| e.with_initial(true)));
        out.extend(bonuses.into_iter().map(|e| e.with_initial(true)));
        out.extend(last_area.map(|e| e.with_initial(true)));
        // Last thing in the log is a login with no area after it: the player is at character selection.
        if login_after_area {
            out.push(LogEvent::Login { initial: true });
        }
        Ok(out)
    }

    /// Reads what the game appended since the last call.
    pub fn poll(&mut self) -> io::Result<Vec<LogEvent>> {
        let Some(offset) = self.offset else {
            return self.recover();
        };
        let size = match std::fs::metadata(&self.path) {
            Ok(m) => m.len(),
            // The file can vanish for a moment while the game recreates it.
            Err(_) => return Ok(Vec::new()),
        };
        let offset = if size < offset {
            // Truncated or recreated (new session): start over from the top.
            self.partial.clear();
            0
        } else {
            offset
        };
        if size == offset {
            self.offset = Some(size);
            return Ok(Vec::new());
        }
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::with_capacity((size - offset) as usize);
        file.take(size - offset).read_to_end(&mut buf)?;
        self.offset = Some(offset + buf.len() as u64);
        self.partial.extend_from_slice(&buf);

        let mut out = Vec::new();
        let Some(last_nl) = self.partial.iter().rposition(|&b| b == b'\n') else {
            return Ok(out);
        };
        let complete: Vec<u8> = self.partial.drain(..=last_nl).collect();
        for line in String::from_utf8_lossy(&complete).lines() {
            let Some(mut ev) = parse_line(line) else { continue };
            self.place(&mut ev);
            if !self.is_other_character(&ev) {
                out.push(ev);
            }
        }
        Ok(out)
    }
}

/// Campaign areas (acts 1–6). Atlas, hideouts and endgame towns are not campaign.
pub fn is_campaign_area(area_id: &str) -> bool {
    let b = area_id.as_bytes();
    b.len() > 2 && b[0] == b'g' && (b'1'..=b'6').contains(&b[1]) && b[2] == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_area_lines() {
        let ev = parse_line(
            r#"2026/12/01 20:00:00 123 abc [DEBUG Client 1] Generating level 2 area "C_G1_2" with seed 4242"#,
        );
        assert_eq!(
            ev,
            Some(LogEvent::Area { area_id: "g1_2".into(), area_level: 2, seed: Some("4242".into()), initial: false })
        );
        let ev = parse_line(r#"[DEBUG] Generating level 45 area "c_g2_9_2_" with seed 1"#);
        assert!(matches!(ev, Some(LogEvent::Area { area_id, .. }) if area_id == "g2_9_2"));
    }

    #[test]
    fn parses_level_death_and_login() {
        let ev = parse_line("2026/12/01 20:00:00 1 2 [INFO Client 3] : Exile Name (Ranger) is now level 12");
        assert_eq!(
            ev,
            Some(LogEvent::Level {
                character: "Exile Name".into(),
                class_name: "Ranger".into(),
                level: 12,
                initial: false
            })
        );
        let ev = parse_line("2026/12/01 20:00:00 1 2 [INFO Client 3] : Exile Name has been slain.");
        assert_eq!(ev, Some(LogEvent::Death { character: "Exile Name".into(), initial: false }));
        assert!(matches!(parse_line("***** LOG FILE OPENING *****"), Some(LogEvent::Login { .. })));
        assert!(matches!(
            parse_line("Connected to sjc01.login.pathofexile2.com in 40ms."),
            Some(LogEvent::Login { .. })
        ));
        assert_eq!(parse_line("random noise"), None);
    }

    #[test]
    fn parses_bonuses_and_dying_words() {
        let ev = parse_line("2026/12/01 20:00:00 1 2 [INFO Client 3] : Hero has received +1 [Charm] Slot.");
        assert_eq!(
            ev,
            Some(LogEvent::Bonus {
                character: Some("Hero".into()),
                area: None,
                text: "+1 [Charm] Slot.".into(),
                initial: false
            })
        );
        let ev = parse_line("x [INFO Client 3] : You have received 2 Passive Skill Points.");
        assert!(matches!(ev, Some(LogEvent::Bonus { character: None, text, .. }) if text == "2 Passive Skill Points."));
        let ev = parse_line("x [INFO Client 3] Count Geonor: After! All! I've! Given! You!");
        assert_eq!(ev, Some(LogEvent::BossDefeated { step_id: "a1-23".into(), initial: false }));
        assert_eq!(parse_line("x [INFO Client 3] Count Geonor: Easy prey!"), None);
        assert_eq!(parse_line("x [INFO Client 3] Renly: Here's what I've got."), None);
    }

    #[test]
    fn campaign_area_ids() {
        assert!(is_campaign_area("g1_town"));
        assert!(is_campaign_area("g4_2"));
        assert!(!is_campaign_area("hideoutfelled"));
        assert!(!is_campaign_area("g8_town"));
        assert!(!is_campaign_area("mapbluff"));
    }

    #[test]
    fn tail_recovers_then_follows() {
        let dir = std::env::temp_dir().join(format!("pover-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Client.txt");
        let mut f = File::create(&path).unwrap();
        writeln!(f, r#"x Generating level 1 area "g1_1" with seed 1"#).unwrap();
        writeln!(f, "x] : Hero (Monk) is now level 2").unwrap();
        writeln!(f, "x] : Other (Witch) is now level 30").unwrap();
        writeln!(f, r#"x Generating level 2 area "g1_town" with seed 2"#).unwrap();
        drop(f);

        let mut tail = LogTail::new(&path, "hero");
        let evs = tail.recover().unwrap();
        assert_eq!(evs.len(), 2);
        assert!(matches!(&evs[0], LogEvent::Level { level: 2, initial: true, .. }));
        assert!(matches!(&evs[1], LogEvent::Area { area_id, initial: true, .. } if area_id == "g1_town"));

        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(f, "x] : Hero (Monk) is now level 3\nx] : Other (Witch) is now level 31\npartial line wit").unwrap();
        drop(f);
        let evs = tail.poll().unwrap();
        assert_eq!(
            evs,
            vec![LogEvent::Level { character: "Hero".into(), class_name: "Monk".into(), level: 3, initial: false }]
        );

        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, "h no event\nx] : Hero has been slain.").unwrap();
        drop(f);
        let evs = tail.poll().unwrap();
        assert_eq!(evs, vec![LogEvent::Death { character: "Hero".into(), initial: false }]);

        // Bonuses carry the area they were received in; other characters' are left out.
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        writeln!(f, r#"x Generating level 2 area "g1_2" with seed 3"#).unwrap();
        writeln!(f, "x] : Other has received +30 to [Spirit|Spirit].").unwrap();
        writeln!(f, "x] : Hero has received +10% to [Resistances|Cold Resistance].").unwrap();
        drop(f);
        let evs = tail.poll().unwrap();
        assert_eq!(evs.len(), 2);
        assert!(
            matches!(&evs[1], LogEvent::Bonus { area: Some(a), character: Some(c), .. } if a == "g1_2" && c == "Hero")
        );

        // Recovering from history keeps them too.
        let mut tail = LogTail::new(&path, "hero");
        let evs = tail.recover().unwrap();
        assert!(evs.iter().any(|e| matches!(e, LogEvent::Bonus { area: Some(a), initial: true, .. } if a == "g1_2")));
        std::fs::remove_dir_all(&dir).ok();
    }
}
