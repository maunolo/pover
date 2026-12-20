//! Over/under-level indicator: character level against area level, both from the log.
//! Same safe range Exile-UI uses for PoE2: 3 + level/16.

use crate::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelState {
    /// Not enough data (town, no level seen yet).
    None,
    Ok,
    /// On the edge of the safe range.
    Edge,
    Warn,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelInfo {
    pub char_level: Option<u32>,
    /// `None` in towns and hideouts.
    pub area_level: Option<u32>,
    pub state: LevelState,
    /// Character minus area level.
    pub diff: Option<i32>,
}

impl LevelInfo {
    pub fn new(char_level: Option<u32>, area_level: Option<u32>) -> Self {
        let diff = char_level.zip(area_level).map(|(c, a)| c as i32 - a as i32);
        let state = match (diff, char_level) {
            (Some(d), Some(c)) => level_state(d, c),
            _ => LevelState::None,
        };
        Self { char_level, area_level, state, diff }
    }

    /// "+2", "-1" or "0".
    /// The area's level against yours, as the scale under it reads ("+2": the area is 2 levels above you).
    pub fn diff_label(&self) -> String {
        match self.diff.map(|d| -d) {
            Some(d) if d > 0 => format!("+{d}"),
            Some(d) => d.to_string(),
            None => String::new(),
        }
    }

    pub fn state_label(&self) -> &'static str {
        match self.state {
            LevelState::None => tr!("No level data"),
            // Over the area inside the safe range: full experience, and the area is behind you, so move on.
            LevelState::Ok if self.diff.unwrap_or(0) > 0 => tr!("Ahead: you can move on"),
            LevelState::Ok => tr!("Good level"),
            LevelState::Edge => tr!("On the edge"),
            _ if self.diff.unwrap_or(0) > 0 => tr!("Too far ahead: less experience"),
            _ => tr!("Below the area level"),
        }
    }

    /// What being over the area means, short, for a line that already has the levels ("1 over · you can move
    /// on"): `None` when you aren't over it.
    pub fn pace_hint(&self) -> Option<&'static str> {
        self.diff.filter(|d| *d > 0).map(|_| tr!("you can move on"))
    }
}

/// The same safe range on both sides, as the game's experience penalty has it: under or over the area by more
/// than 3 + level/16 costs experience.
fn level_state(diff: i32, char_level: u32) -> LevelState {
    let gap = 3 + (char_level / 16) as i32 - diff.abs();
    match gap {
        g if g > 0 => LevelState::Ok,
        0 => LevelState::Edge,
        -1 => LevelState::Warn,
        _ => LevelState::Danger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        assert_eq!(LevelInfo::new(Some(10), Some(10)).state, LevelState::Ok);
        assert_eq!(LevelInfo::new(Some(10), Some(13)).state, LevelState::Edge);
        assert_eq!(LevelInfo::new(Some(10), Some(14)).state, LevelState::Warn);
        assert_eq!(LevelInfo::new(Some(10), Some(16)).state, LevelState::Danger);
        // Over the area: the same range (1 over at level 31 is fine, 7 over costs experience).
        assert_eq!(LevelInfo::new(Some(11), Some(10)).state, LevelState::Ok);
        assert_eq!(LevelInfo::new(Some(31), Some(30)).state, LevelState::Ok);
        assert_eq!(LevelInfo::new(Some(13), Some(10)).state, LevelState::Edge);
        assert_eq!(LevelInfo::new(Some(14), Some(10)).state, LevelState::Warn);
        assert_eq!(LevelInfo::new(Some(40), Some(33)).state, LevelState::Danger);
        assert_eq!(LevelInfo::new(Some(10), None).state, LevelState::None);
        // The area against you: 2 below.
        assert_eq!(LevelInfo::new(Some(12), Some(10)).diff_label(), "-2");
        assert_eq!(LevelInfo::new(Some(10), Some(12)).diff_label(), "+2");
    }
}
