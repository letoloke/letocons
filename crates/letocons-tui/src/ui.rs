//! Rendering for the btop-style TUI.

use crate::app::*;
use crate::ocr;
use crate::i18n;
use crate::theme::{luminance, mix, Theme};
use chrono::{Datelike, Duration, Local, NaiveDate};
use letocons_core::analysis::*;
use letocons_core::charts::*;
use letocons_core::exchange::{BundleImportReport, ImportReport};
use letocons_core::model::*;
use letocons_core::tariff::*;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};
use ratatui::Frame;
use std::collections::BTreeMap;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const MONTHS_LONG: [&str; 12] = [
    "Enero", "Febrero", "Marzo", "Abril", "Mayo", "Junio", "Julio", "Agosto", "Septiembre", "Octubre", "Noviembre", "Diciembre",
];

// ------------------------------------------------------------------ generic helpers

fn fg(t: &Theme, c: Color) -> Style {
    Style::default().fg(c).bg(t.bg)
}

fn bold(t: &Theme, c: Color) -> Style {
    Style::default().fg(c).bg(t.bg).add_modifier(Modifier::BOLD)
}

fn sel_style(t: &Theme) -> Style {
    Style::default().fg(t.sel_fg).bg(t.sel_bg).add_modifier(Modifier::BOLD)
}

fn clip(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if s.width() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for ch in s.chars() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

fn pad(s: &str, width: usize) -> String {
    let clipped = clip(s, width);
    let w = clipped.width();
    format!("{}{}", clipped, " ".repeat(width.saturating_sub(w)))
}

fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) {
    if y < area.y || y >= area.y + area.height || x < area.x || x >= area.x + area.width {
        return;
    }
    let max = (area.x + area.width - x) as usize;
    if max == 0 {
        return;
    }
    let translated = i18n::tr(text);
    let s = clip(&translated, max);
    buf.set_string(x, y, s, style);
}

/// Translate every span of a paragraph's text while preserving styles.
fn tr_text<'a, T: Into<Text<'a>>>(t: T) -> Text<'static> {
    let text: Text<'a> = t.into();
    let style = text.style;
    let lines: Vec<Line<'static>> = text
        .lines
        .into_iter()
        .map(|line| {
            let style_line = line.style;
            let alignment = line.alignment;
            let spans: Vec<Span<'static>> = line
                .spans
                .into_iter()
                .map(|sp| Span::styled(i18n::tr(&sp.content), sp.style))
                .collect();
            let mut l = Line::from(spans).style(style_line);
            if let Some(a) = alignment {
                l = l.alignment(a);
            }
            l
        })
        .collect();
    Text::from(lines).style(style)
}

fn panel<'a>(title: impl Into<String>, t: &'a Theme, active: bool) -> Block<'a> {
    let c = if active { t.accent } else { t.border };
    let tc = if active { t.accent } else { t.highlight };
    let title = i18n::tr(&title.into());
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(c).bg(t.bg))
        .title(Span::styled(format!(" {} ", title), Style::default().fg(tc).bg(t.bg).add_modifier(Modifier::BOLD)))
        .style(Style::default().fg(t.fg).bg(t.bg))
}

fn inner(area: Rect) -> Rect {
    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

fn centered(area: Rect, pct_w: u16, pct_h: u16, min_w: u16, min_h: u16) -> Rect {
    let max_w = area.width.saturating_sub(4).max(10);
    let max_h = area.height.saturating_sub(2).max(6);
    let w = (area.width * pct_w / 100).max(min_w).min(max_w);
    let h = (area.height * pct_h / 100).max(min_h).min(max_h);
    Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 2,
        width: w,
        height: h,
    }
}

fn month_name_es(m: u32) -> &'static str {
    MONTHS_LONG.get(m.saturating_sub(1) as usize).copied().unwrap_or("")
}

fn decimals_for(kind: MeterKind) -> usize {
    match kind {
        MeterKind::Electricity => 1,
        MeterKind::Water => 3,
    }
}

fn fmt_qty_unit(v: f64, kind: MeterKind) -> String {
    format!("{} {}", fmt_qty(v, decimals_for(kind)), kind.default_unit())
}

fn role_label(role: RegisterRole) -> &'static str {
    role.label()
}

fn meter_type_label(t: &str) -> &str {
    match t {
        "digital" => "digital",
        "bidirectional" => "bidireccional",
        "analog" => "analógico",
        "mechanical" => "mecánico",
        other => other,
    }
}

/// Consumption series across the whole span needed by the dashboard/charts (first reading → today).
fn full_points(app: &App, reg_id: i64, today: NaiveDate) -> Vec<DailyPoint> {
    let readings = app.db.list_readings(reg_id).unwrap_or_default();
    let Some(first) = readings.first().map(|r| r.reading_date) else {
        return Vec::new();
    };
    daily_series(&readings, first, today)
}

fn last_meter_status(app: &App, meter: &Meter) -> Option<(f64, NaiveDate, bool)> {
    let reg = app.db.default_register(meter.id).ok().flatten()?;
    let r = app.db.list_readings(reg.id).ok()?.into_iter().last()?;
    let missing = r.reading_date < app.today;
    Some((r.value, r.reading_date, missing))
}

// ------------------------------------------------------------------ braille chart rendering

fn series_color(t: &Theme, idx: usize) -> Color {
    t.series.get(idx % t.series.len().max(1)).copied().unwrap_or(t.highlight)
}

/// Bar color by meter kind: electricity orange (#EFB18B), water keeps its blue (theme series[0]).
fn kind_bar_color(kind: MeterKind) -> Option<Color> {
    match kind {
        MeterKind::Electricity => Some(Color::Rgb(0xEF, 0xB1, 0x8B)),
        MeterKind::Water => None,
    }
}

/// Dot color matching the kind's bar color (electricity yellow/orange #EFB18B, water blue series[0]).
fn kind_dot_color(t: &Theme, kind: MeterKind) -> Color {
    kind_bar_color(kind).unwrap_or_else(|| series_color(t, 0))
}

fn render_grid(frame: &mut Frame, area: Rect, t: &Theme, grid: &BrailleGrid, color_override: Option<Color>) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let mut lines: Vec<Line> = Vec::new();
    let colors = grid.colors();
    for (r, chars) in grid.cells().into_iter().enumerate() {
        if r >= area.height as usize {
            break;
        }
        let mut spans: Vec<Span> = Vec::new();
        let mut cur_color: Option<usize> = None;
        let mut buf = String::new();
        for (c, ch) in chars.into_iter().enumerate() {
            let col = colors.get(r).and_then(|row| row.get(c)).copied().flatten();
            if cur_color != col {
                if !buf.is_empty() {
                    let color = match (color_override, cur_color) {
                        (Some(c), Some(_)) => c,
                        (None, Some(i)) => series_color(t, i),
                        _ => t.fg,
                    };
                    spans.push(Span::styled(std::mem::take(&mut buf), Style::default().fg(color).bg(t.bg)));
                }
                cur_color = col;
            }
            buf.push(ch);
        }
        if !buf.is_empty() {
            let color = match (color_override, cur_color) {
                (Some(c), Some(_)) => c,
                (None, Some(i)) => series_color(t, i),
                _ => t.fg,
            };
            spans.push(Span::styled(buf, Style::default().fg(color).bg(t.bg)));
        }
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)), area);
}

fn group_kind_map(app: &App, meters: &[Meter], kind: MeterKind, today: NaiveDate) -> BTreeMap<NaiveDate, f64> {
    let mut map: BTreeMap<NaiveDate, f64> = BTreeMap::new();
    for m in meters.iter().filter(|m| m.kind == kind) {
        let regs = app.db.list_registers(m.id).unwrap_or_default();
        let mut chosen: Vec<Register> = regs
            .iter()
            .filter(|r| r.enabled && r.role == RegisterRole::Consumption)
            .cloned()
            .collect();
        if chosen.is_empty() {
            chosen = regs.into_iter().filter(|r| r.enabled).take(1).collect();
        }
        for r in chosen {
            for pt in full_points(app, r.id, today) {
                if let Some(v) = pt.consumption {
                    *map.entry(pt.date).or_insert(0.0) += v;
                }
            }
        }
    }
    map
}

fn sum_map_range(map: &BTreeMap<NaiveDate, f64>, start: NaiveDate, end: NaiveDate) -> f64 {
    map.iter()
        .filter(|(d, _)| **d >= start && **d <= end)
        .map(|(_, v)| *v)
        .sum()
}

/// Pick evenly spaced x-axis label positions (index, x offset) that fit without overlap.
fn select_x_labels(widths: &[usize], max_w: usize) -> Vec<(usize, usize)> {
    if widths.is_empty() {
        return Vec::new();
    }
    let n = widths.len();
    let max_w = max_w.max(1);
    let widths: Vec<usize> = widths.iter().map(|w| (*w).min(max_w)).collect();
    let pos_for = |i: usize, w: usize| -> usize {
        if n <= 1 {
            0
        } else {
            let span = max_w.saturating_sub(w);
            (i * span + (n - 1) / 2) / (n - 1)
        }
    };
    let mut shown = vec![(0usize, 0usize)];
    if n > 1 {
        let last_i = n - 1;
        let last_pos = pos_for(last_i, widths[last_i]);
        let first_w = widths[0];
        let show_last = last_pos >= first_w + 1 && last_pos + widths[last_i] <= max_w;
        let mut prev_end = first_w;
        for i in 1..last_i {
            let w = widths[i];
            if w == 0 {
                continue;
            }
            let pos = pos_for(i, w);
            let fits = if show_last {
                pos >= prev_end + 1 && pos + w + 1 <= last_pos
            } else {
                pos >= prev_end + 1 && pos + w <= max_w
            };
            if fits {
                shown.push((i, pos));
                prev_end = pos + w;
            }
        }
        if show_last {
            shown.push((last_i, last_pos));
        }
    }
    shown
}

/// Draw a braille chart with a y-axis label column and x-axis labels (horizontal or stacked day/month).
fn draw_chart(
    frame: &mut Frame,
    area: Rect,
    app: &App,
    series: &[Vec<Option<f64>>],
    labels: &[String],
    mode: ChartMode,
    max: f64,
    bar_color: Option<Color>,
) {
    let t = app.theme();
    if area.width < 14 || area.height < 3 {
        let p = Paragraph::new(tr_text(Span::styled("  (espacio insuficiente para la gráfica)", fg(t, t.muted)))).style(Style::default().bg(t.bg));
        frame.render_widget(p, area);
        return;
    }
    let y_w = if area.width >= 50 { 8u16 } else { 7u16 };
    let chart_w = (area.width - y_w) as usize;
    let translated: Vec<String> = labels.iter().map(|l| i18n::tr(l).trim_end().to_string()).collect();
    let split_labels: Vec<(String, String)> = translated
        .iter()
        .map(|l| {
            let mut it = l.split_whitespace();
            let a = it.next().unwrap_or("").to_string();
            let b = it.next().unwrap_or("").to_string();
            (a, b)
        })
        .collect();
    let can_stack = !split_labels.is_empty()
        && split_labels.iter().all(|(a, b)| !a.is_empty() && !b.is_empty() && !b.contains(' '))
        && translated.iter().all(|l| l.split_whitespace().count() == 2);
    let vertical = translated.len() > 3 && can_stack && area.height >= 4;
    let label_rows = if vertical { 2u16 } else { 1u16 };
    let chart_h = area.height.saturating_sub(label_rows) as usize;
    if chart_h == 0 {
        return;
    }
    let grid = if mode == ChartMode::Bars && series.len() == 1 {
        bar_chart(&series[0], chart_w, chart_h, 0.0, max)
    } else {
        line_chart(series, chart_w, chart_h, 0.0, max)
    };
    let chart_rect = Rect {
        x: area.x + y_w,
        y: area.y,
        width: chart_w as u16,
        height: chart_h as u16,
    };
    let color_override = if mode == ChartMode::Bars && series.len() == 1 { bar_color } else { None };
    render_grid(frame, chart_rect, t, &grid, color_override);
    // y-axis labels
    let labels_y = [format!("{}", fmt_qty(max, 1)), fmt_qty(max / 2.0, 1), "0".to_string()];
    let mid = if chart_h > 2 { 1 + (chart_h - 1) / 2 } else { 1 };
    let rows = [(0usize, &labels_y[0]), (mid, &labels_y[1]), (chart_h - 1, &labels_y[2])];
    for (row, text) in rows {
        if row < chart_h {
            let s = format!("{:>width$}", clip(text, y_w as usize - 1), width = y_w as usize - 1);
            put(frame.buffer_mut(), area, area.x, area.y + row as u16, &s, fg(t, t.muted));
        }
    }
    // x-axis labels: first, last, and as many intermediate dates as fit with spacing.
    let xrow = area.y + chart_h as u16;
    let x0 = area.x + y_w;
    if translated.is_empty() {
        return;
    }
    let max_w = chart_w.max(1);
    if vertical {
        let widths: Vec<usize> = split_labels.iter().map(|(a, b)| a.width().max(b.width())).collect();
        for (i, off) in select_x_labels(&widths, max_w) {
            let (top, bottom) = &split_labels[i];
            let room = max_w.saturating_sub(off);
            if room == 0 {
                continue;
            }
            frame
                .buffer_mut()
                .set_string(x0 + off as u16, xrow, &clip(top, room), fg(t, t.muted));
            frame
                .buffer_mut()
                .set_string(x0 + off as u16, xrow + 1, &clip(bottom, room), fg(t, t.muted));
        }
    } else {
        let clipped: Vec<String> = translated.iter().map(|l| clip(l, max_w)).collect();
        let widths: Vec<usize> = clipped.iter().map(|s| s.width()).collect();
        for (i, off) in select_x_labels(&widths, max_w) {
            frame
                .buffer_mut()
                .set_string(x0 + off as u16, xrow, &clipped[i], fg(t, t.muted));
        }
    }
}

// ------------------------------------------------------------------ top-level draw

