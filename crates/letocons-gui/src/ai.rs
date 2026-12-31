//! Optional Google Gemini photo analysis for the desktop GUI.
//!
//! Photos are only sent when the user explicitly presses the AI button. The API key comes from
//! Settings (`config.toml`) or `GEMINI_API_KEY` / `LETOCONS_GEMINI_API_KEY`; it is never logged.

use crate::config::Config;
use anyhow::{anyhow, Context, Result};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use letocons_core::serial::normalize_serial;
use crate::imageutil as img;
use std::path::Path;
use std::time::Duration;

pub const DEFAULT_MODEL: &str = "gemini-3.5-flash-lite";
/// Older default model that Google later stopped offering to new users.
pub const LEGACY_MODEL: &str = "gemini-2.5-flash";

/// Normalize a model id and migrate the old default to the current default.
pub fn normalize_model(raw: &str) -> String {
    let m = raw.trim().trim_start_matches("models/");
    if m.is_empty() || m == LEGACY_MODEL {
        DEFAULT_MODEL.to_string()
    } else {
        m.to_string()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GeminiAnalysis {
    pub serial: String,
    pub reading: String,
    pub register_code: String,
    pub register_role: String,
    pub meter_kind: String,
    pub meter_type: String,
    pub confidence: String,
    pub explanation: String,
}

/// API key from Settings, falling back to environment variables.
pub fn effective_key(config: &Config) -> Option<String> {
    if let Some(k) = config.gemini_api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        return Some(k.to_string());
    }
    for var in ["GEMINI_API_KEY", "LETOCONS_GEMINI_API_KEY"] {
        if let Ok(k) = std::env::var(var) {
            let k = k.trim();
            if !k.is_empty() {
                return Some(k.to_string());
            }
        }
    }
    None
}

/// Model id from Settings or environment, with a sensible default.
pub fn effective_model(config: &Config) -> String {
    if let Some(m) = config.gemini_model.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        return normalize_model(m);
    }
    if let Ok(m) = std::env::var("GEMINI_MODEL") {
        let m = m.trim();
        if !m.is_empty() {
            return normalize_model(m);
        }
    }
    DEFAULT_MODEL.to_string()
}

