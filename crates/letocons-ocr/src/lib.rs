//! Best-effort meter OCR for the desktop app.
//!
//! The pipeline converts HEIC/HEIF with ImageMagick, builds several grayscale/cropped/thresholded
//! variants of the photo, runs Tesseract over each and ranks digit tokens. LCD seven-segment
//! digits are hard for general OCR, so the TUI treats the result as a *proposal*: the user always
//! confirms or corrects it, and candidates that are lower than the previous reading or implausibly
//! high are not offered as the default value.

use anyhow::{anyhow, Context, Result};
use image::imageops::{crop_imm, resize, rotate180, rotate270, rotate90, FilterType};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::process::Command;

/// Any numeric-looking token found during a full "scan all numbers" pass.
#[derive(Debug, Clone, PartialEq)]
pub struct ScanNumber {
    /// Raw OCR text, lightly cleaned for display (keeps hyphens/dots/spaces).
    pub text: String,
    /// Digits only (OCR-confusable letters mapped), suitable as a reading value.
    pub digits: String,
    /// Numeric string for pre-filling the reading field (keeps a decimal point/comma).
    pub value_text: String,
    pub confidence: f64,
    pub left_pct: u32,
    pub top_pct: u32,
    /// Approximate bounding box size in percent of the photo, when known.
    pub width_pct: u32,
    pub height_pct: u32,
    pub variants: usize,
}

/// Load a photo (EXIF-normalized), rotate it clockwise by `rotation` and return RGB pixels.
/// Used by the desktop GUI to render the photo and to align OCR overlays.
pub fn load_photo_rgb(path: &Path, rotation: u32) -> Result<(u32, u32, Vec<u8>)> {
    let img = load_image(path)?.to_rgb8();
    let rot = match rotation % 360 {
        90 => rotate90(&img),
        180 => rotate180(&img),
        270 => rotate270(&img),
        _ => img,
    };
    let (w, h) = rot.dimensions();
    Ok((w, h, rot.into_raw()))
}

/// Small RGB preview of a photo for inline terminal rendering (half-block cells).
#[derive(Debug, Clone)]
pub struct ImagePreview {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

/// Load a photo (EXIF-normalized, rotated by `rotation`), resize to fit within `max_w`×`max_h`,
/// and return its RGB pixels for inline TUI preview.
pub fn photo_preview(path: &Path, rotation: u32, max_w: u32, max_h: u32) -> Option<ImagePreview> {
    let img = load_image(path).ok()?.to_rgb8();
    let rot = match rotation % 360 {
        90 => rotate90(&img),
        180 => rotate180(&img),
        270 => rotate270(&img),
        _ => img,
    };
    let (w, h) = rot.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    let small = if scale < 0.999 {
        resize(&rot, nw, nh, FilterType::Triangle)
    } else {
        rot
    };
    let rgb = small.as_raw().clone();
    Some(ImagePreview { width: small.width(), height: small.height(), rgb })
}

#[derive(Debug, Clone, PartialEq)]
pub struct OcrCandidate {
    pub digits: String,
    pub value: f64,
    pub score: f64,
    pub confidence: f64,
    pub variants: usize,
}

#[derive(Debug, Clone, Default)]
pub struct OcrResult {
    pub candidates: Vec<OcrCandidate>,
    pub excerpts: Vec<String>,
}

impl OcrResult {
    pub fn top(&self) -> Option<&OcrCandidate> {
        self.candidates.first()
    }
}

pub fn load_image(path: &Path) -> Result<DynamicImage> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ["heic", "heif", "avif"].contains(&ext.as_str()) {
        return heic_with_imagemagick(path);
    }
    // image 0.25's plain `open` ignores EXIF orientation; decode through the decoder so phone
    // JPEGs/WebPs are normalized upright before any OCR or rotation trials.
    match (|| -> Result<DynamicImage> {
        let mut decoder = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
        let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut img = DynamicImage::from_decoder(decoder)?;
        img.apply_orientation(orientation);
        Ok(img)
    })() {
        Ok(img) => Ok(img),
        Err(_) => heic_with_imagemagick(path).with_context(|| format!("no se pudo abrir la imagen {}", path.display())),
    }
}

/// Rotate a grayscale photo clockwise by 0/90/180/270 degrees. Other values are normalized.
fn rotate_gray(gray: &GrayImage, rotation: u32) -> GrayImage {
    match rotation % 360 {
        90 => rotate90(gray),
        180 => rotate180(gray),
        270 => rotate270(gray),
        _ => gray.clone(),
    }
}

fn heic_with_imagemagick(path: &Path) -> Result<DynamicImage> {
    let out = Command::new("magick")
        .arg(path)
        .args(["-auto-orient", "-resize", "2400x2400>", "png:-"])
        .output()
        .context("se requiere ImageMagick (`magick`) para leer fotos HEIC/HEIF")?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(anyhow!("magick no pudo convertir la foto: {}", String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("")));
    }
    Ok(image::load_from_memory(&out.stdout).context("magick devolvió una imagen inválida")?)
}

fn fit_max_dim(img: &GrayImage, max_dim: u32) -> GrayImage {
    let (w, h) = img.dimensions();
    let m = w.max(h);
    if m <= max_dim || m == 0 {
        return img.clone();
    }
    let scale = max_dim as f32 / m as f32;
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    resize(img, nw, nh, FilterType::Lanczos3)
}

fn hist(img: &GrayImage) -> [u64; 256] {
    let mut h = [0u64; 256];
    for p in img.pixels() {
        h[p.0[0] as usize] += 1;
    }
    h
}

fn auto_level(img: &GrayImage) -> GrayImage {
    let hist = hist(img);
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return img.clone();
    }
    let low_cut = (total as f64 * 0.01) as u64;
    let high_cut = (total as f64 * 0.99) as u64;
    let mut acc = 0u64;
    let mut lo = 0u8;
    for (i, c) in hist.iter().enumerate() {
        acc += *c;
        if acc >= low_cut {
            lo = i as u8;
            break;
        }
    }
    let mut acc = 0u64;
    let mut hi = 255u8;
    for (i, c) in hist.iter().enumerate().rev() {
        acc += *c;
        if acc >= total - high_cut {
            hi = i as u8;
            break;
        }
    }
    if hi <= lo + 4 {
        return img.clone();
    }
    let mut out = img.clone();
    let span = (hi - lo) as f32;
    for p in out.pixels_mut() {
        let v = ((p.0[0].saturating_sub(lo) as f32 / span) * 255.0).clamp(0.0, 255.0);
        p.0[0] = v as u8;
    }
    out
}

