//! Fuzzy matching of serial numbers read from meter photos against the known meters.
//!
//! The OCR text is never trusted blindly: this module ranks known meter serials, marks
//! ambiguous matches, and only returns a `confident_meter_id` when the best match is exact
//! (or an OCR-confusable spelling) and unique. The UI always asks a human to confirm it.

use crate::model::Meter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialMatchKind {
    /// Exact normalized serial contained in / equal to an OCR token.
    Exact,
    /// Same serial after canonicalizing common OCR confusions (0/O, 1/I/L, 5/S, 8/B, 2/Z, 6/G, 7/T).
    Confusable,
    /// Small edit distance to an OCR token (one or two characters).
    Approximate,
}

impl SerialMatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SerialMatchKind::Exact => "exact",
            SerialMatchKind::Confusable => "confusable",
            SerialMatchKind::Approximate => "approximate",
        }
    }
    pub fn label_es(self) -> &'static str {
        match self {
            SerialMatchKind::Exact => "coincidencia exacta",
            SerialMatchKind::Confusable => "coincidencia con confusión OCR",
            SerialMatchKind::Approximate => "coincidencia aproximada",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SerialGuess {
    pub meter_id: i64,
    pub serial: String,
    pub score: u32,
    pub kind: SerialMatchKind,
    /// The OCR token / substring that produced this match.
    pub matched_text: String,
}

impl SerialGuess {
    /// True when this guess ties for the best score with another meter serial.
    pub fn is_ambiguous_in(&self, result: &SerialMatchResult) -> bool {
        result.ambiguous && result.guesses.first().map(|g| g.score) == Some(self.score)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SerialMatchResult {
    /// Known meters whose serial matched, best score first.
    pub guesses: Vec<SerialGuess>,
    /// A unique exact/confusable match that can be preselected (still needs human confirmation).
    pub confident_meter_id: Option<i64>,
    /// Multiple meters tied at the best score.
    pub ambiguous: bool,
    /// Serial-like OCR tokens found in the text (useful to show to the human).
    pub tokens: Vec<String>,
}

impl SerialMatchResult {
    pub fn best(&self) -> Option<&SerialGuess> {
        self.guesses.first()
    }
}

/// Keep only ASCII letters/digits, uppercase.
pub fn normalize_serial(s: &str) -> String {
    s.chars()
        .filter_map(|c| {
            let u = c.to_ascii_uppercase();
            if u.is_ascii_alphanumeric() {
                Some(u)
            } else {
                None
            }
        })
        .collect()
}

/// Strip the optional `CFE` utility prefix that printed CFE meter serials carry
/// ("CFE ABC123" → "ABC123"). Only stripped when the remaining core has at least 4 chars.
pub fn strip_cfe_prefix(normalized: &str) -> &str {
    if normalized.len() >= 7 && normalized.starts_with("CFE") {
        &normalized[3..]
    } else {
        normalized
    }
}

/// The significant part of a serial used for matching: uppercase alphanumerics with an
/// optional leading `CFE` removed. Both stored serials and OCR tokens go through this.
pub fn serial_core(raw: &str) -> String {
    let norm = normalize_serial(raw);
    strip_cfe_prefix(&norm).to_string()
}

/// Canonicalize characters commonly confused by OCR so that e.g. `DEMOB53` and `DEMO853` match.
pub fn canonical_serial(s: &str) -> String {
    normalize_serial(s)
        .chars()
        .map(|c| match c {
            '0' | 'O' | 'Q' | 'D' => 'O',
            '1' | 'I' | 'L' => 'I',
            '2' | 'Z' => 'Z',
            '5' | 'S' => 'S',
            '6' | 'G' => 'G',
            '7' | 'T' => 'T',
            '8' | 'B' => 'B',
            other => other,
        })
        .collect()
}

/// Split OCR text into serial-like alphanumeric tokens (at least 4 characters).
pub fn serial_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let norm = normalize_serial(raw);
        if (4..=24).contains(&norm.len()) && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Match the serials of `meters` against OCR text from one photo.
///
/// `text` may contain arbitrary label text; matching looks at alphanumeric tokens, short
/// concatenations of adjacent tokens, and (for serials of 6+ characters) the flattened text.
pub fn match_serial_text(text: &str, meters: &[Meter]) -> SerialMatchResult {
    let tokens = serial_tokens(text);
    let flat = normalize_serial(text);
    let canon_flat = canonical_serial(&flat);

    // Adjacent token windows (e.g. "25" + "98765432" or "CFE DEMO852" split by OCR).
    let raw_tokens: Vec<String> = text
        .split_whitespace()
        .map(normalize_serial)
        .filter(|t| !t.is_empty())
        .collect();
    let mut windows: Vec<String> = Vec::new();
    for start in 0..raw_tokens.len() {
        let mut acc = String::new();
        for end in start..(start + 4).min(raw_tokens.len()) {
            acc.push_str(&raw_tokens[end]);
            if (4..=24).contains(&acc.len()) {
                windows.push(acc.clone());
            }
        }
    }

    let mut guesses: Vec<SerialGuess> = Vec::new();
    for m in meters {
        let Some(raw_serial) = m.serial.as_deref() else { continue };
        let serial = serial_core(raw_serial);
        if serial.len() < 4 {
            continue;
        }
        let canon = canonical_serial(&serial);
        let mut best: Option<(u32, SerialMatchKind, String)> = None;
        let mut consider = |score: u32, kind: SerialMatchKind, matched: &str| {
            if best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
                best = Some((score, kind, matched.to_string()));
            }
        };

        // 1) Exact normalized tokens / adjacent-token windows after dropping any CFE prefix
        //    (so OCR "CFE ABC123", "CFE-ABC123" and "CFEABC123" all compare as ABC123).
        for t in tokens.iter().chain(windows.iter()) {
            let key = strip_cfe_prefix(t);
            if key == serial {
                consider(100, SerialMatchKind::Exact, t);
            } else if canonical_serial(key) == canon {
                consider(96, SerialMatchKind::Confusable, t);
            }
        }
        // 2) Substring of flattened OCR text (serial printed inside a longer token/barcode).
        if serial.len() >= 6 && flat.contains(&serial) {
            consider(100, SerialMatchKind::Exact, &serial);
        } else if canon.len() >= 6 && canon_flat.contains(&canon) {
            consider(96, SerialMatchKind::Confusable, &canon);
        }
        // 3) Approximate token matches. Short serials only accept a single edit; longer
        //    serials tolerate two edits when the lengths are close.
        for t in tokens.iter().chain(windows.iter()) {
            let key = strip_cfe_prefix(t);
            if key.len() < 4 {
                continue;
            }
            let len_diff = (key.len() as isize - serial.len() as isize).abs();
            if len_diff > 1 {
                continue;
            }
            let d = levenshtein(key, &serial);
            let dc = levenshtein(&canonical_serial(key), &canon);
            let dist = d.min(dc);
            let max_dist = if serial.len() >= 8 { 2 } else { 1 };
            if dist >= 1 && dist <= max_dist {
                let score = if dist == 1 { 75 } else { 70 };
                consider(score, SerialMatchKind::Approximate, t);
            }
        }
        if let Some((score, kind, matched)) = best {
            guesses.push(SerialGuess {
                meter_id: m.id,
                serial: raw_serial.to_string(),
                score,
                kind,
                matched_text: matched,
            });
        }
    }
    guesses.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.serial.cmp(&b.serial)).then_with(|| a.meter_id.cmp(&b.meter_id)));
    guesses.truncate(6);

    let top = guesses.first().map(|g| g.score).unwrap_or(0);
    let top_count = guesses.iter().filter(|g| g.score == top).count();
    let ambiguous = top_count > 1;
    let confident_meter_id = if top >= 96 && !ambiguous {
        guesses.first().map(|g| g.meter_id)
    } else {
        None
    };
    SerialMatchResult {
        guesses,
        confident_meter_id,
        ambiguous,
        tokens,
    }
}

