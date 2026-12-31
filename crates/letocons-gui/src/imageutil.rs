//! Image loading, EXIF date and bidirectional register helpers for the GUI (no OCR).

use anyhow::{anyhow, Context, Result};
use image::imageops::{rotate180, rotate270, rotate90};
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::path::Path;
use std::process::Command;

/// Load a photo with EXIF orientation normalized (HEIC/HEIF via ImageMagick).
pub fn load_image(path: &Path) -> Result<DynamicImage> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ["heic", "heif", "avif"].contains(&ext.as_str()) {
        return heic_with_imagemagick(path);
    }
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

fn heic_with_imagemagick(path: &Path) -> Result<DynamicImage> {
    let out = Command::new("magick")
        .arg(path)
        .args(["-auto-orient", "-resize", "2400x2400>", "png:-"])
        .output()
        .context("se requiere ImageMagick (`magick`) para leer fotos HEIC/HEIF")?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(anyhow!(
            "magick no pudo convertir la foto: {}",
            String::from_utf8_lossy(&out.stderr).lines().next().unwrap_or("")
        ));
    }
    Ok(image::load_from_memory(&out.stdout).context("magick devolvió una imagen inválida")?)
}

/// Load a photo (EXIF-normalized), rotate it clockwise and return RGB pixels.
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

/// Map a small CFE bidirectional LCD register code to a register role.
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
    parse_tiff_datetime(bytes)
}

pub fn photo_taken_datetime(path: &Path) -> Option<chrono::NaiveDateTime> {
    let bytes = std::fs::read(path).ok()?;
    let raw = parse_exif_bytes(&bytes)?;
    chrono::NaiveDateTime::parse_from_str(raw.trim(), "%Y:%m:%d %H:%M:%S").ok()
}

pub fn photo_taken_date(path: &Path) -> Option<chrono::NaiveDate> {
    photo_taken_datetime(path).map(|dt| dt.date())
}

pub fn photo_taken_iso(path: &Path) -> Option<String> {
    photo_taken_datetime(path).map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}
