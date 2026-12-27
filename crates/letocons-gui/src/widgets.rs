//! Small egui widgets: stat cards, bar charts and line/area charts drawn with the painter.

use crate::theme::Palette;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use letocons_core::model::fmt_num;
use chrono::NaiveDate;

pub fn stat_card(ui: &mut Ui, palette: &Palette, title: &str, value: &str, sub: &str, accent: Color32) {
    egui::Frame::new()
        .fill(palette.panel2)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(6)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_min_width(150.0);
            ui.label(egui::RichText::new(title).size(11.0).color(palette.muted));
            ui.label(egui::RichText::new(value).size(20.0).strong().color(accent));
            if !sub.is_empty() {
                ui.label(egui::RichText::new(sub).size(11.0).color(palette.muted));
            }
        });
}

fn nice_max(v: f64) -> f64 {
    if !v.is_finite() || v <= 0.0 {
        return 1.0;
    }
    let exp = v.log10().floor();
    let base = 10f64.powf(exp);
    let n = v / base;
    let m = if n <= 1.0 { 1.0 } else if n <= 2.0 { 2.0 } else if n <= 5.0 { 5.0 } else { 10.0 };
    m * base
}

fn fmt_val(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

fn paint_chart_frame(
    ui: &mut Ui,
    palette: &Palette,
    height: f32,
    values: &[Option<f64>],
    labels: &[String],
    mode_bars: bool,
    color: Color32,
) {
    let width = ui.available_width().max(120.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.bg);
    let max_v = nice_max(
        values
            .iter()
            .filter_map(|v| *v)
            .fold(0.0f64, f64::max)
            * 1.05,
    );
    let pad_l = 48.0;
    let pad_r = 10.0;
    let pad_t = 10.0;
    let pad_b = 24.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.left() + pad_l, rect.top() + pad_t),
        Pos2::new(rect.right() - pad_r, rect.bottom() - pad_b),
    );
    // Grid lines and y labels.
    for i in 0..=4 {
        let t = i as f32 / 4.0;
        let y = plot.bottom() - plot.height() * t;
        painter.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            Stroke::new(1.0_f32, Palette::alpha(palette.border, 90)),
        );
        let val = max_v * t as f64;
        painter.text(
            Pos2::new(rect.left() + pad_l - 6.0, y),
            Align2::RIGHT_CENTER,
            fmt_val(val),
            FontId::proportional(10.0),
            palette.muted,
        );
    }
    if values.is_empty() {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Sin datos",
            FontId::proportional(13.0),
            palette.muted,
        );
        return;
    }
    let n = values.len();
    let slot = plot.width() / n.max(1) as f32;
    if mode_bars {
        let bar_w = (slot * 0.72).max(1.0).min(46.0);
        for (i, v) in values.iter().enumerate() {
            let cx = plot.left() + slot * (i as f32 + 0.5);
            if let Some(v) = v {
                let h = (plot.height() * (*v / max_v).clamp(0.0, 1.0) as f32).max(1.0);
                let r = Rect::from_min_max(
                    Pos2::new(cx - bar_w / 2.0, plot.bottom() - h),
                    Pos2::new(cx + bar_w / 2.0, plot.bottom()),
                );
                painter.rect_filled(r, 2.0, color);
            }
        }
    } else {
        // Area fill + line for consecutive Some values.
        let px = |i: usize| plot.left() + slot * (i as f32 + 0.5);
        let py = |v: f64| plot.bottom() - plot.height() * (v / max_v).clamp(0.0, 1.0) as f32;
        let mut run: Vec<Pos2> = Vec::new();
        let flush = |run: &mut Vec<Pos2>| {
            if run.len() >= 2 {
                let fill = Palette::alpha(color, 35);
                for w in run.windows(2) {
                    let quad = vec![
                        w[0],
                        w[1],
                        Pos2::new(w[1].x, plot.bottom()),
                        Pos2::new(w[0].x, plot.bottom()),
                    ];
                    painter.add(egui::Shape::convex_polygon(quad, fill, Stroke::NONE));
                }
                painter.add(egui::Shape::line(run.clone(), Stroke::new(2.0_f32, color)));
            }
            for p in run.iter() {
                painter.circle_filled(*p, 2.5, color);
            }
            run.clear();
        };
        for (i, v) in values.iter().enumerate() {
            match v {
                Some(v) => run.push(Pos2::new(px(i), py(*v))),
                None => flush(&mut run),
            }
        }
        flush(&mut run);
    }
    // Sparse x labels.
    let max_labels = ((plot.width() / 58.0).floor() as usize).max(2);
    let step = ((n + max_labels - 1) / max_labels).max(1);
    for (i, label) in labels.iter().enumerate() {
        if i % step != 0 && i + 1 != n {
            continue;
        }
        let cx = plot.left() + slot * (i as f32 + 0.5);
        painter.text(
            Pos2::new(cx, plot.bottom() + 5.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(10.0),
            palette.muted,
        );
    }
    // Hover: nearest slot.
    if let Some(pos) = response.hover_pos() {
        if plot.contains(pos) {
            let idx = (((pos.x - plot.left()) / slot).floor() as isize).clamp(0, n as isize - 1) as usize;
            let cx = plot.left() + slot * (idx as f32 + 0.5);
            painter.line_segment(
                [Pos2::new(cx, plot.top()), Pos2::new(cx, plot.bottom())],
                Stroke::new(1.0_f32, Palette::alpha(palette.fg, 110)),
            );
            let val = values.get(idx).copied().flatten();
            let txt = match val {
                Some(v) => format!("{} · {}", labels.get(idx).map(String::as_str).unwrap_or(""), fmt_num(v, 2)),
                None => format!("{} · sin dato", labels.get(idx).map(String::as_str).unwrap_or("")),
            };
            let galley = painter.layout_no_wrap(txt, FontId::proportional(11.0), palette.fg);
            let tp = Pos2::new((rect.right() - galley.size().x - 8.0).max(rect.left() + 4.0), rect.top() + 4.0);
            painter.rect_filled(
                Rect::from_min_size(tp - Vec2::new(4.0, 2.0), galley.size() + Vec2::new(8.0, 4.0)),
                3.0,
                Palette::alpha(palette.panel2, 235),
            );
            painter.galley(tp, galley, palette.fg);
        }
    }
}

/// Bar chart for the dashboard: one bar per day, `labels` and values aligned.
pub fn daily_bars(
    ui: &mut Ui,
    palette: &Palette,
    values: &[Option<f64>],
    labels: &[String],
    color: Color32,
    height: f32,
) {
    paint_chart_frame(ui, palette, height, values, labels, true, color);
}

/// Line/area (or bar) chart for the Charts tab.
pub fn history_chart(
    ui: &mut Ui,
    palette: &Palette,
    dates: &[NaiveDate],
    values: &[Option<f64>],
    mode_bars: bool,
    color: Color32,
    height: f32,
) {
    let labels: Vec<String> = dates.iter().map(|d| d.format("%d %b").to_string()).collect();
    paint_chart_frame(ui, palette, height, values, &labels, mode_bars, color);
}
