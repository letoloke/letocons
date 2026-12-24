use chrono::{Duration, NaiveDate};
use letocons_core::analysis::*;
use letocons_core::charts::*;
use letocons_core::db::*;
use letocons_core::exchange::*;
use letocons_core::model::*;
use letocons_core::seed::*;
use letocons_core::tariff::*;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn reading(id: i64, date: NaiveDate, value: f64) -> Reading {
    Reading {
        id,
        register_id: 1,
        reading_date: date,
        value,
        source: ReadingSource::Manual,
        ocr_value: None,
        photo_id: None,
        note: None,
        confirmed: true,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

#[test]
fn interpolation_between_readings() {
    let readings = vec![reading(1, d(2026, 12, 1), 100.0), reading(2, d(2026, 12, 4), 130.0)];
    let pts = daily_series(&readings, d(2026, 12, 1), d(2026, 12, 6));
    // Usage on Dec 1, 2, 3 is 10 each (interpolated); Dec 4 has no future reading yet.
    assert_eq!(pts[0].consumption, Some(10.0));
    assert_eq!(pts[1].consumption, Some(10.0));
    assert_eq!(pts[2].consumption, Some(10.0));
    assert_eq!(pts[3].consumption, None);
    assert_eq!(pts[4].consumption, None);
    assert!(pts[0].consumption_estimated);
    assert!(pts[2].consumption_estimated);
    assert_eq!(pts[0].reading_id, Some(1));
    assert_eq!(pts[1].reading_id, None);
    let s = sum_range(&pts, d(2026, 12, 1), d(2026, 12, 3));
    assert!((s.total - 30.0).abs() < 1e-9);
    assert_eq!(s.estimated_days, 3);
}

#[test]
fn simple_daily_deltas_are_not_estimated() {
    let readings = vec![
        reading(1, d(2026, 12, 1), 100.0),
        reading(2, d(2026, 12, 2), 110.0),
        reading(3, d(2026, 12, 3), 125.0),
    ];
    let pts = daily_series(&readings, d(2026, 12, 1), d(2026, 12, 3));
    assert_eq!(pts[0].consumption, Some(10.0));
    assert_eq!(pts[1].consumption, Some(15.0));
    assert_eq!(pts[2].consumption, None);
    assert!(!pts[0].consumption_estimated);
    assert!(!pts[1].consumption_estimated);
}

#[test]
fn readings_before_range_are_used_for_bracketing() {
    let readings = vec![reading(1, d(2026, 11, 29), 90.0), reading(2, d(2026, 12, 3), 130.0)];
    let pts = daily_series(&readings, d(2026, 12, 1), d(2026, 12, 2));
    assert_eq!(pts[0].consumption, Some(10.0));
    assert_eq!(pts[1].consumption, Some(10.0));
    assert!(pts[0].consumption_estimated);
}

#[test]
fn aggregation_by_week_and_month() {
    let readings = vec![
        reading(1, d(2026, 11, 29), 0.0),
        reading(2, d(2026, 12, 1), 2.0),
        reading(3, d(2026, 12, 2), 5.0),
        reading(4, d(2026, 12, 8), 12.0),
    ];
    let pts = daily_series(&readings, d(2026, 11, 29), d(2026, 12, 8));
    let months = aggregate(&pts, Granularity::Month);
    assert_eq!(months.len(), 2);
    assert!((months[0].value - 2.0).abs() < 1e-9); // Nov 29..30
    assert!((months[1].value - 10.0).abs() < 1e-9); // Dec 1..7
    let weeks = aggregate(&pts, Granularity::Week);
    let total: f64 = weeks.iter().map(|w| w.value).sum();
    assert!((total - 12.0).abs() < 0.5, "weeks total {total}");
}

#[test]
fn block_allocation_synthetic() {
    let blocks = cfe_blocks();
    // 350 @ 1.010 + 450 @ 1.171 + 200 @ 1.505 = 1181.45
    let energy = allocate_blocks(&blocks, 0.0, 1000.0);
    assert!((energy - 1181.45).abs() < 0.01, "energy={energy}");
    let after_first = allocate_blocks(&blocks, 350.0, 450.0);
    assert!((after_first - 526.95).abs() < 0.01);
    let last = allocate_blocks(&blocks, 1200.0, 100.0);
    assert!((last - 401.6).abs() < 0.01);
    // Splitting a day across a boundary gives the same total as one allocation.
    let split = allocate_blocks(&blocks, 330.0, 30.0) + allocate_blocks(&blocks, 360.0, 30.0);
    let whole = allocate_blocks(&blocks, 330.0, 60.0);
    assert!((split - whole).abs() < 1e-9);
}

fn seeded_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    seed_meters(&db).unwrap();
    db
}

fn meter_by_serial(db: &Db, serial: &str) -> Meter {
    db.list_meters(false).unwrap().into_iter().find(|m| m.serial.as_deref() == Some(serial)).unwrap()
}

#[test]
fn demo_seed_is_neutral_and_complete() {
    let db = seeded_db();
    let meters = db.list_meters(false).unwrap();
    assert_eq!(meters.len(), 4);
    assert_eq!(db.list_all_readings().unwrap().len(), 28);
    assert!(db.list_photos().unwrap().is_empty());
}

#[test]
fn block_tariff_cost_synthetic() {
    let db = Db::open_in_memory().unwrap();
    let mid = db.add_meter("Prueba", MeterKind::Electricity, Some("TEST-01"), None, "digital", 0, None).unwrap();
    let rid = db.add_register(mid, "Consumo", RegisterRole::Consumption).unwrap();
    db.save_tariff(&default_tariff(mid, MeterKind::Electricity)).unwrap();
    // Billing cycle starts 2026-01-01 (60 days). Readings on Jan 1 and Feb 1 bracket 1000 kWh
    // spread over Jan 1..Jan 31 (31 days, all inside the cycle).
    db.upsert_reading(rid, d(2026, 1, 1), 1000.0, ReadingSource::Manual, None, None, None).unwrap();
    db.upsert_reading(rid, d(2026, 2, 1), 2000.0, ReadingSource::Manual, None, None, None).unwrap();
    let cost = meter_cost_for_range(&db, mid, d(2026, 1, 1), d(2026, 1, 31)).unwrap();
    assert!((cost.usage - 1000.0).abs() < 0.01, "usage={}", cost.usage);
    assert!((cost.energy - 1181.45).abs() < 0.02, "energy={}", cost.energy);
    assert!((cost.tax - 189.032).abs() < 0.02, "tax={}", cost.tax);
    assert!((cost.fixed - 148.22).abs() < 0.001);
    assert!((cost.total - 1518.702).abs() < 0.03, "total={}", cost.total);
    // A later range within the same cycle has no fixed charge and no usage.
    let after = meter_cost_for_range(&db, mid, d(2026, 2, 2), d(2026, 2, 2)).unwrap();
    assert_eq!(after.usage, 0.0);
    assert_eq!(after.fixed, 0.0);
}

#[test]
fn demo_water_flat_cost() {
    let db = seeded_db();
    let meter = meter_by_serial(&db, "DEMO-AGUA-03");
    let mut t = db.get_tariff(meter.id).unwrap().unwrap();
    t.flat_price = Some(25.0);
    db.save_tariff(&t).unwrap();
    let reg = db.default_register(meter.id).unwrap().unwrap();
    // Existing last reading is 2026-12-21 = 122.010 m³; add Dec 22 = 122.260 m³.
    db.upsert_reading(reg.id, d(2026, 12, 22), 122.260, ReadingSource::Manual, None, None, None).unwrap();
    let cost = meter_cost_for_range(&db, meter.id, d(2026, 12, 21), d(2026, 12, 21)).unwrap();
    assert!((cost.usage - 0.25).abs() < 1e-9, "usage={}", cost.usage);
    assert!((cost.energy - 6.25).abs() < 1e-9, "energy={}", cost.energy);
    assert!((cost.total - 6.25).abs() < 1e-9);
}

#[test]
fn export_credit_is_subtracted_after_tax() {
    let db = seeded_db();
    let meter = meter_by_serial(&db, "DEMO-SOL-02");
    let mut t = db.get_tariff(meter.id).unwrap().unwrap();
    t.feed_in_price = Some(2.0);
    db.save_tariff(&t).unwrap();
    let regs = db.list_registers(meter.id).unwrap();
    let export = regs.iter().find(|r| r.role == RegisterRole::Export).unwrap().clone();
    let import = regs.iter().find(|r| r.role == RegisterRole::Consumption).unwrap().clone();
    // Existing last readings are Dec 21 (import 5061, export 333). Add Dec 22: +10 kWh, +6 kWh.
    db.upsert_reading(import.id, d(2026, 12, 22), 5071.0, ReadingSource::Manual, None, None, None).unwrap();
    db.upsert_reading(export.id, d(2026, 12, 22), 339.0, ReadingSource::Manual, None, None, None).unwrap();
    let cost = meter_cost_for_range(&db, meter.id, d(2026, 12, 21), d(2026, 12, 21)).unwrap();
    // 10 kWh falls in the first block: 10.10; IVA 1.616; credit 12.0.
    assert!((cost.usage - 10.0).abs() < 1e-9);
    assert!((cost.energy - 10.10).abs() < 1e-9);
    assert!((cost.tax - 1.616).abs() < 1e-9);
    assert!((cost.credit - 12.0).abs() < 1e-9);
    assert!((cost.total - (10.10 + 1.616 - 12.0)).abs() < 1e-9);
}

#[test]
fn explicit_billing_periods_and_fixed_cycles() {
    let mut t = default_tariff(1, MeterKind::Electricity);
    t.cycle_anchor = d(2026, 1, 1);
    t.cycle_days = 60;
    let periods = vec![BillingPeriod {
        id: 1,
        meter_id: 1,
        start_date: d(2026, 2, 1),
        end_date: d(2026, 3, 5),
        note: None,
    }];
    let c = cycle_for(&t, &periods, d(2026, 2, 20));
    assert_eq!(c.start, d(2026, 2, 1));
    assert_eq!(c.end, d(2026, 3, 5));
    let c2 = cycle_for(&t, &periods, d(2026, 3, 5));
    assert_eq!(c2.start, d(2026, 3, 2)); // 60-day fixed cycle from Jan 1
    assert_eq!(c2.end, d(2026, 5, 1));
}

#[test]
fn anomalies_flag_a_jump_only() {
    let mut pts = Vec::new();
    let start = d(2026, 11, 1);
    for i in 0..20 {
        pts.push(DailyPoint {
            date: start + Duration::days(i),
            consumption: Some(10.0 + (i % 3) as f64 * 0.2),
            cumulative: None,
            cumulative_estimated: false,
            consumption_estimated: false,
            reading_id: None,
        });
    }
    pts.push(DailyPoint {
        date: start + Duration::days(20),
        consumption: Some(40.0),
        cumulative: None,
        cumulative_estimated: false,
        consumption_estimated: false,
        reading_id: None,
    });
    let a = detect_anomalies(&pts, AnomalyOptions::default());
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].value, 40.0);
}