impl App {
    pub fn draw(&mut self, frame: &mut Frame) {
        let mut protected: Vec<String> = Vec::new();
        for m in self.db.list_meters(true).unwrap_or_default() {
            protected.push(m.name.clone());
            if let Some(s) = m.serial { protected.push(s); }
            if let Some(l) = m.location { protected.push(l); }
        }
        for p in self.db.list_photos().unwrap_or_default() {
            protected.push(p.original_name);
        }
        for p in [
            self.paths.data_dir.to_string_lossy().to_string(),
            self.paths.db_path.to_string_lossy().to_string(),
            self.paths.photos_dir.to_string_lossy().to_string(),
            self.paths.config_path.to_string_lossy().to_string(),
            self.config.backup_dir.clone().unwrap_or_default(),
        ] {
            protected.push(p);
        }
        if let Some(b) = &self.batch {
            for p in &b.paths { protected.push(p.clone()); }
        }
        if !self.photo_input.trim().is_empty() { protected.push(self.photo_input.clone()); }
        i18n::set_protected(protected);
        let area = frame.area();
        let t = self.theme().clone();
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), area);
        if area.width < 72 || area.height < 20 {
            let msg = format!(
                "letocons necesita una terminal de al menos 72×20 (actual {}×{}).\nAmplía la ventana o pulsa q para salir.",
                area.width, area.height
            );
            let p = Paragraph::new(tr_text(msg)).style(Style::default().fg(t.fg).bg(t.bg)).wrap(Wrap { trim: true }).alignment(Alignment::Center);
            frame.render_widget(p, area);
            return;
        }
        // Header.
        let header = Rect { x: area.x, y: area.y, width: area.width, height: 1 };
        let mut spans = vec![
            Span::styled(" ▌", Style::default().fg(t.accent).bg(t.bg)),
            Span::styled("letocons", Style::default().fg(t.accent).bg(t.bg).add_modifier(Modifier::BOLD)),
            Span::styled("  consumo de medidores", fg(&t, t.muted)),
        ];
        let right = format!("{} · {} · {} ", t.name, fmt_date_es(self.today), Local::now().format("%H:%M"));
        let left_w: usize = spans.iter().map(|s| s.content.width()).sum();
        let right_w = right.width();
        if (area.width as usize) > left_w + right_w + 2 {
            spans.push(Span::raw(" ".repeat(area.width as usize - left_w - right_w)));
            spans.push(Span::styled(right, fg(&t, t.muted)));
        }
        frame.render_widget(Paragraph::new(tr_text(Line::from(spans))).style(Style::default().bg(t.bg)), header);

        // Tabs (row 1).
        let tab_row = Rect { x: area.x, y: area.y + 1, width: area.width, height: 1 };
        let full = area.width >= 104;
        let mut tabs: Vec<Span> = Vec::new();
        let mut x = area.x;
        self.tab_hits.clear();
        for s in Screen::ALL {
            let label = if full {
                format!(" {} {} ", s.number(), s.title())
            } else {
                format!(" {}{} ", s.number(), short_title(s))
            };
            let w = label.width() as u16;
            if x + w > area.x + area.width {
                break;
            }
            let style = if s == self.screen {
                sel_style(&t)
            } else {
                fg(&t, t.muted)
            };
            self.tab_hits.push((tab_row.y, x, x + w.saturating_sub(1), s));
            tabs.push(Span::styled(label, style));
            x += w;
        }
        frame.render_widget(Paragraph::new(tr_text(Line::from(tabs))).style(Style::default().bg(t.bg)), tab_row);

        let footer_h = 2u16;
        let main = Rect {
            x: area.x,
            y: area.y + 2,
            width: area.width,
            height: area.height.saturating_sub(2 + footer_h),
        };
        match self.screen {
            Screen::Dashboard => self.draw_dashboard(frame, main),
            Screen::Charts => self.draw_charts(frame, main),
            Screen::History => self.draw_history(frame, main),
            Screen::Meters => self.draw_meters(frame, main),
            Screen::Costs => self.draw_costs(frame, main),
            Screen::Targets => self.draw_targets(frame, main),
            Screen::Photos => self.draw_photos(frame, main),
            Screen::Import => self.draw_import(frame, main),
            Screen::Settings => self.draw_settings(frame, main),
        }
        // Footer: two wrapped hint lines, toast on the bottom-right.
        let footer = Rect {
            x: area.x,
            y: area.y + area.height.saturating_sub(footer_h),
            width: area.width,
            height: footer_h.min(area.height),
        };
        let hints = if self.overlay.is_some() { String::new() } else { self.footer_hints() };
        if !hints.is_empty() && footer.height > 0 {
            let p = Paragraph::new(tr_text(hints))
                .style(Style::default().bg(t.bg).fg(t.muted))
                .wrap(Wrap { trim: true });
            frame.render_widget(p, footer);
        }
        if let Some(toast) = self.active_toast() {
            let color = match toast.kind {
                ToastKind::Info => t.highlight,
                ToastKind::Ok => t.ok,
                ToastKind::Warn => t.warn,
                ToastKind::Err => t.err,
            };
            let text = clip(&toast.text, area.width.saturating_sub(4) as usize);
            let tw = text.width() as u16 + 2;
            let x = area.x + area.width.saturating_sub(tw + 1);
            let toast_y = footer.y + footer.height.saturating_sub(1);
            put(frame.buffer_mut(), footer, x, toast_y, &format!(" {text} "), Style::default().fg(color).bg(t.sel_bg).add_modifier(Modifier::BOLD));
        }
        if let Some(overlay) = &self.overlay {
            self.draw_overlay(frame, area, overlay);
        }
        if let Some(task) = self.pending_ocr {
            self.draw_busy_overlay(frame, area, &t, task);
        }
    }

    fn draw_busy_overlay(&self, frame: &mut Frame, area: Rect, t: &Theme, task: PendingOcr) {
        let pop = centered(area, 64, 30, 50, 9);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        let title = match task {
            PendingOcr::Assign => "Procesando foto · serie y números",
            PendingOcr::Verify => "Procesando foto · lectura",
        };
        frame.render_widget(panel(title, t, true), pop);
        let pi = inner(pop);
        if pi.height < 3 || pi.width < 24 {
            return;
        }
        let (idx, total, path) = if let Some(b) = &self.batch {
            (b.index + 1, b.paths.len(), b.paths.get(b.index).cloned().unwrap_or_default())
        } else {
            (1, 1, String::new())
        };
        let line1 = format!("⏳ Analizando foto {idx}/{total}…");
        put(frame.buffer_mut(), pi, pi.x, pi.y, &clip(&line1, pi.width as usize), bold(t, t.accent));
        let stage = match task {
            PendingOcr::Assign => "Leyendo serie, números detectados y código de registro (OCR)…",
            PendingOcr::Verify => "Leyendo dígitos de la lectura (OCR)…",
        };
        if pi.height >= 2 {
            put(frame.buffer_mut(), pi, pi.x, pi.y + 1, &clip(stage, pi.width as usize), fg(t, t.fg));
        }
        if pi.height >= 3 {
            put(
                frame.buffer_mut(),
                pi,
                pi.x,
                pi.y + 2,
                &clip("Tesseract está trabajando; esto puede tardar unos segundos. Por favor espera…", pi.width as usize),
                fg(t, t.muted),
            );
        }
        if pi.height >= 4 && !path.is_empty() {
            let fname = std::path::Path::new(&path).file_name().and_then(|s| s.to_str()).unwrap_or(&path);
            put(frame.buffer_mut(), pi, pi.x, pi.y + 3, &clip(fname, pi.width as usize), fg(t, t.muted));
        }
    }

    fn footer_hints(&self) -> String {
        let t = self.theme();
        let _ = t;
        match self.screen {
            Screen::Dashboard => " ↑↓/[ ] medidor · clic grupo / { } grupo · v grupo/medidor · Shift+↑↓ ordenar · r registro · a lectura · f foto · i importar · 1-9/Tab secciones · Esc Resumen · ? ayuda · q salir".into(),
            Screen::Charts => " ↑↓/[ ] medidor · g periodo · m línea/barras · c comparar · ←→ mover · Inicio hoy · r registro · a lectura · ? ayuda".into(),
            Screen::History => {
                if self.history_sheet {
                    " Hoja: ↑↓←→ mover · Enter editar · a nueva fila · d borrar · s/Esc volver a Historial · r registro · [ ] medidor".into()
                } else {
                    " ↑↓/[ ] medidor · k/j/PgUp/PgDn lectura · a añadir · e editar · d borrar · s hoja de cálculo · r registro · ? ayuda".into()
                }
            }
            Screen::Meters => " ←→ panel · ↑↓ elegir · g gestionar grupos · a medidor · n registro · e editar · d borrar · ? ayuda".into(),
            Screen::Costs => " ↑↓/[ ] medidor · t editar tarifa · p periodo facturado · 6 metas · ? ayuda".into(),
            Screen::Targets => " ↑↓ elegir · a nueva meta · e editar · d borrar · ? ayuda".into(),
            Screen::Photos => {
                if self.photo_input_focus {
                    " Escribiendo rutas · Enter analizar lote · Alt+Enter otra línea · Ctrl+U limpiar · Esc salir del campo".into()
                } else {
                    " Pulsa Enter para enfocar el campo de rutas · 1-9/Tab cambiar sección · Esc Resumen · ? ayuda · q salir".into()
                }
            }
            Screen::Import => {
                if self.import_input_focus {
                    " Escribiendo ruta · Enter previsualizar · Ctrl+U limpiar · Esc salir del campo".into()
                } else {
                    " Pulsa Enter para enfocar el campo de archivo · 1-9/Tab cambiar sección · Esc Resumen · ? ayuda · q salir".into()
                }
            }
            Screen::Settings => " b carpeta respaldo · k conservar · t notificaciones · d respaldo diario · l idioma · g grupos · c respaldar · p purgar fotos · e CSV · z paquete · i importar paquete · y sync LAN · r backup + borrar todo".into(),
        }
    }

    // ================================================================ DASHBOARD

    /// Shared always-visible meter tree (Kind → Group → Meter) used by Resumen, Gráficas,
    /// Historial and Costos. Every active meter is listed regardless of kind/group.
    fn draw_meter_list_panel(&mut self, frame: &mut Frame, area: Rect, t: &Theme, active: bool) {
        let rows = self.tree_rows();
        let total = rows.iter().filter(|r| matches!(r, MeterTreeRow::Meter(_))).count();
        let block = panel(format!("Medidores · {total}"), t, active);
        let li = inner(area);
        frame.render_widget(block, area);
        self.meter_hits.clear();
        self.group_hits.clear();
        if total == 0 {
            let p = Paragraph::new(tr_text("Sin medidores.\nVe a Medidores (4) y pulsa a.")).style(fg(t, t.muted));
            frame.render_widget(p, li);
            return;
        }
        let sel_id = self.selected_meter().map(|m| m.id);
        let sel_row = rows
            .iter()
            .position(|r| matches!(r, MeterTreeRow::Meter(m) if Some(m.id) == sel_id))
            .unwrap_or(0);
        let h = li.height as usize;
        let offset = if h == 0 || sel_row < h { 0 } else { sel_row + 1 - h };
        let mut row_kind = MeterKind::Electricity;
        for (row, item) in rows.iter().skip(offset).take(h).enumerate() {
            let y = li.y + row as u16;
            match item {
                MeterTreeRow::Kind { kind, count } => {
                    row_kind = *kind;
                    let line = format!("▾ {} ({})", kind.label(), count);
                    put(frame.buffer_mut(), li, li.x, y, &clip(&line, li.width as usize), bold(t, t.accent));
                }
                MeterTreeRow::Group { name, count, .. } => {
                    let label = name.as_deref().unwrap_or("Sin grupo");
                    let is_sel_group = self.dashboard_group_view
                        && self.group_kind == row_kind
                        && match name {
                            Some(g) => self.group_filter.as_deref().map(|f| !f.is_empty() && f.eq_ignore_ascii_case(g)).unwrap_or(false),
                            None => self.group_filter.as_deref().map(|f| f.is_empty()).unwrap_or(false),
                        };
                    let line = if is_sel_group {
                        format!("  ▾ {} ({}) · grupo", label, count)
                    } else {
                        format!("  ▾ {} ({})", label, count)
                    };
                    put(
                        frame.buffer_mut(),
                        li,
                        li.x,
                        y,
                        &clip(&line, li.width as usize),
                        if is_sel_group { bold(t, t.accent) } else { fg(t, t.muted) },
                    );
                    self.group_hits.push((y, li.x, li.x + li.width - 1, row_kind, name.clone()));
                }
                MeterTreeRow::Meter(m) => {
                    let selected = Some(m.id) == sel_id;
                    let row_sel = selected && active;
                    let style = if row_sel { sel_style(t) } else { fg(t, t.fg) };
                    if row_sel {
                        frame.buffer_mut().set_string(li.x, y, " ".repeat(li.width as usize), Style::default().bg(t.sel_bg));
                    }
                    let dot_color = kind_dot_color(t, m.kind);
                    put(
                        frame.buffer_mut(),
                        li,
                        li.x + 4,
                        y,
                        "●",
                        Style::default().fg(dot_color).bg(if row_sel { t.sel_bg } else { t.bg }),
                    );
                    let name_room = (li.width as usize).saturating_sub(6);
                    let right_opt = if li.width >= 32 {
                        last_meter_status(self, m).map(|(v, d, _)| format!("{} · {}", fmt_num(v, decimals_for(m.kind)), fmt_dm(d)))
                    } else {
                        None
                    };
                    let (name, right) = match right_opt {
                        Some(r) if r.width() + 2 < name_room => {
                            let room = name_room.saturating_sub(r.width() + 1);
                            (clip(&m.name, room), Some(r))
                        }
                        _ => (clip(&m.name, name_room), None),
                    };
                    put(frame.buffer_mut(), li, li.x + 6, y, &name, style);
                    if let Some(r) = right {
                        let rw = r.width() as u16;
                        put(
                            frame.buffer_mut(),
                            li,
                            li.x + li.width - rw,
                            y,
                            &r,
                            fg(t, if row_sel { t.sel_fg } else { t.muted }),
                        );
                    }
                    self.meter_hits.push((y, li.x, li.x + li.width - 1, m.id));
                }
            }
        }
    }

    fn draw_dashboard(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let left_w = if area.width >= 120 { 36 } else { 30 };
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(left_w), Constraint::Min(40)]).split(area);
        self.draw_meter_list_panel(frame, cols[0], &t, true);
        // Right side: combined group view or single selected meter.
        if self.dashboard_group_view {
            self.draw_dashboard_group(frame, cols[1], &t);
            return;
        }
        let Some(meter) = self.selected_meter() else {
            let block = panel("Resumen", &t, true);
            let ri = inner(cols[1]);
            frame.render_widget(block, cols[1]);
            frame.render_widget(Paragraph::new(tr_text("Aún no hay medidores. Pulsa 4 para ir a Medidores y crea el primero con a.")).style(fg(&t, t.muted)).wrap(Wrap { trim: true }), ri);
            return;
        };
        let regs = self.db.list_registers(meter.id).unwrap_or_default();
        let reg = self.selected_register();
        let Some(reg) = reg else {
            return;
        };
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(5), Constraint::Length(5), Constraint::Min(6), Constraint::Length(4)])
            .split(cols[1]);

        // Header line.
        let info = panel("Medidor seleccionado", &t, true);
        let ii = inner(rows[0]);
        frame.render_widget(info, rows[0]);
        let title = format!(
            "{}  ·  {}  ·  {}  ·  {}",
            meter.name,
            meter.location.as_deref().filter(|g| !g.trim().is_empty()).unwrap_or("Sin grupo"),
            meter.kind.label(),
            meter_type_label(&meter.meter_type)
        );
        put(frame.buffer_mut(), ii, ii.x, ii.y, &clip(&title, ii.width as usize), bold(&t, t.accent));
        let readings = self.db.list_readings(reg.id).unwrap_or_default();
        let last = readings.last();
        let last_s = match last {
            Some(r) => format!(
                "Registro: {} ({}/{})  ·  Última lectura: {} {} el {}",
                reg.name,
                self.register_idx.min(regs.len().saturating_sub(1)) + 1,
                regs.len(),
                fmt_qty(r.value, meter.reading_decimals.max(0) as usize),
                meter.kind.default_unit(),
                fmt_date_es(r.reading_date)
            ),
            None => format!("Registro: {}  ·  Sin lecturas todavía", reg.name),
        };
        if ii.height >= 2 {
            put(frame.buffer_mut(), ii, ii.x, ii.y + 1, &clip(&last_s, ii.width as usize), fg(&t, t.fg));
        }
        if ii.height >= 3 {
            let days = last.map(|r| (self.today - r.reading_date).num_days().max(0)).unwrap_or(0);
            let (status, st_style) = match last {
                None => ("⚠ Sin lecturas: añade la primera con a".to_string(), bold(&t, t.warn)),
                Some(_) if days >= 2 => (format!("⚠ Faltan {days} día(s) de lectura · pulsa a para registrar"), bold(&t, t.warn)),
                Some(r) if r.reading_date == self.today => ("✓ Lectura de hoy registrada".to_string(), bold(&t, t.ok)),
                _ => ("✓ Lectura al día (la de hoy se puede registrar con a)".to_string(), fg(&t, t.ok)),
            };
            put(frame.buffer_mut(), ii, ii.x, ii.y + 2, &clip(&status, ii.width as usize), st_style);
        }

        // Summary calculations.
        let today = self.today;
        let pts = full_points(self, reg.id, today);
        let tariff = self.db.get_tariff(meter.id).ok().flatten();
        let cycle = cycle_for_meter(&self.db, meter.id, today).ok().flatten();
        let (m_start, m_end) = month_range(today);
        let w_start = today - Duration::days(6);
        let month_sum = sum_range(&pts, m_start, today);
        let month_fc = period_forecast(&pts, m_start, m_end, today, 14);
        let week_sum = sum_range(&pts, w_start, today);
        let month_cost = tariff.as_ref().map(|_| meter_cost_for_range(&self.db, meter.id, m_start, today).unwrap_or_default());
        let cycle_cost = match (&tariff, cycle) {
            (Some(_), Some(c)) => Some(meter_cost_for_range(&self.db, meter.id, c.start, today.min(c.last_day())).unwrap_or_default()),
            _ => None,
        };
        let last_day = pts.iter().rev().find(|p| p.consumption.is_some());
        let unit = meter.kind.default_unit();
        let kind = meter.kind;

        let cards = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Ratio(1, 4); 4]).split(rows[1]);
        // Card 1: last day.
        let mut c1: Vec<Line> = Vec::new();
        match last_day {
            Some(p) => {
                c1.push(Line::from(vec![
                    Span::styled(format!("{} ", fmt_qty(p.consumption.unwrap_or(0.0), decimals_for(kind))), bold(&t, t.highlight)),
                    Span::styled(unit.to_string(), fg(&t, t.muted)),
                    if p.consumption_estimated { Span::styled(" ~", fg(&t, t.warn)) } else { Span::raw("") },
                ]));
                c1.push(Line::from(Span::styled(fmt_date_es(p.date), fg(&t, t.muted))));
            }
            None => {
                c1.push(Line::from(Span::styled("—", bold(&t, t.muted))));
                c1.push(Line::from(Span::styled("requiere 2 lecturas", fg(&t, t.muted))));
            }
        }
        draw_card(frame, cards[0], "Último día", c1, &t);
        // Card 2: week.
        let week_days = 7i64;
        let mut c2: Vec<Line> = Vec::new();
        if pts.iter().any(|p| p.consumption.is_some()) {
            c2.push(Line::from(vec![
                Span::styled(fmt_qty(week_sum.total, decimals_for(kind)), bold(&t, t.highlight)),
                Span::styled(format!(" {unit}"), fg(&t, t.muted)),
            ]));
            c2.push(Line::from(Span::styled(format!("prom {} /día", fmt_qty(week_sum.total / week_days.max(1) as f64, 2)), fg(&t, t.muted))));
        } else {
            c2.push(Line::from(Span::styled("—", bold(&t, t.muted))));
            c2.push(Line::from(Span::styled("sin consumo calculable", fg(&t, t.muted))));
        }
        draw_card(frame, cards[1], "Últimos 7 días", c2, &t);
        // Card 3: month.
        let mut c3: Vec<Line> = Vec::new();
        c3.push(Line::from(vec![
            Span::styled(fmt_qty(month_sum.total, decimals_for(kind)), bold(&t, t.highlight)),
            Span::styled(format!(" {unit}"), fg(&t, t.muted)),
        ]));
        let proj = match &month_fc {
            Some(f) => format!("proy. {} {unit}", fmt_qty(f.projected, decimals_for(kind))),
            None => "proy. —".into(),
        };
        c3.push(Line::from(Span::styled(proj, fg(&t, t.muted))));
        c3.push(Line::from(Span::styled(
            if month_sum.data_days > 0 {
                format!("costo {}", fmt_money(month_cost.map(|c| c.total).unwrap_or(0.0)))
            } else {
                "costo —".to_string()
            },
            fg(&t, t.muted),
        )));
        draw_card(frame, cards[2], "Mes actual", c3, &t);
        // Card 4: cycle.
        let mut c4: Vec<Line> = Vec::new();
        let has_usage = cycle_cost.as_ref().map(|c| c.usage > 0.0 || c.credit > 0.0).unwrap_or(false);
        match (&cycle, &cycle_cost) {
            (Some(c), Some(cost)) if has_usage => {
                c4.push(Line::from(Span::styled(format!("costo {}", fmt_money(cost.total)), bold(&t, t.accent))));
                let sub = if cost.credit > 0.0 {
                    format!("{} {unit} · crédito {}", fmt_qty(cost.usage, decimals_for(kind)), fmt_money(cost.credit))
                } else {
                    format!("{} {unit} · ciclo {}–{}", fmt_qty(cost.usage, decimals_for(kind)), fmt_dm(c.start), fmt_dm(c.last_day()))
                };
                c4.push(Line::from(Span::styled(sub, fg(&t, t.muted))));
                if meter.kind == MeterKind::Water && tariff.as_ref().and_then(|x| x.flat_price).unwrap_or(0.0) <= 0.0 {
                    c4.push(Line::from(Span::styled("⚠ tarifa de agua en $0 · edítala en Costos", fg(&t, t.warn))));
                }
            }
            (Some(c), _) => {
                c4.push(Line::from(Span::styled(format!("{} – {}", fmt_dm(c.start), fmt_dm(c.last_day())), fg(&t, t.fg))));
                c4.push(Line::from(Span::styled("sin consumo aún", fg(&t, t.muted))));
            }
            _ => {
                c4.push(Line::from(Span::styled("Sin tarifa", bold(&t, t.warn))));
                c4.push(Line::from(Span::styled("pulsa 5 y edita con t", fg(&t, t.muted))));
            }
        }
        draw_card(frame, cards[3], "Ciclo actual", c4, &t);

        // Daily chart: last 7 days, bars by default on Resumen.
        let chart_window_start = today - Duration::days(6);
        let mut vals: Vec<Option<f64>> = (0..7)
            .map(|i| {
                let d = chart_window_start + Duration::days(i);
                pts.iter().find(|p| p.date == d).and_then(|p| p.consumption)
            })
            .collect();
        if vals.iter().all(|v| v.is_none()) && pts.iter().any(|p| p.consumption.is_some()) {
            // Fall back to the last 7 available days so old data is not hidden.
            let avail: Vec<&DailyPoint> = pts.iter().filter(|p| p.consumption.is_some()).rev().take(7).collect();
            vals = avail.into_iter().rev().map(|p| p.consumption).collect();
        }
        let chart_area = rows[2];
        let chart_block = panel(format!("Consumo diario · últimos 7 días · {}", reg.name), &t, false);
        let ci = inner(chart_area);
        frame.render_widget(chart_block, chart_area);
        let any = vals.iter().any(|v| v.is_some());
        if !any {
            let msg = "Aún no hay consumo calculable.\nNecesitas al menos dos lecturas del registro para ver la gráfica.";
            frame.render_widget(Paragraph::new(tr_text(msg)).style(fg(&t, t.muted)).alignment(Alignment::Center).wrap(Wrap { trim: true }), ci);
        } else {
            let max_v = vals.iter().filter_map(|v| *v).fold(0.0f64, f64::max).max(0.001);
            let xlabels: Vec<String> = (0..7).map(|i| fmt_dm(chart_window_start + Duration::days(i))).collect();
            draw_chart(frame, ci, self, &[vals], &xlabels, ChartMode::Bars, nice_max(max_v * 1.05), kind_bar_color(kind));
        }

        // Alerts box.
        let alert_area = rows[3];
        frame.render_widget(panel("Alertas y metas", &t, false), alert_area);
        let ai = inner(alert_area);
        let mut lines: Vec<Line> = Vec::new();
        if days_since_last(&readings, today) >= 2 || readings.is_empty() {
            if readings.is_empty() {
                lines.push(Line::from(Span::styled("⚠ Sin lecturas para este registro.", bold(&t, t.warn))));
            } else {
                let d = days_since_last(&readings, today);
                lines.push(Line::from(Span::styled(format!("⚠ Faltan {d} día(s) de lectura en {} (aviso diario activo).", reg.name), fg(&t, t.warn))));
            }
        }
        for a in detect_anomalies(&pts, AnomalyOptions::default()).into_iter().rev().take(2) {
            lines.push(Line::from(Span::styled(
                format!(
                    "▲ Salto el {}: {} {} (habitual {}).",
                    fmt_date_es(a.date),
                    fmt_qty(a.value, decimals_for(kind)),
                    unit,
                    fmt_qty(a.baseline_median, decimals_for(kind))
                ),
                fg(&t, t.warn),
            )));
        }
        let targets = evaluate_targets(&self.db, today).unwrap_or_default();
        for s in targets.iter().filter(|s| s.meter_id == meter.id && s.state != TargetState::Ok).take(2) {
            let color = if s.state == TargetState::Exceeded { t.err } else { t.warn };
            let mark = if s.state == TargetState::Exceeded { "✖" } else { "⚠" };
            lines.push(Line::from(Span::styled(format!("{mark} Meta {}: {}% ({})", s.target_label(), fmt_num(s.pct, 0), fmt_qty_unit(s.current, kind)), fg(&t, color))));
        }
        if lines.is_empty() {
            lines.push(Line::from(Span::styled("Sin alertas. Lecturas y metas en orden.", fg(&t, t.ok))));
        }
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), ai);
    }

    fn draw_dashboard_group(&self, frame: &mut Frame, area: Rect, t: &Theme) {
        let meters = self.context_meters();
        let today = self.today;
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(4), Constraint::Length(5), Constraint::Min(6), Constraint::Length(5)])
            .split(area);
        frame.render_widget(panel(format!("Resumen del grupo · {}", self.group_filter_label()), t, true), rows[0]);
        let hi = inner(rows[0]);
        if meters.is_empty() {
            put(frame.buffer_mut(), hi, hi.x, hi.y, &clip("Sin medidores en este grupo. Elige otro medidor en el árbol o pulsa 4 para añadir uno.", hi.width as usize), fg(t, t.muted));
            return;
        }
        let elec_n = meters.iter().filter(|m| m.kind == MeterKind::Electricity).count();
        let water_n = meters.iter().filter(|m| m.kind == MeterKind::Water).count();
        let header = format!(
            "Grupo: {}  ·  {} medidor(es)  ·  {} electricidad · {} agua",
            self.group_filter_label(), meters.len(), elec_n, water_n
        );
        if hi.height >= 1 {
            put(frame.buffer_mut(), hi, hi.x, hi.y, &clip(&header, hi.width as usize), bold(t, t.accent));
        }
        if hi.height >= 2 {
            let sub = "Consumo combinado de los medidores de este grupo; costos sumados de todos los medidores con tarifa.";
            put(frame.buffer_mut(), hi, hi.x, hi.y + 1, &clip(sub, hi.width as usize), fg(t, t.muted));
        }

        let kinds: Vec<MeterKind> = [MeterKind::Electricity, MeterKind::Water]
            .into_iter()
            .filter(|k| meters.iter().any(|m| m.kind == *k))
            .collect();
        let maps: Vec<(MeterKind, BTreeMap<NaiveDate, f64>)> = kinds
            .iter()
            .map(|k| (*k, group_kind_map(self, &meters, *k, today)))
            .collect();
        let (m_start, m_end) = month_range(today);
        let cards = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Ratio(1, 4); 4]).split(rows[1]);

        // Card 1: last day (per kind).
        let mut c1: Vec<Line> = Vec::new();
        for (kind, map) in &maps {
            let color = kind_bar_color(*kind).unwrap_or(t.highlight);
            match map.iter().next_back() {
                Some((date, v)) => c1.push(Line::from(vec![
                    Span::styled(format!("{}: ", kind.label()), fg(t, t.muted)),
                    Span::styled(format!("{} {}", fmt_qty(*v, decimals_for(*kind)), kind.default_unit()), bold(t, color)),
                    Span::styled(format!(" · {}", fmt_date_es(*date)), fg(t, t.muted)),
                ])),
                None => c1.push(Line::from(Span::styled(format!("{}: —", kind.label()), fg(t, t.muted)))),
            }
        }
        draw_card(frame, cards[0], "Último día", c1, t);

        // Card 2: last 7 days per kind.
        let week_start = today - Duration::days(6);
        let mut c2: Vec<Line> = Vec::new();
        for (kind, map) in &maps {
            let color = kind_bar_color(*kind).unwrap_or(t.highlight);
            if map.is_empty() {
                c2.push(Line::from(Span::styled(format!("{}: —", kind.label()), fg(t, t.muted))));
            } else {
                let total = sum_map_range(map, week_start, today);
                c2.push(Line::from(vec![
                    Span::styled(format!("{}: ", kind.label()), fg(t, t.muted)),
                    Span::styled(format!("{} {}", fmt_qty(total, decimals_for(*kind)), kind.default_unit()), bold(t, color)),
                ]));
            }
        }
        draw_card(frame, cards[1], "Últimos 7 días", c2, t);

        // Card 3: current month usage by kind + total cost.
        let mut c3: Vec<Line> = Vec::new();
        for (kind, map) in &maps {
            let color = kind_bar_color(*kind).unwrap_or(t.highlight);
            if map.is_empty() {
                c3.push(Line::from(Span::styled(format!("{}: —", kind.label()), fg(t, t.muted))));
            } else {
                let total = sum_map_range(map, m_start, today);
                c3.push(Line::from(vec![
                    Span::styled(format!("{}: ", kind.label()), fg(t, t.muted)),
                    Span::styled(format!("{} {}", fmt_qty(total, decimals_for(*kind)), kind.default_unit()), bold(t, color)),
                ]));
            }
        }
        let mut month_cost = 0.0f64;
        let mut any_month_tariff = false;
        for m in &meters {
            if self.db.get_tariff(m.id).ok().flatten().is_some() {
                any_month_tariff = true;
                month_cost += meter_cost_for_range(&self.db, m.id, m_start, today).map(|c| c.total).unwrap_or(0.0);
            }
        }
        c3.push(Line::from(Span::styled(
            if any_month_tariff { format!("costo {}", fmt_money(month_cost)) } else { "costo —".into() },
            fg(t, t.muted),
        )));
        let _ = m_end;
        draw_card(frame, cards[2], "Mes actual", c3, t);

        // Card 4: current cycle total cost.
        let mut c4: Vec<Line> = Vec::new();
        let mut cycle_cost = 0.0f64;
        let mut cycle_meters = 0usize;
        for m in &meters {
            if self.db.get_tariff(m.id).ok().flatten().is_none() {
                continue;
            }
            if let Some(c) = cycle_for_meter(&self.db, m.id, today).ok().flatten() {
                let end = today.min(c.last_day());
                cycle_cost += meter_cost_for_range(&self.db, m.id, c.start, end).map(|x| x.total).unwrap_or(0.0);
                cycle_meters += 1;
            }
        }
        if cycle_meters > 0 {
            c4.push(Line::from(Span::styled(format!("costo {}", fmt_money(cycle_cost)), bold(t, t.accent))));
            c4.push(Line::from(Span::styled(format!("{} medidor(es) con tarifa", cycle_meters), fg(t, t.muted))));
        } else {
            c4.push(Line::from(Span::styled("Sin tarifa", bold(t, t.warn))));
            c4.push(Line::from(Span::styled("Sin costo calculable", fg(t, t.muted))));
        }
        draw_card(frame, cards[3], "Ciclo actual", c4, t);

        // Combined daily charts: split by kind when both electricity and water are present.
        let chart_area = rows[2];
        if maps.is_empty() {
            frame.render_widget(Paragraph::new(tr_text("Sin medidores en este grupo.")).style(fg(t, t.muted)).alignment(Alignment::Center), chart_area);
        } else if maps.len() == 1 {
            self.draw_group_kind_chart(frame, chart_area, t, maps[0].0, &maps[0].1, today);
        } else {
            let split = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
                .split(chart_area);
            for (i, (kind, map)) in maps.iter().enumerate() {
                self.draw_group_kind_chart(frame, split[i], t, *kind, map, today);
            }
        }

        // Alerts and targets for all meters/registers in the group.
        frame.render_widget(panel("Alertas y metas del grupo", t, false), rows[3]);
        let ai = inner(rows[3]);
        let mut lines: Vec<Line> = Vec::new();
        for m in &meters {
            for r in self.db.list_registers(m.id).unwrap_or_default().into_iter().filter(|r| r.enabled) {
                let readings = self.db.list_readings(r.id).unwrap_or_default();
                match readings.last() {
                    None => lines.push(Line::from(Span::styled(format!("⚠ {} · {}: sin lecturas", m.name, r.name), fg(t, t.warn)))),
                    Some(last) => {
                        let days = (today - last.reading_date).num_days().max(0);
                        if days >= 2 {
                            lines.push(Line::from(Span::styled(format!("⚠ {} · {}: faltan {} día(s)", m.name, r.name, days), fg(t, t.warn))));
                        }
                    }
                }
            }
        }
        let meter_ids: Vec<i64> = meters.iter().map(|m| m.id).collect();
        for s in evaluate_targets(&self.db, today).unwrap_or_default().into_iter().filter(|s| meter_ids.contains(&s.meter_id) && s.state != TargetState::Ok) {
            let color = if s.state == TargetState::Exceeded { t.err } else { t.warn };
            let mark = if s.state == TargetState::Exceeded { "✖" } else { "⚠" };
            lines.push(Line::from(Span::styled(format!("{mark} Meta {}: {}% ({})", s.target_label(), fmt_num(s.pct, 0), fmt_qty(s.current, 2)), fg(t, color))));
        }
        if lines.is_empty() {
            lines.push(Line::from(Span::styled("Sin alertas. Lecturas y metas en orden.", fg(t, t.ok))));
        }
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), ai);
    }

    fn draw_group_kind_chart(&self, frame: &mut Frame, area: Rect, t: &Theme, kind: MeterKind, map: &BTreeMap<NaiveDate, f64>, today: NaiveDate) {
        if area.height < 3 {
            return;
        }
        let start = today - Duration::days(6);
        let mut vals: Vec<Option<f64>> = (0..7)
            .map(|i| map.get(&(start + Duration::days(i))).copied())
            .collect();
        if vals.iter().all(|v| v.is_none()) && !map.is_empty() {
            vals = map.iter().rev().take(7).collect::<Vec<_>>().into_iter().rev().map(|(_, v)| Some(*v)).collect();
        }
        frame.render_widget(panel(format!("Consumo diario · últimos 7 días · {}", kind.label()), t, false), area);
        let ci = inner(area);
        if ci.height == 0 || ci.width == 0 {
            return;
        }
        let any = vals.iter().any(|v| v.is_some());
        if !any {
            frame.render_widget(
                Paragraph::new(tr_text("Sin consumo calculable en los últimos 7 días.")).style(fg(t, t.muted)).alignment(Alignment::Center).wrap(Wrap { trim: true }),
                ci,
            );
            return;
        }
        let max_v = vals.iter().filter_map(|v| *v).fold(0.0f64, f64::max).max(0.001);
        let labels: Vec<String> = (0..7).map(|i| fmt_dm(start + Duration::days(i))).collect();
        draw_chart(frame, ci, self, &[vals], &labels, ChartMode::Bars, nice_max(max_v * 1.05), kind_bar_color(kind));
    }

    // ================================================================ CHARTS

    fn draw_charts(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let left_w = if area.width >= 120 { 36 } else { 30 };
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(left_w), Constraint::Min(40)]).split(area);
        self.draw_meter_list_panel(frame, cols[0], &t, true);
        let area = cols[1];
        let Some(meter) = self.selected_meter() else { return };
        let regs = self.db.list_registers(meter.id).unwrap_or_default();
        if regs.is_empty() {
            return;
        }
        let reg = self.selected_register().unwrap_or_else(|| regs[0].clone());
        let today = self.today;
        let group_mode = self.dashboard_group_view && !self.context_meters().is_empty();
        let group_pts: Vec<DailyPoint> = if group_mode {
            group_kind_map(self, &self.context_meters(), self.group_kind, today)
                .into_iter()
                .map(|(date, v)| DailyPoint {
                    date,
                    consumption: Some(v),
                    cumulative: None,
                    cumulative_estimated: false,
                    consumption_estimated: false,
                    reading_id: None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let compare_view = self.compare && !group_mode;
        let anchor = chart_anchor(today, self.chart_gran, self.chart_offset);
        let n_buckets = match self.chart_gran {
            Granularity::Day => 30usize,
            Granularity::Week => 12,
            Granularity::Month => 12,
        };
        let gran = self.chart_gran;
        let cutoff = bucket_start_of(anchor, gran);

        // Build series: compare = consumption registers of all meters of the same kind.
        struct ChartSeries {
            label: String,
            values: Vec<Option<f64>>,
            total: f64,
            avg: f64,
            estimated_days: usize,
        }
        let mut chart_series: Vec<ChartSeries> = Vec::new();
        let mut bucket_starts: Vec<NaiveDate> = Vec::new();
        if group_mode {
            let buckets: Vec<UsageBucket> = aggregate(&group_pts, gran).into_iter().filter(|b| b.start <= cutoff).collect();
            let tail: Vec<UsageBucket> = buckets.into_iter().rev().take(n_buckets).collect::<Vec<_>>().into_iter().rev().collect();
            bucket_starts = tail.iter().map(|b| b.start).collect();
            let values: Vec<Option<f64>> = tail.iter().map(|b| Some(b.value)).collect();
            let total = tail.iter().map(|b| b.value).sum();
            let estimated = tail.iter().map(|b| b.estimated_days).sum();
            let count = tail.len();
            chart_series.push(ChartSeries {
                label: format!("Grupo {} · {} medidor(es)", self.group_filter_label(), self.context_meters().len()),
                values,
                total,
                avg: if count > 0 { total / count as f64 } else { 0.0 },
                estimated_days: estimated,
            });
        } else if compare_view {
            // First pass: collect the union of bucket starts across all comparable registers.
            let mut maps: Vec<(String, BTreeMap<NaiveDate, UsageBucket>)> = Vec::new();
            for (m, rlist) in self.meters_and_registers() {
                if m.kind != meter.kind {
                    continue;
                }
                for r in rlist.into_iter().filter(|r| r.enabled && r.role == RegisterRole::Consumption) {
                    let pts = full_points(self, r.id, today);
                    let buckets: BTreeMap<NaiveDate, UsageBucket> = aggregate(&pts, gran).into_iter().map(|b| (b.start, b)).collect();
                    for d in buckets.keys().filter(|d| **d <= cutoff) {
                        if !bucket_starts.contains(d) {
                            bucket_starts.push(*d);
                        }
                    }
                    maps.push((format!("{} · {}", m.name, r.name), buckets));
                }
            }
            bucket_starts.sort();
            let keep: Vec<NaiveDate> = bucket_starts.iter().rev().take(n_buckets).copied().collect::<Vec<_>>().into_iter().rev().collect();
            bucket_starts = keep;
            for (label, buckets) in maps {
                let values: Vec<Option<f64>> = bucket_starts.iter().map(|d| buckets.get(d).map(|b| b.value)).collect();
                let total = values.iter().filter_map(|v| *v).sum();
                let count = values.iter().filter(|v| v.is_some()).count();
                let estimated: usize = bucket_starts.iter().filter_map(|d| buckets.get(d)).map(|b| b.estimated_days).sum();
                chart_series.push(ChartSeries {
                    label,
                    values,
                    total,
                    avg: if count > 0 { total / count as f64 } else { 0.0 },
                    estimated_days: estimated,
                });
            }
        } else {
            let pts = full_points(self, reg.id, today);
            let buckets: Vec<UsageBucket> = aggregate(&pts, gran).into_iter().filter(|b| b.start <= cutoff).collect();
            let tail: Vec<UsageBucket> = buckets.into_iter().rev().take(n_buckets).collect::<Vec<_>>().into_iter().rev().collect();
            bucket_starts = tail.iter().map(|b| b.start).collect();
            let values: Vec<Option<f64>> = tail.iter().map(|b| Some(b.value)).collect();
            let total = tail.iter().map(|b| b.value).sum();
            let estimated = tail.iter().map(|b| b.estimated_days).sum();
            let count = tail.len();
            chart_series.push(ChartSeries {
                label: format!("{} · {}", meter.name, reg.name),
                values,
                total,
                avg: if count > 0 { total / count as f64 } else { 0.0 },
                estimated_days: estimated,
            });
        }
        let labels: Vec<String> = bucket_starts.iter().map(|d| bucket_label(*d, gran)).collect();

        // Controls.
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(2), Constraint::Min(10), Constraint::Length(5)])
            .split(area);
        let ctrl_area = rows[0];
        let c1 = if group_mode {
            Line::from(vec![
                Span::styled("Grupo: ", fg(&t, t.muted)),
                Span::styled(self.group_filter_label(), bold(&t, t.accent)),
                Span::styled(format!("  ·  {} medidor(es)  ·  datos combinados (v)", self.context_meters().len()), fg(&t, t.ok)),
            ])
        } else {
            Line::from(vec![
                Span::styled("Medidor: ", fg(&t, t.muted)),
                Span::styled(meter.name.clone(), bold(&t, t.accent)),
                Span::styled("  [ ]  ", fg(&t, t.muted)),
                Span::styled("Registro: ", fg(&t, t.muted)),
                Span::styled(reg.name.clone(), bold(&t, t.fg)),
                Span::styled("  (r)  ", fg(&t, t.muted)),
                Span::styled(if compare_view { format!("Comparando {} registros de {}", chart_series.len(), meter.kind.label()) } else { format!("Vista individual") }, fg(&t, if compare_view { t.ok } else { t.muted })),
            ])
        };
        let c2 = Line::from(vec![
            Span::styled("Periodo: ", fg(&t, t.muted)),
            Span::styled(format!("{} (g)", gran.label()), bold(&t, t.highlight)),
            Span::styled("  ·  Vista: ", fg(&t, t.muted)),
            Span::styled(format!("{} (m)", if self.chart_mode == ChartMode::Line { "Línea" } else { "Barras" }), bold(&t, t.highlight)),
            Span::styled("  ·  Comparar: ", fg(&t, t.muted)),
            Span::styled(if compare_view { "Sí (c)" } else { "No (c)" }, bold(&t, if compare_view { t.ok } else { t.highlight })),
            Span::styled("  ·  Ventana: ", fg(&t, t.muted)),
            Span::styled(format!("{} → {}", labels.first().cloned().unwrap_or_default(), labels.last().cloned().unwrap_or_default()), fg(&t, t.fg)),
            Span::styled("  ·  ←→ mover, Inicio = hoy", fg(&t, t.muted)),
        ]);
        frame.render_widget(Paragraph::new(tr_text(Text::from(vec![c1, c2]))).style(Style::default().bg(t.bg)), ctrl_area);

        // Chart + calendar.
        let mid = rows[1];
        let show_cal = mid.width >= 92;
        let mid_cols = if show_cal {
            Layout::default().direction(Direction::Horizontal).constraints([Constraint::Min(40), Constraint::Length(31)]).split(mid)
        } else {
            Layout::default().direction(Direction::Horizontal).constraints([Constraint::Min(40)]).split(mid)
        };
        let chart_panel_area = mid_cols[0];
        let chart_title = if group_mode {
            format!("Consumo combinado del grupo · {} · {}", self.group_filter_label(), gran.label())
        } else if compare_view {
            format!("Comparación · {} · {}", meter.kind.label(), gran.label())
        } else {
            format!("Consumo por {} · {}", gran.label().to_lowercase(), reg.name)
        };
        frame.render_widget(panel(chart_title, &t, true), chart_panel_area);
        let ci = inner(chart_panel_area);
        let all_none = chart_series.iter().all(|s| s.values.iter().all(|v| v.is_none()));
        if all_none || chart_series.is_empty() {
            let msg = "Sin datos en esta ventana.\nAñade lecturas o mueve la ventana con ← → (Inicio vuelve a hoy).";
            frame.render_widget(Paragraph::new(tr_text(msg)).style(fg(&t, t.muted)).alignment(Alignment::Center).wrap(Wrap { trim: true }), ci);
        } else {
            let max_v = chart_series.iter().flat_map(|s| s.values.iter().filter_map(|v| *v)).fold(0.0f64, f64::max).max(0.001);
            let series: Vec<Vec<Option<f64>>> = chart_series.iter().map(|s| s.values.clone()).collect();
            let mode = if compare_view { ChartMode::Line } else { self.chart_mode };
            let bar_color = if compare_view { None } else { kind_bar_color(meter.kind) };
            draw_chart(frame, ci, self, &series, &labels, mode, nice_max(max_v * 1.08), bar_color);
        }
        if show_cal {
            let cal_area = mid_cols[1];
            self.draw_calendar(frame, cal_area, &t, self.selected_register().map(|r| r.id), anchor, meter.kind);
        }

        // Stats / legend.
        let stats_area = rows[2];
        let stats_title = if compare_view { "Series comparadas" } else { "Estadísticas de la ventana" };
        frame.render_widget(panel(stats_title, &t, false), stats_area);
        let si = inner(stats_area);
        let mut lines: Vec<Line> = Vec::new();
        if compare_view {
            for (i, s) in chart_series.iter().enumerate().take(si.height as usize) {
                let color = series_color(&t, i);
                lines.push(Line::from(vec![
                    Span::styled("● ", Style::default().fg(color).bg(t.bg)),
                    Span::styled(format!("{}  ", clip(&s.label, 42)), fg(&t, t.fg)),
                    Span::styled(format!("total {}  ·  prom {}", fmt_qty_unit(s.total, meter.kind), fmt_qty_unit(s.avg, meter.kind)), fg(&t, t.muted)),
                ]));
            }
            if chart_series.len() > si.height as usize {
                lines.push(Line::from(Span::styled(format!("… y {} series más (reduce la terminal o filtra)", chart_series.len() - si.height as usize), fg(&t, t.muted))));
            }
        } else if let Some(s) = chart_series.first() {
            let unit = meter.kind.default_unit();
            lines.push(Line::from(vec![
                Span::styled("Total ventana: ", fg(&t, t.muted)),
                Span::styled(fmt_qty_unit(s.total, meter.kind), bold(&t, t.highlight)),
                Span::styled(format!("  ·  Promedio por bucket: {}", fmt_qty_unit(s.avg, meter.kind)), fg(&t, t.fg)),
                Span::styled(format!("  ·  Días estimados por interpolación: {}", s.estimated_days), fg(&t, if s.estimated_days > 0 { t.warn } else { t.muted })),
            ]));
            if let Some((idx, v)) = s.values.iter().enumerate().filter_map(|(i, v)| v.map(|x| (i, x))).max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal)) {
                let pts_fc = if group_mode { group_pts.clone() } else { full_points(self, reg.id, today) };
                let f = period_forecast(&pts_fc, month_range(today).0, month_range(today).1, today, 14);
                lines.push(Line::from(vec![
                    Span::styled("Máximo: ", fg(&t, t.muted)),
                    Span::styled(format!("{} en {}", fmt_qty_unit(v, meter.kind), labels.get(idx).cloned().unwrap_or_default()), fg(&t, t.fg)),
                    Span::styled(format!("  ·  Proyección del mes: {}", f.map(|x| fmt_qty_unit(x.projected, meter.kind)).unwrap_or_else(|| "—".into())), fg(&t, t.muted)),
                ]));
            }
            let pts = if group_mode { group_pts.clone() } else { full_points(self, reg.id, today) };
            let anomalies: Vec<Anomaly> = detect_anomalies(&pts, AnomalyOptions::default());
            if let Some(a) = anomalies.iter().rev().find(|a| (today - a.date).num_days() <= 30) {
                lines.push(Line::from(Span::styled(
                    format!("▲ Salto reciente el {}: {} (habitual {})", fmt_date_es(a.date), fmt_qty_unit(a.value, meter.kind), fmt_qty_unit(a.baseline_median, meter.kind)),
                    fg(&t, t.warn),
                )));
            } else {
                lines.push(Line::from(Span::styled("Sin saltos anómalos recientes (referencia: 28 días, mediana + MAD).", fg(&t, t.ok))));
            }
            if si.height as usize > lines.len() {
                let _ = unit;
                lines.push(Line::from(Span::styled("La línea/barra usa caracteres braille (2×4 puntos por celda); los días estimados se interpolan solo entre lecturas conocidas.", fg(&t, t.muted))));
            }
        } else {
            lines.push(Line::from(Span::styled("Sin datos.", fg(&t, t.muted))));
        }
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), si);
    }

    fn draw_calendar(&self, frame: &mut Frame, area: Rect, t: &Theme, reg_id: Option<i64>, anchor: NaiveDate, kind: MeterKind) {
        frame.render_widget(panel(format!("Calor · {} {}", month_name_es(anchor.month()), anchor.year()), t, false), area);
        let ci = inner(area);
        if ci.width < 28 || ci.height < 5 {
            return;
        }
        let (first, days, first_wd) = month_grid(anchor);
        let points: Vec<DailyPoint> = match reg_id {
            Some(id) => {
                let readings = self.db.list_readings(id).unwrap_or_default();
                let first_read = readings.first().map(|r| r.reading_date).unwrap_or(first);
                daily_series(&readings, first_read.min(first), first + Duration::days(days as i64 + 7))
            }
            None => Vec::new(),
        };
        let val_for = |d: NaiveDate| -> (Option<f64>, bool) {
            points
                .iter()
                .find(|p| p.date == d)
                .map(|p| (p.consumption, p.consumption_estimated))
                .unwrap_or((None, false))
        };
        let max_val = (0..days)
            .filter_map(|i| val_for(first + Duration::days(i as i64)).0)
            .fold(0.0f64, f64::max)
            .max(0.001);
        // Weekday header.
        let mut header: Vec<Span> = Vec::new();
        for d in ["Lun", "Mar", "Mié", "Jue", "Vie", "Sáb", "Dom"] {
            header.push(Span::styled(format!("{:<4}", clip(d, 3)), fg(t, t.muted)));
        }
        frame.render_widget(Paragraph::new(tr_text(Line::from(header))).style(Style::default().bg(t.bg)), Rect { x: ci.x, y: ci.y, width: ci.width.min(28), height: 1 });
        let mut cells: Vec<(u32, NaiveDate, Option<f64>, bool)> = Vec::new();
        for i in 0..days {
            let date = first + Duration::days(i as i64);
            let (v, est) = val_for(date);
            cells.push((first_wd + i, date, v, est));
        }
        let weeks = ((first_wd + days).div_ceil(7)).min(6);
        for w in 0..weeks {
            let y = ci.y + 1 + w as u16;
            if y >= ci.y + ci.height {
                break;
            }
            for wd in 0..7usize {
                let idx = w as usize * 7 + wd;
                let date_opt = cells.iter().find(|(pos, _, _, _)| *pos as usize == idx).map(|(_, d, v, e)| (*d, *v, *e));
                let x = ci.x + (wd * 4) as u16;
                let (text, bg, fg_color, bold_flag) = match date_opt {
                    None => ("    ".to_string(), t.bg, t.bg, false),
                    Some((d, v, est)) => {
                        let marker = if est { "~" } else { " " };
                        let txt = format!("{:>2}{} ", d.day(), marker);
                        match v {
                            Some(v) => {
                                let level = heat_level(v, max_val);
                                let bg = mix(t.bg, t.highlight, 0.18 + 0.20 * level as f64);
                                let fg_color = if luminance(bg) > 130.0 { t.bg } else { t.fg };
                                (txt, bg, fg_color, d == anchor)
                            }
                            None => (txt, mix(t.bg, t.fg, 0.06), t.muted, false),
                        }
                    }
                };
                let mut st = Style::default().fg(fg_color).bg(bg);
                if bold_flag {
                    st = st.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
                }
                if x + 4 <= ci.x + ci.width {
                    let text = i18n::tr(&text);
                    frame.buffer_mut().set_string(x, y, &text, st);
                }
            }
        }
        // Legend under the weeks.
        let ly = ci.y + 1 + weeks as u16 + 1;
        if ly < ci.y + ci.height {
            let mut spans = vec![Span::styled("Escala ", fg(t, t.muted))];
            for level in 1..=4 {
                let bg = mix(t.bg, t.highlight, 0.18 + 0.20 * level as f64);
                spans.push(Span::styled("  ", Style::default().bg(bg)));
            }
            spans.push(Span::styled(format!(" máx {} {}", fmt_qty(max_val, decimals_for(kind)), kind.default_unit()), fg(t, t.muted)));
            frame.render_widget(Paragraph::new(tr_text(Line::from(spans))).style(Style::default().bg(t.bg)), Rect { x: ci.x, y: ly, width: ci.width, height: 1 });
        }
    }

    // ================================================================ HISTORY

    fn draw_history(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let left_w = if area.width >= 120 { 36 } else { 30 };
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(left_w), Constraint::Min(40)]).split(area);
        self.draw_meter_list_panel(frame, cols[0], &t, true);
        let area = cols[1];
        if self.history_sheet {
            self.draw_history_sheet(frame, area, &t);
            return;
        }
        let Some(meter) = self.selected_meter() else { return };
        let Some(reg) = self.selected_register() else { return };
        let readings = self.readings_desc(reg.id);
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(1), Constraint::Min(6), Constraint::Length(3)]).split(area);
        put(
            frame.buffer_mut(),
            rows[0],
            rows[0].x,
            rows[0].y,
            &clip(&format!("Medidor: {} ({}) [ ]   ·   Registro: {} (r)   ·   {} lectura(s)", meter.name, meter.location.as_deref().filter(|g| !g.trim().is_empty()).unwrap_or("Sin grupo"), reg.name, readings.len()), rows[0].width as usize),
            fg(&t, t.fg),
        );
        let table_area = rows[1];
        frame.render_widget(panel("Historial de lecturas (más recientes primero)", &t, true), table_area);
        let ti = inner(table_area);
        let pts = full_points(self, reg.id, self.today);
        let unit = meter.kind.default_unit();
        let date_w = 11usize;
        let val_w = 12usize;
        let cons_w = 14usize;
        let src_w = 9usize;
        let note_w = (ti.width as usize).saturating_sub(date_w + val_w + cons_w + src_w + 4).max(6);
        let header = format!(
            "{} {} {} {} {}",
            pad("Fecha", date_w),
            pad("Valor", val_w),
            pad("Uso/día", cons_w),
            pad("Fuente", src_w),
            pad("Nota", note_w)
        );
        put(frame.buffer_mut(), ti, ti.x, ti.y, &header, bold(&t, t.muted));
        if readings.is_empty() {
            put(frame.buffer_mut(), ti, ti.x, ti.y + 1, "Sin lecturas. Pulsa a para añadir la primera.", fg(&t, t.muted));
        } else {
            let visible = (ti.height as usize).saturating_sub(1).max(1);
            self.history_sel = self.history_sel.min(readings.len() - 1);
            let offset = if self.history_sel >= visible { self.history_sel + 1 - visible } else { 0 };
            for (row, (i, r)) in readings.iter().enumerate().skip(offset).take(visible).enumerate() {
                let y = ti.y + 1 + row as u16;
                let selected = i == self.history_sel;
                let base = if selected { sel_style(&t) } else { fg(&t, t.fg) };
                if selected {
                    frame.buffer_mut().set_string(ti.x, y, " ".repeat(ti.width as usize), Style::default().bg(t.sel_bg));
                }
                let pt = pts.iter().find(|p| p.date == r.reading_date);
                let cons = match pt.and_then(|p| p.consumption.map(|v| (v, p.consumption_estimated))) {
                    Some((v, est)) => format!("{}{}", fmt_qty(v, decimals_for(meter.kind)), if est { "~" } else { "" }),
                    None => "—".to_string(),
                };
                let note = r.note.clone().unwrap_or_default();
                let note_show = if note.is_empty() && r.photo_id.is_some() { "foto".to_string() } else { note };
                let line = format!(
                    "{} {} {} {} {}",
                    pad(&fmt_date_es(r.reading_date), date_w),
                    pad(&format!("{} {}", fmt_num(r.value, meter.reading_decimals.max(0) as usize), unit), val_w),
                    pad(&format!("{cons} {unit}"), cons_w),
                    pad(r.source.label(), src_w),
                    pad(&note_show, note_w)
                );
                put(frame.buffer_mut(), ti, ti.x, y, &line, base);
            }
        }
        // Details of selected reading.
        let detail_area = rows[2];
        frame.render_widget(panel("Detalle", &t, false), detail_area);
        let di = inner(detail_area);
        if let Some(r) = readings.get(self.history_sel.min(readings.len().saturating_sub(1))) {
            let photo = r.photo_id.and_then(|id| self.db.get_photo(id).ok().flatten());
            let mut s = format!(
                "{} · {} {} · fuente {} · confirmada {}",
                fmt_date_es(r.reading_date),
                fmt_num(r.value, meter.reading_decimals.max(0) as usize),
                unit,
                r.source.label(),
                if r.confirmed { "sí" } else { "no" }
            );
            if let Some(p) = photo {
                s.push_str(&format!(" · foto {} (purga {})", p.original_name, p.purge_after.chars().take(10).collect::<String>()));
            }
            put(frame.buffer_mut(), di, di.x, di.y, &clip(&s, di.width as usize), fg(&t, t.fg));
            if let Some(n) = &r.note {
                if di.height >= 2 {
                    put(frame.buffer_mut(), di, di.x, di.y + 1, &clip(&format!("Nota: {n}"), di.width as usize), fg(&t, t.muted));
                }
            }
        }
    }

    fn draw_history_sheet(&mut self, frame: &mut Frame, area: Rect, t: &Theme) {
        let Some((meter, reg, readings)) = self.sheet_readings() else { return };
        let total_rows = readings.len() + 1;
        self.sheet_row = self.sheet_row.min(total_rows - 1);
        self.sheet_col = self.sheet_col.min(6);
        let title = format!(
            "Hoja de cálculo · {} · {} · {} lectura(s) + fila nueva",
            meter.name, reg.name, readings.len()
        );
        frame.render_widget(panel(title, t, true), area);
        let inner = inner(area);
        if inner.height < 2 || inner.width < 40 {
            return;
        }
        let widths = {
            let avail = (inner.width as usize).saturating_sub(6);
            let name_w = (avail * 20 / 100).clamp(12, 28);
            let group_w = (avail * 12 / 100).clamp(8, 15);
            let serial_w = (avail * 12 / 100).clamp(8, 15);
            let reg_w = (avail * 12 / 100).clamp(8, 15);
            let date_w = 10usize;
            let value_w = 9usize;
            let note_w = avail.saturating_sub(name_w + group_w + serial_w + reg_w + date_w + value_w).max(6);
            [name_w, group_w, serial_w, reg_w, date_w, value_w, note_w]
        };
        let headers = ["Medidor", "Grupo", "Serie", "Registro", "Fecha", "Valor", "Nota"];
        let mut x = inner.x;
        for (c, h) in headers.iter().enumerate() {
            let style = if self.sheet_col == c { bold(t, t.accent) } else { bold(t, t.highlight) };
            put(frame.buffer_mut(), inner, x, inner.y, &pad(h, widths[c]), style);
            x += widths[c] as u16;
            if c < 6 {
                put(frame.buffer_mut(), inner, x, inner.y, "│", fg(t, t.border));
                x += 1;
            }
        }
        let visible = inner.height.saturating_sub(1) as usize;
        let offset = if self.sheet_row >= visible { self.sheet_row + 1 - visible } else { 0 };
        let mut cursor: Option<(u16, u16)> = None;
        for (vis_i, row_i) in (offset..total_rows).take(visible).enumerate() {
            let y = inner.y + 1 + vis_i as u16;
            let blank = row_i >= readings.len();
            let cells: [String; 7] = if blank {
                [
                    meter.name.clone(),
                    meter.location.clone().unwrap_or_default(),
                    meter.serial.clone().unwrap_or_default(),
                    reg.name.clone(),
                    self.sheet_new_date.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default(),
                    self.sheet_new_value.map(|v| fmt_num(v, 3)).unwrap_or_default(),
                    self.sheet_new_note.clone(),
                ]
            } else {
                let r = &readings[row_i];
                [
                    meter.name.clone(),
                    meter.location.clone().unwrap_or_default(),
                    meter.serial.clone().unwrap_or_default(),
                    reg.name.clone(),
                    r.reading_date.format("%Y-%m-%d").to_string(),
                    fmt_num(r.value, 3),
                    r.note.clone().unwrap_or_default(),
                ]
            };
            let mut x = inner.x;
            for c in 0..7 {
                let selected = self.sheet_row == row_i && self.sheet_col == c;
                let editing = selected && self.sheet_edit.is_some();
                let width = widths[c];
                if selected && !editing {
                    frame.buffer_mut().set_string(x, y, " ".repeat(width), Style::default().bg(t.sel_bg));
                }
                if editing {
                    let edit = self.sheet_edit.as_ref().unwrap();
                    let chars: Vec<char> = edit.buffer.chars().collect();
                    let cur = edit.cursor.min(chars.len());
                    let start = if cur >= width { cur + 1 - width } else { 0 };
                    let shown: String = chars[start.min(chars.len())..].iter().take(width).collect();
                    put(frame.buffer_mut(), inner, x, y, &pad(&shown, width), sel_style(t));
                    let cx = x + ((cur - start) as u16).min(width.saturating_sub(1) as u16);
                    cursor = Some((cx, y));
                } else if blank && c >= 4 && cells[c].is_empty() {
                    let ph = match c { 4 => "(AAAA-MM-DD)", 5 => "valor", 6 => "nota", _ => "" };
                    put(frame.buffer_mut(), inner, x, y, &pad(if selected { ph } else { "" }, width), if selected { sel_style(t) } else { fg(t, t.muted) });
                } else if cells[c].is_empty() && matches!(c, 1 | 2) {
                    let ph = if c == 1 { "Sin grupo" } else { "—" };
                    put(frame.buffer_mut(), inner, x, y, &pad(ph, width), if selected { sel_style(t) } else { fg(t, t.muted) });
                } else {
                    let style = if selected {
                        sel_style(t)
                    } else if blank {
                        fg(t, t.muted)
                    } else {
                        fg(t, t.fg)
                    };
                    put(frame.buffer_mut(), inner, x, y, &pad(&cells[c], width), style);
                }
                x += width as u16;
                if c < 6 {
                    put(
                        frame.buffer_mut(),
                        inner,
                        x,
                        y,
                        "│",
                        if selected { Style::default().fg(t.sel_fg).bg(t.sel_bg) } else { fg(t, t.border) },
                    );
                    x += 1;
                }
            }
        }
        if let Some((cx, cy)) = cursor {
            frame.set_cursor_position((cx, cy));
        }
    }

    // ================================================================ METERS

    fn draw_meters(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let left_w = if area.width >= 120 { 40 } else { 34 };
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(left_w), Constraint::Min(36)]).split(area);
        self.draw_meter_list_panel(frame, cols[0], &t, self.meters_focus_meters);
        let Some(meter) = self.selected_meter() else { return };
        let regs = self.db.list_registers(meter.id).unwrap_or_default();
        self.registers_sel = self.registers_sel.min(regs.len().saturating_sub(1));
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(8), Constraint::Min(5)]).split(cols[1]);
        frame.render_widget(panel("Detalle del medidor", &t, false), rows[0]);
        let di = inner(rows[0]);
        let lines = vec![
            format!("Nombre: {}", meter.name),
            format!("Tipo: {} · {} · decimales {}", meter.kind.label(), meter_type_label(&meter.meter_type), meter.reading_decimals),
            format!("Grupo: {} · Serie: {}", meter.location.as_deref().unwrap_or("Sin grupo"), meter.serial.as_deref().unwrap_or("—")),
            format!("Unidad: {} · Registros: {}", meter.kind.default_unit(), regs.len()),
            format!("Notas: {}", meter.notes.as_deref().unwrap_or("—")),
        ];
        for (i, line) in lines.iter().enumerate() {
            if i as u16 >= di.height {
                break;
            }
            put(frame.buffer_mut(), di, di.x, di.y + i as u16, &clip(line, di.width as usize), if i == 0 { bold(&t, t.accent) } else { fg(&t, t.fg) });
        }
        frame.render_widget(panel("Registros (→ para editar esta lista)", &t, !self.meters_focus_meters), rows[1]);
        let ri = inner(rows[1]);
        if regs.is_empty() {
            put(frame.buffer_mut(), ri, ri.x, ri.y, "Sin registros. Pulsa n para añadir uno.", fg(&t, t.muted));
        } else {
            for (i, r) in regs.iter().enumerate() {
                if i as u16 >= ri.height {
                    break;
                }
                let y = ri.y + i as u16;
                let selected = i == self.registers_sel;
                if selected && !self.meters_focus_meters {
                    frame.buffer_mut().set_string(ri.x, y, " ".repeat(ri.width as usize), Style::default().bg(t.sel_bg));
                }
                let style = if selected && !self.meters_focus_meters { sel_style(&t) } else { fg(&t, t.fg) };
                let text = format!(
                    "{} · rol {} · {}",
                    r.name,
                    role_label(r.role),
                    if r.enabled { "habilitado" } else { "deshabilitado" }
                );
                put(frame.buffer_mut(), ri, ri.x, y, &clip(&text, ri.width as usize), style);
            }
            if (regs.len() as u16) < ri.height {
                put(
                    frame.buffer_mut(),
                    ri,
                    ri.x,
                    ri.y + regs.len() as u16,
                    "n añadir registro · e editar · d borrar (con → activo)",
                    fg(&t, t.muted),
                );
            }
        }
    }

    // ================================================================ COSTS

    fn draw_costs(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let left_w = if area.width >= 120 { 36 } else { 30 };
        let cols = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(left_w), Constraint::Min(40)]).split(area);
        self.draw_meter_list_panel(frame, cols[0], &t, true);
        let area = cols[1];
        let Some(meter) = self.selected_meter() else { return };
        let tariff = self.db.get_tariff(meter.id).ok().flatten();
        let periods = self.db.list_billing_periods(meter.id).unwrap_or_default();
        let today = self.today;
        let cycle = cycle_for_meter(&self.db, meter.id, today).ok().flatten();
        put(
            frame.buffer_mut(),
            area,
            area.x,
            area.y,
            &clip(
                &format!(
                    "Medidor: {}  [ ]   ·   Tarifa: {}",
                    meter.name,
                    tariff.as_ref().map(|x| x.name.as_str()).unwrap_or("sin tarifa")
                ),
                area.width as usize,
            ),
            fg(&t, t.fg),
        );
        let body = Rect { x: area.x, y: area.y + 1, width: area.width, height: area.height.saturating_sub(1) };
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(10), Constraint::Length(10)]).split(body);
        let top = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(52), Constraint::Percentage(48)]).split(rows[0]);
        // Tariff panel.
        frame.render_widget(panel("Tarifa", &t, true), top[0]);
        let ti = inner(top[0]);
        let mut lines: Vec<Line> = Vec::new();
        match &tariff {
            Some(tr) => {
                let cur = tr.currency.as_str();
                lines.push(Line::from(vec![
                    Span::styled("Esquema: ", fg(&t, t.muted)),
                    Span::styled(if tr.kind == TariffKind::Block { "Bloques escalonados" } else { "Precio plano" }, bold(&t, t.highlight)),
                    Span::styled(format!("  ·  Moneda {cur}  ·  IVA {}%", fmt_num(tr.tax_pct, 2)), fg(&t, t.fg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("Cargo fijo: ", fg(&t, t.muted)),
                    Span::styled(format!("{} por ciclo", fmt_money(tr.fixed_charge)), fg(&t, t.fg)),
                    Span::styled("  ·  Crédito exportación: ", fg(&t, t.muted)),
                    Span::styled(tr.feed_in_price.map(|v| format!("{} /kWh", fmt_money(v))).unwrap_or_else(|| "—".into()), fg(&t, t.fg)),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("Ciclo fijo: ", fg(&t, t.muted)),
                    Span::styled(format!("{} días desde {}", tr.cycle_days, tr.cycle_anchor.format("%Y-%m-%d")), fg(&t, t.fg)),
                    Span::styled(format!("  ·  Periodos explícitos: {}", periods.len()), fg(&t, t.muted)),
                ]));
                if tr.kind == TariffKind::Flat {
                    lines.push(Line::from(vec![
                        Span::styled("Precio plano: ", fg(&t, t.muted)),
                        Span::styled(
                            tr.flat_price.map(|v| format!("{} /{}", fmt_money(v), meter.kind.default_unit())).unwrap_or_else(|| "sin configurar".into()),
                            bold(&t, if tr.flat_price.unwrap_or(0.0) > 0.0 { t.ok } else { t.warn }),
                        ),
                    ]));
                } else {
                    lines.push(Line::from(Span::styled("Bloques (límite acumulado del ciclo → precio por kWh):", fg(&t, t.muted))));
                    let mut prev = 0.0;
                    for b in &tr.blocks {
                        let label = match b.up_to {
                            Some(u) => {
                                let width = (u - prev).max(0.0);
                                let s = format!("  {:>8} – {:>8} kWh  →  ${}  ({} kWh)", fmt_num(prev, 0), fmt_num(u, 0), fmt_num(b.price, 4), fmt_num(width, 0));
                                prev = u;
                                s
                            }
                            None => format!("  {:>8} –    resto kWh  →  ${}", fmt_num(prev, 0), fmt_num(b.price, 4)),
                        };
                        lines.push(Line::from(Span::styled(label, fg(&t, t.fg))));
                    }
                }
            }
            None => lines.push(Line::from(Span::styled("Sin tarifa. Pulsa t para crear una.", bold(&t, t.warn)))),
        }
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: false }), ti);

        // Current cycle cost panel.
        frame.render_widget(panel("Costo del ciclo actual", &t, false), top[1]);
        let bi = inner(top[1]);
        let mut lines: Vec<Line> = Vec::new();
        let cycle_usage_known = match cycle {
            Some(c) => {
                let end = today.min(c.last_day());
                let cost = meter_cost_for_range(&self.db, meter.id, c.start, end).unwrap_or_default();
                let usage = meter_usage_for_range(&self.db, meter.id, c.start, end).unwrap_or(0.0);
                let has_data = has_consumption(&self.db, meter.id, c.start, end);
                lines.push(Line::from(Span::styled(format!("Periodo: {} → {} (hoy {})", fmt_dm(c.start), fmt_date_es(c.last_day()), fmt_date_es(today)), fg(&t, t.muted))));
                if !has_data {
                    lines.push(Line::from(Span::styled("Sin consumo calculable en este ciclo todavía (faltan lecturas).", fg(&t, t.muted))));
                }
                let row = |label: &str, value: String, color: Color| -> Line {
                    Line::from(vec![Span::styled(format!("{:<26}", label), fg(&t, t.muted)), Span::styled(value, fg(&t, color))])
                };
                lines.push(row("Consumo", fmt_qty_unit(cost.usage, meter.kind), t.fg));
                lines.push(row("Energía", fmt_money(cost.energy), t.fg));
                lines.push(row(&format!("IVA ({}%)", fmt_num(tariff.as_ref().map(|x| x.tax_pct).unwrap_or(0.0), 0)), fmt_money(cost.tax), t.fg));
                lines.push(row("Cargo fijo del ciclo (DAP)", fmt_money(cost.fixed), t.fg));
                lines.push(row("Crédito exportación", format!("-{}", fmt_money(cost.credit)), t.ok));
                lines.push(Line::from(vec![
                    Span::styled(format!("{:<26}", "TOTAL DEL CICLO"), bold(&t, t.fg)),
                    Span::styled(fmt_money(cost.total), bold(&t, t.accent)),
                ]));
                if let Some(tr) = &tariff {
                    if tr.kind == TariffKind::Flat && tr.flat_price.unwrap_or(0.0) <= 0.0 {
                        lines.push(Line::from(Span::styled("⚠ Precio plano en $0: pulsa t y escribe el precio por m³.", fg(&t, t.warn))));
                    }
                }
                lines.push(Line::from(Span::styled("El cargo fijo se suma una vez por ciclo que inicia dentro del rango.", fg(&t, t.muted))));
                let _ = usage;
                has_data
            }
            None => {
                lines.push(Line::from(Span::styled("Sin tarifa configurada.", fg(&t, t.warn))));
                false
            }
        };
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: false }), bi);

        // Bottom: billing periods + daily cost chart.
        let bottom = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Percentage(46), Constraint::Percentage(54)]).split(rows[1]);
        frame.render_widget(panel("Periodos facturados (p añade/actualiza)", &t, false), bottom[0]);
        let pi = inner(bottom[0]);
        let mut plines: Vec<Line> = Vec::new();
        if periods.is_empty() {
            plines.push(Line::from(Span::styled("Sin periodos explícitos: se usa el ciclo fijo de la tarifa.", fg(&t, t.muted))));
        } else {
            for p in periods.iter().rev().take(pi.height as usize) {
                let mut spans = vec![
                    Span::styled(format!("{} → {}", fmt_date_es(p.start_date), fmt_date_es(p.end_date)), bold(&t, t.highlight)),
                ];
                if let Some(n) = &p.note {
                    spans.push(Span::styled(format!("  {n}"), fg(&t, t.muted)));
                }
                plines.push(Line::from(spans));
            }
        }
        plines.push(Line::from(Span::styled("El fin es exclusivo (inicio incluido, fin no incluido), como en un recibo.", fg(&t, t.muted))));
        frame.render_widget(Paragraph::new(tr_text(Text::from(plines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), pi);

        let chart_area = bottom[1];
        frame.render_widget(panel("Costo diario del ciclo (energía + IVA − crédito)", &t, false), chart_area);
        let ci = inner(chart_area);
        if let Some(c) = cycle {
            let end = today.min(c.last_day());
            let cost = meter_cost_for_range(&self.db, meter.id, c.start, end).unwrap_or_default();
            let n = (end - c.start).num_days() + 1;
            if n > 0 && !cost.by_day.is_empty() {
                let vals: Vec<Option<f64>> = (0..n).map(|i| cost.by_day.get(&(c.start + Duration::days(i))).copied()).collect();
                let max_v = vals.iter().filter_map(|v| *v).fold(0.0f64, f64::max).max(0.01);
                let labels: Vec<String> = (0..n).map(|i| fmt_dm(c.start + Duration::days(i))).collect();
                draw_chart(frame, ci, self, &[vals], &labels, ChartMode::Bars, nice_max(max_v * 1.05), kind_bar_color(meter.kind));
            } else {
                frame.render_widget(Paragraph::new(tr_text("Sin costos diarios aún en este ciclo.")).style(fg(&t, t.muted)), ci);
            }
        } else {
            frame.render_widget(Paragraph::new(tr_text("Configura una tarifa para ver costos.")).style(fg(&t, t.muted)), ci);
        }
        let _ = cycle_usage_known;
    }

    // ================================================================ TARGETS

    fn draw_targets(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let statuses = evaluate_targets(&self.db, self.today).unwrap_or_default();
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Min(8), Constraint::Length(5)]).split(area);
        frame.render_widget(panel(format!("Metas y presupuestos · {}", statuses.len()), &t, true), rows[0]);
        let ti = inner(rows[0]);
        if statuses.is_empty() {
            frame.render_widget(
                Paragraph::new(tr_text("Sin metas todavía.\nPulsa a para crear una: consumo o costo, diario/semanal/mensual/ciclo.\nSe avisa al 90% (atención) y al 100% (excedida) con notificación de escritorio."))
                    .style(fg(&t, t.muted))
                    .wrap(Wrap { trim: true }),
                ti,
            );
        } else {
            self.target_sel = self.target_sel.min(statuses.len() - 1);
            let per_item = 2u16;
            let visible = (ti.height / per_item).max(1) as usize;
            let offset = if self.target_sel >= visible { self.target_sel + 1 - visible } else { 0 };
            let mut y = ti.y;
            for (i, s) in statuses.iter().enumerate().skip(offset).take(visible) {
                let selected = i == self.target_sel;
                let state_color = match s.state {
                    TargetState::Ok => t.ok,
                    TargetState::Warning => t.warn,
                    TargetState::Exceeded => t.err,
                };
                let state_txt = match s.state {
                    TargetState::Ok => "en orden",
                    TargetState::Warning => "ATENCIÓN ≥90%",
                    TargetState::Exceeded => "EXCEDIDA",
                };
                let base_bg = if selected { t.sel_bg } else { t.bg };
                if selected {
                    frame.buffer_mut().set_string(ti.x, y, " ".repeat(ti.width as usize), Style::default().bg(t.sel_bg));
                    if y + 1 < ti.y + ti.height {
                        frame.buffer_mut().set_string(ti.x, y + 1, " ".repeat(ti.width as usize), Style::default().bg(t.sel_bg));
                    }
                }
                let name_style = if selected { sel_style(&t) } else { bold(&t, t.fg) };
                let line1 = Line::from(vec![
                    Span::styled(format!("{}  ", s.register_name), name_style),
                    Span::styled(format!("{} · {}  ", s.target.period.label(), s.target.metric.label()), Style::default().fg(t.muted).bg(base_bg)),
                    Span::styled(format!("{} / {} {}  ", fmt_qty(s.current, 2), fmt_qty(s.target.amount, 2), s.metric_unit()), Style::default().fg(t.fg).bg(base_bg)),
                    Span::styled(format!("{}%  ", fmt_num(s.pct, 0)), Style::default().fg(state_color).bg(base_bg).add_modifier(Modifier::BOLD)),
                    Span::styled(format!("[{}]", state_txt), Style::default().fg(state_color).bg(base_bg)),
                ]);
                let bar_w = 30usize.min((ti.width as usize).saturating_sub(30)).max(10);
                let filled = ((s.pct / 100.0).clamp(0.0, 1.0) * bar_w as f64).round() as usize;
                let mut spans: Vec<Span> = Vec::new();
                spans.push(Span::styled("█".repeat(filled), Style::default().fg(state_color).bg(base_bg)));
                spans.push(Span::styled("░".repeat(bar_w.saturating_sub(filled)), Style::default().fg(t.muted).bg(base_bg)));
                spans.push(Span::styled(format!("  {} → {}", fmt_dm(s.period_start), fmt_date_es(s.period_end)), Style::default().fg(t.muted).bg(base_bg)));
                let line2 = Line::from(spans);
                frame.render_widget(Paragraph::new(tr_text(line1)).style(Style::default().bg(base_bg)), Rect { x: ti.x, y, width: ti.width, height: 1 });
                if y + 1 < ti.y + ti.height {
                    frame.render_widget(Paragraph::new(tr_text(line2)).style(Style::default().bg(base_bg)), Rect { x: ti.x, y: y + 1, width: ti.width, height: 1 });
                }
                y += per_item;
            }
        }
        // Detail / help.
        frame.render_widget(panel("Detalle", &t, false), rows[1]);
        let di = inner(rows[1]);
        if let Some(s) = statuses.get(self.target_sel.min(statuses.len().saturating_sub(1))) {
            let color = match s.state {
                TargetState::Ok => t.ok,
                TargetState::Warning => t.warn,
                TargetState::Exceeded => t.err,
            };
            let lines = vec![
                Line::from(Span::styled(format!("{} · {} de {} {} usados en el periodo actual", fmt_num(s.pct, 1), fmt_qty(s.current, 2), fmt_num(s.target.amount, 2), s.metric_unit()), bold(&t, color))),
                Line::from(Span::styled(format!("Periodo: {} → {} · meta {} · registro {}", fmt_date_es(s.period_start), fmt_date_es(s.period_end), s.target.period.label(), s.register_name), fg(&t, t.muted))),
                Line::from(Span::styled("Las metas de costo usan la tarifa del medidor y el cargo fijo del ciclo; las de consumo suman solo ese registro.", fg(&t, t.muted))),
            ];
            frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), di);
        } else {
            frame.render_widget(Paragraph::new(tr_text("Crea metas para vigilar tu consumo o tu gasto.")).style(fg(&t, t.muted)), di);
        }
    }

    // ================================================================ PHOTOS

    fn draw_photos(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(8), Constraint::Length(6), Constraint::Min(4)]).split(area);
        frame.render_widget(panel("Fotos · lote con serie + lectura verificadas", &t, true), rows[0]);
        let hi = inner(rows[0]);
        let help = vec![
            Line::from(vec![
                Span::styled("Arrastra una o varias fotos (o una carpeta) al terminal, o pega sus rutas, y pulsa ", fg(&t, t.fg)),
                Span::styled("Enter", bold(&t, t.highlight)),
                Span::styled(".", fg(&t, t.fg)),
            ]),
            Line::from(Span::styled("1) La app lee la serie de cada foto y propone el medidor; tú confirmas o corriges la asignación. 2) Después verificas cada lectura como siempre.", fg(&t, t.fg))),
            Line::from(Span::styled("Alt+Enter añade otra línea de ruta · Ctrl+U limpia · Ctrl+O abre la foto en el visor. La fecha sale del nombre (AAAAMMDD_hora) o se edita.", fg(&t, t.muted))),
            Line::from(Span::styled("Medidores analógicos y series no reconocidas: eliges el medidor y capturas el valor manualmente. Nada se guarda sin tu confirmación.", fg(&t, t.muted))),
            Line::from(Span::styled("Las fotos originales se guardan como auditoría 90 días en data/photos y en el respaldo. HEIC/HEIF requiere ImageMagick; OCR requiere tesseract.", fg(&t, t.muted))),
        ];
        frame.render_widget(Paragraph::new(tr_text(Text::from(help))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), hi);

        let paths_count = self.photo_input.lines().filter(|l| !l.trim().is_empty()).count();
        let focus_tag = if self.photo_input_focus { " · campo enfocado" } else { " · Enter para enfocar" };
        let input_title = if paths_count > 0 {
            format!("Rutas del lote (archivos o carpeta) · {} línea(s){}", paths_count, focus_tag)
        } else {
            format!("Rutas del lote (archivos o carpeta){}", focus_tag)
        };
        frame.render_widget(panel(input_title, &t, true), rows[1]);
        let ii = inner(rows[1]);
        if self.photo_input.is_empty() {
            let hint = if self.photo_input_focus {
                "▸ (arrastra aquí una o varias fotos, o una carpeta)"
            } else {
                "▸ Pulsa Enter para enfocar el campo; 1-9/Tab cambian de sección"
            };
            put(frame.buffer_mut(), ii, ii.x, ii.y, hint, fg(&t, t.muted));
            if self.photo_input_focus {
                frame.set_cursor_position((ii.x + 2, ii.y));
            }
        } else {
            let mut lines: Vec<&str> = self.photo_input.split('\n').collect();
            if self.photo_input.ends_with('\n') {
                lines.push("");
            }
            let h = ii.height as usize;
            let start = lines.len().saturating_sub(h);
            let shown = &lines[start..];
            for (i, line) in shown.iter().enumerate() {
                let y = ii.y + i as u16;
                let is_last = start + i == lines.len() - 1;
                let active = is_last && self.photo_input_focus;
                let prefix = if active { "▸ " } else { "  " };
                let body = clip(line, (ii.width as usize).saturating_sub(2));
                let style = if active { Style::default().fg(t.sel_fg).bg(t.sel_bg).add_modifier(Modifier::BOLD) } else { fg(&t, t.fg) };
                if active {
                    frame.buffer_mut().set_string(ii.x, y, " ".repeat(ii.width as usize), Style::default().bg(t.sel_bg));
                }
                put(frame.buffer_mut(), ii, ii.x, y, &format!("{prefix}{body}"), style);
                if active {
                    let w = (2 + clip(line, (ii.width as usize).saturating_sub(2)).width()) as u16;
                    frame.set_cursor_position(((ii.x + w).min(ii.x + ii.width.saturating_sub(1)), y));
                }
            }
        }

        let recent = self.db.list_photos().unwrap_or_default();
        frame.render_widget(panel(format!("Fotos recientes · {} en archivo", recent.len()), &t, false), rows[2]);
        let ri = inner(rows[2]);
        if recent.is_empty() {
            frame.render_widget(Paragraph::new(tr_text("Aún no hay fotos guardadas. Las fotos confirmadas se guardan aquí como auditoría durante 90 días.")).style(fg(&t, t.muted)).wrap(Wrap { trim: true }), ri);
        } else {
            let mut lines: Vec<Line> = Vec::new();
            for p in recent.iter().take(ri.height as usize) {
                let meter = p.meter_id.and_then(|id| self.db.get_meter(id).ok().flatten()).map(|m| m.name).unwrap_or_else(|| "sin medidor".into());
                let purge = p.purge_after.chars().take(10).collect::<String>();
                let ocr = p.ocr_candidate.map(|v| format!(" · OCR {}", fmt_num(v, 0))).unwrap_or_default();
                lines.push(Line::from(vec![
                    Span::styled("● ", Style::default().fg(t.highlight).bg(t.bg)),
                    Span::styled(clip(&p.original_name, 30), fg(&t, t.fg)),
                    Span::styled(format!("  {}  ·  {}  ·  se purga {}{}", meter, fmt_num(p.byte_size as f64 / 1024.0, 0), purge, ocr), fg(&t, t.muted)),
                ]));
            }
            frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)), ri);
        }
    }

    // ================================================================ IMPORT

    fn draw_import(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(9), Constraint::Length(3), Constraint::Min(4)]).split(area);
        frame.render_widget(panel("Importar lecturas · CSV / Excel", &t, true), rows[0]);
        let hi = inner(rows[0]);
        let help = vec![
            Line::from(vec![
                Span::styled("Pega o arrastra la ruta de un archivo ", fg(&t, t.fg)),
                Span::styled(".csv, .tsv, .xlsx, .xls u .ods", bold(&t, t.highlight)),
                Span::styled(" y pulsa Enter para previsualizar antes de importar.", fg(&t, t.fg)),
            ]),
            Line::from(Span::styled("Formato ancho:  Fecha | Casa | Solar | Agua ...   (una columna por medidor o registro)", fg(&t, t.muted))),
            Line::from(Span::styled("Formato largo:  fecha | medidor | registro | valor | nota   (también exportación CSV de letocons)", fg(&t, t.muted))),
            Line::from(Span::styled("Fechas: 2026-03-15, 15/03/2026, 15-03-2026. Columnas nuevas crean medidores (agua si el nombre contiene agua/water/m³).", fg(&t, t.muted))),
            Line::from(Span::styled("Las lecturas existentes del mismo registro y fecha se actualizan. Se crea un respaldo automático después de importar.", fg(&t, t.muted))),
            Line::from(Span::styled("Paquetes de Android (.letocons.zip): Ajustes (9) → i. Exportar CSV/paquete: Ajustes → e / z.", fg(&t, t.muted))),
        ];
        frame.render_widget(Paragraph::new(tr_text(Text::from(help))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), hi);
        let import_title = if self.import_input_focus { "Archivo a importar · campo enfocado" } else { "Archivo a importar · Enter para enfocar" };
        frame.render_widget(panel(import_title, &t, true), rows[1]);
        let ii = inner(rows[1]);
        let shown = if self.import_input.is_empty() {
            let placeholder = if self.import_input_focus {
                "(arrastra el archivo o escribe la ruta)"
            } else {
                "(pulsa Enter para enfocar el campo; 1-9/Tab cambian de sección)"
            };
            Span::styled(placeholder, fg(&t, t.muted))
        } else if self.import_input_focus {
            Span::styled(clip(&self.import_input, ii.width as usize), Style::default().fg(t.sel_fg).bg(t.sel_bg).add_modifier(Modifier::BOLD))
        } else {
            Span::styled(clip(&self.import_input, ii.width as usize), fg(&t, t.fg))
        };
        let line = Line::from(vec![Span::styled("▸ ", bold(&t, t.accent)), shown]);
        frame.render_widget(Paragraph::new(tr_text(line)).style(Style::default().bg(t.bg)), ii);
        if self.import_input_focus {
            if self.import_input.is_empty() {
                frame.set_cursor_position((ii.x + 2, ii.y));
            } else {
                let w = clip(&self.import_input, ii.width as usize).width() as u16;
                frame.set_cursor_position(((ii.x + 2 + w).min(ii.x + ii.width.saturating_sub(1)), ii.y));
            }
        }
        frame.render_widget(panel("Estado", &t, false), rows[2]);
        let si = inner(rows[2]);
        let lines = vec![
            format!("Base de datos: {} medidores · {} lecturas", self.meters().len(), self.db.list_all_readings().unwrap_or_default().len()),
            "Después de previsualizar verás cuántas lecturas se importarán y qué medidores/registros se crearían.".into(),
        ];
        let l: Vec<Line> = lines.into_iter().map(|s| Line::from(Span::styled(s, fg(&t, t.muted)))).collect();
        frame.render_widget(Paragraph::new(tr_text(Text::from(l))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), si);
    }

    // ================================================================ SETTINGS

    fn draw_settings(&mut self, frame: &mut Frame, area: Rect) {
        let t = self.theme().clone();
        frame.render_widget(panel("Ajustes", &t, true), area);
        let i = inner(area);
        let backup = self.backup_dir();
        let m_count = self.meters().len();
        let r_count = self.db.list_all_readings().unwrap_or_default().len();
        let p_count = self.db.list_photos().unwrap_or_default().len();
        let rows = Layout::default().direction(Direction::Vertical).constraints([Constraint::Length(17), Constraint::Min(9)]).split(i);
        let kv = |k: &str, v: String| -> Line<'static> {
            Line::from(vec![Span::styled(format!("  {:<26}", k), fg(&t, t.muted)), Span::styled(v, fg(&t, t.fg))])
        };
        let info = vec![
            Line::from(Span::styled("Rutas y datos", bold(&t, t.accent))),
            kv("Datos", self.paths.data_dir.display().to_string()),
            kv("Base de datos", self.paths.db_path.display().to_string()),
            kv("Fotos (auditoría 90 días)", format!("{}  ·  {} foto(s)", self.paths.photos_dir.display(), p_count)),
            kv("Configuración", self.paths.config_path.display().to_string()),
            kv("Contenido", format!("{} medidores · {} lecturas", m_count, r_count)),
            Line::from(Span::styled("Respaldo y notificaciones", bold(&t, t.accent))),
            Line::from(vec![
                Span::styled(format!("  {:<26}", "Carpeta de respaldo (b)"), fg(&t, t.muted)),
                Span::styled(backup.display().to_string(), fg(&t, t.fg)),
                Span::styled(format!("  (cambia con b)"), fg(&t, t.muted)),
            ]),
            kv("Snapshots", format!("{} guardados · se conservan {} (k)  [c respaldar ahora]", self.fmt_backup_count(), if self.config.backup_keep == 0 { "todos".into() } else { self.config.backup_keep.to_string() })),
            kv("Respaldo diario", format!("{}  (d cambia) · último: {}", if self.config.daily_backup { "activado" } else { "desactivado" }, self.db.get_meta("last_daily_backup").ok().flatten().unwrap_or_else(|| "—".into()))),
            kv("Avisos de escritorio", format!("{}  (t cambia)  ·  faltantes, metas y saltos anómalos", if self.config.notifications { "activados" } else { "desactivados" })),
            kv("Idioma", format!("{}  (l cambia: Español / English)", crate::i18n::language_display())),
            kv("Retención de fotos", format!("90 días · purgar ahora con p  ({} en archivo)", p_count)),
            kv("Sync LAN Android", format!("{}  (y cambia · puerto {} en config.toml)", if self.sync_server.is_some() { "activado" } else { "desactivado" }, self.config.sync_port)),
            kv("  Servidor", self.sync_server.as_ref().map(|s| s.url().to_string()).unwrap_or_else(|| letocons_core::sync::sync_url(self.config.sync_port))),
            kv("  Token", self.config.sync_token.clone()),
            kv("  Emparejar Android", self.sync_server.as_ref().map(|s| s.pairing_uri()).unwrap_or_else(|| letocons_core::sync::pairing_uri(&letocons_core::sync::sync_url(self.config.sync_port), &self.config.sync_token))),
        ];
        frame.render_widget(Paragraph::new(tr_text(Text::from(info))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), rows[0]);
        let actions = vec![
            Line::from(Span::styled("Acciones e intercambio", bold(&t, t.accent))),
            Line::from(Span::styled("  c  Crear un respaldo ahora (snapshot SQLite + fotos nuevas)", fg(&t, t.fg))),
            Line::from(Span::styled("  d  Respaldo diario automático: al abrir la app (una vez al día) guarda snapshot SQLite + todas las fotos en la carpeta de respaldo", fg(&t, t.fg))),
            Line::from(Span::styled("  e  Exportar todas las lecturas a CSV", fg(&t, t.fg))),
            Line::from(Span::styled("  z  Exportar paquete .letocons.zip para Android (medidores, lecturas, tarifas, metas, fotos)", fg(&t, t.fg))),
            Line::from(Span::styled("  i  Importar paquete .letocons.zip desde Android (previsualiza antes de aplicar)", fg(&t, t.fg))),
            Line::from(Span::styled("  r  Backup completo (SQLite + paquete + fotos) y, tras verificarlo, borrar TODOS los datos locales", fg(&t, t.fg))),
            Line::from(Span::styled("  y  Activar/desactivar Sync LAN (la app Android se sincroniza por la red local sin LocalSend)", fg(&t, t.fg))),
            Line::from(Span::styled("  p  Purgar fotos con más de 90 días (las lecturas se conservan)", fg(&t, t.fg))),
            Line::from(Span::styled("", fg(&t, t.muted))),
            Line::from(Span::styled("Cada cambio confirmado crea un snapshot en la carpeta de respaldo; las fotos nuevas se copian una vez y se purgan también a los 90 días.", fg(&t, t.muted))),
            Line::from(Span::styled("El servicio systemd `letocons-remind.timer` ejecuta `letocons remind` a diario y avisa si faltan 2+ días de lectura.", fg(&t, t.muted))),
        ];
        frame.render_widget(Paragraph::new(tr_text(Text::from(actions))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), rows[1]);
    }

    // ================================================================ OVERLAYS

    fn draw_overlay(&self, frame: &mut Frame, area: Rect, overlay: &Overlay) {
        let t = self.theme().clone();
        match overlay {
            Overlay::Form(form) => self.draw_form_overlay(frame, area, form, &t),
            Overlay::Confirm { title, message, .. } => {
                let pop = centered(area, 62, 30, 54, 10);
                frame.render_widget(Clear, pop);
                frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
                frame.render_widget(panel(title.clone(), &t, true), pop);
                let pi = inner(pop);
                let text = vec![
                    Line::from(Span::styled(message.clone(), fg(&t, t.fg))),
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("y / Enter", bold(&t, t.ok)),
                        Span::styled(" confirmar   ·   ", fg(&t, t.muted)),
                        Span::styled("Esc / n", bold(&t, t.warn)),
                        Span::styled(" cancelar", fg(&t, t.muted)),
                    ]),
                ];
                frame.render_widget(Paragraph::new(tr_text(Text::from(text))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: true }), pi);
            }
            Overlay::ImportConfirm { path, report } => self.draw_import_confirm(frame, area, path, report, None, &t),
            Overlay::BundleConfirm { path, report } => self.draw_import_confirm(frame, area, path, &ImportReport::default(), Some(report), &t),
            Overlay::Help => self.draw_help(frame, area, &t),
            Overlay::Message { title, body } => {
                let pop = centered(area, 70, 40, 50, 10);
                frame.render_widget(Clear, pop);
                frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
                frame.render_widget(panel(title.clone(), &t, true), pop);
                let pi = inner(pop);
                frame.render_widget(Paragraph::new(tr_text(body.clone())).style(fg(&t, t.fg)).wrap(Wrap { trim: true }), pi);
            }
            Overlay::Photo(pc) => self.draw_photo_confirm(frame, area, pc, &t),
            Overlay::Assign(ac) => self.draw_assign_overlay(frame, area, ac, &t),
            Overlay::Groups => self.draw_groups_overlay(frame, area, &t),
        }
    }

    fn draw_groups_overlay(&self, frame: &mut Frame, area: Rect, t: &Theme) {
        let pop = centered(area, 68, 64, 48, 12);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        let kind = self.group_manage_kind;
        let groups = self.db.list_groups(kind).unwrap_or_default();
        frame.render_widget(panel(format!("Grupos / ubicaciones · {} · {}", kind.label(), groups.len()), t, true), pop);
        let pi = inner(pop);
        if pi.height < 4 || pi.width < 28 {
            return;
        }
        // Kind tabs: electricity and water groups are separate namespaces.
        let mut tx = pi.x;
        for (k, label) in [(MeterKind::Electricity, " Electricidad "), (MeterKind::Water, " Agua ")] {
            let selected = k == kind;
            let text = if selected { format!("[{label}]") } else { label.to_string() };
            put(
                frame.buffer_mut(),
                pi,
                tx,
                pi.y,
                &text,
                if selected { bold(t, t.accent) } else { fg(t, t.muted) },
            );
            tx += text.width() as u16 + 1;
        }
        let meters = self.meters();
        let list_y = pi.y + 1;
        let list_h = pi.height.saturating_sub(3) as usize;
        let sel = self.group_sel.min(groups.len().saturating_sub(1));
        let offset = if groups.is_empty() || sel < list_h { 0 } else { sel + 1 - list_h };
        if groups.is_empty() {
            put(frame.buffer_mut(), pi, pi.x, list_y, &clip("Sin grupos en esta sección. Pulsa a para crear el primero.", pi.width as usize), fg(t, t.muted));
        } else {
            for (row, (i, g)) in groups.iter().enumerate().skip(offset).take(list_h).enumerate() {
                let y = list_y + row as u16;
                let count = meters
                    .iter()
                    .filter(|m| m.kind == kind && m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(g)).unwrap_or(false))
                    .count();
                let selected = i == sel;
                if selected {
                    frame.buffer_mut().set_string(pi.x, y, " ".repeat(pi.width as usize), Style::default().bg(t.sel_bg));
                }
                let line = format!(" {:<28} {} medidor(es)", clip(g, 28), count);
                put(frame.buffer_mut(), pi, pi.x, y, &clip(&line, pi.width as usize), if selected { sel_style(t) } else { fg(t, t.fg) });
            }
        }
        let hint = "←→/Tab Electricidad ↔ Agua · ↑↓ elegir · a nuevo grupo · e/Enter renombrar · d borrar · Esc cerrar";
        put(
            frame.buffer_mut(),
            pi,
            pi.x,
            pi.y + pi.height.saturating_sub(1),
            &clip(hint, pi.width as usize),
            fg(t, t.muted),
        );
    }

    fn draw_assign_overlay(&self, frame: &mut Frame, area: Rect, ac: &AssignConfirm, t: &Theme) {
        let pop = centered(area, 94, 90, 76, 20);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        frame.render_widget(panel(format!("Asignar foto {}/{} · verifica la serie del medidor", ac.batch_index + 1, ac.total), t, true), pop);
        let pi = inner(pop);
        let content = if pi.width >= 96 {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(38), Constraint::Length(1), Constraint::Min(40)])
                .split(pi);
            draw_photo_preview_panel(frame, cols[0], &ac.preview, t);
            cols[2]
        } else {
            pi
        };
        let pi = content;
        let meters = self.meters();
        let meter_name = |id: i64| meters.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| "?".into());
        let mut y = pi.y;
        let w = pi.width as usize;
        let fname = std::path::Path::new(&ac.path).file_name().and_then(|s| s.to_str()).unwrap_or(&ac.path);
        let rot_label = if ac.rotation == 0 { String::new() } else { format!(" · rotada {}° para OCR", ac.rotation) };
        put(frame.buffer_mut(), pi, pi.x, y, &format!("Foto: {}{}", clip(fname, w.saturating_sub(6)), rot_label), bold(t, t.accent));
        y += 1;

        let top = ac.result.best();
        if let Some(err) = &ac.serial_error {
            put(frame.buffer_mut(), pi, pi.x, y, &clip(&format!("⚠ OCR de serie no disponible: {err}"), w), bold(t, t.warn));
            y += 1;
            put(frame.buffer_mut(), pi, pi.x, y, &clip("Elige el medidor manualmente, pulsa n para crear uno nuevo con esta serie, o o para abrir la foto.", w), fg(t, t.muted));
            y += 1;
        } else if let Some(g) = top {
            let (head, color) = if let Some(id) = ac.result.confident_meter_id {
                (format!("✓ Serie detectada: {} → {} ({}).", g.matched_text, meter_name(id), g.kind.label_es()), t.ok)
            } else if ac.result.ambiguous {
                (format!("⚠ Serie detectada ambigua: {} coincide con varios medidores.", g.matched_text), t.warn)
            } else {
                (format!("⚠ Serie detectada sin coincidencia segura: {} ({}).", g.matched_text, g.kind.label_es()), t.warn)
            };
            put(frame.buffer_mut(), pi, pi.x, y, &clip(&head, w), bold(t, color));
            y += 1;
            let max_show = 4.min(ac.result.guesses.len());
            for g in ac.result.guesses.iter().take(max_show) {
                let tied = g.score == ac.result.guesses[0].score;
                let color = if g.score >= 96 && tied && ac.result.ambiguous {
                    t.warn
                } else if g.score >= 96 {
                    t.ok
                } else {
                    t.muted
                };
                let prefix = if tied && ac.result.ambiguous { "⚠" } else if g.score >= 96 { "✓" } else { "~" };
                let line = format!("  {prefix} {} → {} · {} ({})", g.matched_text, meter_name(g.meter_id), g.kind.label_es(), g.score);
                put(frame.buffer_mut(), pi, pi.x, y, &clip(&line, w), fg(t, color));
                y += 1;
            }
            if y < pi.y + pi.height.saturating_sub(8) {
                let toks: Vec<String> = ac.result.tokens.iter().take(8).cloned().collect();
                if !toks.is_empty() {
                    put(frame.buffer_mut(), pi, pi.x, y, &clip(&format!("Trozos OCR: {}", toks.join(" · ")), w), fg(t, t.muted));
                    y += 1;
                }
            }
        } else {
            put(frame.buffer_mut(), pi, pi.x, y, &clip("⚠ OCR no encontró ninguna serie conocida en la foto.", w), bold(t, t.warn));
            y += 1;
            if !ac.result.tokens.is_empty() {
                let toks: Vec<String> = ac.result.tokens.iter().take(8).cloned().collect();
                put(frame.buffer_mut(), pi, pi.x, y, &clip(&format!("Trozos OCR: {}", toks.join(" · ")), w), fg(t, t.muted));
                y += 1;
            }
            put(frame.buffer_mut(), pi, pi.x, y, &clip("Elige el medidor manualmente, o pulsa n para crear uno nuevo con esta serie (o abre la foto).", w), fg(t, t.muted));
            y += 1;
        }

        // Meter selector near the bottom so long candidate lists have room.
        let select_y = (pi.y + pi.height.saturating_sub(5)).max(y + 1).min(pi.y + pi.height.saturating_sub(3));
        // All scanned numbers: the user can choose which token is the serial.
        if !ac.numbers.is_empty() && select_y.saturating_sub(y) >= 2 {
            put(
                frame.buffer_mut(),
                pi,
                pi.x,
                y,
                &clip(&format!("Números detectados ({}) · Tab/Shift+Tab elige la serie:", ac.numbers.len()), w),
                bold(t, t.accent),
            );
            y += 1;
            let rows = select_y.saturating_sub(y) as usize;
            let total = ac.numbers.len();
            let sel = ac.number_sel.min(total.saturating_sub(1));
            let offset = if rows == 0 || sel < rows { 0 } else { sel + 1 - rows };
            let end = total.min(offset + rows);
            for (vis, i) in (offset..end).enumerate() {
                let yy = y + vis as u16;
                let n = &ac.numbers[i];
                let selected = i == sel;
                if selected {
                    frame.buffer_mut().set_string(pi.x, yy, " ".repeat(w), Style::default().bg(t.sel_bg));
                }
                let line = format!(
                    "{} {:<22} {:>3.0}%  x{:>2}% y{:>2}%",
                    if selected { "▸" } else { " " },
                    clip(&n.text, 22),
                    n.confidence,
                    n.left_pct,
                    n.top_pct
                );
                put(frame.buffer_mut(), pi, pi.x, yy, &clip(&line, w), if selected { sel_style(t) } else { fg(t, t.fg) });
            }
        }
        let mut sy = select_y;
        put(frame.buffer_mut(), pi, pi.x, sy, "Medidor asignado:", bold(t, t.accent));
        sy += 1;
        if let Some(m) = meters.get(ac.meter_idx) {
            let text = format!("◀ {} ({}) ▶", m.name, m.serial.as_deref().unwrap_or("sin serie"));
            frame.buffer_mut().set_string(pi.x, sy, " ".repeat(w), Style::default().bg(t.sel_bg));
            put(frame.buffer_mut(), pi, pi.x, sy, &clip(&text, w), sel_style(t));
        } else if meters.is_empty() {
            put(
                frame.buffer_mut(),
                pi,
                pi.x,
                sy,
                &clip("(sin medidores todavía · pulsa n para crear el primero con esta serie)", w),
                bold(t, t.warn),
            );
        }
        sy += 1;
        let hint = if ac.auto_meter_id == meters.get(ac.meter_idx).map(|m| m.id) {
            "✓ Coincidencia automática por serie. Enter la confirma; ←→ la corrige si hace falta."
        } else if ac.auto_meter_id.is_some() {
            "Elegido manualmente. La serie detectada apuntaba a otro medidor."
        } else {
            "⚠ Sin coincidencia segura: elige el medidor, pulsa n para crear uno nuevo, o o para abrir la foto."
        };
        if sy < pi.y + pi.height {
            let color = if ac.auto_meter_id.is_some() && ac.auto_meter_id == meters.get(ac.meter_idx).map(|m| m.id) { t.ok } else { t.warn };
            put(frame.buffer_mut(), pi, pi.x, sy, &clip(hint, w), fg(t, color));
        }
        put(
            frame.buffer_mut(),
            pi,
            pi.x,
            pi.y + pi.height.saturating_sub(1),
            &clip("←→ medidor · Tab/Shift+Tab número de serie · Enter confirmar · n nuevo medidor · o abrir foto · Esc cancelar lote", w),
            fg(t, t.muted),
        );
    }

    fn draw_form_overlay(&self, frame: &mut Frame, area: Rect, form: &Form, t: &Theme) {
        let pop = centered(area, 76, 82, 62, 12);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        frame.render_widget(panel(form.title.clone(), t, true), pop);
        let pi = inner(pop);
        let err_h = if form.error.is_some() { 1u16 } else { 0 };
        let reserved = 2 + err_h;
        let fields_visible = pi.height.saturating_sub(reserved).max(1) as usize;
        let focus = form.focus.min(form.fields.len().saturating_sub(1));
        let first = if focus >= fields_visible { focus + 1 - fields_visible } else { 0 };
        let label_w = 22usize.min((pi.width as usize).saturating_sub(12)).max(10);
        let value_w = (pi.width as usize).saturating_sub(label_w + 2).max(4);
        let mut cursor: Option<(u16, u16)> = None;
        for (row, (idx, f)) in form.fields.iter().enumerate().skip(first).take(fields_visible).enumerate() {
            let y = pi.y + row as u16;
            let focused = idx == focus;
            let label = format!("{}", clip(&f.label, label_w.saturating_sub(1)));
            put(frame.buffer_mut(), pi, pi.x, y, &pad(&label, label_w), if focused { bold(t, t.accent) } else { fg(t, t.muted) });
            let vx = pi.x + label_w as u16;
            if focused {
                frame.buffer_mut().set_string(vx.saturating_sub(1), y, " ".repeat(value_w + 2), Style::default().bg(t.sel_bg));
            }
            if let Some(opts) = &f.options {
                let sel = opts.get(f.selected).cloned().unwrap_or_default();
                let text = if focused { format!("◀ {} ▶", clip(&sel, value_w.saturating_sub(4))) } else { clip(&sel, value_w) };
                put(frame.buffer_mut(), pi, vx, y, &text, if focused { sel_style(t) } else { fg(t, t.fg) });
                if focused {
                    let arrow = "◀";
                    put(frame.buffer_mut(), pi, vx.saturating_sub(1), y, arrow, Style::default().fg(t.sel_fg).bg(t.sel_bg));
                }
            } else if f.readonly {
                put(frame.buffer_mut(), pi, vx, y, &clip(&f.value, value_w), fg(t, t.muted));
            } else {
                let chars: Vec<char> = f.value.chars().collect();
                let cursor_pos = f.cursor.min(chars.len());
                if focused {
                    let start = if cursor_pos >= value_w { cursor_pos + 1 - value_w } else { 0 };
                    let shown: String = chars[start..].iter().take(value_w).collect();
                    put(frame.buffer_mut(), pi, vx, y, &shown, Style::default().fg(t.sel_fg).bg(t.sel_bg).add_modifier(Modifier::BOLD));
                    let cx = vx + (cursor_pos - start) as u16;
                    cursor = Some((cx.min(pi.x + pi.width.saturating_sub(1)), y));
                } else {
                    let shown = tail_clip(&f.value, value_w);
                    put(frame.buffer_mut(), pi, vx, y, &shown, fg(t, t.fg));
                }
            }
        }
        let hint_y = pi.y + pi.height.saturating_sub(2 + err_h);
        if let Some(f) = form.fields.get(form.focus) {
            let hint = if f.readonly { "" } else { f.hint.as_str() };
            put(frame.buffer_mut(), pi, pi.x, hint_y, &clip(hint, pi.width as usize), fg(t, t.muted));
        }
        if let Some(e) = &form.error {
            put(frame.buffer_mut(), pi, pi.x, hint_y + 1, &clip(&format!("✖ {e}"), pi.width as usize), bold(t, t.err));
        }
        put(
            frame.buffer_mut(),
            pi,
            pi.x,
            pi.y + pi.height.saturating_sub(1),
            &clip("Tab/↑↓ campo · ←→ opción o cursor · Ctrl+U borrar · Enter guardar · Esc cancelar", pi.width as usize),
            fg(t, t.muted),
        );
        if let Some(c) = cursor {
            frame.set_cursor_position(c);
        }
    }

    fn draw_import_confirm(
        &self,
        frame: &mut Frame,
        area: Rect,
        path: &str,
        report: &ImportReport,
        bundle: Option<&BundleImportReport>,
        t: &Theme,
    ) {
        let pop = centered(area, 76, 62, 60, 14);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        let title = if bundle.is_some() { "Confirmar importación de paquete" } else { "Confirmar importación" };
        frame.render_widget(panel(title, t, true), pop);
        let pi = inner(pop);
        let fname = std::path::Path::new(path).file_name().and_then(|s| s.to_str()).unwrap_or(path);
        let mut lines: Vec<Line> = Vec::new();
        lines.push(Line::from(Span::styled(clip(fname, pi.width as usize), bold(t, t.accent))));
        if let Some(rep) = bundle {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled("Paquete .letocons.zip — se combinará con tus datos (solo sobrescribe lecturas más nuevas):", fg(t, t.fg))));
            lines.push(Line::from(Span::styled(format!("  {}", rep.summary()), bold(t, t.highlight))));
            lines.push(Line::from(Span::styled(format!("  Medidores nuevos: {} · actualizados: {} · registros nuevos: {}", rep.meters_created, rep.meters_updated, rep.registers_created), fg(t, t.fg))));
            lines.push(Line::from(Span::styled(format!("  Lecturas nuevas: {} · actualizadas: {} · sin cambio: {}", rep.readings_new, rep.readings_updated, rep.readings_unchanged), fg(t, t.fg))));
            lines.push(Line::from(Span::styled(format!("  Tarifas actualizadas: {} · otros cambios: {} · las fotos de auditoría no se incluyen en el paquete", rep.tariffs_updated, rep.other_updates), fg(t, t.fg))));
        } else {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(format!("Formato detectado: {}", report.layout), fg(t, t.fg))));
            lines.push(Line::from(Span::styled(format!("  {}", report.summary()), bold(t, t.highlight))));
            if !report.warnings.is_empty() {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled("Avisos:", bold(t, t.warn))));
                for w in report.warnings.iter().take(6) {
                    lines.push(Line::from(Span::styled(format!("  • {}", clip(w, pi.width.saturating_sub(6) as usize)), fg(t, t.warn))));
                }
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Aún no se ha escrito nada. Se creará un respaldo automático al aplicar.", fg(t, t.muted))));
        lines.push(Line::from(vec![
            Span::styled("Enter / y", bold(t, t.ok)),
            Span::styled(" importar   ·   ", fg(t, t.muted)),
            Span::styled("Esc / n", bold(t, t.warn)),
            Span::styled(" cancelar", fg(t, t.muted)),
        ]));
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: false }), pi);
    }

    fn draw_help(&self, frame: &mut Frame, area: Rect, t: &Theme) {
        let pop = centered(area, 82, 86, 68, 18);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        frame.render_widget(panel("Ayuda · letocons", t, true), pop);
        let pi = inner(pop);
        let sections: Vec<(&str, &[&str])> = vec![
            ("General", &[
                "1-9 / Tab / Shift+Tab   cambiar de sección",
                "[ ]                     medidor anterior / siguiente",
                "r                       siguiente registro del medidor",
                "Esc                     volver a Resumen (no cierra la app)      ·      q / Ctrl+C salir",
                "Ratón: clic en pestañas, grupos y medidores; rueda para mover selección o ventana",
            ]),
            ("Resumen", &[
                "↑↓ o clic               elegir medidor (también [ ]) · clic en un grupo muestra sus datos combinados",
                "a                       añadir lectura manual",
                "v                       alternar vista de medidor ↔ vista combinada del grupo seleccionado\n{ }                     grupo anterior / siguiente (vista combinada)",
                "Shift+↑ / Shift+↓       mover el medidor seleccionado arriba/abajo en la lista",
                "f                       ir a Fotos (OCR + confirmación)",
                "i                       ir a Importar (CSV / Excel)",
                "g / Enter               ir a Gráficas    ·    c ir a Costos    ·    t ir a Metas",
            ]),
            ("Gráficas", &[
                "g                       Día → Semana → Mes",
                "m                       Línea braille ↔ Barras braille",
                "c                       comparar todos los registros de consumo del mismo tipo",
                "← → / h l               mover la ventana en el tiempo (Inicio = hoy)",
                "a                       añadir lectura",
            ]),
            ("Historial", &[
                "↑↓ / PgUp PgDn / Home End   mover selección",
                "a / e / d               añadir / editar / borrar lectura",
                "s                       abrir hoja de cálculo editable (medidor, grupo, serie, registro, fecha, valor, nota)",
                "  Hoja: ↑↓←→ mover celda · Enter editar · a nueva fila · d borrar lectura · s/Esc volver",
            ]),
            ("Medidores", &[
                "← →                     alternar panel Medidores ↔ Registros",
                "↑↓                     elegir medidor o registro",
                "a                       nuevo medidor (crea registro Consumo y tarifa por defecto)",
                "g                       gestionar grupos/ubicaciones (añadir, renombrar, borrar)",
                "n                       nuevo registro en el medidor (p. ej. exportación)",
                "e / d                   editar / borrar el elemento del panel activo",
            ]),
            ("Costos y Metas", &[
                "Costos: ↑↓ medidor · t editar tarifa (bloques, IVA, DAP, ancla, días) · p periodo facturado",
                "Metas: ↑↓ elegir · a nueva · e editar · d borrar · avisos al 90% y 100%",
            ]),
            ("Fotos en lote e importación", &[
                "Fotos: arrastra varias fotos o una carpeta, o pega rutas (una por línea) → Enter inicia el lote",
                "  Paso 1: para cada foto la app lee la serie y propone el medidor → ←→ lo corriges · o abre la foto · Enter confirma y pasa a la siguiente",
                "  Paso 2: con todos los medidores asignados verifica cada lectura como siempre (valor, registro, fecha) → Enter guarda y avanza",
                "  Alt+Enter añade otra línea de ruta · Ctrl+U limpia · Esc cancela el lote (las lecturas ya guardadas se conservan)",
                "Importar: ruta CSV/Excel → Enter → previsualiza → Enter/y aplica",
                "Ajustes: b carpeta respaldo · k conservar · t notificaciones · d respaldo diario · c respaldar · g grupos",
                "         e exportar CSV · z exportar paquete Android · i importar paquete · p purgar fotos · l idioma",
            ]),
            ("Cálculos", &[
                "Consumo diario = diferencia entre lectura de hoy y la siguiente; huecos interpolados y marcados ~.",
                "Costo = bloques del ciclo × precio + IVA + cargo fijo del ciclo − crédito de exportación.",
                "Tarifa CFE por defecto: 350 kWh $1.010, +450 $1.171, +400 $1.505, resto $4.016, IVA 16%, DAP $148.22.",
            ]),
        ];
        let mut lines: Vec<Line> = Vec::new();
        for (title, items) in sections {
            lines.push(Line::from(Span::styled(title.to_string(), bold(t, t.accent))));
            for it in items {
                lines.push(Line::from(Span::styled(format!("  {}", it), fg(t, t.fg))));
            }
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled("Cualquier tecla cierra la ayuda.", fg(t, t.muted))));
        frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)).wrap(Wrap { trim: false }), pi);
    }

    fn draw_photo_confirm(&self, frame: &mut Frame, area: Rect, pc: &PhotoConfirm, t: &Theme) {
        let pop = centered(area, 94, 92, 76, 20);
        frame.render_widget(Clear, pop);
        frame.render_widget(Block::default().style(Style::default().bg(t.bg).fg(t.fg)), pop);
        let title = match pc.batch_progress {
            Some((i, n)) => format!("Lecturas del lote · foto {i}/{n} · confirma la lectura"),
            None => "Confirmar foto · lectura OCR obligatoria de revisar".to_string(),
        };
        frame.render_widget(panel(title, t, true), pop);
        let pi = inner(pop);
        let content = if pi.width >= 96 {
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(38), Constraint::Length(1), Constraint::Min(40)])
                .split(pi);
            draw_photo_preview_panel(frame, cols[0], &pc.preview, t);
            cols[2]
        } else {
            pi
        };
        let pi = content;
        let meters = self.meters();
        let mut y = pi.y;
        // File.
        let fname = std::path::Path::new(&pc.path).file_name().and_then(|s| s.to_str()).unwrap_or(&pc.path);
        put(frame.buffer_mut(), pi, pi.x, y, &format!("Foto: {}", clip(fname, pi.width as usize - 6)), bold(t, t.accent));
        y += 1;
        // OCR proposals.
        let mut spans: Vec<Span> = vec![Span::styled("OCR propone: ", fg(t, t.muted))];
        if pc.top_candidates.is_empty() {
            spans.push(Span::styled("sin propuesta (captura el valor manualmente)", fg(t, t.warn)));
        } else {
            for (i, (c, ok)) in pc.top_candidates.iter().enumerate() {
                let color = if *ok { t.ok } else { t.err };
                spans.push(Span::styled(
                    format!("{} {}", c.digits, if *ok { "✓" } else { "✗" }),
                    Style::default().fg(color).bg(t.bg).add_modifier(Modifier::BOLD),
                ));
                if i + 1 < pc.top_candidates.len() {
                    spans.push(Span::styled("  ", fg(t, t.muted)));
                }
            }
        }
        frame.render_widget(Paragraph::new(tr_text(Line::from(spans))).style(Style::default().bg(t.bg)), Rect { x: pi.x, y, width: pi.width, height: 1 });
        y += 1;
        put(
            frame.buffer_mut(),
            pi,
            pi.x,
            y,
            &clip("✓ = válida frente a la lectura anterior (no retrocede y es plausible); ✗ = descartada como propuesta.", pi.width as usize),
            fg(t, t.muted),
        );
        y += 1;
        if !pc.numbers.is_empty() {
            let sel_digits = pc.numbers.get(pc.number_sel.min(pc.numbers.len().saturating_sub(1))).map(|n| n.digits.as_str()).unwrap_or("");
            let tokens: Vec<String> = pc
                .numbers
                .iter()
                .take(12)
                .map(|n| format!("{}{}", if n.digits == sel_digits { "▸" } else { "" }, n.text))
                .collect();
            let mut list = format!("Números detectados: {}", tokens.join(" · "));
            if pc.numbers.len() > 12 {
                list.push_str(&format!(" · +{}", pc.numbers.len() - 12));
            }
            put(frame.buffer_mut(), pi, pi.x, y, &clip(&list, pi.width as usize), fg(t, t.muted));
            y += 1;
        }
        let is_bidir = meters.get(pc.meter_idx).map(|m| m.meter_type == "bidirectional").unwrap_or(false);
        if is_bidir {
            if let Some(code) = &pc.bidir_code {
                let role_label = ocr::bidir_register_role(code)
                    .map(|r| if r == "export" { "Exportación" } else { "Consumo" })
                    .unwrap_or("—");
                put(
                    frame.buffer_mut(),
                    pi,
                    pi.x,
                    y,
                    &clip(&format!("Código bidireccional detectado: {} → {}", code, role_label), pi.width as usize),
                    bold(t, t.ok),
                );
                y += 1;
            }
        }
        y += 1;
        let label_w = 12usize;
        let value_w = (pi.width as usize).saturating_sub(label_w + 2).max(8);
        let mut cursor: Option<(u16, u16)> = None;
        let mut draw_row = |buf: &mut Buffer, idx: usize, label: &str, value: &str, is_select: bool| {
            let focused = pc.focus == idx;
            if focused {
                buf.set_string(pi.x, y, " ".repeat(pi.width as usize), Style::default().bg(t.sel_bg));
            }
            put(buf, pi, pi.x, y, &pad(label, label_w - 1), if focused { bold(t, t.accent) } else { fg(t, t.muted) });
            let vx = pi.x + label_w as u16;
            if is_select {
                let text = if focused { format!("◀ {} ▶", clip(value, value_w.saturating_sub(4))) } else { clip(value, value_w) };
                put(buf, pi, vx, y, &text, if focused { sel_style(t) } else { fg(t, t.fg) });
            } else {
                let v = if value.is_empty() && focused {
                    " ".repeat(value_w.min(4))
                } else if focused {
                    clip(value, value_w)
                } else if value.is_empty() {
                    "—".to_string()
                } else {
                    tail_clip(value, value_w)
                };
                put(buf, pi, vx, y, &v, if focused { Style::default().fg(t.sel_fg).bg(t.sel_bg).add_modifier(Modifier::BOLD) } else if value.is_empty() { fg(t, t.muted) } else { fg(t, t.fg) });
                if focused {
                    let cw = if value.is_empty() { 0 } else { clip(value, value_w).width() as u16 };
                    cursor = Some(((vx + cw).min(pi.x + pi.width.saturating_sub(1)), y));
                }
            }
            y += 1;
        };
        let meter_name = meters.get(pc.meter_idx).map(|m| m.name.clone()).unwrap_or_default();
        let mtype = meters.get(pc.meter_idx).map(|m| m.meter_type.clone()).unwrap_or_default();
        let meter_label = if mtype.is_empty() { meter_name } else { format!("{} ({})", meter_name, meter_type_label(&mtype)) };
        draw_row(frame.buffer_mut(), 0, "Medidor", &meter_label, true);
        let reg_name = pc.registers.get(pc.register_idx).map(|r| r.name.clone()).unwrap_or_default();
        draw_row(frame.buffer_mut(), 1, "Registro", &reg_name, true);
        draw_row(frame.buffer_mut(), 2, "Fecha", &pc.date, false);
        draw_row(frame.buffer_mut(), 3, "Valor", &pc.value, false);
        draw_row(frame.buffer_mut(), 4, "Nota", &pc.note, false);
        let num_label = if pc.numbers.is_empty() {
            "(sin números detectados)".to_string()
        } else {
            let n = &pc.numbers[pc.number_sel.min(pc.numbers.len() - 1)];
            format!("{} · {:.0}% x{}% y{}%", n.text, n.confidence, n.left_pct, n.top_pct)
        };
        draw_row(frame.buffer_mut(), 5, "Número OCR", &num_label, !pc.numbers.is_empty());
        // Hint / error.
        let hint = match pc.focus {
            0 | 1 => "← → cambia la selección; la propuesta OCR se recalcula.",
            2 => "AAAA-MM-DD. La fecha se toma del nombre de la foto.",
            3 => {
                if mtype == "analog" {
                    "Medidor analógico: escribe la lectura manualmente (no se propone OCR)."
                } else {
                    "Revisa los dígitos contra la foto. El valor propuesto es solo una sugerencia."
                }
            }
            4 => "Opcional.",
            _ => "← → elige un número detectado y lo coloca en Valor; también puedes escribirlo manualmente.",
        };
        put(frame.buffer_mut(), pi, pi.x, y, &clip(hint, pi.width as usize), fg(t, t.muted));
        y += 1;
        if let Some(e) = &pc.error {
            put(frame.buffer_mut(), pi, pi.x, y, &clip(&format!("✖ {e}"), pi.width as usize), bold(t, t.err));
            y += 1;
        }
        if y < pi.y + pi.height {
            put(
                frame.buffer_mut(),
                pi,
                pi.x,
                pi.y + pi.height - 1,
                &clip("Tab/↑↓ campo · ←→ selector/número OCR · Ctrl+U borrar campo · Ctrl+O abrir foto · Enter guardar · Esc cancelar", pi.width as usize),
                fg(t, t.muted),
            );
        }
        if let Some(c) = cursor {
            frame.set_cursor_position(c);
        }
    }
}