/// Load a photo (EXIF-normalized), rotate it and encode a reasonably sized JPEG for the API.
pub fn encode_photo_jpeg(path: &Path, rotation: u32, max_side: u32, quality: u8) -> Result<Vec<u8>> {
    if !path.exists() {
        return Err(anyhow!("La foto ya no existe: {}", path.display()));
    }
    let (w, h, rgb) = img::load_photo_rgb(path, rotation).context("No se pudo leer la foto")?;
    let img = RgbImage::from_raw(w, h, rgb).ok_or_else(|| anyhow!("Imagen inválida"))?;
    let mut img = DynamicImage::ImageRgb8(img);
    if w.max(h) > max_side {
        let scale = max_side as f32 / w.max(h) as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        img = img.resize_exact(nw, nh, FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, quality.clamp(40, 95));
    enc.encode_image(&img).context("No se pudo codificar la foto como JPEG")?;
    Ok(out)
}

/// Normalize an AI reading string into something safe to prefill in the value field.
pub fn normalize_ai_reading(raw: &str) -> Option<String> {
    let mut s: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .collect();
    if s.is_empty() {
        return None;
    }
    let has_dot = s.contains('.');
    let has_comma = s.contains(',');
    if has_dot && has_comma {
        let last_dot = s.rfind('.').unwrap_or(0);
        let last_comma = s.rfind(',').unwrap_or(0);
        if last_comma > last_dot {
            // European style: 1.234,5 -> 1234.5
            s = s.replace('.', "").replace(',', ".");
        } else {
            // US style: 1,234.5 -> 1234.5
            s = s.replace(',', "");
        }
    } else if has_comma {
        let parts: Vec<&str> = s.split(',').collect();
        if parts.len() == 2 && parts[1].len() <= 3 {
            // decimal comma: 12,5 -> 12.5
            s = s.replace(',', ".");
        } else {
            // thousands commas: 1,234,567 -> 1234567
            s = s.replace(',', "");
        }
    } else if has_dot {
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() > 2 && parts[1..].iter().all(|p| p.len() == 3) {
            // thousands dots: 1.234.567 -> 1234567
            s = s.replace('.', "");
        } else if parts.len() > 2 {
            // Keep the last group as decimals.
            let last = parts.last().copied().unwrap_or("");
            let int_part: String = parts[..parts.len() - 1].iter().copied().collect();
            s = format!("{int_part}.{last}");
        }
    }
    s = s.trim_matches('.').to_string();
    if s.is_empty() || s.chars().all(|c| c == '.') {
        return None;
    }
    if s.len() > 12 {
        return None;
    }
    Some(s)
}
/// Parse the JSON text returned by Gemini (supports a fenced code block around the object).
pub fn parse_analysis_text(text: &str) -> Result<GeminiAnalysis> {
    let clean = text.trim();
    let start = clean.find('{').ok_or_else(|| anyhow!("Gemini no devolvió JSON"))?;
    let end = clean.rfind('}').ok_or_else(|| anyhow!("Gemini devolvió un JSON incompleto"))?;
    if end < start {
        return Err(anyhow!("Gemini devolvió un JSON incompleto"));
    }
    let val: serde_json::Value = serde_json::from_str(&clean[start..=end])
        .map_err(|e| anyhow!("No se pudo interpretar la respuesta de Gemini: {e}"))?;
    let get = |keys: &[&str]| -> String {
        for k in keys {
            if let Some(s) = val.get(*k).and_then(|v| v.as_str()) {
                let t = s.trim();
                if !t.is_empty() {
                    return t.to_string();
                }
            }
        }
        String::new()
    };
    let mut a = GeminiAnalysis {
        serial: get(&["serial", "serial_number", "serie"]),
        reading: normalize_ai_reading(&get(&["reading", "lectura", "value"])).unwrap_or_default(),
        register_code: get(&["register_code", "registerCode", "codigo_registro", "code"]),
        register_role: get(&["register_role", "registerRole", "rol_registro", "role"]).to_ascii_lowercase(),
        meter_kind: get(&["meter_kind", "meterKind", "kind"]).to_ascii_lowercase(),
        meter_type: get(&["meter_type", "meterType", "type"]).to_ascii_lowercase(),
        confidence: get(&["confidence", "confianza"]).to_ascii_lowercase(),
        explanation: get(&["explanation", "explicacion", "explicación", "notes"]),
    };
    if a.register_role.is_empty() && !a.register_code.is_empty() {
        if let Some(role) = img::bidir_register_role(&a.register_code) {
            a.register_role = role.to_string();
        }
    }
    if a.serial.is_empty() {
        // No serial text; keep empty rather than inventing one.
    } else if normalize_serial(&a.serial).len() < 3 {
        a.serial.clear();
    }
    Ok(a)
}

fn parse_gemini_response(body: &str) -> Result<GeminiAnalysis> {
    let val: serde_json::Value =
        serde_json::from_str(body).map_err(|e| anyhow!("Respuesta inválida de Gemini: {e}"))?;
    let mut text = String::new();
    if let Some(parts) = val
        .get("candidates")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("content"))
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
    {
        for part in parts {
            if let Some(t) = part.get("text").and_then(|t| t.as_str()) {
                text.push_str(t);
            }
        }
    }
    if text.trim().is_empty() {
        // Surface safety blocks or other API-level messages when present.
        if let Some(reason) = val
            .get("candidates")
            .and_then(|c| c.get(0))
            .and_then(|c| c.get("finishReason"))
            .and_then(|r| r.as_str())
        {
            return Err(anyhow!("Gemini no devolvió texto (finishReason={reason})"));
        }
        return Err(anyhow!("Gemini devolvió una respuesta vacía"));
    }
    parse_analysis_text(&text)
}

fn api_error_message(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(msg) = v.get("error").and_then(|e| e.get("message")).and_then(|m| m.as_str()) {
            return msg.to_string();
        }
    }
    body.chars().take(300).collect()
}

fn build_prompt() -> &'static str {
    r#"Eres un asistente experto en leer fotografías de medidores de electricidad y agua (CFE, MIAL, medidores digitales, analógicos y bidireccionales).
Examina la imagen y devuelve SOLO un objeto JSON válido, sin texto adicional, con exactamente estas claves:
{"serial":"","reading":"","register_code":"","register_role":"","meter_kind":"","meter_type":"","confidence":"","explanation":""}

Reglas:
- "serial": la serie impresa en la etiqueta/placa del medidor (por ejemplo "CFE ABC123" o "ABC123" o la serie numérica del medidor de agua). Copia los caracteres exactamente como se ven; conserva el prefijo CFE si aparece. Vacío si no se ve.
- "reading": los dígitos de la lectura principal del LCD/dial, sin separadores de miles ni unidades. Conserva los ceros a la izquierda (por ejemplo "012345"). Si hay decimales visibles usa punto. Vacío si no se puede leer.
- "register_code": el código pequeño del registro que aparece cerca de "kW" en medidores bidireccionales (1, 01, 23, 2, 2.8.0, etc.). Vacío si no hay.
- "register_role": "consumption" para 1/01 (importación/consumo) o "export" para 23/2/2.8.0 (exportación/entregado). Vacío si no aplica.
- "meter_kind": "electricity" o "water". "meter_type": "digital", "bidirectional", "analog" o "mechanical" según lo que veas.
- "confidence": "high", "medium" o "low" según la claridad de la lectura.
- "explanation": breve explicación en español de dónde leíste cada dato y cualquier duda (máximo 2 frases).
No inventes valores: si un dígito no es claro, indícalo en explanation y usa confidence "low". No devuelvas markdown ni bloques de código."#
}