#[test]
fn forecast_projects_from_trailing_average() {
    let mut pts = Vec::new();
    let start = d(2026, 1, 1);
    for i in 0..10 {
        pts.push(DailyPoint {
            date: start + Duration::days(i),
            consumption: Some(10.0),
            cumulative: None,
            cumulative_estimated: false,
            consumption_estimated: false,
            reading_id: None,
        });
    }
    let f = period_forecast(&pts, d(2026, 1, 1), d(2026, 1, 31), d(2026, 1, 10), 14).unwrap();
    assert!((f.to_date - 100.0).abs() < 1e-9);
    assert_eq!(f.remaining_days, 21);
    assert!((f.projected - 310.0).abs() < 1e-9);
    assert_eq!(f.basis_days, 10);
}

#[test]
fn missing_alerts_and_never_read() {
    let db = seeded_db();
    let alerts = missing_alerts(&db, d(2026, 12, 24)).unwrap();
    // Demo readings end on Dec 21 → 3 days missing.
    assert!(alerts.iter().any(|a| a.meter_name == "Casa Electricidad" && a.days_missing == 3));
    assert!(alerts.iter().any(|a| a.meter_name == "Solar Bidireccional" && a.days_missing == 3));
    // The analog demo meter has no readings at all: it is reported once it is 2 days old.
    let later = missing_alerts(&db, d(2027, 1, 10)).unwrap();
    assert!(later.iter().any(|a| a.meter_name == "Casa Analógico" && a.never_read));
}

