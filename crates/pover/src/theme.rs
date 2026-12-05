//! Look of every window: "Slate Compact" (mockup D in docs/mockups). Hex RGB values for `gpui::rgb`;
//! use [`with_alpha`] for `gpui::rgba`.

/// Surfaces.
pub const BG: u32 = 0x111216;
pub const SIDE: u32 = 0x0d0e11;
pub const PANEL: u32 = 0x17191d;
pub const PANEL_HI: u32 = 0x1f2227;
pub const RAISED: u32 = 0x2b2e35;
pub const BORDER: u32 = 0x24262c;
pub const BORDER_HI: u32 = 0x33363d;

/// Text.
pub const TEXT: u32 = 0xeceef1;
pub const MUTED: u32 = 0x9ba1ac;
pub const FAINT: u32 = 0x656b76;

/// Teal accent: only the current item and the main actions.
pub const ACCENT: u32 = 0x2dd4bf;
pub const ACCENT_HI: u32 = 0x5eead4;
pub const ACCENT_INK: u32 = 0x03211d;
pub const ACCENT_DIM: u32 = 0x1f8f81;

/// States. Red is only for danger.
pub const GOOD: u32 = 0x4ade80;
pub const WARN: u32 = 0xfbbf24;
pub const DANGER: u32 = 0xf87171;
pub const INFO: u32 = 0x7cc4ff;
pub const GOLD: u32 = 0xf5c86a;

/// Step kind tags.
pub const TAG_BOSS: u32 = 0xf87171;
pub const TAG_QUEST: u32 = 0xf5c86a;
pub const TAG_TRAVEL: u32 = 0x7cc4ff;
pub const TAG_TOWN: u32 = 0xa78bfa;

/// Selection behind text in inputs (RGBA).
pub const SELECTION: u32 = 0x2dd4bf40;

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
