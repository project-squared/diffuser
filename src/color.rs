use eframe::egui::Color32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
}

impl From<RgbaColor> for Color32 {
    fn from(c: RgbaColor) -> Self {
        Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
    }
}

pub const DEFAULT_BG: RgbaColor = RgbaColor::rgb(0x1e, 0x1e, 0x2e);

/// Parses hex (`#rgb`, `#rrggbb`, `#rrggbbaa`) or common CSS named colors.
pub fn parse_color(input: &str) -> Option<RgbaColor> {
    let s = input.trim().trim_matches('"').trim_matches('\'').trim();
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    match s.to_ascii_lowercase().as_str() {
        "black" => Some(RgbaColor::rgb(0, 0, 0)),
        "white" => Some(RgbaColor::rgb(255, 255, 255)),
        "red" => Some(RgbaColor::rgb(255, 0, 0)),
        "green" => Some(RgbaColor::rgb(0, 128, 0)),
        "blue" => Some(RgbaColor::rgb(0, 0, 255)),
        "yellow" => Some(RgbaColor::rgb(255, 255, 0)),
        "cyan" | "aqua" => Some(RgbaColor::rgb(0, 255, 255)),
        "magenta" | "fuchsia" => Some(RgbaColor::rgb(255, 0, 255)),
        "gray" | "grey" => Some(RgbaColor::rgb(128, 128, 128)),
        "lightgray" | "lightgrey" => Some(RgbaColor::rgb(211, 211, 211)),
        "darkgray" | "darkgrey" => Some(RgbaColor::rgb(169, 169, 169)),
        "orange" => Some(RgbaColor::rgb(255, 165, 0)),
        "purple" => Some(RgbaColor::rgb(128, 0, 128)),
        "pink" => Some(RgbaColor::rgb(255, 192, 203)),
        "navy" => Some(RgbaColor::rgb(0, 0, 128)),
        "teal" => Some(RgbaColor::rgb(0, 128, 128)),
        "olive" => Some(RgbaColor::rgb(128, 128, 0)),
        "maroon" => Some(RgbaColor::rgb(128, 0, 0)),
        "silver" => Some(RgbaColor::rgb(192, 192, 192)),
        "lime" => Some(RgbaColor::rgb(0, 255, 0)),
        _ => None,
    }
}

fn parse_hex_color(hex: &str) -> Option<RgbaColor> {
    match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            Some(RgbaColor::rgb(r, g, b))
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            Some(RgbaColor::rgb(r, g, b))
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            Some(RgbaColor::rgba(r, g, b, a))
        }
        _ => None,
    }
}

/// Computes WCAG 2.1 relative luminance in `[0.0, 1.0]`.
pub fn relative_luminance(c: RgbaColor) -> f32 {
    fn channel(v: u8) -> f32 {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

pub fn is_light(bg: RgbaColor) -> bool {
    relative_luminance(bg) > 0.179
}

pub fn contrasting_text_color(bg: RgbaColor) -> RgbaColor {
    if is_light(bg) {
        RgbaColor::rgb(0x18, 0x18, 0x25)
    } else {
        RgbaColor::rgb(0xcd, 0xd6, 0xf4)
    }
}

pub fn muted_text_color(bg: RgbaColor) -> RgbaColor {
    if is_light(bg) {
        RgbaColor::rgb(0x58, 0x5b, 0x70)
    } else {
        RgbaColor::rgb(0xa6, 0xad, 0xc8)
    }
}

pub fn accent_color(bg: RgbaColor) -> RgbaColor {
    if is_light(bg) {
        RgbaColor::rgb(0x1e, 0x66, 0xf5)
    } else {
        RgbaColor::rgb(0x89, 0xb4, 0xfa)
    }
}

pub fn code_surface_color(bg: RgbaColor) -> RgbaColor {
    if is_light(bg) {
        RgbaColor::rgb(0xe6, 0xe9, 0xef)
    } else {
        RgbaColor::rgb(0x11, 0x11, 0x1b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_named_colors() {
        assert_eq!(parse_color("#fff"), Some(RgbaColor::rgb(255, 255, 255)));
        assert_eq!(parse_color("#1e1e2e"), Some(RgbaColor::rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(
            parse_color("\"#11223344\""),
            Some(RgbaColor::rgba(0x11, 0x22, 0x33, 0x44))
        );
        assert_eq!(parse_color("navy"), Some(RgbaColor::rgb(0, 0, 128)));
        assert_eq!(parse_color("not-a-color"), None);
    }

    #[test]
    fn contrast_polarity_matches_luminance() {
        let dark_text = contrasting_text_color(RgbaColor::rgb(255, 255, 255));
        let light_text = contrasting_text_color(DEFAULT_BG);
        assert!(relative_luminance(dark_text) < 0.1);
        assert!(relative_luminance(light_text) > 0.5);
    }
}
