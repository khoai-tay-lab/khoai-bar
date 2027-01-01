//! Smooth's dark palette in egui colors; see docs/SMOOTH-LICENSE-MIT.
use crate::config::Appearance;
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub struct Palette {
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub card: Color32,
    pub track: Color32,
    pub raised: Color32,
    pub glow: Color32,
    pub line: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub tint: [Color32; 2],
    pub rim: [Color32; 2],
}

pub fn alpha(color: Color32, opacity: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

pub fn parse(hex: &str, fallback: Color32) -> Color32 {
    hex.strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .map(|rgb| Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
        .unwrap_or(fallback)
}

fn hue(color: Color32) -> f32 {
    let [r, g, b] = [color.r(), color.g(), color.b()].map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1e-5 {
        return 0.0;
    }
    60.0 * if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    }
}

fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let rgb = match hp as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    }
    .map(|v| ((v + l - c / 2.0) * 255.0).round() as u8);
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

fn luminance(c: Color32) -> f32 {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn on_accent(accent: Color32) -> Color32 {
    let dark = Color32::from_rgb(0x10, 0x10, 0x14);
    let contrast = |a: f32, b: f32| (a.max(b) + 0.05) / (a.min(b) + 0.05);
    if contrast(luminance(accent), luminance(dark)) >= contrast(luminance(accent), 1.0) {
        dark
    } else {
        Color32::WHITE
    }
}

impl Palette {
    pub fn dark(accent: Color32, strength: f32) -> Self {
        let h = hue(accent);
        let strength = strength.clamp(0.3, 0.95);
        let white = |a| alpha(Color32::WHITE, a);
        Self {
            text: Color32::from_rgb(0xf6, 0xf6, 0xf8),
            dim: white(0.66),
            faint: white(0.48),
            card: white(0.065),
            track: white(0.12),
            raised: white(0.17),
            glow: white(0.065),
            line: white(0.09),
            accent,
            on_accent: on_accent(accent),
            tint: [
                alpha(hsl(h, 0.16, 0.075), strength),
                alpha(hsl(h, 0.20, 0.055), (strength + 0.08).min(0.97)),
            ],
            rim: [white(0.16), white(0.048)],
        }
    }

    pub fn for_appearance(a: &Appearance, expansion: f32) -> Self {
        let accent = parse(&a.accent_color, Color32::from_rgb(0x7a, 0xa2, 0xf7));
        let strength = a.bg_alpha + (a.bg_alpha.max(0.90) - a.bg_alpha) * expansion.clamp(0.0, 1.0);
        let mut p = Self::dark(accent, strength);
        let defaults = Appearance::default();
        // Legacy default colors adopt Smooth; explicit custom colors still preview live.
        if a.theme_preset != "dark_glass" || a.bg_color != defaults.bg_color {
            let bg = parse(&a.bg_color, p.tint[0].to_opaque());
            p.tint = [alpha(bg, strength); 2];
        }
        if a.theme_preset != "dark_glass" || a.text_color != defaults.text_color {
            p.text = parse(&a.text_color, p.text);
            p.dim = alpha(p.text, 0.66);
            p.faint = alpha(p.text, 0.48);
        }
        if a.theme_preset != "dark_glass" {
            p.card = alpha(p.text, 0.065);
            p.track = alpha(p.text, 0.12);
            p.raised = alpha(p.text, 0.17);
            p.glow = p.card;
            p.line = alpha(p.text, 0.09);
        }
        let rim = if a.theme_preset == "dark_glass" {
            Color32::WHITE
        } else {
            p.text
        };
        p.rim = [
            alpha(rim, 0.16 * a.border_alpha / defaults.border_alpha),
            alpha(rim, 0.048 * a.border_alpha / defaults.border_alpha),
        ];
        p
    }
}