fn plausible_serial_core(core: &str) -> bool {
    let len = core.len();
    (5..=14).contains(&len)
        && core.chars().any(|c| c.is_ascii_digit())
        && (core.chars().any(|c| c.is_ascii_alphabetic()) || len >= 8)
}

/// Heuristic prefill for creating a new meter from a photo whose serial is not in the database.
///
/// First looks for the CFE nameplate pattern (`CFE <core>` or concatenated `CFE<core>`), returning
/// the full printed form `CFE <core>`. If no CFE pattern is present, falls back to plausible
/// alphanumeric/numeric serial tokens from the OCR text (model, voltage and label words excluded).
/// Results are suggestions only; the human edits them in the new-meter form.
pub fn suggest_serial_from_text(text: &str) -> Vec<String> {
    let raw_words: Vec<&str> = text.split_whitespace().collect();
    let tokens: Vec<String> = raw_words
        .iter()
        .map(|w| normalize_serial(w))
        .filter(|t| !t.is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();

    // 1) Printed CFE serial pattern: "CFE <core>" or "CFE<core>".
    for i in 0..tokens.len() {
        let tok = &tokens[i];
        let core = if tok == "CFE" {
            match tokens.get(i + 1) {
                Some(next) => strip_cfe_prefix(next),
                None => continue,
            }
        } else if tok.starts_with("CFE") && tok.len() >= 7 {
            strip_cfe_prefix(tok)
        } else {
            continue;
        };
        if !plausible_serial_core(core) {
            continue;
        }
        if core.ends_with("HZ") || core.ends_with('V') || core.ends_with('A') {
            continue;
        }
        let full = format!("CFE {core}");
        if !out.contains(&full) {
            out.push(full);
        }
    }

    // 2) CFE label/barcode pattern: the serial token printed immediately before the model
    //    code "F623" (e.g. "*ABC852 F623 22NY*"). Skip the "CM F623" model prefix itself.
    //    A token wrapped in asterisks (barcode line) is preferred over a plain label misread.
    let mut f623_barcode: Vec<String> = Vec::new();
    let mut f623_plain: Vec<String> = Vec::new();
    for i in 0..tokens.len() {
        if tokens[i] != "F623" || i == 0 {
            continue;
        }
        let prev = &tokens[i - 1];
        if prev == "CM" || prev == "CFE" {
            continue;
        }
        let core = strip_cfe_prefix(prev);
        if plausible_serial_core(core) && !core.ends_with("HZ") && !core.ends_with('V') && !core.ends_with('A') {
            let full = format!("CFE {core}");
            // Find the raw word corresponding to this normalized token to detect barcode stars.
            let is_barcode = raw_words
                .iter()
                .filter(|w| normalize_serial(w) == *prev)
                .any(|w| w.contains('*'));
            if is_barcode {
                if !f623_barcode.contains(&full) {
                    f623_barcode.push(full);
                }
            } else if !f623_plain.contains(&full) {
                f623_plain.push(full);
            }
        }
    }
    for full in f623_barcode.into_iter().chain(f623_plain.into_iter()) {
        if !out.contains(&full) {
            out.push(full);
        }
    }

    // 2) Fallback: plausible tokens (letters + digits, or 8+ digit numeric serials).
    const NOISE: &[&str] = &[
        "MEDIDOR", "KVARH", "KILOWATTHORAS", "METERING", "SYSTEMS", "AUTOCONTENIDO", "AUTOCONTENIDO",
        "UNIDIRECCIONAL", "BIDIRECCIONAL", "DISPOSITIVO", "DESCONEXION", "EXAC", "EXACT", "HECHO",
        "MEXICO", "MODELO", "SERIE", "TENSION", "CORRIENTE", "FASES", "HILOS", "ENERGIA", "POTENCIA",
    ];
    for tok in &tokens {
        if out.len() >= 5 {
            break;
        }
        if !(5..=14).contains(&tok.len()) {
            continue;
        }
        let all_digits = tok.chars().all(|c| c.is_ascii_digit());
        if all_digits {
            if tok.len() >= 8 && !out.contains(tok) {
                out.push(tok.clone());
            }
            continue;
        }
        if !tok.chars().any(|c| c.is_ascii_digit()) || !tok.chars().any(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        if NOISE.contains(&tok.as_str()) {
            continue;
        }
        // Common nameplate/model/unit noise around CFE labels.
        if tok.starts_with("CP20") || tok.starts_with("CP-") || tok.starts_with("JC20")
            || tok.starts_with("FM1") || tok.ends_with("HZ") || tok.ends_with('V')
            || (tok.ends_with('A') && tok.len() <= 7 && tok.chars().filter(|c| c.is_ascii_alphabetic()).count() <= 1)
        {
            continue;
        }
        if !out.contains(tok) {
            out.push(tok.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MeterKind;

    fn mk(id: i64, name: &str, serial: &str) -> Meter {
        Meter {
            id,
            name: name.into(),
            kind: MeterKind::Electricity,
            serial: Some(serial.into()),
            location: None,
            meter_type: "digital".into(),
            reading_decimals: 0,
            notes: None,
            color: None,
            sort_order: 0,
            archived: false,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn meters() -> Vec<Meter> {
        vec![
            mk(1, "Casa A", "DEMO852"),
            mk(2, "Casa B", "DEMO853"),
            mk(3, "Casa C", "DEMO854"),
            mk(4, "Solar", "DEMO866"),
            mk(5, "Agua 1", "12345678"),
            mk(6, "Agua 2", "25-98765432"),
            mk(7, "Analógico", "DEMO-ANL7"),
        ]
    }

    #[test]
    fn exact_serial_in_label_text() {
        let r = match_serial_text("MIAL CFE DEMO852 CL 22NU *DEMO852 F623*", &meters());
        assert_eq!(r.confident_meter_id, Some(1));
        assert_eq!(r.guesses[0].kind, SerialMatchKind::Exact);
        assert_eq!(r.guesses[0].score, 100);
    }

    #[test]
    fn confusable_digit_is_matched() {
        // OCR often reads 8 as B and 6 as G.
        let r = match_serial_text("DEMOB53  F623 22NU", &meters());
        assert_eq!(r.confident_meter_id, Some(2));
        assert_eq!(r.guesses[0].kind, SerialMatchKind::Confusable);
        let r2 = match_serial_text("*DEMOB66*", &meters());
        assert_eq!(r2.confident_meter_id, Some(4));
    }

    #[test]
    fn missing_character_is_ambiguous_not_confident() {
        let r = match_serial_text("DEMO85", &meters());
        assert_eq!(r.confident_meter_id, None);
        assert!(r.ambiguous);
        assert!(r.guesses.iter().any(|g| g.meter_id == 1));
        assert!(r.guesses.iter().any(|g| g.meter_id == 2));
        assert!(r.guesses.iter().any(|g| g.meter_id == 3));
    }

    #[test]
    fn numeric_and_dashed_water_serials() {
        let r = match_serial_text("Medidor 25-98765432 m3", &meters());
        assert_eq!(r.confident_meter_id, Some(6));
        let r2 = match_serial_text("12345678", &meters());
        assert_eq!(r2.confident_meter_id, Some(5));
    }

    #[test]
    fn two_serials_in_text_is_ambiguous() {
        let r = match_serial_text("DEMO852 y DEMO853", &meters());
        assert_eq!(r.confident_meter_id, None);
        assert!(r.ambiguous);
        assert_eq!(r.guesses.iter().filter(|g| g.score == 100).count(), 2);
    }

    #[test]
    fn cfe_prefix_is_optional_on_both_sides() {
        let stored_core = vec![mk(1, "Casa A", "DEMO852")];
        // OCR reads the full printed serial "CFE DEMO852"; stored serial omits the prefix.
        let r = match_serial_text("CM F623 CFE DEMO852 CL 22NU", &stored_core);
        assert_eq!(r.confident_meter_id, Some(1));
        let r2 = match_serial_text("CFEDEMO852 F623", &stored_core);
        assert_eq!(r2.confident_meter_id, Some(1));
        let r3 = match_serial_text("CFE-DEMO852", &stored_core);
        assert_eq!(r3.confident_meter_id, Some(1));

        // Stored serial includes CFE; OCR may read either the full or the core part.
        let stored_full = vec![mk(1, "Casa A", "CFE DEMO852")];
        for text in ["CM F623 CFE DEMO852 CL 22NU", "CFEDEMO852 F623", "CFE-DEMO852", "DEMO852"] {
            let r = match_serial_text(text, &stored_full);
            assert_eq!(r.confident_meter_id, Some(1), "text: {text}");
        }

        // The prefix is ignored, but near serials must still not match exactly.
        let near = match_serial_text("CFE DEMO853", &stored_core);
        assert_eq!(near.confident_meter_id, None);
        assert!(near.guesses.iter().all(|g| g.meter_id != 1 || g.score < 96));
    }

    #[test]
    fn no_serial_means_no_guess() {
        let r = match_serial_text("MEDIDOR DE kWh 120V 60Hz F623", &meters());
        assert_eq!(r.confident_meter_id, None);
        assert!(r.guesses.is_empty() || r.guesses[0].score < 96);
        assert!(!r.ambiguous || r.confident_meter_id.is_none());
    }

    #[test]
    fn suggests_cfe_serial_for_new_meter() {
        let text = "METERING SYSTEMS MEDIDOR DE kWh - kvarh Q1 CP-20SE-12S CM F623 CFE ABC123 CL 22NU";
        let s = suggest_serial_from_text(text);
        assert_eq!(s.first().map(String::as_str), Some("CFE ABC123"));
        assert_eq!(
            suggest_serial_from_text("CFEABC987 F623 22NU").first().map(String::as_str),
            Some("CFE ABC987")
        );
        // Concatenated CFE prefix and OCR-confusable B/8 remain suggestions only.
        assert_eq!(
            suggest_serial_from_text("*CFEABCB53*").first().map(String::as_str),
            Some("CFE ABCB53")
        );
    }

    #[test]
    fn suggests_numeric_water_serial_and_rejects_label_noise() {
        let s = suggest_serial_from_text("ARAD PD NOM 15mm 12345678 Rr 30");
        assert!(s.contains(&"12345678".to_string()), "suggestions: {s:?}");
        assert!(suggest_serial_from_text("KVARH MEDIDOR 120V 60Hz EXAC").is_empty());
    }

    #[test]
    fn suggests_serial_before_f623_model_code() {
        // OCR may miss the "CFE" word but still read the barcode line "*ABC852 F623 22NY*".
        let text = "MIAL MEDIDOR DE kWh KVARH JSE125 FM12S *ABC852 F623 22NY CVHB52";
        let s = suggest_serial_from_text(text);
        assert_eq!(s.first().map(String::as_str), Some("CFE ABC852"));
    }

    #[test]
    fn suggests_barcode_serial_over_label_misread() {
        // OCR read both a misread label serial and the barcode line for the same photo.
        let text = "MIAL MEDIDOR DE kWh JSE-125 VH8S52 F623 20N *ABC852 F623 22NY";
        let s = suggest_serial_from_text(text);
        assert_eq!(s.first().map(String::as_str), Some("CFE ABC852"));
    }
}