#[test]
fn targets_warn_and_exceed() {
    let db = seeded_db();
    let meter = meter_by_serial(&db, "DEMO-LUZ-01");
    let reg = db.default_register(meter.id).unwrap().unwrap();
    db.upsert_target(reg.id, TargetMetric::Usage, TargetPeriod::Monthly, 10.0).unwrap();
    let statuses = evaluate_targets(&db, d(2026, 12, 22)).unwrap();
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0].state, TargetState::Exceeded);
    assert!(statuses[0].current > 0.0);
}

#[test]
fn csv_wide_and_long_import() {
    let db = seeded_db();
    let dir = tempfile::tempdir().unwrap();
    let wide = dir.path().join("wide.csv");
    std::fs::write(
        &wide,
        "Fecha,DEMO-LUZ-01,DEMO-AGUA-03,Agua Nueva\n2026-12-22,12095,122.260,5.5\n2026-12-23,12110,122.500,\n",
    )
    .unwrap();
    let dry = import_file(&db, &wide, None, true).unwrap();
    assert_eq!(dry.readings, 5);
    assert_eq!(dry.meters_created, 1);
    assert_eq!(db.list_meters(false).unwrap().len(), 4);
    let rep = import_file(&db, &wide, None, false).unwrap();
    assert_eq!(rep.readings, 5);
    assert_eq!(rep.meters_created, 1);
    let luz = meter_by_serial(&db, "DEMO-LUZ-01");
    let reg = db.default_register(luz.id).unwrap().unwrap();
    assert_eq!(db.get_reading(reg.id, d(2026, 12, 22)).unwrap().unwrap().value, 12095.0);
    let new_meter = db.list_meters(false).unwrap().into_iter().find(|m| m.name == "Agua Nueva").unwrap();
    assert_eq!(new_meter.kind, MeterKind::Water);

    let long = dir.path().join("long.csv");
    std::fs::write(
        &long,
        "fecha;medidor;registro;valor\n24/12/2026;DEMO-LUZ-01;Consumo;12125\n24/12/2026;Solar Bidireccional;Exportación;345\n",
    )
    .unwrap();
    let rep = import_file(&db, &long, None, false).unwrap();
    assert_eq!(rep.readings, 2);
    assert_eq!(rep.meters_created, 0);
    assert_eq!(db.get_reading(reg.id, d(2026, 12, 24)).unwrap().unwrap().value, 12125.0);
    let solar = meter_by_serial(&db, "DEMO-SOL-02");
    let exp = db.list_registers(solar.id).unwrap().into_iter().find(|r| r.role == RegisterRole::Export).unwrap();
    assert_eq!(db.get_reading(exp.id, d(2026, 12, 24)).unwrap().unwrap().value, 345.0);
}

