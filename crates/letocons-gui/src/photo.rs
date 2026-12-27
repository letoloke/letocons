//! Photo viewer (zoom/pan/rotate) and background OCR workers for the batch photo workflow.

use crate::ai::GeminiAnalysis;
use crate::theme::Palette;
use eframe::egui::{self, Color32, ColorImage, Context, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2};
use letocons_core::model::{Meter, MeterKind};
use letocons_core::{match_serial_text, normalize_serial, suggest_serial_from_text, SerialMatchResult};
use letocons_ocr as ocr;
use image::imageops::FilterType;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ helpers

/// Preferred number of display digits for OCR ranking (6 for CFE LCDs, 0 = any).
pub fn expected_digits(m: &Meter) -> usize {
    if m.kind == MeterKind::Electricity && (m.meter_type == "digital" || m.meter_type == "bidirectional") {
        6
    } else {
        0
    }
}

/// Extract a date from a phone-style filename such as `20261214_164925.heic`.
pub fn date_from_filename(name: &str) -> Option<chrono::NaiveDate> {
    let stem = Path::new(name).file_name()?.to_str()?;
    let d = stem.split('_').next()?;
    if d.len() < 8 || !d[0..8].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    chrono::NaiveDate::from_ymd_opt(d[0..4].parse().ok()?, d[4..6].parse().ok()?, d[6..8].parse().ok()?)
}

fn is_image_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("jpg" | "jpeg" | "png" | "heic" | "heif" | "webp" | "tif" | "tiff" | "bmp")
    )
}

fn collect_dir(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 || out.len() >= 300 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if out.len() >= 300 {
            break;
        }
        if p.is_dir() {
            collect_dir(&p, depth + 1, out);
        } else if is_image_path(&p) {
            out.push(p);
        }
    }
}

/// Expand dropped paths / folders into a deduplicated list of image files (max 300).
pub fn expand_image_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        if p.is_dir() {
            collect_dir(p, 0, &mut out);
        } else if p.is_file() && is_image_path(p) {
            out.push(p.clone());
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out.truncate(300);
    out
}

/// Rough "how much real text does this OCR pass contain" score (mirrors the TUI).
fn serial_text_quality(text: &str) -> usize {
    let mut seen: Vec<String> = Vec::new();
    for raw in text.split_whitespace() {
        let norm = normalize_serial(raw);
        if (4..=24).contains(&norm.len()) && !seen.iter().any(|t| t == &norm) {
            seen.push(norm);
        }
    }
    seen.iter().map(|t| t.len() + 2).sum()
}

/// Pick the orientation with the best serial evidence, preferring a plausible CFE serial for
/// unknown meters (mirrors the TUI).
fn choose_serial_rotation(scans: &[(u32, String)], meters: &[Meter]) -> (u32, SerialMatchResult, String) {
    let mut best: Option<(u32, SerialMatchResult, String, (u8, u32, u8, usize))> = None;
    for (rotation, text) in scans {
        let result = match_serial_text(text, meters);
        let top = result.guesses.first().map(|g| g.score).unwrap_or(0);
        let tier = if result.confident_meter_id.is_some() {
            2
        } else if !result.guesses.is_empty() {
            1
        } else {
            0
        };
        let cfe_candidate = suggest_serial_from_text(text)
            .first()
            .map(|s| s.starts_with("CFE "))
            .unwrap_or(false) as u8;
        let key = (tier, top, cfe_candidate, serial_text_quality(text));
        if best.as_ref().map(|(_, _, _, k)| key > *k).unwrap_or(true) {
            best = Some((*rotation, result, text.clone(), key));
        }
    }
    match best {
        Some((rotation, result, text, _)) => (rotation, result, text),
        None => (0, SerialMatchResult::default(), String::new()),
    }
}

// ------------------------------------------------------------------ viewer

pub struct PhotoViewer {
    pub path: String,
    pub rotation: u32,
    pub texture: Option<TextureHandle>,
    pub tex_size: [u32; 2],
    pub error: Option<String>,
    pub zoom: f32,
    pub pan: Vec2,
    loaded_for: Option<(String, u32)>,
}

