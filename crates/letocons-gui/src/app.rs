//! Application state, database operations and GUI actions.

use crate::ai::{self, GeminiAnalysis};
use crate::config::{save_config, Config, Paths};
use crate::lang::Lang;
use crate::photo::{
    date_from_filename, expand_image_paths, expected_digits, run_assign_job, run_verify_job, OcrMsg, PhotoViewer,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStage {
    Assign,
    Verify,
}
use crate::theme::{load_palette, Palette};
use anyhow::{anyhow, Result};
use chrono::{Duration, Local, NaiveDate, Utc};
use eframe::egui::Context;
use letocons_core::analysis::{daily_series, DailyPoint, Granularity};
use letocons_core::db::Db;
use letocons_core::exchange::{
    export_bundle, export_csv, import_bundle, import_file, parse_user_value, ImportReport,
};
use letocons_core::model::*;
use letocons_core::seed;
use letocons_core::serial::{match_serial_text, suggest_serial_from_text, SerialMatchKind, SerialMatchResult};
use letocons_ocr as ocr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration as StdDuration, Instant};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Resumen,
    Graficas,
    Historial,
    Medidores,
    Costos,
    Metas,
    Fotos,
    Ajustes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Ok,
    Info,
    Warn,
    Err,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub msg: String,
    pub kind: ToastKind,
    pub at: Instant,
}