#[test]
fn csv_export_roundtrip() {
    let db = seeded_db();
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("export.csv");
    let n = export_csv(&db, &out).unwrap();
    assert_eq!(n, 28);
    let db2 = seeded_db();
    let rep = import_file(&db2, &out, None, false).unwrap();
    assert_eq!(rep.skipped, 0);
    assert_eq!(rep.readings, 28);
    assert_eq!(rep.meters_created, 0);
}

#[test]
fn bundle_roundtrip_and_idempotence() {
    let db = seeded_db();
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("photos")).unwrap();
    std::fs::write(data.join("photos/abc.heic"), b"fake-photo-bytes").unwrap();
    use sha2::{Digest, Sha256};
    let sha = hex::encode(Sha256::digest(b"fake-photo-bytes"));
    let luz = meter_by_serial(&db, "DEMO-LUZ-01");
    let reg = db.default_register(luz.id).unwrap().unwrap();
    let rd = db.get_reading(reg.id, d(2026, 12, 15)).unwrap().unwrap();
    let pid = db
        .add_photo("sample.heic", "abc.heic", &sha, Some("2026-12-15T10:00:00"), 16, None, None, "2027-03-15T00:00:00Z")
        .unwrap();
    db.link_photo_to_reading(pid, luz.id, rd.id).unwrap();
    let zip = dir.path().join("out.letocons.zip");
    let exp = export_bundle(&db, &data, &zip, None).unwrap();
    assert_eq!(exp.meters, 4);
    assert_eq!(exp.readings, 28);
    // Audit photos are local-only: no photo payloads or photo entries are exported.
    assert_eq!(exp.photos, 0);
    {
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip).unwrap()).unwrap();
        assert_eq!(z.len(), 1);
        assert_eq!(z.by_index(0).unwrap().name(), "bundle.json");
        let mut json = String::new();
        std::io::Read::read_to_string(&mut z.by_name("bundle.json").unwrap(), &mut json).unwrap();
        assert!(!json.contains("\"photos\""));
        assert!(!json.contains("abc.heic"));
    }

    let db2 = Db::open_in_memory().unwrap();
    let rep = import_bundle(&db2, &data, &zip, false).unwrap();
    assert_eq!(rep.meters_created, 4);
    assert_eq!(rep.meters_updated, 0);
    assert_eq!(rep.readings_new, 28);
    assert_eq!(rep.photos_added, 0);
    assert_eq!(rep.photos_linked, 0);
    assert!(db2.list_photos().unwrap().is_empty());
    assert_eq!(db2.list_meters(false).unwrap().len(), 4);
    let luz2 = meter_by_serial(&db2, "DEMO-LUZ-01");
    let reg2 = db2.default_register(luz2.id).unwrap().unwrap();
    assert_eq!(db2.get_reading(reg2.id, d(2026, 12, 15)).unwrap().unwrap().value, 12000.0);
    assert!(data.join("photos/abc.heic").exists());
    let again = import_bundle(&db2, &data, &zip, false).unwrap();
    assert_eq!(again.meters_created, 0);
    assert_eq!(again.readings_new, 0);
    assert_eq!(again.photos_added, 0);
}

