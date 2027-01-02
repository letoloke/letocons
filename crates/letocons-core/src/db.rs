//! SQLite persistence. All timestamps are UTC RFC 3339 strings; dates are local calendar dates.

use crate::model::*;
use chrono::{NaiveDate, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::path::{Path, PathBuf};

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn today_local() -> NaiveDate {
    chrono::Local::now().date_naive()
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS meters (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('electricity','water')),
    serial TEXT,
    location TEXT,
    meter_type TEXT NOT NULL DEFAULT 'digital',
    reading_decimals INTEGER NOT NULL DEFAULT 0,
    notes TEXT,
    color TEXT,
    sort_order INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS registers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    meter_id INTEGER NOT NULL REFERENCES meters(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    role TEXT NOT NULL CHECK(role IN ('consumption','export','other')),
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    UNIQUE(meter_id, name)
);
CREATE TABLE IF NOT EXISTS photos (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    original_name TEXT NOT NULL,
    stored_path TEXT NOT NULL,
    sha256 TEXT NOT NULL UNIQUE,
    meter_id INTEGER REFERENCES meters(id) ON DELETE SET NULL,
    reading_id INTEGER REFERENCES readings(id) ON DELETE SET NULL,
    taken_at TEXT,
    imported_at TEXT NOT NULL,
    byte_size INTEGER NOT NULL,
    ocr_text TEXT,
    ocr_candidate REAL,
    purge_after TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS readings (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    register_id INTEGER NOT NULL REFERENCES registers(id) ON DELETE CASCADE,
    reading_date TEXT NOT NULL,
    value REAL NOT NULL,
    source TEXT NOT NULL CHECK(source IN ('manual','photo','import')),
    ocr_value REAL,
    photo_id INTEGER REFERENCES photos(id) ON DELETE SET NULL,
    note TEXT,
    confirmed INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(register_id, reading_date)
);
CREATE INDEX IF NOT EXISTS idx_readings_register_date ON readings(register_id, reading_date);
CREATE TABLE IF NOT EXISTS tariffs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    meter_id INTEGER NOT NULL REFERENCES meters(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('block','flat')),
    currency TEXT NOT NULL DEFAULT 'MXN',
    tax_pct REAL NOT NULL DEFAULT 0,
    fixed_charge REAL NOT NULL DEFAULT 0,
    flat_price REAL,
    feed_in_price REAL,
    cycle_anchor TEXT NOT NULL,
    cycle_days INTEGER NOT NULL DEFAULT 60,
    active INTEGER NOT NULL DEFAULT 1,
    updated_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tariff_blocks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    tariff_id INTEGER NOT NULL REFERENCES tariffs(id) ON DELETE CASCADE,
    up_to REAL,
    price REAL NOT NULL,
    sort_order INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS billing_periods (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    meter_id INTEGER NOT NULL REFERENCES meters(id) ON DELETE CASCADE,
    start_date TEXT NOT NULL,
    end_date TEXT NOT NULL,
    note TEXT,
    UNIQUE(meter_id, start_date)
);
CREATE TABLE IF NOT EXISTS targets (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    register_id INTEGER NOT NULL REFERENCES registers(id) ON DELETE CASCADE,
    metric TEXT NOT NULL CHECK(metric IN ('usage','cost')),
    period TEXT NOT NULL CHECK(period IN ('daily','weekly','monthly','cycle')),
    amount REAL NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    UNIQUE(register_id, metric, period)
);
"#;

pub struct Db {
    pub conn: Connection,
    pub path: Option<PathBuf>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        let db = Self {
            conn,
            path: Some(path.to_path_buf()),
        };
        db.configure()?;
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn, path: None };
        db.configure()?;
        db.migrate()?;
        Ok(db)
    }

    fn configure(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA journal_mode = WAL;",
        )?;
        Ok(())
    }

    fn migrate(&self) -> Result<()> {
        self.conn.execute_batch(SCHEMA)?;
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES('schema_version','1')
             ON CONFLICT(key) DO NOTHING",
            [],
        )?;
        Ok(())
    }

    /// Delete every meter, register, reading, tariff, target, billing period, photo row and group,
    /// leaving an empty database marked seeded so sample data is not imported next launch.
    pub fn wipe_all(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             BEGIN IMMEDIATE;
             DELETE FROM targets;
             DELETE FROM readings;
             DELETE FROM photos;
             DELETE FROM tariff_blocks;
             DELETE FROM tariffs;
             DELETE FROM billing_periods;
             DELETE FROM registers;
             DELETE FROM meters;
             DELETE FROM sqlite_sequence;
             DELETE FROM meta;
             INSERT INTO meta(key, value) VALUES ('schema_version', '1');
             INSERT INTO meta(key, value) VALUES ('seeded', '1');
             INSERT INTO meta(key, value) VALUES ('groups', '{\"electricity\":[],\"water\":[]}');
             COMMIT;
             PRAGMA foreign_keys = ON;",
        )?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES(?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- meter groups (per kind)

    fn clean_group_list(items: impl IntoIterator<Item = String>) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for raw in items {
            let name = raw.trim();
            if name.is_empty() || name.eq_ignore_ascii_case("sin grupo") || name.eq_ignore_ascii_case("ungrouped") {
                continue;
            }
            if !out.iter().any(|g| g.eq_ignore_ascii_case(name)) {
                out.push(name.to_string());
            }
        }
        out
    }

    fn write_group_lists(&self, electricity: &[String], water: &[String]) -> Result<()> {
        let val = serde_json::json!({
            "electricity": Self::clean_group_list(electricity.iter().cloned()),
            "water": Self::clean_group_list(water.iter().cloned()),
        });
        self.set_meta("groups", &serde_json::to_string(&val)?)?;
        Ok(())
    }

    /// Load both kind-scoped group lists, migrating the old shared flat `groups` array (or a missing
    /// value) into independent electricity/water lists and preserving every meter's location.
    fn group_lists_from_meta(&self) -> Result<(Vec<String>, Vec<String>)> {
        let raw = self.get_meta("groups")?;
        let meters = self.list_meters(true)?;
        let locations_of = |kind: MeterKind| -> Vec<String> {
            meters
                .iter()
                .filter(|m| m.kind == kind)
                .filter_map(|m| m.location.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_string()))
                .collect()
        };
        let presets: Vec<String> = crate::seed::METER_GROUPS.iter().map(|s| s.to_string()).collect();
        let mut elec: Vec<String>;
        let mut water: Vec<String>;
        let mut need_write = false;
        match raw.as_deref() {
            None => {
                elec = Self::clean_group_list(presets.clone());
                water = Self::clean_group_list(presets);
                need_write = true;
            }
            Some(text) => match serde_json::from_str::<serde_json::Value>(text) {
                Ok(serde_json::Value::Object(obj)) => {
                    let arr = |key: &str| -> Vec<String> {
                        obj.get(key)
                            .and_then(|v| v.as_array())
                            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                            .unwrap_or_default()
                    };
                    elec = Self::clean_group_list(arr("electricity"));
                    water = Self::clean_group_list(arr("water"));
                }
                Ok(serde_json::Value::Array(arr)) => {
                    // Legacy shared list: map it into both kinds, then keep each meter's own location.
                    let flat: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
                    let mut base = flat;
                    base.extend(presets);
                    elec = Self::clean_group_list(base.clone());
                    water = Self::clean_group_list(base);
                    need_write = true;
                }
                _ => {
                    elec = Self::clean_group_list(presets.clone());
                    water = Self::clean_group_list(presets);
                    need_write = true;
                }
            },
        }
        for loc in locations_of(MeterKind::Electricity) {
            if !elec.iter().any(|g| g.eq_ignore_ascii_case(&loc)) {
                elec.push(loc);
                need_write = true;
            }
        }
        for loc in locations_of(MeterKind::Water) {
            if !water.iter().any(|g| g.eq_ignore_ascii_case(&loc)) {
                water.push(loc);
                need_write = true;
            }
        }
        if need_write {
            self.write_group_lists(&elec, &water)?;
        }
        Ok((elec, water))
    }

    /// Both kind-scoped group lists (electricity, water).
    pub fn all_groups(&self) -> Result<(Vec<String>, Vec<String>)> {
        self.group_lists_from_meta()
    }

    /// Ordered unique group names for one meter kind.
    pub fn list_groups(&self, kind: MeterKind) -> Result<Vec<String>> {
        let (e, w) = self.group_lists_from_meta()?;
        Ok(match kind {
            MeterKind::Electricity => e,
            MeterKind::Water => w,
        })
    }

    /// Save one kind's group list (the other kind is untouched).
    pub fn save_groups(&self, kind: MeterKind, groups: &[String]) -> Result<Vec<String>> {
        let (mut e, mut w) = self.group_lists_from_meta()?;
        let clean = Self::clean_group_list(groups.iter().cloned());
        match kind {
            MeterKind::Electricity => e = clean.clone(),
            MeterKind::Water => w = clean.clone(),
        }
        self.write_group_lists(&e, &w)?;
        Ok(clean)
    }

    /// Save both kind lists at once (used by bundle import).
    pub fn save_all_groups(&self, electricity: &[String], water: &[String]) -> Result<()> {
        self.write_group_lists(electricity, water)
    }

    pub fn ensure_group(&self, kind: MeterKind, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || name.eq_ignore_ascii_case("sin grupo") || name.eq_ignore_ascii_case("ungrouped") {
            return Ok(());
        }
        let (mut e, mut w) = self.group_lists_from_meta()?;
        let list = match kind {
            MeterKind::Electricity => &mut e,
            MeterKind::Water => &mut w,
        };
        if !list.iter().any(|g| g.eq_ignore_ascii_case(name)) {
            list.push(name.to_string());
            self.write_group_lists(&e, &w)?;
        }
        Ok(())
    }

    /// Add a new empty group for one kind. Same name is allowed independently in the other kind.
    pub fn add_group(&self, kind: MeterKind, name: &str) -> Result<Vec<String>> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::Invalid("el nombre del grupo es obligatorio".into()));
        }
        if name.eq_ignore_ascii_case("sin grupo") || name.eq_ignore_ascii_case("ungrouped") {
            return Err(CoreError::Invalid("ese nombre de grupo está reservado".into()));
        }
        let mut groups = self.list_groups(kind)?;
        if groups.iter().any(|g| g.eq_ignore_ascii_case(name)) {
            return Err(CoreError::Invalid("ya existe un grupo con ese nombre".into()));
        }
        groups.push(name.to_string());
        self.save_groups(kind, &groups)
    }

    /// Rename a group in one kind and update only meters of that kind assigned to it.
    pub fn rename_group(&self, kind: MeterKind, old: &str, new: &str) -> Result<Vec<String>> {
        let old = old.trim();
        let new = new.trim();
        if new.is_empty() {
            return Err(CoreError::Invalid("el nombre del grupo es obligatorio".into()));
        }
        if new.eq_ignore_ascii_case("sin grupo") || new.eq_ignore_ascii_case("ungrouped") {
            return Err(CoreError::Invalid("ese nombre de grupo está reservado".into()));
        }
        let mut groups = self.list_groups(kind)?;
        let Some(pos) = groups.iter().position(|g| g.eq_ignore_ascii_case(old)) else {
            return Err(CoreError::Invalid("grupo no encontrado".into()));
        };
        if groups.iter().enumerate().any(|(i, g)| i != pos && g.eq_ignore_ascii_case(new)) {
            return Err(CoreError::Invalid("ya existe un grupo con ese nombre".into()));
        }
        groups[pos] = new.to_string();
        let saved = self.save_groups(kind, &groups)?;
        let now = now_iso();
        for m in self.list_meters(true)? {
            if m.kind != kind {
                continue;
            }
            let matches = m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(old)).unwrap_or(false);
            if matches {
                self.conn.execute(
                    "UPDATE meters SET location=?1, updated_at=?2 WHERE id=?3",
                    params![new, now, m.id],
                )?;
            }
        }
        Ok(saved)
    }

    /// Delete a group in one kind; only meters of that kind assigned to it become ungrouped.
    pub fn delete_group(&self, kind: MeterKind, name: &str) -> Result<Vec<String>> {
        let name = name.trim();
        let mut groups = self.list_groups(kind)?;
        let before = groups.len();
        groups.retain(|g| !g.eq_ignore_ascii_case(name));
        if groups.len() == before {
            return Err(CoreError::Invalid("grupo no encontrado".into()));
        }
        let saved = self.save_groups(kind, &groups)?;
        let now = now_iso();
        for m in self.list_meters(true)? {
            if m.kind != kind {
                continue;
            }
            let matches = m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(name)).unwrap_or(false);
            if matches {
                self.conn.execute(
                    "UPDATE meters SET location=NULL, updated_at=?1 WHERE id=?2",
                    params![now, m.id],
                )?;
            }
        }
        Ok(saved)
    }

    /// Snapshot the database to `dest`, creating parent directories. Uses VACUUM INTO, which is
    /// transactionally consistent even while WAL mode is active.
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if dest.exists() {
            let _ = std::fs::remove_file(dest);
        }
        let dest_str = dest.to_string_lossy().replace('\'', "''");
        self.conn.execute_batch(&format!("VACUUM INTO '{}'", dest_str))?;
        Ok(())
    }

    // ---------------------------------------------------------------- meters

    fn row_to_meter(row: &Row<'_>) -> rusqlite::Result<Meter> {
        let kind: String = row.get("kind")?;
        Ok(Meter {
            id: row.get("id")?,
            name: row.get("name")?,
            kind: MeterKind::parse(&kind).unwrap_or(MeterKind::Electricity),
            serial: row.get("serial")?,
            location: row.get("location")?,
            meter_type: row.get("meter_type")?,
            reading_decimals: row.get("reading_decimals")?,
            notes: row.get("notes")?,
            color: row.get("color")?,
            sort_order: row.get("sort_order")?,
            archived: row.get::<_, i64>("archived")? != 0,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn list_meters(&self, include_archived: bool) -> Result<Vec<Meter>> {
        let sql = if include_archived {
            "SELECT * FROM meters ORDER BY sort_order, name COLLATE NOCASE"
        } else {
            "SELECT * FROM meters WHERE archived = 0 ORDER BY sort_order, name COLLATE NOCASE"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], Self::row_to_meter)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_meter(&self, id: i64) -> Result<Option<Meter>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM meters WHERE id = ?1", params![id], Self::row_to_meter)
            .optional()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_meter(
        &self,
        name: &str,
        kind: MeterKind,
        serial: Option<&str>,
        location: Option<&str>,
        meter_type: &str,
        reading_decimals: i64,
        notes: Option<&str>,
    ) -> Result<i64> {
        let now = now_iso();
        let order: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(sort_order),0)+1 FROM meters", [], |r| r.get(0))?;
        self.conn.execute(
            "INSERT INTO meters(name, kind, serial, location, meter_type, reading_decimals, notes, sort_order, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)",
            params![name, kind.as_str(), serial, location, meter_type, reading_decimals, notes, order, now],
        )?;
        let id = self.conn.last_insert_rowid();
        if let Some(loc) = location {
            self.ensure_group(kind, loc)?;
        }
        Ok(id)
    }

    pub fn update_meter(&self, m: &Meter) -> Result<()> {
        self.conn.execute(
            "UPDATE meters SET name=?1, kind=?2, serial=?3, location=?4, meter_type=?5,
                reading_decimals=?6, notes=?7, color=?8, sort_order=?9, archived=?10, updated_at=?11
             WHERE id=?12",
            params![
                m.name,
                m.kind.as_str(),
                m.serial,
                m.location,
                m.meter_type,
                m.reading_decimals,
                m.notes,
                m.color,
                m.sort_order,
                if m.archived { 1 } else { 0 },
                now_iso(),
                m.id
            ],
        )?;
        if let Some(loc) = m.location.as_deref() {
            self.ensure_group(m.kind, loc)?;
        }
        Ok(())
    }

    pub fn delete_meter(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM meters WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ------------------------------------------------------------- registers

    fn row_to_register(row: &Row<'_>) -> rusqlite::Result<Register> {
        let role: String = row.get("role")?;
        Ok(Register {
            id: row.get("id")?,
            meter_id: row.get("meter_id")?,
            name: row.get("name")?,
            role: RegisterRole::parse(&role).unwrap_or(RegisterRole::Consumption),
            enabled: row.get::<_, i64>("enabled")? != 0,
            sort_order: row.get("sort_order")?,
        })
    }

    pub fn list_registers(&self, meter_id: i64) -> Result<Vec<Register>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM registers WHERE meter_id = ?1 ORDER BY sort_order, name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![meter_id], Self::row_to_register)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_all_registers(&self) -> Result<Vec<Register>> {
        let mut stmt = self.conn.prepare("SELECT * FROM registers ORDER BY meter_id, sort_order, id")?;
        let rows = stmt.query_map([], Self::row_to_register)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_register(&self, id: i64) -> Result<Option<Register>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM registers WHERE id = ?1", params![id], Self::row_to_register)
            .optional()?)
    }

    pub fn add_register(&self, meter_id: i64, name: &str, role: RegisterRole) -> Result<i64> {
        let order: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sort_order),0)+1 FROM registers WHERE meter_id=?1",
            params![meter_id],
            |r| r.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO registers(meter_id, name, role, sort_order) VALUES(?1,?2,?3,?4)",
            params![meter_id, name, role.as_str(), order],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_register(&self, r: &Register) -> Result<()> {
        self.conn.execute(
            "UPDATE registers SET name=?1, role=?2, enabled=?3, sort_order=?4 WHERE id=?5",
            params![r.name, r.role.as_str(), if r.enabled { 1 } else { 0 }, r.sort_order, r.id],
        )?;
        Ok(())
    }

    pub fn delete_register(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM registers WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn meter_with_registers(&self, meter_id: i64) -> Result<Option<MeterWithRegisters>> {
        let Some(meter) = self.get_meter(meter_id)? else {
            return Ok(None);
        };
        let registers = self.list_registers(meter_id)?;
        Ok(Some(MeterWithRegisters { meter, registers }))
    }

    /// Find the register for a meter: by exact name (case-insensitive), else the first
    /// consumption register, else the first register.
    pub fn default_register(&self, meter_id: i64) -> Result<Option<Register>> {
        let regs = self.list_registers(meter_id)?;
        Ok(regs
            .iter()
            .find(|r| r.enabled && r.role == RegisterRole::Consumption)
            .or_else(|| regs.iter().find(|r| r.enabled))
            .or_else(|| regs.first())
            .cloned())
    }

    // -------------------------------------------------------------- readings

    fn row_to_reading(row: &Row<'_>) -> rusqlite::Result<Reading> {
        let source: String = row.get("source")?;
        let date: String = row.get("reading_date")?;
        Ok(Reading {
            id: row.get("id")?,
            register_id: row.get("register_id")?,
            reading_date: NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap_or_default(),
            value: row.get("value")?,
            source: ReadingSource::parse(&source).unwrap_or(ReadingSource::Manual),
            ocr_value: row.get("ocr_value")?,
            photo_id: row.get("photo_id")?,
            note: row.get("note")?,
            confirmed: row.get::<_, i64>("confirmed")? != 0,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }

    pub fn list_readings(&self, register_id: i64) -> Result<Vec<Reading>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM readings WHERE register_id = ?1 ORDER BY reading_date, id",
        )?;
        let rows = stmt.query_map(params![register_id], Self::row_to_reading)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_all_readings(&self) -> Result<Vec<Reading>> {
        let mut stmt = self.conn.prepare("SELECT * FROM readings ORDER BY register_id, reading_date")?;
        let rows = stmt.query_map([], Self::row_to_reading)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn get_reading(&self, register_id: i64, date: NaiveDate) -> Result<Option<Reading>> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM readings WHERE register_id = ?1 AND reading_date = ?2",
                params![register_id, date.format("%Y-%m-%d").to_string()],
                Self::row_to_reading,
            )
            .optional()?)
    }

    /// Insert or replace a reading. Returns its id. The original created_at is preserved.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_reading(
        &self,
        register_id: i64,
        date: NaiveDate,
        value: f64,
        source: ReadingSource,
        ocr_value: Option<f64>,
        photo_id: Option<i64>,
        note: Option<&str>,
    ) -> Result<i64> {
        let now = now_iso();
        let ds = date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT INTO readings(register_id, reading_date, value, source, ocr_value, photo_id, note, confirmed, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,1,?8,?8)
             ON CONFLICT(register_id, reading_date) DO UPDATE SET
                value=excluded.value, source=excluded.source, ocr_value=excluded.ocr_value,
                photo_id=COALESCE(excluded.photo_id, readings.photo_id), note=excluded.note,
                confirmed=1, updated_at=excluded.updated_at",
            params![register_id, ds, value, source.as_str(), ocr_value, photo_id, note, now],
        )?;
        let id: i64 = self.conn.query_row(
            "SELECT id FROM readings WHERE register_id=?1 AND reading_date=?2",
            params![register_id, ds],
            |r| r.get(0),
        )?;
        Ok(id)
    }

    /// Merge a reading coming from a bundle: only overwrite when the incoming updated_at is
    /// newer than the existing row (or the row does not exist).
    pub fn merge_reading(&self, r: &Reading) -> Result<i64> {
        if let Some(existing) = self.get_reading(r.register_id, r.reading_date)? {
            if existing.updated_at >= r.updated_at {
                return Ok(existing.id);
            }
        }
        let ds = r.reading_date.format("%Y-%m-%d").to_string();
        self.conn.execute(
            "INSERT INTO readings(register_id, reading_date, value, source, ocr_value, photo_id, note, confirmed, created_at, updated_at)
             VALUES(?1,?2,?3,?4,?5,NULL,?6,?7,?8,?9)
             ON CONFLICT(register_id, reading_date) DO UPDATE SET
                value=excluded.value, source=excluded.source, ocr_value=excluded.ocr_value,
                note=excluded.note, confirmed=excluded.confirmed, updated_at=excluded.updated_at",
            params![
                r.register_id,
                ds,
                r.value,
                r.source.as_str(),
                r.ocr_value,
                r.note,
                if r.confirmed { 1 } else { 0 },
                r.created_at,
                r.updated_at
            ],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM readings WHERE register_id=?1 AND reading_date=?2",
            params![r.register_id, ds],
            |row| row.get(0),
        )?)
    }

    /// Update an existing reading's date, value and note in place (keeps id, source, photo and
    /// creation time). A date collision with another reading of the same register is a DB error.
    pub fn update_reading_fields(
        &self,
        id: i64,
        date: NaiveDate,
        value: f64,
        note: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE readings SET reading_date=?1, value=?2, note=?3, updated_at=?4 WHERE id=?5",
            params![date.format("%Y-%m-%d").to_string(), value, note, now_iso(), id],
        )?;
        Ok(())
    }

    pub fn delete_reading(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM readings WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// Date of the latest reading for each register, keyed by register id.
    pub fn latest_dates_by_register(&self) -> Result<Vec<(i64, NaiveDate)>> {
        let mut stmt = self.conn.prepare("SELECT register_id, MAX(reading_date) FROM readings GROUP BY register_id")?;
        let rows = stmt.query_map([], |r| {
            let reg: i64 = r.get(0)?;
            let ds: String = r.get(1)?;
            Ok((reg, NaiveDate::parse_from_str(&ds, "%Y-%m-%d").unwrap_or_default()))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    // ---------------------------------------------------------------- photos

    fn row_to_photo(row: &Row<'_>) -> rusqlite::Result<Photo> {
        Ok(Photo {
            id: row.get("id")?,
            original_name: row.get("original_name")?,
            stored_path: row.get("stored_path")?,
            sha256: row.get("sha256")?,
            meter_id: row.get("meter_id")?,
            reading_id: row.get("reading_id")?,
            taken_at: row.get("taken_at")?,
            imported_at: row.get("imported_at")?,
            byte_size: row.get("byte_size")?,
            ocr_text: row.get("ocr_text")?,
            ocr_candidate: row.get("ocr_candidate")?,
            purge_after: row.get("purge_after")?,
        })
    }

    pub fn add_photo(
        &self,
        original_name: &str,
        stored_path: &str,
        sha256: &str,
        taken_at: Option<&str>,
        byte_size: i64,
        ocr_text: Option<&str>,
        ocr_candidate: Option<f64>,
        purge_after: &str,
    ) -> Result<i64> {
        if let Some(id) = self.photo_by_sha(sha256)? {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT INTO photos(original_name, stored_path, sha256, taken_at, imported_at, byte_size, ocr_text, ocr_candidate, purge_after)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                original_name,
                stored_path,
                sha256,
                taken_at,
                now_iso(),
                byte_size,
                ocr_text,
                ocr_candidate,
                purge_after
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn photo_by_sha(&self, sha256: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT id FROM photos WHERE sha256 = ?1", params![sha256], |r| r.get(0))
            .optional()?)
    }

    pub fn get_photo(&self, id: i64) -> Result<Option<Photo>> {
        Ok(self
            .conn
            .query_row("SELECT * FROM photos WHERE id = ?1", params![id], Self::row_to_photo)
            .optional()?)
    }

    pub fn list_photos(&self) -> Result<Vec<Photo>> {
        let mut stmt = self.conn.prepare("SELECT * FROM photos ORDER BY imported_at DESC, id DESC")?;
        let rows = stmt.query_map([], Self::row_to_photo)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn photos_purge_due(&self, now: &str) -> Result<Vec<Photo>> {
        let mut stmt = self.conn.prepare("SELECT * FROM photos WHERE purge_after <= ?1")?;
        let rows = stmt.query_map(params![now], Self::row_to_photo)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn link_photo_meter(&self, photo_id: i64, meter_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE photos SET meter_id=?2 WHERE id=?1",
            params![photo_id, meter_id],
        )?;
        Ok(())
    }

    /// Link a photo to a meter and a reading, and make the reading point back to the photo.
    pub fn attach_photo_to_reading(&self, photo_id: i64, meter_id: i64, reading_id: i64) -> Result<()> {
        self.link_photo_to_reading(photo_id, meter_id, reading_id)?;
        self.conn.execute(
            "UPDATE readings SET photo_id = COALESCE(photo_id, ?1) WHERE id = ?2",
            params![photo_id, reading_id],
        )?;
        Ok(())
    }

    pub fn link_photo_to_reading(&self, photo_id: i64, meter_id: i64, reading_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE photos SET meter_id=?2, reading_id=?3 WHERE id=?1",
            params![photo_id, meter_id, reading_id],
        )?;
        Ok(())
    }

    /// Delete a photo row; the caller removes the file. The reading keeps `photo_id = NULL`.
    pub fn delete_photo_row(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM photos WHERE id = ?1", params![id])?;
        Ok(())
    }

    // --------------------------------------------------------------- tariffs

    pub fn get_tariff(&self, meter_id: i64) -> Result<Option<Tariff>> {
        let row = self
            .conn
            .query_row(
                "SELECT * FROM tariffs WHERE meter_id = ?1 AND active = 1 ORDER BY id DESC LIMIT 1",
                params![meter_id],
                |row| {
                    let kind: String = row.get("kind")?;
                    let anchor: String = row.get("cycle_anchor")?;
                    Ok(Tariff {
                        id: row.get("id")?,
                        meter_id: row.get("meter_id")?,
                        name: row.get("name")?,
                        kind: TariffKind::parse(&kind).unwrap_or(TariffKind::Flat),
                        currency: row.get("currency")?,
                        tax_pct: row.get("tax_pct")?,
                        fixed_charge: row.get("fixed_charge")?,
                        flat_price: row.get("flat_price")?,
                        feed_in_price: row.get("feed_in_price")?,
                        cycle_anchor: NaiveDate::parse_from_str(&anchor, "%Y-%m-%d").unwrap_or_default(),
                        cycle_days: row.get("cycle_days")?,
                        active: row.get::<_, i64>("active")? != 0,
                        updated_at: row.get("updated_at")?,
                        blocks: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut tariff) = row else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT up_to, price FROM tariff_blocks WHERE tariff_id = ?1 ORDER BY sort_order, id",
        )?;
        let blocks = stmt
            .query_map(params![tariff.id], |r| {
                Ok(TariffBlock {
                    up_to: r.get(0)?,
                    price: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        tariff.blocks = blocks;
        Ok(Some(tariff))
    }

    /// Insert or update a tariff and replace its blocks. Returns the tariff id.
    pub fn save_tariff(&self, t: &Tariff) -> Result<i64> {
        if t.cycle_days <= 0 {
            return Err(CoreError::Invalid("cycle_days must be positive".into()));
        }
        let now = now_iso();
        let id = if t.id == 0 {
            self.conn.execute(
                "INSERT INTO tariffs(meter_id, name, kind, currency, tax_pct, fixed_charge, flat_price, feed_in_price, cycle_anchor, cycle_days, active, updated_at)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                params![
                    t.meter_id,
                    t.name,
                    t.kind.as_str(),
                    t.currency,
                    t.tax_pct,
                    t.fixed_charge,
                    t.flat_price,
                    t.feed_in_price,
                    t.cycle_anchor.format("%Y-%m-%d").to_string(),
                    t.cycle_days,
                    if t.active { 1 } else { 0 },
                    now
                ],
            )?;
            self.conn.last_insert_rowid()
        } else {
            self.conn.execute(
                "UPDATE tariffs SET meter_id=?1, name=?2, kind=?3, currency=?4, tax_pct=?5, fixed_charge=?6,
                    flat_price=?7, feed_in_price=?8, cycle_anchor=?9, cycle_days=?10, active=?11, updated_at=?12
                 WHERE id=?13",
                params![
                    t.meter_id,
                    t.name,
                    t.kind.as_str(),
                    t.currency,
                    t.tax_pct,
                    t.fixed_charge,
                    t.flat_price,
                    t.feed_in_price,
                    t.cycle_anchor.format("%Y-%m-%d").to_string(),
                    t.cycle_days,
                    if t.active { 1 } else { 0 },
                    now,
                    t.id
                ],
            )?;
            self.conn.execute("DELETE FROM tariff_blocks WHERE tariff_id=?1", params![t.id])?;
            t.id
        };
        for b in &t.blocks {
            self.conn.execute(
                "INSERT INTO tariff_blocks(tariff_id, up_to, price, sort_order) VALUES(?1,?2,?3,?4)",
                params![id, b.up_to, b.price, t.blocks.iter().position(|x| std::ptr::eq(x, b)).unwrap_or(0) as i64],
            )?;
        }
        Ok(id)
    }

    pub fn list_tariffs(&self) -> Result<Vec<Tariff>> {
        let mut stmt = self.conn.prepare("SELECT meter_id FROM tariffs WHERE active = 1")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut out = Vec::new();
        for id in ids {
            if let Some(t) = self.get_tariff(id)? {
                out.push(t);
            }
        }
        Ok(out)
    }

    // -------------------------------------------------------- billing periods

    pub fn list_billing_periods(&self, meter_id: i64) -> Result<Vec<BillingPeriod>> {
        let mut stmt = self.conn.prepare(
            "SELECT * FROM billing_periods WHERE meter_id = ?1 ORDER BY start_date",
        )?;
        let rows = stmt.query_map(params![meter_id], |row| {
            let s: String = row.get("start_date")?;
            let e: String = row.get("end_date")?;
            Ok(BillingPeriod {
                id: row.get("id")?,
                meter_id: row.get("meter_id")?,
                start_date: NaiveDate::parse_from_str(&s, "%Y-%m-%d").unwrap_or_default(),
                end_date: NaiveDate::parse_from_str(&e, "%Y-%m-%d").unwrap_or_default(),
                note: row.get("note")?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_billing_period(
        &self,
        meter_id: i64,
        start: NaiveDate,
        end: NaiveDate,
        note: Option<&str>,
    ) -> Result<i64> {
        if end <= start {
            return Err(CoreError::Invalid("billing period end must be after start".into()));
        }
        self.conn.execute(
            "INSERT INTO billing_periods(meter_id, start_date, end_date, note) VALUES(?1,?2,?3,?4)
             ON CONFLICT(meter_id, start_date) DO UPDATE SET end_date=excluded.end_date, note=excluded.note",
            params![meter_id, start.format("%Y-%m-%d").to_string(), end.format("%Y-%m-%d").to_string(), note],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM billing_periods WHERE meter_id=?1 AND start_date=?2",
            params![meter_id, start.format("%Y-%m-%d").to_string()],
            |r| r.get(0),
        )?)
    }

    pub fn delete_billing_period(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM billing_periods WHERE id = ?1", params![id])?;
        Ok(())
    }

    // --------------------------------------------------------------- targets

    pub fn list_targets(&self) -> Result<Vec<Target>> {
        let mut stmt = self.conn.prepare("SELECT * FROM targets ORDER BY register_id, id")?;
        let rows = stmt.query_map([], |row| {
            let metric: String = row.get("metric")?;
            let period: String = row.get("period")?;
            Ok(Target {
                id: row.get("id")?,
                register_id: row.get("register_id")?,
                metric: TargetMetric::parse(&metric).unwrap_or(TargetMetric::Usage),
                period: TargetPeriod::parse(&period).unwrap_or(TargetPeriod::Monthly),
                amount: row.get("amount")?,
                enabled: row.get::<_, i64>("enabled")? != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn list_targets_for_register(&self, register_id: i64) -> Result<Vec<Target>> {
        Ok(self
            .list_targets()?
            .into_iter()
            .filter(|t| t.register_id == register_id)
            .collect())
    }

    pub fn upsert_target(
        &self,
        register_id: i64,
        metric: TargetMetric,
        period: TargetPeriod,
        amount: f64,
    ) -> Result<i64> {
        if amount <= 0.0 {
            return Err(CoreError::Invalid("target amount must be positive".into()));
        }
        self.conn.execute(
            "INSERT INTO targets(register_id, metric, period, amount, enabled) VALUES(?1,?2,?3,?4,1)
             ON CONFLICT(register_id, metric, period) DO UPDATE SET amount=excluded.amount, enabled=1",
            params![register_id, metric.as_str(), period.as_str(), amount],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM targets WHERE register_id=?1 AND metric=?2 AND period=?3",
            params![register_id, metric.as_str(), period.as_str()],
            |r| r.get(0),
        )?)
    }

    pub fn delete_target(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM targets WHERE id = ?1", params![id])?;
        Ok(())
    }
}