// ------------------------------------------------------------------ small widgets & helpers

fn short_title(s: Screen) -> &'static str {
    match s {
        Screen::Dashboard => "Inicio",
        Screen::Charts => "Gráficas",
        Screen::History => "Historial",
        Screen::Meters => "Medidores",
        Screen::Costs => "Costos",
        Screen::Targets => "Metas",
        Screen::Photos => "Fotos",
        Screen::Import => "Importar",
        Screen::Settings => "Ajustes",
    }
}

fn tail_clip(s: &str, max: usize) -> String {
    if s.width() <= max {
        return s.to_string();
    }
    if max <= 1 {
        return "…".into();
    }
    let mut chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut w = 0;
    // Leave room for the ellipsis.
    while let Some(ch) = chars.pop() {
        let cw = ch.width().unwrap_or(0);
        if w + cw + 1 > max {
            break;
        }
        out.insert(0, ch);
        w += cw;
    }
    format!("…{out}")
}

fn draw_photo_preview_panel(frame: &mut Frame, area: Rect, preview: &Option<ocr::ImagePreview>, t: &Theme) {
    frame.render_widget(panel("Foto", t, true), area);
    let i = inner(area);
    if i.width == 0 || i.height == 0 {
        return;
    }
    let Some(p) = preview else {
        frame.render_widget(
            Paragraph::new(tr_text("Vista previa no disponible")).style(fg(t, t.muted)).wrap(Wrap { trim: true }),
            i,
        );
        return;
    };
    if p.width == 0 || p.height == 0 || p.rgb.len() < (p.width * p.height * 3) as usize {
        return;
    }
    let pw = i.width as u32;
    let ph = (i.height as u32) * 2;
    let scale = (pw as f32 / p.width as f32).min(ph as f32 / p.height as f32);
    let dw = ((p.width as f32 * scale).round() as u32).max(1).min(pw);
    let dh = ((p.height as f32 * scale).round() as u32).max(1).min(ph);
    let ox = (pw.saturating_sub(dw)) / 2;
    let oy = (ph.saturating_sub(dh)) / 2;
    let bg = match t.bg {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (17, 17, 27),
    };
    let pixel = |x: u32, y: u32| -> (u8, u8, u8) {
        if x < ox || x >= ox + dw || y < oy || y >= oy + dh {
            return bg;
        }
        let sx = ((x - ox) * p.width / dw).min(p.width - 1);
        let sy = ((y - oy) * p.height / dh).min(p.height - 1);
        let idx = ((sy * p.width + sx) * 3) as usize;
        (p.rgb[idx], p.rgb[idx + 1], p.rgb[idx + 2])
    };
    for row in 0..i.height {
        for col in 0..i.width {
            let (ur, ug, ub) = pixel(col as u32, (row as u32) * 2);
            let (lr, lg, lb) = pixel(col as u32, (row as u32) * 2 + 1);
            frame.buffer_mut().set_string(
                i.x + col,
                i.y + row,
                "▀",
                Style::default()
                    .fg(Color::Rgb(ur, ug, ub))
                    .bg(Color::Rgb(lr, lg, lb)),
            );
        }
    }
}

