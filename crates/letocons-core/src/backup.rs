//! Full desktop backup (SQLite snapshot + portable bundle + audit photos) with read-back
//! verification before wiping all local data.

use crate::db::{now_iso, Db};
use crate::exchange::build_bundle;
use crate::model::{CoreError, Result};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default)]
pub struct FullBackupReport {
    pub meters: usize,
    pub registers: usize,
    pub readings: usize,
    pub photos: usize,
    pub groups: usize,
    pub bytes: u64,
}

fn temp_path(tag: &str) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "letocons-backup-{}-{}-{}.tmp",
        tag,
        std::process::id(),
        n
    ))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn zip_entry_opts() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)
}

fn write_zip_entry(zw: &mut zip::ZipWriter<std::fs::File>, name: &str, data: &[u8]) -> Result<()> {
    zw.start_file(name, zip_entry_opts())?;
    zw.write_all(data)?;
    Ok(())
}

fn count_bundle_groups(bundle_json: &serde_json::Value) -> usize {
    let groups = bundle_json.get("groups");
    let mut n = 0usize;
    if let Some(g) = groups {
        if let Some(obj) = g.as_object() {
            for key in ["electricity", "water"] {
                if let Some(arr) = obj.get(key).and_then(|v| v.as_array()) {
                    n += arr.len();
                }
            }
        } else if let Some(arr) = g.as_array() {
            n += arr.len();
        }
    }
    n
}

/// Write a complete desktop backup zip containing:
/// - `bundle.json` (portable bundle importable by desktop and Android)
/// - `letocons.sqlite3` (exact consistent SQLite snapshot)
/// - `photos/...` (audit photo files present on disk)
/// - `manifest.json` (counts and SHA-256 hashes for verification)
pub fn write_full_backup(
    db: &Db,
    data_dir: &Path,
    out_path: &Path,
    app_version: &str,
) -> Result<FullBackupReport> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let bundle = build_bundle(db, None)?;
    let mut report = FullBackupReport::default();
    let mut entries: BTreeMap<String, String> = BTreeMap::new();

    let bundle_json = serde_json::to_vec_pretty(&bundle)?;
    for m in &bundle.meters {
        report.meters += 1;
        report.registers += m.registers.len();
        for r in &m.registers {
            report.readings += r.readings.len();
        }
    }
    report.groups = count_bundle_groups(&serde_json::to_value(&bundle)?);

    // Exact SQLite snapshot.
    let db_tmp = temp_path("db");
    db.backup_to(&db_tmp).map_err(|e| CoreError::Invalid(format!("no se pudo crear el snapshot SQLite: {e}")))?;
    let db_bytes = std::fs::read(&db_tmp)?;
    let _ = std::fs::remove_file(&db_tmp);

    // Audit photo files present on disk.
    let photos_dir = data_dir.join("photos");
    let mut photos: Vec<(String, Vec<u8>)> = Vec::new();
    for p in db.list_photos()? {
        let rel = p.stored_path.trim().trim_start_matches('/').replace('\\', "/");
        if rel.is_empty() || rel.contains("..") {
            continue;
        }
        let path = photos_dir.join(&rel);
        if let Ok(bytes) = std::fs::read(&path) {
            report.photos += 1;
            photos.push((format!("photos/{rel}"), bytes));
        }
    }

    entries.insert("bundle.json".into(), sha256_hex(&bundle_json));
    entries.insert("letocons.sqlite3".into(), sha256_hex(&db_bytes));
    for (name, bytes) in &photos {
        entries.insert(name.clone(), sha256_hex(bytes));
    }
    let manifest = json!({
        "format": "letocons-full-backup",
        "version": 1,
        "app": "letocons",
        "platform": "desktop",
        "app_version": app_version,
        "exported_at": now_iso(),
        "meters": report.meters,
        "registers": report.registers,
        "readings": report.readings,
        "photos": report.photos,
        "groups": report.groups,
        "entries": entries,
    });
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)?;

    let tmp_out = out_path.with_extension("zip.part");
    let file = std::fs::File::create(&tmp_out)?;
    let mut zw = zip::ZipWriter::new(file);
    write_zip_entry(&mut zw, "manifest.json", &manifest_bytes)?;
    write_zip_entry(&mut zw, "bundle.json", &bundle_json)?;
    write_zip_entry(&mut zw, "letocons.sqlite3", &db_bytes)?;
    for (name, bytes) in &photos {
        write_zip_entry(&mut zw, name, bytes)?;
    }
    let file = zw.finish()?;
    file.sync_all().ok();
    drop(file);
    std::fs::rename(&tmp_out, out_path)?;
    report.bytes = std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0);
    Ok(report)
}

