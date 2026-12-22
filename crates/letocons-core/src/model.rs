//! Domain types shared by the TUI, the core engine and (later) the server.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MeterKind {
    #[default]
    Electricity,
    Water,
}

impl MeterKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MeterKind::Electricity => "electricity",
            MeterKind::Water => "water",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "electricity" | "electric" | "energia" | "energía" | "luz" | "kwh" => {
                Some(MeterKind::Electricity)
            }
            "water" | "agua" | "m3" | "m³" => Some(MeterKind::Water),
            _ => None,
        }
    }

    pub fn default_unit(self) -> &'static str {
        match self {
            MeterKind::Electricity => "kWh",
            MeterKind::Water => "m³",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MeterKind::Electricity => "Electricidad",
            MeterKind::Water => "Agua",
        }
    }
}

impl fmt::Display for MeterKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RegisterRole {
    /// Energy/water consumed; counted as a cost.
    #[default]
    Consumption,
    /// Energy exported to the grid (solar feed-in); counted as a credit.
    Export,
    /// Any other register (for example a generation register) — charted but not costed.
    Other,
}

impl RegisterRole {
    pub fn as_str(self) -> &'static str {
        match self {
            RegisterRole::Consumption => "consumption",
            RegisterRole::Export => "export",
            RegisterRole::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "consumption" | "consumo" | "import" | "importacion" | "importación" => {
                Some(RegisterRole::Consumption)
            }
            "export" | "exportacion" | "exportación" | "feedin" | "feed-in" | "generacion"
            | "generación" => Some(RegisterRole::Export),
            "other" | "otro" | "otra" => Some(RegisterRole::Other),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RegisterRole::Consumption => "Consumo",
            RegisterRole::Export => "Exportación",
            RegisterRole::Other => "Otro",
        }
    }
}

impl fmt::Display for RegisterRole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReadingSource {
    #[default]
    Manual,
    Photo,
    Import,
}

impl ReadingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ReadingSource::Manual => "manual",
            ReadingSource::Photo => "photo",
            ReadingSource::Import => "import",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "manual" => Some(ReadingSource::Manual),
            "photo" | "foto" | "ocr" => Some(ReadingSource::Photo),
            "import" | "imported" | "csv" | "excel" => Some(ReadingSource::Import),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ReadingSource::Manual => "manual",
            ReadingSource::Photo => "foto",
            ReadingSource::Import => "importado",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TariffKind {
    #[default]
    Block,
    Flat,
}