fn otsu(img: &GrayImage) -> GrayImage {
    let hist = hist(img);
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return img.clone();
    }
    let sum_all: f64 = hist.iter().enumerate().map(|(i, c)| i as f64 * *c as f64).sum();
    let mut sum_b = 0.0f64;
    let mut w_b = 0u64;
    let mut best_var = -1.0f64;
    let mut threshold = 128u8;
    for (t, c) in hist.iter().enumerate() {
        w_b += *c;
        if w_b == 0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0 {
            break;
        }
        sum_b += t as f64 * *c as f64;
        let m_b = sum_b / w_b as f64;
        let m_f = (sum_all - sum_b) / w_f as f64;
        let var = w_b as f64 * w_f as f64 * (m_b - m_f) * (m_b - m_f);
        if var > best_var {
            best_var = var;
            threshold = t as u8;
        }
    }
    let mut out = img.clone();
    for p in out.pixels_mut() {
        p.0[0] = if p.0[0] > threshold { 255 } else { 0 };
    }
    out
}

fn save_png(img: &GrayImage, dir: &Path, name: &str) -> Result<std::path::PathBuf> {
    let path = dir.join(format!("{name}.png"));
    img.save(&path).with_context(|| format!("no se pudo escribir {}", path.display()))?;
    Ok(path)
}


// ------------------------------------------------------------------ seven-segment LCD reader