/// Read the backup zip back, validate the manifest hashes, portable bundle and SQLite snapshot,
/// and return the verified counts.
pub fn verify_full_backup(zip_path: &Path) -> Result<FullBackupReport> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf)?;
        files.insert(entry.name().to_string(), buf);
    }
    let manifest_bytes = files
        .get("manifest.json")
        .ok_or_else(|| CoreError::Invalid("el backup no contiene manifest.json".into()))?;
    let manifest: serde_json::Value = serde_json::from_slice(manifest_bytes)?;
    if manifest.get("format").and_then(|v| v.as_str()) != Some("letocons-full-backup") {
        return Err(CoreError::Invalid("manifest.json no es un backup completo de letocons".into()));
    }
    let entries = manifest
        .get("entries")
        .and_then(|v| v.as_object())
        .ok_or_else(|| CoreError::Invalid("manifest.json no contiene hashes".into()))?;
    for (name, expected) in entries {
        let Some(bytes) = files.get(name) else {
            return Err(CoreError::Invalid("falta la entrada {name} en el backup".into()));
        };
        let expected = expected.as_str().unwrap_or("");
        if !expected.is_empty() && sha256_hex(bytes) != expected {
            return Err(CoreError::Invalid("hash inválido para {name}".into()));
        }
    }
    let bundle_bytes = files
        .get("bundle.json")
        .ok_or_else(|| CoreError::Invalid("el backup no contiene bundle.json".into()))?;
    let bundle: serde_json::Value = serde_json::from_slice(bundle_bytes)?;
    if bundle.get("format").and_then(|v| v.as_str()) != Some("letocons-bundle") {
        return Err(CoreError::Invalid("bundle.json inválido".into()));
    }
    let db_bytes = files
        .get("letocons.sqlite3")
        .ok_or_else(|| CoreError::Invalid("el backup no contiene letocons.sqlite3".into()))?;
    let db_tmp = temp_path("verify-db");
    std::fs::write(&db_tmp, db_bytes)?;
    let check = (|| -> Result<(usize, usize, usize)> {
        let db = Db::open(&db_tmp)?;
        let meters = db.list_meters(true)?;
        let mut registers = 0usize;
        let mut readings = 0usize;
        for m in &meters {
            let regs = db.list_registers(m.id)?;
            registers += regs.len();
            for r in regs {
                readings += db.list_readings(r.id)?.len();
            }
        }
        Ok((meters.len(), registers, readings))
    })();
    let _ = std::fs::remove_file(&db_tmp);
    let (meters, registers, readings) = check?;
    let manifest_usize = |key: &str| -> Result<usize> {
        manifest
            .get(key)
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .ok_or_else(|| CoreError::Invalid("manifest.json sin '{key}'".into()))
    };
    if meters != manifest_usize("meters")? {
        return Err(CoreError::Invalid("el número de medidores del snapshot no coincide con el manifest".into()));
    }
    if registers != manifest_usize("registers")? {
        return Err(CoreError::Invalid("el número de registros del snapshot no coincide con el manifest".into()));
    }
    if readings != manifest_usize("readings")? {
        return Err(CoreError::Invalid("el número de lecturas del snapshot no coincide con el manifest".into()));
    }
    let photos_entries = files.keys().filter(|k| k.starts_with("photos/")).count();
    if photos_entries != manifest_usize("photos")? {
        return Err(CoreError::Invalid("el número de fotos del backup no coincide con el manifest".into()));
    }
    let groups = manifest_usize("groups")?;
    Ok(FullBackupReport {
        meters,
        registers,
        readings,
        photos: photos_entries,
        groups,
        bytes: std::fs::metadata(zip_path).map(|m| m.len()).unwrap_or(0),
    })
}

