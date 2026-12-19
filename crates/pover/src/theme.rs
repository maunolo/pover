//! Look of every window. The colours come from the palette the player picked in Settings → Appearance (a preset,
//! optionally with an accent colour of their own); "Slate" is mockup D in docs/mockups. Each colour is a function
//! returning hex RGB for `gpui::rgb`; use [`with_alpha`] for `gpui::rgba`. A change applies to every window at the
//! next frame ([`apply`], then refresh the windows).

use std::sync::RwLock;

/// Every colour the windows use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    // Surfaces.
    pub bg: u32,
    pub side: u32,
    pub panel: u32,
    pub panel_hi: u32,
    pub raised: u32,
    pub border: u32,
    pub border_hi: u32,
    /// Item cards in the price check (the game's tooltip stand-in).
    pub card: u32,
    // Text.
    pub text: u32,
    pub muted: u32,
    pub faint: u32,
    // Accent: only the current item and the main actions.
    pub accent: u32,
    pub accent_hi: u32,
    pub accent_ink: u32,
    pub accent_dim: u32,
    // States. Red is only for danger.
    pub good: u32,
    pub warn: u32,
    pub danger: u32,
    pub info: u32,
    pub gold: u32,
    // Step kind tags.
    pub tag_boss: u32,
    pub tag_quest: u32,
    pub tag_travel: u32,
    pub tag_town: u32,
    /// Chips and tags drawn with an outline too (high contrast).
    pub outlines: bool,
}

/// A palette the player can pick.
pub struct Preset {
    pub id: &'static str,
    pub palette: Palette,
}

const STATES: (u32, u32, u32, u32, u32) = (0x4ade80, 0xfbbf24, 0xf87171, 0x7cc4ff, 0xf5c86a);

/// The default: cool slate with a teal accent.
pub const SLATE: Palette = Palette {
    bg: 0x111216,
    side: 0x0d0e11,
    panel: 0x17191d,
    panel_hi: 0x1f2227,
    raised: 0x2b2e35,
    border: 0x24262c,
    border_hi: 0x33363d,
    card: 0x141619,
    text: 0xeceef1,
    muted: 0x9ba1ac,
    faint: 0x7d838e,
    accent: 0x2dd4bf,
    accent_hi: 0x5eead4,
    accent_ink: 0x03211d,
    accent_dim: 0x1f8f81,
    good: STATES.0,
    warn: STATES.1,
    danger: STATES.2,
    info: STATES.3,
    gold: STATES.4,
    tag_boss: 0xf87171,
    tag_quest: 0xf5c86a,
    tag_travel: 0x7cc4ff,
    tag_town: 0xa78bfa,
    outlines: false,
};

/// Warm charcoal with an orange accent, like the game's own torchlit menus.
const EMBER: Palette = Palette {
    bg: 0x17110c,
    side: 0x110c08,
    panel: 0x201811,
    panel_hi: 0x2b2118,
    raised: 0x3d3024,
    border: 0x33281e,
    border_hi: 0x4a3a2b,
    card: 0x1b140e,
    text: 0xf2ece5,
    muted: 0xb0a596,
    faint: 0x94887a,
    // Copper: well off the pale lemon of warnings and the rare items' yellow (an amber accent read as both), and
    // far lighter than the uniques' dark brown-orange (0xaf6025); game names in text use a pale tint of it
    // ([`highlight`]). Picked controls carry a ✓ or a bar as well, so the hue never has to tell them apart alone.
    // Prices keep a pale cream gold, near grey in hue.
    accent: 0xf0883e,
    accent_hi: 0xf6ad74,
    accent_ink: 0x2a1204,
    accent_dim: 0xa85a22,
    gold: 0xf3e4b8,
    // Warnings a pale lemon: lighter and greener than the accent.
    warn: 0xfef08a,
    ..SLATE
};

/// Deep violet surfaces with a lavender accent.
const TWILIGHT: Palette = Palette {
    bg: 0x120f1e,
    side: 0x0c0a15,
    panel: 0x1a1628,
    panel_hi: 0x231e35,
    raised: 0x322b4a,
    border: 0x2a243d,
    border_hi: 0x3d3557,
    card: 0x161323,
    text: 0xeeedf5,
    muted: 0xa39fb5,
    faint: 0x88829c,
    // Periwinkle: bluer than the game's chaos purple and the ascendancy chips.
    accent: 0x8f9cff,
    accent_hi: 0xb8c0ff,
    accent_ink: 0x0e1236,
    accent_dim: 0x5260cc,
    tag_town: 0xf0abfc,
    ..SLATE
};