impl Default for PhotoViewer {
    fn default() -> Self {
        Self {
            path: String::new(),
            rotation: 0,
            texture: None,
            tex_size: [0, 0],
            error: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            loaded_for: None,
        }
    }
}

impl PhotoViewer {
    pub fn reset_view(&mut self) {
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
    }

    pub fn set_path(&mut self, path: &str) {
        if self.path != path {
            self.path = path.to_string();
            self.rotation = 0;
            self.reset_view();
            self.loaded_for = None;
        }
    }

    /// Ensure the rotated texture is loaded for `path`.
    pub fn ensure(&mut self, ctx: &Context, path: &str, rotation: u32) {
        self.path = path.to_string();
        self.rotation = rotation;
        let key = (path.to_string(), rotation % 360);
        if self.loaded_for.as_ref() == Some(&key) {
            return;
        }
        self.loaded_for = Some(key);
        self.error = None;
        match ocr::load_photo_rgb(Path::new(path), rotation) {
            Ok((w, h, rgb)) => {
                // egui/GL limits the texture side (often 2048 on software GL); downscale the
                // on-screen preview while OCR still reads the full-resolution original.
                let max_side = ctx.input(|i| i.max_texture_side).max(512) as u32;
                let (w, h, rgb) = if w.max(h) > max_side {
                    let scale = max_side as f32 / w.max(h) as f32;
                    let nw = ((w as f32 * scale).round() as u32).max(1);
                    let nh = ((h as f32 * scale).round() as u32).max(1);
                    match image::RgbImage::from_raw(w, h, rgb) {
                        Some(src) => {
                            let resized = image::imageops::resize(&src, nw, nh, FilterType::Lanczos3);
                            (nw, nh, resized.into_raw())
                        }
                        None => (w, h, Vec::new()),
                    }
                } else {
                    (w, h, rgb)
                };
                if rgb.is_empty() {
                    self.texture = None;
                    self.tex_size = [0, 0];
                    self.error = Some("No se pudo preparar la vista previa de la foto".into());
                    return;
                }
                let image = ColorImage::from_rgb([w as usize, h as usize], &rgb);
                let tex = ctx.load_texture(
                    format!("photo-{}-{}", w, h),
                    image,
                    TextureOptions::LINEAR,
                );
                self.texture = Some(tex);
                self.tex_size = [w, h];
            }
            Err(e) => {
                self.texture = None;
                self.tex_size = [0, 0];
                self.error = Some(e.to_string());
            }
        }
    }