#[test]
fn photo_retention_purges_file_and_keeps_reading() {
    let db = seeded_db();
    let dir = tempfile::tempdir().unwrap();
    let photos = dir.path().join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    std::fs::write(photos.join("old.jpg"), b"old").unwrap();
    let luz = meter_by_serial(&db, "DEMO-LUZ-01");
    let reg = db.default_register(luz.id).unwrap().unwrap();
    let rd = db.get_reading(reg.id, d(2026, 12, 15)).unwrap().unwrap();
    let pid = db
        .add_photo("old.jpg", "old.jpg", "deadbeef", None, 3, None, None, "2026-12-01T00:00:00Z")
        .unwrap();
    db.link_photo_to_reading(pid, luz.id, rd.id).unwrap();
    db.conn.execute("UPDATE readings SET photo_id=?1 WHERE id=?2", rusqlite::params![pid, rd.id]).unwrap();
    let n = purge_due_photos(&db, dir.path(), "2026-12-21T00:00:00Z").unwrap();
    assert_eq!(n, 1);
    assert!(!photos.join("old.jpg").exists());
    assert!(db.get_reading(reg.id, d(2026, 12, 15)).unwrap().is_some());
}

#[test]
fn chart_smoke() {
    let vals: Vec<Option<f64>> = (0..30).map(|i| Some((i as f64).sin().abs() * 10.0 + 1.0)).collect();
    let series = vec![vals.clone(), vals.iter().map(|v| v.map(|x| x * 0.6)).collect()];
    let g = line_chart(&series, 60, 10, 0.0, nice_max(11.0));
    assert_eq!(g.to_lines().len(), 10);
    assert!(g.to_lines().iter().all(|l| l.chars().count() == 60));
    assert!(!g.is_empty());
    let b = bar_chart(&vals, 60, 8, 0.0, 11.0);
    assert!(!b.is_empty());
    assert_eq!(heat_level(0.0, 10.0), 0);
    assert_eq!(heat_level(0.1, 10.0), 1);
    assert_eq!(heat_level(10.0, 10.0), 4);
}

