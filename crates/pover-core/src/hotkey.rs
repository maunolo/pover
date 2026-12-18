//! Hotkeys written as text ("F6", "Ctrl+Alt+D", "Capslock") and their Windows virtual-key codes.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Accelerator {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows virtual-key code of the main key.
    pub vk: u32,
}

impl Accelerator {
    pub const fn key(vk: u32) -> Self {
        Self { ctrl: false, alt: false, shift: false, vk }
    }

    /// Parses "Ctrl+Shift+F7". Returns `None` for empty text or an unknown key.
    pub fn parse(text: &str) -> Option<Self> {
        let mut acc = Self::key(0);
        for token in text.split('+').map(str::trim).filter(|t| !t.is_empty()) {
            match token.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => acc.ctrl = true,
                "alt" => acc.alt = true,
                "shift" => acc.shift = true,
                _ => {
                    if acc.vk != 0 {
                        return None; // two main keys
                    }
                    acc.vk = vk_of(token)?;
                }
            }
        }
        (acc.vk != 0).then_some(acc)
    }

    /// The canonical text form ("Ctrl+Alt+D").
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        parts.push(key_name(self.vk));
        parts.join("+")
    }
}

const NAMED: [(&str, u32); 20] = [
    ("Space", 0x20),
    ("Tab", 0x09),
    ("Enter", 0x0D),
    ("Backspace", 0x08),
    ("Delete", 0x2E),
    ("Insert", 0x2D),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Up", 0x26),
    ("Down", 0x28),
    ("Left", 0x25),
    ("Right", 0x27),
    ("CapsLock", 0x14),
    ("Escape", 0x1B),
    ("Backquote", 0xC0),
    ("Minus", 0xBD),
    ("Equal", 0xBB),
    ("Pause", 0x13),
];

/// Virtual-key code of a key name ("D", "7", "F12", "Space", "Capslock"...).
pub fn vk_of(token: &str) -> Option<u32> {
    let t = token.trim();
    let b = t.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = t.strip_prefix(['F', 'f']).and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    if let Some(n) = t.strip_prefix("Num").and_then(|n| n.parse::<u32>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    let low = t.to_ascii_lowercase();
    let alias = match low.as_str() {
        "return" => "enter",
        "esc" => "escape",
        "caps" | "capital" => "capslock",
        other => other,
    };
    NAMED.iter().find(|(n, _)| n.eq_ignore_ascii_case(alias)).map(|(_, vk)| *vk)
}

/// Every main key a hotkey can use (those [`key_name`] has a name for).
pub fn known_keys() -> impl Iterator<Item = u32> {
    (0x30..=0x39).chain(0x41..=0x5A).chain(0x60..=0x69).chain(0x70..=0x87).chain(NAMED.iter().map(|(_, vk)| *vk))
}

/// The main key of a press being recorded. `held` are the [`known_keys`] down as it came, `name` what the window
/// called it ("f5", "a", "!" for Shift+1: it depends on the keyboard's layout). The named key when it is held, else
/// the one key held, else the name alone (when the keys held can't be read). `None` when it can't be told.
pub fn pressed_key(held: &[u32], name: &str) -> Option<u32> {
    let named = vk_of(name);
    match held {
        [] => named,
        [one] => Some(*one),
        many => named.filter(|vk| many.contains(vk)),
    }
}

/// Display name of a virtual-key code (inverse of [`vk_of`]).
pub fn key_name(vk: u32) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        _ => NAMED.iter().find(|(_, v)| *v == vk).map(|(n, _)| n.to_string()).unwrap_or_else(|| format!("0x{vk:02X}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_accelerators() {
        assert_eq!(Accelerator::parse("F6"), Some(Accelerator::key(0x75)));
        let a = Accelerator::parse("ctrl+alt+d").unwrap();
        assert!(a.ctrl && a.alt && !a.shift);
        assert_eq!(a.vk, b'D' as u32);
        assert_eq!(a.label(), "Ctrl+Alt+D");
        assert_eq!(Accelerator::parse("Capslock").unwrap().vk, 0x14);
        assert_eq!(Accelerator::parse("CapsLock").unwrap().vk, 0x14);
        assert_eq!(Accelerator::parse(""), None);
        assert_eq!(Accelerator::parse("Ctrl"), None);
        assert_eq!(Accelerator::parse("A+B"), None);
        assert_eq!(key_name(0x7B), "F12");
    }

    #[test]
    fn a_recorded_press_takes_the_key_held() {
        // The window's name for the key wins when that key is held.
        assert_eq!(pressed_key(&[0x74], "f5"), Some(0x74));
        assert_eq!(pressed_key(&[0x41, 0x74], "f5"), Some(0x74));
        // Names that follow the layout (Shift+1 is "!", the key left of 1 is "'" on some keyboards): the key held.
        assert_eq!(pressed_key(&[0x31], "!"), Some(0x31));
        assert_eq!(pressed_key(&[0xC0], "'"), Some(0xC0));
        // The numpad's 1 is named like the top row's.
        assert_eq!(pressed_key(&[0x61], "1"), Some(0x61));
        // No key held to read: the name alone, if Pover knows it.
        assert_eq!(pressed_key(&[], "space"), Some(0x20));
        assert_eq!(pressed_key(&[], "pagedown"), Some(0x22));
        assert_eq!(pressed_key(&[], ","), None);
        // Two keys held and the name is neither: can't tell.
        assert_eq!(pressed_key(&[0x41, 0xC0], "'"), None);
        assert!(known_keys().all(|vk| !key_name(vk).starts_with("0x")));
        assert!(known_keys().any(|vk| vk == 0x14));
    }
}