    /// Draw the zoomable/pannable photo with optional OCR token boxes. Returns a clicked token.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        numbers: &[ocr::ScanNumber],
        selected: Option<usize>,
    ) -> Option<usize> {
        let avail = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(12, 12, 18));
        let Some(tex_id) = self.texture.as_ref().map(|t| t.id()) else {
            let msg = self.error.clone().unwrap_or_else(|| "Cargando foto…".into());
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), palette.muted);
            return None;
        };
        let (tw, th) = (self.tex_size[0].max(1) as f32, self.tex_size[1].max(1) as f32);
        // Zoom around the cursor with wheel/pinch.
        if response.hovered() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = if (pinch - 1.0).abs() > 0.001 {
                pinch
            } else if scroll.abs() > 0.1 {
                (scroll * 0.0035).exp()
            } else {
                1.0
            };
            if (factor - 1.0).abs() > 0.001 {
                let old = self.zoom;
                self.zoom = (self.zoom * factor).clamp(0.25, 24.0);
                if let Some(pos) = response.hover_pos() {
                    // Keep the point under the cursor fixed while zooming.
                    let new_scale = self.zoom / old;
                    let rel = pos - rect.center();
                    self.pan = rel - (rel - self.pan) * new_scale;
                }
            }
        }
        if response.dragged() {
            self.pan += response.drag_delta();
        }
        if response.double_clicked() {
            self.reset_view();
        }
        let fit = (rect.width() / tw).min(rect.height() / th);
        let scale = fit * self.zoom;
        let draw_size = Vec2::new(tw * scale, th * scale);
        let center = rect.center() + self.pan;
        let img_rect = Rect::from_center_size(center, draw_size);
        let uv = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        painter.image(tex_id, img_rect, uv, Color32::WHITE);

        let mut clicked = None;
        let mut hovered_text: Option<(Rect, String)> = None;
        for (idx, n) in numbers.iter().enumerate() {
            let x0 = img_rect.left() + img_rect.width() * n.left_pct as f32 / 100.0;
            let y0 = img_rect.top() + img_rect.height() * n.top_pct as f32 / 100.0;
            let w = (img_rect.width() * n.width_pct.max(4) as f32 / 100.0).max(24.0);
            let h = (img_rect.height() * n.height_pct.max(2) as f32 / 100.0).max(18.0);
            let tr = Rect::from_min_size(Pos2::new(x0, y0), Vec2::new(w, h));
            if tr.intersects(rect) == false {
                continue;
            }
            let is_sel = selected == Some(idx);
            let fill = if is_sel {
                Palette::alpha(palette.accent, 46)
            } else {
                Palette::alpha(palette.highlight, 22)
            };
            let stroke = Stroke::new(if is_sel { 2.5_f32 } else { 1.2_f32 }, if is_sel { palette.accent } else { palette.highlight });
            painter.rect_filled(tr, 2.0, fill);
            painter.rect_stroke(tr, 2.0, stroke, egui::StrokeKind::Inside);
            let tag = format!("{}. {}", idx + 1, n.text);
            painter.text(
                Pos2::new(tr.left() + 3.0, (tr.top() - 3.0).max(rect.top() + 8.0)),
                egui::Align2::LEFT_BOTTOM,
                &tag,
                egui::FontId::proportional(11.0),
                if is_sel { palette.accent } else { palette.fg },
            );
            let click = ui.interact(tr, ui.id().with(("ocr-token", idx, &self.path)), Sense::click());
            if click.clicked() {
                clicked = Some(idx);
            }
            if click.hovered() {
                hovered_text = Some((
                    tr,
                    format!("{} · {} · {:.0}% · {} variante(s)", n.text, n.digits, n.confidence, n.variants),
                ));
            }
        }
        if let Some((tr, text)) = hovered_text {
            let galley = painter.layout_no_wrap(text, egui::FontId::proportional(11.0), palette.fg);
            let pos = Pos2::new(
                (tr.left()).clamp(rect.left() + 4.0, (rect.right() - galley.size().x - 8.0).max(rect.left() + 4.0)),
                (tr.bottom() + 4.0).min(rect.bottom() - 20.0),
            );
            painter.rect_filled(
                Rect::from_min_size(pos - Vec2::new(4.0, 2.0), galley.size() + Vec2::new(8.0, 4.0)),
                3.0,
                Palette::alpha(palette.panel2, 240),
            );
            painter.galley(pos, galley, palette.fg);
        }
        clicked
    }
}

// ------------------------------------------------------------------ background OCR jobs

pub struct AssignDone {
    pub index: usize,
    pub rotation: u32,
    pub text: String,
    pub numbers: Vec<ocr::ScanNumber>,
    pub error: Option<String>,
    pub manual_rotation: bool,
}

pub struct VerifyDone {
    pub index: usize,
    pub rotation: u32,
    pub ocr: ocr::OcrResult,
    pub numbers: Vec<ocr::ScanNumber>,
    pub bidir_code: Option<String>,
    pub error: Option<String>,
    pub manual_rotation: bool,
}

pub struct AiDone {
    pub index: usize,
    pub assign: bool,
    pub path: String,
    pub rotation: u32,
    pub result: anyhow::Result<GeminiAnalysis>,
}

pub enum OcrMsg {
    Assign(AssignDone),
    Verify(VerifyDone),
    Ai(AiDone),
}