#[derive(Clone, Copy)]
struct SegBox {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

fn integral(img: &[u32], w: usize, h: usize) -> Vec<u32> {
    let mut out = vec![0u32; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row_sum = 0u32;
        for x in 0..w {
            row_sum += img[y * w + x];
            out[(y + 1) * (w + 1) + x + 1] = out[y * (w + 1) + x + 1] + row_sum;
        }
    }
    out
}

fn sum_rect(ii: &[u32], iw: usize, x0: i32, y0: i32, x1: i32, y1: i32) -> u32 {
    let w = (iw - 1) as i32;
    let h = (ii.len() / iw) as i32 - 1;
    let x0 = x0.clamp(0, w);
    let y0 = y0.clamp(0, h);
    let x1 = x1.clamp(0, w);
    let y1 = y1.clamp(0, h);
    if x1 <= x0 || y1 <= y0 {
        return 0;
    }
    let a = ii[y0 as usize * iw + x0 as usize];
    let b = ii[y0 as usize * iw + x1 as usize];
    let c = ii[y1 as usize * iw + x0 as usize];
    let d = ii[y1 as usize * iw + x1 as usize];
    d + a - b - c
}

fn decode_segments(on: &[bool; 7]) -> char {
    let table: [(&str, char); 10] = [
        ("ABCDEF", '0'),
        ("BC", '1'),
        ("ABDEG", '2'),
        ("ABCDG", '3'),
        ("BCFG", '4'),
        ("ACDFG", '5'),
        ("ACDEFG", '6'),
        ("ABC", '7'),
        ("ABCDEFG", '8'),
        ("ABCDFG", '9'),
    ];
    let mut present: Vec<char> = (0..7).filter(|i| on[*i]).map(|i| b"ABCDEFG"[i] as char).collect();
    present.sort_unstable();
    for (pat, digit) in table {
        let mut p: Vec<char> = pat.chars().collect();
        p.sort_unstable();
        if p == present {
            return digit;
        }
    }
    // Allow one misread segment.
    let mut best = '?';
    let mut best_d = 99;
    for (pat, digit) in table {
        let p: HashSet<char> = pat.chars().collect();
        let q: HashSet<char> = present.iter().copied().collect();
        let d = p.symmetric_difference(&q).count();
        if d < best_d {
            best_d = d;
            best = digit;
        }
    }
    if best_d <= 1 { best } else { '?' }
}

fn decode_group(dark: &[i16], gw: usize, gh: usize, group: &[SegBox]) -> Option<String> {
    // Segment regions as fractions of the digit bounding box (x0, y0, x1, y1).
    const SEGS: [(char, f32, f32, f32, f32); 7] = [
        ('A', 0.24, 0.06, 0.76, 0.20),
        ('B', 0.70, 0.16, 0.92, 0.42),
        ('C', 0.70, 0.58, 0.92, 0.84),
        ('D', 0.24, 0.80, 0.76, 0.94),
        ('E', 0.08, 0.58, 0.30, 0.84),
        ('F', 0.08, 0.16, 0.30, 0.42),
        ('G', 0.24, 0.43, 0.76, 0.57),
    ];
    let mut out = String::new();
    for b in group {
        let mut scores = [0.0f64; 7];
        for (i, (_, fx0, fy0, fx1, fy1)) in SEGS.iter().enumerate() {
            let sx0 = (b.x as f32 + fx0 * b.w as f32).round() as i32;
            let sx1 = ((b.x as f32 + fx1 * b.w as f32).round() as i32).max(sx0 + 1);
            let sy0 = (b.y as f32 + fy0 * b.h as f32).round() as i32;
            let sy1 = ((b.y as f32 + fy1 * b.h as f32).round() as i32).max(sy0 + 1);
            let mut sum = 0.0f64;
            let mut n = 0u32;
            for y in sy0.max(0)..sy1.min(gh as i32) {
                for x in sx0.max(0)..sx1.min(gw as i32) {
                    sum += dark[y as usize * gw + x as usize] as f64;
                    n += 1;
                }
            }
            scores[i] = if n > 0 { sum / n as f64 } else { 0.0 };
        }
        let mx = scores.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let mn = scores.iter().cloned().fold(f64::INFINITY, f64::min);
        let thr = if mx - mn > 4.0 { (mx + mn) / 2.0 } else { mx * 0.5 };
        let mut on = [false; 7];
        for i in 0..7 {
            on[i] = scores[i] > thr.max(4.0);
        }
        let d = decode_segments(&on);
        out.push(d);
    }
    if out.len() >= 5 && out.len() <= 6 && !out.contains('?') {
        Some(out)
    } else {
        None
    }
}

/// Read seven-segment LCD digits. Runs a small ensemble of adaptive-threshold and dilation settings
/// and votes on 5/6-digit strings. Works well on clear LCD displays; returns nothing otherwise.
fn seven_segment_candidates(gray: &GrayImage) -> Vec<OcrCandidate> {
    let (w, h) = gray.dimensions();
    if w < 200 || h < 200 {
        return Vec::new();
    }
    // Work at phone-preview resolution; parameters below are tuned for a ~900 px wide image.
    let gw = 900u32;
    let gh = (h as f32 * gw as f32 / w as f32).round().max(1.0) as u32;
    let small = resize(gray, gw, gh, FilterType::Triangle);
    let (w, h) = small.dimensions();
    let x0 = (w as f32 * 0.03) as u32;
    let x1 = (w as f32 * 0.97) as u32;
    let y0 = (h as f32 * 0.40) as u32;
    let y1 = (h as f32 * 0.90) as u32;
    let cw = (x1 - x0) as usize;
    let ch = (y1 - y0) as usize;
    if cw < 100 || ch < 80 {
        return Vec::new();
    }
    let mut src: Vec<u32> = Vec::with_capacity(cw * ch);
    for y in 0..ch {
        for x in 0..cw {
            src.push(small.get_pixel(x0 + x as u32, y0 + y as u32).0[0] as u32);
        }
    }
    let src_i = integral(&src, cw, ch);
    let mut votes: HashMap<String, usize> = HashMap::new();

    for radius in [10i32, 15, 20] {
        // Local mean and dark = local_mean − gray.
        let mut dark = vec![0i16; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                let xi = x as i32;
                let yi = y as i32;
                let area = ((2 * radius + 1) * (2 * radius + 1)) as f64;
                let mean = sum_rect(&src_i, cw + 1, xi - radius, yi - radius, xi + radius + 1, yi + radius + 1) as f64 / area;
                dark[y * cw + x] = (mean - src[y * cw + x] as f64).round() as i16;
            }
        }
        for c in [6i16, 10, 14] {
            for (rx, ry) in [(2i32, 1i32), (3, 2), (4, 2), (4, 3)] {
                // Mask of dark pixels.
                let mask: Vec<u32> = dark.iter().map(|d| if *d > c { 1 } else { 0 }).collect();
                let mask_i = integral(&mask, cw, ch);
                // Dilated mask: any set pixel within a (2rx+1)×(2ry+1) window.
                let mut dmask = vec![0u8; cw * ch];
                for y in 0..ch {
                    for x in 0..cw {
                        let xi = x as i32;
                        let yi = y as i32;
                        let cnt = sum_rect(&mask_i, cw + 1, xi - rx, yi - ry, xi + rx + 1, yi + ry + 1);
                        if cnt > 0 {
                            dmask[y * cw + x] = 1;
                        }
                    }
                }
                // Connected components (4-neighbour).
                let mut labels = vec![0u32; cw * ch];
                let mut next = 0u32;
                let mut comps: Vec<SegBox> = Vec::new();
                let min_h = (h as f32 * 0.032) as u32;
                for sy in 0..ch {
                    for sx in 0..cw {
                        if dmask[sy * cw + sx] == 0 || labels[sy * cw + sx] != 0 {
                            continue;
                        }
                        next += 1;
                        let mut q = VecDeque::new();
                        q.push_back((sx, sy));
                        labels[sy * cw + sx] = next;
                        let (mut minx, mut maxx, mut miny, mut maxy) = (sx, sx, sy, sy);
                        while let Some((cx, cy)) = q.pop_front() {
                            minx = minx.min(cx);
                            maxx = maxx.max(cx);
                            miny = miny.min(cy);
                            maxy = maxy.max(cy);
                            if cx + 1 < cw && dmask[cy * cw + cx + 1] != 0 && labels[cy * cw + cx + 1] == 0 {
                                labels[cy * cw + cx + 1] = next;
                                q.push_back((cx + 1, cy));
                            }
                            if cx > 0 && dmask[cy * cw + cx - 1] != 0 && labels[cy * cw + cx - 1] == 0 {
                                labels[cy * cw + cx - 1] = next;
                                q.push_back((cx - 1, cy));
                            }
                            if cy + 1 < ch && dmask[(cy + 1) * cw + cx] != 0 && labels[(cy + 1) * cw + cx] == 0 {
                                labels[(cy + 1) * cw + cx] = next;
                                q.push_back((cx, cy + 1));
                            }
                            if cy > 0 && dmask[(cy - 1) * cw + cx] != 0 && labels[(cy - 1) * cw + cx] == 0 {
                                labels[(cy - 1) * cw + cx] = next;
                                q.push_back((cx, cy - 1));
                            }
                        }
                        let bw = (maxx - minx + 1) as u32;
                        let bh = (maxy - miny + 1) as u32;
                        if bh >= min_h && (0.12..1.3).contains(&(bw as f32 / bh as f32)) && bw < (w as f32 * 0.2) as u32 {
                            comps.push(SegBox { x: (minx as u32) + x0, y: (miny as u32) + y0, w: bw, h: bh });
                        }
                    }
                }
                comps.sort_by_key(|b| b.x);
                // Chain components into groups of similarly sized digits on the same row.
                let mut groups: Vec<Vec<SegBox>> = Vec::new();
                for b in comps {
                    let mut placed = false;
                    for g in groups.iter_mut() {
                        let r = *g.last().unwrap();
                        let rh = r.h.max(b.h) as f32;
                        let rc = r.y as f32 + r.h as f32 / 2.0;
                        let bc = b.y as f32 + b.h as f32 / 2.0;
                        let gap = b.x as f32 - (r.x + r.w) as f32;
                        if (r.h as f32 - b.h as f32).abs() < 0.3 * rh && (rc - bc).abs() < 0.6 * rh && gap > 0.0 && gap < 1.0 * r.h as f32 {
                            g.push(b);
                            placed = true;
                            break;
                        }
                    }
                    if !placed {
                        groups.push(vec![b]);
                    }
                }
                for g in groups {
                    if g.len() < 5 || g.len() > 6 {
                        continue;
                    }
                    let cy = g.iter().map(|b| b.y as f32 + b.h as f32 / 2.0).sum::<f32>() / g.len() as f32 / h as f32;
                    if !(0.45..0.93).contains(&cy) {
                        continue;
                    }
                    let rel: Vec<SegBox> = g
                        .iter()
                        .map(|b| SegBox { x: b.x - x0, y: b.y - y0, w: b.w, h: b.h })
                        .collect();
                    if let Some(s) = decode_group(&dark, cw, ch, &rel) {
                        *votes.entry(s).or_insert(0) += 1;
                    }
                }
            }
        }
    }
    let mut out: Vec<OcrCandidate> = votes
        .into_iter()
        .map(|(digits, n)| OcrCandidate {
            value: digits.parse::<f64>().unwrap_or(f64::NAN),
            digits,
            score: 180.0 + n as f64 * 8.0,
            confidence: 99.0,
            variants: n,
        })
        .filter(|c| c.value.is_finite())
        .collect();
    out.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(6);
    out
}

