//! CSV / Excel reading import, CSV export, and the `.letocons.zip` device-exchange bundle.

use crate::db::{now_iso, Db};
use crate::model::*;
use crate::seed::default_tariff;
use crate::serial::serial_core;
use calamine::{open_workbook_auto, Reader};
use chrono::{NaiveDate, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ helpers

/// Lowercase, strip common Spanish accents and collapse non-alphanumeric runs to single spaces.
pub fn norm_key(s: &str) -> String {
    let mut out = String::new();
    let mut last_space = true;
    for ch in s.trim().to_lowercase().chars() {
        let c = match ch {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            '³' => '3',
            '²' => '2',
            other => other,
        };
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

pub fn parse_number(s: &str) -> Option<f64> {
    let mut t: String = s
        .trim()
        .replace([' ', '\u{a0}'], "")
        .replace("kWh", "")
        .replace("KWH", "")
        .replace("kwh", "")
        .replace("m³", "")
        .replace("m3", "")
        .replace('$', "");
    if t.is_empty() {
        return None;
    }
    let negative = t.starts_with('-') || (t.starts_with('(') && t.ends_with(')'));
    t.retain(|c| c.is_ascii_digit() || c == '.' || c == ',');
    if t.is_empty() {
        return None;
    }
    let (int_part, frac_part) = (t.contains('.'), t.contains(','));
    let cleaned: String = if int_part && frac_part {
        t.replace(',', "")
    } else if frac_part && !int_part {
        let parts: Vec<&str> = t.split(',').collect();
        if parts.len() == 2 && parts[1].len() != 3 {
            t.replace(',', ".")
        } else {
            t.replace(',', "")
        }
    } else {
        t
    };
    let v: f64 = cleaned.parse().ok()?;
    Some(if negative { -v } else { v })
}

/// Meter name without a trailing brand parenthetical, e.g. "Agua 25-15209999 (ARAD)" →
/// "Agua 25-15209999". Used for spreadsheet-style CSV column labels and matching.
pub fn strip_brand_suffix(name: &str) -> String {
    let t = name.trim();
    if t.ends_with(')') {
        if let Some(pos) = t.rfind(" (") {
            let base = t[..pos].trim();
            if !base.is_empty() {
                return base.to_string();
            }
        }
    }
    t.to_string()
}

/// Serial label for CSV columns: drop an optional leading CFE prefix, keep other punctuation.
pub fn export_serial_label(raw: &str) -> String {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("CFE") {
        let rest = rest.trim_start_matches([' ', '-', '_']);
        if rest.len() >= 4 && rest.len() < t.len() {
            return rest.to_string();
        }
    }
    t.to_string()
}

fn csv_number(v: f64) -> String {
    let s = format!("{:.6}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".into() } else { s.to_string() }
}

fn meter_label_keys(m: &Meter) -> Vec<String> {
    let mut keys = vec![norm_key(&m.name)];
    let base = norm_key(&strip_brand_suffix(&m.name));
    if !base.is_empty() && !keys.contains(&base) {
        keys.push(base);
    }
    if let Some(raw) = m.serial.as_deref().filter(|s| !s.trim().is_empty()) {
        let n = norm_key(raw);
        for cand in [n, norm_key(&serial_core(raw))] {
            if !cand.is_empty() && !keys.contains(&cand) {
                keys.push(cand);
            }
        }
        if m.kind == MeterKind::Water {
            let alias = norm_key(&format!("agua {raw}"));
            if !alias.is_empty() && !keys.contains(&alias) {
                keys.push(alias);
            }
            let alias_core = norm_key(&format!("agua {}", serial_core(raw)));
            if !alias_core.is_empty() && !keys.contains(&alias_core) {
                keys.push(alias_core);
            }
        }
    }
    keys
}

fn resolve_register(db: &Db, key: &str) -> Result<Option<(Meter, Register)>> {
    let k = norm_key(key);
    if k.is_empty() {
        return Ok(None);
    }
    let meters = db.list_meters(true)?;
    let mut all_regs: Vec<(Meter, Register)> = Vec::new();
    for m in &meters {
        for r in db.list_registers(m.id)? {
            all_regs.push((m.clone(), r));
        }
    }
    // 1) exact meter name / name without brand / serial / "Agua <serial>" → default register
    for m in &meters {
        if meter_label_keys(m).iter().any(|key| *key == k) {
            if let Some(r) = db.default_register(m.id)? {
                return Ok(Some((m.clone(), r)));
            }
        }
    }
    // 2) combined "meter register", "serial register", "base name register", etc.
    for (m, r) in &all_regs {
        let reg = norm_key(&r.name);
        for mk in meter_label_keys(m) {
            let combo = format!("{mk} {reg}");
            if !combo.trim().is_empty() && k == combo {
                return Ok(Some((m.clone(), r.clone())));
            }
        }
    }
    // 3) register name alone, only when unambiguous
    let mut found: Vec<&(Meter, Register)> = all_regs.iter().filter(|(_, r)| norm_key(&r.name) == k).collect();
    found.dedup_by_key(|(m, r)| (m.id, r.id));
    if found.len() == 1 {
        return Ok(Some(found[0].clone()));
    }
    // 4) meter name / serial contained in key (e.g. "DEMO-01 kWh")
    for m in &meters {
        let serial = m.serial.as_deref().map(norm_key).unwrap_or_default();
        if !serial.is_empty() && k.split(' ').any(|w| w == serial) {
            if let Some(r) = db.default_register(m.id)? {
                return Ok(Some((m.clone(), r)));
            }
        }
    }
    Ok(None)
}

fn is_date_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "fecha" || n == "date" || n == "dia" || n == "día" || n.starts_with("fecha ") || n.starts_with("date ") || n == "periodo"
}
fn is_value_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "valor" || n == "value" || n == "lectura" || n == "reading" || n == "consumo" || n == "consumption"
        || n == "kwh" || n == "m3" || n == "total" || n.starts_with("lectura ") || n.starts_with("valor ")
}
fn is_meter_header(h: &str) -> bool {
    let n = norm_key(h);
    ["medidor", "meter", "serial", "contador", "registro", "register", "nombre", "name"]
        .iter()
        .any(|w| n == *w || n.starts_with(&format!("{w} ")))
}
fn is_register_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "registro" || n == "register" || n == "reg" || n == "caratula" || n == "carátula"
}
fn is_unit_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "unidad" || n == "unit" || n == "unidades" || n == "units"
}
fn is_note_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "nota" || n == "note" || n == "notes" || n == "notas" || n == "comentario" || n == "comment"
}
fn is_source_header(h: &str) -> bool {
    let n = norm_key(h);
    n == "fuente" || n == "source" || n == "origen"
}

