//! Visual language for fcompare: a deep-sea teal accent, warm amber feather,
//! and a calm slate canvas. Everything here is plain data so the UI can be
//! rendered consistently in light and dark appearances.

use cpui::{BaseColor, Color, Theme};

pub const ACCENT_LIGHT: Color = Color::hex(0x0f766e);
pub const ACCENT_DARK: Color = Color::hex(0x2dd4bf);

/// Build the two CPUI themes handed to `Options::themes`.
pub fn app_themes() -> (Theme, Theme) {
    let mut light = Theme::light()
        .with_base_color(BaseColor::Slate)
        .with_accent(ACCENT_LIGHT)
        .with_font_size(14.0)
        .with_radius(10.0);
    let lp = palette(false);
    light.background = lp.background;
    light.surface = lp.surface;
    light.foreground = lp.text;
    light.muted = lp.surface_alt;
    light.muted_foreground = lp.muted;
    light.border = lp.border;
    light.border_strong = lp.border_strong;
    light.selection = lp.accent_soft;
    light.success = lp.green;
    light.danger = lp.rose;
    light.warning = lp.amber;

    let mut dark = Theme::dark()
        .with_base_color(BaseColor::Slate)
        .with_accent(ACCENT_DARK)
        .with_font_size(14.0)
        .with_radius(10.0);
    let dp = palette(true);
    dark.background = dp.background;
    dark.surface = dp.surface;
    dark.foreground = dp.text;
    dark.muted = dp.surface_alt;
    dark.muted_foreground = dp.muted;
    dark.border = dp.border;
    dark.border_strong = dp.border_strong;
    dark.selection = dp.accent_soft;
    dark.success = dp.green;
    dark.danger = dp.rose;
    dark.warning = dp.amber;
    (light, dark)
}

/// Semantic colours for both appearances. These are deliberately separate
/// from the CPUI theme so canvas-drawn diff rows stay legible and consistent.
#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Color,
    pub surface: Color,
    pub surface_alt: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub amber: Color,
    pub amber_soft: Color,
    pub rose: Color,
    pub rose_soft: Color,
    pub green: Color,
    pub green_soft: Color,
    pub blue: Color,
    pub blue_soft: Color,
    pub violet: Color,
    pub violet_soft: Color,
    pub selected: Color,
    pub hover: Color,
    /// A soft amber wash behind changed words.
    pub changed_segment: Color,
    pub changed_segment_text: Color,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            background: Color::hex(0x0a1215),
            surface: Color::hex(0x101c20),
            surface_alt: Color::hex(0x15262b),
            border: Color::hex(0x223a40),
            border_strong: Color::hex(0x34555c),
            text: Color::hex(0xe6f1ee),
            muted: Color::hex(0x93aaa5),
            accent: Color::hex(0x2dd4bf),
            accent_soft: Color::hex(0x113c39),
            amber: Color::hex(0xfbbf24),
            amber_soft: Color::hex(0x3a2c0f),
            rose: Color::hex(0xfb7185),
            rose_soft: Color::hex(0x3b1721),
            green: Color::hex(0x4ade80),
            green_soft: Color::hex(0x123324),
            blue: Color::hex(0x7dd3fc),
            blue_soft: Color::hex(0x113043),
            violet: Color::hex(0xc4b5fd),
            violet_soft: Color::hex(0x292246),
            selected: Color::hex(0x123e3a),
            hover: Color::hex(0x172b31),
            changed_segment: Color::hex(0x5b3a0a),
            changed_segment_text: Color::hex(0xffe7b0),
        }
    } else {
        Palette {
            background: Color::hex(0xf2f6f5),
            surface: Color::hex(0xffffff),
            surface_alt: Color::hex(0xf6faf9),
            border: Color::hex(0xd9e4e1),
            border_strong: Color::hex(0xb8cbc6),
            text: Color::hex(0x102420),
            muted: Color::hex(0x617771),
            accent: Color::hex(0x0f766e),
            accent_soft: Color::hex(0xdff4ef),
            amber: Color::hex(0xb45309),
            amber_soft: Color::hex(0xfef3c7),
            rose: Color::hex(0xbe123c),
            rose_soft: Color::hex(0xffe4e6),
            green: Color::hex(0x15803d),
            green_soft: Color::hex(0xdcfce7),
            blue: Color::hex(0x1d4ed8),
            blue_soft: Color::hex(0xdbeafe),
            violet: Color::hex(0x6d28d9),
            violet_soft: Color::hex(0xede9fe),
            selected: Color::hex(0xe2f5f1),
            hover: Color::hex(0xeef6f4),
            changed_segment: Color::hex(0xfde68a),
            changed_segment_text: Color::hex(0x6b3b04),
        }
    }
}

pub fn mode_accent(mode: fcompare_core::CompareMode, p: &Palette) -> Color {
    use fcompare_core::CompareMode as M;
    match mode {
        M::Text => p.accent,
        M::Folder => p.blue,
        M::Archive => p.blue,
        M::Table => p.violet,
        M::Image => p.amber,
        M::Hex => p.rose,
        M::Mp3 => p.green,
        M::Version => p.accent,
    }
}

/// A compact human-readable byte count.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else if value >= 10.0 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.2} {}", UNITS[unit])
    }
}

/// Format a Unix timestamp in **milliseconds** as a compact UTC string
/// without pulling in a date-time crate. `FileInfo::modified` from
/// `fcompare-core` is stored in milliseconds since the epoch.
pub fn format_modified(milliseconds: Option<u64>) -> String {
    let Some(millis) = milliseconds else {
        return "—".to_owned();
    };
    let secs = millis / 1000;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    if month <= 2 {
        year += 1;
    }
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Build a subtle display label such as `12.4 KB` or a dash for missing sides.
pub fn optional_size(value: Option<u64>) -> String {
    value.map(human_bytes).unwrap_or_else(|| "—".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_timestamps_format_as_civil_utc_dates() {
        assert_eq!(format_modified(Some(0)), "1970-01-01 00:00 UTC");
        assert_eq!(
            format_modified(Some(1_700_000_000_000)),
            "2023-11-14 22:13 UTC"
        );
        assert_eq!(
            format_modified(Some(951_782_400_000)),
            "2000-02-29 00:00 UTC"
        );
        assert_eq!(format_modified(None), "—");
    }
}