struct TsvWord {
    text: String,
    conf: f64,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

fn run_tesseract(png: &Path, psm: u32) -> Result<Vec<TsvWord>> {
    let out = Command::new("tesseract")
        .arg(png)
        .args(["stdout", "--psm", &psm.to_string(), "-l", "eng", "tsv"])
        .env("OMP_THREAD_LIMIT", "1")
        .output()
        .context("se requiere tesseract (paquete tesseract y tesseract-data-eng)")?;
    if !out.status.success() {
        return Err(anyhow!("tesseract falló: {}", String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("")));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut words = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i == 0 {
            continue; // header
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 12 || cols[0] != "5" {
            continue;
        }
        let conf: f64 = cols[10].parse().unwrap_or(-1.0);
        let w = cols[11].trim();
        if w.is_empty() || conf < 0.0 {
            continue;
        }
        let left = cols[6].parse().unwrap_or(0);
        let top = cols[7].parse().unwrap_or(0);
        let width = cols[8].parse().unwrap_or(0);
        let height = cols[9].parse().unwrap_or(0);
        words.push(TsvWord {
            text: w.to_string(),
            conf,
            left,
            top,
            width,
            height,
        });
    }
    Ok(words)
}

fn run_tesseract_text(png: &Path, psm: u32) -> Result<String> {
    let out = Command::new("tesseract")
        .arg(png)
        .args(["stdout", "--psm", &psm.to_string(), "-l", "eng"])
        .env("OMP_THREAD_LIMIT", "1")
        .output()
        .context("se requiere tesseract (paquete tesseract y tesseract-data-eng)")?;
    if !out.status.success() {
        return Err(anyhow!("tesseract falló: {}", String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("")));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn clean_scan_token(raw: &str) -> String {
    raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.' && c != ',')
        .to_string()
}

fn scan_digits(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        let d = match ch {
            '0'..='9' => Some(ch),
            'O' | 'o' | 'Q' | 'D' => Some('0'),
            'I' | 'l' | 'i' | '|' | '!' => Some('1'),
            'Z' | 'z' => Some('2'),
            'S' | 's' => Some('5'),
            'G' | 'b' => Some('6'),
            'T' | 't' | '?' => Some('7'),
            'B' => Some('8'),
            'g' | 'q' => Some('9'),
            _ => None,
        };
        if let Some(d) = d {
            out.push(d);
        }
    }
    out
}

fn scan_value_text(raw: &str, digits: &str) -> String {
    let t = raw.trim().replace(',', ".");
    if !t.is_empty()
        && t.chars().all(|c| c.is_ascii_digit() || c == '.')
        && t.matches('.').count() <= 1
        && !t.starts_with('.')
        && !t.ends_with('.')
    {
        t
    } else {
        digits.to_string()
    }
}

/// Scan the photo and return every numeric-looking OCR token, deduplicated and ranked by
/// confidence. Used so the human can pick which token is the serial and which is the reading.
pub fn scan_numbers_at(path: &Path, rotation: u32) -> Result<Vec<ScanNumber>> {
    if !path.exists() {
        return Err(anyhow!("la foto no existe: {}", path.display()));
    }
    let img = load_image(path)?;
    let gray = rotate_gray(&fit_max_dim(&img.to_luma8(), 1800), rotation);
    let (w, h) = gray.dimensions();
    let tmp = tempfile::tempdir().context("no se pudo crear un directorio temporal")?;
    let full = auto_level(&gray);
    let bin = otsu(&full);
    let variants: [(&str, &GrayImage, u32); 3] = [
        ("scan-full-11", &full, 11),
        ("scan-full-6", &full, 6),
        ("scan-bin-11", &bin, 11),
    ];
    let mut found: HashMap<String, ScanNumber> = HashMap::new();
    for (i, (_, image, psm)) in variants.iter().enumerate() {
        let png = save_png(image, tmp.path(), &format!("scan{i}"))?;
        let words = match run_tesseract(&png, *psm) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        for word in words {
            let raw = clean_scan_token(&word.text);
            if raw.is_empty() || word.conf < 5.0 {
                continue;
            }
            let digits = scan_digits(&raw);
            let actual_digits = raw.chars().filter(|c| c.is_ascii_digit()).count();
            if digits.len() < 2 || actual_digits == 0 {
                continue;
            }
            let key: String = raw
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .map(|c| c.to_ascii_uppercase())
                .collect();
            if key.is_empty() {
                continue;
            }
            let left_pct = ((word.left as f64 / w.max(1) as f64) * 100.0).round().clamp(0.0, 100.0) as u32;
            let top_pct = ((word.top as f64 / h.max(1) as f64) * 100.0).round().clamp(0.0, 100.0) as u32;
            let width_pct = ((word.width as f64 / w.max(1) as f64) * 100.0).round().clamp(1.0, 100.0) as u32;
            let height_pct = ((word.height as f64 / h.max(1) as f64) * 100.0).round().clamp(1.0, 100.0) as u32;
            let value_text = scan_value_text(&raw, &digits);
            match found.entry(key) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(ScanNumber {
                        text: raw,
                        digits,
                        value_text,
                        confidence: word.conf,
                        left_pct,
                        top_pct,
                        width_pct,
                        height_pct,
                        variants: 1,
                    });
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    let entry = o.get_mut();
                    entry.variants += 1;
                    if word.conf > entry.confidence {
                        entry.text = raw;
                        entry.digits = digits;
                        entry.value_text = value_text;
                        entry.confidence = word.conf;
                        entry.left_pct = left_pct;
                        entry.top_pct = top_pct;
                        entry.width_pct = width_pct;
                        entry.height_pct = height_pct;
                    }
                }
            }
        }
    }
    let mut out: Vec<ScanNumber> = found.into_values().collect();
    out.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.digits.len().cmp(&a.digits.len()))
            .then_with(|| a.text.cmp(&b.text))
    });
    out.truncate(40);
    Ok(out)
}

/// Map a small CFE bidirectional LCD register code (under `kW` on MIAL CP-20SE-12S etc.)
/// to a register role. 1/01 = received/consumed, 23 (or 2/2.8.0) = delivered/exported.
pub fn bidir_register_role(raw: &str) -> Option<&'static str> {
    let t: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect::<String>()
        .to_ascii_uppercase();
    let t = t.trim_matches('.');
    match t {
        "1" | "01" | "001" => Some("consumption"),
        "23" | "023" | "2" | "02" | "002" | "2.8.0" | "2.8" | "280" | "28" => Some("export"),
        _ => None,
    }
}

fn gray_percentile(img: &GrayImage, pct: f64) -> u8 {
    let hist = hist(img);
    let total: u64 = hist.iter().sum();
    if total == 0 {
        return 128;
    }
    let target = (total as f64 * pct.clamp(0.0, 1.0)) as u64;
    let mut acc = 0u64;
    for (i, c) in hist.iter().enumerate() {
        acc += *c;
        if acc >= target {
            return i as u8;
        }
    }
    255
}