fn kind_from_text(s: &str) -> MeterKind {
    let n = norm_key(s);
    if n.contains("agua") || n.contains("water") || n.contains("m3") || n.contains("m³") || n.contains("municipal") {
        MeterKind::Water
    } else {
        MeterKind::Electricity
    }
}

fn read_table(path: &Path) -> Result<Vec<Vec<String>>> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ["xlsx", "xls", "xlsm", "ods"].contains(&ext.as_str()) {
        let mut wb = open_workbook_auto(path).map_err(|e| CoreError::Excel(e.to_string()))?;
        let range = wb
            .worksheet_range_at(0)
            .ok_or_else(|| CoreError::Excel("the workbook has no sheets".into()))?
            .map_err(|e| CoreError::Excel(e.to_string()))?;
        let mut rows = Vec::new();
        for row in range.rows() {
            let mut r = Vec::with_capacity(row.len());
            for cell in row {
                match cell {
                    calamine::Data::Empty => r.push(String::new()),
                    calamine::Data::Float(f) => {
                        if f.fract() == 0.0 && f.abs() < 1e15 {
                            r.push(format!("{}", *f as i64));
                        } else {
                            r.push(format!("{f}"));
                        }
                    }
                    other => r.push(other.to_string()),
                }
            }
            rows.push(r);
        }
        Ok(rows)
    } else {
        let bytes = std::fs::read(path)?;
        let text = String::from_utf8_lossy(&bytes);
        let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        let delim = [('\t', '\t'), (';', ';'), (',', ',')]
            .iter()
            .max_by_key(|(c, _)| first.matches(*c).count())
            .map(|(_, d)| *d)
            .unwrap_or(',');
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .delimiter(delim as u8)
            .from_reader(text.as_bytes());
        let mut rows = Vec::new();
        for rec in rdr.records() {
            let rec = rec?;
            rows.push(rec.iter().map(|s| s.trim().to_string()).collect::<Vec<_>>());
        }
        Ok(rows)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub dry_run: bool,
    pub layout: String,
    pub rows: usize,
    pub readings: usize,
    pub meters_created: usize,
    pub registers_created: usize,
    pub skipped: usize,
    pub warnings: Vec<String>,
}

impl ImportReport {
    pub fn summary(&self) -> String {
        format!(
            "{} · {} fila(s), {} lectura(s), {} medidor(es) nuevo(s), {} registro(s) nuevo(s), {} omitida(s)",
            self.layout, self.rows, self.readings, self.meters_created, self.registers_created, self.skipped
        )
    }
}

struct Importer<'a> {
    db: &'a Db,
    dry_run: bool,
    report: ImportReport,
    planned: HashMap<String, (i64, i64)>,
    next_fake: i64,
}

impl<'a> Importer<'a> {
    fn warn(&mut self, msg: String) {
        if self.report.warnings.len() < 25 {
            self.report.warnings.push(msg);
        }
    }

    fn ensure_target(&mut self, key: &str, kind_hint: MeterKind, reg_hint: &str) -> Result<(i64, i64)> {
        let key_clean = key.trim();
        if let Some((m, r)) = resolve_register(self.db, key_clean)? {
            return Ok((m.id, r.id));
        }
        let reg_name = if reg_hint.trim().is_empty() { "Consumo" } else { reg_hint.trim() };
        let plan_key = format!("{}|{}", norm_key(key_clean), norm_key(reg_name));
        if self.dry_run {
            if let Some(ids) = self.planned.get(&plan_key) {
                return Ok(*ids);
            }
            self.next_fake -= 1;
            let fake_m = self.next_fake;
            self.next_fake -= 1;
            let fake_r = self.next_fake;
            self.planned.insert(plan_key, (fake_m, fake_r));
            self.report.meters_created += 1;
            self.report.registers_created += 1;
            return Ok((fake_m, fake_r));
        }
        let kind = if norm_key(key_clean).contains("agua") || norm_key(key_clean).contains("water") {
            kind_hint
        } else {
            kind_hint
        };
        let mid = self.db.add_meter(
            key_clean,
            kind,
            None,
            None,
            match kind {
                MeterKind::Electricity => "digital",
                MeterKind::Water => "mechanical",
            },
            match kind {
                MeterKind::Electricity => 0,
                MeterKind::Water => 3,
            },
            Some("Creado durante una importación"),
        )?;
        let role = RegisterRole::Consumption;
        let rid = self.db.add_register(mid, reg_name, role)?;
        self.db.save_tariff(&default_tariff(mid, kind))?;
        self.report.meters_created += 1;
        self.report.registers_created += 1;
        Ok((mid, rid))
    }