fn draw_card(frame: &mut Frame, area: Rect, title: &str, lines: Vec<Line<'static>>, t: &Theme) {
    frame.render_widget(panel(title.to_string(), t, false), area);
    let i = inner(area);
    frame.render_widget(Paragraph::new(tr_text(Text::from(lines))).style(Style::default().bg(t.bg)), i);
}

fn bucket_start_of(d: NaiveDate, gran: Granularity) -> NaiveDate {
    match gran {
        Granularity::Day => d,
        Granularity::Week => d - Duration::days(d.weekday().num_days_from_monday() as i64),
        Granularity::Month => NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d),
    }
}

fn bucket_label(start: NaiveDate, gran: Granularity) -> String {
    match gran {
        Granularity::Day => fmt_dm(start).to_string(),
        Granularity::Week => fmt_dm(start).to_string(),
        Granularity::Month => fmt_my(start).to_string(),
    }
}

fn days_since_last(readings: &[Reading], today: NaiveDate) -> i64 {
    readings.last().map(|r| (today - r.reading_date).num_days().max(0)).unwrap_or(0)
}

fn has_consumption(db: &letocons_core::Db, meter_id: i64, start: NaiveDate, end: NaiveDate) -> bool {
    for r in db.list_registers(meter_id).unwrap_or_default() {
        if !r.enabled || r.role != RegisterRole::Consumption {
            continue;
        }
        let readings = db.list_readings(r.id).unwrap_or_default();
        if daily_series(&readings, start, end).iter().any(|p| p.consumption.is_some()) {
            return true;
        }
    }
    false
}
