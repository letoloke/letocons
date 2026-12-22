//! Live Omarchy/Hyprland theme following with a btop-like fallback palette.

use ratatui::style::Color;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Theme {
    pub name: String,
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub highlight: Color,
    pub border: Color,
    pub sel_bg: Color,
    pub sel_fg: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub series: Vec<Color>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "coppernight (respaldo)".into(),
            bg: rgb("#11111b"),
            fg: rgb("#cdd6f4"),
            muted: rgb("#585b70"),
            accent: rgb("#fab387"),
            highlight: rgb("#89b4fa"),
            border: rgb("#45475a"),
            sel_bg: rgb("#313244"),
            sel_fg: rgb("#fab387"),
            ok: rgb("#a6e3a1"),
            warn: rgb("#f9e2af"),
            err: rgb("#f38ba8"),
            series: ["#89b4fa", "#a6e3a1", "#cba6f7", "#f9e2af", "#94e2d5", "#f38ba8", "#fab387", "#74c7ec"]
                .iter()
                .map(|c| rgb(c))
                .collect(),
        }
    }
}

pub fn rgb(hex: &str) -> Color {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return Color::Rgb(r, g, b);
        }
    }
    Color::Reset
}

fn to_rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (128, 128, 128),
    }
}

/// Blend `fg` over `bg` by `t` (0 = bg, 1 = fg). Used for heatmap intensity.
pub fn mix(bg: Color, fg: Color, t: f64) -> Color {
    let (br, bgc, bb) = to_rgb(bg);
    let (fr, fgc, fb) = to_rgb(fg);
    let t = t.clamp(0.0, 1.0);
    Color::Rgb(
        (br as f64 + (fr as f64 - br as f64) * t).round() as u8,
        (bgc as f64 + (fgc as f64 - bgc as f64) * t).round() as u8,
        (bb as f64 + (fb as f64 - bb as f64) * t).round() as u8,
    )
}

pub fn luminance(c: Color) -> f64 {
    let (r, g, b) = to_rgb(c);
    0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64
}

fn omarchy_theme_dir() -> PathBuf {
    if let Ok(p) = std::env::var("LETOCONS_THEME_DIR") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let state = std::env::var("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::var("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".local/state")
        });
    state.join("omarchy").join("current").join("theme")
}

fn read_colors(path: &Path) -> Option<HashMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    let table = value.as_table()?;
    let mut map = HashMap::new();
    for (k, v) in table {
        if let Some(s) = v.as_str() {
            map.insert(k.clone(), s.to_string());
        }
    }
    Some(map)
}

fn color_or(map: &HashMap<String, String>, keys: &[&str], fallback: Color) -> Color {
    for k in keys {
        if let Some(v) = map.get(*k) {
            if v.starts_with('#') && v.len() == 7 {
                return rgb(v);
            }
        }
    }
    fallback
}

/// Load the current Omarchy theme. Returns the theme and a signature string that changes whenever
/// the theme files change.
pub fn load_omarchy_theme() -> (Theme, String) {
    let dir = omarchy_theme_dir();
    let colors_path = dir.join("colors.toml");
    let name = std::fs::read_to_string(dir.parent().unwrap_or(&dir).join("theme.name"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let Some(map) = read_colors(&colors_path) else {
        let t = Theme::default();
        return (t, format!("fallback:{name}"));
    };
    let sig = format!("{name}|{:?}|{:?}", map.get("accent"), map.get("background"));
    let bg = color_or(&map, &["background", "color0"], rgb("#11111b"));
    let fg = color_or(&map, &["foreground", "color7"], rgb("#cdd6f4"));
    let accent = color_or(&map, &["accent", "color4"], rgb("#fab387"));
    let mut series = Vec::new();
    for k in ["color4", "color2", "color5", "color3", "color6", "color1", "color9", "color10", "color12", "color13", "color14", "color11"] {
        series.push(color_or(&map, &[k], Theme::default().highlight));
    }
    let t = Theme {
        name: if name.is_empty() { "omarchy".into() } else { name },
        bg,
        fg,
        muted: color_or(&map, &["color8"], rgb("#585b70")),
        accent,
        highlight: color_or(&map, &["color4"], rgb("#89b4fa")),
        border: mix(bg, fg, 0.28),
        sel_bg: color_or(&map, &["selection_background", "color8"], rgb("#313244")),
        sel_fg: color_or(&map, &["selection_foreground", "accent"], accent),
        ok: color_or(&map, &["color2"], rgb("#a6e3a1")),
        warn: color_or(&map, &["color3"], rgb("#f9e2af")),
        err: color_or(&map, &["color1"], rgb("#f38ba8")),
        series,
    };
    (t, sig)
}

/// Polls the theme files on every tick and reports when the active theme changed.
pub struct ThemeWatcher {
    pub theme: Theme,
    sig: String,
}

impl ThemeWatcher {
    pub fn new() -> Self {
        let (theme, sig) = load_omarchy_theme();
        Self { theme, sig }
    }

    /// Reload if the Omarchy theme changed. Returns true when a reload happened.
    pub fn refresh(&mut self) -> bool {
        let (theme, sig) = load_omarchy_theme();
        if sig != self.sig {
            self.sig = sig;
            self.theme = theme;
            true
        } else {
            false
        }
    }
}

impl Default for ThemeWatcher {
    fn default() -> Self {
        Self::new()
    }
}