    fn apply_reading(&mut self, register_id: i64, date: NaiveDate, value: f64, note: Option<&str>) -> Result<bool> {
        self.report.readings += 1;
        if self.dry_run {
            return Ok(true);
        }
        self.db
            .upsert_reading(register_id, date, value, ReadingSource::Import, None, None, note)?;
        Ok(true)
    }
}

/// Import a CSV/TSV/Excel file. Supports:
///  * long layout: a date column, a reading/value column, plus optional meter/register columns
///    (or `default_meter` for files that belong to one meter);
///  * wide layout: a date column followed by one column per meter/register.
/// With `dry_run = true` nothing is written; the report shows what would happen.
pub fn import_file(db: &Db, path: &Path, default_meter: Option<&str>, dry_run: bool) -> Result<ImportReport> {
    let table = read_table(path)?;
    let mut imp = Importer {
        db,
        dry_run,
        report: ImportReport {
            dry_run,
            ..Default::default()
        },
        planned: HashMap::new(),
        next_fake: 0,
    };
    let Some(header_idx) = table.iter().position(|r| r.iter().any(|c| !c.trim().is_empty())) else {
        return Err(CoreError::Invalid("empty file".into()));
    };
    let header: Vec<String> = table[header_idx].iter().map(|s| s.trim().to_string()).collect();
    let data_rows: Vec<&Vec<String>> = table[header_idx + 1..]
        .iter()
        .filter(|r| r.iter().any(|c| !c.trim().is_empty()))
        .collect();
    imp.report.rows = data_rows.len();

    let date_col = header.iter().position(|h| is_date_header(h)).unwrap_or(0);
    let value_col = header.iter().position(|h| is_value_header(h));
    let meter_col = header.iter().position(|h| is_meter_header(h));
    let register_col = header.iter().position(|h| is_register_header(h));
    let unit_col = header.iter().position(|h| is_unit_header(h));
    let note_col = header.iter().position(|h| is_note_header(h));
    let _source_col = header.iter().position(|h| is_source_header(h));

    let long = value_col.is_some() && (meter_col.is_some() || default_meter.is_some());

    if long {
        imp.report.layout = "Formato largo (fecha + valor)".into();
        let vcol = value_col.unwrap();
        let seen: HashSet<(i64, NaiveDate)> = HashSet::new();
        let _ = seen;
        for (ri, row) in data_rows.iter().enumerate() {
            let rownum = header_idx + 2 + ri;
            let get = |c: usize| row.get(c).map(|s| s.trim()).unwrap_or("");
            let date = match parse_date(get(date_col)) {
                Some(d) => d,
                None => {
                    imp.report.skipped += 1;
                    imp.warn(format!("fila {rownum}: fecha inválida '{}'", get(date_col)));
                    continue;
                }
            };
            let value = match parse_number(get(vcol)) {
                Some(v) if v >= 0.0 => v,
                _ => {
                    imp.report.skipped += 1;
                    imp.warn(format!("fila {rownum}: valor inválido '{}'", get(vcol)));
                    continue;
                }
            };
            let meter_val = meter_col.map(get).filter(|s| !s.is_empty()).or(default_meter).unwrap_or("");
            let reg_val = register_col.map(get).filter(|s| !s.is_empty()).unwrap_or("Consumo");
            let unit = unit_col.map(get).unwrap_or("");
            let kind_hint = if unit.is_empty() { kind_from_text(meter_val) } else { kind_from_text(unit) };
            // Prefer a fully-qualified "meter register" match, then a plain meter match.
            let key = if norm_key(reg_val) == "consumo" {
                meter_val.to_string()
            } else {
                format!("{meter_val} {reg_val}")
            };
            let (mid, rid) = match resolve_register(db, &key)? {
                Some((m, r)) => (m.id, r.id),
                None => imp.ensure_target(&key, kind_hint, &reg_val)?,
            };
            let _ = mid;
            let note = note_col.map(get).filter(|s| !s.is_empty());
            imp.apply_reading(rid, date, value, note)?;
        }
    } else if header.len() > 1 {
        imp.report.layout = "Formato ancho (fecha + una columna por medidor/registro)".into();
        // Each non-date column is a meter/register key. Resolve or create only when data exists.
        let mut cols: HashMap<usize, Option<(i64, i64)>> = HashMap::new();
        for (ci, h) in header.iter().enumerate() {
            if ci == date_col || h.trim().is_empty() || is_note_header(h) || is_source_header(h) {
                continue;
            }
            cols.insert(ci, None);
        }
        for (ri, row) in data_rows.iter().enumerate() {
            let rownum = header_idx + 2 + ri;
            let date = match row.get(date_col).and_then(|s| parse_date(s)) {
                Some(d) => d,
                None => {
                    imp.report.skipped += 1;
                    imp.warn(format!("fila {rownum}: fecha inválida '{}'", row.get(date_col).map(String::as_str).unwrap_or("")));
                    continue;
                }
            };
            let note = note_col.and_then(|c| row.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty());
            for (&ci, entry) in cols.iter_mut() {
                let raw = row.get(ci).map(|s| s.trim()).unwrap_or("");
                if raw.is_empty() {
                    continue;
                }
                let Some(value) = parse_number(raw).filter(|v| *v >= 0.0) else {
                    imp.warn(format!("fila {rownum}, columna '{}': valor no numérico '{}'", header[ci], raw));
                    continue;
                };
                if entry.is_none() {
                    let h = &header[ci];
                    *entry = Some(match resolve_register(db, h)? {
                        Some((m, r)) => (m.id, r.id),
                        None => imp.ensure_target(h, kind_from_text(h), "Consumo")?,
                    });
                }
                let (_, rid) = entry.unwrap();
                imp.apply_reading(rid, date, value, note)?;
            }
        }
    } else {
        return Err(CoreError::Invalid(
            "no se reconoció el formato: se esperaba una columna de fecha y columnas de medidor/valor".into(),
        ));
    }
    Ok(imp.report)
}