#[derive(Debug, Clone)]
pub struct ReadingForm {
    pub id: Option<i64>,
    pub register_id: i64,
    pub date: String,
    pub value: String,
    pub note: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MeterForm {
    pub id: Option<i64>,
    pub name: String,
    pub kind: MeterKind,
    pub serial: String,
    pub location: String,
    pub meter_type: String,
    pub decimals: i64,
    pub notes: String,
    /// When editing a meter from the Medidores tab; `None` = new meter.
    pub from_photo_index: Option<usize>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RegisterForm {
    pub id: Option<i64>,
    pub meter_id: i64,
    pub name: String,
    pub role: RegisterRole,
    pub enabled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TariffForm {
    pub meter_id: i64,
    pub name: String,
    pub kind: TariffKind,
    pub currency: String,
    pub tax_pct: String,
    pub fixed_charge: String,
    pub flat_price: String,
    pub feed_in_price: String,
    pub anchor: String,
    pub cycle_days: String,
    pub blocks: Vec<(String, String)>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct TargetForm {
    pub register_id: i64,
    pub metric: TargetMetric,
    pub period: TargetPeriod,
    pub amount: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PendingConfirm {
    DeleteMeter(i64),
    DeleteRegister(i64),
    DeleteReading(i64),
    DeleteTarget(i64),
    DeleteGroup(MeterKind, String),
    ImportBundle(String),
    PurgePhotos,
}

#[derive(Debug, Clone)]
pub struct ConfirmState {
    pub title: String,
    pub message: String,
    pub action: PendingConfirm,
}

pub struct PhotoWork {
    pub path: String,
    pub viewer: PhotoViewer,
    pub rotation: u32,
    pub loading: bool,
    pub load_stage: String,
    pub error: Option<String>,
    // Step 1 (assign)
    pub serial_text: String,
    pub serial_field: String,
    pub serial_result: SerialMatchResult,
    pub numbers: Vec<ocr::ScanNumber>,
    pub selected_number: Option<usize>,
    pub selected_meter_id: Option<i64>,
    // Step 2 (verify)
    pub ocr: ocr::OcrResult,
    pub registers: Vec<Register>,
    pub bidir_code: Option<String>,
    pub register_id: Option<i64>,
    pub date: String,
    pub value: String,
    pub note: String,
    pub value_touched: bool,
    pub top_candidates: Vec<(ocr::OcrCandidate, bool)>,
    // AI (Gemini) suggestion
    pub ai_loading: bool,
    pub ai_result: Option<GeminiAnalysis>,
    pub ai_error: Option<String>,
}

pub struct BatchState {
    pub paths: Vec<String>,
    pub stage: BatchStage,
    pub index: usize,
    pub assigned: Vec<Option<i64>>,
    pub rotations: Vec<u32>,
    pub work: Option<PhotoWork>,
    pub saved: usize,
    pub exact_hits: HashMap<i64, Vec<usize>>,
    pub ai_cache: HashMap<usize, GeminiAnalysis>,
    pub tx: Sender<OcrMsg>,
    pub rx: Receiver<OcrMsg>,
}

pub struct GuiApp {
    pub db: Db,
    pub paths: Paths,
    pub config: Config,
    pub lang: Lang,
    pub palette: Palette,
    pub active_tab: Tab,
    pub today: NaiveDate,
    // Cached data
    pub meters: Vec<Meter>,
    pub groups_electricity: Vec<String>,
    pub groups_water: Vec<String>,
    pub selected_meter_id: Option<i64>,
    pub registers: Vec<Register>,
    pub selected_register_id: Option<i64>,
    pub readings: Vec<Reading>,
    pub photos: Vec<Photo>,
    // UI state
    pub toast: Option<Toast>,
    pub pending_confirm: Option<ConfirmState>,
    pub reading_form: Option<ReadingForm>,
    pub meter_form: Option<MeterForm>,
    pub register_form: Option<RegisterForm>,
    pub tariff_form: Option<TariffForm>,
    pub target_form: Option<TargetForm>,
    pub import_preview: Option<(String, ImportReport)>,
    pub gran: Granularity,
    pub chart_bars: bool,
    pub history_row: Option<i64>,
    // photo workflow
    pub batch: Option<BatchState>,
    // settings and inline forms
    pub last_ctx: Option<Context>,
    pub settings_import_msg: Option<String>,
    pub settings_backup_keep: String,
    pub new_group_elec: String,
    pub new_group_water: String,
    pub period_start: String,
    pub period_end: String,
    pub period_note: String,
    pub gemini_key_input: String,
    pub gemini_model_input: String,
    pub gemini_show_key: bool,
}

impl GuiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Paths, config: Config, initial_photos: Vec<PathBuf>) -> Result<Self> {
        std::fs::create_dir_all(&paths.data_dir)?;
        std::fs::create_dir_all(&paths.photos_dir)?;
        let db = Db::open(&paths.db_path)?;
        let palette = load_palette();
        crate::theme::apply(&cc.egui_ctx, &palette);
        let lang = Lang::from_code(&config.language);
        let today = Local::now().date_naive();
        let backup_keep_text = config.backup_keep.to_string();
        let gemini_key_input = config.gemini_api_key.clone().unwrap_or_default();
        let gemini_model_input = config
            .gemini_model
            .clone()
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| ai::DEFAULT_MODEL.to_string());
        let mut app = Self {
            db,
            paths,
            config,
            lang,
            palette,
            active_tab: Tab::Resumen,
            today,
            meters: Vec::new(),
            groups_electricity: Vec::new(),
            groups_water: Vec::new(),
            selected_meter_id: None,
            registers: Vec::new(),
            selected_register_id: None,
            readings: Vec::new(),
            photos: Vec::new(),
            toast: None,
            pending_confirm: None,
            reading_form: None,
            meter_form: None,
            register_form: None,
            tariff_form: None,
            target_form: None,
            import_preview: None,
            gran: Granularity::Day,
            chart_bars: false,
            history_row: None,
            batch: None,
            last_ctx: None,
            settings_import_msg: None,
            settings_backup_keep: backup_keep_text,
            new_group_elec: String::new(),
            new_group_water: String::new(),
            period_start: String::new(),
            period_end: String::new(),
            period_note: String::new(),
            gemini_key_input,
            gemini_model_input,
            gemini_show_key: false,
        };
        let seeded_now = if app.db.list_meters(true)?.is_empty() && !seed::is_seeded(&app.db) {
            seed::seed_meters(&app.db)? > 0
        } else {
            false
        };
        app.reload()?;
        // Housekeeping: purge expired audit photos, create the daily backup once a day.
        let _ = app.purge_expired_photos();
        if app.config.daily_backup {
            let today_key = app.today.format("%Y-%m-%d").to_string();
            if app.db.get_meta("last_daily_backup")?.as_deref() != Some(today_key.as_str()) {
                if app.backup_db().is_ok() && app.mirror_photos_to_backup().is_ok() {
                    let _ = app.db.set_meta("last_daily_backup", &today_key);
                }
            }
        }
        if seeded_now {
            app.toast_ok("Datos iniciales cargados");
        }
        if !initial_photos.is_empty() {
            app.active_tab = Tab::Fotos;
            let ctx = cc.egui_ctx.clone();
            app.start_photo_batch(&ctx, initial_photos);
        }
        Ok(app)
    }

    pub fn toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast { msg: msg.into(), kind, at: Instant::now() });
    }
    pub fn toast_ok(&mut self, msg: impl Into<String>) {
        self.toast(msg, ToastKind::Ok);
    }
    pub fn toast_err(&mut self, msg: impl Into<String>) {
        self.toast(msg, ToastKind::Err);
    }
    pub fn toast_warn(&mut self, msg: impl Into<String>) {
        self.toast(msg, ToastKind::Warn);
    }
    pub fn active_toast(&self) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| t.at.elapsed() < StdDuration::from_secs(7))
    }

    // ------------------------------------------------------------ loading

    pub fn reload(&mut self) -> Result<()> {
        self.meters = self.db.list_meters(false)?;
        let (e, w) = self.db.all_groups()?;
        self.groups_electricity = e;
        self.groups_water = w;
        self.photos = self.db.list_photos().unwrap_or_default();
        if let Some(id) = self.selected_meter_id {
            if !self.meters.iter().any(|m| m.id == id) {
                self.selected_meter_id = None;
            }
        }
        if self.selected_meter_id.is_none() {
            if let Some(m) = self.meters.first() {
                self.selected_meter_id = Some(m.id);
            }
        }
        if let Some(id) = self.selected_meter_id {
            self.load_meter_data(id)?;
        } else {
            self.registers.clear();
            self.selected_register_id = None;
            self.readings.clear();
        }
        Ok(())
    }

    fn load_meter_data(&mut self, meter_id: i64) -> Result<()> {
        self.registers = self.db.list_registers(meter_id)?;
        if let Some(rid) = self.selected_register_id {
            if !self.registers.iter().any(|r| r.id == rid) {
                self.selected_register_id = None;
            }
        }
        if self.selected_register_id.is_none() {
            self.selected_register_id = self
                .registers
                .iter()
                .find(|r| r.enabled && r.role == RegisterRole::Consumption)
                .or_else(|| self.registers.iter().find(|r| r.enabled))
                .or_else(|| self.registers.first())
                .map(|r| r.id);
        }
        self.load_readings()?;
        Ok(())
    }

    pub fn load_readings(&mut self) -> Result<()> {
        self.readings = match self.selected_register_id {
            Some(rid) => self.db.list_readings(rid)?,
            None => Vec::new(),
        };
        Ok(())
    }

    pub fn select_meter(&mut self, id: i64) {
        if self.selected_meter_id == Some(id) {
            return;
        }
        self.selected_meter_id = Some(id);
        self.selected_register_id = None;
        self.history_row = None;
        if let Err(e) = self.load_meter_data(id) {
            self.toast_err(format!("No se pudo cargar el medidor: {e}"));
        }
    }

    pub fn select_register(&mut self, id: i64) {
        if self.selected_register_id == Some(id) {
            return;
        }
        self.selected_register_id = Some(id);
        self.history_row = None;
        if let Err(e) = self.load_readings() {
            self.toast_err(format!("No se pudo cargar el registro: {e}"));
        }
    }

    pub fn selected_meter(&self) -> Option<&Meter> {
        self.selected_meter_id.and_then(|id| self.meters.iter().find(|m| m.id == id))
    }
    pub fn selected_meter_cloned(&self) -> Option<Meter> {
        self.selected_meter().cloned()
    }
    pub fn selected_register(&self) -> Option<&Register> {
        self.selected_register_id.and_then(|id| self.registers.iter().find(|r| r.id == id))
    }
    pub fn selected_register_cloned(&self) -> Option<Register> {
        self.selected_register().cloned()
    }
    pub fn groups_for(&self, kind: MeterKind) -> &[String] {
        match kind {
            MeterKind::Electricity => &self.groups_electricity,
            MeterKind::Water => &self.groups_water,
        }
    }

    pub fn full_points(&self, register_id: i64) -> Vec<DailyPoint> {
        let readings = self.db.list_readings(register_id).unwrap_or_default();
        let Some(first) = readings.first().map(|r| r.reading_date) else {
            return Vec::new();
        };
        daily_series(&readings, first, self.today)
    }

    // ------------------------------------------------------------ backups

    pub fn backup_dir(&self) -> PathBuf {
        self.config.backup_dir(&self.paths.data_dir)
    }

    pub fn backup_db(&self) -> Result<Option<PathBuf>> {
        let dir = self.backup_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("letocons-{}.sqlite3", letocons_core::exchange::backup_stamp()));
        self.db.backup_to(&path)?;
        if self.config.backup_keep > 0 {
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("letocons-") && n.ends_with(".sqlite3"))
                        .unwrap_or(false)
                })
                .collect();
            files.sort();
            if files.len() > self.config.backup_keep {
                for old in &files[..files.len() - self.config.backup_keep] {
                    let _ = std::fs::remove_file(old);
                }
            }
        }
        Ok(Some(path))
    }

    pub fn mirror_photos_to_backup(&self) -> Result<()> {
        let src = &self.paths.photos_dir;
        let dst = self.backup_dir().join("photos");
        if !src.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let target = dst.join(entry.file_name());
            if !target.exists() {
                let _ = std::fs::copy(&path, &target);
            }
        }
        Ok(())
    }

    pub fn backup_after_change(&mut self) {
        if let Err(e) = self.backup_db() {
            self.toast_err(format!("No se pudo respaldar: {e}"));
        }
    }

    fn purge_expired_photos(&mut self) -> usize {
        let due = self.db.photos_purge_due(&Utc::now().to_rfc3339()).unwrap_or_default();
        let backup_photos = self.backup_dir().join("photos");
        let mut n = 0;
        for p in due {
            let _ = std::fs::remove_file(self.paths.photos_dir.join(&p.stored_path));
            let _ = std::fs::remove_file(backup_photos.join(&p.stored_path));
            if self.db.delete_photo_row(p.id).is_ok() {
                n += 1;
            }
        }
        n
    }

    // ------------------------------------------------------------ reading CRUD

    pub fn open_new_reading(&mut self) {
        let Some(reg) = self.selected_register_cloned() else {
            self.toast_warn("Selecciona un medidor y registro");
            return;
        };
        let last = self.readings.last().map(|r| r.reading_date);
        let date = match last {
            Some(d) if d < self.today => self.today,
            Some(d) => d + Duration::days(1),
            None => self.today,
        };
        self.reading_form = Some(ReadingForm {
            id: None,
            register_id: reg.id,
            date: date.format("%Y-%m-%d").to_string(),
            value: String::new(),
            note: String::new(),
            error: None,
        });
    }

    pub fn open_edit_reading(&mut self, r: &Reading) {
        self.reading_form = Some(ReadingForm {
            id: Some(r.id),
            register_id: r.register_id,
            date: r.reading_date.format("%Y-%m-%d").to_string(),
            value: fmt_num(r.value, 3),
            note: r.note.clone().unwrap_or_default(),
            error: None,
        });
    }

    pub fn save_reading_form(&mut self) {
        let Some(mut form) = self.reading_form.take() else { return };
        let res: Result<()> = (|| {
            let date = parse_date(&form.date).ok_or_else(|| anyhow!("Fecha inválida (usa AAAA-MM-DD)"))?;
            if date > self.today + Duration::days(1) {
                return Err(anyhow!("La fecha está en el futuro"));
            }
            let value = parse_user_value(&form.value).ok_or_else(|| anyhow!("Valor inválido"))?;
            if value < 0.0 {
                return Err(anyhow!("El valor no puede ser negativo"));
            }
            let note = if form.note.trim().is_empty() { None } else { Some(form.note.trim().to_string()) };
            if let Some(id) = form.id {
                // Ensure no other reading on the same register/date.
                if let Some(other) = self.db.get_reading(form.register_id, date)? {
                    if other.id != id {
                        return Err(anyhow!("Ya existe una lectura en esa fecha para este registro"));
                    }
                }
                self.db.update_reading_fields(id, date, value, note.as_deref())?;
            } else {
                if self.db.get_reading(form.register_id, date)?.is_some() {
                    return Err(anyhow!("Ya existe una lectura en esa fecha para este registro; edítala en la tabla"));
                }
                self.db.upsert_reading(form.register_id, date, value, ReadingSource::Manual, None, None, note.as_deref())?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.backup_after_change();
                if let Err(e) = self.load_readings() {
                    self.toast_err(e.to_string());
                }
                self.toast_ok("Lectura guardada");
            }
            Err(e) => {
                form.error = Some(e.to_string());
                self.reading_form = Some(form);
            }
        }
    }

    pub fn delete_reading(&mut self, id: i64) {
        match self.db.delete_reading(id) {
            Ok(()) => {
                self.backup_after_change();
                let _ = self.load_readings();
                self.toast_ok("Lectura borrada");
            }
            Err(e) => self.toast_err(format!("No se pudo borrar la lectura: {e}")),
        }
    }

    // ------------------------------------------------------------ meter/register CRUD

    pub fn open_new_meter_form(&mut self) {
        self.meter_form = Some(MeterForm {
            id: None,
            name: String::new(),
            kind: MeterKind::Electricity,
            serial: String::new(),
            location: String::new(),
            meter_type: "digital".into(),
            decimals: 0,
            notes: String::new(),
            from_photo_index: None,
            error: None,
        });
    }

    pub fn open_edit_meter_form(&mut self, m: &Meter) {
        self.meter_form = Some(MeterForm {
            id: Some(m.id),
            name: m.name.clone(),
            kind: m.kind,
            serial: m.serial.clone().unwrap_or_default(),
            location: m.location.clone().unwrap_or_default(),
            meter_type: m.meter_type.clone(),
            decimals: m.reading_decimals,
            notes: m.notes.clone().unwrap_or_default(),
            from_photo_index: None,
            error: None,
        });
    }

    pub fn open_new_meter_from_photo(&mut self, photo_index: usize, serial: String, serial_text: &str) {
        let suggestions = suggest_serial_from_text(serial_text);
        let candidate = if !serial.trim().is_empty() {
            serial.trim().to_string()
        } else {
            suggestions.first().cloned().unwrap_or_default()
        };
        let water_guess = !candidate.is_empty()
            && candidate.chars().all(|c| c.is_ascii_digit())
            && candidate.len() >= 8;
        let kind = if water_guess { MeterKind::Water } else { MeterKind::Electricity };
        let mtype = if water_guess { "mechanical" } else { "digital" };
        self.meter_form = Some(MeterForm {
            id: None,
            name: candidate.clone(),
            kind,
            serial: candidate,
            location: String::new(),
            meter_type: mtype.into(),
            decimals: if water_guess { 3 } else { 0 },
            notes: "Creado desde lote de fotos".into(),
            from_photo_index: Some(photo_index),
            error: None,
        });
    }

    pub fn save_meter_form(&mut self) {
        let Some(mut form) = self.meter_form.take() else { return };
        let res: Result<i64> = (|| {
            let name = form.name.trim();
            if name.is_empty() {
                return Err(anyhow!("El nombre es obligatorio"));
            }
            let serial = form.serial.trim();
            if form.from_photo_index.is_some() && serial.is_empty() {
                return Err(anyhow!("Escribe la serie del medidor para reconocerlo en próximas fotos"));
            }
            let location = {
                let l = form.location.trim();
                if l.is_empty() {
                    None
                } else {
                    Some(l.to_string())
                }
            };
            let notes = if form.notes.trim().is_empty() { None } else { Some(form.notes.trim().to_string()) };
            let id = if let Some(id) = form.id {
                let Some(mut m) = self.db.get_meter(id)? else {
                    return Err(anyhow!("Medidor no encontrado"));
                };
                m.name = name.to_string();
                m.kind = form.kind;
                m.serial = if serial.is_empty() { None } else { Some(serial.to_string()) };
                m.location = location.clone();
                m.meter_type = form.meter_type.clone();
                m.reading_decimals = form.decimals;
                m.notes = notes.clone();
                self.db.update_meter(&m)?;
                id
            } else {
                let id = self.db.add_meter(
                    name,
                    form.kind,
                    if serial.is_empty() { None } else { Some(serial) },
                    location.as_deref(),
                    &form.meter_type,
                    form.decimals,
                    notes.as_deref(),
                )?;
                self.db.add_register(id, "Consumo", RegisterRole::Consumption)?;
                self.db.save_tariff(&seed::default_tariff(id, form.kind))?;
                id
            };
            if let Some(loc) = location.as_deref() {
                let _ = self.db.ensure_group(form.kind, loc);
            }
            Ok(id)
        })();
        match res {
            Ok(id) => {
                self.backup_after_change();
                self.selected_meter_id = None;
                if let Err(e) = self.reload() {
                    self.toast_err(e.to_string());
                }
                self.select_meter(id);
                let from_photo = form.from_photo_index;
                self.toast_ok("Medidor guardado");
                if let Some(pidx) = from_photo {
                    // Assign the newly created meter to the photo and advance the batch.
                    self.finish_assign_with_meter(pidx, id, false);
                }
            }
            Err(e) => {
                form.error = Some(e.to_string());
                self.meter_form = Some(form);
            }
        }
    }

    pub fn open_new_register_form(&mut self) {
        let Some(m) = self.selected_meter_cloned() else {
            self.toast_warn("Selecciona un medidor");
            return;
        };
        self.register_form = Some(RegisterForm {
            id: None,
            meter_id: m.id,
            name: String::new(),
            role: RegisterRole::Export,
            enabled: true,
            error: None,
        });
    }

    pub fn open_edit_register_form(&mut self, r: &Register) {
        self.register_form = Some(RegisterForm {
            id: Some(r.id),
            meter_id: r.meter_id,
            name: r.name.clone(),
            role: r.role,
            enabled: r.enabled,
            error: None,
        });
    }

    pub fn save_register_form(&mut self) {
        let Some(mut form) = self.register_form.take() else { return };
        let res: Result<()> = (|| {
            let name = form.name.trim();
            if name.is_empty() {
                return Err(anyhow!("El nombre es obligatorio"));
            }
            let existing = self.db.list_registers(form.meter_id)?;
            if existing.iter().any(|r| r.id != form.id.unwrap_or(-1) && r.name.eq_ignore_ascii_case(name)) {
                return Err(anyhow!("Ya existe un registro con ese nombre"));
            }
            if let Some(id) = form.id {
                let Some(mut r) = self.db.get_register(id)? else {
                    return Err(anyhow!("Registro no encontrado"));
                };
                r.name = name.to_string();
                r.role = form.role;
                r.enabled = form.enabled || existing.iter().filter(|x| x.id != id && x.enabled).count() == 0;
                self.db.update_register(&r)?;
            } else {
                self.db.add_register(form.meter_id, name, form.role)?;
            }
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.backup_after_change();
                if let Some(id) = self.selected_meter_id {
                    let _ = self.load_meter_data(id);
                }
                self.toast_ok("Registro guardado");
            }
            Err(e) => {
                form.error = Some(e.to_string());
                self.register_form = Some(form);
            }
        }
    }

    // ------------------------------------------------------------ tariff

    pub fn open_tariff_form(&mut self) {
        let Some(m) = self.selected_meter_cloned() else { return };
        let tariff = self.db.get_tariff(m.id).ok().flatten().unwrap_or_else(|| seed::default_tariff(m.id, m.kind));
        let blocks = if tariff.blocks.is_empty() {
            vec![(String::new(), String::new())]
        } else {
            tariff
                .blocks
                .iter()
                .map(|b| {
                    (
                        b.up_to.map(|v| fmt_num(v, 2)).unwrap_or_default(),
                        fmt_num(b.price, 4),
                    )
                })
                .collect()
        };
        self.tariff_form = Some(TariffForm {
            meter_id: m.id,
            name: tariff.name,
            kind: tariff.kind,
            currency: tariff.currency,
            tax_pct: fmt_num(tariff.tax_pct, 2),
            fixed_charge: fmt_num(tariff.fixed_charge, 2),
            flat_price: tariff.flat_price.map(|v| fmt_num(v, 4)).unwrap_or_default(),
            feed_in_price: tariff.feed_in_price.map(|v| fmt_num(v, 4)).unwrap_or_default(),
            anchor: tariff.cycle_anchor.format("%Y-%m-%d").to_string(),
            cycle_days: tariff.cycle_days.to_string(),
            blocks,
            error: None,
        });
    }

    pub fn save_tariff_form(&mut self) {
        let Some(mut form) = self.tariff_form.take() else { return };
        let opt_num = |s: &str| -> Result<Option<f64>> {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                parse_user_value(s).map(Some).ok_or_else(|| anyhow!("Número inválido: '{}'", s.trim()))
            }
        };
        let res: Result<()> = (|| {
            let existing = self.db.get_tariff(form.meter_id)?;
            let name = form.name.trim();
            if name.is_empty() {
                return Err(anyhow!("El nombre es obligatorio"));
            }
            let currency = if form.currency.trim().is_empty() { "MXN".to_string() } else { form.currency.trim().to_string() };
            let tax_pct = opt_num(&form.tax_pct)?.unwrap_or(0.0);
            let fixed_charge = opt_num(&form.fixed_charge)?.unwrap_or(0.0);
            if tax_pct < 0.0 || fixed_charge < 0.0 {
                return Err(anyhow!("IVA y cargo fijo no pueden ser negativos"));
            }
            let flat_price = opt_num(&form.flat_price)?;
            let feed_in_price = opt_num(&form.feed_in_price)?;
            let anchor = parse_date(&form.anchor).ok_or_else(|| anyhow!("Inicio de ciclo inválido (AAAA-MM-DD)"))?;
            let cycle_days: i64 = form.cycle_days.trim().parse().map_err(|_| anyhow!("Días del ciclo inválidos"))?;
            if cycle_days <= 0 {
                return Err(anyhow!("Los días del ciclo deben ser mayores que cero"));
            }
            let mut blocks = Vec::new();
            let mut last_up_to = 0.0f64;
            for (i, (up_s, pr_s)) in form.blocks.iter().enumerate() {
                if up_s.trim().is_empty() && pr_s.trim().is_empty() {
                    continue;
                }
                let price = opt_num(pr_s)?.ok_or_else(|| anyhow!("Bloque {}: falta el precio", i + 1))?;
                if price < 0.0 {
                    return Err(anyhow!("Bloque {}: precio negativo", i + 1));
                }
                let up_to = opt_num(up_s)?;
                if let Some(u) = up_to {
                    if u <= last_up_to {
                        return Err(anyhow!("Bloque {}: el límite acumulado debe ser mayor que el anterior", i + 1));
                    }
                    last_up_to = u;
                }
                blocks.push(TariffBlock { up_to, price });
            }
            if form.kind == TariffKind::Block {
                if blocks.is_empty() {
                    return Err(anyhow!("Una tarifa por bloques necesita al menos un bloque"));
                }
                if blocks.last().and_then(|b| b.up_to).is_some() {
                    return Err(anyhow!("El último bloque debe tener el límite vacío (ilimitado)"));
                }
            } else if flat_price.is_none() {
                return Err(anyhow!("Una tarifa plana necesita 'Precio plano'"));
            }
            let t = Tariff {
                id: existing.as_ref().map(|e| e.id).unwrap_or(0),
                meter_id: form.meter_id,
                name: name.to_string(),
                kind: form.kind,
                currency,
                tax_pct,
                fixed_charge,
                flat_price,
                feed_in_price,
                cycle_anchor: anchor,
                cycle_days,
                active: true,
                updated_at: String::new(),
                blocks: if form.kind == TariffKind::Block { blocks } else { Vec::new() },
            };
            self.db.save_tariff(&t)?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.backup_after_change();
                self.toast_ok("Tarifa guardada");
            }
            Err(e) => {
                form.error = Some(e.to_string());
                self.tariff_form = Some(form);
            }
        }
    }

    // ------------------------------------------------------------ targets

    pub fn open_new_target_form(&mut self) {
        let Some(reg) = self.selected_register_cloned() else {
            self.toast_warn("Selecciona un medidor y registro");
            return;
        };
        self.target_form = Some(TargetForm {
            register_id: reg.id,
            metric: TargetMetric::Usage,
            period: TargetPeriod::Monthly,
            amount: String::new(),
            error: None,
        });
    }

    pub fn save_target_form(&mut self) {
        let Some(mut form) = self.target_form.take() else { return };
        let res: Result<()> = (|| {
            let amount = parse_user_value(&form.amount).ok_or_else(|| anyhow!("Límite inválido"))?;
            if amount <= 0.0 {
                return Err(anyhow!("El límite debe ser mayor que cero"));
            }
            self.db.upsert_target(form.register_id, form.metric, form.period, amount)?;
            Ok(())
        })();
        match res {
            Ok(()) => {
                self.backup_after_change();
                self.toast_ok("Meta guardada");
            }
            Err(e) => {
                form.error = Some(e.to_string());
                self.target_form = Some(form);
            }
        }
    }

    // ------------------------------------------------------------ settings actions

    pub fn toggle_language(&mut self) {
        self.lang = self.lang.other();
        self.config.language = self.lang.code().to_string();
        if let Err(e) = save_config(&self.paths.config_path, &self.config) {
            self.toast_err(format!("No se pudo guardar la configuración: {e}"));
        }
        self.toast_ok(format!("Idioma: {}", self.lang.display()));
    }

    pub fn backup_now_action(&mut self) {
        match self.backup_db() {
            Ok(Some(p)) => {
                let _ = self.mirror_photos_to_backup();
                self.toast_ok(format!("Respaldo creado: {}", p.display()));
            }
            Ok(None) => self.toast_warn("Sin respaldo"),
            Err(e) => self.toast_err(format!("No se pudo respaldar: {e}")),
        }
    }

    pub fn export_csv_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("letocons.csv")
            .save_file()
        else {
            return;
        };
        match export_csv(&self.db, &path) {
            Ok(n) => self.toast_ok(format!("{n} lecturas exportadas a {}", path.display())),
            Err(e) => self.toast_err(format!("No se pudo exportar CSV: {e}")),
        }
    }

    pub fn export_bundle_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Paquete letocons", &["zip"])
            .set_file_name("letocons.zip")
            .save_file()
        else {
            return;
        };
        match export_bundle(&self.db, &self.paths.data_dir, &path, None) {
            Ok(rep) => self.toast_ok(format!(
                "Paquete exportado: {} medidores, {} lecturas -> {}",
                rep.meters,
                rep.readings,
                path.display()
            )),
            Err(e) => self.toast_err(format!("No se pudo exportar el paquete: {e}")),
        }
    }

    pub fn pick_import_file_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Datos", &["csv", "tsv", "xlsx", "xls", "ods", "zip", "json"])
            .pick_file()
        else {
            return;
        };
        self.request_import_path(&path);
    }

    pub fn request_import_path(&mut self, path: &Path) {
        let name = path.to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".zip") || lower.ends_with(".json") {
            self.pending_confirm = Some(ConfirmState {
                title: "Importar paquete".into(),
                message: format!("¿Importar el paquete {name}? Se combinará con los datos actuales (no borra lecturas)."),
                action: PendingConfirm::ImportBundle(name),
            });
        } else {
            match import_file(&self.db, path, None, true) {
                Ok(rep) => self.import_preview = Some((name, rep)),
                Err(e) => self.toast_err(format!("No se pudo leer el archivo: {e}")),
            }
        }
    }

    pub fn apply_import_csv(&mut self, name: &str) {
        match import_file(&self.db, Path::new(name), None, false) {
            Ok(rep) => {
                self.backup_after_change();
                let _ = self.reload();
                self.toast_ok(format!("Importado: {}", rep.summary()));
            }
            Err(e) => self.toast_err(format!("No se pudo importar: {e}")),
        }
    }

    pub fn apply_import_bundle(&mut self, name: &str) {
        match import_bundle(&self.db, &self.paths.data_dir, Path::new(name), false) {
            Ok(rep) => {
                self.backup_after_change();
                let _ = self.reload();
                let msg = rep.summary();
                self.toast_ok(format!("Paquete importado: {msg}"));
            }
            Err(e) => self.toast_err(format!("No se pudo importar el paquete: {e}")),
        }
    }

    pub fn confirm_pending(&mut self) {
        let Some(state) = self.pending_confirm.take() else { return };
        match state.action {
            PendingConfirm::DeleteMeter(id) => match self.db.delete_meter(id) {
                Ok(()) => {
                    self.backup_after_change();
                    if self.selected_meter_id == Some(id) {
                        self.selected_meter_id = None;
                        self.selected_register_id = None;
                    }
                    let _ = self.reload();
                    self.toast_ok("Medidor borrado");
                }
                Err(e) => self.toast_err(format!("No se pudo borrar el medidor: {e}")),
            },
            PendingConfirm::DeleteRegister(id) => match self.db.delete_register(id) {
                Ok(()) => {
                    self.backup_after_change();
                    if self.selected_register_id == Some(id) {
                        self.selected_register_id = None;
                    }
                    if let Some(mid) = self.selected_meter_id {
                        let _ = self.load_meter_data(mid);
                    }
                    self.toast_ok("Registro borrado");
                }
                Err(e) => self.toast_err(format!("No se pudo borrar el registro: {e}")),
            },
            PendingConfirm::DeleteReading(id) => self.delete_reading(id),
            PendingConfirm::DeleteGroup(kind, name) => self.delete_group_action(kind, &name),
            PendingConfirm::DeleteTarget(id) => match self.db.delete_target(id) {
                Ok(()) => {
                    self.backup_after_change();
                    self.toast_ok("Meta borrada");
                }
                Err(e) => self.toast_err(format!("No se pudo borrar la meta: {e}")),
            },
            PendingConfirm::ImportBundle(name) => self.apply_import_bundle(&name),
            PendingConfirm::PurgePhotos => {
                let n = self.purge_expired_photos();
                let _ = self.reload();
                self.toast_ok(format!("{n} foto(s) expirada(s) purgada(s)"));
            }
        }
    }

    // ------------------------------------------------------------ groups, periods, targets

    pub fn add_group_action(&mut self, kind: MeterKind, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        match self.db.add_group(kind, name) {
            Ok(_) => {
                self.backup_after_change();
                let _ = self.reload();
                self.toast_ok(format!("Grupo '{}' añadido", name));
            }
            Err(e) => self.toast_err(format!("No se pudo añadir el grupo: {e}")),
        }
    }

    pub fn delete_group_action(&mut self, kind: MeterKind, name: &str) {
        match self.db.delete_group(kind, name) {
            Ok(_) => {
                self.backup_after_change();
                let _ = self.reload();
                self.toast_ok(format!("Grupo '{}' borrado", name));
            }
            Err(e) => self.toast_err(format!("No se pudo borrar el grupo: {e}")),
        }
    }

    pub fn add_period_action(&mut self) {
        let Some(m) = self.selected_meter_cloned() else { return };
        let start = match parse_date(&self.period_start) {
            Some(d) => d,
            None => {
                self.toast_err("Fecha de inicio inválida (AAAA-MM-DD)");
                return;
            }
        };
        let end = match parse_date(&self.period_end) {
            Some(d) => d,
            None => {
                self.toast_err("Fecha de fin inválida (AAAA-MM-DD)");
                return;
            }
        };
        if end <= start {
            self.toast_err("El fin debe ser posterior al inicio");
            return;
        }
        let note = if self.period_note.trim().is_empty() { None } else { Some(self.period_note.trim()) };
        match self.db.add_billing_period(m.id, start, end, note) {
            Ok(_) => {
                self.backup_after_change();
                self.period_start.clear();
                self.period_end.clear();
                self.period_note.clear();
                self.toast_ok("Periodo facturado guardado");
            }
            Err(e) => self.toast_err(format!("No se pudo guardar el periodo: {e}")),
        }
    }

    pub fn delete_period_action(&mut self, id: i64) {
        match self.db.delete_billing_period(id) {
            Ok(()) => {
                self.backup_after_change();
                self.toast_ok("Periodo borrado");
            }
            Err(e) => self.toast_err(format!("No se pudo borrar el periodo: {e}")),
        }
    }

    pub fn open_edit_target_form(&mut self, t: &Target) {
        self.target_form = Some(TargetForm {
            register_id: t.register_id,
            metric: t.metric,
            period: t.period,
            amount: fmt_num(t.amount, 2),
            error: None,
        });
    }

    pub fn save_settings_config(&mut self) {
        match self.settings_backup_keep.trim().parse::<usize>() {
            Ok(k) => self.config.backup_keep = k,
            Err(_) => {
                self.toast_err("Cantidad de respaldos inválida");
                return;
            }
        }
        match save_config(&self.paths.config_path, &self.config) {
            Ok(()) => self.toast_ok("Ajustes guardados"),
            Err(e) => self.toast_err(format!("No se pudo guardar la configuración: {e}")),
        }
    }

    pub fn save_gemini_settings(&mut self) {
        let key = self.gemini_key_input.trim().to_string();
        let model = self.gemini_model_input.trim().trim_start_matches("models/").to_string();
        self.config.gemini_api_key = if key.is_empty() { None } else { Some(key) };
        self.config.gemini_model = if model.is_empty() { None } else { Some(model) };
        match save_config(&self.paths.config_path, &self.config) {
            Ok(()) => self.toast_ok("Ajustes de IA guardados"),
            Err(e) => self.toast_err(format!("No se pudo guardar la configuración: {e}")),
        }
    }

    /// Send the current batch photo to Gemini in a background thread.
    pub fn spawn_ai(&mut self, ctx: &Context) {
        let Some(batch) = self.batch.as_ref() else { return };
        let Some(work) = batch.work.as_ref() else { return };
        if work.ai_loading || work.loading {
            return;
        }
        let key = match ai::effective_key(&self.config) {
            Some(k) => k,
            None => {
                let msg = "Configura tu clave de Gemini en Ajustes → Análisis con IA (o GEMINI_API_KEY).".to_string();
                if let Some(w) = self.batch.as_mut().and_then(|b| b.work.as_mut()) {
                    w.ai_error = Some(msg.clone());
                }
                self.toast_warn(msg);
                return;
            }
        };
        let model = ai::effective_model(&self.config);
        let index = batch.index;
        let assign = batch.stage == BatchStage::Assign;
        let path = work.path.clone();
        let rotation = work.rotation;
        let tx = batch.tx.clone();
        if let Some(w) = self.batch.as_mut().and_then(|b| b.work.as_mut()) {
            w.ai_loading = true;
            w.ai_error = None;
        }
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let result = ai::analyze_photo(Path::new(&path), rotation, &key, &model);
            let _ = tx.send(OcrMsg::Ai(crate::photo::AiDone { index, assign, path, rotation, result }));
            ctx2.request_repaint();
        });
    }

    // ------------------------------------------------------------ photo batch

    pub fn start_photo_batch(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        let paths = expand_image_paths(&paths);
        if paths.is_empty() {
            self.toast_warn("No se encontraron fotos válidas");
            return;
        }
        let n = paths.len();
        let (tx, rx) = mpsc::channel();
        self.batch = Some(BatchState {
            paths: paths.into_iter().map(|p| p.to_string_lossy().to_string()).collect(),
            stage: BatchStage::Assign,
            index: 0,
            assigned: vec![None; n],
            rotations: vec![0; n],
            work: None,
            saved: 0,
            exact_hits: HashMap::new(),
            ai_cache: HashMap::new(),
            tx,
            rx,
        });
        self.begin_assign(ctx);
    }

    pub fn cancel_batch(&mut self) {
        if let Some(b) = self.batch.take() {
            if b.stage == BatchStage::Verify {
                self.toast_warn(format!(
                    "Lote detenido: {} de {} lectura(s) guardadas; el resto se canceló",
                    b.saved,
                    b.paths.len()
                ));
            } else {
                self.toast("Lote cancelado; no se guardó ninguna foto", ToastKind::Info);
            }
        }
    }

    fn begin_assign(&mut self, ctx: &Context) {
        let (index, path, rotation, tx) = {
            let Some(batch) = self.batch.as_mut() else { return };
            if batch.index >= batch.paths.len() {
                batch.stage = BatchStage::Verify;
                batch.index = 0;
                self.begin_verify(ctx);
                return;
            }
            let index = batch.index;
            let path = batch.paths[index].clone();
            let rotation = batch.rotations[index];
            let tx = batch.tx.clone();
            (index, path, rotation, tx)
        };
        let mut viewer = PhotoViewer::default();
        viewer.set_path(&path);
        viewer.ensure(ctx, &path, rotation);
        let meters = self.meters.clone();
        let work = PhotoWork {
            path: path.clone(),
            viewer,
            rotation,
            loading: true,
            load_stage: format!("Analizando serie y números (OCR)… foto {}/{}", index + 1, self.batch.as_ref().map(|b| b.paths.len()).unwrap_or(1)),
            error: None,
            serial_text: String::new(),
            serial_field: String::new(),
            serial_result: SerialMatchResult::default(),
            numbers: Vec::new(),
            selected_number: None,
            selected_meter_id: self.selected_meter_id.or_else(|| self.meters.first().map(|m| m.id)),
            ocr: ocr::OcrResult::default(),
            registers: Vec::new(),
            bidir_code: None,
            register_id: None,
            date: String::new(),
            value: String::new(),
            note: String::new(),
            value_touched: false,
            top_candidates: Vec::new(),
            ai_loading: false,
            ai_result: None,
            ai_error: None,
        };
        if let Some(batch) = self.batch.as_mut() {
            batch.work = Some(work);
        }
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = run_assign_job(path, index, meters, None);
            let _ = tx.send(OcrMsg::Assign(res));
            ctx2.request_repaint();
        });
    }

    fn spawn_assign_at(&mut self, ctx: &Context, index: usize, path: String, rotation: u32) {
        let Some(batch) = self.batch.as_ref() else { return };
        let tx = batch.tx.clone();
        let meters = self.meters.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = run_assign_job(path, index, meters, Some(rotation));
            let _ = tx.send(OcrMsg::Assign(res));
            ctx2.request_repaint();
        });
    }

    fn begin_verify(&mut self, ctx: &Context) {
        let prep = {
            let Some(batch) = self.batch.as_mut() else { return };
            if batch.index >= batch.paths.len() {
                let saved = batch.saved;
                let total = batch.paths.len();
                self.batch = None;
                self.backup_after_change();
                self.toast_ok(format!("Lote completado: {saved}/{total} lectura(s) guardadas y verificadas"));
                return;
            }
            let index = batch.index;
            let path = batch.paths[index].clone();
            let rotation = batch.rotations[index];
            let meter_id = batch.assigned[index].or(self.selected_meter_id).or_else(|| self.meters.first().map(|m| m.id));
            let Some(meter_id) = meter_id else {
                self.batch = None;
                self.toast_err("No hay medidores");
                return;
            };
            let bidir = self
                .meters
                .iter()
                .find(|m| m.id == meter_id)
                .map(|m| m.meter_type == "bidirectional")
                .unwrap_or(false);
            let tx = batch.tx.clone();
            (index, path, rotation, meter_id, bidir, tx)
        };
        let (index, path, rotation, meter_id, bidir, tx) = prep;
        let mut viewer = PhotoViewer::default();
        viewer.set_path(&path);
        viewer.ensure(ctx, &path, rotation);
        let registers = self.db.list_registers(meter_id).unwrap_or_default();
        let work = PhotoWork {
            path: path.clone(),
            viewer,
            rotation,
            loading: true,
            load_stage: format!("Leyendo lectura y código de registro (OCR)… foto {}/{}", index + 1, self.batch.as_ref().map(|b| b.paths.len()).unwrap_or(1)),
            error: None,
            serial_text: String::new(),
            serial_field: String::new(),
            serial_result: SerialMatchResult::default(),
            numbers: Vec::new(),
            selected_number: None,
            selected_meter_id: Some(meter_id),
            ocr: ocr::OcrResult::default(),
            registers,
            bidir_code: None,
            register_id: None,
            date: String::new(),
            value: String::new(),
            note: String::new(),
            value_touched: false,
            top_candidates: Vec::new(),
            ai_loading: false,
            ai_result: None,
            ai_error: None,
        };
        if let Some(batch) = self.batch.as_mut() {
            batch.work = Some(work);
        }
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = run_verify_job(path, index, rotation, bidir, false);
            let _ = tx.send(OcrMsg::Verify(res));
            ctx2.request_repaint();
        });
    }

    fn spawn_verify_at(&mut self, ctx: &Context, index: usize, path: String, rotation: u32, bidir: bool) {
        let Some(batch) = self.batch.as_ref() else { return };
        let tx = batch.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let res = run_verify_job(path, index, rotation, bidir, true);
            let _ = tx.send(OcrMsg::Verify(res));
            ctx2.request_repaint();
        });
    }

    /// Rotate the current photo by ±90° and rescan it at the chosen orientation.
    pub fn rotate_current_photo(&mut self, ctx: &Context, delta: i32) {
        enum Stage {
            Assign,
            Verify,
        }
        let info = {
            let Some(batch) = self.batch.as_mut() else { return };
            let Some(work) = batch.work.as_ref() else { return };
            if work.loading {
                return;
            }
            let stage = if batch.stage == BatchStage::Assign { Stage::Assign } else { Stage::Verify };
            let new_rot = ((work.rotation as i32 + delta).rem_euclid(360)) as u32;
            (stage, batch.index, work.path.clone(), new_rot, work.selected_meter_id)
        };
        let (stage, index, path, new_rot, selected_meter) = info;
        if let Some(work) = self.batch.as_mut().and_then(|b| b.work.as_mut()) {
            work.rotation = new_rot;
            work.loading = true;
            work.error = None;
            work.load_stage = if matches!(stage, Stage::Assign) {
                "Reanalizando foto girada (serie y números)…".into()
            } else {
                "Reanalizando foto girada (lectura)…".into()
            };
            work.viewer.ensure(ctx, &path, new_rot);
            work.viewer.reset_view();
            if let Some(batch) = self.batch.as_mut() {
                batch.rotations[index] = new_rot;
            }
        }
        match stage {
            Stage::Assign => self.spawn_assign_at(ctx, index, path, new_rot),
            Stage::Verify => {
                let bidir = selected_meter
                    .and_then(|id| self.meters.iter().find(|m| m.id == id))
                    .map(|m| m.meter_type == "bidirectional")
                    .unwrap_or(false);
                self.spawn_verify_at(ctx, index, path, new_rot, bidir);
            }
        }
    }

    /// Poll background OCR results. Called from every frame.
    pub fn poll_batch(&mut self, ctx: &Context) {
        let mut messages = Vec::new();
        if let Some(batch) = self.batch.as_ref() {
            while let Ok(msg) = batch.rx.try_recv() {
                messages.push(msg);
            }
        }
        for msg in messages {
            match msg {
                OcrMsg::Assign(done) => self.handle_assign_done(ctx, done),
                OcrMsg::Verify(done) => self.handle_verify_done(ctx, done),
                OcrMsg::Ai(done) => self.handle_ai_done(done),
            }
        }
    }

    fn handle_assign_done(&mut self, ctx: &Context, done: crate::photo::AssignDone) {
        let mut auto_assign: Option<i64> = None;
        {
            let Some(batch) = self.batch.as_mut() else { return };
            if batch.stage != BatchStage::Assign || batch.index != done.index {
                return;
            }
            let Some(work) = batch.work.as_mut() else { return };
            if work.path.is_empty() {
                return;
            }
            work.loading = false;
            work.rotation = done.rotation;
            work.viewer.ensure(ctx, &work.path, done.rotation);
            if done.manual_rotation || !done.text.is_empty() || !done.numbers.is_empty() {
                work.viewer.reset_view();
            }
            work.error = done.error;
            work.serial_text = done.text;
            work.numbers = done.numbers;
            if work.serial_field.trim().is_empty() || !done.manual_rotation {
                let probe = match_serial_text(&work.serial_text, &self.meters);
                let suggestion = suggest_serial_from_text(&work.serial_text).into_iter().next();
                let token = if let Some(best) = probe.best() {
                    best.matched_text.clone()
                } else if let Some(s) = suggestion {
                    s
                } else {
                    let toks = letocons_core::serial_tokens(&work.serial_text);
                    toks.first().cloned().unwrap_or_default()
                };
                work.serial_field = token;
            }
            work.serial_result = match_serial_text(&work.serial_field, &self.meters);
            if let Some(id) = work.serial_result.confident_meter_id {
                work.selected_meter_id = Some(id);
            } else if work.selected_meter_id.is_none() {
                work.selected_meter_id = self.selected_meter_id.or_else(|| self.meters.first().map(|m| m.id));
            }
            work.selected_number = work
                .numbers
                .iter()
                .position(|n| {
                    let nres = match_serial_text(&n.text, &self.meters);
                    if let Some(id) = work.serial_result.confident_meter_id {
                        nres.confident_meter_id == Some(id)
                    } else {
                        let norm = letocons_core::normalize_serial(&n.text);
                        !work.serial_field.is_empty() && norm.contains(&letocons_core::normalize_serial(&work.serial_field))
                    }
                });
            // Auto-assign when the same serial matched exactly in at least two other photos.
            if let Some(top) = work.serial_result.best() {
                if work.serial_result.confident_meter_id == Some(top.meter_id)
                    && top.score == 100
                    && top.kind == SerialMatchKind::Exact
                {
                    let others = batch
                        .exact_hits
                        .get(&top.meter_id)
                        .map(|v| v.iter().filter(|x| **x != batch.index).count())
                        .unwrap_or(0);
                    if others >= 2 {
                        auto_assign = Some(top.meter_id);
                    }
                }
            }
        }
        if let Some(meter_id) = auto_assign {
            self.finish_assign_with_meter(done.index, meter_id, true);
        }
    }

    fn handle_verify_done(&mut self, ctx: &Context, done: crate::photo::VerifyDone) {
        {
            let Some(batch) = self.batch.as_mut() else { return };
            if batch.stage != BatchStage::Verify || batch.index != done.index {
                return;
            }
            let Some(work) = batch.work.as_mut() else { return };
            work.loading = false;
            work.rotation = done.rotation;
            work.viewer.ensure(ctx, &work.path, done.rotation);
            if !done.manual_rotation {
                // Keep initial viewpoint fit.
            } else {
                work.viewer.reset_view();
            }
            work.error = done.error;
            work.ocr = done.ocr;
            if work.numbers.is_empty() || done.manual_rotation {
                work.numbers = done.numbers;
            }
            work.bidir_code = done.bidir_code;
            let meter_id = batch.assigned[batch.index].or(work.selected_meter_id);
            if let Some(mid) = meter_id {
                work.selected_meter_id = Some(mid);
                work.registers = self.db.list_registers(mid).unwrap_or_default();
                let meter = self.meters.iter().find(|m| m.id == mid);
                let default_reg = work
                    .registers
                    .iter()
                    .find(|r| r.enabled && r.role == RegisterRole::Consumption)
                    .or_else(|| work.registers.iter().find(|r| r.enabled))
                    .or_else(|| work.registers.first())
                    .map(|r| r.id);
                let mapped = if meter.map(|m| m.meter_type == "bidirectional").unwrap_or(false) {
                    work.bidir_code
                        .as_deref()
                        .and_then(ocr::bidir_register_role)
                        .and_then(RegisterRole::parse)
                        .and_then(|role| work.registers.iter().find(|r| r.enabled && r.role == role))
                        .map(|r| r.id)
                } else {
                    None
                };
                work.register_id = mapped.or(default_reg);
                if work.date.is_empty() {
                    let filename = Path::new(&work.path).file_name().and_then(|s| s.to_str()).unwrap_or("");
                    let date = ocr::photo_taken_date(Path::new(&work.path))
                        .or_else(|| date_from_filename(filename))
                        .unwrap_or(self.today);
                    work.date = date.format("%Y-%m-%d").to_string();
                }
                // Candidate selection matches the top OCR number if available.
                work.selected_number = work
                    .ocr
                    .top()
                    .and_then(|c| work.numbers.iter().position(|n| n.digits == c.digits))
                    .or_else(|| if work.numbers.is_empty() { None } else { Some(0) });
            }
        }
        let meter_id = self.batch.as_ref().and_then(|b| b.work.as_ref()).and_then(|w| w.selected_meter_id);
        if let Some(mid) = meter_id {
            if let Some(batch) = self.batch.as_mut() {
                if let Some(work) = batch.work.as_mut() {
                    let meter = self.meters.iter().find(|m| m.id == mid).cloned();
                    if let Some(m) = meter {
                        recompute_verify_candidates(&self.db, m, work, self.today, true);
                    }
                }
            }
        }
        // If Gemini already analyzed this photo in Step 1, apply its reading/register suggestion now.
        let cached = self.batch.as_ref().and_then(|b| b.ai_cache.get(&b.index).cloned());
        if let Some(ai) = cached {
            let meters = self.meters.clone();
            if let Some(work) = self.batch.as_mut().and_then(|b| b.work.as_mut()) {
                work.ai_result = Some(ai.clone());
                apply_ai_analysis(work, false, &ai, &meters);
            }
        }
    }

    fn handle_ai_done(&mut self, done: crate::photo::AiDone) {
        let meters = self.meters.clone();
        let Some(batch) = self.batch.as_mut() else { return };
        if batch.index != done.index {
            return;
        }
        if (batch.stage == BatchStage::Assign) != done.assign {
            return;
        }
        if batch.work.as_ref().map(|w| w.path != done.path).unwrap_or(true) {
            return;
        }
        match done.result {
            Ok(ai) => {
                batch.ai_cache.insert(done.index, ai.clone());
                if let Some(work) = batch.work.as_mut() {
                    work.ai_loading = false;
                    work.ai_error = None;
                    work.ai_result = Some(ai.clone());
                    apply_ai_analysis(work, done.assign, &ai, &meters);
                }
            }
            Err(e) => {
                if let Some(work) = batch.work.as_mut() {
                    work.ai_loading = false;
                    work.ai_error = Some(e.to_string());
                }
            }
        }
        let _ = done.rotation;
    }

    pub fn assign_selected_meter(&mut self, ctx: &Context) {
        let info = {
            let Some(batch) = self.batch.as_ref() else { return };
            let Some(work) = batch.work.as_ref() else { return };
            if work.loading {
                return;
            }
            let Some(mid) = work.selected_meter_id else {
                self.toast_warn("Selecciona un medidor o crea uno nuevo con esta serie");
                return;
            };
            let exact = work
                .serial_result
                .best()
                .map(|g| work.serial_result.confident_meter_id == Some(g.meter_id) && g.score == 100 && g.kind == SerialMatchKind::Exact && g.meter_id == mid)
                .unwrap_or(false);
            (batch.index, mid, exact, work.selected_meter_id)
        };
        let (index, mid, _exact, _) = info;
        let _ = ctx;
        self.finish_assign_with_meter(index, mid, false);
    }

    fn finish_assign_with_meter(&mut self, index: usize, meter_id: i64, auto: bool) {
        let mut advance_verify = false;
        let mut auto_count = 0usize;
        {
            let Some(batch) = self.batch.as_mut() else { return };
            if batch.index != index {
                return;
            }
            // Record exact hits (score 100) per meter to auto-assign later repeated photos.
            let exact = batch
                .work
                .as_ref()
                .map(|w| {
                    w.serial_result
                        .best()
                        .map(|g| w.serial_result.confident_meter_id == Some(g.meter_id) && g.score == 100 && g.kind == SerialMatchKind::Exact)
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if exact {
                let hits = batch.exact_hits.entry(meter_id).or_default();
                if !hits.contains(&index) {
                    hits.push(index);
                }
                auto_count = hits.iter().filter(|x| **x != index).count();
            }
            if index < batch.assigned.len() {
                batch.assigned[index] = Some(meter_id);
            }
            batch.index = index + 1;
            batch.work = None;
            if batch.index < batch.paths.len() {
                batch.stage = BatchStage::Assign;
            } else {
                batch.stage = BatchStage::Verify;
                batch.index = 0;
                advance_verify = true;
            }
        }
        if auto {
            let name = self.meters.iter().find(|m| m.id == meter_id).map(|m| m.name.clone()).unwrap_or_else(|| "medidor".into());
            self.toast_ok(format!(
                "Serie detectada exacta en {auto_count} fotos anteriores -> {name} asignado automáticamente"
            ));
        }
        let ctx = self.last_ctx.clone();
        if advance_verify {
            if let Some(ctx) = ctx.as_ref() {
                self.begin_verify(ctx);
            }
        } else if let Some(ctx) = ctx.as_ref() {
            self.begin_assign(ctx);
        }
    }

    pub fn confirm_verify_photo(&mut self) {
        let prep = {
            let Some(batch) = self.batch.as_ref() else { return };
            if batch.stage != BatchStage::Verify {
                return;
            }
            let Some(work) = batch.work.as_ref() else { return };
            if work.loading {
                return;
            }
            let Some(reg_id) = work.register_id else {
                self.toast_warn("Selecciona un registro");
                return;
            };
            let Some(meter_id) = work.selected_meter_id else {
                self.toast_warn("Selecciona un medidor");
                return;
            };
            let date = match parse_date(&work.date) {
                Some(d) => d,
                None => {
                    self.toast_err("Fecha inválida (usa AAAA-MM-DD)");
                    return;
                }
            };
            if date > self.today + Duration::days(1) {
                self.toast_err("La fecha está en el futuro");
                return;
            }
            let Some(value) = parse_user_value(&work.value) else {
                self.toast_err("Valor inválido: escribe la lectura del medidor");
                return;
            };
            if value < 0.0 {
                self.toast_err("El valor no puede ser negativo");
                return;
            }
            (
                batch.index,
                work.path.clone(),
                meter_id,
                reg_id,
                date,
                value,
                work.note.trim().to_string(),
                work.ocr.top().map(|c| c.value),
                work.ocr.top().map(|c| c.digits.clone()),
            )
        };
        let (index, path, meter_id, reg_id, date, value, note, top_value, ocr_text) = prep;
        let res: Result<String> = (|| {
            let src = Path::new(&path);
            if !src.exists() {
                return Err(anyhow!("La foto ya no existe en esa ruta"));
            }
            std::fs::create_dir_all(&self.paths.photos_dir)?;
            let sha = seed::sha256_file(src)?;
            let ext = src
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_else(|| "jpg".into());
            let stored = format!("{sha}.{ext}");
            let dest = self.paths.photos_dir.join(&stored);
            if !dest.exists() {
                std::fs::copy(src, &dest)?;
            }
            let byte_size = std::fs::metadata(src).map(|m| m.len() as i64).unwrap_or(0);
            let filename = src.file_name().and_then(|s| s.to_str()).unwrap_or("foto").to_string();
            let taken = ocr::photo_taken_iso(src)
                .or_else(|| date_from_filename(&filename).map(|d| format!("{d}T00:00:00")));
            let purge_after = (Utc::now() + Duration::days(90)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let photo_id = self.db.add_photo(
                &filename,
                &stored,
                &sha,
                taken.as_deref(),
                byte_size,
                ocr_text.as_deref(),
                top_value,
                &purge_after,
            )?;
            let reading_id = self.db.upsert_reading(
                reg_id,
                date,
                value,
                ReadingSource::Photo,
                top_value,
                Some(photo_id),
                if note.is_empty() { None } else { Some(note.as_str()) },
            )?;
            self.db.attach_photo_to_reading(photo_id, meter_id, reading_id)?;
            let _ = self.mirror_photos_to_backup();
            Ok(format!("Lectura guardada: {} el {}", fmt_num(value, 3), date.format("%d %b %Y")))
        })();
        match res {
            Ok(msg) => {
                self.backup_after_change();
                self.selected_meter_id = Some(meter_id);
                self.selected_register_id = Some(reg_id);
                self.meters = self.db.list_meters(false).unwrap_or_default();
                let _ = self.load_meter_data(meter_id);
                self.photos = self.db.list_photos().unwrap_or_default();
                let saved_all;
                {
                    let Some(batch) = self.batch.as_mut() else {
                        self.toast_ok(msg);
                        return;
                    };
                    batch.saved += 1;
                    batch.index = index + 1;
                    batch.work = None;
                    saved_all = (batch.saved, batch.paths.len(), batch.index >= batch.paths.len());
                }
                self.toast_ok(msg);
                if saved_all.2 {
                    self.batch = None;
                    self.toast_ok(format!(
                        "Lote completado: {}/{} lectura(s) guardadas y verificadas",
                        saved_all.0, saved_all.1
                    ));
                } else if let Some(ctx) = self.last_ctx.clone() {
                    self.begin_verify(&ctx);
                }
            }
            Err(e) => self.toast_err(e.to_string()),
        }
    }
}

/// Apply a Gemini suggestion to the current photo fields (always editable by the human).
pub fn apply_ai_analysis(work: &mut PhotoWork, assign: bool, ai: &GeminiAnalysis, meters: &[Meter]) {
    if assign {
        if !ai.serial.trim().is_empty() {
            work.serial_field = ai.serial.trim().to_string();
            work.serial_result = match_serial_text(&work.serial_field, meters);
            if let Some(id) = work.serial_result.confident_meter_id {
                work.selected_meter_id = Some(id);
            }
            let norm_s = letocons_core::normalize_serial(&work.serial_field);
            work.selected_number = work.numbers.iter().position(|n| {
                let nn = letocons_core::normalize_serial(&n.text);
                !norm_s.is_empty() && (nn == norm_s || nn.contains(&norm_s))
            });
        }
        return;
    }
    if !ai.reading.trim().is_empty() {
        if let Some(val) = ai::normalize_ai_reading(&ai.reading) {
            work.value = val.clone();
            work.value_touched = true;
            if let Some(pos) = work
                .numbers
                .iter()
                .position(|n| n.value_text == val || n.digits == val)
            {
                work.selected_number = Some(pos);
            }
        }
    }
    let code = ai.register_code.trim();
    if !code.is_empty() {
        if work.bidir_code.is_none() {
            work.bidir_code = Some(code.to_string());
        }
        let role = if ai.register_role.is_empty() {
            ocr::bidir_register_role(code)
        } else {
            Some(ai.register_role.as_str())
        };
        if let Some(role) = role.and_then(RegisterRole::parse) {
            if let Some(r) = work.registers.iter().find(|r| r.enabled && r.role == role) {
                work.register_id = Some(r.id);
            }
        }
    }
}

/// Select the best OCR candidates for the chosen meter/register/date.
pub fn recompute_verify_candidates(db: &Db, meter: Meter, work: &mut PhotoWork, today: NaiveDate, auto_fill: bool) {
    let reg = work.registers.iter().find(|r| Some(r.id) == work.register_id);
    let date = parse_date(&work.date).unwrap_or(today);
    let expected = expected_digits(&meter);
    let (prev, days) = match reg {
        Some(r) => {
            let rd = db.list_readings(r.id).unwrap_or_default();
            let prev = rd
                .iter()
                .filter(|x| x.reading_date < date)
                .max_by_key(|x| x.reading_date)
                .map(|x| (x.value, (date - x.reading_date).num_days()));
            match prev {
                Some((v, d)) => (Some(v), d),
                None => (None, 1),
            }
        }
        None => (None, 1),
    };
    let mut ranked: Vec<ocr::OcrCandidate> = work.ocr.candidates.clone();
    ranked.sort_by(|a, b| {
        ocr::adjusted_score(b, expected, prev, days)
            .partial_cmp(&ocr::adjusted_score(a, expected, prev, days))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    work.top_candidates = ranked
        .into_iter()
        .take(4)
        .map(|c| {
            let ok = ocr::candidate_is_valid(&c, prev, days);
            (c, ok)
        })
        .collect();
    if auto_fill && !work.value_touched {
        if meter.meter_type == "analog" {
            work.value.clear();
        } else if let Some(best) = ocr::best_valid_candidate(&work.ocr, expected, prev, days) {
            if prev.is_some() {
                work.value = best.digits.clone();
            } else {
                work.value.clear();
            }
        } else {
            work.value.clear();
        }
    }
}