fn find_lcd_bbox(gray: &GrayImage) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = gray.dimensions();
    if w < 100 || h < 100 {
        return None;
    }
    let sw = 450u32;
    let sh = ((h as f32 * sw as f32 / w as f32).round() as u32).max(1);
    let small = resize(gray, sw, sh, FilterType::Triangle);
    let threshold = gray_percentile(&small, 0.15).max(40);
    let y0 = (sh as f32 * 0.32) as u32;
    let y1 = (sh as f32 * 0.93) as u32;
    let x0 = (sw as f32 * 0.02) as u32;
    let x1 = (sw as f32 * 0.98) as u32;
    let cw = (x1.saturating_sub(x0)) as usize;
    let ch = (y1.saturating_sub(y0)) as usize;
    if cw < 50 || ch < 30 {
        return None;
    }
    let mut mask = vec![false; cw * ch];
    for yy in 0..ch {
        for xx in 0..cw {
            if small.get_pixel(x0 + xx as u32, y0 + yy as u32).0[0] <= threshold {
                mask[yy * cw + xx] = true;
            }
        }
    }
    let mut seen = vec![false; cw * ch];
    let mut best: Option<(u64, u32, u32, u32, u32)> = None;
    for sy in 0..ch {
        for sx in 0..cw {
            let idx = sy * cw + sx;
            if !mask[idx] || seen[idx] {
                continue;
            }
            let mut q = VecDeque::new();
            q.push_back((sx, sy));
            seen[idx] = true;
            let (mut minx, mut maxx, mut miny, mut maxy) = (sx, sx, sy, sy);
            let mut area = 0u64;
            while let Some((cx, cy)) = q.pop_front() {
                area += 1;
                minx = minx.min(cx);
                maxx = maxx.max(cx);
                miny = miny.min(cy);
                maxy = maxy.max(cy);
                if cx + 1 < cw && mask[cy * cw + cx + 1] && !seen[cy * cw + cx + 1] {
                    seen[cy * cw + cx + 1] = true;
                    q.push_back((cx + 1, cy));
                }
                if cx > 0 && mask[cy * cw + cx - 1] && !seen[cy * cw + cx - 1] {
                    seen[cy * cw + cx - 1] = true;
                    q.push_back((cx - 1, cy));
                }
                if cy + 1 < ch && mask[(cy + 1) * cw + cx] && !seen[(cy + 1) * cw + cx] {
                    seen[(cy + 1) * cw + cx] = true;
                    q.push_back((cx, cy + 1));
                }
                if cy > 0 && mask[(cy - 1) * cw + cx] && !seen[(cy - 1) * cw + cx] {
                    seen[(cy - 1) * cw + cx] = true;
                    q.push_back((cx, cy - 1));
                }
            }
            let bw = (maxx - minx + 1) as u32;
            let bh = (maxy - miny + 1) as u32;
            if bw < (sw as f32 * 0.20) as u32 || bh < (sh as f32 * 0.05) as u32 {
                continue;
            }
            let aspect = bw as f32 / bh.max(1) as f32;
            if !(1.2..=6.5).contains(&aspect) {
                continue;
            }
            let fill = area as f32 / (bw * bh) as f32;
            if fill < 0.35 {
                continue;
            }
            if best.as_ref().map(|(a, ..)| area > *a).unwrap_or(true) {
                best = Some((area, (minx as u32 + x0), (miny as u32 + y0), bw, bh));
            }
        }
    }
    best.map(|(_, bx, by, bw, bh)| {
        let sx = w as f32 / sw as f32;
        let sy = h as f32 / sh as f32;
        (
            (bx as f32 * sx).round() as u32,
            (by as f32 * sy).round() as u32,
            (bw as f32 * sx).round() as u32,
            (bh as f32 * sy).round() as u32,
        )
    })
}

fn run_tesseract_digits(png: &Path) -> Option<String> {
    let out = Command::new("tesseract")
        .arg(png)
        .args([
            "stdout",
            "--psm",
            "8",
            "-l",
            "eng",
            "--dpi",
            "300",
            "-c",
            "tessedit_char_whitelist=0123456789",
        ])
        .env("OMP_THREAD_LIMIT", "1")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).chars().filter(|c| c.is_ascii_digit()).collect())
}

/// Best-effort detection of the small bidirectional register code beside the LCD reading.
/// Finds the LCD dark rectangle, crops its lower-right corner (below `kW`), thresholds it and
/// OCRs small digits with a digit whitelist. Returns a canonical code from `bidir_register_role`.
pub fn detect_bidir_code_at(path: &Path, rotation: u32) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let img = load_image(path).ok()?;
    let gray = rotate_gray(&fit_max_dim(&img.to_luma8(), 1800), rotation);
    let (gw, gh) = gray.dimensions();
    let (lx, ly, lw, lh) = find_lcd_bbox(&gray)?;
    // On MIAL CP-20SE-12S the small register code sits below `kW` in the right side of the LCD.
    let x0 = (lx as f32 + lw as f32 * 0.72).clamp(0.0, gw as f32 - 1.0) as u32;
    let y0 = (ly as f32 + lh as f32 * 0.62).clamp(0.0, gh as f32 - 1.0) as u32;
    let x1 = (lx as f32 + lw as f32 * 0.875).clamp(0.0, gw as f32) as u32;
    let y1 = (ly as f32 + lh as f32 * 0.98).clamp(0.0, gh as f32) as u32;
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return None;
    }
    let crop = auto_level(&crop_imm(&gray, x0, y0, x1 - x0, y1 - y0).to_image());
    let scale = (900.0 / crop.width().max(1) as f32).clamp(2.0, 5.0);
    let up = resize(
        &crop,
        ((crop.width() as f32 * scale).round() as u32).max(1),
        ((crop.height() as f32 * scale).round() as u32).max(1),
        FilterType::Lanczos3,
    );
    let tmp = tempfile::tempdir().ok()?;
    let mut votes: HashMap<String, usize> = HashMap::new();
    let try_threshold = |pct: f32, votes: &mut HashMap<String, usize>| -> Option<()> {
        let cut = (255.0 * pct).round() as u8;
        let mut bin = up.clone();
        for p in bin.pixels_mut() {
            p.0[0] = if p.0[0] > cut { 255 } else { 0 };
        }
        let png = save_png(&bin, tmp.path(), &format!("code{}", (pct * 100.0) as u32)).ok()?;
        if let Some(digits) = run_tesseract_digits(&png) {
            if bidir_register_role(&digits).is_some() {
                *votes.entry(digits).or_insert(0) += 1;
            }
        }
        Some(())
    };
    for pct in [0.30f32, 0.32] {
        try_threshold(pct, &mut votes)?;
    }
    if votes.is_empty() {
        for pct in [0.28f32, 0.34] {
            try_threshold(pct, &mut votes)?;
        }
    }
    let mut best: Option<(usize, String)> = None;
    let mut tie = false;
    for (code, count) in votes {
        match &best {
            Some((bc, _)) if *bc > count => {}
            Some((bc, _)) if *bc < count => {
                best = Some((count, code));
                tie = false;
            }
            Some(_) => tie = true,
            None => best = Some((count, code)),
        }
    }
    if tie {
        return None;
    }
    best.map(|(_, code)| code)
}