/// Export all readings in the spreadsheet-style wide CSV format:
///
/// ```csv
/// Date,ABC123,DEF456,Agua 25-15209999
/// 2026-12-18,16191,26450,6262
/// ```
///
/// One column per enabled register. Electricity columns use the serial (without an optional
/// `CFE` prefix); water columns use the meter name without its trailing brand parenthetical;
/// meters with several registers append the register name (`DEMO-02 Importación`).
/// The same file imports back with `import_file`. Returns the number of non-empty readings
/// written (not the number of date rows).
pub fn export_csv(db: &Db, path: &Path) -> Result<usize> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let mut wtr = csv::Writer::from_path(path)?;

    // (meter, register, column label)
    let mut cols: Vec<(Meter, Register, String)> = Vec::new();
    for m in db.list_meters(true)? {
        let regs: Vec<Register> = db.list_registers(m.id)?.into_iter().filter(|r| r.enabled).collect();
        let multi = regs.len() > 1;
        for r in regs {
            let base = match (m.kind, m.serial.as_deref().map(str::trim).filter(|s| !s.is_empty())) {
                (MeterKind::Electricity, Some(serial)) => export_serial_label(serial),
                _ => strip_brand_suffix(&m.name),
            };
            let mut label = if multi { format!("{base} {}", r.name) } else { base };
            if cols.iter().any(|(_, _, l)| *l == label) {
                label = format!("{} {}", strip_brand_suffix(&m.name), r.name);
            }
            let root = label.clone();
            let mut n = 2;
            while cols.iter().any(|(_, _, l)| *l == label) {
                label = format!("{root} {n}");
                n += 1;
            }
            cols.push((m.clone(), r, label));
        }
    }
    if cols.is_empty() {
        wtr.write_record(["Date"])?;
        wtr.flush()?;
        return Ok(0);
    }

    let mut header: Vec<String> = Vec::with_capacity(cols.len() + 1);
    header.push("Date".into());
    for (_, _, label) in &cols {
        header.push(label.clone());
    }
    wtr.write_record(&header)?;

    let mut maps: Vec<BTreeMap<NaiveDate, f64>> = Vec::with_capacity(cols.len());
    let mut dates: BTreeSet<NaiveDate> = BTreeSet::new();
    for (_, reg, _) in &cols {
        let mut map = BTreeMap::new();
        for r in db.list_readings(reg.id)? {
            dates.insert(r.reading_date);
            map.insert(r.reading_date, r.value);
        }
        maps.push(map);
    }
    let mut written = 0usize;
    for date in dates {
        let mut row: Vec<String> = Vec::with_capacity(cols.len() + 1);
        row.push(date.format("%Y-%m-%d").to_string());
        for map in &maps {
            match map.get(&date) {
                Some(v) => {
                    row.push(csv_number(*v));
                    written += 1;
                }
                None => row.push(String::new()),
            }
        }
        wtr.write_record(&row)?;
    }
    wtr.flush()?;
    Ok(written)
}

// ------------------------------------------------------------ device bundle

