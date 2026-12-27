//! Omarchy/Hyprland palette following with a Catppuccin-style dark fallback.

use eframe::egui::{self, Color32, Context, Visuals};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Palette {
    pub name: String,
    pub bg: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub fg: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub highlight: Color32,
    pub border: Color32,
    pub sel_bg: Color32,
    pub ok: Color32,
    pub warn: Color32,
    pub err: Color32,
    #[allow(dead_code)]
    pub series: Vec<Color32>,
}

pub fn hex(s: &str) -> Color32 {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    Color32::from_rgb(128, 128, 128)
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            name: "coppernight".into(),
            bg: hex("#11111b"),
            panel: hex("#181825"),
            panel2: hex("#1e1e2e"),
            fg: hex("#cdd6f4"),
            muted: hex("#7f849c"),
            accent: hex("#fab387"),
            highlight: hex("#89b4fa"),
            border: hex("#45475a"),
            sel_bg: hex("#313244"),
            ok: hex("#a6e3a1"),
            warn: hex("#f9e2af"),
            err: hex("#f38ba8"),
            series: ["#89b4fa", "#a6e3a1", "#cba6f7", "#f9e2af", "#94e2d5", "#f38ba8", "#fab387", "#74c7ec"]
                .iter()
                .map(|c| hex(c))
                .collect(),
        }
    }
}

impl Palette {
    pub fn kind_color(&self, kind: letocons_core::MeterKind) -> Color32 {
        match kind {
            letocons_core::MeterKind::Electricity => hex("#EFB18B"),
            letocons_core::MeterKind::Water => self.highlight,
        }
    }

    #[allow(dead_code)]
    pub fn series_color(&self, idx: usize) -> Color32 {
        self.series.get(idx % self.series.len().max(1)).copied().unwrap_or(self.highlight)
    }

    pub fn alpha(c: Color32, a: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
    }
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

fn read_colors(path: &std::path::Path) -> Option<HashMap<String, String>> {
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

fn color_or(map: &HashMap<String, String>, keys: &[&str], fallback: Color32) -> Color32 {
    for k in keys {
        if let Some(v) = map.get(*k) {
            if v.starts_with('#') && v.len() == 7 {
                return hex(v);
            }
        }
    }
    fallback
}

/// Load the active Omarchy theme if present, otherwise return the fallback palette.
pub fn load_palette() -> Palette {
    let dir = omarchy_theme_dir();
    let name = std::fs::read_to_string(dir.parent().unwrap_or(&dir).join("theme.name"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let Some(map) = read_colors(&dir.join("colors.toml")) else {
        return Palette::default();
    };
    let fallback = Palette::default();
    let bg = color_or(&map, &["background", "color0"], fallback.bg);
    let fg = color_or(&map, &["foreground", "color7"], fallback.fg);
    let panel = color_or(&map, &["color0"], fallback.panel);
    let panel2 = color_or(&map, &["color8"], fallback.panel2);
    let muted = color_or(&map, &["color8"], fallback.muted);
    let accent = color_or(&map, &["accent", "color4"], fallback.accent);
    let highlight = color_or(&map, &["color4"], fallback.highlight);
    let mut series = Vec::new();
    for k in ["color4", "color2", "color5", "color3", "color6", "color1", "color9", "color10", "color12", "color13", "color14", "color11"] {
        series.push(color_or(&map, &[k], fallback.highlight));
    }
    Palette {
        name: if name.is_empty() { "omarchy".into() } else { name },
        bg,
        panel,
        panel2,
        fg,
        muted,
        accent,
        highlight,
        border: Color32::from_rgb(
            (bg.r() as u16 + (fg.r() as u16 - bg.r() as u16) * 28 / 100) as u8,
            (bg.g() as u16 + (fg.g() as u16 - bg.g() as u16) * 28 / 100) as u8,
            (bg.b() as u16 + (fg.b() as u16 - bg.b() as u16) * 28 / 100) as u8,
        ),
        sel_bg: color_or(&map, &["selection_background", "color8"], fallback.sel_bg),
        ok: color_or(&map, &["color2"], fallback.ok),
        warn: color_or(&map, &["color3"], fallback.warn),
        err: color_or(&map, &["color1"], fallback.err),
        series,
    }
}

pub fn apply(ctx: &Context, p: &Palette) {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = p.panel;
    visuals.window_fill = p.panel;
    visuals.extreme_bg_color = p.bg;
    visuals.faint_bg_color = p.panel2;
    visuals.code_bg_color = p.bg;
    visuals.override_text_color = Some(p.fg);
    visuals.selection.bg_fill = Palette::alpha(p.highlight, 90);
    visuals.selection.stroke.color = p.fg;
    visuals.widgets.noninteractive.bg_fill = p.panel;
    visuals.widgets.noninteractive.bg_stroke.color = p.border;
    visuals.widgets.noninteractive.fg_stroke.color = p.fg;
    visuals.widgets.inactive.bg_fill = p.panel2;
    visuals.widgets.inactive.weak_bg_fill = p.panel2;
    visuals.widgets.inactive.bg_stroke.color = p.border;
    visuals.widgets.inactive.fg_stroke.color = p.fg;
    visuals.widgets.hovered.bg_fill = p.sel_bg;
    visuals.widgets.hovered.weak_bg_fill = p.sel_bg;
    visuals.widgets.hovered.bg_stroke.color = p.accent;
    visuals.widgets.hovered.fg_stroke.color = p.fg;
    visuals.widgets.active.bg_fill = p.sel_bg;
    visuals.widgets.active.weak_bg_fill = p.sel_bg;
    visuals.widgets.active.bg_stroke.color = p.accent;
    visuals.widgets.active.fg_stroke.color = p.fg;
    visuals.window_stroke.color = p.border;
    ctx.set_visuals(visuals);
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    ctx.set_style(style);
}