/// OCR the printed label text of a meter photo at a given clockwise rotation.
///
/// `quick = true` runs a single whole-image pass (used to screen the four orientations);
/// `quick = false` runs the fuller ensemble for the chosen orientation.
pub fn ocr_serial_text_at(path: &Path, rotation: u32, quick: bool) -> Result<String> {
    if !path.exists() {
        return Err(anyhow!("la foto no existe: {}", path.display()));
    }
    let img = load_image(path)?;
    let gray = rotate_gray(&fit_max_dim(&img.to_luma8(), 1800), rotation);
    let (w, h) = gray.dimensions();
    let tmp = tempfile::tempdir().context("no se pudo crear un directorio temporal")?;

    // Printed labels are usually in the upper two thirds; include the whole image too
    // (some water meters print the serial on the body below the dial).
    let full = auto_level(&gray);
    let full_bin = otsu(&full);
    let top_h = ((h as f32 * 0.70) as u32).max(1);
    let top = auto_level(&crop_imm(&gray, 0, 0, w, top_h).to_image());

    let mut variants: Vec<(&str, &GrayImage, u32)> = Vec::new();
    if quick {
        variants.push(("label-quick-11", &full, 11));
    } else {
        variants.push(("label-full-11", &full, 11));
        variants.push(("label-full-6", &full, 6));
        variants.push(("label-bin-11", &full_bin, 11));
        variants.push(("label-top-6", &top, 6));
    }
    let mut texts: Vec<String> = Vec::new();
    for (i, (_, image, psm)) in variants.iter().enumerate() {
        let png = save_png(image, tmp.path(), &format!("label{i}"))?;
        if let Ok(t) = run_tesseract_text(&png, *psm) {
            let t = t.trim();
            if !t.is_empty() {
                texts.push(t.to_string());
            }
        }
    }
    if texts.is_empty() {
        // If tesseract itself is missing, surface the error instead of silently treating
        // every photo as "no serial found".
        let png = save_png(&full, tmp.path(), "label-check")?;
        let _ = run_tesseract_text(&png, 11)?;
    }
    Ok(texts.join("\n"))
}

/// OCR the upright orientation's label text (wrapper kept for CLI/tests).
pub fn ocr_serial_text(path: &Path) -> Result<String> {
    ocr_serial_text_at(path, 0, false)
}

/// Convert a token like `O26367`, `l2O`, `S60` into digits. Returns `None` when the token contains
/// characters that cannot plausibly be a register digit.
fn digits_from_token(raw: &str) -> Option<String> {
    let mut out = String::new();
    for ch in raw.chars() {
        let d = match ch {
            '0'..='9' => ch,
            'O' | 'o' | 'Q' | 'D' => '0',
            'I' | 'l' | 'i' | '|' | '!' => '1',
            'Z' | 'z' => '2',
            'S' | 's' => '5',
            'G' | 'b' => '6',
            'T' | 't' | '?' => '7',
            'B' => '8',
            'g' | 'q' => '9',
            _ => return None,
        };
        out.push(d);
    }
    Some(out)
}

fn score_word(
    word: &TsvWord,
    img_w: u32,
    img_h: u32,
    expected_digits: usize,
    variant_weight: f64,
) -> Option<(String, f64)> {
    let digits = digits_from_token(&word.text)?;
    let len = digits.len();
    if len < 4 || len > 9 {
        return None;
    }
    // Reject barcode/line noise such as "Illllll" or "lllll": real OCR digit tokens contain mostly
    // actual digits. (A digit misread as O/I/S/B is still accepted.)
    let actual_digits = word.text.chars().filter(|c| c.is_ascii_digit()).count();
    if actual_digits < 3 || (actual_digits as f64 / len as f64) < 0.5 {
        return None;
    }
    if actual_digits < len && word.text.chars().all(|c| c.eq_ignore_ascii_case(&word.text.chars().next().unwrap_or(' '))) {
        return None;
    }
    let mut score = 20.0 + variant_weight * 10.0 + word.conf * 0.2;
    if expected_digits > 0 {
        if len == expected_digits {
            score += 40.0;
        } else {
            score -= 7.0 * (len as f64 - expected_digits as f64).abs();
        }
    } else {
        score += match len {
            5..=7 => 14.0,
            8 => 8.0,
            4 => 2.0,
            _ => -4.0,
        };
    }
    let yc = (word.top as f64 + word.height as f64 / 2.0) / img_h.max(1) as f64;
    let xc = (word.left as f64 + word.width as f64 / 2.0) / img_w.max(1) as f64;
    if (0.32..=0.92).contains(&yc) {
        score += 8.0;
    } else if (0.15..=0.97).contains(&yc) {
        score += 2.0;
    } else {
        score -= 4.0;
    }
    if (0.12..=0.88).contains(&xc) {
        score += 2.0;
    }
    score += (word.height as f64 / 9.0).min(14.0);
    let ambiguous = word
        .text
        .chars()
        .filter(|c| !c.is_ascii_digit())
        .count() as f64;
    score -= ambiguous * 4.0;
    Some((digits, score))
}

/// Run reading OCR over an upright photo and return ranked digit candidates.
pub fn ocr_photo(path: &Path) -> Result<OcrResult> {
    ocr_photo_rotated(path, 0)
}