pub const BUNDLE_FORMAT: &str = "letocons-bundle";
pub const BUNDLE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Bundle {
    pub format: String,
    pub version: u32,
    pub exported_at: String,
    #[serde(default)]
    pub meters: Vec<BundleMeter>,
    #[serde(default)]
    pub photos: Vec<BundlePhoto>,
    /// Editable meter groups/locations (absent in older bundles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleMeter {
    pub name: String,
    pub kind: MeterKind,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub meter_type: String,
    #[serde(default)]
    pub reading_decimals: i64,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub registers: Vec<BundleRegister>,
    #[serde(default)]
    pub tariff: Option<BundleTariff>,
    #[serde(default)]
    pub billing_periods: Vec<BundleBillingPeriod>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleRegister {
    pub name: String,
    pub role: RegisterRole,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub readings: Vec<BundleReading>,
    #[serde(default)]
    pub targets: Vec<BundleTarget>,
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleReading {
    pub date: NaiveDate,
    pub value: f64,
    pub source: ReadingSource,
    #[serde(default)]
    pub ocr_value: Option<f64>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default = "default_true")]
    pub confirmed: bool,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleTariff {
    pub name: String,
    pub kind: TariffKind,
    pub currency: String,
    pub tax_pct: f64,
    pub fixed_charge: f64,
    #[serde(default)]
    pub flat_price: Option<f64>,
    #[serde(default)]
    pub feed_in_price: Option<f64>,
    pub cycle_anchor: NaiveDate,
    pub cycle_days: i64,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub blocks: Vec<TariffBlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleBillingPeriod {
    pub start_date: NaiveDate,
    pub end_date: NaiveDate,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundleTarget {
    pub metric: TargetMetric,
    pub period: TargetPeriod,
    pub amount: f64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BundlePhoto {
    pub original_name: String,
    pub stored_path: String,
    pub sha256: String,
    #[serde(default)]
    pub taken_at: Option<String>,
    #[serde(default)]
    pub byte_size: i64,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub ocr_candidate: Option<f64>,
    pub purge_after: String,
    #[serde(default)]
    pub meter_serial: Option<String>,
    #[serde(default)]
    pub meter_name: Option<String>,
    #[serde(default)]
    pub register_name: Option<String>,
    #[serde(default)]
    pub reading_date: Option<NaiveDate>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BundleExportReport {
    pub meters: usize,
    pub registers: usize,
    pub readings: usize,
    pub photos: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BundleImportReport {
    pub meters_created: usize,
    pub meters_updated: usize,
    pub registers_created: usize,
    pub tariffs_updated: usize,
    pub readings_new: usize,
    pub readings_updated: usize,
    pub readings_unchanged: usize,
    pub photos_added: usize,
    pub photos_linked: usize,
    pub other_updates: usize,
}

impl BundleImportReport {
    pub fn summary(&self) -> String {
        format!(
            "{} medidor(es) nuevo(s), {} actualizado(s) · {} lectura(s) nueva(s), {} actualizada(s), {} sin cambio · {} foto(s) añadida(s)",
            self.meters_created,
            self.meters_updated,
            self.readings_new,
            self.readings_updated,
            self.readings_unchanged,
            self.photos_added
        )
    }
}

fn meter_bundle_key(serial: Option<&str>, name: &str) -> String {
    match serial {
        Some(s) if !s.trim().is_empty() => format!("serial:{}", norm_key(s)),
        _ => format!("name:{}", norm_key(name)),
    }
}

/// Build the bundle object for export.
pub fn build_bundle(db: &Db, since: Option<NaiveDate>) -> Result<Bundle> {
    let mut bundle = Bundle {
        format: BUNDLE_FORMAT.into(),
        version: BUNDLE_VERSION,
        exported_at: now_iso(),
        meters: Vec::new(),
        photos: Vec::new(),
        groups: Some(db.list_groups().unwrap_or_default()),
    };
    for m in db.list_meters(true)? {
        let mut bm = BundleMeter {
            name: m.name.clone(),
            kind: m.kind,
            serial: m.serial.clone(),
            location: m.location.clone(),
            meter_type: m.meter_type.clone(),
            reading_decimals: m.reading_decimals,
            notes: m.notes.clone(),
            color: m.color.clone(),
            sort_order: m.sort_order,
            archived: m.archived,
            created_at: m.created_at.clone(),
            updated_at: m.updated_at.clone(),
            ..Default::default()
        };
        let targets = db.list_targets()?;
        for r in db.list_registers(m.id)? {
            let mut br = BundleRegister {
                name: r.name.clone(),
                role: r.role,
                enabled: r.enabled,
                sort_order: r.sort_order,
                ..Default::default()
            };
            for reading in db.list_readings(r.id)? {
                if let Some(s) = since {
                    if reading.reading_date < s {
                        continue;
                    }
                }
                br.readings.push(BundleReading {
                    date: reading.reading_date,
                    value: reading.value,
                    source: reading.source,
                    ocr_value: reading.ocr_value,
                    note: reading.note.clone(),
                    confirmed: reading.confirmed,
                    created_at: reading.created_at.clone(),
                    updated_at: reading.updated_at.clone(),
                });
            }
            for t in targets.iter().filter(|t| t.register_id == r.id) {
                br.targets.push(BundleTarget {
                    metric: t.metric,
                    period: t.period,
                    amount: t.amount,
                    enabled: t.enabled,
                });
            }
            bm.registers.push(br);
        }
        if let Some(t) = db.get_tariff(m.id)? {
            bm.tariff = Some(BundleTariff {
                name: t.name,
                kind: t.kind,
                currency: t.currency,
                tax_pct: t.tax_pct,
                fixed_charge: t.fixed_charge,
                flat_price: t.flat_price,
                feed_in_price: t.feed_in_price,
                cycle_anchor: t.cycle_anchor,
                cycle_days: t.cycle_days,
                active: t.active,
                updated_at: t.updated_at,
                blocks: t.blocks,
            });
        }
        for p in db.list_billing_periods(m.id)? {
            bm.billing_periods.push(BundleBillingPeriod {
                start_date: p.start_date,
                end_date: p.end_date,
                note: p.note,
            });
        }
        bundle.meters.push(bm);
    }

    // Photos with their meter/register/date context.
    let reg_by_id: HashMap<i64, Register> = db
        .list_all_registers()?
        .into_iter()
        .map(|r| (r.id, r))
        .collect();
    let reading_by_id: HashMap<i64, Reading> = db
        .list_all_readings()?
        .into_iter()
        .map(|r| (r.id, r))
        .collect();
    let meters_by_id: HashMap<i64, Meter> = db.list_meters(true)?.into_iter().map(|m| (m.id, m)).collect();
    for p in db.list_photos()? {
        let mut bp = BundlePhoto {
            original_name: p.original_name.clone(),
            stored_path: p.stored_path.clone(),
            sha256: p.sha256.clone(),
            taken_at: p.taken_at.clone(),
            byte_size: p.byte_size,
            ocr_text: p.ocr_text.clone(),
            ocr_candidate: p.ocr_candidate,
            purge_after: p.purge_after.clone(),
            ..Default::default()
        };
        let mut meter_id = p.meter_id;
        if let Some(rid) = p.reading_id {
            if let Some(reading) = reading_by_id.get(&rid) {
                if let Some(reg) = reg_by_id.get(&reading.register_id) {
                    meter_id = Some(reg.meter_id);
                    bp.register_name = Some(reg.name.clone());
                    bp.reading_date = Some(reading.reading_date);
                }
            }
        }
        if let Some(mid) = meter_id {
            if let Some(m) = meters_by_id.get(&mid) {
                bp.meter_serial = m.serial.clone();
                bp.meter_name = Some(m.name.clone());
            }
        }
        bundle.photos.push(bp);
    }
    Ok(bundle)
}

fn zip_write_file(zw: &mut zip::ZipWriter<std::fs::File>, name: &str, data: &[u8]) -> Result<()> {
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zw.start_file(name, opts)?;
    zw.write_all(data)?;
    Ok(())
}

/// Export all meters, registers, readings, tariffs, targets, billing periods and available photos
/// into a `.letocons.zip` bundle that Android and desktop can exchange.
pub fn export_bundle(db: &Db, data_dir: &Path, zip_path: &Path, since: Option<NaiveDate>) -> Result<BundleExportReport> {
    if let Some(parent) = zip_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let bundle = build_bundle(db, since)?;
    let mut report = BundleExportReport::default();
    for m in &bundle.meters {
        report.meters += 1;
        for r in &m.registers {
            report.registers += 1;
            report.readings += r.readings.len();
        }
    }
    let file = std::fs::File::create(zip_path)?;
    let mut zw = zip::ZipWriter::new(file);
    let json = serde_json::to_vec_pretty(&bundle)?;
    zip_write_file(&mut zw, "bundle.json", &json)?;
    for p in &bundle.photos {
        let safe = Path::new(&p.stored_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&p.stored_path);
        let path = data_dir.join("photos").join(safe);
        if let Ok(bytes) = std::fs::read(&path) {
            zip_write_file(&mut zw, &format!("photos/{safe}"), &bytes)?;
            report.photos += 1;
        }
    }
    zw.finish()?;
    Ok(report)
}

/// Merge a `.letocons.zip` bundle into the database. Meters are matched by serial (preferred) or
/// name; readings are only overwritten when the incoming `updated_at` is newer.
pub fn import_bundle(db: &Db, data_dir: &Path, zip_path: &Path, dry_run: bool) -> Result<BundleImportReport> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut json = String::new();
    archive.by_name("bundle.json")?.read_to_string(&mut json)?;
    let bundle: Bundle = serde_json::from_str(&json)?;
    if bundle.format != BUNDLE_FORMAT {
        return Err(CoreError::Invalid(format!("not a letocons bundle: format={}", bundle.format)));
    }
    if bundle.version > BUNDLE_VERSION {
        return Err(CoreError::Invalid(format!(
            "bundle version {} is newer than supported version {}",
            bundle.version, BUNDLE_VERSION
        )));
    }
    let mut report = BundleImportReport::default();
    if !dry_run {
        if let Some(incoming) = &bundle.groups {
            db.save_groups(incoming)?;
        }
    }
    let mut meter_map: HashMap<String, i64> = HashMap::new();
    if let Some(m) = bundle.meters.first() {
        let _ = m;
    }
    // Map existing meters by serial key and name key.
    for m in db.list_meters(true)? {
        meter_map.insert(meter_bundle_key(m.serial.as_deref(), &m.name), m.id);
        if m.serial.is_some() {
            meter_map.entry(format!("name:{}", norm_key(&m.name))).or_insert(m.id);
        }
    }

    let photos_dir = data_dir.join("photos");
    if !dry_run {
        std::fs::create_dir_all(&photos_dir)?;
    }
    // Keep the raw archive bytes for photos (needs mutable archive after bundle parse).
    let mut photos_to_process: Vec<BundlePhoto> = bundle.photos.clone();
    photos_to_process.sort_by(|a, b| a.stored_path.cmp(&b.stored_path));

    for bm in &bundle.meters {
        let key_serial = bm.serial.as_deref().filter(|s| !s.trim().is_empty()).map(|s| format!("serial:{}", norm_key(s)));
        let key_name = format!("name:{}", norm_key(&bm.name));
        let existing_id = key_serial.as_ref().and_then(|k| meter_map.get(k).copied()).or_else(|| meter_map.get(&key_name).copied());
        let meter_id = if let Some(id) = existing_id {
            let existing = db.get_meter(id)?;
            let should_update = existing.as_ref().map(|e| bm.updated_at.as_str() > e.updated_at.as_str() && !bm.updated_at.is_empty()).unwrap_or(false);
            if let Some(mut e) = existing {
                if should_update {
                    e.name = bm.name.clone();
                    e.kind = bm.kind;
                    e.serial = bm.serial.clone();
                    e.location = bm.location.clone();
                    e.meter_type = if bm.meter_type.is_empty() { e.meter_type.clone() } else { bm.meter_type.clone() };
                    e.reading_decimals = bm.reading_decimals;
                    e.notes = bm.notes.clone();
                    e.color = bm.color.clone();
                    e.sort_order = bm.sort_order;
                    e.archived = bm.archived;
                    if !dry_run {
                        db.update_meter(&e)?;
                    }
                    report.meters_updated += 1;
                }
            }
            id
        } else {
            report.meters_created += 1;
            if dry_run {
                // Fake negative id: children will be skipped/counted without touching the DB.
                -(report.meters_created as i64)
            } else {
                let meter_type = if bm.meter_type.is_empty() { "digital" } else { &bm.meter_type };
                let decimals = if bm.reading_decimals == 0 && bm.kind == MeterKind::Water { 3 } else { bm.reading_decimals };
                let id = db.add_meter(&bm.name, bm.kind, bm.serial.as_deref(), bm.location.as_deref(), meter_type, decimals, bm.notes.as_deref())?;
                if let Some(c) = &bm.color {
                    if let Some(mut m) = db.get_meter(id)? {
                        m.color = Some(c.clone());
                        db.update_meter(&m)?;
                    }
                }
                id
            }
        };
        if let Some(k) = key_serial {
            meter_map.insert(k, meter_id);
        }
        meter_map.insert(key_name, meter_id);

        // Registers + readings + targets
        let existing_regs: Vec<Register> = if meter_id > 0 { db.list_registers(meter_id)? } else { Vec::new() };
        for br in &bm.registers {
            let mut reg_id = existing_regs
                .iter()
                .find(|r| norm_key(&r.name) == norm_key(&br.name))
                .map(|r| r.id)
                .unwrap_or(0);
            if reg_id == 0 {
                report.registers_created += 1;
                if !dry_run && meter_id > 0 {
                    reg_id = db.add_register(meter_id, &br.name, br.role)?;
                    if !br.enabled {
                        if let Some(mut r) = db.get_register(reg_id)? {
                            r.enabled = false;
                            db.update_register(&r)?;
                        }
                    }
                } else {
                    reg_id = -1;
                }
            } else if !dry_run {
                if let Some(mut r) = db.get_register(reg_id)? {
                    if r.role != br.role || r.enabled != br.enabled {
                        r.role = br.role;
                        r.enabled = br.enabled;
                        db.update_register(&r)?;
                    }
                }
            }
            if reg_id > 0 {
                for r in &br.readings {
                    let mut incoming = Reading {
                        id: 0,
                        register_id: reg_id,
                        reading_date: r.date,
                        value: r.value,
                        source: r.source,
                        ocr_value: r.ocr_value,
                        photo_id: None,
                        note: r.note.clone(),
                        confirmed: r.confirmed,
                        created_at: if r.created_at.is_empty() { r.updated_at.clone() } else { r.created_at.clone() },
                        updated_at: if r.updated_at.is_empty() { r.created_at.clone() } else { r.updated_at.clone() },
                    };
                    match db.get_reading(reg_id, r.date)? {
                        None => {
                            report.readings_new += 1;
                            if !dry_run {
                                db.merge_reading(&incoming)?;
                            }
                        }
                        Some(existing) => {
                            if !incoming.updated_at.is_empty() && incoming.updated_at > existing.updated_at {
                                incoming.id = existing.id;
                                report.readings_updated += 1;
                                if !dry_run {
                                    db.merge_reading(&incoming)?;
                                }
                            } else {
                                report.readings_unchanged += 1;
                            }
                        }
                    }
                }
                if !dry_run {
                    for t in &br.targets {
                        if t.enabled {
                            db.upsert_target(reg_id, t.metric, t.period, t.amount)?;
                            report.other_updates += 1;
                        }
                    }
                }
            } else {
                // Dry-run fake meter/register: count readings as new.
                report.readings_new += br.readings.len();
            }
        }

        // Tariff
        if let Some(bt) = &bm.tariff {
            if meter_id > 0 {
                let existing = db.get_tariff(meter_id)?;
                let newer = existing
                    .as_ref()
                    .map(|e| bt.updated_at.is_empty() || bt.updated_at.as_str() > e.updated_at.as_str())
                    .unwrap_or(true);
                if newer {
                    report.tariffs_updated += 1;
                    if !dry_run {
                        let t = Tariff {
                            id: existing.as_ref().map(|e| e.id).unwrap_or(0),
                            meter_id,
                            name: bt.name.clone(),
                            kind: bt.kind,
                            currency: bt.currency.clone(),
                            tax_pct: bt.tax_pct,
                            fixed_charge: bt.fixed_charge,
                            flat_price: bt.flat_price,
                            feed_in_price: bt.feed_in_price,
                            cycle_anchor: bt.cycle_anchor,
                            cycle_days: bt.cycle_days.max(1),
                            active: bt.active,
                            updated_at: bt.updated_at.clone(),
                            blocks: bt.blocks.clone(),
                        };
                        db.save_tariff(&t)?;
                    }
                }
            } else {
                report.tariffs_updated += 1;
            }
        }
        // Billing periods
        for bp in &bm.billing_periods {
            if bp.end_date > bp.start_date {
                if meter_id > 0 && !dry_run {
                    db.add_billing_period(meter_id, bp.start_date, bp.end_date, bp.note.as_deref())?;
                }
                report.other_updates += 1;
            }
        }
    }

    // Photos: add file from zip if new, verify sha, then link.
    for bp in &photos_to_process {
        let safe = Path::new(&bp.stored_path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("photo.bin")
            .to_string();
        let existing_photo = db.photo_by_sha(&bp.sha256)?;
        let dest = photos_dir.join(&safe);
        let mut is_new = existing_photo.is_none();
        if is_new {
            if dry_run {
                report.photos_added += 1;
            } else {
                if !dest.exists() {
                    let zip_name = format!("photos/{}", bp.stored_path);
                    match archive.by_name(&zip_name) {
                        Ok(mut entry) => {
                            let mut bytes = Vec::new();
                            entry.read_to_end(&mut bytes)?;
                            let mut hasher = Sha256::new();
                            hasher.update(&bytes);
                            if hex::encode(hasher.finalize()) != bp.sha256 {
                                // Hash mismatch: do not trust the payload.
                                continue;
                            }
                            std::fs::write(&dest, &bytes)?;
                        }
                        Err(_) => {
                            // Only metadata was exported; if a file with this name exists, use it.
                            if !dest.exists() {
                                continue;
                            }
                        }
                    }
                }
                let _ = db.add_photo(
                    &bp.original_name,
                    &safe,
                    &bp.sha256,
                    bp.taken_at.as_deref(),
                    bp.byte_size,
                    bp.ocr_text.as_deref(),
                    bp.ocr_candidate,
                    &bp.purge_after,
                )?;
                report.photos_added += 1;
            }
        } else {
            is_new = false;
        }
        let _ = is_new;
        if dry_run {
            continue;
        }
        let Some(photo_id) = db.photo_by_sha(&bp.sha256)? else { continue };
        // Resolve meter.
        let mut meter_id: Option<i64> = None;
        if let Some(s) = bp.meter_serial.as_deref().filter(|s| !s.trim().is_empty()) {
            meter_id = meter_map.get(&format!("serial:{}", norm_key(s))).copied();
        }
        if meter_id.is_none() {
            if let Some(n) = &bp.meter_name {
                meter_id = meter_map.get(&format!("name:{}", norm_key(n))).copied();
            }
        }
        if let Some(mid) = meter_id {
            if let (Some(reg_name), Some(date)) = (&bp.register_name, bp.reading_date) {
                let reg = db.list_registers(mid)?.into_iter().find(|r| norm_key(&r.name) == norm_key(reg_name));
                if let Some(reg) = reg {
                    if let Some(reading) = db.get_reading(reg.id, date)? {
                        db.link_photo_to_reading(photo_id, mid, reading.id)?;
                        db.conn.execute(
                            "UPDATE readings SET photo_id = COALESCE(photo_id, ?1) WHERE id = ?2",
                            rusqlite::params![photo_id, reading.id],
                        )?;
                        report.photos_linked += 1;
                    }
                }
            } else {
                db.link_photo_meter(photo_id, mid)?;
            }
        }
    }
    if !dry_run {
        for m in db.list_meters(true)? {
            if let Some(loc) = m.location.as_deref() {
                db.ensure_group(loc)?;
            }
        }
    }
    Ok(report)
}

/// Parse a human-entered value with the same tolerant number parser as imports (useful for the
/// TUI's reading editor and for tests).
pub fn parse_user_value(s: &str) -> Option<f64> {
    parse_number(s)
}

/// Unix timestamp helper for backup file names.
pub fn backup_stamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true).replace(':', "-")
}

/// Copy a snapshot DB to a timestamped file inside `backup_dir` and return its path.
pub fn backup_now(db: &Db, backup_dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(backup_dir)?;
    let path = backup_dir.join(format!("letocons-{}.sqlite3", backup_stamp()));
    db.backup_to(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_number("1,234"), Some(1234.0));
        assert_eq!(parse_number("$1,234.56"), Some(1234.56));
        assert_eq!(parse_number("1.2 m³"), Some(1.2));
        assert_eq!(parse_number("1234.567"), Some(1234.567));
        assert_eq!(parse_number("12,5"), Some(12.5));
        assert_eq!(parse_number("abc"), None);
    }

    #[test]
    fn dates() {
        assert_eq!(parse_date("2026-03-15"), NaiveDate::from_ymd_opt(2026, 3, 15));
        assert_eq!(parse_date("15/03/2026"), NaiveDate::from_ymd_opt(2026, 3, 15));
        assert_eq!(parse_date("15-03-2026"), NaiveDate::from_ymd_opt(2026, 3, 15));
    }

    #[test]
    fn norm() {
        assert_eq!(norm_key("  Agua  Núm. 1 "), "agua num 1");
        assert_eq!(norm_key("m³"), "m3");
    }

    fn seed_two_meter_db() -> Db {
        let db = Db::open_in_memory().unwrap();
        let e = db.add_meter("CFE ABC123", MeterKind::Electricity, Some("CFE ABC123"), None, "digital", 0, None).unwrap();
        let er = db.add_register(e, "Consumo", RegisterRole::Consumption).unwrap();
        db.save_tariff(&default_tariff(e, MeterKind::Electricity)).unwrap();
        let w = db.add_meter("Agua 25-15209999 (ARAD)", MeterKind::Water, Some("25-15209999"), None, "mechanical", 3, None).unwrap();
        let wr = db.add_register(w, "Consumo", RegisterRole::Consumption).unwrap();
        db.save_tariff(&default_tariff(w, MeterKind::Water)).unwrap();
        db.upsert_reading(er, d(2026, 12, 18), 16191.0, ReadingSource::Manual, None, None, None).unwrap();
        db.upsert_reading(er, d(2026, 12, 19), 16192.0, ReadingSource::Manual, None, None, None).unwrap();
        db.upsert_reading(wr, d(2026, 12, 18), 6262.0, ReadingSource::Manual, None, None, None).unwrap();
        db.upsert_reading(wr, d(2026, 12, 19), 6267.0, ReadingSource::Manual, None, None, None).unwrap();
        db
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn exports_spreadsheet_wide_layout_like_attachment() {
        let db = seed_two_meter_db();
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("formarcfeagua.csv");
        let n = export_csv(&db, &out).unwrap();
        assert_eq!(n, 4);
        let text = std::fs::read_to_string(&out).unwrap();
        assert_eq!(
            text,
            "Date,ABC123,Agua 25-15209999\n2026-12-18,16191,6262\n2026-12-19,16192,6267\n"
        );
    }

    #[test]
    fn imports_attachment_style_wide_csv_into_existing_meters() {
        let db = seed_two_meter_db();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("formarcfeagua.md.csv");
        std::fs::write(
            &file,
            "Date,ABC123,Agua 25-15209999\n2026-12-20,16195,6271\n2026-12-21,16197,\n",
        )
        .unwrap();
        let rep = import_file(&db, &file, None, false).unwrap();
        assert_eq!(rep.layout, "Formato ancho (fecha + una columna por medidor/registro)");
        assert_eq!(rep.readings, 3);
        assert_eq!(rep.meters_created, 0);
        assert_eq!(rep.skipped, 0);
        let meters = db.list_meters(false).unwrap();
        assert_eq!(meters.len(), 2);
        let e = meters.iter().find(|m| m.kind == MeterKind::Electricity).unwrap();
        let er = db.default_register(e.id).unwrap().unwrap();
        assert_eq!(db.get_reading(er.id, d(2026, 12, 20)).unwrap().unwrap().value, 16195.0);
        let w = meters.iter().find(|m| m.kind == MeterKind::Water).unwrap();
        let wr = db.default_register(w.id).unwrap().unwrap();
        assert_eq!(db.get_reading(wr.id, d(2026, 12, 20)).unwrap().unwrap().value, 6271.0);
        assert!(db.get_reading(wr.id, d(2026, 12, 21)).unwrap().is_none());
    }
}
