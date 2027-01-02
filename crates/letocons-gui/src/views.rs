//! Main window layout and the non-photo tabs: Resumen, Gráficas, Historial, Medidores, Costos,
//! Metas and Ajustes, plus modal forms, confirmations and toasts.

use crate::app::*;
use crate::lang::Lang;
use crate::widgets::{daily_bars, history_chart, stat_card};
use chrono::{Datelike, Duration, Local, NaiveDate};
use eframe::egui::{
    self, Align, Align2, Color32, ComboBox, Context, Frame, Layout, RichText, ScrollArea, Sense, Stroke, Ui, Vec2,
};
use letocons_core::analysis::{
    aggregate, detect_anomalies, evaluate_targets, month_range, period_forecast, sum_range, AnomalyOptions, DailyPoint,
    Granularity, TargetState,
};
use letocons_core::model::*;
use letocons_core::tariff::{cycle_for_meter, meter_cost_for_range};
use std::path::Path;

fn qr_texture(ctx: &Context, text: &str) -> Option<egui::TextureHandle> {
    let out = std::process::Command::new("qrencode")
        .args(["-t", "PNG", "-s", "5", "-m", "2", "-o", "-", text])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    Some(ctx.load_texture("letocons_sync_qr", color, egui::TextureOptions::NEAREST))
}

fn fmt_date(d: NaiveDate, lang: Lang) -> String {
    let m_es = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    let m_en = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let m = if lang == Lang::En { m_en } else { m_es };
    format!("{:02} {} {}", d.day(), m[(d.month().saturating_sub(1)) as usize], d.year())
}

fn type_label(t: &str, lang: Lang) -> String {
    match (t, lang) {
        ("digital", Lang::En) => "digital".into(),
        ("digital", Lang::Es) => "digital".into(),
        ("bidirectional", Lang::En) => "bidirectional".into(),
        ("bidirectional", Lang::Es) => "bidireccional".into(),
        ("analog", Lang::Es) => "analógico".into(),
        ("analog", Lang::En) => "analog".into(),
        ("mechanical", Lang::Es) => "mecánico".into(),
        ("mechanical", Lang::En) => "mechanical".into(),
        (other, _) => other.to_string(),
    }
}

fn role_label(r: RegisterRole, lang: Lang) -> &'static str {
    match (r, lang) {
        (RegisterRole::Consumption, Lang::Es) => "Consumo",
        (RegisterRole::Consumption, Lang::En) => "Consumption",
        (RegisterRole::Export, Lang::Es) => "Exportación",
        (RegisterRole::Export, Lang::En) => "Export",
        (RegisterRole::Other, Lang::Es) => "Otro",
        (RegisterRole::Other, Lang::En) => "Other",
    }
}

fn paint_dot(ui: &mut Ui, color: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.38, color);
}

fn modal_header(ui: &mut Ui, title: &str, palette: &crate::theme::Palette) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(16.0).strong().color(palette.accent));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.small_button("✕").clicked() {
                close = true;
            }
        });
    });
    ui.separator();
    close
}