/// Run reading OCR after rotating the (EXIF-normalized) photo clockwise by `rotation` degrees.
pub fn ocr_photo_rotated(path: &Path, rotation: u32) -> Result<OcrResult> {
    if !path.exists() {
        return Err(anyhow!("la foto no existe: {}", path.display()));
    }
    let img = load_image(path)?;
    let gray = rotate_gray(&fit_max_dim(&img.to_luma8(), 1600), rotation);
    let (w, h) = gray.dimensions();

    // Fast, specialized pass for seven-segment LCD meters.
    let candidates = seven_segment_candidates(&gray);
    let mut excerpts: Vec<String> = Vec::new();
    if !candidates.is_empty() {
        excerpts.push(format!("lector de 7 segmentos: {} candidato(s)", candidates.len()));
        // Seven-segment candidates are far more reliable than general OCR on these displays.
        // Add a short tesseract pass only when no seven-segment reading was found.
        return Ok(OcrResult { candidates, excerpts });
    }

    let tmp = tempfile::tempdir().context("no se pudo crear un directorio temporal")?;

    // Build variants: (name, image, psm, weight)
    let mut variants: Vec<(String, GrayImage, u32, f64)> = Vec::new();
    variants.push(("full-11".into(), gray.clone(), 11, 1.0));

    // Region of the photo where LCD registers usually are (lower-middle band).
    let bx = (w as f32 * 0.05) as u32;
    let by = (h as f32 * 0.35) as u32;
    let bw = ((w as f32 * 0.90) as u32).min(w.saturating_sub(bx)).max(1);
    let bh = ((h as f32 * 0.57) as u32).min(h.saturating_sub(by)).max(1);
    let band = crop_imm(&gray, bx, by, bw, bh).to_image();
    let band = auto_level(&band);
    let up = if band.width() < 1400 {
        let s = 1400.0 / band.width() as f32;
        resize(&band, (band.width() as f32 * s) as u32, (band.height() as f32 * s) as u32, FilterType::Lanczos3)
    } else {
        band.clone()
    };
    variants.push(("band-8".into(), up.clone(), 8, 1.1));
    let band_bin = otsu(&up);
    variants.push(("band-bin-8".into(), band_bin.clone(), 8, 1.0));

    // Lower strip: if the band missed the display.
    let ly = (h as f32 * 0.48) as u32;
    let lower = crop_imm(&gray, 0, ly, w, h.saturating_sub(ly).max(1)).to_image();
    variants.push(("lower-11".into(), auto_level(&lower), 11, 0.8));

    let mut agg: HashMap<String, (f64, f64, HashSet<String>)> = HashMap::new();
    for (idx, (name, vimg, psm, weight)) in variants.iter().enumerate() {
        let png = save_png(vimg, tmp.path(), &format!("v{idx}"))?;
        let words = match run_tesseract(&png, *psm) {
            Ok(w) => w,
            Err(e) => return Err(e),
        };
        let (vw, vh) = vimg.dimensions();
        let mut line_words: Vec<String> = Vec::new();
        for word in &words {
            if let Some((digits, score)) = score_word(word, vw, vh, 0, *weight) {
                let entry = agg.entry(digits).or_insert((0.0, 0.0, HashSet::new()));
                entry.0 = entry.0.max(score);
                entry.1 = entry.1.max(word.conf);
                entry.2.insert(name.clone());
                line_words.push(word.text.clone());
            }
        }
        if !line_words.is_empty() && excerpts.len() < 6 {
            excerpts.push(format!("{name} (psm {psm}): {}", line_words.join(" · ")));
        }
    }
    let mut candidates: Vec<OcrCandidate> = agg
        .into_iter()
        .map(|(digits, (best, conf, vars))| OcrCandidate {
            value: digits.parse::<f64>().unwrap_or(f64::NAN),
            digits,
            score: best + vars.len() as f64 * 3.0,
            confidence: conf,
            variants: vars.len(),
        })
        .filter(|c| c.value.is_finite())
        .collect();
    candidates.extend(seven_segment_candidates(&gray));
    candidates.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    candidates.truncate(12);
    Ok(OcrResult { candidates, excerpts })
}

/// Pick the best candidate for a given expected digit count (0 = any) and an optional previous
/// register value. Candidates lower than the previous reading or implausibly far above it are
/// skipped, because meter registers only move forward.
pub fn best_valid_candidate<'a>(
    result: &'a OcrResult,
    expected_digits: usize,
    previous: Option<f64>,
    days_since_previous: i64,
) -> Option<&'a OcrCandidate> {
    let mut ranked: Vec<&OcrCandidate> = result.candidates.iter().collect();
    ranked.sort_by(|a, b| {
        let sa = adjusted_score(a, expected_digits, previous, days_since_previous);
        let sb = adjusted_score(b, expected_digits, previous, days_since_previous);
        sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
    });
    ranked.into_iter().find(|c| validity(c, previous, days_since_previous).0)
}

fn validity(c: &OcrCandidate, previous: Option<f64>, days: i64) -> (bool, f64) {
    match previous {
        None => (true, 0.0),
        Some(prev) => {
            let max_delta = 500.0 * days.max(1) as f64 + 100.0;
            let delta = c.value - prev;
            (delta >= 0.0 && delta <= max_delta, 0.0)
        }
    }
}

pub fn adjusted_score(c: &OcrCandidate, expected_digits: usize, previous: Option<f64>, days: i64) -> f64 {
    let (ok, _) = validity(c, previous, days);
    let mut s = c.score;
    if !ok {
        s -= 1000.0;
    }
    if expected_digits > 0 {
        s -= 8.0 * (c.digits.len() as f64 - expected_digits as f64).abs();
    }
    s
}

pub fn candidate_is_valid(c: &OcrCandidate, previous: Option<f64>, days: i64) -> bool {
    validity(c, previous, days).0
}


// ------------------------------------------------------------------ EXIF capture date (JPEG/TIFF)

fn exif_u16(b: &[u8], off: usize, le: bool) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(if le { u16::from_le_bytes([s[0], s[1]]) } else { u16::from_be_bytes([s[0], s[1]]) })
}

fn exif_u32(b: &[u8], off: usize, le: bool) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(if le { u32::from_le_bytes([s[0], s[1], s[2], s[3]]) } else { u32::from_be_bytes([s[0], s[1], s[2], s[3]]) })
}

fn exif_ifd_entry(b: &[u8], dir_off: usize, le: bool, tag: u16) -> Option<usize> {
    let count = exif_u16(b, dir_off, le)? as usize;
    if count > 1024 {
        return None;
    }
    for i in 0..count {
        let e = dir_off.checked_add(2 + i * 12)?;
        if exif_u16(b, e, le)? == tag {
            return Some(e);
        }
    }
    None
}

fn exif_entry_ascii(b: &[u8], entry_off: usize, le: bool) -> Option<String> {
    let typ = exif_u16(b, entry_off + 2, le)?;
    if typ != 2 {
        return None;
    }
    let count = exif_u32(b, entry_off + 4, le)? as usize;
    if count == 0 || count > 128 {
        return None;
    }
    let start = if count <= 4 { entry_off + 8 } else { exif_u32(b, entry_off + 8, le)? as usize };
    let raw = b.get(start..start.checked_add(count)?)?;
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    Some(String::from_utf8_lossy(&raw[..end]).trim().to_string())
}