impl TariffKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TariffKind::Block => "block",
            TariffKind::Flat => "flat",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "block" | "blocks" | "bloques" | "escalonado" => Some(TariffKind::Block),
            "flat" | "plana" | "fija" => Some(TariffKind::Flat),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TargetMetric {
    #[default]
    Usage,
    Cost,
}
impl TargetMetric {
    pub fn as_str(self) -> &'static str {
        match self {
            TargetMetric::Usage => "usage",
            TargetMetric::Cost => "cost",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "usage" | "consumo" | "unidades" => Some(TargetMetric::Usage),
            "cost" | "costo" | "gasto" | "dinero" => Some(TargetMetric::Cost),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            TargetMetric::Usage => "consumo",
            TargetMetric::Cost => "costo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TargetPeriod {
    #[default]
    Daily,
    Weekly,
    Monthly,
    Cycle,
}
impl TargetPeriod {
    pub fn as_str(self) -> &'static str {
        match self {
            TargetPeriod::Daily => "daily",
            TargetPeriod::Weekly => "weekly",
            TargetPeriod::Monthly => "monthly",
            TargetPeriod::Cycle => "cycle",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "daily" | "dia" | "día" => Some(TargetPeriod::Daily),
            "weekly" | "semana" | "semanal" => Some(TargetPeriod::Weekly),
            "monthly" | "mes" | "mensual" => Some(TargetPeriod::Monthly),
            "cycle" | "ciclo" | "periodo" | "período" => Some(TargetPeriod::Cycle),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            TargetPeriod::Daily => "diario",
            TargetPeriod::Weekly => "semanal",
            TargetPeriod::Monthly => "mensual",
            TargetPeriod::Cycle => "ciclo",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meter {
    pub id: i64,
    pub name: String,
    pub kind: MeterKind,
    pub serial: Option<String>,
    pub location: Option<String>,
    pub meter_type: String,
    pub reading_decimals: i64,
    pub notes: Option<String>,
    pub color: Option<String>,
    pub sort_order: i64,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Register {
    pub id: i64,
    pub meter_id: i64,
    pub name: String,
    pub role: RegisterRole,
    pub enabled: bool,
    pub sort_order: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub id: i64,
    pub register_id: i64,
    pub reading_date: NaiveDate,
    pub value: f64,
    pub source: ReadingSource,
    pub ocr_value: Option<f64>,
    pub photo_id: Option<i64>,
    pub note: Option<String>,
    pub confirmed: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    pub id: i64,
    pub original_name: String,
    pub stored_path: String,
    pub sha256: String,
    pub meter_id: Option<i64>,
    pub reading_id: Option<i64>,
    pub taken_at: Option<String>,
    pub imported_at: String,
    pub byte_size: i64,
    pub ocr_text: Option<String>,
    pub ocr_candidate: Option<f64>,
    pub purge_after: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tariff {
    pub id: i64,
    pub meter_id: i64,
    pub name: String,
    pub kind: TariffKind,
    pub currency: String,
    pub tax_pct: f64,
    pub fixed_charge: f64,
    pub flat_price: Option<f64>,
    pub feed_in_price: Option<f64>,
    pub cycle_anchor: NaiveDate,
    pub cycle_days: i64,
    pub active: bool,
    pub updated_at: String,
    pub blocks: Vec<TariffBlock>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TariffBlock {
    /// Upper bound of the block in kWh for the billing cycle (inclusive). `None` = unlimited.
    pub up_to: Option<f64>,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BillingPeriod {
    pub id: i64,
    pub meter_id: i64,
    /// Inclusive start date.
    pub start_date: NaiveDate,
    /// Exclusive end date.
    pub end_date: NaiveDate,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub id: i64,
    pub register_id: i64,
    pub metric: TargetMetric,
    pub period: TargetPeriod,
    pub amount: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct MeterWithRegisters {
    pub meter: Meter,
    pub registers: Vec<Register>,
}

/// Format a float without trailing zeros, for display in the UI and text exports.
pub fn fmt_num(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() || trimmed == "-" {
            "0".to_string()
        } else {
            trimmed.to_string()
        }
    } else {
        s
    }
}

pub fn parse_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    for fmt in ["%Y-%m-%d", "%Y/%m/%d", "%d/%m/%Y", "%d-%m-%Y", "%d.%m.%Y", "%Y%m%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d);
        }
    }
    // Excel serial dates (1900 date system).
    if let Ok(n) = s.parse::<f64>() {
        if (1.0..=80000.0).contains(&n) {
            let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
            return epoch.checked_add_signed(chrono::Duration::days(n.trunc() as i64));
        }
    }
    None
}

impl FromStr for MeterKind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        MeterKind::parse(s).ok_or_else(|| format!("unknown meter kind: {s}"))
    }
}
impl FromStr for RegisterRole {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        RegisterRole::parse(s).ok_or_else(|| format!("unknown register role: {s}"))
    }
}
impl FromStr for ReadingSource {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        ReadingSource::parse(s).ok_or_else(|| format!("unknown reading source: {s}"))
    }
}
impl FromStr for TariffKind {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        TariffKind::parse(s).ok_or_else(|| format!("unknown tariff kind: {s}"))
    }
}
impl FromStr for TargetMetric {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        TargetMetric::parse(s).ok_or_else(|| format!("unknown target metric: {s}"))
    }
}
impl FromStr for TargetPeriod {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        TargetPeriod::parse(s).ok_or_else(|| format!("unknown target period: {s}"))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid data: {0}")]
    Invalid(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("csv error: {0}")]
    Csv(#[from] csv::Error),
    #[error("excel error: {0}")]
    Excel(String),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, CoreError>;
