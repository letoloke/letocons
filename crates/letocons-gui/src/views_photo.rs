//! Photos tab: batch photo workflow with large zoomable viewer, OCR token overlays and big
//! editable right-hand panel for serial assignment and reading verification.

use crate::ai;
use crate::app::*;
use crate::lang::Lang;
use crate::theme::Palette;
use eframe::egui::{self, Align, Button, Color32, ComboBox, Context, Frame, Layout, RichText, ScrollArea, Stroke, Ui, Vec2};
use letocons_core::model::*;
use letocons_core::serial::{match_serial_text, SerialMatchKind};
use letocons_ocr as ocr;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct PhotoActions {
    rotate: Option<i32>,
    cancel: bool,
    skip: bool,
    confirm_verify: bool,
    new_meter: Option<(String, String)>,
    copied: bool,
    ai: bool,
}

fn match_kind_label(kind: SerialMatchKind, lang: Lang) -> &'static str {
    match (kind, lang) {
        (SerialMatchKind::Exact, Lang::Es) => "coincidencia exacta",
        (SerialMatchKind::Exact, Lang::En) => "exact match",
        (SerialMatchKind::Confusable, Lang::Es) => "confusión OCR",
        (SerialMatchKind::Confusable, Lang::En) => "OCR-confusable",
        (SerialMatchKind::Approximate, Lang::Es) => "aproximada",
        (SerialMatchKind::Approximate, Lang::En) => "approximate",
    }
}

fn register_role_label(role: &str, lang: Lang) -> String {
    match (role, lang) {
        ("consumption", Lang::Es) => "Consumo / Importación".into(),
        ("consumption", Lang::En) => "Consumption / Import".into(),
        ("export", Lang::Es) => "Exportación".into(),
        ("export", Lang::En) => "Export".into(),
        (other, _) => other.to_string(),
    }
}

/// Recompute the serial match for `work.serial_field` after the user typed or clicked a token.
fn refresh_work_match(work: &mut PhotoWork, meters: &[Meter]) {
    work.serial_result = match_serial_text(&work.serial_field, meters);
    if let Some(id) = work.serial_result.confident_meter_id {
        work.selected_meter_id = Some(id);
    } else if let Some(id) = work.selected_meter_id {
        if !meters.iter().any(|m| m.id == id) {
            work.selected_meter_id = meters.first().map(|m| m.id);
        }
    } else {
        work.selected_meter_id = meters.first().map(|m| m.id);
    }
    work.selected_number = work.numbers.iter().position(|n| {
        let norm_n = letocons_core::normalize_serial(&n.text);
        let norm_s = letocons_core::normalize_serial(&work.serial_field);
        !norm_s.is_empty() && (norm_n == norm_s || norm_n.contains(&norm_s))
    });
}