fn exif_ifd_datetime(b: &[u8], dir_off: usize, le: bool, tag: u16) -> Option<String> {
    let e = exif_ifd_entry(b, dir_off, le, tag)?;
    let s = exif_entry_ascii(b, e, le)?;
    if s.is_empty() { None } else { Some(s) }
}

fn parse_tiff_datetime(b: &[u8]) -> Option<String> {
    if b.len() < 8 {
        return None;
    }
    let le = match &b[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    if exif_u16(b, 2, le)? != 42 {
        return None;
    }
    let ifd0 = exif_u32(b, 4, le)? as usize;
    let mut original: Option<String> = None;
    let mut digitized: Option<String> = None;
    let mut fallback: Option<String> = None;
    if let Some(e) = exif_ifd_entry(b, ifd0, le, 0x8769) {
        if let Some(ptr) = exif_u32(b, e + 8, le) {
            let ptr = ptr as usize;
            original = exif_ifd_datetime(b, ptr, le, 0x9003);
            digitized = exif_ifd_datetime(b, ptr, le, 0x9004);
        }
    }
    if let Some(e) = exif_ifd_entry(b, ifd0, le, 0x0132) {
        fallback = exif_entry_ascii(b, e, le);
    }
    original.filter(|s| !s.is_empty())
        .or_else(|| digitized.filter(|s| !s.is_empty()))
        .or_else(|| fallback.filter(|s| !s.is_empty()))
}

fn parse_exif_bytes(bytes: &[u8]) -> Option<String> {
    // JPEG: walk segments until SOS/EOI looking for APP1 "Exif\0\0".
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut i = 2usize;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = bytes[i + 1];
            if marker == 0xFF {
                i += 1;
                continue;
            }
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                i += 2;
                continue;
            }
            if marker == 0xDA || marker == 0xD9 {
                break;
            }
            let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
            if len < 2 || i + 2 + len > bytes.len() {
                break;
            }
            let seg = &bytes[i + 4..i + 2 + len];
            if marker == 0xE1 && seg.len() >= 6 && &seg[..6] == b"Exif\0\0" {
                if let Some(dt) = parse_tiff_datetime(&seg[6..]) {
                    return Some(dt);
                }
            }
            i += 2 + len;
        }
        return None;
    }
    // Bare TIFF.
    parse_tiff_datetime(bytes)
}

/// Date/time the photo was taken from EXIF (`DateTimeOriginal` → `DateTimeDigitized` → `DateTime`).
pub fn photo_taken_datetime(path: &Path) -> Option<chrono::NaiveDateTime> {
    let bytes = std::fs::read(path).ok()?;
    let raw = parse_exif_bytes(&bytes)?;
    chrono::NaiveDateTime::parse_from_str(raw.trim(), "%Y:%m:%d %H:%M:%S").ok()
}

pub fn photo_taken_date(path: &Path) -> Option<chrono::NaiveDate> {
    photo_taken_datetime(path).map(|dt| dt.date())
}

/// ISO local datetime (`YYYY-MM-DDTHH:MM:SS`) for the photo audit `taken_at` column.
pub fn photo_taken_iso(path: &Path) -> Option<String> {
    photo_taken_datetime(path).map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(digits: &str, score: f64) -> OcrCandidate {
        OcrCandidate {
            digits: digits.into(),
            value: digits.parse().unwrap(),
            score,
            confidence: 90.0,
            variants: 1,
        }
    }

    #[test]
    fn best_valid_candidate_skips_invalid_candidates() {
        // Previous reading 26367: 026267 would go backwards and 026367 is valid.
        let res = OcrResult {
            candidates: vec![cand("026267", 200.0), cand("026367", 180.0)],
            excerpts: vec![],
        };
        let best = best_valid_candidate(&res, 6, Some(26367.0), 9).unwrap();
        assert_eq!(best.digits, "026367");
    }

    #[test]
    fn no_valid_candidate_returns_none() {
        let res = OcrResult {
            candidates: vec![cand("026267", 200.0)],
            excerpts: vec![],
        };
        assert!(best_valid_candidate(&res, 6, Some(26367.0), 9).is_none());
    }

    #[test]
    fn rotate_gray_swaps_dimensions() {
        let img = GrayImage::from_pixel(6, 2, image::Luma([200u8]));
        assert_eq!(rotate_gray(&img, 0).dimensions(), (6, 2));
        assert_eq!(rotate_gray(&img, 90).dimensions(), (2, 6));
        assert_eq!(rotate_gray(&img, 180).dimensions(), (6, 2));
        assert_eq!(rotate_gray(&img, 270).dimensions(), (2, 6));
        assert_eq!(rotate_gray(&img, 360).dimensions(), (6, 2));
    }

    #[test]
    fn exif_datetime_original_reads_from_jpeg_app1() {
        // Minimal little-endian TIFF: IFD0 -> ExifIFD -> DateTimeOriginal.
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 at 8
        tiff.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes()); // LONG
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes()); // ExifIFD at 26
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        tiff.extend_from_slice(&1u16.to_le_bytes()); // Exif IFD: 1 entry
        tiff.extend_from_slice(&0x9003u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes()); // ASCII
        tiff.extend_from_slice(&20u32.to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes()); // string at 44
        tiff.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(tiff.len(), 44);
        tiff.extend_from_slice(b"2026:12:14 16:49:28\0");
        let dt = parse_tiff_datetime(&tiff).unwrap();
        assert_eq!(dt, "2026:12:14 16:49:28");
        let mut jpeg = vec![0xFF, 0xD8];
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend_from_slice(&tiff);
        jpeg.push(0xFF);
        jpeg.push(0xE1);
        jpeg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        jpeg.extend_from_slice(&payload);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(parse_exif_bytes(&jpeg).unwrap(), "2026:12:14 16:49:28");
    }
    #[test]
    fn scan_number_helpers() {
        assert_eq!(clean_scan_token("*25-15207403*"), "25-15207403");
        assert_eq!(scan_digits("25-15207403"), "2515207403");
        assert_eq!(scan_digits("O6G"), "066");
        assert_eq!(scan_value_text("620.6", "6206"), "620.6");
        assert_eq!(scan_value_text("620,6", "6206"), "620.6");
        assert_eq!(scan_value_text("25-15207403", "2515207403"), "2515207403");
    }

    #[test]
    fn bidir_register_codes() {
        assert_eq!(bidir_register_role("1"), Some("consumption"));
        assert_eq!(bidir_register_role("01"), Some("consumption"));
        assert_eq!(bidir_register_role("23"), Some("export"));
        assert_eq!(bidir_register_role("2.8.0"), Some("export"));
        assert_eq!(bidir_register_role("2"), Some("export"));
        assert_eq!(bidir_register_role("4808"), None);
    }



}