#[test]
fn groups_crud_and_bundle_roundtrip() {
    let db = Db::open_in_memory().unwrap();
    // Presets exist independently for each kind.
    assert!(!db.list_groups(MeterKind::Electricity).unwrap().is_empty());
    assert!(!db.list_groups(MeterKind::Water).unwrap().is_empty());

    // Same group name can exist in both kinds; duplicates are rejected only within a kind.
    let e_groups = db.add_group(MeterKind::Electricity, "ZonaX").unwrap();
    assert!(e_groups.iter().any(|g| g == "ZonaX"));
    assert!(db.add_group(MeterKind::Electricity, "zonax").is_err());
    let w_groups = db.add_group(MeterKind::Water, "ZonaX").unwrap();
    assert!(w_groups.iter().any(|g| g == "ZonaX"));

    let e_ant = db
        .add_meter("Medidor E Demo", MeterKind::Electricity, Some("DEMO-E1"), Some("ZonaX"), "digital", 0, None)
        .unwrap();
    let _e_other = db
        .add_meter("Medidor E Otro", MeterKind::Electricity, Some("DEMO-E2"), Some("Otra"), "digital", 0, None)
        .unwrap();
    let w_ant = db
        .add_meter("Medidor W Demo", MeterKind::Water, Some("DEMO-W1"), Some("ZonaX"), "mechanical", 3, None)
        .unwrap();
    let w_other = db
        .add_meter("Medidor W Otro", MeterKind::Water, Some("DEMO-W2"), Some("Otra"), "mechanical", 3, None)
        .unwrap();

    // Renaming electricity "ZonaX" only updates electricity meters.
    let renamed = db.rename_group(MeterKind::Electricity, "ZonaX", "ZonaX E").unwrap();
    assert!(renamed.iter().any(|g| g == "ZonaX E"));
    assert!(!renamed.iter().any(|g| g == "ZonaX"));
    assert_eq!(db.get_meter(e_ant).unwrap().unwrap().location.as_deref(), Some("ZonaX E"));
    assert_eq!(db.get_meter(w_ant).unwrap().unwrap().location.as_deref(), Some("ZonaX"));
    assert!(db.list_groups(MeterKind::Water).unwrap().iter().any(|g| g == "ZonaX"));
    // Water "Otra" exists independently from electricity "Otra".
    assert!(db.list_groups(MeterKind::Water).unwrap().iter().any(|g| g == "Otra"));
    assert!(db.list_groups(MeterKind::Electricity).unwrap().iter().any(|g| g == "Otra"));

    // Deleting the water group only unassigns water meters.
    let w_left = db.delete_group(MeterKind::Water, "ZonaX").unwrap();
    assert!(!w_left.iter().any(|g| g == "ZonaX"));
    assert_eq!(db.get_meter(w_ant).unwrap().unwrap().location, None);
    assert_eq!(db.get_meter(e_ant).unwrap().unwrap().location.as_deref(), Some("ZonaX E"));
    assert_eq!(db.get_meter(w_other).unwrap().unwrap().location.as_deref(), Some("Otra"));

    // Bundle round-trip preserves per-kind groups and locations.
    db.add_group(MeterKind::Electricity, "Solar").unwrap();
    db.add_group(MeterKind::Water, "Solar").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let zpath = dir.path().join("groups.letocons.zip");
    export_bundle(&db, dir.path(), &zpath, None).unwrap();
    {
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zpath).unwrap()).unwrap();
        let mut json = String::new();
        std::io::Read::read_to_string(&mut z.by_name("bundle.json").unwrap(), &mut json).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        let groups = v.get("groups").unwrap();
        assert!(groups.get("electricity").and_then(|x| x.as_array()).is_some());
        assert!(groups.get("water").and_then(|x| x.as_array()).is_some());
        assert!(groups.get("electricity").unwrap().as_array().unwrap().iter().any(|g| g == "Solar"));
        assert!(groups.get("water").unwrap().as_array().unwrap().iter().any(|g| g == "Solar"));
    }
    let db2 = Db::open_in_memory().unwrap();
    import_bundle(&db2, dir.path(), &zpath, false).unwrap();
    assert!(db2.list_groups(MeterKind::Electricity).unwrap().iter().any(|g| g == "Solar"));
    assert!(db2.list_groups(MeterKind::Water).unwrap().iter().any(|g| g == "Solar"));
    let e2 = db2.list_meters(false).unwrap().into_iter().find(|m| m.serial.as_deref() == Some("DEMO-E1")).unwrap();
    let w2 = db2.list_meters(false).unwrap().into_iter().find(|m| m.serial.as_deref() == Some("DEMO-W1")).unwrap();
    assert_eq!(e2.kind, MeterKind::Electricity);
    assert_eq!(e2.location.as_deref(), Some("ZonaX E"));
    assert_eq!(w2.kind, MeterKind::Water);
    assert_eq!(w2.location, None);

    // Legacy bundles with a flat groups array still import: map into both kinds and keep
    // each meter's location in its own kind.
    let legacy = dir.path().join("legacy.letocons.zip");
    {
        let mut zin = zip::ZipArchive::new(std::fs::File::open(&zpath).unwrap()).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&{
            let mut s = String::new();
            std::io::Read::read_to_string(&mut zin.by_name("bundle.json").unwrap(), &mut s).unwrap();
            s
        })
        .unwrap();
        json["groups"] = serde_json::json!(["LegacyComun"]);
        let file = std::fs::File::create(&legacy).unwrap();
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("bundle.json", opts).unwrap();
        use std::io::Write;
        zw.write_all(&serde_json::to_vec(&json).unwrap()).unwrap();
        zw.finish().unwrap();
    }
    let db3 = Db::open_in_memory().unwrap();
    import_bundle(&db3, dir.path(), &legacy, false).unwrap();
    assert!(db3.list_groups(MeterKind::Electricity).unwrap().iter().any(|g| g == "LegacyComun"));
    assert!(db3.list_groups(MeterKind::Water).unwrap().iter().any(|g| g == "LegacyComun"));
    let e3 = db3.list_meters(false).unwrap().into_iter().find(|m| m.serial.as_deref() == Some("DEMO-E1")).unwrap();
    let w3 = db3.list_meters(false).unwrap().into_iter().find(|m| m.serial.as_deref() == Some("DEMO-W1")).unwrap();
    assert_eq!(e3.location.as_deref(), Some("ZonaX E"));
    assert_eq!(w3.location, None);
}