impl GuiApp {
    pub fn handle_dropped_photos(&mut self, ctx: &Context) {
        if self.batch.is_some() || self.active_tab != Tab::Fotos {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        if ctx.input(|i| i.raw.dropped_files.iter().any(|f| f.path.is_none())) {
            // Also support dropping raw image bytes: save to temp and process.
            if let Some(bytes) = ctx.input(|i| i.raw.dropped_files.iter().find_map(|f| f.bytes.clone())) {
                let name = ctx.input(|i| i.raw.dropped_files.iter().find(|f| f.bytes.is_some()).map(|f| f.name.clone())).unwrap_or_else(|| "dropped.jpg".into());
                let tmp = std::env::temp_dir().join(format!("letocons-drop-{}-{}", std::process::id(), name));
                if std::fs::write(&tmp, bytes).is_ok() {
                    self.start_photo_batch(ctx, vec![tmp, dropped.first().cloned().unwrap_or_default()].into_iter().filter(|p| p.exists()).collect());
                }
                return;
            }
        }
        self.start_photo_batch(ctx, dropped);
    }

    pub fn draw_fotos(&mut self, ctx: &Context, ui: &mut Ui) {
        if self.batch.is_some() {
            self.draw_batch(ctx, ui);
        } else {
            self.draw_photo_start(ctx, ui);
        }
    }

    fn draw_photo_start(&mut self, ctx: &Context, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        ui.label(RichText::new(lang.t("Fotos y lecturas OCR", "Photos and OCR readings")).size(20.0).strong().color(palette.accent));
        ui.add_space(8.0);
        let mut picked: Option<Vec<PathBuf>> = None;
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.5_f32, palette.border))
            .corner_radius(10)
            .inner_margin(22.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(lang.t("Arrastra una o varias fotos (o una carpeta) aquí", "Drag one or more photos (or a folder) here")).size(18.0).strong().color(palette.fg));
                    ui.label(
                        RichText::new(lang.t(
                            "O elige archivos abajo. En una sola pantalla revisas el medidor y la lectura con la foto grande y zoom; puedes omitir fotos o usar Gemini para llenar ambos.",
                            "Or pick files below. Review the meter and reading on one screen with the large zoomable photo; you can skip photos or use Gemini to fill both.",
                        ))
                        .color(palette.muted),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(Button::new(RichText::new(lang.t("Seleccionar fotos…", "Select photos…")).strong().color(Color32::from_rgb(20, 20, 26))).fill(palette.accent).min_size(Vec2::new(190.0, 36.0))).clicked() {
                            if let Some(files) = rfd::FileDialog::new()
                                .add_filter("Imágenes / Images", &["jpg", "jpeg", "png", "heic", "heif", "webp", "tif", "tiff", "bmp"])
                                .pick_files()
                            {
                                picked = Some(files);
                            }
                        }
                        if ui.add(Button::new(RichText::new(lang.t("Seleccionar carpeta…", "Select folder…")).strong()).min_size(Vec2::new(190.0, 36.0))).clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                picked = Some(vec![dir]);
                            }
                        }
                    });
                });
            });
        if let Some(paths) = picked {
            self.start_photo_batch(ctx, paths);
            return;
        }
        ui.add_space(10.0);
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(RichText::new(lang.t("Cómo funciona el lote", "How the batch works")).strong().color(palette.accent));
                for line in [
                    lang.t("1. OCR lee la serie, la lectura y el código de registro bidireccional.", "1. OCR reads the serial, the reading and the bidirectional register code."),
                    lang.t("2. En una sola pantalla revisas el emparejamiento de medidor y la lectura; puedes omitir la foto.", "2. On one screen you review the meter match and the reading; you can skip the photo."),
                    lang.t("3. Gemini (opcional) rellena automáticamente serie/medidor, lectura y registro; siempre revisas antes de guardar.", "3. Gemini (optional) fills serial/meter, reading and register automatically; you always review before saving."),
                    lang.t("4. Si la foto ya estaba registrada, aparece un aviso y puedes saltarla.", "4. If the photo was already registered, a warning lets you skip it."),
                ] {
                    ui.label(RichText::new(line).color(palette.fg));
                }
            });
        ui.add_space(10.0);
        let photos = self.photos.clone();
        ui.label(RichText::new(format!("{} · {}", lang.t("Fotos recientes", "Recent photos"), photos.len())).strong().color(palette.accent));
        if photos.is_empty() {
            ui.label(RichText::new(lang.t("Todavía no hay fotos guardadas.", "No saved photos yet.")).color(palette.muted));
            return;
        }
        Frame::new()
            .fill(palette.panel)
            .stroke(Stroke::new(1.0_f32, palette.border))
            .corner_radius(8)
            .inner_margin(8.0)
            .show(ui, |ui| {
                ScrollArea::vertical().max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("recent_photos_grid").striped(true).num_columns(5).spacing([14.0, 5.0]).show(ui, |ui| {
                        for h in [
                            lang.t("Archivo", "File"),
                            lang.t("Importada", "Imported"),
                            lang.t("Medidor", "Meter"),
                            lang.t("Lectura", "Reading"),
                            "",
                        ] {
                            ui.label(RichText::new(h).strong().color(palette.accent));
                        }
                        ui.end_row();
                        for p in photos.iter().take(80) {
                            ui.label(RichText::new(&p.original_name).size(12.0).color(palette.fg));
                            ui.label(RichText::new(p.imported_at.chars().take(10).collect::<String>()).size(11.0).color(palette.muted));
                            let meter_name = p
                                .meter_id
                                .and_then(|id| self.meters.iter().find(|m| m.id == id))
                                .map(|m| m.name.clone())
                                .unwrap_or_else(|| "—".into());
                            ui.label(RichText::new(meter_name).size(12.0));
                            ui.label(RichText::new(p.reading_id.map(|id| format!("#{id}")).unwrap_or_else(|| "—".into())).size(11.0).color(palette.muted));
                            if ui.small_button(lang.t("Abrir", "Open")).clicked() {
                                let path = self.paths.photos_dir.join(&p.stored_path);
                                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
                            }
                            ui.end_row();
                        }
                    });
                });
            });
    }

    fn draw_batch(&mut self, ctx: &Context, ui: &mut Ui) {
        let palette = self.palette.clone();
        let lang = self.lang;
        let Some(batch) = self.batch.as_ref() else { return };
        let index = batch.index;
        let total = batch.paths.len();
        let saved = batch.saved;
        let skipped = batch.skipped;
        let Some(mut work) = self.batch.as_mut().and_then(|b| b.work.take()) else {
            ui.spinner();
            return;
        };
        let mut actions = PhotoActions::default();
        let meters = self.meters.clone();
        let today = self.today;
        let ai_configured = ai::effective_key(&self.config).is_some();
        let ai_model = ai::effective_model(&self.config);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{} · {} {}/{} · {} {} · {} {}",
                    lang.t("Revisión · medidor y lectura", "Review · meter and reading"),
                    lang.t("foto", "photo"),
                    index + 1,
                    total,
                    lang.t("guardadas", "saved"),
                    saved,
                    lang.t("omitidas", "skipped"),
                    skipped
                ))
                .size(16.0)
                .strong()
                .color(palette.accent),
            );
            ui.add(egui::ProgressBar::new(((index + 1) as f32 / total.max(1) as f32).clamp(0.0, 1.0)).desired_width(170.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(lang.t("Cancelar lote", "Cancel batch")).clicked() {
                    actions.cancel = true;
                }
            });
        });
        ui.add_space(4.0);

        // Keyboard shortcuts when no text field is focused: Enter = save, Esc = cancel batch.
        if !ctx.wants_keyboard_input() {
            if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                actions.confirm_verify = true;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                actions.cancel = true;
            }
        }

        {
            let db = &self.db;
            let avail = ui.available_size();
            let right_w = (avail.x * 0.37).clamp(330.0, 560.0);
            let left_w = (avail.x - right_w - 18.0).max(260.0);
            ui.horizontal_top(|ui| {
                // ---------------- Left: photo viewer + controls
                ui.allocate_ui_with_layout(Vec2::new(left_w, avail.y), Layout::top_down(Align::LEFT), |ui| {
                    ui.set_width(left_w);
                    ui.horizontal_wrapped(|ui| {
                        let rotate_enabled = !work.loading;
                        if ui.add_enabled(rotate_enabled, Button::new("Girar -90°")).on_hover_text(lang.t("Girar a la izquierda y reanalizar", "Rotate left and rescan")).clicked() {
                            actions.rotate = Some(-90);
                        }
                        if ui.add_enabled(rotate_enabled, Button::new("Girar +90°")).on_hover_text(lang.t("Girar a la derecha y reanalizar", "Rotate right and rescan")).clicked() {
                            actions.rotate = Some(90);
                        }
                        if ui.button(lang.t("Ajustar", "Fit")).clicked() {
                            work.viewer.reset_view();
                        }
                        ui.label(RichText::new(format!("{} {}%", lang.t("Zoom", "Zoom"), (work.viewer.zoom * 100.0).round() as i32)).size(11.0).color(palette.muted));
                        ui.separator();
                        ui.label(RichText::new(lang.t("Clic en número:", "Number click:")).size(11.0).color(palette.muted));
                        if ui.selectable_label(work.click_fills_reading, lang.t("Lectura", "Reading")).clicked() {
                            work.click_fills_reading = true;
                        }
                        if ui.selectable_label(!work.click_fills_reading, lang.t("Serie", "Serial")).clicked() {
                            work.click_fills_reading = false;
                        }
                    });
                    let vh = (ui.available_height() - 2.0).max(200.0);
                    ui.allocate_ui_with_layout(Vec2::new(left_w, vh), Layout::top_down(Align::LEFT), |ui| {
                        let clicked = {
                            let PhotoWork { viewer, numbers, selected_number, .. } = &mut work;
                            viewer.show(ui, &palette, numbers, *selected_number)
                        };
                        if let Some(ci) = clicked {
                            if let Some(n) = work.numbers.get(ci).cloned() {
                                work.selected_number = Some(ci);
                                if work.click_fills_reading {
                                    work.value = n.value_text.clone();
                                    work.value_touched = true;
                                    work.form_error = None;
                                } else {
                                    let before_meter = work.selected_meter_id;
                                    work.serial_field = n.text.clone();
                                    refresh_work_match(&mut work, &meters);
                                    if work.selected_meter_id != before_meter {
                                        sync_work_meter(db, &mut work, &meters, today, true);
                                    }
                                }
                            }
                        }
                    });
                });

                ui.separator();

                // ---------------- Right: combined meter + reading panel
                ui.allocate_ui_with_layout(Vec2::new(right_w, avail.y), Layout::top_down(Align::LEFT), |ui| {
                    ui.set_width(right_w);
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let fname = Path::new(&work.path).file_name().and_then(|s| s.to_str()).unwrap_or(&work.path).to_string();
                        ui.label(RichText::new(fname).size(13.0).strong().color(palette.fg));

                        if let Some(dup) = work.duplicate.clone() {
                            Frame::new()
                                .fill(Palette::alpha(palette.warn, 25))
                                .stroke(Stroke::new(1.5_f32, palette.warn))
                                .corner_radius(6)
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.label(RichText::new(lang.t("! Esta foto ya fue analizada y registrada", "! This photo was already analyzed and registered")).strong().color(palette.warn));
                                    let mut parts: Vec<String> = Vec::new();
                                    if let Some(m) = &dup.meter_name {
                                        parts.push(format!("{}: {m}", lang.t("Medidor", "Meter")));
                                    }
                                    if let Some(d) = &dup.reading_date {
                                        parts.push(format!("{}: {d}", lang.t("Fecha", "Date")));
                                    }
                                    if let Some(v) = dup.reading_value {
                                        parts.push(format!("{}: {}", lang.t("Lectura", "Reading"), fmt_num(v, 3)));
                                    }
                                    if !dup.imported_at.is_empty() {
                                        parts.push(format!("{}: {} · {}", lang.t("Guardada", "Saved"), dup.imported_at, dup.original_name));
                                    }
                                    if !parts.is_empty() {
                                        ui.label(RichText::new(parts.join(" · ")).size(11.0).color(palette.fg));
                                    }
                                    ui.add_space(4.0);
                                    if ui.add(Button::new(RichText::new(lang.t("Saltar esta foto", "Skip this photo")).strong().color(Color32::from_rgb(20, 20, 26))).fill(palette.warn)).clicked() {
                                        actions.skip = true;
                                    }
                                });
                            ui.add_space(6.0);
                        }

                        if let Some(err) = &work.error {
                            Frame::new().fill(Palette::alpha(palette.warn, 22)).stroke(Stroke::new(1.0_f32, palette.warn)).corner_radius(5).inner_margin(8.0).show(ui, |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: {} — {}",
                                        lang.t("OCR no disponible", "OCR unavailable"),
                                        err,
                                        lang.t("puedes escribir los datos manualmente.", "you can enter the values manually.")
                                    ))
                                    .color(palette.warn),
                                );
                            });
                        }
                        if work.loading {
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(&work.load_stage).color(palette.fg));
                            });
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(lang.t(
                                    "Tesseract está analizando la foto; puede tardar unos segundos. La vista previa ya está disponible a la izquierda.",
                                    "Tesseract is analyzing the photo; this may take a few seconds. The preview is already available on the left.",
                                ))
                                .color(palette.muted),
                            );
                            return;
                        }

                        draw_ai_panel(ui, &palette, lang, &mut work, ai_configured, &ai_model, &mut actions);

                        // -------- Meter / serial section
                        ui.label(RichText::new(lang.t("Medidor y serie", "Meter and serial")).size(15.0).strong().color(palette.accent));
                        ui.label(RichText::new(lang.t("Serie / número del medidor (editable)", "Meter serial / number (editable)")).color(palette.muted));
                        let before_meter = work.selected_meter_id;
                        let mut serial_changed = false;
                        ui.horizontal(|ui| {
                            let resp = ui.add(egui::TextEdit::singleline(&mut work.serial_field).desired_width((right_w - 90.0).max(140.0)).hint_text(lang.t("Ej. ABC123 o elige un número detectado", "E.g. ABC123 or pick a detected number")));
                            serial_changed = resp.changed();
                            if ui.small_button("Copiar").on_hover_text(lang.t("Copiar serie al portapapeles", "Copy serial to clipboard")).clicked() {
                                ui.ctx().copy_text(work.serial_field.clone());
                            }
                        });
                        if serial_changed {
                            refresh_work_match(&mut work, &meters);
                            if work.selected_meter_id != before_meter {
                                sync_work_meter(db, &mut work, &meters, today, true);
                            }
                        }
                        if !work.serial_field.trim().is_empty() {
                            if let Some(best) = work.serial_result.best().cloned() {
                                let color = match best.score { 100 => palette.ok, 96 => palette.highlight, _ => palette.warn };
                                ui.label(RichText::new(format!("{}: {} · {} · {} ({})", lang.t("Mejor coincidencia", "Best match"), best.serial, best.score, match_kind_label(best.kind, lang), best.matched_text)).color(color));
                                if work.serial_result.ambiguous {
                                    ui.label(RichText::new(lang.t("Coincidencia ambigua: elige el medidor manualmente.", "Ambiguous match: choose the meter manually.")).color(palette.warn));
                                }
                            } else {
                                ui.label(RichText::new(lang.t("Sin coincidencia con medidores existentes.", "No match with existing meters.")).color(palette.muted));
                            }
                        }
                        // Serial number chips.
                        ui.label(RichText::new(format!("{} ({}) · {}", lang.t("Números detectados", "Detected numbers"), work.numbers.len(), lang.t("clic para usar como serie", "click to use as serial"))).size(12.0).color(palette.fg));
                        if work.numbers.is_empty() {
                            ui.label(RichText::new(lang.t("No se detectaron números; escribe la serie manualmente.", "No numbers detected; type the serial manually.")).size(11.0).color(palette.muted));
                        } else {
                            let nums = work.numbers.clone();
                            let selected_num = work.selected_number;
                            let mut click_num: Option<usize> = None;
                            Frame::new().fill(palette.panel2).stroke(Stroke::new(1.0_f32, palette.border)).corner_radius(6).inner_margin(6.0).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for (idx, n) in nums.iter().enumerate() {
                                        let sel = selected_num == Some(idx);
                                        let label = RichText::new(format!("#{} {}", idx + 1, n.text)).size(12.0).color(if sel { palette.accent } else { palette.fg });
                                        let btn = Button::new(label).fill(if sel { palette.sel_bg } else { palette.panel });
                                        if ui.add(btn).on_hover_text(format!("{} · {} · confianza {:.0}% · posición {},{}%", n.text, n.digits, n.confidence, n.left_pct, n.top_pct)).clicked() {
                                            click_num = Some(idx);
                                        }
                                    }
                                });
                            });
                            if let Some(idx) = click_num {
                                if let Some(n) = work.numbers.get(idx).cloned() {
                                    let before = work.selected_meter_id;
                                    work.selected_number = Some(idx);
                                    work.serial_field = n.text.clone();
                                    refresh_work_match(&mut work, &meters);
                                    if work.selected_meter_id != before {
                                        sync_work_meter(db, &mut work, &meters, today, true);
                                    }
                                }
                            }
                        }

                        // Meter selection.
                        ui.add_space(6.0);
                        ui.label(RichText::new(lang.t("Medidor asignado", "Assigned meter")).strong().color(palette.fg));
                        if meters.is_empty() {
                            ui.label(RichText::new(lang.t("No hay medidores todavía: crea uno nuevo con esta serie.", "No meters yet: create a new one from this serial.")).color(palette.warn));
                        } else {
                            let selected_label = work
                                .selected_meter_id
                                .and_then(|id| meters.iter().find(|m| m.id == id))
                                .map(|m| format!("{} · {}", m.name, m.serial.as_deref().unwrap_or("—")))
                                .unwrap_or_else(|| lang.t("Selecciona un medidor…", "Select a meter…").to_string());
                            let mut new_meter_id: Option<i64> = None;
                            let current_id = work.selected_meter_id;
                            ComboBox::from_id_salt("review_meter_combo")
                                .width((right_w - 24.0).max(200.0))
                                .selected_text(selected_label)
                                .show_ui(ui, |ui| {
                                    for m in &meters {
                                        let label = format!("{} · {} · {}", m.name, m.serial.as_deref().unwrap_or("—"), m.kind.label());
                                        if ui.selectable_label(current_id == Some(m.id), label).clicked() {
                                            new_meter_id = Some(m.id);
                                        }
                                    }
                                });
                            if let Some(id) = new_meter_id {
                                if work.selected_meter_id != Some(id) {
                                    work.selected_meter_id = Some(id);
                                    work.register_id = None;
                                    sync_work_meter(db, &mut work, &meters, today, true);
                                }
                            }
                            if let Some(m) = work.selected_meter_id.and_then(|id| meters.iter().find(|m| m.id == id)) {
                                ui.label(RichText::new(format!("{} · {} · {}", m.kind.label(), m.location.as_deref().unwrap_or(lang.t("Sin grupo", "Ungrouped")), m.meter_type)).size(11.0).color(palette.muted));
                            }
                            ui.add_space(4.0);
                            if ui.button(lang.t("Crear medidor nuevo con esta serie", "Create new meter from this serial")).clicked() {
                                actions.new_meter = Some((work.serial_field.clone(), work.serial_text.clone()));
                            }
                        }

                        // -------- Reading section
                        ui.add_space(10.0);
                        ui.label(RichText::new(lang.t("Lectura", "Reading")).size(15.0).strong().color(palette.accent));
                        if let Some(code) = &work.bidir_code {
                            let role = ocr::bidir_register_role(code);
                            let role_txt = role.map(|r| register_role_label(r, lang)).unwrap_or_else(|| lang.t("desconocido", "unknown").into());
                            Frame::new().fill(Palette::alpha(palette.highlight, 22)).stroke(Stroke::new(1.0_f32, palette.highlight)).corner_radius(5).inner_margin(6.0).show(ui, |ui| {
                                ui.label(RichText::new(format!("{}: {} -> {}", lang.t("Código bidireccional detectado", "Bidirectional code detected"), code, role_txt)).color(palette.highlight));
                            });
                        }
                        let regs = work.registers.clone();
                        if regs.len() > 1 {
                            let reg_label = work.register_id.and_then(|id| regs.iter().find(|r| r.id == id)).map(|r| format!("{} · {}", r.name, r.role.label())).unwrap_or_default();
                            let mut new_reg: Option<i64> = None;
                            let current_reg = work.register_id;
                            ui.horizontal(|ui| {
                                ui.label(lang.t("Registro", "Register"));
                                ComboBox::from_id_salt("review_register_combo").selected_text(reg_label).show_ui(ui, |ui| {
                                    for r in &regs {
                                        if ui.selectable_label(current_reg == Some(r.id), format!("{} · {}", r.name, r.role.label())).clicked() {
                                            new_reg = Some(r.id);
                                        }
                                    }
                                });
                            });
                            if let Some(rid) = new_reg {
                                work.register_id = Some(rid);
                                work.value.clear();
                                work.value_touched = false;
                                if let Some(m) = work.selected_meter_id.and_then(|id| meters.iter().find(|m| m.id == id)).cloned() {
                                    recompute_verify_candidates(db, m, &mut work, today, true);
                                }
                            }
                        } else if let Some(r) = regs.first() {
                            ui.label(RichText::new(format!("{}: {} · {}", lang.t("Registro", "Register"), r.name, r.role.label())).color(palette.muted));
                        }

                        ui.label(RichText::new(lang.t("Fecha de la foto (AAAA-MM-DD)", "Photo date (YYYY-MM-DD)")).color(palette.muted));
                        let date_resp = ui.add(egui::TextEdit::singleline(&mut work.date).desired_width(130.0));
                        if date_resp.changed() {
                            if let Some(mid) = work.selected_meter_id {
                                if let Some(m) = meters.iter().find(|m| m.id == mid).cloned() {
                                    recompute_verify_candidates(db, m, &mut work, today, true);
                                }
                            }
                        }

                        ui.add_space(4.0);
                        ui.label(RichText::new(lang.t("Candidatos OCR de lectura", "OCR reading candidates")).strong().color(palette.fg));
                        if work.top_candidates.is_empty() {
                            ui.label(RichText::new(lang.t("OCR no detectó la lectura; haz clic en un número de la foto/lista o escríbela manualmente.", "OCR did not detect the reading; click a number on the photo/list or type it manually.")).size(11.0).color(palette.muted));
                        } else {
                            let mut pick_candidate: Option<String> = None;
                            let current_value = work.value.clone();
                            let touched_now = work.value_touched;
                            for (c, ok) in work.top_candidates.clone() {
                                let label = format!("{} · {:.0}% · {} · {} var{}", c.digits, c.confidence, if ok { lang.t("válido", "valid") } else { lang.t("descartado", "rejected") }, c.score.round() as i64, c.variants);
                                let text = RichText::new(label).size(12.0).color(if ok { palette.fg } else { palette.muted });
                                if ui.selectable_label(touched_now && current_value.trim() == c.digits, text).clicked() {
                                    pick_candidate = Some(c.digits.clone());
                                }
                            }
                            if let Some(digits) = pick_candidate {
                                work.value = digits;
                                work.value_touched = true;
                                work.form_error = None;
                            }
                        }

                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("{} ({}) · {}", lang.t("Números detectados", "Detected numbers"), work.numbers.len(), lang.t("clic para usar como lectura", "click to use as reading"))).size(12.0).color(palette.fg));
                        if !work.numbers.is_empty() {
                            let nums = work.numbers.clone();
                            let value_now = work.value.clone();
                            let touched = work.value_touched;
                            let mut click_num: Option<usize> = None;
                            Frame::new().fill(palette.panel2).stroke(Stroke::new(1.0_f32, palette.border)).corner_radius(6).inner_margin(6.0).show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for (idx, n) in nums.iter().enumerate() {
                                        let sel = touched && value_now.trim() == n.value_text;
                                        let label = RichText::new(format!("#{} {}", idx + 1, n.text)).size(12.0).color(if sel { palette.accent } else { palette.fg });
                                        let btn = Button::new(label).fill(if sel { palette.sel_bg } else { palette.panel });
                                        if ui.add(btn).on_hover_text(format!("{} · {} · confianza {:.0}% · valor {} · posición {},{}%", n.text, n.digits, n.confidence, n.value_text, n.left_pct, n.top_pct)).clicked() {
                                            click_num = Some(idx);
                                        }
                                    }
                                });
                            });
                            if let Some(idx) = click_num {
                                if let Some(n) = work.numbers.get(idx).cloned() {
                                    work.value = n.value_text.clone();
                                    work.value_touched = true;
                                    work.form_error = None;
                                }
                            }
                        }

                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("{} ({})", lang.t("Valor de la lectura", "Reading value"), "kWh / m³")).color(palette.muted));
                        let val_resp = ui.add(egui::TextEdit::singleline(&mut work.value).desired_width(160.0).hint_text(lang.t("Escribe o elige un número", "Type or pick a number")));
                        if val_resp.changed() {
                            work.value_touched = true;
                            work.form_error = None;
                        }
                        ui.label(RichText::new(lang.t("Nota (opcional)", "Note (optional)")).color(palette.muted));
                        ui.add(egui::TextEdit::singleline(&mut work.note).desired_width((right_w - 24.0).max(200.0)));
                        if let Some(err) = &work.form_error {
                            ui.label(RichText::new(format!("x {err}")).size(11.0).color(palette.err));
                        }
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.add(Button::new(RichText::new(lang.t("Omitir foto", "Skip photo")).strong()).fill(palette.panel2)).clicked() {
                                actions.skip = true;
                            }
                            if ui.button(lang.t("Cancelar lote", "Cancel batch")).clicked() {
                                actions.cancel = true;
                            }
                        });
                        ui.add_space(4.0);
                        let can_save = work.selected_meter_id.is_some() && !work.registers.is_empty();
                        if ui
                            .add_enabled(
                                can_save,
                                Button::new(RichText::new(lang.t("Guardar y siguiente ->", "Save and next ->")).strong().color(Color32::from_rgb(20, 20, 26)))
                                    .fill(palette.ok)
                                    .min_size(Vec2::new(240.0, 38.0)),
                            )
                            .clicked()
                        {
                            actions.confirm_verify = true;
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(lang.t(
                                "Nada se guarda hasta que pulses Guardar. La foto se conserva 90 días como auditoría.",
                                "Nothing is saved until you press Save. The photo is kept 90 days for audit.",
                            ))
                            .size(11.0)
                            .color(palette.muted),
                        );
                    });
                });
            });
        }

        if let Some(batch) = self.batch.as_mut() {
            batch.work = Some(work);
        }
        if actions.copied {
            self.toast_ok(lang.t("Número copiado al portapapeles", "Number copied to clipboard"));
        }
        if actions.ai {
            self.spawn_ai(ctx);
        }
        if actions.cancel {
            self.cancel_batch();
            return;
        }
        if actions.skip {
            self.skip_current_photo(ctx);
            return;
        }
        if let Some(delta) = actions.rotate {
            self.rotate_current_photo(ctx, delta);
        }
        if actions.confirm_verify {
            self.confirm_verify_photo();
        }
        if let Some((serial, text)) = actions.new_meter {
            self.open_new_meter_from_photo(index, serial, &text);
        }
    }

}