fn remove_dir_contents(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Wipe all local desktop data (structured DB, audit photos, local backup snapshots) while
/// preserving the just-created backup file. The DB is left empty and marked seeded so the sample
/// data is not re-imported on next launch, and groups are cleared too.
pub fn wipe_local_data(db: &Db, data_dir: &Path, backup_dir: &Path, keep_backup: &Path) -> Result<()> {
    db.wipe_all()?;
    let photos_dir = data_dir.join("photos");
    remove_dir_contents(&photos_dir);
    let keep_canon = std::fs::canonicalize(keep_backup).ok();
    let backup_canon = std::fs::canonicalize(backup_dir).ok();
    if backup_canon.as_ref() != keep_canon.as_ref() {
        if let Ok(rd) = std::fs::read_dir(backup_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                let same = keep_canon
                    .as_ref()
                    .and_then(|k| std::fs::canonicalize(&p).ok().map(|pc| &pc == k))
                    .unwrap_or(false);
                if same {
                    continue;
                }
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
    Ok(())
}

/// Remove leftover `.part` temp exports.
pub fn cleanup_partial_backups(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().extension().and_then(|s| s.to_str()) == Some("part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MeterKind, ReadingSource, RegisterRole};
    use crate::seed::default_tariff;
    use chrono::NaiveDate;

    #[test]
    fn full_backup_verifies_then_wipes_everything() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(data_dir.join("photos")).unwrap();
        let db_path = data_dir.join("letocons.db");
        let db = Db::open(&db_path).unwrap();
        let m = db.add_meter("Demo meter", MeterKind::Electricity, Some("DEMO-1"), Some("Group Test"), "digital", 0, None).unwrap();
        let r = db.add_register(m, "Consumo", RegisterRole::Consumption).unwrap();
        db.save_tariff(&default_tariff(m, MeterKind::Electricity)).unwrap();
        db.upsert_reading(r, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), 100.0, ReadingSource::Manual, None, None, None).unwrap();
        let groups_before = db.list_groups(MeterKind::Electricity).unwrap().len()
            + db.list_groups(MeterKind::Water).unwrap().len();
        std::fs::write(data_dir.join("photos").join("abc.jpg"), b"fakejpeg").unwrap();
        db.add_photo("x.jpg", "abc.jpg", "hash1", None, 8, None, None, "2027-01-01T00:00:00Z").unwrap();
        let backup_dir = dir.path().join("backups");
        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::write(backup_dir.join("old.sqlite3"), b"old").unwrap();

        let out = dir.path().join("full.zip");
        let rep = write_full_backup(&db, &data_dir, &out, "test").unwrap();
        assert_eq!(rep.meters, 1);
        assert_eq!(rep.readings, 1);
        assert_eq!(rep.photos, 1);
        let ver = verify_full_backup(&out).unwrap();
        assert_eq!(ver.meters, 1);
        assert_eq!(ver.readings, 1);
        assert_eq!(ver.photos, 1);
        assert_eq!(ver.groups, groups_before);

        // Tampered copy must fail verification.
        let tampered = dir.path().join("tampered.zip");
        let mut bytes = std::fs::read(&out).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&tampered, bytes).unwrap();
        assert!(verify_full_backup(&tampered).is_err());

        wipe_local_data(&db, &data_dir, &backup_dir, &out).unwrap();
        assert_eq!(db.list_meters(true).unwrap().len(), 0);
        assert!(db.list_photos().unwrap().is_empty());
        assert_eq!(db.list_groups(MeterKind::Electricity).unwrap().len(), 0);
        assert_eq!(db.list_groups(MeterKind::Water).unwrap().len(), 0);
        assert_eq!(db.get_meta("seeded").unwrap().as_deref(), Some("1"));
        assert!(!data_dir.join("photos").join("abc.jpg").exists());
        assert!(!backup_dir.join("old.sqlite3").exists());
        assert!(out.exists());
        assert!(verify_full_backup(&out).is_ok());
    }
}