/// Blue-grey surfaces with a sky-blue accent.
const FROST: Palette = Palette {
    // Clearly blue surfaces: its own theme, not Slate with a blue accent.
    bg: 0x0a1729,
    side: 0x06101f,
    panel: 0x10223a,
    panel_hi: 0x172d4b,
    raised: 0x223f66,
    border: 0x1f3a5e,
    border_hi: 0x31598a,
    card: 0x0d1c32,
    text: 0xe8f2fc,
    muted: 0xa2b6cc,
    faint: 0x8196ad,
    accent: 0x60a5fa,
    accent_hi: 0x93c5fd,
    accent_ink: 0x04162b,
    accent_dim: 0x2f6fd0,
    info: 0x67e8f9,
    tag_travel: 0x67e8f9,
    ..SLATE
};

/// Black surfaces, brighter text and borders: the most contrast.
const CONTRAST: Palette = Palette {
    bg: 0x000000,
    side: 0x000000,
    panel: 0x0c0c0e,
    panel_hi: 0x17181b,
    raised: 0x2f3238,
    border: 0x686d78,
    border_hi: 0x9096a2,
    card: 0x08080a,
    text: 0xffffff,
    muted: 0xe6eaf0,
    faint: 0xcfd5de,
    accent: 0x3ee6d0,
    accent_hi: 0x7ff3e3,
    accent_ink: 0x001f1b,
    accent_dim: 0x22a898,
    good: 0x5ef08f,
    warn: 0xffcb3d,
    danger: 0xff8a8a,
    info: 0x8fd0ff,
    gold: 0xffd27a,
    tag_boss: 0xff9a9a,
    tag_quest: 0xffd98a,
    tag_travel: 0x9fd8ff,
    tag_town: 0xc9b6ff,
    outlines: true,
    ..SLATE
};

pub const PRESETS: &[Preset] = &[
    Preset { id: "slate", palette: SLATE },
    Preset { id: "ember", palette: EMBER },
    Preset { id: "twilight", palette: TWILIGHT },
    Preset { id: "frost", palette: FROST },
    Preset { id: "contrast", palette: CONTRAST },
];

/// Accent colours offered next to the presets' own.
pub const ACCENTS: &[(&str, u32)] = &[
    ("Teal", 0x2dd4bf),
    ("Amber", 0xf5a524),
    ("Orange", 0xfb923c),
    ("Violet", 0xa78bfa),
    ("Blue", 0x60a5fa),
    ("Pink", 0xf472b6),
    ("Lime", 0xa3e635),
    ("Yellow", 0xfacc15),
    ("Silver", 0xcbd5e1),
];

static CURRENT: RwLock<Palette> = RwLock::new(SLATE);

/// The palette in use.
pub fn current() -> Palette {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

/// The palette of a preset (the default for an unknown id), with the accent replaced when one is given.
pub fn palette(preset: &str, accent: Option<u32>) -> Palette {
    let mut p = PRESETS.iter().find(|p| p.id == preset).map_or(SLATE, |p| p.palette);
    if let Some(a) = accent {
        p.accent = a;
        p.accent_hi = mix(a, 0xffffff, 0.3);
        p.accent_dim = mix(a, 0x000000, 0.38);
        // Text on the accent: near black on a light accent, near white on a dark one.
        p.accent_ink = if luminance(a) > 0.18 { mix(a, 0x000000, 0.86) } else { mix(a, 0xffffff, 0.92) };
        // A pink or magenta accent next to the danger red: the red moves to a warmer, orange-red hue, so an alert
        // and a picked control (or "Back to my step") never look alike.
        let (hue, _) = hue_sat(a);
        if hue >= 290. && close_hues(a, p.danger, 40.) {
            p.danger = WARM_DANGER;
        }
    }
    p
}

/// The danger colour beside a pink accent: still read as an alert, a quarter turn of hue away from pink.
const WARM_DANGER: u32 = 0xff7043;

/// The palette the settings ask for.
pub fn from_config(c: &pover_core::config::AppearanceConfig) -> Palette {
    palette(&c.theme, c.accent.as_deref().and_then(parse_hex))
}

/// Uses a palette from the next frame on (the caller refreshes the windows).
pub fn apply(p: Palette) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = p;
}

/// "#2dd4bf", "2DD4BF" or "#2d4" as hex RGB.
pub fn parse_hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    let t: String = match t.len() {
        3 => t.chars().flat_map(|c| [c, c]).collect(),
        6 => t.to_string(),
        _ => return None,
    };
    u32::from_str_radix(&t, 16).ok()
}

pub fn to_hex(c: u32) -> String {
    format!("#{:06x}", c & 0xffffff)
}

fn channels(c: u32) -> [f32; 3] {
    [((c >> 16) & 0xff) as f32, ((c >> 8) & 0xff) as f32, (c & 0xff) as f32]
}

/// `a` moved toward `b` by `t` (0.0 to 1.0).
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (a, b) = (channels(a), channels(b));
    let c: Vec<u32> = (0..3).map(|i| (a[i] + (b[i] - a[i]) * t).round().clamp(0., 255.) as u32).collect();
    (c[0] << 16) | (c[1] << 8) | c[2]
}