/// Send the photo to Gemini and return a structured reading suggestion.
pub fn analyze_photo(path: &Path, rotation: u32, api_key: &str, model: &str) -> Result<GeminiAnalysis> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(anyhow!("Configura tu clave de Gemini en Ajustes o GEMINI_API_KEY"));
    }
    let model = normalize_model(model);
    if model.is_empty() {
        return Err(anyhow!("Modelo de Gemini vacío"));
    }
    let jpeg = encode_photo_jpeg(path, rotation, 2048, 86)?;
    if jpeg.len() > 15 * 1024 * 1024 {
        return Err(anyhow!("La foto es demasiado grande para enviarla a Gemini"));
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&jpeg);
    let body = serde_json::json!({
        "contents": [{
            "role": "user",
            "parts": [
                { "text": build_prompt() },
                { "inline_data": { "mime_type": "image/jpeg", "data": b64 } }
            ]
        }],
        "generationConfig": {
            "temperature": 0.0,
            "responseMimeType": "application/json"
        }
    });
    let url = format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build();
    let response = agent
        .post(&url)
        .set("x-goog-api-key", key)
        .send_json(body);
    match response {
        Ok(resp) => {
            let text = resp.into_string().context("No se pudo leer la respuesta de Gemini")?;
            parse_gemini_response(&text)
        }
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let msg = api_error_message(&body);
            let hint = match code {
                400 | 403 => " (revisa la API key y que la API Generative Language esté habilitada)",
                404 => " (revisa el nombre del modelo en Ajustes)",
                429 => " (cuota agotada; espera o revisa tu plan)",
                _ => "",
            };
            Err(anyhow!("Gemini HTTP {code}: {msg}{hint}"))
        }
        Err(e) => Err(anyhow!("No se pudo conectar con Gemini: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fenced_analysis_json() {
        let txt = "```json\n{\"serial\":\"CFE ABC123\",\"reading\":\"012345\",\"register_code\":\"23\",\"register_role\":\"\",\"meter_kind\":\"electricity\",\"meter_type\":\"bidirectional\",\"confidence\":\"high\",\"explanation\":\"LCD claro\"}\n```";
        let a = parse_analysis_text(txt).unwrap();
        assert_eq!(a.serial, "CFE ABC123");
        assert_eq!(a.reading, "012345");
        assert_eq!(a.register_code, "23");
        assert_eq!(a.register_role, "export");
        assert_eq!(a.meter_kind, "electricity");
        assert_eq!(a.confidence, "high");
        assert!(a.explanation.contains("LCD"));
    }

    #[test]
    fn parses_gemini_api_response() {
        let body = r#"{"candidates":[{"content":{"parts":[{"text":"{\"serial\":\"12345678\",\"reading\":\"12.5\",\"register_code\":\"\",\"register_role\":\"\",\"meter_kind\":\"water\",\"meter_type\":\"mechanical\",\"confidence\":\"medium\",\"explanation\":\"ok\"}"}]}}]}"#;
        let a = parse_gemini_response(body).unwrap();
        assert_eq!(a.serial, "12345678");
        assert_eq!(a.reading, "12.5");
        assert_eq!(a.meter_kind, "water");
    }

    #[test]
    fn normalizes_reading_digits() {
        assert_eq!(normalize_ai_reading("01 2345 kWh").as_deref(), Some("012345"));
        assert_eq!(normalize_ai_reading("1.234,5").as_deref(), Some("1234.5"));
        assert_eq!(normalize_ai_reading("1,234.5").as_deref(), Some("1234.5"));
        assert_eq!(normalize_ai_reading("").as_deref(), None);
        assert_eq!(normalize_ai_reading("sin lectura").as_deref(), None);
        assert_eq!(normalize_ai_reading("2026-12-27").as_deref(), Some("20261227"));
        assert_eq!(normalize_ai_reading("1234567890123").as_deref(), None);
    }

    #[test]
    fn reads_key_from_environment_fallback() {
        let mut cfg = Config::default();
        cfg.gemini_api_key = Some("  test-key  ".into());
        assert_eq!(effective_key(&cfg).as_deref(), Some("test-key"));
        cfg.gemini_model = Some("models/gemini-3.5-pro".into());
        assert_eq!(effective_model(&cfg), "gemini-3.5-pro");
        cfg.gemini_model = Some("gemini-2.5-flash".into());
        assert_eq!(effective_model(&cfg), "gemini-3.5-flash-lite");
    }

    #[test]
    fn normalizes_legacy_model() {
        assert_eq!(normalize_model("gemini-2.5-flash"), "gemini-3.5-flash-lite");
        assert_eq!(normalize_model("models/gemini-2.5-flash"), "gemini-3.5-flash-lite");
        assert_eq!(normalize_model("  gemini-3.5-flash-lite "), "gemini-3.5-flash-lite");
        assert_eq!(normalize_model("gemini-custom"), "gemini-custom");
        assert_eq!(normalize_model(""), "gemini-3.5-flash-lite");
    }
}