/// OCR the current photo's serial and all numeric tokens. When `fixed_rotation` is None it tries
/// the four orientations like the TUI; otherwise it only scans the user-chosen rotation.
pub fn run_assign_job(path: String, index: usize, meters: Vec<Meter>, fixed_rotation: Option<u32>) -> AssignDone {
    let p = Path::new(&path);
    let mut error = None;
    if let Some(rot) = fixed_rotation {
        let text = match ocr::ocr_serial_text_at(p, rot, false) {
            Ok(t) => t,
            Err(e) => {
                error = Some(e.to_string());
                String::new()
            }
        };
        let numbers = ocr::scan_numbers_at(p, rot).unwrap_or_default();
        return AssignDone { index, rotation: rot, text, numbers, error, manual_rotation: true };
    }
    let mut scans: Vec<(u32, String)> = Vec::new();
    let mut scan_error: Option<String> = None;
    for rotation in [0u32, 90, 180, 270] {
        match ocr::ocr_serial_text_at(p, rotation, true) {
            Ok(text) => {
                let quick_match = match_serial_text(&text, &meters);
                scans.push((rotation, text));
                if quick_match.confident_meter_id.is_some() {
                    break;
                }
            }
            Err(e) => {
                scan_error = Some(e.to_string());
                break;
            }
        }
    }
    let (rotation, text) = if scans.is_empty() {
        (0u32, String::new())
    } else {
        let (quick_rot, quick_res, quick_text) = {
            let (r, res, _) = choose_serial_rotation(&scans, &meters);
            let text = scans.iter().find(|(x, _)| *x == r).map(|(_, t)| t.clone()).unwrap_or_default();
            (r, res, text)
        };
        let has_match_evidence = quick_res.confident_meter_id.is_some() || !quick_res.guesses.is_empty();
        if has_match_evidence {
            let full = ocr::ocr_serial_text_at(p, quick_rot, false).unwrap_or(quick_text);
            (quick_rot, full)
        } else {
            let mut order = vec![quick_rot];
            for r in [0u32, 90, 180, 270] {
                if !order.contains(&r) {
                    order.push(r);
                }
            }
            let mut full_scans: Vec<(u32, String)> = Vec::new();
            for r in order {
                if let Ok(t) = ocr::ocr_serial_text_at(p, r, false) {
                    let res = match_serial_text(&t, &meters);
                    let cfe_candidate = suggest_serial_from_text(&t)
                        .first()
                        .map(|x| x.starts_with("CFE "))
                        .unwrap_or(false);
                    full_scans.push((r, t));
                    if res.confident_meter_id.is_some() {
                        break;
                    }
                    if cfe_candidate && res.guesses.is_empty() {
                        break;
                    }
                }
            }
            if full_scans.is_empty() {
                (quick_rot, quick_text)
            } else {
                let (rot, _, _) = choose_serial_rotation(&full_scans, &meters);
                let t = full_scans.iter().find(|(x, _)| *x == rot).map(|(_, t)| t.clone()).unwrap_or_default();
                (rot, t)
            }
        }
    };
    let numbers = ocr::scan_numbers_at(p, rotation).unwrap_or_default();
    if error.is_none() && scan_error.is_none() && text.is_empty() && numbers.is_empty() {
        // Not an error: the photo simply has no recognizable text.
    }
    if error.is_none() {
        error = scan_error.filter(|_| text.is_empty() && numbers.is_empty());
    }
    AssignDone { index, rotation, text, numbers, error, manual_rotation: false }
}

/// OCR the reading candidates, all numbers and (for bidirectional meters) the register code.
pub fn run_verify_job(path: String, index: usize, rotation: u32, bidir: bool, manual_rotation: bool) -> VerifyDone {
    let p = Path::new(&path);
    let mut error = None;
    let ocr = match ocr::ocr_photo_rotated(p, rotation) {
        Ok(r) => r,
        Err(e) => {
            error = Some(e.to_string());
            ocr::OcrResult::default()
        }
    };
    let numbers = ocr::scan_numbers_at(p, rotation).unwrap_or_default();
    let bidir_code = if bidir { ocr::detect_bidir_code_at(p, rotation) } else { None };
    VerifyDone { index, rotation, ocr, numbers, bidir_code, error, manual_rotation }
}