/// Relative luminance, 0.0 (black) to 1.0 (white).
pub fn luminance(c: u32) -> f32 {
    let lin = |v: f32| {
        let v = v / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let [r, g, b] = channels(c);
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// Hue in degrees (0–360) and saturation (0–1) of a colour.
fn hue_sat(c: u32) -> (f32, f32) {
    let [r, g, b] = channels(c).map(|v| v / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1e-6 {
        return (0., 0.);
    }
    let h = if max == r {
        60. * (((g - b) / d).rem_euclid(6.))
    } else if max == g {
        60. * ((b - r) / d + 2.)
    } else {
        60. * ((r - g) / d + 4.)
    };
    (h, d / max)
}

/// Whether two saturated colours have about the same hue (`within` degrees), so one could pass for the other.
pub fn close_hues(a: u32, b: u32, within: f32) -> bool {
    let ((ha, sa), (hb, sb)) = (hue_sat(a), hue_sat(b));
    let d = (ha - hb).abs();
    sa > 0.35 && sb > 0.35 && d.min(360. - d) <= within
}

macro_rules! colours {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {
        $( $(#[$m])* pub fn $name() -> u32 { current().$name } )*
    };
}

colours!(
    bg, side, panel, panel_hi, raised, border, border_hi, card, text, muted, faint, accent, accent_hi, accent_ink,
    accent_dim, good, warn, danger, info, gold, tag_boss, tag_quest, tag_travel, tag_town,
);

/// Whether chips and tags have an outline (high contrast).
pub fn outlines() -> bool {
    current().outlines
}

/// The game's unique-item orange, which a game name in the text must not pass for.
const UNIQUE_ORANGE: u32 = 0xaf6025;

/// Game names picked out in a text (a boss, an area to reach): the bright accent, unless its hue is the uniques'
/// orange (Ember, a custom copper), where a boss name would read as a unique item: then a pale tint of it.
#[allow(dead_code)] // For the campaign page's game names (main_window.rs).
pub fn highlight() -> u32 {
    if close_hues(accent(), UNIQUE_ORANGE, 25.) { mix(accent_hi(), text(), 0.6) } else { accent_hi() }
}

/// Selection behind text in inputs (RGBA): the accent, a quarter opaque.
pub fn selection() -> u32 {
    with_alpha(accent(), 0.25)
}

/// Labels: condensed, ships with Windows. Numbers, keys and commands: monospace.
pub const FONT_UI: &str = "Bahnschrift";
pub const FONT_MONO: &str = "Cascadia Mono";
/// Symbols drawn in one color (the skull would otherwise come from the color emoji font and ignore its color).
pub const FONT_SYMBOL: &str = "Segoe UI Symbol";
/// Windows' own caption button glyphs (minimize, close).
pub const FONT_CAPTION: &str = "Segoe MDL2 Assets";

/// `rgb` hex with an alpha from 0.0 to 1.0, for `gpui::rgba`.
pub fn with_alpha(hex: u32, alpha: f32) -> u32 {
    (hex << 8) | ((alpha.clamp(0.0, 1.0) * 255.0).round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_accent_derives_its_shades() {
        let p = palette("slate", Some(0xf472b6));
        assert_eq!(p.accent, 0xf472b6);
        assert!(luminance(p.accent_hi) > luminance(p.accent));
        assert!(luminance(p.accent_dim) < luminance(p.accent));
        // A light accent gets dark text.
        assert!(luminance(p.accent_ink) < 0.05);
        assert_eq!(palette("nope", None), SLATE);
        assert_eq!(palette("ember", None).accent, 0xf0883e);
    }

    #[test]
    fn close_hues_are_told() {
        // Amber against the warning yellow, pink against the danger red: close. Teal against either: not.
        assert!(close_hues(0xf5a524, SLATE.warn, 20.));
        assert!(close_hues(0xf472b6, SLATE.danger, 35.));
        assert!(!close_hues(0x2dd4bf, SLATE.warn, 20.));
        assert!(!close_hues(0xcbd5e1, SLATE.danger, 35.), "a grey has no hue to mix up");
    }

    #[test]
    fn a_pink_accent_moves_the_danger_red_away() {
        let p = palette("slate", Some(0xf472b6));
        assert_eq!(p.danger, WARM_DANGER);
        assert!(!close_hues(p.accent, p.danger, 35.));
        // Other accents keep the preset's red.
        assert_eq!(palette("slate", Some(0x60a5fa)).danger, SLATE.danger);
        // The Ember accent is told from its warnings and the rare items' yellow.
        let e = palette("ember", None);
        assert!(!close_hues(e.accent, e.warn, 20.));
        assert!(!close_hues(e.accent, 0xffff77, 20.));
    }

    #[test]
    fn hex_colours_parse() {
        assert_eq!(parse_hex("#2dd4bf"), Some(0x2dd4bf));
        assert_eq!(parse_hex("2DD4BF"), Some(0x2dd4bf));
        assert_eq!(parse_hex("#fff"), Some(0xffffff));
        assert_eq!(parse_hex("#ggg"), None);
        assert_eq!(to_hex(0x2dd4bf), "#2dd4bf");
    }
}