#[test]
fn legacy_group_meta_migrates_per_kind() {
    let db = Db::open_in_memory().unwrap();
    let e = db
        .add_meter("E legacy", MeterKind::Electricity, Some("DEMO-LE"), Some("SoloE"), "digital", 0, None)
        .unwrap();
    let w = db
        .add_meter("W legacy", MeterKind::Water, Some("DEMO-LW"), Some("SoloW"), "mechanical", 3, None)
        .unwrap();
    // Simulate the old shared flat list stored in meta.
    db.set_meta("groups", r#"["Compartido"]"#).unwrap();
    let eg = db.list_groups(MeterKind::Electricity).unwrap();
    let wg = db.list_groups(MeterKind::Water).unwrap();
    assert!(eg.iter().any(|g| g == "Compartido"));
    assert!(wg.iter().any(|g| g == "Compartido"));
    assert!(eg.iter().any(|g| g == "SoloE"));
    assert!(!eg.iter().any(|g| g == "SoloW"));
    assert!(wg.iter().any(|g| g == "SoloW"));
    assert!(!wg.iter().any(|g| g == "SoloE"));
    // Existing meter locations/readings are untouched.
    assert_eq!(db.get_meter(e).unwrap().unwrap().location.as_deref(), Some("SoloE"));
    assert_eq!(db.get_meter(w).unwrap().unwrap().location.as_deref(), Some("SoloW"));
}
