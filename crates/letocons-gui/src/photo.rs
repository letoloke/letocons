//! Photo viewer (zoom/pan/rotate) and background OCR workers for the batch photo workflow.

use crate::ai::GeminiAnalysis;
use crate::imageutil as img;
use crate::theme::Palette;
use eframe::egui::{self, Color32, ColorImage, Context, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use image::imageops::FilterType;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ helpers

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
        match img::load_photo_rgb(Path::new(path), rotation) {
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

    /// Draw the zoomable/pannable photo (no OCR boxes on this branch).
    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) {
        let avail = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, Color32::from_rgb(12, 12, 18));
        let Some(tex_id) = self.texture.as_ref().map(|t| t.id()) else {
            let msg = self.error.clone().unwrap_or_else(|| "Cargando foto…".into());
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(14.0), palette.muted);
            return;
        };
        let (tw, th) = (self.tex_size[0].max(1) as f32, self.tex_size[1].max(1) as f32);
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
    }
}

// ------------------------------------------------------------------ background AI jobs

pub struct AiDone {
    pub index: usize,
    pub path: String,
    pub result: anyhow::Result<GeminiAnalysis>,
}

pub enum OcrMsg {
    Ai(AiDone),
}
