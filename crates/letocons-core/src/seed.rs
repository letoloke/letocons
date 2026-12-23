//! Built-in demonstration dataset and helpers for the photo audit trail.
//!
//! The public seed contains only neutral demo meters — no real photos, serials or readings.

use crate::db::Db;
use crate::model::*;
use chrono::{Duration, NaiveDate};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Default billing-cycle anchor for new tariffs (editable per meter).
pub const CFE_ANCHOR: &str = "2026-01-01";

/// Preset meter groups / locations shown in the forms and group navigation.
/// Additional custom values already stored on meters are preserved alongside these.
pub const METER_GROUPS: &[&str] = &["Casa", "Oficina", "Local", "Jardín"];
pub const CFE_CYCLE_DAYS: i64 = 60;

/// Default block limits: 350 kWh @ 1.010, next 450 @ 1.171, next 400 @ 1.505, remainder @ 4.016.
pub fn cfe_blocks() -> Vec<TariffBlock> {
    vec![
        TariffBlock { up_to: Some(350.0), price: 1.010 },
        TariffBlock { up_to: Some(800.0), price: 1.171 },
        TariffBlock { up_to: Some(1200.0), price: 1.505 },
        TariffBlock { up_to: None, price: 4.016 },
    ]
}

pub fn default_tariff(meter_id: i64, kind: MeterKind) -> Tariff {
    let anchor = NaiveDate::parse_from_str(CFE_ANCHOR, "%Y-%m-%d").unwrap();
    match kind {
        MeterKind::Electricity => Tariff {
            id: 0,
            meter_id,
            name: "CFE 1D (predeterminada)".into(),
            kind: TariffKind::Block,
            currency: "MXN".into(),
            tax_pct: 16.0,
            fixed_charge: 148.22,
            flat_price: None,
            feed_in_price: Some(0.0),
            cycle_anchor: anchor,
            cycle_days: CFE_CYCLE_DAYS,
            active: true,
            updated_at: String::new(),
            blocks: cfe_blocks(),
        },
        MeterKind::Water => Tariff {
            id: 0,
            meter_id,
            name: "Agua (tarifa plana — editar precio)".into(),
            kind: TariffKind::Flat,
            currency: "MXN".into(),
            tax_pct: 0.0,
            fixed_charge: 0.0,
            flat_price: Some(0.0),
            feed_in_price: None,
            cycle_anchor: anchor,
            cycle_days: CFE_CYCLE_DAYS,
            active: true,
            updated_at: String::new(),
            blocks: Vec::new(),
        },
    }
}

pub fn is_seeded(db: &Db) -> bool {
    db.get_meta("seeded").ok().flatten().as_deref() == Some("1")
}

fn demo_date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

/// Populate an empty database with neutral demonstration meters and readings.
/// Does nothing if the database already contains meters.
pub fn seed_meters(db: &Db) -> Result<usize> {
    if !db.list_meters(true)?.is_empty() {
        db.set_meta("seeded", "1")?;
        return Ok(0);
    }
    let mut created = 0usize;
    let note = Some("Datos de demostración; edita o borra este medidor.");

    // 1) Digital electricity meter with daily readings.
    let electric = db.add_meter(
        "Casa Electricidad",
        MeterKind::Electricity,
        Some("DEMO-LUZ-01"),
        None,
        "digital",
        0,
        note,
    )?;
    let reg = db.add_register(electric, "Consumo", RegisterRole::Consumption)?;
    db.save_tariff(&default_tariff(electric, MeterKind::Electricity))?;
    for (day, value) in [
        (15, 12000.0), (16, 12012.0), (17, 12026.0), (18, 12033.0),
        (19, 12051.0), (20, 12064.0), (21, 12080.0),
    ] {
        db.upsert_reading(reg, demo_date(day), value, ReadingSource::Manual, None, None, Some("Lectura de demostración"))?;
    }
    created += 1;

    // 2) Bidirectional solar meter with import (consumption) and export registers.
    let solar = db.add_meter(
        "Solar Bidireccional",
        MeterKind::Electricity,
        Some("DEMO-SOL-02"),
        None,
        "bidirectional",
        0,
        Some("Demostración de medidor bidireccional con dos registros."),
    )?;
    let import = db.add_register(solar, "Importación", RegisterRole::Consumption)?;
    let export = db.add_register(solar, "Exportación", RegisterRole::Export)?;
    db.save_tariff(&default_tariff(solar, MeterKind::Electricity))?;
    for (day, imp, exp) in [
        (15, 5000.0, 300.0), (16, 5009.0, 306.0), (17, 5021.0, 309.0),
        (18, 5028.0, 315.0), (19, 5042.0, 322.0), (20, 5050.0, 326.0),
        (21, 5061.0, 333.0),
    ] {
        db.upsert_reading(import, demo_date(day), imp, ReadingSource::Manual, None, None, Some("Lectura de demostración"))?;
        db.upsert_reading(export, demo_date(day), exp, ReadingSource::Manual, None, None, Some("Lectura de demostración"))?;
    }
    created += 1;

    // 3) Mechanical water meter with three decimals.
    let water = db.add_meter(
        "Agua Casa",
        MeterKind::Water,
        Some("DEMO-AGUA-03"),
        None,
        "mechanical",
        3,
        Some("Demostración de medidor de agua (m³)."),
    )?;
    let wreg = db.add_register(water, "Consumo", RegisterRole::Consumption)?;
    db.save_tariff(&default_tariff(water, MeterKind::Water))?;
    for (day, value) in [
        (15, 120.500), (16, 120.780), (17, 121.030), (18, 121.250),
        (19, 121.560), (20, 121.790), (21, 122.010),
    ] {
        db.upsert_reading(wreg, demo_date(day), value, ReadingSource::Manual, None, None, Some("Lectura de demostración"))?;
    }
    created += 1;

    // 4) Analog meter: intentionally without readings (manual entry in v1).
    let analog = db.add_meter(
        "Casa Analógico",
        MeterKind::Electricity,
        Some("DEMO-ANA-04"),
        None,
        "analog",
        0,
        Some("Medidor analógico de demostración: la lectura se captura manualmente."),
    )?;
    db.add_register(analog, "Consumo", RegisterRole::Consumption)?;
    db.save_tariff(&default_tariff(analog, MeterKind::Electricity))?;
    created += 1;

    db.set_meta("seeded", "1")?;
    Ok(created)
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hex::encode(hasher.finalize()))
}

/// Delete photos whose `purge_after` has passed, including their files on disk. Readings are
/// kept and simply lose the photo reference. Returns the number purged.
pub fn purge_due_photos(db: &Db, data_dir: &Path, now: &str) -> Result<usize> {
    let due = db.photos_purge_due(now)?;
    let mut n = 0;
    for p in due {
        let path = data_dir.join("photos").join(&p.stored_path);
        if path.exists() {
            let _ = std::fs::remove_file(&path);
        }
        db.delete_photo_row(p.id)?;
        n += 1;
    }
    Ok(n)
}

/// Kept so callers can compute a photo retention deadline (90 days) consistently.
pub fn retention_deadline(from_rfc3339: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(from_rfc3339)
        .map(|dt| (dt + Duration::days(90)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_else(|_| from_rfc3339.to_string())
}