fn draw_ai_panel(
    ui: &mut Ui,
    palette: &Palette,
    lang: Lang,
    work: &mut PhotoWork,
    configured: bool,
    model: &str,
    actions: &mut PhotoActions,
) {
    ui.add_space(6.0);
    Frame::new()
        .fill(palette.panel2)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .corner_radius(6)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(lang.t("Asistente IA · Gemini (opcional)", "AI assistant · Gemini (optional)"))
                    .strong()
                    .color(palette.highlight),
            );
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    lang.t("Modelo", "Model"),
                    model
                ))
                .size(11.0)
                .color(palette.muted),
            );
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                if work.ai_loading {
                    ui.spinner();
                    ui.label(RichText::new(lang.t("Analizando la foto con Gemini…", "Analyzing photo with Gemini…")).color(palette.fg));
                } else {
                    let label = if work.ai_result.is_some() {
                        lang.t("Analizar de nuevo con IA (Gemini)", "Analyze again with AI (Gemini)")
                    } else {
                        lang.t("Analizar con IA (Gemini)", "Analyze with AI (Gemini)")
                    };
                    if ui.add(Button::new(RichText::new(label).strong())).clicked() {
                        actions.ai = true;
                    }
                }
            });
            if !configured {
                ui.label(
                    RichText::new(lang.t(
                        "Sin clave de Gemini: configúrala en Ajustes -> Análisis con IA.",
                        "No Gemini key yet: configure it in Settings -> AI analysis.",
                    ))
                    .size(11.0)
                    .color(palette.warn),
                );
            }
            ui.label(
                RichText::new(lang.t(
                    "Solo se envía esta foto a Google Gemini cuando pulsas el botón. Revisa la sugerencia; nunca se guarda automáticamente.",
                    "This photo is only sent to Google Gemini when you press the button. Review the suggestion; nothing is ever saved automatically.",
                ))
                .size(10.0)
                .color(palette.muted),
            );
            if let Some(err) = &work.ai_error {
                ui.label(RichText::new(format!("✖ {err}")).size(11.0).color(palette.err));
            }
            if let Some(ai) = &work.ai_result {
                ui.add_space(4.0);
                Frame::new()
                    .fill(palette.panel)
                    .stroke(Stroke::new(1.0_f32, palette.ok))
                    .corner_radius(5)
                    .inner_margin(6.0)
                    .show(ui, |ui| {
                        let conf = if ai.confidence.is_empty() { "—" } else { ai.confidence.as_str() };
                        ui.label(
                            RichText::new(format!(
                                "{} · {}: {}",
                                lang.t("Sugerencia Gemini", "Gemini suggestion"),
                                lang.t("confianza", "confidence"),
                                conf
                            ))
                            .strong()
                            .color(palette.ok),
                        );
                        let mut field = |label: &str, value: &str| {
                            if !value.trim().is_empty() {
                                ui.label(RichText::new(format!("{label}: {}", value.trim())).size(12.0).color(palette.fg));
                            }
                        };
                        field(lang.t("Serie", "Serial"), &ai.serial);
                        field(lang.t("Lectura", "Reading"), &ai.reading);
                        if !ai.register_code.is_empty() || !ai.register_role.is_empty() {
                            let role = match ai.register_role.as_str() {
                                "export" => lang.t("Exportación", "Export"),
                                "consumption" => lang.t("Consumo", "Consumption"),
                                _ => ai.register_role.as_str(),
                            };
                            field(
                                lang.t("Código de registro", "Register code"),
                                &format!("{} -> {}", ai.register_code, role),
                            );
                        }
                        if !ai.meter_kind.is_empty() || !ai.meter_type.is_empty() {
                            field(
                                lang.t("Tipo de medidor", "Meter type"),
                                &format!("{} {}", ai.meter_kind, ai.meter_type),
                            );
                        }
                        if !ai.explanation.is_empty() {
                            ui.label(RichText::new(&ai.explanation).size(11.0).color(palette.muted));
                        }
                        ui.label(
                            RichText::new(lang.t(
                                "Si Gemini detectó serie/medidor, lectura o código de registro, se aplicaron automáticamente a los campos editables; revisa y corrige antes de guardar.",
                                "If Gemini detected a serial/meter, reading or register code, they were applied automatically to the editable fields; review and correct before saving.",
                            ))
                            .size(10.0)
                            .color(palette.muted),
                        );
                    });
            }
        });
    ui.add_space(6.0);
}