impl GuiApp {
    pub fn ui(&mut self, ctx: &Context) {
        self.last_ctx = Some(ctx.clone());
        self.poll_sync();
        self.poll_batch(ctx);
        self.handle_dropped_photos(ctx);
        // 1-9 switch tabs when no text field is being edited.
        if !ctx.wants_keyboard_input() {
            let keys = [
                egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4,
                egui::Key::Num5, egui::Key::Num6, egui::Key::Num7, egui::Key::Num8,
                egui::Key::Num9,
            ];
            for (i, key) in keys.iter().enumerate() {
                if ctx.input(|inp| inp.key_pressed(*key)) {
                    let tab = match i {
                        0 => Tab::Resumen,
                        1 => Tab::Graficas,
                        2 => Tab::Hojas,
                        3 => Tab::Historial,
                        4 => Tab::Medidores,
                        5 => Tab::Costos,
                        6 => Tab::Metas,
                        7 => Tab::Fotos,
                        _ => Tab::Ajustes,
                    };
                    self.active_tab = tab;
                }
            }
        }
        self.draw_top(ctx);
        self.draw_sidebar(ctx);
        let palette = self.palette.clone();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(palette.bg).inner_margin(12.0))
            .show(ctx, |ui| match self.active_tab {
                Tab::Resumen => self.draw_resumen(ui),
                Tab::Graficas => self.draw_graficas(ui),
                Tab::Hojas => self.draw_hojas(ui),
                Tab::Historial => self.draw_historial(ui),
                Tab::Medidores => self.draw_medidores(ui),
                Tab::Costos => self.draw_costos(ui),
                Tab::Metas => self.draw_metas(ui),
                Tab::Fotos => self.draw_fotos(ctx, ui),
                Tab::Ajustes => self.draw_ajustes(ctx, ui),
            });
        self.draw_windows(ctx);
        self.draw_toast(ctx);
    }

    fn draw_top(&mut self, ctx: &Context) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let active = self.active_tab;
        let group_info = self.selected_group.as_ref().map(|(kind, group)| {
            let k = match (kind, lang) {
                (MeterKind::Electricity, Lang::Es) => "Electricidad",
                (MeterKind::Electricity, Lang::En) => "Electricity",
                (MeterKind::Water, Lang::Es) => "Agua",
                (MeterKind::Water, Lang::En) => "Water",
            };
            let g = group.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped"));
            (format!("{} · {}", k, g), *kind)
        });
        let meter_info = if group_info.is_none() {
            self.selected_meter().map(|m| (m.name.clone(), m.kind))
        } else {
            None
        };
        let mut new_tab: Option<Tab> = None;
        egui::TopBottomPanel::top("top_bar")
            .frame(Frame::new().fill(palette.panel).inner_margin(egui::Margin::symmetric(12, 8)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("letocons").size(21.0).strong().color(palette.accent));
                    if let Some((name, kind)) = &meter_info {
                        paint_dot(ui, palette.kind_color(*kind), 14.0);
                        ui.label(RichText::new(name).size(14.0).color(palette.fg));
                    }
                    if let Some((label, kind)) = &group_info {
                        paint_dot(ui, palette.kind_color(*kind), 14.0);
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                lang.t("Grupo", "Group"),
                                label
                            ))
                            .size(14.0)
                            .strong()
                            .color(palette.accent),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · v{}",
                                palette.name,
                                fmt_date(Local::now().date_naive(), lang),
                                APP_VERSION
                            ))
                            .size(12.0)
                            .color(palette.muted),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let tabs = [
                        (Tab::Resumen, lang.t("Resumen", "Summary")),
                        (Tab::Graficas, lang.t("Gráficas", "Charts")),
                        (Tab::Hojas, lang.t("Hojas", "Sheets")),
                        (Tab::Historial, lang.t("Historial", "History")),
                        (Tab::Medidores, lang.t("Medidores", "Meters")),
                        (Tab::Costos, lang.t("Costos", "Costs")),
                        (Tab::Metas, lang.t("Metas", "Targets")),
                        (Tab::Fotos, lang.t("Fotos", "Photos")),
                        (Tab::Ajustes, lang.t("Ajustes", "Settings")),
                    ];
                    for (i, (tab, label)) in tabs.iter().enumerate() {
                        let selected = active == *tab;
                        let text = RichText::new(format!("{}  {}", i + 1, label)).size(14.0);
                        let text = if selected { text.strong().color(palette.accent) } else { text.color(palette.fg) };
                        if ui.selectable_label(selected, text).clicked() {
                            new_tab = Some(*tab);
                        }
                    }
                });
            });
        if let Some(t) = new_tab {
            self.active_tab = t;
        }
    }

    fn draw_sidebar(&mut self, ctx: &Context) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let meters = self.meters.clone();
        let groups_e = self.groups_electricity.clone();
        let groups_w = self.groups_water.clone();
        let selected = self.selected_meter_id;
        let selected_group = self.selected_group.clone();
        let mut clicked: Option<i64> = None;
        let mut clicked_group: Option<(MeterKind, Option<String>)> = None;
        let mut new_meter = false;
        let mut open_photos = false;
        egui::SidePanel::left("meter_tree")
            .resizable(false)
            .exact_width(252.0)
            .frame(Frame::new().fill(palette.panel).inner_margin(10.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("{} · {}", lang.t("Medidores", "Meters"), meters.len()))
                        .size(15.0)
                        .strong()
                        .color(palette.accent),
                );
                ui.add_space(4.0);
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    for kind in [MeterKind::Electricity, MeterKind::Water] {
                        let kind_meters: Vec<&Meter> = meters.iter().filter(|m| m.kind == kind).collect();
                        ui.horizontal(|ui| {
                            paint_dot(ui, palette.kind_color(kind), 14.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    match (kind, lang) {
                                        (MeterKind::Electricity, Lang::Es) => "Electricidad",
                                        (MeterKind::Electricity, Lang::En) => "Electricity",
                                        (MeterKind::Water, Lang::Es) => "Agua",
                                        (MeterKind::Water, Lang::En) => "Water",
                                    },
                                    kind_meters.len()
                                ))
                                .strong()
                                .color(palette.fg),
                            );
                        });
                        let configured = if kind == MeterKind::Electricity { &groups_e } else { &groups_w };
                        let mut group_names: Vec<String> = configured.clone();
                        for m in &kind_meters {
                            if let Some(loc) = m.location.as_deref().filter(|l| !l.trim().is_empty()) {
                                if !group_names.iter().any(|g| g.eq_ignore_ascii_case(loc)) {
                                    group_names.push(loc.to_string());
                                }
                            }
                        }
                        for g in &group_names {
                            let in_group: Vec<&&Meter> = kind_meters
                                .iter()
                                .filter(|m| m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(g)).unwrap_or(false))
                                .collect();
                            if in_group.is_empty() {
                                continue;
                            }
                            let is_group_sel = matches!(&selected_group, Some((k, Some(sg))) if *k == kind && sg.eq_ignore_ascii_case(g));
                            let resp = ui.selectable_label(
                                is_group_sel,
                                RichText::new(format!("▾ {} · {} · {}", g, in_group.len(), lang.t("grupo", "group")))
                                    .color(if is_group_sel { palette.accent } else { palette.muted }),
                            );
                            if resp.on_hover_text(lang.t("Ver datos combinados del grupo", "View combined group data")).clicked() {
                                clicked_group = Some((kind, Some(g.clone())));
                            }
                            for m in in_group {
                                ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    paint_dot(ui, palette.kind_color(kind), 12.0);
                                    let is_sel = selected == Some(m.id) && selected_group.is_none();
                                    let text = RichText::new(&m.name).color(if is_sel { palette.accent } else { palette.fg });
                                    if ui.selectable_label(is_sel, text).clicked() {
                                        clicked = Some(m.id);
                                    }
                                });
                            }
                        }
                        let ungrouped: Vec<&&Meter> = kind_meters
                            .iter()
                            .filter(|m| m.location.as_deref().map(|l| l.trim().is_empty()).unwrap_or(true))
                            .collect();
                        if !ungrouped.is_empty() {
                            let is_group_sel = matches!(&selected_group, Some((k, None)) if *k == kind);
                            let label = format!("▾ {} · {} · {}", lang.t("Sin grupo", "Ungrouped"), ungrouped.len(), lang.t("grupo", "group"));
                            let resp = ui.selectable_label(
                                is_group_sel,
                                RichText::new(label).color(if is_group_sel { palette.accent } else { palette.muted }),
                            );
                            if resp.on_hover_text(lang.t("Ver datos combinados del grupo", "View combined group data")).clicked() {
                                clicked_group = Some((kind, None));
                            }
                            for m in ungrouped {
                                ui.horizontal(|ui| {
                                    ui.add_space(12.0);
                                    paint_dot(ui, palette.kind_color(kind), 12.0);
                                    let is_sel = selected == Some(m.id) && selected_group.is_none();
                                    let text = RichText::new(&m.name).color(if is_sel { palette.accent } else { palette.fg });
                                    if ui.selectable_label(is_sel, text).clicked() {
                                        clicked = Some(m.id);
                                    }
                                });
                            }
                        }
                        ui.add_space(6.0);
                    }
                });
                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    if ui.button(lang.t("Abrir Fotos", "Open Photos")).clicked() {
                        open_photos = true;
                    }
                    if ui.button(lang.t("+ Nuevo medidor", "+ New meter")).clicked() {
                        new_meter = true;
                    }
                    ui.label(RichText::new(format!("{} · {}", lang.t("Datos", "Data"), self.paths.data_dir.display())).size(10.0).color(palette.muted));
                });
            });
        if let Some(id) = clicked {
            self.select_meter(id);
        }
        if let Some((kind, group)) = clicked_group {
            self.select_group(kind, group);
        }
        if new_meter {
            self.open_new_meter_form();
        }
        if open_photos {
            self.active_tab = Tab::Fotos;
        }
    }

    // ------------------------------------------------------------ Resumen

    fn draw_resumen(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        if self.selected_group.is_some() {
            self.draw_resumen_group(ui);
            return;
        }
        let Some(meter) = self.selected_meter_cloned() else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(lang.t("Aún no hay medidores. Crea el primero con '+ Nuevo medidor'.", "No meters yet. Create the first with '+ New meter'.")).color(palette.muted));
            });
            return;
        };
        let regs = self.registers.clone();
        let mut reg_change: Option<i64> = None;
        ui.horizontal(|ui| {
            ui.label(RichText::new(&meter.name).size(20.0).strong().color(palette.accent));
            paint_dot(ui, palette.kind_color(meter.kind), 16.0);
            ui.label(RichText::new(meter.kind.label()).color(palette.muted));
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{}: {} · {}: {}",
                    lang.t("Serie", "Serial"),
                    meter.serial.as_deref().unwrap_or("—"),
                    lang.t("Grupo", "Group"),
                    meter.location.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped"))
                ))
                .color(palette.muted),
            );
            ui.separator();
            ui.label(RichText::new(type_label(&meter.meter_type, lang)).color(palette.muted));
            if regs.len() > 1 {
                ui.separator();
                let current_label = self
                    .selected_register_cloned()
                    .map(|r| format!("{} · {}", r.name, role_label(r.role, lang)))
                    .unwrap_or_default();
                ComboBox::from_id_salt("resumen_register").selected_text(current_label).show_ui(ui, |ui| {
                    for r in &regs {
                        if ui
                            .selectable_label(self.selected_register_id == Some(r.id), format!("{} · {}", r.name, role_label(r.role, lang)))
                            .clicked()
                        {
                            reg_change = Some(r.id);
                        }
                    }
                });
            }
        });
        if let Some(id) = reg_change {
            self.select_register(id);
            return;
        }
        let Some(reg) = self.selected_register_cloned() else {
            ui.label(RichText::new("Sin registros").color(palette.muted));
            return;
        };
        let readings = self.readings.clone();
        let pts = self.full_points(reg.id);
        let today = self.today;
        let last = readings.last().cloned();
        let last_day = pts.iter().rev().find(|p| p.consumption.is_some()).cloned();
        let (m_start, m_end) = month_range(today);
        let month_sum = sum_range(&pts, m_start, today);
        let forecast = period_forecast(&pts, m_start, m_end, today, 14);
        let week_start = today - Duration::days(6);
        let week_sum = sum_range(&pts, week_start, today);
        let tariff = self.db.get_tariff(meter.id).ok().flatten();
        let cycle = cycle_for_meter(&self.db, meter.id, today).ok().flatten();
        let month_cost = if tariff.is_some() {
            meter_cost_for_range(&self.db, meter.id, m_start, today).ok()
        } else {
            None
        };
        let cycle_cost = match (&tariff, cycle) {
            (Some(_), Some(c)) => meter_cost_for_range(&self.db, meter.id, c.start, today.min(c.last_day())).ok(),
            _ => None,
        };
        let unit = meter.kind.default_unit();
        let dec = meter.reading_decimals.max(0) as usize;

        // Status line.
        ui.add_space(4.0);
        let status = match &last {
            None => lang.t("Sin lecturas: añade la primera con 'Nueva lectura'.", "No readings yet: add the first with 'New reading'.").to_string(),
            Some(r) if r.reading_date < today => format!(
                "{} {} · {} {}",
                lang.t("Última lectura:", "Last reading:"),
                fmt_date(r.reading_date, lang),
                (today - r.reading_date).num_days().max(0),
                lang.t("día(s) sin registrar", "day(s) since last reading")
            ),
            Some(r) => format!(
                "{} {} · {}",
                lang.t("Última lectura:", "Last reading:"),
                fmt_date(r.reading_date, lang),
                lang.t("Lectura de hoy registrada", "Today's reading recorded")
            ),
        };
        ui.horizontal_wrapped(|ui| {
            let warn = last.as_ref().map(|r| r.reading_date < today).unwrap_or(true);
            ui.label(RichText::new(status).color(if warn { palette.warn } else { palette.ok }));
            ui.separator();
            ui.label(RichText::new(format!("{}: {}", lang.t("Registro", "Register"), reg.name)).color(palette.muted));
        });
        ui.add_space(8.0);

        // Stat cards.
        ui.horizontal_wrapped(|ui| {
            let last_day_val = match &last_day {
                Some(p) => format!("{} {}", fmt_num(p.consumption.unwrap_or(0.0), dec), unit),
                None => "—".to_string(),
            };
            let last_day_sub = match &last_day {
                Some(p) => format!("{}{}", fmt_date(p.date, lang), if p.consumption_estimated { " ~" } else { "" }),
                None => lang.t("requiere 2 lecturas", "needs 2 readings").to_string(),
            };
            stat_card(ui, &palette, lang.t("Último día", "Last day"), &last_day_val, &last_day_sub, palette.highlight);
            let week_val = if pts.iter().any(|p| p.consumption.is_some()) {
                format!("{} {}", fmt_num(week_sum.total, dec), unit)
            } else {
                "—".to_string()
            };
            let week_sub = if pts.iter().any(|p| p.consumption.is_some()) {
                format!("{} {}/{}", lang.t("prom", "avg"), fmt_num(week_sum.total / 7.0, 2), lang.t("día", "day"))
            } else {
                lang.t("sin consumo calculable", "no calculable usage").to_string()
            };
            stat_card(ui, &palette, lang.t("Últimos 7 días", "Last 7 days"), &week_val, &week_sub, palette.accent);
            let month_val = format!("{} {}", fmt_num(month_sum.total, dec), unit);
            let month_sub = match &forecast {
                Some(f) => format!("{}: {} {}", lang.t("proyectado", "projected"), fmt_num(f.projected, dec), unit),
                None => format!("{} – {}", m_start.format("%d %b"), today.format("%d %b")),
            };
            stat_card(ui, &palette, lang.t("Mes actual", "This month"), &month_val, &month_sub, palette.highlight);
            let cost_val = match cycle_cost.as_ref() {
                Some(c) => format!("${}", fmt_num(c.total, 2)),
                None => month_cost.as_ref().map(|c| format!("${}", fmt_num(c.total, 2))).unwrap_or_else(|| "—".into()),
            };
            let cost_sub = match (&cycle, &month_cost) {
                (Some(c), Some(m)) => format!("{} {} – {} · {} ${:.2}", lang.t("Ciclo", "Cycle"), c.start.format("%d %b"), c.last_day().format("%d %b"), lang.t("mes", "month"), m.total),
                (Some(c), None) => format!("{} {} – {}", lang.t("Ciclo", "Cycle"), c.start.format("%d %b"), c.last_day().format("%d %b")),
                _ => lang.t("Sin tarifa", "No tariff").to_string(),
            };
            stat_card(ui, &palette, lang.t("Ciclo actual", "Current cycle"), &cost_val, &cost_sub, palette.ok);
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button(lang.t("+ Nueva lectura", "+ New reading")).clicked() {
                self.open_new_reading();
            }
            if ui.button(lang.t("Abrir Fotos", "Open Photos")).clicked() {
                self.active_tab = Tab::Fotos;
            }
            if ui.button(lang.t("Editar tarifa", "Edit tariff")).clicked() {
                self.open_tariff_form();
            }
        });
        ui.add_space(8.0);

        // 7-day chart.
        let chart_start = today - Duration::days(6);
        let mut values: Vec<Option<f64>> = (0..7)
            .map(|i| {
                let d = chart_start + Duration::days(i);
                pts.iter().find(|p| p.date == d).and_then(|p| p.consumption)
            })
            .collect();
        let mut labels: Vec<String> = (0..7).map(|i| (chart_start + Duration::days(i)).format("%d %b").to_string()).collect();
        if values.iter().all(|v| v.is_none()) && pts.iter().any(|p| p.consumption.is_some()) {
            let avail: Vec<&DailyPoint> = pts.iter().filter(|p| p.consumption.is_some()).rev().take(7).collect();
            values = avail.iter().rev().map(|p| p.consumption).collect();
            labels = avail.iter().rev().map(|p| p.date.format("%d %b").to_string()).collect();
        }
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {}",
                        lang.t("Consumo diario · últimos 7 días", "Daily usage · last 7 days"),
                        reg.name,
                        unit
                    ))
                    .strong()
                    .color(palette.fg),
                );
                if values.iter().any(|v| v.is_some()) {
                    daily_bars(ui, &palette, &values, &labels, palette.kind_color(meter.kind), 190.0);
                } else {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(lang.t(
                                "Aún no hay consumo calculable. Necesitas al menos dos lecturas del registro.",
                                "No calculable usage yet. You need at least two readings for this register.",
                            ))
                            .color(palette.muted),
                        );
                    });
                    ui.add_space(30.0);
                }
            });
        ui.add_space(10.0);

        // Alerts and targets.
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(RichText::new(lang.t("Alertas y metas", "Alerts and targets")).strong().color(palette.accent));
                let mut lines = 0usize;
                let missing_dates: Vec<NaiveDate> = match last.as_ref().map(|r| r.reading_date) {
                    Some(d) if d < today => {
                        let mut v = Vec::new();
                        let mut x = d + Duration::days(1);
                        while x <= today {
                            v.push(x);
                            x += Duration::days(1);
                        }
                        v
                    }
                    _ => Vec::new(),
                };
                if readings.is_empty() {
                    lines += 1;
                    ui.label(RichText::new(format!("! {}", lang.t("Sin lecturas para este registro.", "No readings for this register."))).color(palette.warn));
                } else if !missing_dates.is_empty() {
                    lines += 1;
                    let heading = if lang == Lang::En {
                        format!("Missing {} reading date(s) in {}:", missing_dates.len(), reg.name)
                    } else {
                        format!("Faltan {} fecha(s) de lectura en {}:", missing_dates.len(), reg.name)
                    };
                    ui.label(RichText::new(heading).strong().color(palette.warn));
                    let shown = missing_dates.len().min(31);
                    ui.horizontal_wrapped(|ui| {
                        for (i, d) in missing_dates.iter().take(shown).enumerate() {
                            ui.label(RichText::new(format!("{}. {}", i + 1, fmt_date(*d, lang))).size(12.0).color(palette.warn));
                        }
                    });
                    if missing_dates.len() > shown {
                        let rest = missing_dates.len() - shown;
                        ui.label(
                            RichText::new(if lang == Lang::En {
                                format!("+ {} more missing date(s) (total {})", rest, missing_dates.len())
                            } else {
                                format!("+ {} fecha(s) más sin lectura (total {})", rest, missing_dates.len())
                            })
                            .size(11.0)
                            .color(palette.muted),
                        );
                    }
                }
                for a in detect_anomalies(&pts, AnomalyOptions::default()).into_iter().rev().take(2) {
                    lines += 1;
                    ui.label(
                        RichText::new(format!(
                            "^ {} {}: {} {} ({} {})",
                            lang.t("Salto el", "Spike on"),
                            fmt_date(a.date, lang),
                            fmt_num(a.value, dec),
                            unit,
                            lang.t("habitual", "usual"),
                            fmt_num(a.baseline_median, dec)
                        ))
                        .color(palette.warn),
                    );
                }
                for s in evaluate_targets(&self.db, today).unwrap_or_default().into_iter().filter(|s| s.meter_id == meter.id && s.state != TargetState::Ok).take(3) {
                    lines += 1;
                    let color = if s.state == TargetState::Exceeded { palette.err } else { palette.warn };
                    let mark = if s.state == TargetState::Exceeded { "x" } else { "!" };
                    ui.label(
                        RichText::new(format!("{} {}: {}% ({})", mark, s.target_label(), fmt_num(s.pct, 0), fmt_num(s.current, dec)))
                            .color(color),
                    );
                }
                if lines == 0 {
                    ui.label(RichText::new(lang.t("Sin alertas. Lecturas y metas en orden.", "No alerts. Readings and targets on track.")).color(palette.ok));
                }
            });
    }

    fn draw_resumen_group(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let today = self.today;
        let Some((kind, group)) = self.selected_group.clone() else { return };
        let meters = self.selected_group_meters();
        let group_name = group.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped"));
        let kind_label = match (kind, lang) {
            (MeterKind::Electricity, Lang::Es) => "Electricidad",
            (MeterKind::Electricity, Lang::En) => "Electricity",
            (MeterKind::Water, Lang::Es) => "Agua",
            (MeterKind::Water, Lang::En) => "Water",
        };
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(lang.t("Resumen del grupo", "Group summary")).size(20.0).strong().color(palette.accent));
                ui.label(RichText::new(format!("{} · {}", kind_label, group_name)).size(16.0).strong().color(palette.fg));
                ui.label(RichText::new(format!("{} {}", meters.len(), lang.t("medidor(es) · datos combinados", "meter(s) · combined data"))).color(palette.muted));
            });
            if meters.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new(lang.t("Sin medidores en este grupo.", "No meters in this group.")).color(palette.muted));
                return;
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    lang.t("Medidores", "Meters"),
                    meters.iter().map(|m| m.name.clone()).collect::<Vec<_>>().join(" · ")
                ))
                .size(11.0)
                .color(palette.muted),
            );
            let pts = self.group_points(&meters);
            let last_day = pts.iter().rev().find(|p| p.consumption.is_some()).cloned();
            let last_reading = meters
                .iter()
                .flat_map(|m| self.db.list_registers(m.id).unwrap_or_default())
                .flat_map(|r| self.db.list_readings(r.id).unwrap_or_default())
                .map(|r| r.reading_date)
                .max();
            let (m_start, m_end) = month_range(today);
            let month_sum = sum_range(&pts, m_start, today);
            let forecast = period_forecast(&pts, m_start, m_end, today, 14);
            let week_start = today - Duration::days(6);
            let week_sum = sum_range(&pts, week_start, today);
            let unit = kind.default_unit();
            let dec = match kind {
                MeterKind::Electricity => 1usize,
                MeterKind::Water => 3usize,
            };
            let status = match last_reading {
                None => lang.t("Sin lecturas para este grupo.", "No readings for this group.").to_string(),
                Some(d) => format!(
                    "{} {}",
                    lang.t("Última lectura del grupo:", "Latest reading in group:"),
                    fmt_date(d, lang)
                ),
            };
            ui.add_space(4.0);
            ui.label(RichText::new(status).color(if last_reading.is_none() { palette.warn } else { palette.muted }));
            ui.add_space(8.0);

            // Combined stat cards.
            let mut has_tariff = false;
            let mut month_cost = 0.0f64;
            let mut cycle_cost = 0.0f64;
            let mut cycle_usage = 0.0f64;
            let mut cycle_meters = 0usize;
            let mut cycle_label = String::new();
            for m in &meters {
                if self.db.get_tariff(m.id).ok().flatten().is_some() {
                    has_tariff = true;
                    month_cost += meter_cost_for_range(&self.db, m.id, m_start, today)
                        .map(|c| c.total)
                        .unwrap_or(0.0);
                    if let Ok(Some(c)) = cycle_for_meter(&self.db, m.id, today) {
                        if let Ok(cb) = meter_cost_for_range(&self.db, m.id, c.start, today.min(c.last_day())) {
                            cycle_cost += cb.total;
                            cycle_usage += cb.usage;
                            cycle_meters += 1;
                            if cycle_label.is_empty() {
                                cycle_label = format!("{} – {}", c.start.format("%d %b"), c.last_day().format("%d %b"));
                            }
                        }
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                let last_val = match &last_day {
                    Some(p) => format!("{} {}", fmt_num(p.consumption.unwrap_or(0.0), dec), unit),
                    None => "—".to_string(),
                };
                let last_sub = match &last_day {
                    Some(p) => format!("{}{}", fmt_date(p.date, lang), if p.consumption_estimated { " ~" } else { "" }),
                    None => lang.t("requiere 2 lecturas", "needs 2 readings").to_string(),
                };
                stat_card(ui, &palette, lang.t("Último día", "Last day"), &last_val, &last_sub, palette.highlight);
                let week_val = if pts.iter().any(|p| p.consumption.is_some()) {
                    format!("{} {}", fmt_num(week_sum.total, dec), unit)
                } else {
                    "—".to_string()
                };
                let week_sub = format!(
                    "{} {} {}/{} · {} {}",
                    lang.t("prom", "avg"),
                    fmt_num(week_sum.total / 7.0, 2),
                    lang.t("día", "day"),
                    lang.t("grupo", "group"),
                    meters.len(),
                    lang.t("med.", "meter(s)")
                );
                stat_card(ui, &palette, lang.t("Últimos 7 días", "Last 7 days"), &week_val, &week_sub, palette.accent);
                let month_val = format!("{} {}", fmt_num(month_sum.total, dec), unit);
                let month_sub = match &forecast {
                    Some(f) => format!("{}: {} {}", lang.t("proyectado", "projected"), fmt_num(f.projected, dec), unit),
                    None => format!("{} – {}", m_start.format("%d %b"), today.format("%d %b")),
                };
                stat_card(ui, &palette, lang.t("Mes actual", "This month"), &month_val, &month_sub, palette.highlight);
                let cost_val = if cycle_meters > 0 && cycle_usage > 0.0 {
                    format!("${}", fmt_num(cycle_cost, 2))
                } else if has_tariff {
                    format!("${}", fmt_num(month_cost, 2))
                } else {
                    "—".to_string()
                };
                let cost_sub = if cycle_meters > 0 {
                    format!(
                        "{} {} {} · {} {} · {}: ${:.2}",
                        fmt_num(cycle_usage, dec),
                        unit,
                        cycle_label,
                        lang.t("medidores con tarifa", "meter(s) with tariff"),
                        cycle_meters,
                        lang.t("mes", "month"),
                        month_cost
                    )
                } else {
                    lang.t("Sin tarifa", "No tariff").to_string()
                };
                stat_card(ui, &palette, lang.t("Ciclo actual", "Current cycle"), &cost_val, &cost_sub, palette.ok);
            });
            ui.add_space(8.0);

            // Combined 7-day chart.
            let chart_start = today - Duration::days(6);
            let mut values: Vec<Option<f64>> = (0..7)
                .map(|i| {
                    let d = chart_start + Duration::days(i);
                    pts.iter().find(|p| p.date == d).and_then(|p| p.consumption)
                })
                .collect();
            let mut labels: Vec<String> = (0..7).map(|i| (chart_start + Duration::days(i)).format("%d %b").to_string()).collect();
            if values.iter().all(|v| v.is_none()) && pts.iter().any(|p| p.consumption.is_some()) {
                let avail: Vec<&DailyPoint> = pts.iter().filter(|p| p.consumption.is_some()).rev().take(7).collect();
                values = avail.iter().rev().map(|p| p.consumption).collect();
                labels = avail.iter().rev().map(|p| p.date.format("%d %b").to_string()).collect();
            }
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} · {} · {} {}",
                            lang.t("Consumo diario combinado · últimos 7 días", "Combined daily usage · last 7 days"),
                            group_name,
                            meters.len(),
                            lang.t("medidores", "meters")
                        ))
                        .strong()
                        .color(palette.fg),
                    );
                    if values.iter().any(|v| v.is_some()) {
                        daily_bars(ui, &palette, &values, &labels, palette.kind_color(kind), 190.0);
                    } else {
                        ui.add_space(30.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(lang.t("Sin consumo calculable en este grupo todavía.", "No calculable usage in this group yet.")).color(palette.muted));
                        });
                        ui.add_space(30.0);
                    }
                });
            ui.add_space(10.0);

            // Combined alerts: missing dates per register, anomalies and targets.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Alertas y metas del grupo", "Group alerts and targets")).strong().color(palette.accent));
                    let mut lines = 0usize;
                    for m in &meters {
                        for r in self.db.list_registers(m.id).unwrap_or_default().into_iter().filter(|r| r.enabled) {
                            let readings = self.db.list_readings(r.id).unwrap_or_default();
                            match readings.last() {
                                None => {
                                    lines += 1;
                                    ui.label(RichText::new(format!("! {} · {}: {}", m.name, r.name, lang.t("sin lecturas para este registro.", "no readings for this register."))).color(palette.warn));
                                }
                                Some(last) if last.reading_date < today => {
                                    let mut missing = Vec::new();
                                    let mut x = last.reading_date + Duration::days(1);
                                    while x <= today {
                                        missing.push(x);
                                        x += Duration::days(1);
                                    }
                                    lines += 1;
                                    let heading = format!(
                                        "! {} · {} — {} {} {}",
                                        m.name,
                                        r.name,
                                        lang.t("Faltan", "Missing"),
                                        missing.len(),
                                        lang.t("fecha(s) de lectura:", "reading date(s):")
                                    );
                                    ui.label(RichText::new(heading).strong().color(palette.warn));
                                    let shown = missing.len().min(31);
                                    ui.horizontal_wrapped(|ui| {
                                        for (i, d) in missing.iter().take(shown).enumerate() {
                                            ui.label(RichText::new(format!("{}. {}", i + 1, fmt_date(*d, lang))).size(12.0).color(palette.warn));
                                        }
                                    });
                                    if missing.len() > shown {
                                        ui.label(
                                            RichText::new(format!(
                                                "+ {} {} (total {})",
                                                missing.len() - shown,
                                                lang.t("fecha(s) más sin lectura", "more missing date(s)"),
                                                missing.len()
                                            ))
                                            .size(11.0)
                                            .color(palette.muted),
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    for a in detect_anomalies(&pts, AnomalyOptions::default()).into_iter().rev().take(2) {
                        lines += 1;
                        ui.label(
                            RichText::new(format!(
                                "^ {} {}: {} {} ({} {})",
                                lang.t("Salto el", "Spike on"),
                                fmt_date(a.date, lang),
                                fmt_num(a.value, dec),
                                unit,
                                lang.t("habitual", "usual"),
                                fmt_num(a.baseline_median, dec)
                            ))
                            .color(palette.warn),
                        );
                    }
                    let ids: Vec<i64> = meters.iter().map(|m| m.id).collect();
                    for s in evaluate_targets(&self.db, today).unwrap_or_default().into_iter().filter(|s| ids.contains(&s.meter_id) && s.state != TargetState::Ok).take(4) {
                        lines += 1;
                        let color = if s.state == TargetState::Exceeded { palette.err } else { palette.warn };
                        let mark = if s.state == TargetState::Exceeded { "x" } else { "!" };
                        ui.label(
                            RichText::new(format!("{} {}: {}% ({})", mark, s.target_label(), fmt_num(s.pct, 0), fmt_num(s.current, dec)))
                                .color(color),
                        );
                    }
                    if !has_tariff {
                        lines += 1;
                        ui.label(RichText::new(lang.t("Sin tarifa configurada para los medidores del grupo.", "No tariff configured for the meters in this group.")).color(palette.warn));
                    }
                    if lines == 0 {
                        ui.label(RichText::new(lang.t("Sin alertas. Lecturas y metas del grupo en orden.", "No alerts. Group readings and targets on track.")).color(palette.ok));
                    }
                });
        });
    }

    // ------------------------------------------------------------ Gráficas

    fn draw_graficas(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        if let Some((gkind, group)) = self.selected_group.clone() {
            let meters = self.selected_group_meters();
            let group_label = format!(
                "{} · {}",
                match (gkind, lang) {
                    (MeterKind::Electricity, Lang::Es) => "Electricidad",
                    (MeterKind::Electricity, Lang::En) => "Electricity",
                    (MeterKind::Water, Lang::Es) => "Agua",
                    (MeterKind::Water, Lang::En) => "Water",
                },
                group.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped"))
            );
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(lang.t("Gráficas", "Charts")).size(20.0).strong().color(palette.accent));
                ui.label(RichText::new(format!("{}: {}", lang.t("Grupo", "Group"), group_label)).strong().color(palette.fg));
                ui.label(RichText::new(format!("{} {}", meters.len(), lang.t("medidor(es) · datos combinados", "meter(s) · combined data"))).color(palette.muted));
                ui.separator();
                for g in [Granularity::Day, Granularity::Week, Granularity::Month] {
                    let label = match (g, lang) {
                        (Granularity::Day, Lang::Es) => "Día",
                        (Granularity::Day, Lang::En) => "Day",
                        (Granularity::Week, Lang::Es) => "Semana",
                        (Granularity::Week, Lang::En) => "Week",
                        (Granularity::Month, Lang::Es) => "Mes",
                        (Granularity::Month, Lang::En) => "Month",
                    };
                    if ui.selectable_label(self.gran == g, label).clicked() {
                        self.gran = g;
                    }
                }
                ui.separator();
                if ui.selectable_label(!self.chart_bars, lang.t("Líneas", "Lines")).clicked() {
                    self.chart_bars = false;
                }
                if ui.selectable_label(self.chart_bars, lang.t("Barras", "Bars")).clicked() {
                    self.chart_bars = true;
                }
            });
            let pts = self.group_points(&meters);
            let mut dates: Vec<NaiveDate> = Vec::new();
            let mut values: Vec<Option<f64>> = Vec::new();
            if self.gran == Granularity::Day {
                let start = pts.len().saturating_sub(90);
                for p in &pts[start..] {
                    dates.push(p.date);
                    values.push(p.consumption);
                }
            } else {
                let buckets = aggregate(&pts, self.gran);
                for b in buckets.iter().rev().take(60).rev() {
                    dates.push(b.start);
                    values.push(Some(b.value));
                }
            }
            let total: f64 = values.iter().filter_map(|v| *v).sum();
            let any = values.iter().any(|v| v.is_some());
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} {} {} · {} {}",
                    lang.t("Total combinado visible:", "Combined visible total:"),
                    fmt_num(total, 2),
                    gkind.default_unit(),
                    lang.t("puntos", "points"),
                    dates.len()
                ))
                .color(palette.muted),
            );
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    if any {
                        history_chart(ui, &palette, &dates, &values, self.chart_bars, palette.kind_color(gkind), 330.0);
                    } else {
                        ui.add_space(60.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(lang.t("Sin consumo calculable para este grupo.", "No calculable usage for this group.")).color(palette.muted));
                        });
                        ui.add_space(60.0);
                    }
                });
            ui.add_space(8.0);
            ui.label(
                RichText::new(lang.t(
                    "Consumo diario sumado de todos los medidores del grupo. Cambia entre Día / Semana / Mes y Líneas / Barras.",
                    "Daily usage summed across every meter in the group. Switch between Day / Week / Month and Lines / Bars.",
                ))
                .size(11.0)
                .color(palette.muted),
            );
            return;
        }
        let Some(meter) = self.selected_meter_cloned() else {
            ui.label(lang.t("Selecciona un medidor.", "Select a meter."));
            return;
        };
        let regs = self.registers.clone();
        let mut reg_change: Option<i64> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Gráficas", "Charts")).size(20.0).strong().color(palette.accent));
            ui.label(RichText::new(&meter.name).color(palette.fg));
            if regs.len() > 1 {
                let current = self.selected_register_cloned().map(|r| r.name).unwrap_or_default();
                ComboBox::from_id_salt("graficas_register").selected_text(current).show_ui(ui, |ui| {
                    for r in &regs {
                        if ui.selectable_label(self.selected_register_id == Some(r.id), format!("{} · {}", r.name, role_label(r.role, lang))).clicked() {
                            reg_change = Some(r.id);
                        }
                    }
                });
            }
            ui.separator();
            for g in [Granularity::Day, Granularity::Week, Granularity::Month] {
                let label = match (g, lang) {
                    (Granularity::Day, Lang::Es) => "Día",
                    (Granularity::Day, Lang::En) => "Day",
                    (Granularity::Week, Lang::Es) => "Semana",
                    (Granularity::Week, Lang::En) => "Week",
                    (Granularity::Month, Lang::Es) => "Mes",
                    (Granularity::Month, Lang::En) => "Month",
                };
                if ui.selectable_label(self.gran == g, label).clicked() {
                    self.gran = g;
                }
            }
            ui.separator();
            if ui.selectable_label(!self.chart_bars, lang.t("Líneas", "Lines")).clicked() {
                self.chart_bars = false;
            }
            if ui.selectable_label(self.chart_bars, lang.t("Barras", "Bars")).clicked() {
                self.chart_bars = true;
            }
        });
        if let Some(id) = reg_change {
            self.select_register(id);
            return;
        }
        let Some(reg) = self.selected_register_cloned() else { return };
        let pts = self.full_points(reg.id);
        let mut dates: Vec<NaiveDate> = Vec::new();
        let mut values: Vec<Option<f64>> = Vec::new();
        if self.gran == Granularity::Day {
            let start = pts.len().saturating_sub(90);
            for p in &pts[start..] {
                dates.push(p.date);
                values.push(p.consumption);
            }
        } else {
            let buckets = aggregate(&pts, self.gran);
            for b in buckets.iter().rev().take(60).rev() {
                dates.push(b.start);
                values.push(Some(b.value));
            }
        }
        let total: f64 = values.iter().filter_map(|v| *v).sum();
        let any = values.iter().any(|v| v.is_some());
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{} {} {} · {} {} · {} {}",
                lang.t("Total visible:", "Visible total:"),
                fmt_num(total, 2),
                meter.kind.default_unit(),
                lang.t("puntos", "points"),
                dates.len(),
                lang.t("registro", "register"),
                reg.name
            ))
            .color(palette.muted),
        );
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(10.0)
            .show(ui, |ui| {
                if any {
                    history_chart(ui, &palette, &dates, &values, self.chart_bars, palette.kind_color(meter.kind), 330.0);
                } else {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(lang.t("Sin consumo calculable para este registro.", "No calculable usage for this register.")).color(palette.muted));
                    });
                    ui.add_space(60.0);
                }
            });
        ui.add_space(8.0);
        ui.label(
            RichText::new(lang.t(
                "Pasa el cursor sobre la gráfica para ver la fecha y el valor. Cambia entre Día / Semana / Mes y Líneas / Barras.",
                "Hover the chart to read the date and value. Switch between Day / Week / Month and Lines / Bars.",
            ))
            .size(11.0)
            .color(palette.muted),
        );
    }

    // ------------------------------------------------------------ Hojas

    fn draw_hojas(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let meters = self.meters.clone();
        if meters.is_empty() {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(lang.t("Aún no hay medidores.", "No meters yet.")).color(palette.muted));
                if ui.button(lang.t("+ Nuevo medidor", "+ New meter")).clicked() {
                    self.open_new_meter_form();
                }
            });
            return;
        }
        let current_id = self
            .selected_meter_id
            .filter(|id| meters.iter().any(|m| m.id == *id))
            .or_else(|| meters.first().map(|m| m.id));
        let Some(meter) = meters.iter().find(|m| Some(m.id) == current_id).cloned() else { return };
        let regs = self.registers.clone();
        let readings = self.readings.clone();
        let selected_reg = self.selected_register_cloned();
        let mut meter_change: Option<i64> = None;
        let mut reg_change: Option<i64> = None;
        let mut edit_meter = false;
        let mut edit_register = false;
        let mut new_register = false;
        let mut new_reading = false;
        let mut edit_reading: Option<Reading> = None;
        let mut del_reading: Option<Reading> = None;

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Hojas", "Sheets")).size(20.0).strong().color(palette.accent));
            ui.separator();
            ui.label(lang.t("Medidor", "Meter"));
            ComboBox::from_id_salt("sheet_meter")
                .selected_text(&meter.name)
                .show_ui(ui, |ui| {
                    for m in &meters {
                        if ui.selectable_label(m.id == meter.id, format!("{} · {}", m.name, m.kind.label())).clicked() {
                            meter_change = Some(m.id);
                        }
                    }
                });
            if regs.len() > 1 {
                ComboBox::from_id_salt("sheet_register")
                    .selected_text(selected_reg.as_ref().map(|r| r.name.clone()).unwrap_or_default())
                    .show_ui(ui, |ui| {
                        for r in &regs {
                            if ui.selectable_label(selected_reg.as_ref().map(|x| x.id) == Some(r.id), format!("{} · {}", r.name, role_label(r.role, lang))).clicked() {
                                reg_change = Some(r.id);
                            }
                        }
                    });
            }
            if ui.button(lang.t("Editar medidor", "Edit meter")).clicked() {
                edit_meter = true;
            }
            if ui.button(lang.t("＋ Nueva lectura", "＋ New reading")).clicked() {
                new_reading = true;
            }
            if ui.button(lang.t("＋ Nuevo registro", "＋ New register")).clicked() {
                new_register = true;
            }
            if let Some(r) = &selected_reg {
                if ui.button(lang.t("Editar registro", "Edit register")).clicked() {
                    edit_register = true;
                    let _ = r;
                }
            }
        });
        if let Some(id) = meter_change {
            self.select_meter(id);
            return;
        }
        if let Some(id) = reg_change {
            self.select_register(id);
            return;
        }
        ui.label(
            RichText::new(lang.t(
                "Hoja de cálculo: toca una celda para editarla. Las columnas de medidor/grupo/serie abren el medidor; Registro abre el registro; Fecha/Valor/Nota editan esa lectura. Cada cambio se guarda al instante.",
                "Spreadsheet: click a cell to edit it. Meter/group/serial cells open the meter; Register opens the register; Date/Value/Note edit that reading. Every change saves immediately.",
            ))
            .size(11.0)
            .color(palette.muted),
        );
        ui.add_space(6.0);
        let cell = |ui: &mut Ui, text: &str, width: f32| -> bool {
            ui.add_sized(
                [width, 26.0],
                egui::Button::new(RichText::new(if text.is_empty() { " " } else { text }).size(11.0).monospace())
                    .fill(palette.panel2)
                    .stroke(Stroke::new(0.5_f32, palette.border))
                    .corner_radius(2.0),
            )
            .clicked()
        };
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    egui::Grid::new("sheets_grid").striped(false).num_columns(9).spacing([3.0, 3.0]).show(ui, |ui| {
                        for h in [
                            lang.t("Medidor", "Meter"),
                            lang.t("Tipo", "Kind"),
                            lang.t("Grupo", "Group"),
                            lang.t("Serie", "Serial"),
                            lang.t("Registro", "Register"),
                            lang.t("Fecha", "Date"),
                            lang.t("Valor", "Value"),
                            lang.t("Nota", "Note"),
                            lang.t("Acciones", "Actions"),
                        ] {
                            ui.label(RichText::new(h).strong().color(palette.accent));
                        }
                        ui.end_row();
                        let mut sorted = readings.clone();
                        sorted.sort_by_key(|r| r.reading_date);
                        if sorted.is_empty() {
                            ui.label(RichText::new(format!("{} · {}", meter.name, meter.kind.label())).size(11.0));
                            ui.label(RichText::new(type_label(&meter.meter_type, lang)).size(11.0));
                            ui.label(RichText::new(meter.location.clone().unwrap_or_else(|| lang.t("Sin grupo", "Ungrouped").to_string())).size(11.0));
                            ui.label(RichText::new(meter.serial.clone().unwrap_or_else(|| "—".into())).size(11.0));
                            ui.label(RichText::new(selected_reg.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| "—".into())).size(11.0));
                            ui.label(RichText::new(lang.t("Sin lecturas todavía", "No readings yet")).color(palette.muted).size(11.0));
                            ui.label("");
                            ui.label("");
                            if ui.small_button(lang.t("＋ Lectura", "＋ Reading")).clicked() {
                                new_reading = true;
                            }
                            ui.end_row();
                        }
                        for r in &sorted {
                            let group_label = meter.location.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| lang.t("Sin grupo", "Ungrouped").to_string());
                            let type_txt = type_label(&meter.meter_type, lang);
                            if cell(ui, &meter.name, 130.0) { edit_meter = true; }
                            if cell(ui, &type_txt, 80.0) { edit_meter = true; }
                            if cell(ui, &group_label, 90.0) { edit_meter = true; }
                            if cell(ui, meter.serial.as_deref().unwrap_or("—"), 95.0) { edit_meter = true; }
                            if cell(ui, selected_reg.as_ref().map(|x| x.name.as_str()).unwrap_or("—"), 90.0) { edit_register = true; }
                            if cell(ui, &fmt_date(r.reading_date, lang), 95.0) { edit_reading = Some(r.clone()); }
                            if cell(ui, &format!("{} {}", fmt_num(r.value, meter.reading_decimals.max(0) as usize), meter.kind.default_unit()), 90.0) { edit_reading = Some(r.clone()); }
                            if cell(ui, r.note.as_deref().unwrap_or("—"), 140.0) { edit_reading = Some(r.clone()); }
                            ui.horizontal(|ui| {
                                if ui.small_button(lang.t("Editar", "Edit")).clicked() {
                                    edit_reading = Some(r.clone());
                                }
                                if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                                    del_reading = Some(r.clone());
                                }
                            });
                            ui.end_row();
                        }
                    });
                });
            });
        if !self.readings.is_empty() {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{} · {} {}",
                    lang.t("Filas", "Rows"),
                    readings.len(),
                    lang.t("lecturas (ordenadas por fecha)", "readings (sorted by date)")
                ))
                .size(11.0)
                .color(palette.muted),
            );
        }
        if edit_meter {
            self.open_edit_meter_form(&meter);
        } else if edit_register {
            if let Some(r) = &selected_reg {
                self.open_edit_register_form(r);
            } else {
                self.toast_warn("Selecciona un registro");
            }
        } else if new_register {
            self.open_new_register_form();
        } else if new_reading {
            self.open_new_reading();
        } else if let Some(r) = edit_reading {
            self.open_edit_reading(&r);
        } else if let Some(r) = del_reading {
            self.pending_confirm = Some(ConfirmState {
                title: lang.t("Borrar lectura", "Delete reading").into(),
                message: format!(
                    "{}: {} · {} {} ({})?",
                    selected_reg.as_ref().map(|x| x.name.clone()).unwrap_or_default(),
                    fmt_date(r.reading_date, lang),
                    fmt_num(r.value, meter.reading_decimals.max(0) as usize),
                    meter.kind.default_unit(),
                    lang.t("esta acción no se puede deshacer", "this cannot be undone")
                ),
                action: PendingConfirm::DeleteReading(r.id),
            });
        }
    }

    // ------------------------------------------------------------ Historial

    fn draw_historial(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let Some(meter) = self.selected_meter_cloned() else {
            ui.label(lang.t("Selecciona un medidor.", "Select a meter."));
            return;
        };
        let regs = self.registers.clone();
        let mut reg_change: Option<i64> = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Historial de lecturas", "Reading history")).size(20.0).strong().color(palette.accent));
            ui.label(RichText::new(&meter.name).color(palette.fg));
            if regs.len() > 1 {
                let current = self.selected_register_cloned().map(|r| r.name).unwrap_or_default();
                ComboBox::from_id_salt("hist_register").selected_text(current).show_ui(ui, |ui| {
                    for r in &regs {
                        if ui.selectable_label(self.selected_register_id == Some(r.id), format!("{} · {}", r.name, role_label(r.role, lang))).clicked() {
                            reg_change = Some(r.id);
                        }
                    }
                });
            }
            if ui.button(lang.t("+ Nueva lectura", "+ New reading")).clicked() {
                self.open_new_reading();
            }
        });
        if let Some(id) = reg_change {
            self.select_register(id);
            return;
        }
        let Some(reg) = self.selected_register_cloned() else { return };
        let readings = self.readings.clone();
        let photos = self.photos.clone();
        let mut edit_id: Option<i64> = None;
        let mut del_id: Option<i64> = None;
        if readings.is_empty() {
            ui.add_space(20.0);
            ui.label(RichText::new(lang.t("Sin lecturas todavía. Usa 'Nueva lectura' o el flujo de Fotos.", "No readings yet. Use 'New reading' or the Photos flow.")).color(palette.muted));
            return;
        }
        ui.add_space(6.0);
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("history_grid")
                        .striped(true)
                        .num_columns(7)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            for h in [
                                lang.t("Fecha", "Date"),
                                lang.t("Valor", "Value"),
                                lang.t("Consumo", "Usage"),
                                lang.t("Fuente", "Source"),
                                lang.t("Nota", "Note"),
                                lang.t("Foto", "Photo"),
                                lang.t("Acciones", "Actions"),
                            ] {
                                ui.label(RichText::new(h).strong().color(palette.accent));
                            }
                            ui.end_row();
                            for (idx, r) in readings.iter().enumerate().rev() {
                                ui.label(fmt_date(r.reading_date, lang));
                                ui.label(format!(
                                    "{} {}",
                                    fmt_num(r.value, meter.reading_decimals.max(0) as usize),
                                    meter.kind.default_unit()
                                ));
                                let usage = if idx > 0 {
                                    let d = r.value - readings[idx - 1].value;
                                    format!("{} {}", fmt_num(d, meter.reading_decimals.max(0) as usize), meter.kind.default_unit())
                                } else {
                                    "—".into()
                                };
                                ui.label(usage);
                                ui.label(r.source.label());
                                ui.label(r.note.as_deref().unwrap_or(""));
                                let photo_name = r
                                    .photo_id
                                    .and_then(|pid| photos.iter().find(|p| p.id == pid))
                                    .map(|p| p.original_name.clone())
                                    .unwrap_or_else(|| "—".into());
                                ui.label(RichText::new(photo_name).size(11.0).color(palette.muted));
                                ui.horizontal(|ui| {
                                    if ui.small_button(lang.t("Editar", "Edit")).clicked() {
                                        edit_id = Some(r.id);
                                    }
                                    if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                                        del_id = Some(r.id);
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
            });
        ui.add_space(6.0);
        ui.label(
            RichText::new(lang.t(
                "Edita fecha, valor o nota con 'Editar'; los cambios se guardan al instante y crean un respaldo.",
                "Edit date, value or note with 'Edit'; changes save immediately and create a backup.",
            ))
            .size(11.0)
            .color(palette.muted),
        );
        if let Some(id) = edit_id {
            if let Some(r) = readings.iter().find(|r| r.id == id) {
                self.open_edit_reading(r);
            }
        }
        if let Some(id) = del_id {
            if let Some(r) = readings.iter().find(|r| r.id == id) {
                self.pending_confirm = Some(ConfirmState {
                    title: lang.t("Borrar lectura", "Delete reading").into(),
                    message: format!(
                        "{}: {} · {} {} ({})?",
                        reg.name,
                        fmt_date(r.reading_date, lang),
                        fmt_num(r.value, meter.reading_decimals.max(0) as usize),
                        meter.kind.default_unit(),
                        lang.t("esta acción no se puede deshacer", "this cannot be undone")
                    ),
                    action: PendingConfirm::DeleteReading(id),
                });
            }
        }
    }

    // ------------------------------------------------------------ Medidores

    fn draw_medidores(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let Some(meter) = self.selected_meter_cloned() else {
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(lang.t("Aún no hay medidores.", "No meters yet.")).color(palette.muted));
                if ui.button(lang.t("+ Nuevo medidor", "+ New meter")).clicked() {
                    self.open_new_meter_form();
                }
            });
            return;
        };
        let regs = self.registers.clone();
        let mut edit_meter = false;
        let mut delete_meter = false;
        let mut new_meter = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Medidor", "Meter")).size(20.0).strong().color(palette.accent));
            if ui.button(lang.t("Editar medidor", "Edit meter")).clicked() {
                edit_meter = true;
            }
            if ui.button(lang.t("Borrar medidor", "Delete meter")).clicked() {
                delete_meter = true;
            }
            if ui.button(lang.t("+ Nuevo medidor", "+ New meter")).clicked() {
                new_meter = true;
            }
        });
        ui.add_space(6.0);
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(12.0)
            .show(ui, |ui| {
                egui::Grid::new("meter_detail").num_columns(2).spacing([20.0, 6.0]).show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Nombre", "Name")).color(palette.muted));
                    ui.label(RichText::new(&meter.name).strong().color(palette.fg));
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Tipo", "Kind")).color(palette.muted));
                    ui.horizontal(|ui| {
                        paint_dot(ui, palette.kind_color(meter.kind), 12.0);
                        ui.label(meter.kind.label());
                    });
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Serie", "Serial")).color(palette.muted));
                    ui.label(meter.serial.as_deref().unwrap_or("—"));
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Grupo", "Group")).color(palette.muted));
                    ui.label(meter.location.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped")));
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Modelo de medidor", "Meter type")).color(palette.muted));
                    ui.label(type_label(&meter.meter_type, lang));
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Decimales", "Decimals")).color(palette.muted));
                    ui.label(meter.reading_decimals.to_string());
                    ui.end_row();
                    ui.label(RichText::new(lang.t("Notas", "Notes")).color(palette.muted));
                    ui.label(meter.notes.as_deref().unwrap_or("—"));
                    ui.end_row();
                });
            });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(lang.t("Registros", "Registers")).size(16.0).strong().color(palette.accent));
            if ui.button(lang.t("+ Nuevo registro", "+ New register")).clicked() {
                self.open_new_register_form();
            }
        });
        let mut edit_reg: Option<Register> = None;
        let mut del_reg: Option<i64> = None;
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(8.0)
            .show(ui, |ui| {
                egui::Grid::new("registers_grid").striped(true).num_columns(4).spacing([16.0, 6.0]).show(ui, |ui| {
                    for h in [
                        lang.t("Registro", "Register"),
                        lang.t("Rol", "Role"),
                        lang.t("Habilitado", "Enabled"),
                        lang.t("Acciones", "Actions"),
                    ] {
                        ui.label(RichText::new(h).strong().color(palette.accent));
                    }
                    ui.end_row();
                    for r in &regs {
                        ui.label(&r.name);
                        ui.label(role_label(r.role, lang));
                        ui.label(if r.enabled { lang.t("Sí", "Yes") } else { lang.t("No", "No") });
                        ui.horizontal(|ui| {
                            if ui.small_button(lang.t("Editar", "Edit")).clicked() {
                                edit_reg = Some(r.clone());
                            }
                            if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                                del_reg = Some(r.id);
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        if edit_meter {
            self.open_edit_meter_form(&meter);
        }
        if new_meter {
            self.open_new_meter_form();
        }
        if delete_meter {
            self.pending_confirm = Some(ConfirmState {
                title: lang.t("Borrar medidor", "Delete meter").into(),
                message: format!(
                    "¿Borrar '{}' con todos sus registros, lecturas, tarifa y metas? Los respaldos anteriores se conservan.",
                    meter.name
                ),
                action: PendingConfirm::DeleteMeter(meter.id),
            });
        }
        if let Some(r) = edit_reg {
            self.open_edit_register_form(&r);
        }
        if let Some(id) = del_reg {
            if regs.len() <= 1 {
                self.toast_warn("Un medidor debe conservar al menos un registro");
            } else if let Some(r) = regs.iter().find(|r| r.id == id) {
                self.pending_confirm = Some(ConfirmState {
                    title: lang.t("Borrar registro", "Delete register").into(),
                    message: format!("¿Borrar el registro '{}' y sus lecturas? Esta acción no se puede deshacer.", r.name),
                    action: PendingConfirm::DeleteRegister(id),
                });
            }
        }
        ui.add_space(14.0);
        ui.label(RichText::new(lang.t("Grupos / ubicaciones", "Groups / locations")).size(16.0).strong().color(palette.accent));
        ui.add_space(4.0);
        let mut add_group: Option<(MeterKind, String)> = None;
        let mut del_group: Option<(MeterKind, String)> = None;
        let mut ng_e = std::mem::take(&mut self.new_group_elec);
        let mut ng_w = std::mem::take(&mut self.new_group_water);
        ui.columns(2, |cols| {
            for (col_idx, kind) in [MeterKind::Electricity, MeterKind::Water].into_iter().enumerate() {
                let ui = &mut cols[col_idx];
                Frame::new()
                    .fill(palette.panel)
                    .stroke(Stroke::new(1.0_f32, palette.border))
                    .corner_radius(8)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            paint_dot(ui, palette.kind_color(kind), 14.0);
                            ui.label(RichText::new(kind.label()).strong().color(palette.fg));
                        });
                        let groups = if kind == MeterKind::Electricity {
                            self.groups_electricity.clone()
                        } else {
                            self.groups_water.clone()
                        };
                        for g in &groups {
                            let count = self.meters.iter().filter(|m| m.kind == kind && m.location.as_deref().map(|l| l.eq_ignore_ascii_case(g)).unwrap_or(false)).count();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{} ({})", g, count)).color(palette.fg));
                                if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                                    del_group = Some((kind, g.clone()));
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            let input = if kind == MeterKind::Electricity { &mut ng_e } else { &mut ng_w };
                            ui.add(egui::TextEdit::singleline(input).desired_width(130.0).hint_text(lang.t("Nuevo grupo", "New group")));
                            if ui.button(lang.t("Añadir", "Add")).clicked() && !input.trim().is_empty() {
                                add_group = Some((kind, input.trim().to_string()));
                                input.clear();
                            }
                        });
                    });
            }
        });
        self.new_group_elec = ng_e;
        self.new_group_water = ng_w;
        if let Some((kind, name)) = add_group {
            self.add_group_action(kind, &name);
        }
        if let Some((kind, name)) = del_group {
            self.pending_confirm = Some(ConfirmState {
                title: lang.t("Borrar grupo", "Delete group").into(),
                message: format!(
                    "¿Borrar el grupo '{}' de {}? Los medidores de ese grupo quedarán en Sin grupo.",
                    name,
                    kind.label()
                ),
                action: PendingConfirm::DeleteGroup(kind, name),
            });
        }
    }

    // ------------------------------------------------------------ Costos

    fn draw_costos(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let Some(meter) = self.selected_meter_cloned() else {
            ui.label(lang.t("Selecciona un medidor.", "Select a meter."));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Costos", "Costs")).size(20.0).strong().color(palette.accent));
            ui.label(RichText::new(&meter.name).color(palette.fg));
            if ui.button(lang.t("Editar tarifa", "Edit tariff")).clicked() {
                self.open_tariff_form();
            }
        });
        let today = self.today;
        let tariff = self.db.get_tariff(meter.id).ok().flatten();
        let cycle = cycle_for_meter(&self.db, meter.id, today).ok().flatten();
        if let Some(t) = &tariff {
            if let Some(c) = cycle {
                let end = today.min(c.last_day());
                match meter_cost_for_range(&self.db, meter.id, c.start, end) {
                    Ok(cost) => {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "{}: {} – {} · {} {}",
                                lang.t("Ciclo actual", "Current cycle"),
                                fmt_date(c.start, lang),
                                fmt_date(c.last_day(), lang),
                                lang.t("moneda", "currency"),
                                t.currency
                            ))
                            .color(palette.muted),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            stat_card(ui, &palette, lang.t("Consumo", "Usage"), &format!("{} {}", fmt_num(cost.usage, 2), meter.kind.default_unit()), "", palette.highlight);
                            stat_card(ui, &palette, lang.t("Energía", "Energy"), &format!("${}", fmt_num(cost.energy, 2)), "", palette.fg);
                            stat_card(ui, &palette, "IVA", &format!("${}", fmt_num(cost.tax, 2)), "", palette.fg);
                            stat_card(ui, &palette, lang.t("Cargo fijo", "Fixed charge"), &format!("${}", fmt_num(cost.fixed, 2)), "", palette.fg);
                            stat_card(ui, &palette, lang.t("Crédito exportación", "Export credit"), &format!("${}", fmt_num(cost.credit, 2)), "", palette.ok);
                            stat_card(ui, &palette, "Total", &format!("${}", fmt_num(cost.total, 2)), "", palette.accent);
                        });
                        ui.add_space(10.0);
                    }
                    Err(e) => {
                        ui.label(RichText::new(format!("No se pudo calcular el costo: {e}")).color(palette.err));
                    }
                }
            }
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Tarifa", "Tariff")).strong().color(palette.accent));
                    egui::Grid::new("tariff_grid").num_columns(2).spacing([18.0, 5.0]).show(ui, |ui| {
                        ui.label(RichText::new(lang.t("Nombre", "Name")).color(palette.muted));
                        ui.label(&t.name);
                        ui.end_row();
                        ui.label(RichText::new(lang.t("Tipo", "Kind")).color(palette.muted));
                        ui.label(match t.kind {
                            TariffKind::Block => lang.t("Por bloques", "Block"),
                            TariffKind::Flat => lang.t("Plana", "Flat"),
                        });
                        ui.end_row();
                        ui.label(RichText::new(lang.t("Moneda", "Currency")).color(palette.muted));
                        ui.label(&t.currency);
                        ui.end_row();
                        ui.label("IVA %");
                        ui.label(fmt_num(t.tax_pct, 2));
                        ui.end_row();
                        ui.label(RichText::new(lang.t("Cargo fijo", "Fixed charge")).color(palette.muted));
                        ui.label(fmt_num(t.fixed_charge, 2));
                        ui.end_row();
                        if let Some(p) = t.flat_price {
                            ui.label(RichText::new(lang.t("Precio plano", "Flat price")).color(palette.muted));
                            ui.label(fmt_num(p, 4));
                            ui.end_row();
                        }
                        if let Some(p) = t.feed_in_price {
                            ui.label(RichText::new(lang.t("Crédito exportación", "Feed-in credit")).color(palette.muted));
                            ui.label(fmt_num(p, 4));
                            ui.end_row();
                        }
                        ui.label(RichText::new(lang.t("Inicio de ciclo", "Cycle anchor")).color(palette.muted));
                        ui.label(fmt_date(t.cycle_anchor, lang));
                        ui.end_row();
                        ui.label(RichText::new(lang.t("Días del ciclo", "Cycle days")).color(palette.muted));
                        ui.label(t.cycle_days.to_string());
                        ui.end_row();
                    });
                    if !t.blocks.is_empty() {
                        ui.add_space(6.0);
                        egui::Grid::new("blocks_grid").striped(true).num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
                            ui.label(RichText::new(lang.t("Hasta (acumulado)", "Up to (cumulative)")).strong().color(palette.accent));
                            ui.label(RichText::new(lang.t("Precio", "Price")).strong().color(palette.accent));
                            ui.end_row();
                            for b in &t.blocks {
                                ui.label(b.up_to.map(|v| fmt_num(v, 2)).unwrap_or_else(|| lang.t("Ilimitado", "Unlimited").into()));
                                ui.label(fmt_num(b.price, 4));
                                ui.end_row();
                            }
                        });
                    }
                });
        } else {
            ui.add_space(12.0);
            ui.label(RichText::new(lang.t("Este medidor no tiene tarifa.", "This meter has no tariff.")).color(palette.warn));
            if ui.button(lang.t("Crear tarifa", "Create tariff")).clicked() {
                self.open_tariff_form();
            }
        }
        ui.add_space(12.0);
        ui.label(RichText::new(lang.t("Periodos facturados", "Billed periods")).size(16.0).strong().color(palette.accent));
        let periods = self.db.list_billing_periods(meter.id).unwrap_or_default();
        let mut del_period: Option<i64> = None;
        if periods.is_empty() {
            ui.label(RichText::new(lang.t("Sin periodos explícitos: se usa el ciclo fijo de la tarifa.", "No explicit periods: the fixed tariff cycle is used.")).color(palette.muted));
        } else {
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    egui::Grid::new("periods_grid").striped(true).num_columns(4).spacing([14.0, 5.0]).show(ui, |ui| {
                        for h in [lang.t("Inicio", "Start"), lang.t("Fin", "End"), lang.t("Nota", "Note"), ""] {
                            ui.label(RichText::new(h).strong().color(palette.accent));
                        }
                        ui.end_row();
                        for p in &periods {
                            ui.label(fmt_date(p.start_date, lang));
                            ui.label(fmt_date(p.end_date, lang));
                            ui.label(p.note.as_deref().unwrap_or(""));
                            if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                                del_period = Some(p.id);
                            }
                            ui.end_row();
                        }
                    });
                });
        }
        ui.add_space(4.0);
        let mut add_period = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(lang.t("Inicio", "Start"));
            ui.add(egui::TextEdit::singleline(&mut self.period_start).desired_width(90.0).hint_text("AAAA-MM-DD"));
            ui.label(lang.t("Fin", "End"));
            ui.add(egui::TextEdit::singleline(&mut self.period_end).desired_width(90.0).hint_text("AAAA-MM-DD"));
            ui.label(lang.t("Nota", "Note"));
            ui.add(egui::TextEdit::singleline(&mut self.period_note).desired_width(120.0));
            if ui.button(lang.t("Guardar periodo", "Save period")).clicked() {
                add_period = true;
            }
        });
        if add_period {
            self.add_period_action();
        }
        if let Some(id) = del_period {
            self.delete_period_action(id);
        }
    }

    // ------------------------------------------------------------ Metas

    fn draw_metas(&mut self, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let Some(meter) = self.selected_meter_cloned() else {
            ui.label(lang.t("Selecciona un medidor.", "Select a meter."));
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang.t("Metas", "Targets")).size(20.0).strong().color(palette.accent));
            ui.label(RichText::new(&meter.name).color(palette.fg));
            if ui.button(lang.t("+ Nueva meta", "+ New target")).clicked() {
                self.open_new_target_form();
            }
        });
        ui.add_space(6.0);
        let statuses = evaluate_targets(&self.db, self.today).unwrap_or_default();
        if statuses.is_empty() {
            ui.label(
                RichText::new(lang.t(
                    "Sin metas. Crea una meta de consumo o costo diaria, semanal, mensual o por ciclo.",
                    "No targets. Create a daily, weekly, monthly or per-cycle usage or cost target.",
                ))
                .color(palette.muted),
            );
            return;
        }
        let mut edit: Option<Target> = None;
        let mut del: Option<Target> = None;
        for s in &statuses {
            let is_meter = s.meter_id == meter.id;
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, if is_meter { palette.border } else { palette.bg }))
                .corner_radius(8)
                .inner_margin(10.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let meter_name = self.meters.iter().find(|m| m.id == s.meter_id).map(|m| m.name.clone()).unwrap_or_default();
                        ui.label(RichText::new(format!("{} · {}", meter_name, s.target_label())).strong().color(palette.fg));
                        let (label, color) = match s.state {
                            TargetState::Ok => (lang.t("En orden", "On track"), palette.ok),
                            TargetState::Warning => (lang.t("Aviso (>=90%)", "Warning (>=90%)"), palette.warn),
                            TargetState::Exceeded => (lang.t("Excedida", "Exceeded"), palette.err),
                        };
                        ui.label(RichText::new(format!("· {} · {}% · {} {} / {} {}", label, fmt_num(s.pct, 0), fmt_num(s.current, 2), s.metric_unit(), fmt_num(s.target.amount, 2), s.metric_unit())).color(color));
                        if ui.small_button(lang.t("Editar", "Edit")).clicked() {
                            edit = Some(s.target.clone());
                        }
                        if ui.small_button(lang.t("Borrar", "Delete")).clicked() {
                            del = Some(s.target.clone());
                        }
                    });
                    let pct = (s.pct / 100.0).clamp(0.0, 1.5) as f32;
                    ui.add(
                        egui::ProgressBar::new(pct.min(1.0))
                            .desired_width(ui.available_width().min(560.0))
                            .text(format!("{:.0}%", s.pct)),
                    );
                });
            ui.add_space(4.0);
        }
        if let Some(t) = edit {
            self.open_edit_target_form(&t);
        }
        if let Some(t) = del {
            self.pending_confirm = Some(ConfirmState {
                title: lang.t("Borrar meta", "Delete target").into(),
                message: format!("¿Borrar la meta '{}'?", t.id),
                action: PendingConfirm::DeleteTarget(t.id),
            });
        }
    }

    // ------------------------------------------------------------ Ajustes

    fn draw_ajustes(&mut self, ctx: &Context, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        ui.label(RichText::new(lang.t("Ajustes", "Settings")).size(20.0).strong().color(palette.accent));
        ui.add_space(8.0);
        let mut g_key = std::mem::take(&mut self.gemini_key_input);
        let mut g_model = std::mem::take(&mut self.gemini_model_input);
        let mut g_show = self.gemini_show_key;
        let mut save_ai = false;
        let env_key = ["GEMINI_API_KEY", "LETOCONS_GEMINI_API_KEY"]
            .iter()
            .any(|v| std::env::var(v).map(|s| !s.trim().is_empty()).unwrap_or(false));
        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Language / appearance.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Idioma y apariencia", "Language and appearance")).strong().color(palette.accent));
                    ui.horizontal(|ui| {
                        ui.label(format!("{}: {}", lang.t("Idioma", "Language"), lang.display()));
                        if ui.button(lang.t("Cambiar idioma", "Switch language")).clicked() {
                            self.toggle_language();
                        }
                        ui.label(RichText::new(format!("{}: {}", lang.t("Tema", "Theme"), palette.name)).color(palette.muted));
                    });
                });
            ui.add_space(8.0);
            // Gemini AI photo analysis settings.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Análisis con IA · Gemini (opcional)", "AI analysis · Gemini (optional)")).strong().color(palette.accent));
                    ui.label(
                        RichText::new(lang.t(
                            "Solo se envía una foto a la API de Google Gemini cuando pulsas 'Analizar con IA' en Fotos. La clave se guarda en config.toml (no se incluye en respaldos ni paquetes).",
                            "A photo is only sent to the Google Gemini API when you press 'Analyze with AI' in Photos. The key is stored in config.toml (not included in backups or bundles).",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(lang.t("API key", "API key"));
                        ui.add(
                            egui::TextEdit::singleline(&mut g_key)
                                .desired_width(330.0)
                                .password(!g_show)
                                .hint_text("AIza..."),
                        );
                        if ui.small_button(if g_show { lang.t("Ocultar", "Hide") } else { lang.t("Mostrar", "Show") }).clicked() {
                            g_show = !g_show;
                        }
                        ui.label(lang.t("Modelo", "Model"));
                        ui.add(
                            egui::TextEdit::singleline(&mut g_model)
                                .desired_width(210.0)
                                .hint_text(crate::ai::DEFAULT_MODEL),
                        );
                        if ui.button(lang.t("Guardar IA", "Save AI")).clicked() {
                            save_ai = true;
                        }
                    });
                    let status = if !g_key.trim().is_empty() {
                        lang.t("Clave configurada en config.toml.", "Key configured in config.toml.").to_string()
                    } else if env_key {
                        lang.t("Usando GEMINI_API_KEY del entorno.", "Using GEMINI_API_KEY from the environment.").to_string()
                    } else {
                        lang.t("Sin clave: la IA no se usará hasta guardar una o exportar GEMINI_API_KEY.", "No key: AI will not be used until you save one or export GEMINI_API_KEY.").to_string()
                    };
                    ui.label(RichText::new(status).size(11.0).color(if !g_key.trim().is_empty() || env_key { palette.ok } else { palette.warn }));
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(lang.t(
                                "Obtén tu clave gratis en Google AI Studio:",
                                "Get your free key at Google AI Studio:",
                            ))
                            .size(10.0)
                            .color(palette.muted),
                        );
                        ui.hyperlink_to(
                            RichText::new("https://aistudio.google.com/apikey").size(11.0).color(palette.highlight),
                            "https://aistudio.google.com/apikey",
                        )
                        .on_hover_text(lang.t("Abrir en el navegador", "Open in browser"));
                    });
                    ui.label(
                        RichText::new(lang.t(
                            "Haz clic en el enlace para abrir el navegador. Modelo por defecto: gemini-3.5-flash-lite.",
                            "Click the link to open your browser. Default model: gemini-3.5-flash-lite.",
                        ))
                        .size(10.0)
                        .color(palette.muted),
                    );
                });
            ui.add_space(8.0);
            // Paths.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Rutas de datos", "Data paths")).strong().color(palette.accent));
                    egui::Grid::new("paths_grid").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new(lang.t("Datos", "Data")).color(palette.muted));
                        ui.label(self.paths.data_dir.display().to_string());
                        ui.end_row();
                        ui.label("SQLite");
                        ui.label(self.paths.db_path.display().to_string());
                        ui.end_row();
                        ui.label(lang.t("Fotos", "Photos"));
                        ui.label(self.paths.photos_dir.display().to_string());
                        ui.end_row();
                        ui.label(lang.t("Configuración", "Config"));
                        ui.label(self.paths.config_path.display().to_string());
                        ui.end_row();
                        ui.label(lang.t("Respaldos", "Backups"));
                        ui.label(self.backup_dir().display().to_string());
                        ui.end_row();
                    });
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Abrir carpeta de datos", "Open data folder")).clicked() {
                            let _ = std::process::Command::new("xdg-open").arg(&self.paths.data_dir).spawn();
                        }
                        if ui.button(lang.t("Elegir carpeta de respaldos…", "Choose backup folder…")).clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                self.config.backup_dir = Some(dir.to_string_lossy().to_string());
                                if let Err(e) = crate::config::save_config(&self.paths.config_path, &self.config) {
                                    self.toast_err(format!("No se pudo guardar la configuración: {e}"));
                                } else {
                                    self.backup_after_change();
                                    self.toast_ok("Carpeta de respaldos actualizada");
                                }
                            }
                        }
                    });
                });
            ui.add_space(8.0);
            // Backups.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Respaldos y mantenimiento", "Backups and maintenance")).strong().color(palette.accent));
                    let mut changed = false;
                    if ui.checkbox(&mut self.config.daily_backup, lang.t("Respaldo diario automático al abrir", "Automatic daily backup on open")).changed() {
                        changed = true;
                    }
                    if ui.checkbox(&mut self.config.notifications, lang.t("Notificaciones de escritorio (TUI)", "Desktop notifications (TUI)")).changed() {
                        changed = true;
                    }
                    if changed {
                        let _ = crate::config::save_config(&self.paths.config_path, &self.config);
                    }
                    ui.horizontal(|ui| {
                        ui.label(lang.t("Respaldos a conservar (0 = todos)", "Backups to keep (0 = all)"));
                        ui.add(egui::TextEdit::singleline(&mut self.settings_backup_keep).desired_width(70.0));
                        if ui.button(lang.t("Guardar", "Save")).clicked() {
                            self.save_settings_config();
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Crear respaldo ahora", "Backup now")).clicked() {
                            self.backup_now_action();
                        }
                        if ui.button(lang.t("Purgar fotos antiguas", "Purge old photos")).clicked() {
                            self.pending_confirm = Some(ConfirmState {
                                title: lang.t("Purgar fotos", "Purge photos").into(),
                                message: lang.t(
                                    "¿Purgar las fotos de auditoría con más de 90 días? Las lecturas se conservan.",
                                    "Purge audit photos older than 90 days? Readings are kept.",
                                )
                                .into(),
                                action: PendingConfirm::PurgePhotos,
                            });
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(lang.t(
                            "Backup completo y borrar todo",
                            "Full backup and wipe everything",
                        ))
                        .strong()
                        .color(palette.warn),
                    );
                    ui.label(
                        RichText::new(lang.t(
                            "Guarda un ZIP con la base SQLite completa, el paquete portable, las fotos de auditoría y un manifest. Se verifica leyéndolo de nuevo; solo si es válido se borran todos los datos de este equipo (medidores, grupos, registros, lecturas, tarifas, metas, periodos, fotos y respaldos locales). No afecta al teléfono. El emparejamiento LAN se reinicia.",
                            "Saves a ZIP with the full SQLite database, portable bundle, audit photos and a manifest. It is verified by reading it back; only if valid are all local data wiped on this computer (meters, groups, registers, readings, tariffs, targets, periods, photos and local backups). It does not affect the phone. LAN pairing is reset.",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                    if ui.button(lang.t("Backup completo y borrar todo…", "Full backup and wipe everything…")).clicked() {
                        self.pending_confirm = Some(ConfirmState {
                            title: lang.t("Backup completo y borrar todo", "Full backup and wipe everything").into(),
                            message: lang.t(
                                "Se te pedirá dónde guardar el backup .zip. Después de verificarlo se borrarán TODOS los datos locales de este equipo. Esta acción no se puede deshacer. ¿Continuar?",
                                "You will choose where to save the .zip backup. After verifying it, ALL local data on this computer will be deleted. This cannot be undone. Continue?",
                            )
                            .into(),
                            action: PendingConfirm::BackupAndWipe,
                        });
                    }
                });
            ui.add_space(8.0);
            // LAN sync with the Android app.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Sincronización LAN con Android", "LAN sync with Android")).strong().color(palette.accent));
                    ui.label(
                        RichText::new(lang.t(
                            "Mientras letocons esté abierto, la app Android puede sincronizar directamente por la red local (sin LocalSend ni nube). Ambos dispositivos deben estar en la misma red. HTTP sin TLS: úsalo solo en una red de confianza.",
                            "While letocons is running, the Android app can sync directly over the local network (no LocalSend or cloud). Both devices must be on the same network. Plain HTTP without TLS: use on a trusted network only.",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                    let mut enabled = self.config.sync_enabled;
                    if ui.checkbox(&mut enabled, lang.t("Activar servidor de sincronización LAN", "Enable LAN sync server")).changed() {
                        self.set_sync_enabled(enabled);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(lang.t("Puerto", "Port"));
                        ui.add(egui::TextEdit::singleline(&mut self.sync_port_input).desired_width(70.0));
                        if ui.button(lang.t("Aplicar / reiniciar", "Apply / restart")).clicked() {
                            self.save_sync_port();
                        }
                        ui.label(
                            RichText::new(if self.sync_server.is_some() {
                                lang.t("● Activo", "● Running")
                            } else if self.config.sync_enabled {
                                lang.t("✖ No activo", "✖ Not running")
                            } else {
                                lang.t("○ Desactivado", "○ Disabled")
                            })
                            .color(if self.sync_server.is_some() { palette.ok } else { palette.warn }),
                        );
                    });
                    let running_url = self.sync_server.as_ref().map(|s| s.url().to_string());
                    let url = running_url.clone().unwrap_or_else(|| letocons_core::sync::sync_url(self.config.sync_port));
                    let token = self.sync_server.as_ref().map(|s| s.token().to_string()).unwrap_or_else(|| self.config.sync_token.clone());
                    let pairing = letocons_core::sync::pairing_uri(&url, &token);
                    egui::Grid::new("sync_grid").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                        ui.label(RichText::new(lang.t("Servidor", "Server")).color(palette.muted));
                        ui.label(RichText::new(&url).monospace().color(palette.fg));
                        ui.end_row();
                        ui.label(RichText::new("Token").color(palette.muted));
                        ui.label(RichText::new(&token).monospace().color(palette.fg));
                        ui.end_row();
                        ui.label(RichText::new(lang.t("Enlace", "Pairing link")).color(palette.muted));
                        ui.label(RichText::new(&pairing).monospace().size(10.0).color(palette.muted));
                        ui.end_row();
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(lang.t("Copiar URL", "Copy URL")).clicked() {
                            ui.ctx().copy_text(url.clone());
                            self.toast_ok("URL copiada");
                        }
                        if ui.button(lang.t("Copiar token", "Copy token")).clicked() {
                            ui.ctx().copy_text(token.clone());
                            self.toast_ok("Token copiado");
                        }
                        if ui.button(lang.t("Copiar enlace de emparejamiento", "Copy pairing link")).clicked() {
                            ui.ctx().copy_text(pairing.clone());
                            self.toast_ok("Enlace de emparejamiento copiado");
                        }
                    });
                    if self.sync_qr_key.as_deref() != Some(pairing.as_str()) {
                        self.sync_qr_key = Some(pairing.clone());
                        self.sync_qr_tex = qr_texture(ui.ctx(), &pairing);
                    }
                    if let Some(tex) = &self.sync_qr_tex {
                        ui.add_space(6.0);
                        ui.vertical_centered(|ui| {
                            let sz = tex.size_vec2();
                            let scale = (280.0 / sz.x.max(sz.y)).min(1.0);
                            ui.add(egui::Image::new(egui::load::SizedTexture::new(
                                tex.id(),
                                egui::vec2(sz.x * scale, sz.y * scale),
                            )));
                            ui.label(
                                RichText::new(lang.t(
                                    "Escanea este QR en Android: Ajustes → Sincronización LAN → Escanear QR",
                                    "Scan this QR in Android: Settings → LAN sync → Scan QR",
                                ))
                                .size(11.0)
                                .color(palette.fg),
                            );
                        });
                    } else {
                        ui.label(
                            RichText::new(lang.t(
                                "QR no disponible: instala el paquete qrencode (o usa el enlace/URL y token).",
                                "QR unavailable: install the qrencode package (or use the link/URL and token).",
                            ))
                            .size(11.0)
                            .color(palette.warn),
                        );
                    }
                    ui.label(
                        RichText::new(lang.t(
                            "Android: Ajustes → Sincronización LAN → pega el enlace (o URL y token) → Sincronizar ahora. La sincronización combina ambos lados: sube las lecturas del teléfono y descarga las del escritorio.",
                            "Android: Settings → LAN sync → paste the pairing link (or URL and token) → Sync now. Sync merges both sides: uploads phone readings and downloads desktop changes.",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                    if let Some(msg) = &self.sync_message {
                        ui.label(RichText::new(msg).size(11.0).color(if self.sync_server.is_some() { palette.ok } else { palette.warn }));
                    }
                });
            ui.add_space(8.0);
            // Import/export.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Importar y exportar", "Import and export")).strong().color(palette.accent));
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(lang.t("Importar CSV / Excel / paquete…", "Import CSV / Excel / bundle…")).clicked() {
                            self.pick_import_file_dialog();
                        }
                        if ui.button(lang.t("Exportar CSV…", "Export CSV…")).clicked() {
                            self.export_csv_dialog();
                        }
                        if ui.button(lang.t("Exportar paquete .letocons.zip…", "Export .letocons.zip bundle…")).clicked() {
                            self.export_bundle_dialog();
                        }
                    });
                    ui.label(
                        RichText::new(lang.t(
                            "El paquete .letocons.zip es el formato de intercambio con la app Android; los CSV se pueden importar en ambas direcciones.",
                            "The .letocons.zip bundle is the exchange format with the Android app; CSV files import in both directions.",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                    if let Some(msg) = &self.settings_import_msg {
                        ui.label(RichText::new(msg).color(palette.ok));
                    }
                });
            ui.add_space(8.0);
            // About.
            Frame::new()
                .fill(palette.panel)
                .stroke(Stroke::new(1.0_f32, palette.border))
                .corner_radius(8)
                .inner_margin(12.0)
                .show(ui, |ui| {
                    ui.label(RichText::new(lang.t("Acerca de", "About")).strong().color(palette.accent));
                    let reading_count = self.db.list_all_readings().map(|v| v.len()).unwrap_or(0);
                    ui.label(format!(
                        "letocons-gui v{} · {} {} · {} {} · {} {} · {} {}",
                        APP_VERSION,
                        self.meters.len(),
                        lang.t("medidores", "meters"),
                        reading_count,
                        lang.t("lecturas", "readings"),
                        self.photos.len(),
                        lang.t("fotos", "photos"),
                        self.db.get_meta("seeded").ok().flatten().is_some() as u8,
                        lang.t("datos inicializados", "seeded")
                    ));
                    ui.label(
                        RichText::new(lang.t(
                            "App de escritorio nativa (Rust + egui) que comparte la base SQLite y el formato .letocons.zip con la TUI y Android.",
                            "Native desktop app (Rust + egui) sharing the SQLite database and .letocons.zip format with the TUI and Android.",
                        ))
                        .size(11.0)
                        .color(palette.muted),
                    );
                });
            let _ = ctx;
        });
        self.gemini_key_input = g_key;
        self.gemini_model_input = g_model;
        self.gemini_show_key = g_show;
        if save_ai {
            self.save_gemini_settings();
        }
    }

    // ------------------------------------------------------------ modal windows and toast

    fn draw_windows(&mut self, ctx: &Context) {
        let palette = self.palette.clone();
        let lang = self.lang;

        // Reading form.
        if let Some(mut form) = self.reading_form.take() {
            let mut save = false;
            let mut cancel = false;
            let title = if form.id.is_some() { lang.t("Editar lectura", "Edit reading") } else { lang.t("Nueva lectura", "New reading") };
            let resp = egui::Modal::new(egui::Id::new("reading_form_modal")).show(ctx, |ui| {
                ui.set_width(340.0);
                if modal_header(ui, title, &palette) { cancel = true; }

                    ui.label(lang.t("Fecha (AAAA-MM-DD)", "Date (YYYY-MM-DD)"));
                    ui.add(egui::TextEdit::singleline(&mut form.date).desired_width(160.0));
                    ui.label(lang.t("Valor de la lectura", "Reading value"));
                    ui.add(egui::TextEdit::singleline(&mut form.value).desired_width(160.0));
                    ui.label(lang.t("Nota", "Note"));
                    ui.add(egui::TextEdit::singleline(&mut form.note).desired_width(280.0));
                    if let Some(err) = &form.error {
                        ui.label(RichText::new(err).color(palette.err));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Guardar", "Save")).clicked() {
                            save = true;
                        }
                        if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                self.reading_form = Some(form);
                self.save_reading_form();
            } else if !cancel && !resp.should_close() {
                self.reading_form = Some(form);
            }
        }

        // Meter form.
        if let Some(mut form) = self.meter_form.take() {
            let mut save = false;
            let mut cancel = false;
            let title = match (form.id.is_some(), form.from_photo_index.is_some(), lang) {
                (_, true, Lang::Es) => "Nuevo medidor desde la foto",
                (_, true, Lang::En) => "New meter from photo",
                (true, _, Lang::Es) => "Editar medidor",
                (true, _, Lang::En) => "Edit meter",
                (false, _, Lang::Es) => "Nuevo medidor",
                (false, _, Lang::En) => "New meter",
            };
            let resp = egui::Modal::new(egui::Id::new("meter_form_modal")).show(ctx, |ui| {
                ui.set_width(520.0);
                if modal_header(ui, title, &palette) { cancel = true; }

                    egui::Grid::new("meter_form_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label(lang.t("Nombre", "Name"));
                        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(240.0));
                        ui.end_row();
                        ui.label(lang.t("Tipo", "Kind"));
                        ComboBox::from_id_salt("meter_form_kind")
                            .selected_text(form.kind.label())
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(form.kind == MeterKind::Electricity, "Electricidad / Electricity").clicked() {
                                    form.kind = MeterKind::Electricity;
                                }
                                if ui.selectable_label(form.kind == MeterKind::Water, "Agua / Water").clicked() {
                                    form.kind = MeterKind::Water;
                                }
                            });
                        ui.end_row();
                        ui.label(lang.t("Serie", "Serial"));
                        ui.add(egui::TextEdit::singleline(&mut form.serial).desired_width(240.0));
                        ui.end_row();
                        ui.label(lang.t("Grupo", "Group"));
                        let groups: Vec<String> = {
                            let mut g = self.groups_for(form.kind).to_vec();
                            if g.is_empty() {
                                g.push(lang.t("Sin grupo", "Ungrouped").to_string());
                            }
                            g
                        };
                        ComboBox::from_id_salt("meter_form_group")
                            .selected_text(if form.location.trim().is_empty() { lang.t("Sin grupo", "Ungrouped").to_string() } else { form.location.clone() })
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(form.location.trim().is_empty(), lang.t("Sin grupo", "Ungrouped")).clicked() {
                                    form.location.clear();
                                }
                                for g in &groups {
                                    if ui.selectable_label(form.location.eq_ignore_ascii_case(g), g).clicked() {
                                        form.location = g.clone();
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label(lang.t("Modelo de medidor", "Meter type"));
                        ComboBox::from_id_salt("meter_form_mtype")
                            .selected_text(type_label(&form.meter_type, lang))
                            .show_ui(ui, |ui| {
                                for t in ["digital", "bidirectional", "analog", "mechanical"] {
                                    if ui.selectable_label(form.meter_type == t, type_label(t, lang)).clicked() {
                                        form.meter_type = t.to_string();
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label(lang.t("Decimales", "Decimals"));
                        ComboBox::from_id_salt("meter_form_decimals")
                            .selected_text(form.decimals.to_string())
                            .show_ui(ui, |ui| {
                                for d in 0..=3i64 {
                                    if ui.selectable_label(form.decimals == d, d.to_string()).clicked() {
                                        form.decimals = d;
                                    }
                                }
                            });
                        ui.end_row();
                        ui.label(lang.t("Notas", "Notes"));
                        ui.add(egui::TextEdit::singleline(&mut form.notes).desired_width(240.0));
                        ui.end_row();
                    });
                    if form.from_photo_index.is_some() {
                        ui.label(RichText::new(lang.t("Se creará el registro Consumo y la tarifa predeterminada; quedará asignado a esta foto.", "A Consumo register and default tariff will be created; the meter will be assigned to this photo.")).size(11.0).color(palette.muted));
                    }
                    if let Some(err) = &form.error {
                        ui.label(RichText::new(err).color(palette.err));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Guardar", "Save")).clicked() {
                            save = true;
                        }
                        if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                self.meter_form = Some(form);
                self.save_meter_form();
            } else if !cancel && !resp.should_close() {
                self.meter_form = Some(form);
            }
        }

        // Register form.
        if let Some(mut form) = self.register_form.take() {
            let mut save = false;
            let mut cancel = false;
            let title = if form.id.is_some() { lang.t("Editar registro", "Edit register") } else { lang.t("Nuevo registro", "New register") };
            let resp = egui::Modal::new(egui::Id::new("register_form_modal")).show(ctx, |ui| {
                ui.set_width(340.0);
                if modal_header(ui, title, &palette) { cancel = true; }

                ui.label(lang.t("Nombre", "Name"));
                ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(220.0));
                ui.label(lang.t("Rol", "Role"));
                ComboBox::from_id_salt("reg_form_role").selected_text(role_label(form.role, lang)).show_ui(ui, |ui| {
                    for r in [RegisterRole::Consumption, RegisterRole::Export, RegisterRole::Other] {
                        if ui.selectable_label(form.role == r, role_label(r, lang)).clicked() {
                            form.role = r;
                        }
                    }
                });
                if form.id.is_some() {
                    ui.checkbox(&mut form.enabled, lang.t("Habilitado", "Enabled"));
                }
                if let Some(err) = &form.error {
                    ui.label(RichText::new(err).color(palette.err));
                }
                ui.horizontal(|ui| {
                    if ui.button(lang.t("Guardar", "Save")).clicked() {
                        save = true;
                    }
                    if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
            if save {
                self.register_form = Some(form);
                self.save_register_form();
            } else if !cancel && !resp.should_close() {
                self.register_form = Some(form);
            }
        }

        // Tariff form.
        if let Some(mut form) = self.tariff_form.take() {
            let mut save = false;
            let mut cancel = false;
            let resp = egui::Modal::new(egui::Id::new("tariff_form_modal")).show(ctx, |ui| {
                ui.set_width(540.0);
                if modal_header(ui, lang.t("Editar tarifa", "Edit tariff"), &palette) { cancel = true; }

                    egui::Grid::new("tariff_form_grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                        ui.label(lang.t("Nombre", "Name"));
                        ui.add(egui::TextEdit::singleline(&mut form.name).desired_width(260.0));
                        ui.end_row();
                        ui.label(lang.t("Tipo", "Kind"));
                        ComboBox::from_id_salt("tariff_form_kind")
                            .selected_text(match form.kind {
                                TariffKind::Block => lang.t("Por bloques", "Block"),
                                TariffKind::Flat => lang.t("Plana", "Flat"),
                            })
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(form.kind == TariffKind::Block, lang.t("Por bloques", "Block")).clicked() {
                                    form.kind = TariffKind::Block;
                                }
                                if ui.selectable_label(form.kind == TariffKind::Flat, lang.t("Plana", "Flat")).clicked() {
                                    form.kind = TariffKind::Flat;
                                }
                            });
                        ui.end_row();
                        ui.label(lang.t("Moneda", "Currency"));
                        ui.add(egui::TextEdit::singleline(&mut form.currency).desired_width(90.0));
                        ui.end_row();
                        ui.label("IVA %");
                        ui.add(egui::TextEdit::singleline(&mut form.tax_pct).desired_width(90.0));
                        ui.end_row();
                        ui.label(lang.t("Cargo fijo", "Fixed charge"));
                        ui.add(egui::TextEdit::singleline(&mut form.fixed_charge).desired_width(90.0));
                        ui.end_row();
                        ui.label(lang.t("Precio plano", "Flat price"));
                        ui.add(egui::TextEdit::singleline(&mut form.flat_price).desired_width(90.0));
                        ui.end_row();
                        ui.label(lang.t("Crédito exportación", "Feed-in credit"));
                        ui.add(egui::TextEdit::singleline(&mut form.feed_in_price).desired_width(90.0));
                        ui.end_row();
                        ui.label(lang.t("Inicio de ciclo", "Cycle anchor"));
                        ui.add(egui::TextEdit::singleline(&mut form.anchor).desired_width(110.0));
                        ui.end_row();
                        ui.label(lang.t("Días del ciclo", "Cycle days"));
                        ui.add(egui::TextEdit::singleline(&mut form.cycle_days).desired_width(70.0));
                        ui.end_row();
                    });
                    if form.kind == TariffKind::Block {
                        ui.add_space(4.0);
                        ui.label(RichText::new(lang.t("Bloques (deja el último límite vacío = ilimitado)", "Blocks (leave last limit empty = unlimited)")).strong().color(palette.accent));
                        let mut remove: Option<usize> = None;
                        for i in 0..form.blocks.len() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{}", i + 1));
                                ui.add(egui::TextEdit::singleline(&mut form.blocks[i].0).desired_width(80.0).hint_text(lang.t("Hasta", "Up to")));
                                ui.add(egui::TextEdit::singleline(&mut form.blocks[i].1).desired_width(80.0).hint_text(lang.t("Precio", "Price")));
                                if form.blocks.len() > 1 && ui.small_button("x").clicked() {
                                    remove = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove {
                            form.blocks.remove(i);
                        }
                        if ui.button(lang.t("+ Añadir bloque", "+ Add block")).clicked() {
                            form.blocks.push((String::new(), String::new()));
                        }
                    }
                    if let Some(err) = &form.error {
                        ui.label(RichText::new(err).color(palette.err));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Guardar", "Save")).clicked() {
                            save = true;
                        }
                        if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                self.tariff_form = Some(form);
                self.save_tariff_form();
            } else if !cancel && !resp.should_close() {
                self.tariff_form = Some(form);
            }
        }

        // Target form.
        if let Some(mut form) = self.target_form.take() {
            let mut save = false;
            let mut cancel = false;
            let regs: Vec<(String, i64)> = self
                .db
                .list_meters(false)
                .unwrap_or_default()
                .into_iter()
                .flat_map(|m| {
                    self.db
                        .list_registers(m.id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(move |r| (format!("{} · {}", m.name, r.name), r.id))
                })
                .collect();
            let resp = egui::Modal::new(egui::Id::new("target_form_modal")).show(ctx, |ui| {
                ui.set_width(360.0);
                if modal_header(ui, lang.t("Meta", "Target"), &palette) { cancel = true; }

                ui.label(lang.t("Registro", "Register"));
                let reg_name = regs.iter().find(|(_, id)| *id == form.register_id).map(|(n, _)| n.clone()).unwrap_or_default();
                ComboBox::from_id_salt("target_form_reg").selected_text(reg_name).show_ui(ui, |ui| {
                    for (name, id) in &regs {
                        if ui.selectable_label(form.register_id == *id, name).clicked() {
                            form.register_id = *id;
                        }
                    }
                });
                ui.label(lang.t("Métrica", "Metric"));
                ComboBox::from_id_salt("target_form_metric")
                    .selected_text(match (form.metric, lang) {
                        (TargetMetric::Usage, Lang::Es) => "Consumo",
                        (TargetMetric::Usage, Lang::En) => "Usage",
                        (TargetMetric::Cost, Lang::Es) => "Costo",
                        (TargetMetric::Cost, Lang::En) => "Cost",
                    })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(form.metric == TargetMetric::Usage, lang.t("Consumo", "Usage")).clicked() {
                            form.metric = TargetMetric::Usage;
                        }
                        if ui.selectable_label(form.metric == TargetMetric::Cost, lang.t("Costo", "Cost")).clicked() {
                            form.metric = TargetMetric::Cost;
                        }
                    });
                ui.label(lang.t("Periodo", "Period"));
                ComboBox::from_id_salt("target_form_period")
                    .selected_text(match (form.period, lang) {
                        (TargetPeriod::Daily, Lang::Es) => "Diario",
                        (TargetPeriod::Daily, Lang::En) => "Daily",
                        (TargetPeriod::Weekly, Lang::Es) => "Semanal",
                        (TargetPeriod::Weekly, Lang::En) => "Weekly",
                        (TargetPeriod::Monthly, Lang::Es) => "Mensual",
                        (TargetPeriod::Monthly, Lang::En) => "Monthly",
                        (TargetPeriod::Cycle, Lang::Es) => "Ciclo",
                        (TargetPeriod::Cycle, Lang::En) => "Cycle",
                    })
                    .show_ui(ui, |ui| {
                        for p in [TargetPeriod::Daily, TargetPeriod::Weekly, TargetPeriod::Monthly, TargetPeriod::Cycle] {
                            let label = match (p, lang) {
                                (TargetPeriod::Daily, Lang::Es) => "Diario",
                                (TargetPeriod::Daily, Lang::En) => "Daily",
                                (TargetPeriod::Weekly, Lang::Es) => "Semanal",
                                (TargetPeriod::Weekly, Lang::En) => "Weekly",
                                (TargetPeriod::Monthly, Lang::Es) => "Mensual",
                                (TargetPeriod::Monthly, Lang::En) => "Monthly",
                                (TargetPeriod::Cycle, Lang::Es) => "Ciclo",
                                (TargetPeriod::Cycle, Lang::En) => "Cycle",
                            };
                            if ui.selectable_label(form.period == p, label).clicked() {
                                form.period = p;
                            }
                        }
                    });
                ui.label(lang.t("Límite", "Limit"));
                ui.add(egui::TextEdit::singleline(&mut form.amount).desired_width(120.0));
                if let Some(err) = &form.error {
                    ui.label(RichText::new(err).color(palette.err));
                }
                ui.horizontal(|ui| {
                    if ui.button(lang.t("Guardar", "Save")).clicked() {
                        save = true;
                    }
                    if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
            if save {
                self.target_form = Some(form);
                self.save_target_form();
            } else if !cancel && !resp.should_close() {
                self.target_form = Some(form);
            }
        }

        // CSV import preview.
        if let Some((path, rep)) = self.import_preview.take() {
            let mut apply = false;
            let mut cancel = false;
            let resp = egui::Modal::new(egui::Id::new("import_preview_modal")).show(ctx, |ui| {
                ui.set_width(480.0);
                if modal_header(ui, lang.t("Previsualizar importación", "Preview import"), &palette) { cancel = true; }

                    ui.label(RichText::new(Path::new(&path).file_name().and_then(|s| s.to_str()).unwrap_or(&path)).strong());
                    ui.label(rep.summary());
                    for w in rep.warnings.iter().take(8) {
                        ui.label(RichText::new(format!("! {w}")).size(11.0).color(palette.warn));
                    }
                    ui.horizontal(|ui| {
                        if ui.button(lang.t("Importar", "Import")).clicked() {
                            apply = true;
                        }
                        if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                            cancel = true;
                        }
                    });
                });
            if apply {
                self.apply_import_csv(&path);
            } else if !cancel && !resp.should_close() {
                self.import_preview = Some((path, rep));
            }
        }

        // Confirmation dialog.
        if let Some(state) = self.pending_confirm.take() {
            let mut yes = false;
            let mut no = false;
            let resp = egui::Modal::new(egui::Id::new("confirm_modal")).show(ctx, |ui| {
                ui.set_width(480.0);
                if modal_header(ui, &state.title, &palette) { no = true; }

                ui.label(&state.message);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(lang.t("Confirmar", "Confirm")).clicked() {
                        yes = true;
                    }
                    if ui.button(lang.t("Cancelar", "Cancel")).clicked() {
                        no = true;
                    }
                });
            });
            if yes {
                self.pending_confirm = Some(state);
                self.confirm_pending();
            } else if !no && !resp.should_close() {
                self.pending_confirm = Some(state);
            }
        }
    }

    fn draw_toast(&mut self, ctx: &Context) {
        let Some(t) = self.active_toast().cloned() else { return };
        let palette = self.palette.clone();
        let color = match t.kind {
            ToastKind::Ok => palette.ok,
            ToastKind::Info => palette.highlight,
            ToastKind::Warn => palette.warn,
            ToastKind::Err => palette.err,
        };
        egui::Area::new(egui::Id::new("toast_area"))
            .anchor(Align2::RIGHT_BOTTOM, [-16.0, -16.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(palette.panel2)
                    .stroke(Stroke::new(1.5_f32, color))
                    .corner_radius(6)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(t.msg).color(color));
                            if ui.small_button("x").clicked() {
                                self.toast = None;
                            }
                        });
                    });
            });
    }
}
