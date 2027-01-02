//! Application state, form/modal logic and key/mouse handling for the TUI.

use crate::config::{save_config, Config, Paths};
use crate::ocr::{self, adjusted_score, best_valid_candidate, candidate_is_valid, ImagePreview, OcrCandidate, OcrResult, ScanNumber};
use crate::theme::{Theme, ThemeWatcher};
use chrono::{Datelike, Duration, Local, NaiveDate, Utc};
use letocons_core::analysis::*;
use letocons_core::db::Db;
use letocons_core::exchange::*;
use letocons_core::model::*;
use letocons_core::seed;
use letocons_core::serial::*;
use letocons_core::sync::SyncServer;
use letocons_core::tariff::*;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration as StdDuration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Charts,
    History,
    Meters,
    Costs,
    Targets,
    Photos,
    Import,
    Settings,
}

impl Screen {
    pub const ALL: [Screen; 9] = [
        Screen::Dashboard,
        Screen::Charts,
        Screen::History,
        Screen::Meters,
        Screen::Costs,
        Screen::Targets,
        Screen::Photos,
        Screen::Import,
        Screen::Settings,
    ];
    pub fn title(self) -> &'static str {
        match self {
            Screen::Dashboard => "Resumen",
            Screen::Charts => "Gráficas",
            Screen::History => "Historial",
            Screen::Meters => "Medidores",
            Screen::Costs => "Costos",
            Screen::Targets => "Metas",
            Screen::Photos => "Fotos",
            Screen::Import => "Importar",
            Screen::Settings => "Ajustes",
        }
    }
    pub fn number(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }
    pub fn from_number(n: usize) -> Option<Screen> {
        if (1..=Self::ALL.len()).contains(&n) {
            Some(Self::ALL[n - 1])
        } else {
            None
        }
    }
    pub fn next(self) -> Screen {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
    pub fn prev(self) -> Screen {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartMode {
    Line,
    Bars,
}

/// Flat rows of the always-expanded meter tree: kind → group → meter.
#[derive(Debug, Clone)]
pub enum MeterTreeRow {
    Kind { kind: MeterKind, count: usize },
    Group { name: Option<String>, count: usize },
    Meter(Meter),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Ok,
    Warn,
    Err,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub at: Instant,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub label: String,
    pub value: String,
    pub hint: String,
    /// When present, the field is a selector over these options (the value is ignored).
    pub options: Option<Vec<String>>,
    pub selected: usize,
    pub readonly: bool,
    /// Cursor position in chars for text fields.
    pub cursor: usize,
}

impl Field {
    pub fn text(label: &str, value: &str, hint: &str) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            hint: hint.into(),
            options: None,
            selected: 0,
            readonly: false,
            cursor: value.chars().count(),
        }
    }
    pub fn readonly(label: &str, value: &str) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            hint: String::new(),
            options: None,
            selected: 0,
            readonly: true,
            cursor: 0,
        }
    }
    pub fn select(label: &str, options: &[&str], selected: usize, hint: &str) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            hint: hint.into(),
            options: Some(options.iter().map(|s| s.to_string()).collect()),
            selected: selected.min(options.len().saturating_sub(1)),
            readonly: false,
            cursor: 0,
        }
    }
    pub fn selected_value(&self) -> String {
        match &self.options {
            Some(opts) => opts.get(self.selected).cloned().unwrap_or_default(),
            None => self.value.clone(),
        }
    }
    pub fn is_select(&self) -> bool {
        self.options.is_some()
    }
    pub fn len_chars(&self) -> usize {
        self.value.chars().count()
    }
    pub fn insert_text(&mut self, text: &str) {
        let mut chars: Vec<char> = self.value.chars().collect();
        let pos = self.cursor.min(chars.len());
        for c in text.chars() {
            if c == '\n' || c == '\r' || c == '\t' {
                continue;
            }
            chars.insert(pos, c);
        }
        self.cursor = pos + text.chars().filter(|c| !matches!(c, '\n' | '\r' | '\t')).count();
        self.value = chars.into_iter().collect();
    }
}

#[derive(Debug, Clone)]
pub enum FormAction {
    AddReading,
    EditReading { id: i64, register_id: i64, date: NaiveDate },
    AddMeter,
    AddMeterFromBatch { batch_index: usize },
    AddGroup { kind: MeterKind },
    RenameGroup { kind: MeterKind, old: String },
    EditMeter { id: i64 },
    AddRegister { meter_id: i64 },
    EditRegister { id: i64 },
    Tariff { meter_id: i64 },
    Target { #[allow(dead_code)] existing_id: Option<i64> },
    AddBillingPeriod { meter_id: i64 },
    BackupDir,
    BackupKeep,
    ExportCsv,
    ExportBundle,
    ImportBundle,
    BackupWipe,
}

#[derive(Debug, Clone)]
pub struct Form {
    pub title: String,
    pub fields: Vec<Field>,
    pub focus: usize,
    pub action: FormAction,
    pub error: Option<String>,
}

impl Form {
    fn normalize_focus(&mut self) {
        if self.fields.is_empty() {
            return;
        }
        self.focus = self.focus.min(self.fields.len() - 1);
        if self.fields[self.focus].readonly {
            self.move_focus(1);
        }
    }
    fn move_focus(&mut self, dir: isize) {
        let n = self.fields.len();
        if n == 0 {
            return;
        }
        let mut i = self.focus as isize;
        for _ in 0..n {
            i = (i + dir).rem_euclid(n as isize);
            if !self.fields[i as usize].readonly {
                self.focus = i as usize;
                return;
            }
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ConfirmAction {
    DeleteReading { id: i64, label: String },
    DeleteMeter { id: i64, label: String },
    DeleteRegister { id: i64, label: String },
    DeleteTarget { id: i64, label: String },
    DeleteGroup { kind: MeterKind, name: String },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Overlay {
    Form(Form),
    Confirm { title: String, message: String, action: ConfirmAction },
    Photo(PhotoConfirm),
    Assign(AssignConfirm),
    ImportConfirm { path: String, report: ImportReport },
    BundleConfirm { path: String, report: BundleImportReport },
    Groups,
    Help,
    Message { title: String, body: String },
}

#[derive(Debug, Clone)]
pub struct PhotoConfirm {
    pub path: String,
    pub ocr: OcrResult,
    pub meter_idx: usize,
    pub registers: Vec<Register>,
    pub register_idx: usize,
    pub date: String,
    pub value: String,
    pub note: String,
    pub focus: usize,
    /// Set when the value field was edited by hand; selector changes then leave it alone.
    pub value_touched: bool,
    pub top_candidates: Vec<(OcrCandidate, bool)>,
    /// Every numeric-looking token found in the photo by the all-numbers scan.
    pub numbers: Vec<ScanNumber>,
    pub number_sel: usize,
    /// Small bidirectional register code detected near the LCD (e.g. "1" or "23").
    pub bidir_code: Option<String>,
    /// Small RGB preview for inline terminal display of the photo.
    pub preview: Option<ImagePreview>,
    pub error: Option<String>,
    /// `Some((actual, total))` while verifying a photo batch.
    pub batch_progress: Option<(usize, usize)>,
}

/// Human verification of the meter assigned to one photo in a batch.
#[derive(Debug, Clone)]
pub struct AssignConfirm {
    pub batch_index: usize,
    pub total: usize,
    pub path: String,
    /// Raw label text read by the serial OCR pass (also used for computer vision debugging).
    pub serial_text: String,
    pub serial_error: Option<String>,
    /// Clockwise rotation used for OCR and reading passes (0/90/180/270).
    pub rotation: u32,
    pub result: SerialMatchResult,
    /// Index into the active meters list.
    pub meter_idx: usize,
    /// Unique exact/confusable serial match (preselected); `None` means the human must choose.
    pub auto_meter_id: Option<i64>,
    /// Every numeric-looking token found in the photo, so the user can pick the serial.
    pub numbers: Vec<ScanNumber>,
    pub number_sel: usize,
    /// Small RGB preview for inline terminal display of the photo.
    pub preview: Option<ImagePreview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchStage {
    Assign,
    Verify,
}

/// Heavy OCR work scheduled by a key event; drawn with a busy overlay before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingOcr {
    Assign,
    Verify,
}

#[derive(Debug, Clone)]
pub struct BatchState {
    pub paths: Vec<String>,
    pub stage: BatchStage,
    pub index: usize,
    pub assigned_meter_ids: Vec<Option<i64>>,
    /// Clockwise rotation chosen for each photo's upright OCR (0/90/180/270).
    pub rotations: Vec<u32>,
    pub saved: usize,
}

#[derive(Debug, Clone)]
pub struct SheetEdit {
    pub buffer: String,
    pub cursor: usize,
}

impl SheetEdit {
    pub fn new(value: &str) -> Self {
        Self { buffer: value.to_string(), cursor: value.chars().count() }
    }
    pub fn insert(&mut self, text: &str) {
        let mut out: Vec<char> = self.buffer.chars().collect();
        let pos = self.cursor.min(out.len());
        let ins: Vec<char> = text.chars().filter(|c| !c.is_control()).collect();
        out.splice(pos..pos, ins.iter().copied());
        self.buffer = out.into_iter().collect();
        self.cursor = (pos + ins.len()).min(self.buffer.chars().count());
    }
    pub fn backspace(&mut self) {
        let mut out: Vec<char> = self.buffer.chars().collect();
        let pos = self.cursor.min(out.len());
        if pos > 0 {
            out.remove(pos - 1);
            self.cursor = pos - 1;
            self.buffer = out.into_iter().collect();
        }
    }
    pub fn delete(&mut self) {
        let mut out: Vec<char> = self.buffer.chars().collect();
        let pos = self.cursor.min(out.len());
        if pos < out.len() {
            out.remove(pos);
            self.buffer = out.into_iter().collect();
        }
    }
    pub fn len(&self) -> usize {
        self.buffer.chars().count()
    }
}

pub struct App {
    pub db: Db,
    pub paths: Paths,
    pub config: Config,
    pub watcher: ThemeWatcher,
    pub screen: Screen,
    pub overlay: Option<Overlay>,
    pub today: NaiveDate,
    pub selected_meter_id: Option<i64>,
    pub register_idx: usize,
    pub chart_gran: Granularity,
    pub chart_mode: ChartMode,
    pub chart_offset: i32,
    pub compare: bool,
    pub history_sel: usize,
    /// true = meter list focused on the Meters screen, false = register list.
    pub meters_focus_meters: bool,
    pub registers_sel: usize,
    pub target_sel: usize,
    pub period_sel: usize,
    pub photo_input: String,
    /// True while the Photos paths field has keyboard focus (Enter focuses; numbers stay available otherwise).
    pub photo_input_focus: bool,
    pub batch: Option<BatchState>,
    /// Pending OCR job to execute after the busy overlay has been drawn.
    pub pending_ocr: Option<PendingOcr>,
    /// Assignment dialog saved while the "new meter from this photo" form is open.
    pub pending_assign: Option<AssignConfirm>,
    /// Active meter kind for the group-scoped views/filters (`Electricity` or `Water`).
    pub group_kind: MeterKind,
    /// Meter group/location filter inside `group_kind` (`None` = all, `Some("")` = ungrouped).
    pub group_filter: Option<String>,
    pub group_sel: usize,
    /// Selected kind tab in the group management overlay.
    pub group_manage_kind: MeterKind,
    /// Dashboard (Resumen) shows the combined group view instead of a single meter.
    pub dashboard_group_view: bool,
    /// Spreadsheet-style editor inside 3 Historial.
    pub history_sheet: bool,
    pub sheet_row: usize,
    pub sheet_col: usize,
    pub sheet_edit: Option<SheetEdit>,
    pub sheet_new_date: Option<NaiveDate>,
    pub sheet_new_value: Option<f64>,
    pub sheet_new_note: String,
    pub import_input: String,
    /// True while the Import file field has keyboard focus (Enter focuses; numbers stay available otherwise).
    pub import_input_focus: bool,
    pub toast: Option<Toast>,
    pub should_quit: bool,
    pub tab_hits: Vec<(u16, u16, u16, Screen)>,
    pub meter_hits: Vec<(u16, u16, u16, i64)>,
    /// Clickable group rows in the meter tree: (row, x0, x1, kind, group name; None = ungrouped).
    pub group_hits: Vec<(u16, u16, u16, MeterKind, Option<String>)>,
    /// LAN sync server for the Android companion.
    pub sync_server: Option<SyncServer>,
    pub sync_generation: u64,
}

impl App {
    pub fn new(paths: Paths, config: Config) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&paths.data_dir)?;
        std::fs::create_dir_all(&paths.photos_dir)?;
        let db = Db::open(&paths.db_path)?;
        let mut app = Self {
            db,
            paths,
            config,
            watcher: ThemeWatcher::new(),
            screen: Screen::Dashboard,
            overlay: None,
            today: Local::now().date_naive(),
            selected_meter_id: None,
            register_idx: 0,
            chart_gran: Granularity::Day,
            chart_mode: ChartMode::Bars,
            chart_offset: 0,
            compare: false,
            history_sel: 0,
            meters_focus_meters: true,
            registers_sel: 0,
            target_sel: 0,
            period_sel: 0,
            photo_input: String::new(),
            photo_input_focus: false,
            batch: None,
            pending_ocr: None,
            pending_assign: None,
            group_kind: MeterKind::Electricity,
            group_filter: None,
            group_sel: 0,
            group_manage_kind: MeterKind::Electricity,
            dashboard_group_view: false,
            history_sheet: false,
            sheet_row: 0,
            sheet_col: 0,
            sheet_edit: None,
            sheet_new_date: None,
            sheet_new_value: None,
            sheet_new_note: String::new(),
            import_input: String::new(),
            import_input_focus: false,
            toast: None,
            should_quit: false,
            tab_hits: Vec::new(),
            meter_hits: Vec::new(),
            group_hits: Vec::new(),
            sync_server: None,
            sync_generation: 0,
        };
        crate::i18n::set_language(&app.config.language);
        let seeded_now = if app.db.list_meters(true)?.is_empty() && !seed::is_seeded(&app.db) {
            let n = seed::seed_meters(&app.db)?;
            n > 0
        } else {
            false
        };
        if let Some(first) = app.meters().first() {
            app.set_meter(first.id);
        }
        // Housekeeping: remove audit photos older than 90 days.
        let purged = app.purge_photos_internal(&Utc::now().to_rfc3339());
        let mut daily_done = false;
        if app.config.daily_backup {
            match app.run_daily_backup_if_due() {
                Ok(true) => {
                    daily_done = true;
                    app.toast("Respaldo diario automático creado", ToastKind::Ok);
                }
                Ok(false) => {}
                Err(e) => {
                    app.toast(format!("No se pudo crear el respaldo diario: {e}"), ToastKind::Err);
                }
            }
        }
        if purged > 0 && !daily_done {
            let _ = app.backup_db();
        }
        if seeded_now {
            if !daily_done {
                let _ = app.backup_db();
            }
            app.toast("Datos de demostración cargados: 4 medidores", ToastKind::Ok);
        }
        app.notify_pending();
        app.start_sync_server(false);
        Ok(app)
    }

    pub fn start_sync_server(&mut self, announce: bool) -> bool {
        self.sync_server = None;
        self.sync_generation = 0;
        if !self.config.sync_enabled {
            return false;
        }
        match SyncServer::start(
            &self.paths.db_path,
            &self.paths.data_dir,
            self.config.sync_port,
            &self.config.sync_token,
        ) {
            Ok(server) => {
                let msg = format!("Sync LAN activo: {}", server.url());
                self.sync_server = Some(server);
                if announce {
                    self.toast(msg, ToastKind::Ok);
                }
                true
            }
            Err(e) => {
                if announce {
                    self.toast(format!("No se pudo iniciar Sync LAN: {e}"), ToastKind::Err);
                }
                false
            }
        }
    }

    pub fn set_sync_enabled(&mut self, enabled: bool) {
        self.config.sync_enabled = enabled;
        let _ = save_config(&self.paths.config_path, &self.config);
        if enabled {
            if !self.start_sync_server(true) {
                self.config.sync_enabled = false;
                let _ = save_config(&self.paths.config_path, &self.config);
            }
        } else {
            self.sync_server = None;
            self.sync_generation = 0;
            self.toast("Sync LAN desactivado", ToastKind::Info);
        }
    }

    pub fn theme(&self) -> &Theme {
        &self.watcher.theme
    }

    // ------------------------------------------------------------ basic helpers

    pub fn meters(&self) -> Vec<Meter> {
        self.db.list_meters(false).unwrap_or_default()
    }

    /// Every active meter as a flat, always-expanded Kind → Group → Meter tree.
    /// Empty groups are omitted; every active meter is always visible under its kind and group.
    pub fn tree_rows(&self) -> Vec<MeterTreeRow> {
        let active = self.meters();
        let mut out = Vec::new();
        for kind in [MeterKind::Electricity, MeterKind::Water] {
            let of_kind: Vec<Meter> = active.iter().filter(|m| m.kind == kind).cloned().collect();
            if of_kind.is_empty() {
                continue;
            }
            out.push(MeterTreeRow::Kind { kind, count: of_kind.len() });
            let mut group_names: Vec<String> = self
                .db
                .list_groups(kind)
                .unwrap_or_else(|_| seed::METER_GROUPS.iter().map(|s| (*s).to_string()).collect());
            for m in &of_kind {
                if let Some(loc) = m.location.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    if !group_names.iter().any(|g| g.eq_ignore_ascii_case(loc)) {
                        group_names.push(loc.to_string());
                    }
                }
            }
            for g in group_names {
                let ms: Vec<Meter> = of_kind
                    .iter()
                    .filter(|m| m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(&g)).unwrap_or(false))
                    .cloned()
                    .collect();
                if ms.is_empty() {
                    continue;
                }
                out.push(MeterTreeRow::Group { name: Some(g), count: ms.len() });
                for m in ms {
                    out.push(MeterTreeRow::Meter(m));
                }
            }
            let ungrouped: Vec<Meter> = of_kind
                .iter()
                .filter(|m| m.location.as_deref().map(|l| l.trim().is_empty()).unwrap_or(true))
                .cloned()
                .collect();
            if !ungrouped.is_empty() {
                out.push(MeterTreeRow::Group { name: None, count: ungrouped.len() });
                for m in ungrouped {
                    out.push(MeterTreeRow::Meter(m));
                }
            }
        }
        out
    }

    /// All active meters in tree order (both kinds, all groups).
    pub fn visible_meters(&self) -> Vec<Meter> {
        self.tree_rows()
            .into_iter()
            .filter_map(|row| match row {
                MeterTreeRow::Meter(m) => Some(m),
                _ => None,
            })
            .collect()
    }

    /// Meters in the selected meter's kind/group context (used only by the optional `v` group view).
    pub fn context_meters(&self) -> Vec<Meter> {
        let kind = self.group_kind;
        self.meters()
            .into_iter()
            .filter(|m| m.kind == kind)
            .filter(|m| match self.group_filter.as_deref() {
                None => true,
                Some("") => m.location.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true),
                Some(g) => m.location.as_deref().map(|s| s.trim().eq_ignore_ascii_case(g)).unwrap_or(false),
            })
            .collect()
    }

    pub fn group_filter_label(&self) -> String {
        let inner = match self.group_filter.as_deref() {
            None => "Todos".to_string(),
            Some("") => "Sin grupo".to_string(),
            Some(g) => g.to_string(),
        };
        format!("{} · {}", self.group_kind.label(), inner)
    }

    /// Options for a group selector of one meter kind: "Sin grupo", that kind's groups, custom
    /// locations already on meters of that kind, and the current value if not already listed.
    pub fn group_options(&self, kind: MeterKind, current: Option<&str>) -> (Vec<String>, usize) {
        let mut out: Vec<String> = vec!["Sin grupo".into()];
        let stored = self
            .db
            .list_groups(kind)
            .unwrap_or_else(|_| seed::METER_GROUPS.iter().map(|s| (*s).to_string()).collect());
        for g in stored {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(&g)) {
                out.push(g);
            }
        }
        for m in self.db.list_meters(true).unwrap_or_default() {
            if m.kind != kind {
                continue;
            }
            if let Some(loc) = m.location.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                if !out.iter().any(|x| x.eq_ignore_ascii_case(loc)) {
                    out.push(loc.to_string());
                }
            }
        }
        let cur = current.map(str::trim).filter(|s| !s.is_empty());
        if let Some(cur) = cur {
            if !out.iter().any(|x| x.eq_ignore_ascii_case(cur)) {
                out.push(cur.to_string());
            }
        }
        let idx = match cur {
            None => 0,
            Some(cur) => out.iter().position(|x| x.eq_ignore_ascii_case(cur)).unwrap_or(0),
        };
        (out, idx)
    }

    pub fn selected_meter(&self) -> Option<Meter> {
        let meters = self.visible_meters();
        if let Some(id) = self.selected_meter_id {
            if let Some(m) = meters.iter().find(|m| m.id == id) {
                return Some(m.clone());
            }
        }
        meters.first().cloned()
    }

    pub fn meters_and_registers(&self) -> Vec<(Meter, Vec<Register>)> {
        self.meters()
            .into_iter()
            .map(|m| {
                let regs = self.db.list_registers(m.id).unwrap_or_default();
                (m, regs)
            })
            .collect()
    }

    pub fn registers_of_selected(&self) -> Vec<Register> {
        self.selected_meter()
            .map(|m| self.db.list_registers(m.id).unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn selected_register(&self) -> Option<Register> {
        let regs = self.registers_of_selected();
        if regs.is_empty() {
            return None;
        }
        Some(regs[self.register_idx.min(regs.len() - 1)].clone())
    }

    pub fn set_meter(&mut self, id: i64) {
        self.selected_meter_id = Some(id);
        if let Some(m) = self.db.get_meter(id).ok().flatten() {
            self.sync_group_context(&m);
        }
        let regs = self.db.list_registers(id).unwrap_or_default();
        self.register_idx = regs
            .iter()
            .position(|r| r.enabled && r.role == RegisterRole::Consumption)
            .or_else(|| regs.iter().position(|r| r.enabled))
            .unwrap_or(0);
        self.history_sel = 0;
        self.chart_offset = 0;
        self.registers_sel = 0;
        self.period_sel = 0;
        self.reset_sheet_state();
    }

    pub fn reset_sheet_state(&mut self) {
        self.sheet_row = 0;
        self.sheet_col = 0;
        self.sheet_edit = None;
        self.sheet_new_date = None;
        self.sheet_new_value = None;
        self.sheet_new_note.clear();
    }

    fn sync_group_context(&mut self, m: &Meter) {
        self.group_kind = m.kind;
        self.group_filter = Some(
            m.location
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_default(),
        );
    }

    pub fn cycle_meter(&mut self, delta: isize) {
        let meters = self.visible_meters();
        if meters.is_empty() {
            return;
        }
        let cur = self
            .selected_meter()
            .and_then(|sm| meters.iter().position(|m| m.id == sm.id))
            .unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(meters.len() as isize) as usize;
        self.set_meter(meters[next].id);
    }

    /// Move the selected meter one position up/down in the visible list (Shift+↑/↓ on Resumen).
    /// Select a group (kind + location; None = ungrouped) and show its combined data.
    pub fn select_group(&mut self, kind: MeterKind, group: Option<String>) {
        self.group_kind = kind;
        self.group_filter = Some(group.as_deref().map(str::trim).unwrap_or("").to_string());
        self.dashboard_group_view = true;
        let first = self.context_meters().into_iter().next();
        if let Some(m) = first {
            self.set_meter(m.id);
            // set_meter syncs the group from the meter; keep the explicitly chosen group.
            self.group_kind = kind;
            self.group_filter = Some(group.as_deref().map(str::trim).unwrap_or("").to_string());
        }
    }

    /// Cycle through all populated kind/group entries in tree order.
    pub fn cycle_group(&mut self, delta: isize) {
        let mut groups: Vec<(MeterKind, Option<String>)> = Vec::new();
        let all = self.meters();
        for kind in [MeterKind::Electricity, MeterKind::Water] {
            let of_kind: Vec<Meter> = all.iter().filter(|m| m.kind == kind).cloned().collect();
            if of_kind.is_empty() {
                continue;
            }
            let mut group_names: Vec<String> = self.db.list_groups(kind).unwrap_or_default();
            for m in &of_kind {
                if let Some(loc) = m.location.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    if !group_names.iter().any(|g| g.eq_ignore_ascii_case(loc)) {
                        group_names.push(loc.to_string());
                    }
                }
            }
            for g in group_names {
                if of_kind.iter().any(|m| m.location.as_deref().map(|l| l.trim().eq_ignore_ascii_case(&g)).unwrap_or(false)) {
                    groups.push((kind, Some(g)));
                }
            }
            if of_kind.iter().any(|m| m.location.as_deref().map(|l| l.trim().is_empty()).unwrap_or(true)) {
                groups.push((kind, None));
            }
        }
        if groups.is_empty() {
            return;
        }
        let cur_filter = self.group_filter.clone().unwrap_or_default();
        let cur = groups.iter().position(|(k, n)| *k == self.group_kind && n.as_deref().unwrap_or("").eq_ignore_ascii_case(&cur_filter));
        let next = match cur {
            Some(i) => ((i as isize + delta).rem_euclid(groups.len() as isize)) as usize,
            None => if delta >= 0 { 0 } else { groups.len() - 1 },
        };
        let (kind, name) = groups[next].clone();
        self.select_group(kind, name);
        self.toast(format!("Vista de grupo: {}", self.group_filter_label()), ToastKind::Info);
    }

    pub fn move_meter_order(&mut self, delta: isize) {
        let visible = self.visible_meters();
        if visible.len() < 2 {
            return;
        }
        let Some(cur_id) = self.selected_meter().map(|m| m.id) else { return };
        let Some(pos) = visible.iter().position(|m| m.id == cur_id) else { return };
        let new_pos = pos as isize + delta;
        if new_pos < 0 || new_pos >= visible.len() as isize {
            return;
        }
        let other_id = visible[new_pos as usize].id;
        let Some(a) = self.db.get_meter(cur_id).ok().flatten() else { return };
        let Some(b) = self.db.get_meter(other_id).ok().flatten() else { return };
        let moved_name = a.name.clone();
        if a.sort_order == b.sort_order {
            // Normalize the whole active list with the selected two swapped.
            let mut all = self.meters();
            let Some(ia) = all.iter().position(|m| m.id == cur_id) else { return };
            let Some(ib) = all.iter().position(|m| m.id == other_id) else { return };
            all.swap(ia, ib);
            for (i, mut m) in all.into_iter().enumerate() {
                m.sort_order = (i as i64) + 1;
                if self.db.update_meter(&m).is_err() {
                    self.toast("No se pudo reordenar el medidor", ToastKind::Err);
                    return;
                }
            }
        } else {
            let mut a2 = a;
            let mut b2 = b;
            let (ao, bo) = (a2.sort_order, b2.sort_order);
            a2.sort_order = bo;
            b2.sort_order = ao;
            if self.db.update_meter(&a2).is_err() || self.db.update_meter(&b2).is_err() {
                self.toast("No se pudo reordenar el medidor", ToastKind::Err);
                return;
            }
        }
        self.backup_after_change();
        self.toast(
            format!("{} movido {}", moved_name, if delta < 0 { "hacia arriba" } else { "hacia abajo" }),
            ToastKind::Info,
        );
    }

    pub fn cycle_register(&mut self, delta: isize) {
        let regs = self.registers_of_selected();
        if regs.is_empty() {
            return;
        }
        let cur = self.register_idx.min(regs.len() - 1) as isize;
        let next = (cur + delta).rem_euclid(regs.len() as isize) as usize;
        self.register_idx = next;
        self.history_sel = 0;
        self.reset_sheet_state();
    }

    pub fn register_choices(&self) -> Vec<(Meter, Register, String)> {
        let mut out = Vec::new();
        for (m, regs) in self.meters_and_registers() {
            for r in regs {
                let label = if self
                    .db
                    .list_registers(m.id)
                    .map(|x| x.len() > 1)
                    .unwrap_or(false)
                {
                    format!("{} · {}", m.name, r.name)
                } else {
                    m.name.clone()
                };
                out.push((m.clone(), r, label));
            }
        }
        out
    }

    pub fn toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        self.toast = Some(Toast {
            text: msg.into(),
            kind,
            at: Instant::now(),
        });
    }

    pub fn active_toast(&self) -> Option<&Toast> {
        self.toast.as_ref().filter(|t| t.at.elapsed() < StdDuration::from_secs(6))
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.config.backup_dir(&self.paths.data_dir)
    }

    // ------------------------------------------------------------ backups, photos

    pub fn backup_db(&self) -> anyhow::Result<Option<PathBuf>> {
        let dir = self.backup_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("letocons-{}.sqlite3", backup_stamp()));
        self.db.backup_to(&path)?;
        // Prune old snapshots.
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

    /// Mirror any photo missing from the backup folder. Cheap: only copies files that are absent.
    pub fn mirror_photos_to_backup(&self) -> anyhow::Result<()> {
        let src = self.paths.photos_dir.clone();
        let dst = self.backup_dir().join("photos");
        if !src.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&dst)?;
        for entry in std::fs::read_dir(&src)? {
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

    fn backup_after_change(&mut self) {
        if let Err(e) = self.backup_db() {
            self.toast(format!("No se pudo respaldar: {e}"), ToastKind::Err);
        }
    }

    /// Automatic daily backup on app open: at most once per local calendar day, save a full
    /// SQLite snapshot and mirror all local audit photos into the configured backup folder.
    /// Returns Ok(true) when a new backup was created, Ok(false) if already done today.
    pub fn run_daily_backup_if_due(&self) -> anyhow::Result<bool> {
        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        if self.db.get_meta("last_daily_backup")?.as_deref() == Some(today.as_str()) {
            return Ok(false);
        }
        self.backup_db()?;
        self.mirror_photos_to_backup()?;
        self.db.set_meta("last_daily_backup", &today)?;
        Ok(true)
    }

    pub fn toggle_daily_backup(&mut self) {
        self.config.daily_backup = !self.config.daily_backup;
        if let Err(e) = save_config(&self.paths.config_path, &self.config) {
            self.toast(format!("No se pudo guardar la configuración: {e}"), ToastKind::Err);
            return;
        }
        if self.config.daily_backup {
            match self.run_daily_backup_if_due() {
                Ok(true) => self.toast("Respaldo diario automático activado · respaldo diario creado", ToastKind::Ok),
                Ok(false) => self.toast("Respaldo diario automático: activado", ToastKind::Info),
                Err(e) => self.toast(format!("No se pudo crear el respaldo diario: {e}"), ToastKind::Err),
            }
        } else {
            self.toast("Respaldo diario automático: desactivado", ToastKind::Info);
        }
    }

    fn purge_photos_internal(&mut self, now: &str) -> usize {
        let due = self.db.photos_purge_due(now).unwrap_or_default();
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

    // ------------------------------------------------------------ notifications

    fn notifications_enabled(&self) -> bool {
        self.config.notifications && std::env::var("LETOCONS_NO_NOTIFY").ok().as_deref() != Some("1")
    }

    fn notify_send(title: &str, body: &str) -> bool {
        Command::new("notify-send")
            .arg("-a")
            .arg("letocons")
            .arg(title)
            .arg(body)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Send desktop notifications for missing readings, target warnings/exceeded targets and recent
    /// anomalies. Each notification is deduplicated in `meta` so it is sent at most once.
    pub fn notify_pending(&mut self) {
        if !self.notifications_enabled() {
            return;
        }
        let today = self.today;
        let today_s = today.format("%Y-%m-%d").to_string();
        if let Ok(alerts) = missing_alerts(&self.db, today) {
            for a in alerts {
                let key = format!("notified:missing:{}:{}", a.meter_id, today_s);
                if self.db.get_meta(&key).ok().flatten().is_some() {
                    continue;
                }
                if Self::notify_send(&a.title(), &a.body()) {
                    let _ = self.db.set_meta(&key, "1");
                }
            }
        }
        if let Ok(targets) = evaluate_targets(&self.db, today) {
            for t in targets {
                if t.state == TargetState::Ok {
                    continue;
                }
                let state = match t.state {
                    TargetState::Ok => "ok",
                    TargetState::Warning => "warning",
                    TargetState::Exceeded => "exceeded",
                };
                let key = format!(
                    "notified:target:{}:{}:{}",
                    t.target.id,
                    t.period_start.format("%Y-%m-%d"),
                    state
                );
                if self.db.get_meta(&key).ok().flatten().is_some() {
                    continue;
                }
                let title = format!("letocons · meta {}: {}%", t.register_name, fmt_num(t.pct, 0));
                let body = format!(
                    "{}: {} de {} {} ({}).",
                    t.target.period.label(),
                    fmt_num(t.current, 2),
                    fmt_num(t.target.amount, 2),
                    t.metric_unit(),
                    t.register_name
                );
                if Self::notify_send(&title, &body) {
                    let _ = self.db.set_meta(&key, "1");
                }
            }
        }
        for (m, regs) in self.meters_and_registers() {
            for reg in regs {
                if !reg.enabled {
                    continue;
                }
                let readings = match self.db.list_readings(reg.id) {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                let Some(first) = readings.first() else { continue };
                let pts = daily_series(&readings, first.reading_date, today);
                for a in detect_anomalies(&pts, AnomalyOptions::default()) {
                    if (today - a.date).num_days() > 14 {
                        continue;
                    }
                    let key = format!("notified:anomaly:{}:{}", reg.id, a.date.format("%Y-%m-%d"));
                    if self.db.get_meta(&key).ok().flatten().is_some() {
                        continue;
                    }
                    let title = format!("letocons · salto de consumo en {}", m.name);
                    let body = format!(
                        "{}: {} {} el {} (habitual {}).",
                        reg.name,
                        fmt_num(a.value, 2),
                        m.kind.default_unit(),
                        a.date.format("%d %b"),
                        fmt_num(a.baseline_median, 2)
                    );
                    if Self::notify_send(&title, &body) {
                        let _ = self.db.set_meta(&key, "1");
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ tick and input

    pub fn tick(&mut self) {
        if self.watcher.refresh() {
            let name = self.watcher.theme.name.clone();
            self.toast(format!("Tema actualizado: {name}"), ToastKind::Info);
        }
        let now_today = Local::now().date_naive();
        if now_today != self.today {
            self.today = now_today;
            self.notify_pending();
        }
        let remote_gen = self.sync_server.as_ref().map(|s| s.generation()).unwrap_or(self.sync_generation);
        if remote_gen != self.sync_generation {
            self.sync_generation = remote_gen;
            if let Some(id) = self.selected_meter_id {
                if let Ok(Some(m)) = self.db.get_meter(id) {
                    self.sync_group_context(&m);
                }
            }
            let _ = self.backup_db();
            self.toast("Datos sincronizados desde Android", ToastKind::Ok);
        }
        if let Some(t) = &self.toast {
            if t.at.elapsed() > StdDuration::from_secs(6) {
                self.toast = None;
            }
        }
    }

    pub fn on_paste(&mut self, text: &str) {
        match &mut self.overlay {
            Some(Overlay::Form(form)) => {
                if let Some(f) = form.fields.get_mut(form.focus) {
                    if !f.is_select() && !f.readonly {
                        f.insert_text(text);
                    }
                }
            }
            Some(Overlay::Photo(p)) => match p.focus {
                2 => p.date.push_str(text.trim()),
                3 => {
                    p.value.push_str(text.trim());
                    p.value_touched = true;
                }
                4 => p.note.push_str(text),
                _ => {}
            },
            Some(_) => {}
            None => match self.screen {
                Screen::Photos => {
                    append_batch_paste(&mut self.photo_input, text);
                    self.photo_input_focus = !self.photo_input.trim().is_empty();
                }
                Screen::Import => {
                    self.import_input.push_str(&normalize_pasted_path(text));
                    self.import_input_focus = !self.import_input.trim().is_empty();
                }
                _ => {}
            },
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) {
        // Ctrl+C always quits.
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        if self.overlay.is_some() {
            self.handle_overlay_key(key);
            return;
        }
        if self.screen == Screen::History && self.history_sheet && self.sheet_edit.is_some() {
            self.handle_sheet_edit_key(key);
            return;
        }
        // Tabs 7/8 only capture keys after Enter focuses their input field, so 1-9/Tab stay global.
        match self.screen {
            Screen::Photos if self.photo_input_focus => {
                self.handle_photos_key(key);
                return;
            }
            Screen::Import if self.import_input_focus => {
                self.handle_import_key(key);
                return;
            }
            _ => {}
        }
        // Global keys.
        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return;
            }
            KeyCode::F(1) => {
                self.overlay = Some(Overlay::Help);
                return;
            }
            KeyCode::Char('?') => {
                self.overlay = Some(Overlay::Help);
                return;
            }
            KeyCode::Esc => {
                if self.screen == Screen::History && self.history_sheet {
                    // First Esc closes the sheet and returns to the History list/meter tree;
                    // another Esc from there returns to Resumen.
                    self.history_sheet = false;
                    self.reset_sheet_state();
                    return;
                }
                if self.screen == Screen::Photos {
                    self.photo_input.clear();
                }
                if self.screen == Screen::Import {
                    self.import_input.clear();
                }
                // Esc returns to Resumen; it never closes the app (use q / Ctrl+C to quit).
                self.set_screen(Screen::Dashboard);
                return;
            }
            KeyCode::Tab => {
                let next = self.screen.next();
                self.set_screen(next);
                return;
            }
            KeyCode::BackTab => {
                let prev = self.screen.prev();
                self.set_screen(prev);
                return;
            }
            KeyCode::Char(c) if ('1'..='9').contains(&c) => {
                if let Some(s) = Screen::from_number(c.to_digit(10).unwrap_or(0) as usize) {
                    self.set_screen(s);
                } else {
                    self.blur_inputs();
                }
                return;
            }
            KeyCode::Char('[') => {
                self.cycle_meter(-1);
                return;
            }
            KeyCode::Char(']') => {
                self.cycle_meter(1);
                return;
            }
            KeyCode::Char('r')
                if matches!(self.screen, Screen::Dashboard | Screen::Charts | Screen::History) =>
            {
                self.cycle_register(1);
                return;
            }
            _ => {}
        }
        match self.screen {
            Screen::Dashboard => match key.code {
                KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => self.move_meter_order(-1),
                KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => self.move_meter_order(1),
                KeyCode::Up | KeyCode::Char('k') => self.cycle_meter(-1),
                KeyCode::Down | KeyCode::Char('j') => self.cycle_meter(1),
                KeyCode::Char('v') => {
                    self.dashboard_group_view = !self.dashboard_group_view;
                    let msg = if self.dashboard_group_view { "Vista de grupo activada" } else { "Vista de medidor activada" };
                    self.toast(msg, ToastKind::Info);
                }
                KeyCode::Char('}') => self.cycle_group(1),
                KeyCode::Char('{') => self.cycle_group(-1),
                KeyCode::Enter => self.set_screen(Screen::Charts),
                KeyCode::Char('a') => self.open_add_reading_form(),
                KeyCode::Char('f') => self.set_screen(Screen::Photos),
                KeyCode::Char('g') => self.set_screen(Screen::Charts),
                KeyCode::Char('i') => self.set_screen(Screen::Import),
                KeyCode::Char('t') => self.set_screen(Screen::Targets),
                KeyCode::Char('c') => self.set_screen(Screen::Costs),
                _ => {}
            },
            Screen::Charts => match key.code {
                KeyCode::Char('g') => {
                    self.chart_gran = self.chart_gran.next();
                    self.chart_offset = 0;
                }
                KeyCode::Char('m') => {
                    self.chart_mode = match self.chart_mode {
                        ChartMode::Bars => ChartMode::Line,
                        ChartMode::Line => ChartMode::Bars,
                    };
                }
                KeyCode::Char('c') => self.compare = !self.compare,
                KeyCode::Up | KeyCode::Char('k') => self.cycle_meter(-1),
                KeyCode::Down | KeyCode::Char('j') => self.cycle_meter(1),
                KeyCode::Left | KeyCode::Char('h') => self.chart_offset = self.chart_offset.saturating_add(1).min(1200),
                KeyCode::Right | KeyCode::Char('l') => self.chart_offset = (self.chart_offset - 1).max(0),
                KeyCode::Home => self.chart_offset = 0,
                KeyCode::Char('a') => self.open_add_reading_form(),
                _ => {}
            },
            Screen::History => {
                if self.history_sheet {
                    self.handle_sheet_key(key);
                } else {
                    match key.code {
                        KeyCode::Up => self.cycle_meter(-1),
                        KeyCode::Down => self.cycle_meter(1),
                        KeyCode::Char('k') => self.history_sel = self.history_sel.saturating_sub(1),
                        KeyCode::Char('j') => self.history_sel = self.history_sel.saturating_add(1),
                        KeyCode::PageUp => self.history_sel = self.history_sel.saturating_sub(10),
                        KeyCode::PageDown => self.history_sel = self.history_sel.saturating_add(10),
                        KeyCode::Home => self.history_sel = 0,
                        KeyCode::End => self.history_sel = usize::MAX / 2,
                        KeyCode::Char('a') => self.open_add_reading_form(),
                        KeyCode::Char('e') => self.open_edit_selected_reading(),
                        KeyCode::Char('d') => self.confirm_delete_selected_reading(),
                        KeyCode::Char('s') => {
                            self.history_sheet = true;
                            self.reset_sheet_state();
                            self.sheet_row = self.history_sel;
                        }
                        _ => {}
                    }
                }
            }
            Screen::Meters => match key.code {
                KeyCode::Char('g') => {
                    self.group_manage_kind = self.group_kind;
                    self.group_sel = 0;
                    self.overlay = Some(Overlay::Groups);
                }
                KeyCode::Left | KeyCode::Char('h') => self.meters_focus_meters = true,
                KeyCode::Right | KeyCode::Char('l') => self.meters_focus_meters = false,
                KeyCode::Up | KeyCode::Char('k') => {
                    if self.meters_focus_meters {
                        self.cycle_meter(-1);
                    } else {
                        self.registers_sel = self.registers_sel.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if self.meters_focus_meters {
                        self.cycle_meter(1);
                    } else {
                        let n = self.registers_of_selected().len();
                        if n > 0 {
                            self.registers_sel = (self.registers_sel + 1).min(n - 1);
                        }
                    }
                }
                KeyCode::Char('a') => self.open_add_meter_form(),
                KeyCode::Char('n') => self.open_add_register_form(),
                KeyCode::Char('e') => self.open_edit_meter_or_register(),
                KeyCode::Char('d') | KeyCode::Char('x') => self.confirm_delete_meter_or_register(),
                _ => {}
            },
            Screen::Costs => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.cycle_meter(-1),
                KeyCode::Down | KeyCode::Char('j') => self.cycle_meter(1),
                KeyCode::Char('t') => self.open_tariff_form(),
                KeyCode::Char('p') => self.open_billing_period_form(),
                _ => {}
            },
            Screen::Targets => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.target_sel = self.target_sel.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => self.target_sel = self.target_sel.saturating_add(1),
                KeyCode::Char('a') => self.open_target_form(None),
                KeyCode::Char('e') => self.open_edit_target_form(),
                KeyCode::Char('d') => self.confirm_delete_target(),
                _ => {}
            },
            Screen::Settings => match key.code {
                KeyCode::Char('y') => {
                    let enabled = !self.config.sync_enabled;
                    self.set_sync_enabled(enabled);
                }
                KeyCode::Char('l') => self.toggle_language(),
                KeyCode::Char('d') => self.toggle_daily_backup(),
                KeyCode::Char('g') => {
                    self.group_manage_kind = self.group_kind;
                    self.group_sel = 0;
                    self.overlay = Some(Overlay::Groups);
                }
                KeyCode::Char('b') => self.open_backup_dir_form(),
                KeyCode::Char('k') => self.open_backup_keep_form(),
                KeyCode::Char('t') => {
                    self.config.notifications = !self.config.notifications;
                    let _ = save_config(&self.paths.config_path, &self.config);
                    let msg = if self.config.notifications { "Notificaciones activadas" } else { "Notificaciones desactivadas" };
                    self.toast(msg, ToastKind::Info);
                }
                KeyCode::Char('e') => self.open_export_csv_form(),
                KeyCode::Char('z') => self.open_export_bundle_form(),
                KeyCode::Char('i') => self.open_import_bundle_form(),
                KeyCode::Char('r') => self.open_backup_wipe_form(),
                KeyCode::Char('c') => match self.backup_db() {
                    Ok(Some(p)) => {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("respaldo").to_string();
                        self.toast(format!("Respaldo creado: {name}"), ToastKind::Ok);
                    }
                    Ok(None) => self.toast("Respaldo creado", ToastKind::Ok),
                    Err(e) => self.toast(format!("Error al respaldar: {e}"), ToastKind::Err),
                },
                KeyCode::Char('p') => {
                    let n = self.purge_photos_internal(&Utc::now().to_rfc3339());
                    self.toast(format!("Fotos antiguas eliminadas: {n}"), ToastKind::Info);
                }
                _ => {}
            },
            Screen::Photos => {
                if key.code == KeyCode::Enter {
                    self.photo_input_focus = true;
                }
            }
            Screen::Import => {
                if key.code == KeyCode::Enter {
                    self.import_input_focus = true;
                }
            }
        }
        // Nudge the read-only form module so its helper is used from one place.
        let _ = Form::normalize_focus;
    }

    pub fn on_mouse(&mut self, ev: MouseEvent) {
        if self.overlay.is_some() {
            return;
        }
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if ev.row == 1 {
                    if let Some((_, _, _, screen)) = self.tab_hits.iter().find(|(y, x0, x1, _)| *y == ev.row && ev.column >= *x0 && ev.column <= *x1) {
                        self.set_screen(*screen);
                        return;
                    }
                }
                if matches!(self.screen, Screen::Dashboard | Screen::Charts | Screen::History | Screen::Meters | Screen::Costs) {
                    if let Some((_, _, _, kind, group)) = self.group_hits.iter().find(|(y, x0, x1, _, _)| *y == ev.row && ev.column >= *x0 && ev.column <= *x1).cloned() {
                        self.select_group(kind, group);
                        self.set_screen(Screen::Dashboard);
                        return;
                    }
                    if let Some((_, _, _, id)) = self.meter_hits.iter().find(|(y, x0, x1, _)| *y == ev.row && ev.column >= *x0 && ev.column <= *x1) {
                        self.dashboard_group_view = false;
                        self.set_meter(*id);
                        if self.screen == Screen::Meters {
                            self.meters_focus_meters = true;
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp => match self.screen {
                Screen::Dashboard | Screen::Costs => self.cycle_meter(-1),
                Screen::Charts => self.chart_offset = (self.chart_offset - 1).max(0),
                Screen::History => {
                    if self.history_sheet {
                        self.sheet_row = self.sheet_row.saturating_sub(1);
                    } else {
                        self.history_sel = self.history_sel.saturating_sub(1);
                    }
                }
                Screen::Meters => {
                    if self.meters_focus_meters {
                        self.cycle_meter(-1);
                    } else {
                        self.registers_sel = self.registers_sel.saturating_sub(1);
                    }
                }
                Screen::Targets => self.target_sel = self.target_sel.saturating_sub(1),
                _ => {}
            },
            MouseEventKind::ScrollDown => match self.screen {
                Screen::Dashboard | Screen::Costs => self.cycle_meter(1),
                Screen::Charts => self.chart_offset = self.chart_offset.saturating_add(1).min(1200),
                Screen::History => {
                    if self.history_sheet {
                        let rows = self.sheet_readings().map(|(_, _, r)| r.len() + 1).unwrap_or(1);
                        self.sheet_row = (self.sheet_row + 1).min(rows - 1);
                    } else {
                        self.history_sel = self.history_sel.saturating_add(1);
                    }
                }
                Screen::Meters => {
                    if self.meters_focus_meters {
                        self.cycle_meter(1);
                    } else {
                        let n = self.registers_of_selected().len();
                        if n > 0 {
                            self.registers_sel = (self.registers_sel + 1).min(n - 1);
                        }
                    }
                }
                Screen::Targets => self.target_sel = self.target_sel.saturating_add(1),
                _ => {}
            },
            _ => {}
        }
    }

    // ------------------------------------------------------------ photo/import input screens

    fn blur_inputs(&mut self) {
        self.photo_input_focus = false;
        self.import_input_focus = false;
    }

    fn set_screen(&mut self, screen: Screen) {
        self.screen = screen;
        self.history_sel = 0;
        self.meters_focus_meters = true;
        self.blur_inputs();
    }

    fn handle_photos_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.photo_input_focus = false;
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                // Alt+Enter adds another path line without starting the batch yet.
                self.photo_input.push('\n');
            }
            KeyCode::Enter => self.start_photo_batch(),
            KeyCode::Backspace => {
                self.photo_input.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.photo_input.clear(),
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.photo_input.push(c);
            }
            _ => {}
        }
    }

    fn handle_import_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.import_input_focus = false;
            }
            KeyCode::Enter => self.preview_import(),
            KeyCode::Backspace => {
                self.import_input.pop();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => self.import_input.clear(),
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.import_input.push(c);
            }
            _ => {}
        }
    }

    fn preview_import(&mut self) {
        let path = self.import_input.trim().trim_matches('"').trim_matches('\'').to_string();
        if path.is_empty() {
            self.toast("Escribe o arrastra la ruta de un CSV/Excel", ToastKind::Warn);
            return;
        }
        match import_file(&self.db, Path::new(&path), None, true) {
            Ok(report) => {
                self.import_input_focus = false;
                self.overlay = Some(Overlay::ImportConfirm { path, report });
            }
            Err(e) => self.toast(format!("No se pudo leer el archivo: {e}"), ToastKind::Err),
        }
    }

    /// Start a photo batch from the paths in `photo_input` (files, multiple lines, or folders).
    fn start_photo_batch(&mut self) {
        let input = self.photo_input.clone();
        if input.trim().is_empty() {
            self.toast("Arrastra una o varias fotos (o una carpeta) y pulsa Enter", ToastKind::Warn);
            return;
        }
        let (paths, warnings) = collect_batch_paths(&input);
        if paths.is_empty() {
            self.toast(
                format!("No se encontraron fotos válidas en la entrada{}", warnings.first().map(|w| format!(" ({w})")).unwrap_or_default()),
                ToastKind::Err,
            );
            return;
        }
        let n = paths.len();
        self.batch = Some(BatchState {
            paths,
            stage: BatchStage::Assign,
            index: 0,
            assigned_meter_ids: vec![None; n],
            rotations: vec![0; n],
            saved: 0,
        });
        self.photo_input.clear();
        self.photo_input_focus = false;
        self.overlay = None;
        self.pending_ocr = Some(PendingOcr::Assign);
    }

    pub fn has_pending_ocr(&self) -> bool {
        self.pending_ocr.is_some()
    }

    /// Run the scheduled OCR job. Called once by the event loop after drawing the busy overlay.
    pub fn run_pending_ocr(&mut self) {
        let Some(task) = self.pending_ocr.take() else { return };
        match task {
            PendingOcr::Assign => self.begin_batch_assignment(),
            PendingOcr::Verify => self.begin_batch_verification(),
        }
    }

    /// OCR the serial/label of the current batch photo and open the assignment step.
    fn begin_batch_assignment(&mut self) {
        let Some(batch) = self.batch.as_ref() else { return };
        if batch.index >= batch.paths.len() {
            self.pending_ocr = Some(PendingOcr::Verify);
            return;
        }
        let index = batch.index;
        let total = batch.paths.len();
        let path = batch.paths[index].clone();
        let meters = self.meters();
        // Like Android, an empty database is allowed here: unmatched photos can create the
        // first (or next) meter from the detected serial without cancelling the batch.
        // Screen orientations 0/90/180/270 with a quick label pass. If the upright photo
        // yields a confident serial match, stop right away; otherwise rotate until it does.
        let mut scans: Vec<(u32, String)> = Vec::new();
        let mut scan_error: Option<String> = None;
        for rotation in [0u32, 90, 180, 270] {
            match ocr::ocr_serial_text_at(Path::new(&path), rotation, true) {
                Ok(text) => {
                    let quick_match = match_serial_text(&text, &meters);
                    scans.push((rotation, text));
                    if quick_match.confident_meter_id.is_some() {
                        break;
                    }
                }
                Err(e) => {
                    scan_error = Some(e.to_string());
                    break;
                }
            }
        }
        let (rotation, serial_text, serial_error) = if scans.is_empty() {
            (0u32, String::new(), scan_error)
        } else {
            let (quick_rot, quick_res, quick_text) = {
                let (r, res, _) = choose_serial_rotation(&scans, &meters);
                let text = scans.iter().find(|(x, _)| *x == r).map(|(_, t)| t.clone()).unwrap_or_default();
                (r, res, text)
            };
            let has_match_evidence = quick_res.confident_meter_id.is_some() || !quick_res.guesses.is_empty();
            if has_match_evidence {
                // Full multi-variant label pass at the chosen orientation (fallback to quick text).
                let full_text = ocr::ocr_serial_text_at(Path::new(&path), quick_rot, false).unwrap_or(quick_text);
                (quick_rot, full_text, None)
            } else {
                // Unmatched photo (new meter, like Android's "Crear medidor nuevo con esta
                // serie"): quick OCR can miss the printed serial on the upright image and pick
                // a rotated noise orientation. Try full passes, starting with the quick pick
                // then upright and the remaining rotations, stopping at a confident match or
                // a plausible printed CFE serial candidate, and pick the best full-pass result.
                let mut order = vec![quick_rot];
                for r in [0u32, 90, 180, 270] {
                    if !order.contains(&r) {
                        order.push(r);
                    }
                }
                let mut full_scans: Vec<(u32, String)> = Vec::new();
                for r in order {
                    match ocr::ocr_serial_text_at(Path::new(&path), r, false) {
                        Ok(text) => {
                            let res = match_serial_text(&text, &meters);
                            let cfe_candidate = suggest_serial_from_text(&text)
                                .first()
                                .map(|x| x.starts_with("CFE "))
                                .unwrap_or(false);
                            full_scans.push((r, text));
                            if res.confident_meter_id.is_some() {
                                break;
                            }
                            if cfe_candidate && res.guesses.is_empty() {
                                break;
                            }
                        }
                        Err(_) => {}
                    }
                }
                if full_scans.is_empty() {
                    (quick_rot, quick_text, None)
                } else {
                    let (rot, _, _) = choose_serial_rotation(&full_scans, &meters);
                    let text = full_scans.iter().find(|(x, _)| *x == rot).map(|(_, t)| t.clone()).unwrap_or_default();
                    (rot, text, None)
                }
            }
        };
        let result = match_serial_text(&serial_text, &meters);
        if let Some(batch) = self.batch.as_mut() {
            if index < batch.rotations.len() {
                batch.rotations[index] = rotation;
            }
        }
        let auto_meter_id = result.confident_meter_id;
        let fallback_idx = if meters.is_empty() {
            0
        } else {
            self.selected_meter()
                .and_then(|sm| meters.iter().position(|m| m.id == sm.id))
                .unwrap_or(0)
                .min(meters.len() - 1)
        };
        let meter_idx = auto_meter_id
            .and_then(|id| meters.iter().position(|m| m.id == id))
            .unwrap_or(fallback_idx);
        let numbers = ocr::scan_numbers_at(Path::new(&path), rotation).unwrap_or_default();
        let number_sel = if numbers.is_empty() {
            0
        } else {
            numbers
                .iter()
                .position(|n| {
                    let nr = match_serial_text(&n.text, &meters);
                    if let Some(id) = result.confident_meter_id {
                        nr.confident_meter_id == Some(id)
                    } else if let Some(g) = result.best() {
                        nr.guesses.first().map(|x| x.meter_id) == Some(g.meter_id)
                            || normalize_serial(&n.text).contains(&normalize_serial(&g.matched_text))
                    } else {
                        false
                    }
                })
                .unwrap_or(0)
        };
        let preview = ocr::photo_preview(Path::new(&path), rotation, 96, 128);
        self.overlay = Some(Overlay::Assign(AssignConfirm {
            batch_index: index,
            total,
            path,
            serial_text,
            serial_error,
            rotation,
            result,
            meter_idx,
            auto_meter_id,
            numbers,
            number_sel,
            preview,
        }));
    }

    fn handle_assign_key(&mut self, key: KeyEvent) {
        let Some(Overlay::Assign(mut ac)) = self.overlay.take() else { return };
        match key.code {
            KeyCode::Esc => {
                self.batch = None;
                self.photo_input.clear();
                self.toast("Lote cancelado; no se guardó ninguna foto", ToastKind::Info);
                return;
            }
            KeyCode::Char('o') | KeyCode::Char('O') => {
                open_in_viewer(&ac.path);
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.open_new_meter_from_assign(ac);
                return;
            }
            KeyCode::Enter => {
                let meters = self.meters();
                let Some(m) = meters.get(ac.meter_idx) else {
                    self.toast("Sin medidores: pulsa n para crear uno nuevo con esta serie", ToastKind::Warn);
                    self.overlay = Some(Overlay::Assign(ac));
                    return;
                };
                let meter_id = m.id;
                let Some(mut batch) = self.batch.take() else { return };
                if ac.batch_index < batch.assigned_meter_ids.len() {
                    batch.assigned_meter_ids[ac.batch_index] = Some(meter_id);
                }
                batch.index = ac.batch_index + 1;
                if batch.index < batch.paths.len() {
                    batch.stage = BatchStage::Assign;
                    self.batch = Some(batch);
                    self.overlay = None;
                    self.pending_ocr = Some(PendingOcr::Assign);
                } else {
                    batch.stage = BatchStage::Verify;
                    batch.index = 0;
                    self.batch = Some(batch);
                    self.overlay = None;
                    self.pending_ocr = Some(PendingOcr::Verify);
                }
                return;
            }
            KeyCode::Tab | KeyCode::Char('s') => {
                if !ac.numbers.is_empty() {
                    ac.number_sel = (ac.number_sel + 1) % ac.numbers.len();
                    self.apply_assign_serial_number(&mut ac);
                }
                self.overlay = Some(Overlay::Assign(ac));
            }
            KeyCode::BackTab | KeyCode::Char('S') => {
                if !ac.numbers.is_empty() {
                    ac.number_sel = (ac.number_sel + ac.numbers.len() - 1) % ac.numbers.len();
                    self.apply_assign_serial_number(&mut ac);
                }
                self.overlay = Some(Overlay::Assign(ac));
            }
            KeyCode::Left | KeyCode::Up | KeyCode::Char('h') | KeyCode::Char('k') => {
                let n = self.meters().len();
                if n > 0 {
                    ac.meter_idx = (ac.meter_idx + n - 1) % n;
                }
                self.overlay = Some(Overlay::Assign(ac));
            }
            KeyCode::Right | KeyCode::Down | KeyCode::Char('l') | KeyCode::Char('j') => {
                let n = self.meters().len();
                if n > 0 {
                    ac.meter_idx = (ac.meter_idx + 1) % n;
                }
                self.overlay = Some(Overlay::Assign(ac));
            }
            _ => {
                self.overlay = Some(Overlay::Assign(ac));
            }
        }
    }

    fn apply_assign_serial_number(&self, ac: &mut AssignConfirm) {
        let Some(n) = ac.numbers.get(ac.number_sel) else { return };
        let meters = self.meters();
        ac.serial_text = n.text.clone();
        ac.serial_error = None;
        ac.result = match_serial_text(&ac.serial_text, &meters);
        ac.auto_meter_id = ac.result.confident_meter_id;
        if let Some(id) = ac.auto_meter_id {
            if let Some(pos) = meters.iter().position(|m| m.id == id) {
                ac.meter_idx = pos;
            }
        }
    }

    /// Open the standard form preconfigured to create a new meter from the serial/context of the
    /// current batch photo. `pending_assign` keeps the assignment dialog so cancelling returns to
    /// it, and the serial suggestion is prefilled from the CFE label / OCR tokens.
    fn open_new_meter_from_assign(&mut self, ac: AssignConfirm) {
        let suggestions = suggest_serial_from_text(&ac.serial_text);
        let candidate = suggestions.first().cloned().unwrap_or_default();
        // Numeric-only 8+ digit candidate defaults to water/mechanical; CFE-style defaults to
        // electricity/digital. Everything stays editable in the form.
        let water_guess = !candidate.is_empty()
            && candidate.chars().all(|c| c.is_ascii_digit())
            && candidate.len() >= 8;
        let kind_idx = if water_guess { 1 } else { 0 };
        let type_idx = if water_guess { 3 } else { 0 };
        let dec_idx = if water_guess { 3 } else { 0 };
        let name = if candidate.is_empty() { String::new() } else { candidate.clone() };
        let serial = candidate.clone();
        let title = format!("Nuevo medidor desde la foto {}/{}", ac.batch_index + 1, ac.total);
        let guessed_kind = if kind_idx == 1 { MeterKind::Water } else { MeterKind::Electricity };
        let (group_opts, group_idx) = self.group_options(guessed_kind, None);
        let group_refs: Vec<&str> = group_opts.iter().map(|s| s.as_str()).collect();
        let hint_serial = if serial.is_empty() {
            "Serie impresa del medidor (se recomienda capturarla; CFE es opcional)"
        } else {
            "Serie detectada por OCR; revísala/corrígela antes de crear"
        };
        let form = Form {
            title,
            fields: vec![
                Field::text("Nombre", &name, "Nombre visible (ej. CFE ABC123)"),
                Field::select("Tipo", &["Electricidad", "Agua"], kind_idx, "Electricidad = kWh, Agua = m³"),
                Field::text("Serie", &serial, hint_serial),
                Field::select("Medidor", &["digital", "bidirectional", "analog", "mechanical"], type_idx, "Tipo de medidor"),
                Field::select("Decimales", &["0", "1", "2", "3"], dec_idx, "Decimales al mostrar la lectura"),
                Field::select("Grupo", &group_refs, group_idx, "Grupo / ubicación del medidor"),
                Field::text("Notas", "Creado desde lote de fotos", "Opcional"),
            ],
            focus: 0,
            action: FormAction::AddMeterFromBatch { batch_index: ac.batch_index },
            error: None,
        };
        self.pending_assign = Some(ac);
        self.overlay = Some(Overlay::Form(form));
    }

    /// Build the reading confirmation for the current batch photo (assigned meter preselected).
    fn begin_batch_verification(&mut self) {
        let Some(batch) = self.batch.as_ref() else { return };
        if batch.index >= batch.paths.len() {
            self.batch = None;
            return;
        }
        let index = batch.index;
        let total = batch.paths.len();
        let path = batch.paths[index].clone();
        let assigned_id = batch.assigned_meter_ids.get(index).copied().flatten();
        let rotation = batch.rotations.get(index).copied().unwrap_or(0);
        let meters = self.meters();
        if meters.is_empty() {
            self.batch = None;
            self.toast("No hay medidores", ToastKind::Err);
            return;
        }
        let meter_idx = assigned_id
            .and_then(|id| meters.iter().position(|m| m.id == id))
            .unwrap_or_else(|| {
                self.selected_meter()
                    .and_then(|sm| meters.iter().position(|m| m.id == sm.id))
                    .unwrap_or(0)
                    .min(meters.len() - 1)
            });
        let ocr = match ocr::ocr_photo_rotated(Path::new(&path), rotation) {
            Ok(r) => r,
            Err(e) => {
                self.toast(format!("OCR de lectura no disponible ({}); captura el valor manualmente", e), ToastKind::Warn);
                OcrResult::default()
            }
        };
        let numbers = ocr::scan_numbers_at(Path::new(&path), rotation).unwrap_or_default();
        let assigned_bidir = meters.get(meter_idx).map(|m| m.meter_type == "bidirectional").unwrap_or(false);
        let bidir_code = if assigned_bidir {
            ocr::detect_bidir_code_at(Path::new(&path), rotation)
        } else {
            None
        };
        let preview = ocr::photo_preview(Path::new(&path), rotation, 96, 128);
        if let Some(pc) = self.make_photo_confirm(path, ocr, numbers, bidir_code, preview, meter_idx, None, Some((index + 1, total))) {
            self.overlay = Some(Overlay::Photo(pc));
        } else {
            self.batch = None;
            self.toast("El medidor asignado no tiene registros", ToastKind::Err);
        }
    }

    /// Construct the reading-confirmation modal for `path`. The meter is preselected (assigned
    /// batch meter or the current meter) and the human can still change meter/register/date/value.
    fn make_photo_confirm(
        &self,
        path: String,
        ocr: OcrResult,
        numbers: Vec<ScanNumber>,
        bidir_code: Option<String>,
        preview: Option<ImagePreview>,
        meter_idx: usize,
        register_id: Option<i64>,
        batch_progress: Option<(usize, usize)>,
    ) -> Option<PhotoConfirm> {
        let meters = self.meters();
        let meter = meters.get(meter_idx)?;
        let registers = self.db.list_registers(meter.id).unwrap_or_default();
        if registers.is_empty() {
            return None;
        }
        let default_register_idx = registers
            .iter()
            .position(|r| r.enabled && r.role == RegisterRole::Consumption)
            .unwrap_or(0);
        let mapped_role = if meter.meter_type == "bidirectional" {
            bidir_code
                .as_deref()
                .and_then(ocr::bidir_register_role)
                .and_then(RegisterRole::parse)
        } else {
            None
        };
        let register_idx = register_id
            .and_then(|id| registers.iter().position(|r| r.id == id))
            .unwrap_or_else(|| {
                mapped_role
                    .and_then(|role| registers.iter().position(|r| r.enabled && r.role == role))
                    .unwrap_or(default_register_idx)
            });
        let filename = Path::new(&path).file_name().and_then(|s| s.to_str()).unwrap_or("");
        let date = ocr::photo_taken_date(Path::new(&path))
            .or_else(|| date_from_filename(filename))
            .unwrap_or(self.today);
        let number_sel = ocr
            .top()
            .and_then(|c| numbers.iter().position(|n| n.digits == c.digits))
            .unwrap_or(0);
        let mut pc = PhotoConfirm {
            path,
            ocr,
            meter_idx: meter_idx.min(meters.len().saturating_sub(1)),
            registers,
            register_idx,
            date: date.format("%Y-%m-%d").to_string(),
            value: String::new(),
            note: String::new(),
            focus: 0,
            value_touched: false,
            top_candidates: Vec::new(),
            numbers,
            number_sel,
            bidir_code,
            preview,
            error: None,
            batch_progress,
        };
        self.recompute_photo_candidates(&mut pc, true);
        Some(pc)
    }

    /// Re-rank OCR candidates for the selected meter/register/date. When `auto_fill` is true and
    /// the user has not typed a value, prefill the best valid candidate (never for analog meters).
    fn recompute_photo_candidates(&self, pc: &mut PhotoConfirm, auto_fill: bool) {
        let meters = self.meters();
        let Some(meter) = meters.get(pc.meter_idx) else { return };
        let reg = pc.registers.get(pc.register_idx);
        let date = parse_date(&pc.date).unwrap_or(self.today);
        let expected = expected_digits(meter);
        let (prev, days) = match reg {
            Some(r) => {
                let rd = self.db.list_readings(r.id).unwrap_or_default();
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
        let mut ranked: Vec<OcrCandidate> = pc.ocr.candidates.clone();
        ranked.sort_by(|a, b| {
            adjusted_score(b, expected, prev, days)
                .partial_cmp(&adjusted_score(a, expected, prev, days))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        pc.top_candidates = ranked
            .into_iter()
            .take(4)
            .map(|c| {
                let ok = candidate_is_valid(&c, prev, days);
                (c, ok)
            })
            .collect();
        if auto_fill && !pc.value_touched {
            if meter.meter_type == "analog" {
                pc.value.clear();
            } else if let Some(best) = best_valid_candidate(&pc.ocr, expected, prev, days) {
                // Only prefill when a previous reading exists to validate against. For a first
                // reading we show the OCR proposals for reference but never prefill a guess.
                if prev.is_some() {
                    pc.value = best.digits.clone();
                } else {
                    pc.value.clear();
                }
            } else {
                pc.value.clear();
            }
        }
    }

    fn handle_photo_key(&mut self, key: KeyEvent) {
        let Some(Overlay::Photo(mut pc)) = self.overlay.take() else { return };
        match key.code {
            KeyCode::Esc => {
                if let Some(batch) = self.batch.take() {
                    if batch.stage == BatchStage::Verify {
                        self.toast(
                            format!("Lote detenido: {} de {} lectura(s) guardadas; el resto se canceló", batch.saved, batch.paths.len()),
                            ToastKind::Warn,
                        );
                    } else {
                        self.toast("Lote cancelado; no se guardó ninguna foto", ToastKind::Info);
                    }
                    self.photo_input.clear();
                }
                return;
            }
            KeyCode::Char('o') | KeyCode::Char('O') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                open_in_viewer(&pc.path);
                self.overlay = Some(Overlay::Photo(pc));
                return;
            }
            KeyCode::Enter => {
                match self.confirm_photo(&pc) {
                    Ok(msg) => {
                        self.after_photo_saved(msg);
                        return;
                    }
                    Err(e) => {
                        pc.error = Some(e.to_string());
                        self.overlay = Some(Overlay::Photo(pc));
                        return;
                    }
                }
            }
            KeyCode::Tab | KeyCode::Down => {
                let was_date = pc.focus == 2;
                pc.focus = (pc.focus + 1) % 6;
                if was_date {
                    self.recompute_photo_candidates(&mut pc, true);
                }
            }
            KeyCode::BackTab | KeyCode::Up => {
                let was_date = pc.focus == 2;
                pc.focus = (pc.focus + 5) % 6;
                if was_date {
                    self.recompute_photo_candidates(&mut pc, true);
                }
            }
            KeyCode::Left => match pc.focus {
                0 => {
                    let n = self.meters().len();
                    if n > 0 {
                        pc.meter_idx = (pc.meter_idx + n - 1) % n;
                        self.photo_switch_meter(&mut pc);
                    }
                }
                1 => {
                    let n = pc.registers.len();
                    if n > 0 {
                        pc.register_idx = (pc.register_idx + n - 1) % n;
                        self.recompute_photo_candidates(&mut pc, true);
                    }
                }
                5 => Self::cycle_photo_number(&mut pc, -1),
                _ => {}
            },
            KeyCode::Right => match pc.focus {
                0 => {
                    let n = self.meters().len();
                    if n > 0 {
                        pc.meter_idx = (pc.meter_idx + 1) % n;
                        self.photo_switch_meter(&mut pc);
                    }
                }
                1 => {
                    let n = pc.registers.len();
                    if n > 0 {
                        pc.register_idx = (pc.register_idx + 1) % n;
                        self.recompute_photo_candidates(&mut pc, true);
                    }
                }
                5 => Self::cycle_photo_number(&mut pc, 1),
                _ => {}
            },
            KeyCode::Backspace => self.photo_backspace_in(&mut pc),
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => match pc.focus {
                2 => pc.date.clear(),
                3 => {
                    pc.value.clear();
                    pc.value_touched = true;
                }
                4 => pc.note.clear(),
                _ => {}
            },
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) => {
                match pc.focus {
                    2 => pc.date.push(c),
                    3 => {
                        pc.value.push(c);
                        pc.value_touched = true;
                    }
                    4 => pc.note.push(c),
                    _ => {}
                }
            }
            _ => {}
        }
        self.overlay = Some(Overlay::Photo(pc));
    }

    fn cycle_photo_number(pc: &mut PhotoConfirm, delta: isize) {
        if pc.numbers.is_empty() {
            return;
        }
        let n = pc.numbers.len() as isize;
        pc.number_sel = ((pc.number_sel as isize + delta).rem_euclid(n)) as usize;
        if let Some(sn) = pc.numbers.get(pc.number_sel) {
            pc.value = sn.value_text.clone();
            pc.value_touched = true;
            pc.error = None;
        }
    }

    fn photo_switch_meter(&self, pc: &mut PhotoConfirm) {
        let meters = self.meters();
        if let Some(m) = meters.get(pc.meter_idx) {
            pc.registers = self.db.list_registers(m.id).unwrap_or_default();
            let default_idx = pc
                .registers
                .iter()
                .position(|r| r.enabled && r.role == RegisterRole::Consumption)
                .unwrap_or(0);
            let mapped_role = if m.meter_type == "bidirectional" {
                pc.bidir_code
                    .as_deref()
                    .and_then(ocr::bidir_register_role)
                    .and_then(RegisterRole::parse)
            } else {
                None
            };
            pc.register_idx = mapped_role
                .and_then(|role| pc.registers.iter().position(|r| r.enabled && r.role == role))
                .unwrap_or(default_idx);
            pc.value_touched = false;
            self.recompute_photo_candidates(pc, true);
        }
    }

    fn photo_backspace_in(&self, pc: &mut PhotoConfirm) {
        match pc.focus {
            2 => {
                pc.date.pop();
            }
            3 => {
                pc.value.pop();
                pc.value_touched = true;
            }
            4 => {
                pc.note.pop();
            }
            _ => {}
        }
    }

    /// Called after a reading (single or batch) was saved. Advances the batch if one is active.
    fn after_photo_saved(&mut self, msg: String) {
        let Some(mut batch) = self.batch.take() else {
            self.toast(msg, ToastKind::Ok);
            return;
        };
        if batch.stage != BatchStage::Verify {
            self.batch = Some(batch);
            self.toast(msg, ToastKind::Ok);
            return;
        }
        batch.saved += 1;
        batch.index += 1;
        if batch.index < batch.paths.len() {
            self.batch = Some(batch);
            self.overlay = None;
            self.pending_ocr = Some(PendingOcr::Verify);
        } else {
            let (saved, total) = (batch.saved, batch.paths.len());
            self.photo_input.clear();
            self.toast(format!("Lote completado: {saved}/{total} lectura(s) guardadas y verificadas"), ToastKind::Ok);
        }
    }

    fn confirm_photo(&mut self, pc: &PhotoConfirm) -> anyhow::Result<String> {
        let meters = self.meters();
        let meter = meters.get(pc.meter_idx).ok_or_else(|| anyhow::anyhow!("medidor inválido"))?;
        let reg = pc.registers.get(pc.register_idx).ok_or_else(|| anyhow::anyhow!("registro inválido"))?;
        let date = parse_date(&pc.date).ok_or_else(|| anyhow::anyhow!("fecha inválida (usa AAAA-MM-DD)"))?;
        if date > self.today + Duration::days(1) {
            return Err(anyhow::anyhow!("la fecha está en el futuro"));
        }
        let value = parse_user_value(&pc.value).ok_or_else(|| anyhow::anyhow!("valor inválido: escribe la lectura del medidor"))?;
        if value < 0.0 {
            return Err(anyhow::anyhow!("el valor no puede ser negativo"));
        }
        let src = Path::new(&pc.path);
        if !src.exists() {
            return Err(anyhow::anyhow!("la foto ya no existe en esa ruta"));
        }
        let sha = seed::sha256_file(src)?;
        let ext = src.extension().and_then(|s| s.to_str()).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "jpg".into());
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
        let top_value = pc.ocr.top().map(|c| c.value);
        let ocr_text = pc.ocr.top().map(|c| c.digits.clone());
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
            reg.id,
            date,
            value,
            ReadingSource::Photo,
            top_value,
            Some(photo_id),
            if pc.note.trim().is_empty() { None } else { Some(pc.note.trim()) },
        )?;
        self.db.attach_photo_to_reading(photo_id, meter.id, reading_id)?;
        let _ = self.mirror_photos_to_backup();
        self.backup_after_change();
        let _ = self.purge_photos_internal(&Utc::now().to_rfc3339());
        self.set_meter(meter.id);
        Ok(format!(
            "Lectura guardada: {} = {} el {} (foto conservada 90 días)",
            reg.name,
            fmt_num(value, 3),
            date.format("%d %b %Y")
        ))
    }

    // ------------------------------------------------------------ overlay handling

    fn close_overlay(&mut self) {
        self.overlay = None;
    }

    fn handle_overlay_key(&mut self, key: KeyEvent) {
        let Some(overlay) = self.overlay.take() else { return };
        match overlay {
            Overlay::Help | Overlay::Message { .. } => {
                self.close_overlay();
            }
            Overlay::Confirm { action, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    self.execute_confirm(action);
                }
                _ => self.close_overlay(),
            },
            Overlay::ImportConfirm { path, report } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    match import_file(&self.db, Path::new(&path), None, false) {
                        Ok(rep) => {
                            self.backup_after_change();
                            self.import_input.clear();
                            if let Some(first) = self.meters().first() {
                                if self.selected_meter_id.is_none() {
                                    self.set_meter(first.id);
                                }
                            }
                            self.toast(format!("Importado: {}", rep.summary()), ToastKind::Ok);
                        }
                        Err(e) => self.toast(format!("Error al importar: {e}"), ToastKind::Err),
                    }
                }
                _ => {
                    // Esc/n cancels; any other key leaves the preview open.
                    if !matches!(key.code, KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N')) {
                        self.overlay = Some(Overlay::ImportConfirm { path, report });
                    }
                }
            },
            Overlay::BundleConfirm { path, report } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    match import_bundle(&self.db, &self.paths.data_dir, Path::new(&path), false) {
                        Ok(rep) => {
                            let _ = self.mirror_photos_to_backup();
                            self.backup_after_change();
                            if let Some(first) = self.meters().first() {
                                self.set_meter(first.id);
                            }
                            self.toast(format!("Paquete importado: {}", rep.summary()), ToastKind::Ok);
                        }
                        Err(e) => self.toast(format!("Error al importar el paquete: {e}"), ToastKind::Err),
                    }
                    let _ = report;
                }
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {}
                _ => {
                    self.overlay = Some(Overlay::BundleConfirm { path, report });
                }
            },
            Overlay::Photo(pc) => {
                self.overlay = Some(Overlay::Photo(pc));
                self.handle_photo_key(key);
            }
            Overlay::Assign(ac) => {
                self.overlay = Some(Overlay::Assign(ac));
                self.handle_assign_key(key);
            }
            Overlay::Groups => self.handle_groups_overlay_key(key),
            Overlay::Form(mut form) => match key.code {
                KeyCode::Esc => {
                    if matches!(form.action, FormAction::AddGroup { .. } | FormAction::RenameGroup { .. }) {
                        self.overlay = Some(Overlay::Groups);
                    } else if let Some(ac) = self.pending_assign.take() {
                        self.overlay = Some(Overlay::Assign(ac));
                    } else {
                        self.close_overlay();
                    }
                }
                KeyCode::Enter => {
                    self.submit_form(form);
                }
                KeyCode::Tab | KeyCode::Down => {
                    form.move_focus(1);
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::BackTab | KeyCode::Up => {
                    form.move_focus(-1);
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Left => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if let Some(opts) = &f.options {
                            if !opts.is_empty() {
                                f.selected = (f.selected + opts.len() - 1) % opts.len();
                            }
                        } else if !f.readonly {
                            f.cursor = f.cursor.saturating_sub(1);
                        }
                    }
                    if form.focus == 1 {
                        self.refresh_form_group_options(&mut form);
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Right => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if let Some(opts) = &f.options {
                            if !opts.is_empty() {
                                f.selected = (f.selected + 1) % opts.len();
                            }
                        } else if !f.readonly {
                            f.cursor = (f.cursor + 1).min(f.len_chars());
                        }
                    }
                    if form.focus == 1 {
                        self.refresh_form_group_options(&mut form);
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Home => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() {
                            f.cursor = 0;
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::End => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() {
                            f.cursor = f.len_chars();
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Backspace => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() && !f.readonly && f.cursor > 0 {
                            let mut chars: Vec<char> = f.value.chars().collect();
                            let pos = f.cursor.min(chars.len());
                            if pos > 0 {
                                chars.remove(pos - 1);
                                f.cursor = pos - 1;
                                f.value = chars.into_iter().collect();
                            }
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Delete => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() && !f.readonly {
                            let mut chars: Vec<char> = f.value.chars().collect();
                            let pos = f.cursor.min(chars.len());
                            if pos < chars.len() {
                                chars.remove(pos);
                                f.value = chars.into_iter().collect();
                            }
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() && !f.readonly {
                            f.value.clear();
                            f.cursor = 0;
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) => {
                    if let Some(f) = form.fields.get_mut(form.focus) {
                        if !f.is_select() && !f.readonly {
                            f.insert_text(&c.to_string());
                        }
                    }
                    self.overlay = Some(Overlay::Form(form));
                }
                _ => {
                    self.overlay = Some(Overlay::Form(form));
                }
            },
        }
    }

    fn execute_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::DeleteGroup { kind, name } => {
                match self.db.delete_group(kind, &name) {
                    Ok(groups) => {
                        self.backup_after_change();
                        self.group_manage_kind = kind;
                        self.group_sel = self.group_sel.min(groups.len().saturating_sub(1));
                        if self.group_kind == kind
                            && self.group_filter.as_deref().map(|g| !g.is_empty() && g.eq_ignore_ascii_case(&name)).unwrap_or(false)
                        {
                            self.group_filter = None;
                        }
                        self.toast(format!("Grupo '{}' eliminado", name), ToastKind::Ok);
                    }
                    Err(e) => self.toast(format!("Error al borrar grupo: {e}"), ToastKind::Err),
                }
                self.close_overlay();
                return;
            }
            ConfirmAction::DeleteReading { id, .. } => {
                if let Err(e) = self.db.delete_reading(id) {
                    self.toast(format!("Error al borrar: {e}"), ToastKind::Err);
                } else {
                    self.backup_after_change();
                    self.history_sel = self.history_sel.saturating_sub(1);
                    let rows = self.sheet_readings().map(|(_, _, r)| r.len()).unwrap_or(0);
                    self.sheet_row = self.sheet_row.min(rows);
                    self.toast("Lectura eliminada", ToastKind::Ok);
                }
            }
            ConfirmAction::DeleteMeter { id, .. } => {
                if let Err(e) = self.db.delete_meter(id) {
                    self.toast(format!("Error al borrar: {e}"), ToastKind::Err);
                } else {
                    self.backup_after_change();
                    self.selected_meter_id = None;
                    if let Some(first) = self.meters().first() {
                        self.set_meter(first.id);
                    }
                    self.toast("Medidor eliminado", ToastKind::Ok);
                }
            }
            ConfirmAction::DeleteRegister { id, .. } => {
                if let Err(e) = self.db.delete_register(id) {
                    self.toast(format!("Error al borrar: {e}"), ToastKind::Err);
                } else {
                    self.backup_after_change();
                    self.registers_sel = 0;
                    self.register_idx = 0;
                    self.toast("Registro eliminado", ToastKind::Ok);
                }
            }
            ConfirmAction::DeleteTarget { id, .. } => {
                if let Err(e) = self.db.delete_target(id) {
                    self.toast(format!("Error al borrar: {e}"), ToastKind::Err);
                } else {
                    self.backup_after_change();
                    self.target_sel = self.target_sel.saturating_sub(1);
                    self.toast("Meta eliminada", ToastKind::Ok);
                }
            }
        }
        self.close_overlay();
    }

    // ------------------------------------------------------------ form builders

    fn open_add_reading_form(&mut self) {
        let Some(meter) = self.selected_meter() else {
            self.toast("Primero crea un medidor", ToastKind::Warn);
            return;
        };
        let regs = self.db.list_registers(meter.id).unwrap_or_default();
        if regs.is_empty() {
            self.toast("El medidor no tiene registros", ToastKind::Warn);
            return;
        }
        let labels: Vec<String> = regs.iter().map(|r| r.name.clone()).collect();
        let label_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let form = Form {
            title: format!("Nueva lectura · {}", meter.name),
            fields: vec![
                Field::select("Registro", &label_refs, self.register_idx.min(regs.len() - 1), "Registro que se va a leer"),
                Field::text("Fecha", &self.today.format("%Y-%m-%d").to_string(), "AAAA-MM-DD (una lectura por día)"),
                Field::text("Valor", "", "Lectura acumulativa del medidor (kWh o m³)"),
                Field::text("Nota", "", "Opcional"),
            ],
            focus: 1,
            action: FormAction::AddReading,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_edit_selected_reading(&mut self) {
        let Some(reg) = self.selected_register() else { return };
        let readings = self.readings_desc(reg.id);
        if readings.is_empty() {
            return;
        }
        let idx = self.history_sel.min(readings.len() - 1);
        let r = &readings[idx];
        let form = Form {
            title: "Editar lectura".into(),
            fields: vec![
                Field::readonly("Fecha", &r.reading_date.format("%Y-%m-%d").to_string()),
                Field::text("Valor", &fmt_num(r.value, 3), "Lectura acumulativa del medidor"),
                Field::text("Nota", r.note.as_deref().unwrap_or(""), "Opcional"),
            ],
            focus: 1,
            action: FormAction::EditReading {
                id: r.id,
                register_id: r.register_id,
                date: r.reading_date,
            },
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn confirm_delete_selected_reading(&mut self) {
        let Some(reg) = self.selected_register() else { return };
        let readings = self.readings_desc(reg.id);
        if readings.is_empty() {
            return;
        }
        let r = &readings[self.history_sel.min(readings.len() - 1)];
        self.overlay = Some(Overlay::Confirm {
            title: "Borrar lectura".into(),
            message: format!(
                "¿Borrar la lectura de {} del {} ({})? La foto asociada se conservará hasta su fecha de purga.",
                reg.name,
                r.reading_date.format("%d %b %Y"),
                fmt_num(r.value, 3)
            ),
            action: ConfirmAction::DeleteReading {
                id: r.id,
                label: format!("{} {}", reg.name, r.reading_date),
            },
        });
    }

    fn open_add_meter_form(&mut self) {
        let (group_opts, group_idx) = self.group_options(MeterKind::Electricity, None);
        let group_refs: Vec<&str> = group_opts.iter().map(|s| s.as_str()).collect();
        let form = Form {
            title: "Nuevo medidor".into(),
            fields: vec![
                Field::text("Nombre", "", "Ej. CFE Casa, Agua patio"),
                Field::select("Tipo", &["Electricidad", "Agua"], 0, "Electricidad = kWh, Agua = m³"),
                Field::text("Serie", "", "Serial del medidor (opcional)"),
                Field::select("Grupo", &group_refs, group_idx, "Grupo / ubicación del medidor"),
                Field::select(
                    "Medidor",
                    &["digital", "bidirectional", "analog", "mechanical"],
                    0,
                    "digital/bidirectional: OCR de 6 dígitos; analógico: captura manual",
                ),
                Field::select("Decimales", &["0", "1", "2", "3"], 0, "Decimales al mostrar la lectura"),
                Field::text("Notas", "", "Opcional"),
            ],
            focus: 0,
            action: FormAction::AddMeter,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_edit_meter_or_register(&mut self) {
        if self.meters_focus_meters {
            let Some(m) = self.selected_meter() else { return };
            let type_opts = ["digital", "bidirectional", "analog", "mechanical"];
            let type_idx = type_opts.iter().position(|t| *t == m.meter_type).unwrap_or(0);
            let kind_idx = if m.kind == MeterKind::Water { 1 } else { 0 };
            let (group_opts, group_idx) = self.group_options(m.kind, m.location.as_deref());
            let group_refs: Vec<&str> = group_opts.iter().map(|s| s.as_str()).collect();
            let form = Form {
                title: format!("Editar medidor · {}", m.name),
                fields: vec![
                    Field::text("Nombre", &m.name, "Nombre visible"),
                    Field::select("Tipo", &["Electricidad", "Agua"], kind_idx, "Electricidad = kWh, Agua = m³"),
                    Field::text("Serie", m.serial.as_deref().unwrap_or(""), "Serial del medidor"),
                    Field::select("Grupo", &group_refs, group_idx, "Grupo / ubicación del medidor"),
                    Field::select("Medidor", &type_opts, type_idx, "Tipo de medidor"),
                    Field::select("Decimales", &["0", "1", "2", "3"], m.reading_decimals.clamp(0, 3) as usize, "Decimales al mostrar"),
                    Field::text("Notas", m.notes.as_deref().unwrap_or(""), "Opcional"),
                ],
                focus: 0,
                action: FormAction::EditMeter { id: m.id },
                error: None,
            };
            self.overlay = Some(Overlay::Form(form));
        } else {
            let regs = self.registers_of_selected();
            let Some(r) = regs.get(self.registers_sel.min(regs.len().saturating_sub(1))) else { return };
            let role_idx = match r.role {
                RegisterRole::Consumption => 0,
                RegisterRole::Export => 1,
                RegisterRole::Other => 2,
            };
            let form = Form {
                title: format!("Editar registro · {}", r.name),
                fields: vec![
                    Field::text("Nombre", &r.name, "Nombre del registro"),
                    Field::select("Rol", &["Consumo", "Exportación", "Otro"], role_idx, "Consumo suma al costo; Exportación da crédito"),
                    Field::select("Habilitado", &["Sí", "No"], if r.enabled { 0 } else { 1 }, "Los registros deshabilitados no se grafican ni cuentan"),
                ],
                focus: 0,
                action: FormAction::EditRegister { id: r.id },
                error: None,
            };
            self.overlay = Some(Overlay::Form(form));
        }
    }

    fn open_add_register_form(&mut self) {
        let Some(m) = self.selected_meter() else { return };
        let form = Form {
            title: format!("Nuevo registro · {}", m.name),
            fields: vec![
                Field::text("Nombre", "", "Ej. Exportación, Generación"),
                Field::select("Rol", &["Consumo", "Exportación", "Otro"], 1, "Consumo suma al costo; Exportación da crédito; Otro solo se grafica"),
            ],
            focus: 0,
            action: FormAction::AddRegister { meter_id: m.id },
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn confirm_delete_meter_or_register(&mut self) {
        if self.meters_focus_meters {
            let Some(m) = self.selected_meter() else { return };
            self.overlay = Some(Overlay::Confirm {
                title: "Borrar medidor".into(),
                message: format!(
                    "¿Borrar '{}' con todos sus registros, lecturas, tarifa y metas? Los respaldos anteriores se conservan.",
                    m.name
                ),
                action: ConfirmAction::DeleteMeter { id: m.id, label: m.name },
            });
        } else {
            let regs = self.registers_of_selected();
            if regs.len() <= 1 {
                self.toast("Un medidor debe conservar al menos un registro", ToastKind::Warn);
                return;
            }
            let Some(r) = regs.get(self.registers_sel.min(regs.len() - 1)) else { return };
            self.overlay = Some(Overlay::Confirm {
                title: "Borrar registro".into(),
                message: format!("¿Borrar el registro '{}' y todas sus lecturas?", r.name),
                action: ConfirmAction::DeleteRegister { id: r.id, label: r.name.clone() },
            });
        }
    }

    fn open_tariff_form(&mut self) {
        let Some(m) = self.selected_meter() else { return };
        let t = self.db.get_tariff(m.id).ok().flatten().unwrap_or_else(|| seed::default_tariff(m.id, m.kind));
        let kind_idx = if t.kind == TariffKind::Block { 0 } else { 1 };
        let mut fields = vec![
            Field::text("Nombre", &t.name, "Nombre de la tarifa"),
            Field::select("Esquema", &["Bloques (kWh)", "Plana"], kind_idx, "Bloques escalonados o precio plano por unidad"),
            Field::text("Moneda", &t.currency, "Ej. MXN"),
            Field::text("IVA %", &fmt_num(t.tax_pct, 2), "Porcentaje sobre el costo de energía (CFE: 16)"),
            Field::text("Cargo fijo", &fmt_num(t.fixed_charge, 2), "Por ciclo (CFE DAP: 148.22)"),
            Field::text("Precio plano", &t.flat_price.map(|v| fmt_num(v, 4)).unwrap_or_default(), "Solo tarifa plana (agua): $ por m³"),
            Field::text("Crédito exportación", &t.feed_in_price.map(|v| fmt_num(v, 4)).unwrap_or_default(), "$ por kWh exportado (opcional)"),
            Field::text("Inicio de ciclo", &t.cycle_anchor.format("%Y-%m-%d").to_string(), "AAAA-MM-DD; los ciclos fijos se cuentan desde aquí"),
            Field::text("Días del ciclo", &t.cycle_days.to_string(), "Predeterminado 60; los periodos facturados lo sustituyen"),
        ];
        for i in 0..6 {
            let b = t.blocks.get(i);
            fields.push(Field::text(&format!("Bloque {} hasta", i + 1), &b.and_then(|x| x.up_to).map(|v| fmt_num(v, 2)).unwrap_or_default(), "Límite acumulado de kWh (vacío = ilimitado)"));
            fields.push(Field::text(&format!("Bloque {} precio", i + 1), &b.map(|x| fmt_num(x.price, 4)).unwrap_or_default(), "$ por kWh de este bloque"));
        }
        let form = Form {
            title: format!("Tarifa · {}", m.name),
            fields,
            focus: 1,
            action: FormAction::Tariff { meter_id: m.id },
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_billing_period_form(&mut self) {
        let Some(m) = self.selected_meter() else { return };
        let (start, end) = match cycle_for_meter(&self.db, m.id, self.today).ok().flatten() {
            Some(c) => (c.start, c.end),
            None => (self.today - Duration::days(60), self.today),
        };
        let form = Form {
            title: format!("Periodo facturado · {}", m.name),
            fields: vec![
                Field::text("Inicio", &start.format("%Y-%m-%d").to_string(), "AAAA-MM-DD (inclusive)"),
                Field::text("Fin", &end.format("%Y-%m-%d").to_string(), "AAAA-MM-DD (exclusivo, como en el recibo)"),
                Field::text("Nota", "", "Ej. periodo facturado enero–febrero"),
            ],
            focus: 0,
            action: FormAction::AddBillingPeriod { meter_id: m.id },
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_target_form(&mut self, existing: Option<&Target>) {
        let choices = self.register_choices();
        if choices.is_empty() {
            self.toast("No hay registros disponibles", ToastKind::Warn);
            return;
        }
        let labels: Vec<String> = choices.iter().map(|(_, _, l)| l.clone()).collect();
        let label_refs: Vec<&str> = labels.iter().map(|s| s.as_str()).collect();
        let default_reg_idx = if let Some(t) = existing {
            choices.iter().position(|(_, r, _)| r.id == t.register_id).unwrap_or(0)
        } else {
            let sel = self.selected_register().map(|r| r.id);
            choices.iter().position(|(_, r, _)| Some(r.id) == sel).unwrap_or(0)
        };
        let metric_idx = match existing.map(|t| t.metric) {
            Some(TargetMetric::Cost) => 1,
            _ => 0,
        };
        let period_idx = match existing.map(|t| t.period) {
            Some(TargetPeriod::Daily) => 0,
            Some(TargetPeriod::Weekly) => 1,
            Some(TargetPeriod::Cycle) => 3,
            _ => 2,
        };
        let amount = existing.map(|t| fmt_num(t.amount, 2)).unwrap_or_default();
        let form = Form {
            title: if existing.is_some() { "Editar meta".into() } else { "Nueva meta".into() },
            fields: vec![
                Field::select("Registro", &label_refs, default_reg_idx, "Medidor / registro al que aplica"),
                Field::select("Métrica", &["Consumo (unidades)", "Costo ($)"], metric_idx, "Límite en kWh/m³ o en dinero"),
                Field::select("Periodo", &["Diario", "Semanal", "Mensual", "Ciclo"], period_idx, "El ciclo usa el ancla/días de la tarifa o el recibo"),
                Field::text("Límite", &amount, "Cantidad máxima del periodo; avisa al 90% y al 100%"),
            ],
            focus: 3,
            action: FormAction::Target { existing_id: existing.map(|t| t.id) },
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_edit_target_form(&mut self) {
        let targets = evaluate_targets(&self.db, self.today).unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        let t = &targets[self.target_sel.min(targets.len() - 1)].target;
        self.open_target_form(Some(t));
    }

    fn confirm_delete_target(&mut self) {
        let targets = evaluate_targets(&self.db, self.today).unwrap_or_default();
        if targets.is_empty() {
            return;
        }
        let st = &targets[self.target_sel.min(targets.len() - 1)];
        self.overlay = Some(Overlay::Confirm {
            title: "Borrar meta".into(),
            message: format!("¿Borrar la meta {}?", st.target_label()),
            action: ConfirmAction::DeleteTarget { id: st.target.id, label: st.target_label() },
        });
    }

    fn open_backup_dir_form(&mut self) {
        let form = Form {
            title: "Carpeta de respaldos".into(),
            fields: vec![Field::text(
                "Carpeta",
                &self.backup_dir().to_string_lossy(),
                "Ruta absoluta o relativa a los datos; se crea si no existe",
            )],
            focus: 0,
            action: FormAction::BackupDir,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_backup_keep_form(&mut self) {
        let form = Form {
            title: "Respaldos a conservar".into(),
            fields: vec![Field::text(
                "Cantidad",
                &self.config.backup_keep.to_string(),
                "Número de snapshots SQLite a conservar (0 = todos)",
            )],
            focus: 0,
            action: FormAction::BackupKeep,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn home_dir(&self) -> PathBuf {
        std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."))
    }

    fn open_export_csv_form(&mut self) {
        let path = self.home_dir().join(format!("letocons-export-{}.csv", self.today.format("%Y%m%d")));
        let form = Form {
            title: "Exportar lecturas a CSV".into(),
            fields: vec![Field::text("Archivo", &path.to_string_lossy(), "Ruta del CSV a escribir")],
            focus: 0,
            action: FormAction::ExportCsv,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_export_bundle_form(&mut self) {
        let path = self.home_dir().join(format!("letocons-{}.letocons.zip", self.today.format("%Y%m%d")));
        let form = Form {
            title: "Exportar paquete para Android".into(),
            fields: vec![Field::text(
                "Archivo",
                &path.to_string_lossy(),
                "Paquete .letocons.zip con medidores, lecturas, tarifas, metas y fotos",
            )],
            focus: 0,
            action: FormAction::ExportBundle,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_import_bundle_form(&mut self) {
        let form = Form {
            title: "Importar paquete desde Android".into(),
            fields: vec![Field::text("Archivo", "", "Ruta del archivo .letocons.zip")],
            focus: 0,
            action: FormAction::ImportBundle,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    fn open_backup_wipe_form(&mut self) {
        let path = self.home_dir().join(format!("letocons-backup-{}.zip", Utc::now().format("%Y%m%d-%H%M%S")));
        let form = Form {
            title: "Backup completo y borrar todo".into(),
            fields: vec![Field::text(
                "Archivo ZIP",
                &path.to_string_lossy(),
                "ZIP con SQLite completo, paquete portable, fotos y manifest; se verifica antes de borrar",
            )],
            focus: 0,
            action: FormAction::BackupWipe,
            error: None,
        };
        self.overlay = Some(Overlay::Form(form));
    }

    // ------------------------------------------------------------ form submission

    fn form_error(&mut self, mut form: Form, msg: impl Into<String>) {
        form.error = Some(msg.into());
        self.overlay = Some(Overlay::Form(form));
    }

    fn submit_form(&mut self, form: Form) {
        let reopen_groups = matches!(form.action, FormAction::AddGroup { .. } | FormAction::RenameGroup { .. });
        let keep_next_overlay = matches!(form.action, FormAction::AddMeterFromBatch { .. });
        let result = self.apply_form(&form);
        match result {
            Ok(msg) => {
                // Batch meter creation already opened the next assignment/verification dialog.
                if reopen_groups {
                    self.overlay = Some(Overlay::Groups);
                } else if !keep_next_overlay {
                    self.overlay = None;
                }
                self.pending_assign = None;
                self.toast(msg, ToastKind::Ok);
            }
            Err(e) => self.form_error(form, e.to_string()),
        }
    }

    fn refresh_form_group_options(&self, form: &mut Form) {
        let group_field_idx = match &form.action {
            FormAction::AddMeter | FormAction::EditMeter { .. } => 3usize,
            FormAction::AddMeterFromBatch { .. } => 5usize,
            _ => return,
        };
        let kind = if form.fields.get(1).map(|f| f.selected).unwrap_or(0) == 1 {
            MeterKind::Water
        } else {
            MeterKind::Electricity
        };
        if form.fields.get(group_field_idx).is_none() {
            return;
        }
        // Changing meter kind refreshes the picker to that kind's groups and resets selection.
        let (opts, _) = self.group_options(kind, None);
        if let Some(f) = form.fields.get_mut(group_field_idx) {
            f.options = Some(opts);
            f.selected = 0;
        }
    }

    fn open_add_group_form(&mut self) {
        let kind = self.group_manage_kind;
        self.overlay = Some(Overlay::Form(Form {
            title: format!("Nuevo grupo · {}", kind.label()),
            fields: vec![Field::text("Nombre", "", "Ej. Casa, Oficina, Local")],
            focus: 0,
            action: FormAction::AddGroup { kind },
            error: None,
        }));
    }

    fn open_rename_group_form(&mut self, old: &str) {
        let kind = self.group_manage_kind;
        self.overlay = Some(Overlay::Form(Form {
            title: format!("Renombrar grupo · {} · {old}", kind.label()),
            fields: vec![Field::text("Nombre", old, "Nuevo nombre del grupo")],
            focus: 0,
            action: FormAction::RenameGroup { kind, old: old.to_string() },
            error: None,
        }));
    }

    fn handle_groups_overlay_key(&mut self, key: KeyEvent) {
        let groups = self.db.list_groups(self.group_manage_kind).unwrap_or_default();
        if groups.is_empty() {
            self.group_sel = 0;
        } else {
            self.group_sel = self.group_sel.min(groups.len() - 1);
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Char('l') => {
                self.group_manage_kind = match self.group_manage_kind {
                    MeterKind::Electricity => MeterKind::Water,
                    MeterKind::Water => MeterKind::Electricity,
                };
                self.group_sel = 0;
                self.overlay = Some(Overlay::Groups);
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.group_sel = self.group_sel.saturating_sub(1);
                self.overlay = Some(Overlay::Groups);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !groups.is_empty() {
                    self.group_sel = (self.group_sel + 1).min(groups.len() - 1);
                }
                self.overlay = Some(Overlay::Groups);
            }
            KeyCode::Home => {
                self.group_sel = 0;
                self.overlay = Some(Overlay::Groups);
            }
            KeyCode::End => {
                self.group_sel = groups.len().saturating_sub(1);
                self.overlay = Some(Overlay::Groups);
            }
            KeyCode::Char('a') | KeyCode::Char('n') => self.open_add_group_form(),
            KeyCode::Char('e') | KeyCode::Enter => {
                if let Some(old) = groups.get(self.group_sel) {
                    self.open_rename_group_form(old);
                } else {
                    self.toast("Aún no hay grupos; pulsa a para crear uno", ToastKind::Info);
                    self.overlay = Some(Overlay::Groups);
                }
            }
            KeyCode::Char('d') | KeyCode::Delete => {
                if let Some(name) = groups.get(self.group_sel) {
                    let kind = self.group_manage_kind;
                    self.overlay = Some(Overlay::Confirm {
                        title: format!("Borrar grupo · {}", kind.label()),
                        message: format!(
                            "¿Borrar el grupo '{}' de {}? Los medidores de ese grupo quedarán en Sin grupo.",
                            name,
                            kind.label()
                        ),
                        action: ConfirmAction::DeleteGroup { kind, name: name.clone() },
                    });
                } else {
                    self.overlay = Some(Overlay::Groups);
                }
            }
            _ => self.overlay = Some(Overlay::Groups),
        }
    }

    fn apply_form(&mut self, form: &Form) -> anyhow::Result<String> {
        let val = |i: usize| form.fields.get(i).map(|f| f.selected_value()).unwrap_or_default();
        let trimmed = |i: usize| val(i).trim().to_string();
        match &form.action {
            FormAction::AddReading => {
                let Some(meter) = self.selected_meter() else { return Err(anyhow::anyhow!("no hay medidor seleccionado")) };
                let regs = self.db.list_registers(meter.id)?;
                let reg = regs.get(form.fields[0].selected).ok_or_else(|| anyhow::anyhow!("registro inválido"))?;
                let date = parse_date(&trimmed(1)).ok_or_else(|| anyhow::anyhow!("fecha inválida (usa AAAA-MM-DD)"))?;
                if date > self.today + Duration::days(1) {
                    return Err(anyhow::anyhow!("la fecha está en el futuro"));
                }
                let value = parse_user_value(&trimmed(2)).ok_or_else(|| anyhow::anyhow!("valor inválido"))?;
                if value < 0.0 {
                    return Err(anyhow::anyhow!("el valor no puede ser negativo"));
                }
                let note = trimmed(3);
                let existed = self.db.get_reading(reg.id, date)?.is_some();
                self.db.upsert_reading(
                    reg.id,
                    date,
                    value,
                    ReadingSource::Manual,
                    None,
                    None,
                    if note.is_empty() { None } else { Some(note.as_str()) },
                )?;
                self.backup_after_change();
                self.set_meter(meter.id);
                Ok(if existed {
                    format!("Lectura actualizada: {} = {} ({})", reg.name, fmt_num(value, 3), date.format("%d %b %Y"))
                } else {
                    format!("Lectura guardada: {} = {} ({})", reg.name, fmt_num(value, 3), date.format("%d %b %Y"))
                })
            }
            FormAction::EditReading { id, register_id, date } => {
                let value = parse_user_value(&trimmed(1)).ok_or_else(|| anyhow::anyhow!("valor inválido"))?;
                if value < 0.0 {
                    return Err(anyhow::anyhow!("el valor no puede ser negativo"));
                }
                let old = self.db.list_readings(*register_id)?.into_iter().find(|r| r.id == *id);
                let ocr_value = old.as_ref().and_then(|r| r.ocr_value);
                let note = trimmed(2);
                self.db.upsert_reading(
                    *register_id,
                    *date,
                    value,
                    ReadingSource::Manual,
                    ocr_value,
                    None,
                    if note.is_empty() { None } else { Some(note.as_str()) },
                )?;
                self.backup_after_change();
                Ok(format!("Lectura del {} actualizada a {}", date.format("%d %b %Y"), fmt_num(value, 3)))
            }
            FormAction::AddGroup { kind } => {
                let name = trimmed(0);
                let groups = self.db.add_group(*kind, &name)?;
                self.group_manage_kind = *kind;
                self.group_sel = groups.len().saturating_sub(1);
                self.backup_after_change();
                Ok(format!("Grupo '{}' creado", name.trim()))
            }
            FormAction::RenameGroup { kind, old } => {
                let new_name = trimmed(0);
                let old_name = old.clone();
                let groups = self.db.rename_group(*kind, &old_name, &new_name)?;
                self.group_manage_kind = *kind;
                if let Some(pos) = groups.iter().position(|g| g.eq_ignore_ascii_case(new_name.trim())) {
                    self.group_sel = pos;
                }
                if self.group_kind == *kind
                    && self.group_filter.as_deref().map(|g| !g.is_empty() && g.eq_ignore_ascii_case(&old_name)).unwrap_or(false)
                {
                    self.group_filter = Some(new_name.trim().to_string());
                }
                self.backup_after_change();
                Ok(format!("Grupo '{}' renombrado a '{}'", old_name, new_name.trim()))
            }
            FormAction::AddMeter => {
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                let kind = if form.fields[1].selected == 1 { MeterKind::Water } else { MeterKind::Electricity };
                let serial = trimmed(2);
                let group_val = trimmed(3);
                let location = if group_val.is_empty() || group_val.eq_ignore_ascii_case("Sin grupo") { None } else { Some(group_val) };
                let mtype = val(4);
                let decimals: i64 = val(5).parse().unwrap_or(0);
                let notes = trimmed(6);
                let id = self.db.add_meter(
                    &name,
                    kind,
                    if serial.is_empty() { None } else { Some(serial.as_str()) },
                    location.as_deref(),
                    &mtype,
                    decimals,
                    if notes.is_empty() { None } else { Some(notes.as_str()) },
                )?;
                self.db.add_register(id, "Consumo", RegisterRole::Consumption)?;
                self.db.save_tariff(&seed::default_tariff(id, kind))?;
                self.backup_after_change();
                self.group_filter = None;
                self.set_meter(id);
                self.selected_meter_id = Some(id);
                Ok(format!("Medidor '{name}' creado"))
            }
            FormAction::AddMeterFromBatch { batch_index } => {
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                let kind = if form.fields[1].selected == 1 { MeterKind::Water } else { MeterKind::Electricity };
                let serial = trimmed(2);
                if serial.is_empty() {
                    return Err(anyhow::anyhow!("escribe la serie del medidor para poder reconocerlo en próximas fotos"));
                }
                let mtype = val(3);
                let decimals: i64 = val(4).parse().map_err(|_| anyhow::anyhow!("decimales inválidos"))?;
                let group_val = trimmed(5);
                let location = if group_val.is_empty() || group_val.eq_ignore_ascii_case("Sin grupo") { None } else { Some(group_val) };
                let notes = trimmed(6);
                let id = self.db.add_meter(
                    &name,
                    kind,
                    Some(serial.as_str()),
                    location.as_deref(),
                    &mtype,
                    decimals,
                    if notes.is_empty() { None } else { Some(notes.as_str()) },
                )?;
                self.db.add_register(id, "Consumo", RegisterRole::Consumption)?;
                self.db.save_tariff(&seed::default_tariff(id, kind))?;
                self.backup_after_change();
                self.group_filter = None;
                self.selected_meter_id = Some(id);
                self.register_idx = 0;
                let Some(ac) = self.pending_assign.take() else {
                    return Err(anyhow::anyhow!("no hay una asignación de lote activa"));
                };
                let Some(mut batch) = self.batch.take() else {
                    return Err(anyhow::anyhow!("el lote ya no está activo"));
                };
                if *batch_index < batch.assigned_meter_ids.len() {
                    batch.assigned_meter_ids[*batch_index] = Some(id);
                }
                batch.index = *batch_index + 1;
                if batch.index < batch.paths.len() {
                    batch.stage = BatchStage::Assign;
                    self.batch = Some(batch);
                    self.overlay = None;
                    self.pending_ocr = Some(PendingOcr::Assign);
                } else {
                    batch.stage = BatchStage::Verify;
                    batch.index = 0;
                    self.batch = Some(batch);
                    self.overlay = None;
                    self.pending_ocr = Some(PendingOcr::Verify);
                }
                Ok(format!("Medidor '{}' creado con serie {} y asignado a la foto {}", name, serial, ac.batch_index + 1))
            }
            FormAction::EditMeter { id } => {
                let Some(mut m) = self.db.get_meter(*id)? else { return Err(anyhow::anyhow!("medidor no encontrado")) };
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                m.name = name;
                m.kind = if form.fields[1].selected == 1 { MeterKind::Water } else { MeterKind::Electricity };
                let serial = trimmed(2);
                let group_val = trimmed(3);
                m.serial = if serial.is_empty() { None } else { Some(serial) };
                m.location = if group_val.is_empty() || group_val.eq_ignore_ascii_case("Sin grupo") { None } else { Some(group_val) };
                m.meter_type = val(4);
                m.reading_decimals = val(5).parse().unwrap_or(0);
                let notes = trimmed(6);
                m.notes = if notes.is_empty() { None } else { Some(notes) };
                self.db.update_meter(&m)?;
                self.sync_group_context(&m);
                self.backup_after_change();
                Ok(format!("Medidor '{}' actualizado", m.name))
            }
            FormAction::AddRegister { meter_id } => {
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                let role = match form.fields[1].selected {
                    0 => RegisterRole::Consumption,
                    1 => RegisterRole::Export,
                    _ => RegisterRole::Other,
                };
                if self.db.list_registers(*meter_id)?.iter().any(|r| r.name.eq_ignore_ascii_case(&name)) {
                    return Err(anyhow::anyhow!("ya existe un registro con ese nombre"));
                }
                self.db.add_register(*meter_id, &name, role)?;
                self.backup_after_change();
                self.meters_focus_meters = false;
                self.registers_sel = self.db.list_registers(*meter_id)?.len().saturating_sub(1);
                self.register_idx = 0;
                Ok(format!("Registro '{name}' añadido"))
            }
            FormAction::EditRegister { id } => {
                let Some(mut r) = self.db.get_register(*id)? else { return Err(anyhow::anyhow!("registro no encontrado")) };
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                r.name = name;
                r.role = match form.fields[1].selected {
                    0 => RegisterRole::Consumption,
                    1 => RegisterRole::Export,
                    _ => RegisterRole::Other,
                };
                r.enabled = form.fields[2].selected == 0;
                if !r.enabled {
                    let regs = self.db.list_registers(r.meter_id)?;
                    let others_enabled = regs.iter().any(|x| x.id != r.id && x.enabled);
                    if !others_enabled {
                        r.enabled = true;
                    }
                }
                self.db.update_register(&r)?;
                self.backup_after_change();
                Ok(format!("Registro '{}' actualizado", r.name))
            }
            FormAction::Tariff { meter_id } => {
                let existing = self.db.get_tariff(*meter_id)?;
                let name = trimmed(0);
                if name.is_empty() {
                    return Err(anyhow::anyhow!("el nombre es obligatorio"));
                }
                let kind = if form.fields[1].selected == 0 { TariffKind::Block } else { TariffKind::Flat };
                let currency = if trimmed(2).is_empty() { "MXN".into() } else { trimmed(2) };
                let tax_pct = parse_opt_num(&trimmed(3))?.unwrap_or(0.0);
                let fixed_charge = parse_opt_num(&trimmed(4))?.unwrap_or(0.0);
                if tax_pct < 0.0 || fixed_charge < 0.0 {
                    return Err(anyhow::anyhow!("IVA y cargo fijo no pueden ser negativos"));
                }
                let flat_price = parse_opt_num(&trimmed(5))?;
                let feed_in_price = parse_opt_num(&trimmed(6))?;
                let anchor = parse_date(&trimmed(7)).ok_or_else(|| anyhow::anyhow!("inicio de ciclo inválido (AAAA-MM-DD)"))?;
                let cycle_days: i64 = trimmed(8).parse().map_err(|_| anyhow::anyhow!("días del ciclo inválidos"))?;
                if cycle_days <= 0 {
                    return Err(anyhow::anyhow!("los días del ciclo deben ser mayores que cero"));
                }
                let mut blocks = Vec::new();
                let mut last_up_to = 0.0f64;
                for i in 0..6 {
                    let up_s = trimmed(9 + i * 2);
                    let pr_s = trimmed(10 + i * 2);
                    if up_s.is_empty() && pr_s.is_empty() {
                        continue;
                    }
                    let price = parse_opt_num(&pr_s)?.ok_or_else(|| anyhow::anyhow!("bloque {}: falta el precio", i + 1))?;
                    if price < 0.0 {
                        return Err(anyhow::anyhow!("bloque {}: precio negativo", i + 1));
                    }
                    let up_to = parse_opt_num(&up_s)?;
                    if let Some(u) = up_to {
                        if u <= last_up_to {
                            return Err(anyhow::anyhow!("bloque {}: el límite acumulado debe ser mayor que el anterior", i + 1));
                        }
                        last_up_to = u;
                    }
                    blocks.push(TariffBlock { up_to, price });
                }
                if kind == TariffKind::Block {
                    if blocks.is_empty() {
                        return Err(anyhow::anyhow!("una tarifa por bloques necesita al menos un bloque"));
                    }
                    if blocks.last().and_then(|b| b.up_to).is_some() {
                        return Err(anyhow::anyhow!("el último bloque debe tener el límite vacío (ilimitado)"));
                    }
                } else if flat_price.is_none() {
                    return Err(anyhow::anyhow!("una tarifa plana necesita 'Precio plano'"));
                }
                let t = Tariff {
                    id: existing.as_ref().map(|e| e.id).unwrap_or(0),
                    meter_id: *meter_id,
                    name,
                    kind,
                    currency,
                    tax_pct,
                    fixed_charge,
                    flat_price,
                    feed_in_price,
                    cycle_anchor: anchor,
                    cycle_days,
                    active: true,
                    updated_at: String::new(),
                    blocks: if kind == TariffKind::Block { blocks } else { Vec::new() },
                };
                self.db.save_tariff(&t)?;
                self.backup_after_change();
                Ok("Tarifa guardada".into())
            }
            FormAction::Target { .. } => {
                let choices = self.register_choices();
                let (_, reg, _) = choices.get(form.fields[0].selected).ok_or_else(|| anyhow::anyhow!("registro inválido"))?;
                let metric = if form.fields[1].selected == 1 { TargetMetric::Cost } else { TargetMetric::Usage };
                let period = match form.fields[2].selected {
                    0 => TargetPeriod::Daily,
                    1 => TargetPeriod::Weekly,
                    2 => TargetPeriod::Monthly,
                    _ => TargetPeriod::Cycle,
                };
                let amount = parse_opt_num(&trimmed(3))?.ok_or_else(|| anyhow::anyhow!("límite inválido"))?;
                if amount <= 0.0 {
                    return Err(anyhow::anyhow!("el límite debe ser mayor que cero"));
                }
                self.db.upsert_target(reg.id, metric, period, amount)?;
                self.backup_after_change();
                Ok("Meta guardada".into())
            }
            FormAction::AddBillingPeriod { meter_id } => {
                let start = parse_date(&trimmed(0)).ok_or_else(|| anyhow::anyhow!("fecha de inicio inválida"))?;
                let end = parse_date(&trimmed(1)).ok_or_else(|| anyhow::anyhow!("fecha de fin inválida"))?;
                if end <= start {
                    return Err(anyhow::anyhow!("el fin debe ser posterior al inicio"));
                }
                let note = trimmed(2);
                self.db.add_billing_period(*meter_id, start, end, if note.is_empty() { None } else { Some(note.as_str()) })?;
                self.backup_after_change();
                Ok(format!("Periodo facturado guardado: {} – {}", start.format("%d %b"), end.format("%d %b %Y")))
            }
            FormAction::BackupDir => {
                let raw = trimmed(0);
                if raw.is_empty() {
                    return Err(anyhow::anyhow!("escribe una carpeta"));
                }
                let path = self.resolve_user_path(&raw);
                std::fs::create_dir_all(&path)?;
                if !path.is_dir() {
                    return Err(anyhow::anyhow!("la ruta no es una carpeta"));
                }
                self.config.backup_dir = Some(path.to_string_lossy().to_string());
                save_config(&self.paths.config_path, &self.config)?;
                self.backup_after_change();
                let _ = self.mirror_photos_to_backup();
                Ok(format!("Carpeta de respaldos: {}", path.display()))
            }
            FormAction::BackupKeep => {
                let k: usize = trimmed(0).parse().map_err(|_| anyhow::anyhow!("cantidad inválida"))?;
                self.config.backup_keep = k;
                save_config(&self.paths.config_path, &self.config)?;
                Ok(format!("Se conservarán {k} respaldos (0 = todos)"))
            }
            FormAction::ExportCsv => {
                let raw = trimmed(0);
                if raw.is_empty() {
                    return Err(anyhow::anyhow!("escribe una ruta"));
                }
                let path = self.resolve_user_path(&raw);
                let n = export_csv(&self.db, &path)?;
                Ok(format!("{n} lecturas exportadas a {}", path.display()))
            }
            FormAction::ExportBundle => {
                let raw = trimmed(0);
                if raw.is_empty() {
                    return Err(anyhow::anyhow!("escribe una ruta"));
                }
                let path = self.resolve_user_path(&raw);
                let rep = export_bundle(&self.db, &self.paths.data_dir, &path, None)?;
                let _ = rep.photos;
                Ok(format!(
                    "Paquete exportado (sin fotos): {} medidores, {} lecturas → {}",
                    rep.meters,
                    rep.readings,
                    path.display()
                ))
            }
            FormAction::BackupWipe => {
                let raw = trimmed(0);
                if raw.is_empty() {
                    return Err(anyhow::anyhow!("escribe la ruta del backup .zip"));
                }
                let path = self.resolve_user_path(&raw);
                let rep = letocons_core::backup::write_full_backup(
                    &self.db,
                    &self.paths.data_dir,
                    &path,
                    env!("CARGO_PKG_VERSION"),
                )?;
                let ver = letocons_core::backup::verify_full_backup(&path)?;
                if ver.meters != rep.meters
                    || ver.registers != rep.registers
                    || ver.readings != rep.readings
                    || ver.photos != rep.photos
                    || ver.groups != rep.groups
                {
                    return Err(anyhow::anyhow!("la verificación del backup no coincide con los datos originales"));
                }
                let _ = letocons_core::backup::cleanup_partial_backups(&self.paths.data_dir);
                let backup_dir = self.backup_dir();
                let _ = letocons_core::backup::wipe_local_data(&self.db, &self.paths.data_dir, &backup_dir, &path)?;
                self.config.sync_token = letocons_core::sync::generate_token();
                save_config(&self.paths.config_path, &self.config)?;
                self.selected_meter_id = None;
                self.register_idx = 0;
                self.history_sel = 0;
                self.group_filter = None;
                self.dashboard_group_view = false;
                self.reset_sheet_state();
                self.sync_server = None;
                self.sync_generation = 0;
                self.start_sync_server(false);
                Ok(format!(
                    "Backup verificado: {} medidores, {} lecturas, {} fotos → {}. Todos los datos locales fueron borrados; emparejamiento LAN reiniciado.",
                    rep.meters, rep.readings, rep.photos, path.display()
                ))
            }
            FormAction::ImportBundle => {
                let raw = trimmed(0);
                if raw.is_empty() {
                    return Err(anyhow::anyhow!("escribe la ruta del paquete .letocons.zip"));
                }
                let path = self.resolve_user_path(&raw);
                let report = import_bundle(&self.db, &self.paths.data_dir, &path, true)?;
                self.overlay = Some(Overlay::BundleConfirm { path: path.to_string_lossy().to_string(), report });
                Ok(String::new())
            }
        }
    }

    fn resolve_user_path(&self, raw: &str) -> PathBuf {
        let p = PathBuf::from(raw);
        if p.is_absolute() {
            p
        } else if raw.starts_with('~') {
            let rest = raw.trim_start_matches('~').trim_start_matches('/');
            self.home_dir().join(rest)
        } else {
            p
        }
    }

    // ------------------------------------------------------------ spreadsheet editor (Historial → s)

    pub fn sheet_readings(&self) -> Option<(Meter, Register, Vec<Reading>)> {
        let meter = self.selected_meter()?;
        let reg = self.selected_register()?;
        let readings = self.db.list_readings(reg.id).ok()?;
        Some((meter, reg, readings))
    }

    fn start_sheet_edit(&mut self) {
        let Some((meter, reg, readings)) = self.sheet_readings() else { return };
        let row = self.sheet_row.min(readings.len());
        let col = self.sheet_col.min(6);
        let blank = row >= readings.len();
        let initial = match col {
            0 => meter.name.clone(),
            1 => meter.location.clone().unwrap_or_default(),
            2 => meter.serial.clone().unwrap_or_default(),
            3 => reg.name.clone(),
            4 => {
                if blank {
                    self.sheet_new_date.map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
                } else {
                    readings[row].reading_date.format("%Y-%m-%d").to_string()
                }
            }
            5 => {
                if blank {
                    self.sheet_new_value.map(|v| fmt_num(v, 3)).unwrap_or_default()
                } else {
                    fmt_num(readings[row].value, 3)
                }
            }
            6 => {
                if blank {
                    self.sheet_new_note.clone()
                } else {
                    readings[row].note.clone().unwrap_or_default()
                }
            }
            _ => String::new(),
        };
        self.sheet_edit = Some(SheetEdit::new(&initial));
    }

    fn handle_sheet_key(&mut self, key: KeyEvent) {
        let row_count = self.sheet_readings().map(|(_, _, r)| r.len() + 1).unwrap_or(1);
        self.sheet_row = self.sheet_row.min(row_count.saturating_sub(1));
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => self.sheet_col = self.sheet_col.saturating_sub(1),
            KeyCode::Right | KeyCode::Char('l') => self.sheet_col = (self.sheet_col + 1).min(6),
            KeyCode::Up | KeyCode::Char('k') => self.sheet_row = self.sheet_row.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.sheet_row = (self.sheet_row + 1).min(row_count.saturating_sub(1)),
            KeyCode::Enter | KeyCode::F(2) => self.start_sheet_edit(),
            KeyCode::Char('a') => {
                let readings_len = self.sheet_readings().map(|(_, _, r)| r.len()).unwrap_or(0);
                self.sheet_row = readings_len;
                self.sheet_col = 4;
                self.sheet_new_date = None;
                self.sheet_new_value = None;
                self.sheet_new_note.clear();
                self.start_sheet_edit();
            }
            KeyCode::Char('d') | KeyCode::Delete => self.confirm_delete_sheet_reading(),
            KeyCode::Char('s') => {
                self.history_sheet = false;
                self.reset_sheet_state();
            }
            _ => {}
        }
    }

    fn handle_sheet_edit_key(&mut self, key: KeyEvent) {
        let Some(edit) = self.sheet_edit.as_mut() else { return };
        match key.code {
            KeyCode::Esc => self.sheet_edit = None,
            KeyCode::Enter => self.commit_sheet_edit(),
            KeyCode::Backspace => edit.backspace(),
            KeyCode::Delete => edit.delete(),
            KeyCode::Left => edit.cursor = edit.cursor.saturating_sub(1),
            KeyCode::Right => edit.cursor = (edit.cursor + 1).min(edit.len()),
            KeyCode::Home => edit.cursor = 0,
            KeyCode::End => edit.cursor = edit.len(),
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                edit.buffer.clear();
                edit.cursor = 0;
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::ALT) => {
                edit.insert(&c.to_string());
            }
            _ => {}
        }
    }

    fn commit_sheet_edit(&mut self) {
        let Some(edit) = self.sheet_edit.clone() else { return };
        let Some((meter, reg, readings)) = self.sheet_readings() else { return };
        let text = edit.buffer.trim().to_string();
        let row = self.sheet_row.min(readings.len());
        let col = self.sheet_col.min(6);
        let blank = row >= readings.len();
        let mut new_row_idx: Option<usize> = None;
        let mut saved_msg: Option<String> = None;

        let res: anyhow::Result<()> = (|| {
            if blank {
                match col {
                    0 => {
                        if text.is_empty() { anyhow::bail!("El nombre del medidor no puede estar vacío"); }
                        let mut m = meter.clone();
                        m.name = text.clone();
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Medidor renombrado".into());
                    }
                    1 => {
                        let mut m = meter.clone();
                        m.location = if text.is_empty() || text.eq_ignore_ascii_case("Sin grupo") { None } else { Some(text.clone()) };
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Grupo del medidor actualizado".into());
                    }
                    2 => {
                        let mut m = meter.clone();
                        m.serial = if text.is_empty() { None } else { Some(text.clone()) };
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Serie del medidor actualizada".into());
                    }
                    3 => {
                        if text.is_empty() { anyhow::bail!("El nombre del registro no puede estar vacío"); }
                        if self.db.list_registers(meter.id)?.iter().any(|r| r.id != reg.id && r.name.eq_ignore_ascii_case(&text)) {
                            anyhow::bail!("Ya existe un registro con ese nombre");
                        }
                        let mut r = reg.clone();
                        r.name = text.clone();
                        self.db.update_register(&r)?;
                        saved_msg = Some("Registro renombrado".into());
                    }
                    4 => {
                        let d = parse_date(&text).ok_or_else(|| anyhow::anyhow!("Fecha inválida (usa AAAA-MM-DD)"))?;
                        if readings.iter().any(|r| r.reading_date == d) {
                            anyhow::bail!("Ya existe una lectura en esa fecha para este registro");
                        }
                        self.sheet_new_date = Some(d);
                    }
                    5 => {
                        if text.is_empty() {
                            self.sheet_new_value = None;
                        } else {
                            let v = parse_user_value(&text).ok_or_else(|| anyhow::anyhow!("Valor inválido"))?;
                            if v < 0.0 { anyhow::bail!("El valor no puede ser negativo"); }
                            self.sheet_new_value = Some(v);
                        }
                    }
                    6 => self.sheet_new_note = text.clone(),
                    _ => {}
                }
                if matches!(col, 4 | 5 | 6) {
                    if let (Some(d), Some(v)) = (self.sheet_new_date, self.sheet_new_value) {
                        if readings.iter().any(|r| r.reading_date == d) {
                            anyhow::bail!("Ya existe una lectura en esa fecha para este registro");
                        }
                        let note = if self.sheet_new_note.trim().is_empty() { None } else { Some(self.sheet_new_note.trim().to_string()) };
                        let id = self.db.upsert_reading(reg.id, d, v, ReadingSource::Manual, None, None, note.as_deref())?;
                        self.sheet_new_date = None;
                        self.sheet_new_value = None;
                        self.sheet_new_note.clear();
                        let after = self.db.list_readings(reg.id)?;
                        new_row_idx = after.iter().position(|r| r.id == id);
                        saved_msg = Some(format!("Lectura creada: {} = {}", d.format("%d %b %Y"), fmt_num(v, 3)));
                    }
                }
            } else {
                let rd = &readings[row];
                match col {
                    0 => {
                        if text.is_empty() { anyhow::bail!("El nombre del medidor no puede estar vacío"); }
                        let mut m = meter.clone();
                        m.name = text.clone();
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Medidor renombrado".into());
                    }
                    1 => {
                        let mut m = meter.clone();
                        m.location = if text.is_empty() || text.eq_ignore_ascii_case("Sin grupo") { None } else { Some(text.clone()) };
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Grupo del medidor actualizado".into());
                    }
                    2 => {
                        let mut m = meter.clone();
                        m.serial = if text.is_empty() { None } else { Some(text.clone()) };
                        self.db.update_meter(&m)?;
                        saved_msg = Some("Serie del medidor actualizada".into());
                    }
                    3 => {
                        if text.is_empty() { anyhow::bail!("El nombre del registro no puede estar vacío"); }
                        if self.db.list_registers(meter.id)?.iter().any(|r| r.id != reg.id && r.name.eq_ignore_ascii_case(&text)) {
                            anyhow::bail!("Ya existe un registro con ese nombre");
                        }
                        let mut r = reg.clone();
                        r.name = text.clone();
                        self.db.update_register(&r)?;
                        saved_msg = Some("Registro renombrado".into());
                    }
                    4 => {
                        let d = parse_date(&text).ok_or_else(|| anyhow::anyhow!("Fecha inválida (usa AAAA-MM-DD)"))?;
                        if readings.iter().any(|r| r.id != rd.id && r.reading_date == d) {
                            anyhow::bail!("Ya existe una lectura en esa fecha para este registro");
                        }
                        self.db.update_reading_fields(rd.id, d, rd.value, rd.note.as_deref())?;
                        let after = self.db.list_readings(reg.id)?;
                        new_row_idx = after.iter().position(|r| r.id == rd.id);
                    }
                    5 => {
                        if text.is_empty() { anyhow::bail!("El valor no puede quedar vacío"); }
                        let v = parse_user_value(&text).ok_or_else(|| anyhow::anyhow!("Valor inválido"))?;
                        if v < 0.0 { anyhow::bail!("El valor no puede ser negativo"); }
                        self.db.update_reading_fields(rd.id, rd.reading_date, v, rd.note.as_deref())?;
                    }
                    6 => {
                        let note = if text.is_empty() { None } else { Some(text.as_str()) };
                        self.db.update_reading_fields(rd.id, rd.reading_date, rd.value, note)?;
                    }
                    _ => {}
                }
            }
            Ok(())
        })();

        match res {
            Ok(()) => {
                self.sheet_edit = None;
                if col == 1 {
                    if let Some(now_m) = self.db.get_meter(meter.id).ok().flatten() {
                        self.sync_group_context(&now_m);
                    }
                }
                self.backup_after_change();
                let readings_now = self.db.list_readings(reg.id).map(|v| v.len()).unwrap_or(0);
                if let Some(idx) = new_row_idx {
                    self.sheet_row = idx.min(readings_now);
                } else {
                    self.sheet_row = self.sheet_row.min(readings_now);
                }
                if let Some(m) = saved_msg {
                    self.toast(m, ToastKind::Ok);
                }
            }
            Err(e) => {
                self.toast(format!("✖ {e}"), ToastKind::Err);
            }
        }
    }

    fn confirm_delete_sheet_reading(&mut self) {
        let Some(reg) = self.selected_register() else { return };
        let readings = self.db.list_readings(reg.id).unwrap_or_default();
        if self.sheet_row >= readings.len() {
            self.toast("Fila vacía: escribe fecha y valor para crear una lectura", ToastKind::Info);
            return;
        }
        let r = &readings[self.sheet_row];
        self.overlay = Some(Overlay::Confirm {
            title: "Borrar lectura de la hoja".into(),
            message: format!(
                "¿Borrar la lectura de {} del {} ({})?",
                reg.name,
                r.reading_date.format("%d %b %Y"),
                fmt_num(r.value, 3)
            ),
            action: ConfirmAction::DeleteReading { id: r.id, label: format!("{} {}", reg.name, r.reading_date) },
        });
    }

    pub fn toggle_language(&mut self) {
        let next = if crate::i18n::is_en() { "es" } else { "en" };
        self.config.language = next.to_string();
        crate::i18n::set_language(next);
        if let Err(e) = save_config(&self.paths.config_path, &self.config) {
            self.toast(format!("No se pudo guardar la configuración: {e}"), ToastKind::Err);
        }
        let msg = format!("Idioma: {}", crate::i18n::language_display());
        self.toast(msg, ToastKind::Info);
    }

    pub fn readings_desc(&self, register_id: i64) -> Vec<Reading> {
        let mut r = self.db.list_readings(register_id).unwrap_or_default();
        r.reverse();
        r
    }

    pub fn fmt_backup_count(&self) -> usize {
        std::fs::read_dir(self.backup_dir())
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| {
                        e.file_name()
                            .to_str()
                            .map(|n| n.starts_with("letocons-") && n.ends_with(".sqlite3"))
                            .unwrap_or(false)
                    })
                    .count()
            })
            .unwrap_or(0)
    }
}

fn parse_opt_num(s: &str) -> anyhow::Result<Option<f64>> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    parse_user_value(s)
        .map(Some)
        .ok_or_else(|| anyhow::anyhow!("número inválido: '{}'", s.trim()))
}

/// Preferred number of display digits for OCR ranking (6 for CFE LCDs, 0 = any).
pub fn expected_digits(m: &Meter) -> usize {
    if m.kind == MeterKind::Electricity && (m.meter_type == "digital" || m.meter_type == "bidirectional") {
        6
    } else {
        0
    }
}

/// Extract a date from a phone-style filename such as `20260315_101500.heic`.
pub fn date_from_filename(name: &str) -> Option<NaiveDate> {
    let stem = Path::new(name).file_name()?.to_str()?;
    let d = stem.split('_').next()?;
    if d.len() < 8 || !d[0..8].chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    NaiveDate::from_ymd_opt(d[0..4].parse().ok()?, d[4..6].parse().ok()?, d[6..8].parse().ok()?)
}

/// Rough "how much real text does this OCR pass contain" score, used to pick an orientation
/// when no configured serial matches (e.g. water meters with unreadable serials).
fn serial_text_quality(text: &str) -> usize {
    // Same scoring as Android `serialTokens`: distinct normalized tokens of length 4..=24.
    let mut seen: Vec<String> = Vec::new();
    for raw in text.split_whitespace() {
        let norm = normalize_serial(raw);
        if (4..=24).contains(&norm.len()) && !seen.iter().any(|t| t == &norm) {
            seen.push(norm);
        }
    }
    seen.iter().map(|t| t.len() + 2).sum()
}

/// Pick the orientation whose OCR text gives the best serial evidence (confident match first,
/// then best partial serial guess). When nothing matches an existing meter (new meter imported
/// from a photo, like Android's "Crear medidor nuevo con esta serie"), prefer an orientation
/// that yields a plausible printed `CFE <serial>` candidate so the new-meter form is prefilled
/// with the serial instead of rotated OCR noise. Remaining ties use text quality, then earliest
/// scan (so an upright photo stays at 0°).
fn choose_serial_rotation(scans: &[(u32, String)], meters: &[Meter]) -> (u32, SerialMatchResult, String) {
    let mut best: Option<(u32, SerialMatchResult, String, (u8, u32, u8, usize))> = None;
    for (rotation, text) in scans {
        let result = match_serial_text(text, meters);
        let top = result.guesses.first().map(|g| g.score).unwrap_or(0);
        let tier = if result.confident_meter_id.is_some() {
            2
        } else if !result.guesses.is_empty() {
            1
        } else {
            0
        };
        let cfe_candidate = suggest_serial_from_text(text)
            .first()
            .map(|s| s.starts_with("CFE "))
            .unwrap_or(false) as u8;
        let key = (tier, top, cfe_candidate, serial_text_quality(text));
        if best.as_ref().map(|(_, _, _, k)| key > *k).unwrap_or(true) {
            best = Some((*rotation, result, text.clone(), key));
        }
    }
    match best {
        Some((rotation, result, text, _)) => (rotation, result, text),
        None => (0, SerialMatchResult::default(), String::new()),
    }
}

fn is_image_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("jpg" | "jpeg" | "png" | "heic" | "heif" | "webp" | "tif" | "tiff" | "bmp")
    )
}

fn clean_dropped_token(raw: &str) -> String {
    let mut s = raw.trim().trim_matches('"').trim_matches('\'').to_string();
    if let Some(rest) = s.strip_prefix("file://") {
        s = rest.to_string();
    }
    s.replace("\\ ", " ").trim_matches('"').trim_matches('\'').to_string()
}

/// Split one line of dropped paths into tokens, respecting single/double quotes and backslash escapes.
fn split_path_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), ch) if ch == q => quote = None,
            (Some(_), ch) => cur.push(ch),
            (None, '\'') | (None, '"') => quote = Some(c),
            (None, '\\') => {
                if let Some(&next) = chars.peek() {
                    if next == ' ' || next == '\\' || next == '\'' || next == '"' {
                        cur.push(next);
                        chars.next();
                    } else {
                        cur.push('\\');
                    }
                } else {
                    cur.push('\\');
                }
            }
            (None, ch) if ch.is_whitespace() => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            (None, ch) => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn collect_images_into(dir: &Path, depth: usize, out: &mut Vec<String>, warnings: &mut Vec<String>) {
    if depth > 4 || out.len() >= 300 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        warnings.push(format!("No se pudo leer la carpeta {}", dir.display()));
        return;
    };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if out.len() >= 300 {
            warnings.push("Se alcanzó el límite de 300 fotos por lote".into());
            break;
        }
        if p.is_dir() {
            collect_images_into(&p, depth + 1, out, warnings);
        } else if is_image_path(&p) {
            out.push(p.to_string_lossy().to_string());
        }
    }
}

/// Parse the batch input (multiline paths, dragged files, folders) into a list of image files.
/// Missing paths and non-image files are reported in `warnings` and skipped.
pub fn collect_batch_paths(input: &str) -> (Vec<String>, Vec<String>) {
    let mut out: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // A whole line that already is an existing path may contain spaces without quotes.
        let whole = clean_dropped_token(line);
        let tokens: Vec<String> = if !whole.is_empty() && Path::new(&whole).exists() {
            vec![whole]
        } else {
            split_path_line(line).into_iter().map(|t| clean_dropped_token(&t)).filter(|t| !t.is_empty()).collect()
        };
        for token in tokens {
            if out.len() >= 300 {
                warnings.push("Se alcanzó el límite de 300 fotos por lote".into());
                return (out, warnings);
            }
            let p = Path::new(&token);
            if p.is_dir() {
                collect_images_into(p, 0, &mut out, &mut warnings);
            } else if p.is_file() {
                if is_image_path(p) {
                    out.push(p.to_string_lossy().to_string());
                } else {
                    warnings.push(format!("No es una imagen: {token}"));
                }
            } else {
                warnings.push(format!("No existe: {token}"));
            }
        }
    }
    // Deduplicate while preserving order.
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    (out, warnings)
}

/// Append pasted/dragged paths to the batch input, one cleaned path per line.
pub fn append_batch_paste(input: &mut String, text: &str) {
    let cleaned: Vec<String> = text
        .split(['\n', '\r'])
        .map(clean_dropped_token)
        .filter(|l| !l.is_empty())
        .collect();
    if cleaned.is_empty() {
        return;
    }
    if !input.is_empty() && !input.ends_with('\n') {
        input.push('\n');
    }
    input.push_str(&cleaned.join("\n"));
}

fn open_in_viewer(path: &str) {
    let _ = Command::new("xdg-open").arg(path).spawn();
}

/// Clean a path pasted from a terminal/file manager: trim, drop quotes, `file://`, and escaped spaces.
pub fn normalize_pasted_path(text: &str) -> String {
    let first = text.lines().map(|l| l.trim()).find(|l| !l.is_empty()).unwrap_or("");
    let mut s = first.trim().trim_matches('"').trim_matches('\'').to_string();
    if let Some(rest) = s.strip_prefix("file://") {
        s = rest.to_string();
    }
    s = s.replace("\\ ", " ");
    // A dragged file often arrives wrapped in single quotes by the terminal.
    s = s.trim_matches('"').trim_matches('\'').to_string();
    s
}

/// Format a date as e.g. `21 dic 2026` using Spanish month abbreviations.
pub fn fmt_date_es(d: NaiveDate) -> String {
    const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    format!("{:02} {} {}", d.day(), MONTHS[(d.month().saturating_sub(1)) as usize], d.year())
}

/// Short Spanish date: `14 dic`.
pub fn fmt_dm(d: NaiveDate) -> String {
    const M: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    format!("{:02} {}", d.day(), M[(d.month().saturating_sub(1)) as usize])
}

/// Short Spanish month and year: `dic 26`.
pub fn fmt_my(d: NaiveDate) -> String {
    const M: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"];
    format!("{} {:02}", M[(d.month().saturating_sub(1)) as usize], d.year() % 100)
}

/// Number of days in the month containing `d` and the weekday (Mon=0) of its first day.
pub fn month_grid(d: NaiveDate) -> (NaiveDate, u32, u32) {
    let first = NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d);
    let next = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap_or(first)
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap_or(first)
    };
    let days = (next - first).num_days() as u32;
    (first, days, first.weekday().num_days_from_monday())
}

/// Shift a date by whole months, clamping the day to the target month's length.
pub fn shift_months(d: NaiveDate, delta: i32) -> NaiveDate {
    let mut year = d.year();
    let mut month = d.month() as i32 + delta;
    while month > 12 {
        month -= 12;
        year += 1;
    }
    while month < 1 {
        month += 12;
        year -= 1;
    }
    let last = NaiveDate::from_ymd_opt(
        if month == 12 { year + 1 } else { year },
        if month == 12 { 1 } else { month as u32 + 1 },
        1,
    )
    .and_then(|n| n.pred_opt())
    .map(|n| n.day())
    .unwrap_or(28);
    NaiveDate::from_ymd_opt(year, month as u32, d.day().min(last)).unwrap_or(d)
}

/// Anchor date for the chart window given the granularity and how many periods we panned back.
pub fn chart_anchor(today: NaiveDate, gran: Granularity, offset: i32) -> NaiveDate {
    match gran {
        Granularity::Day => today - Duration::days(offset as i64),
        Granularity::Week => today - Duration::days(offset as i64 * 7),
        Granularity::Month => shift_months(today, -offset),
    }
}

/// Format a money amount as `$1,234.56` (negative as `-$1,234.56`).
pub fn fmt_money(v: f64) -> String {
    let neg = v < 0.0;
    let s = format!("{:.2}", v.abs());
    let (int_part, frac) = s.split_once('.').unwrap_or((&s, "00"));
    let mut grouped = String::new();
    let chars: Vec<char> = int_part.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(*c);
    }
    format!("{}${}.{}", if neg { "-" } else { "" }, grouped, frac)
}

/// Format a quantity with thousands separators and fixed decimals (trimmed when `trim` is true).
pub fn fmt_qty(v: f64, decimals: usize) -> String {
    let neg = v < 0.0;
    let s = format!("{:.*}", decimals, v.abs());
    let (int_part, frac) = match s.split_once('.') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (s.clone(), None),
    };
    let chars: Vec<char> = int_part.chars().collect();
    let mut grouped = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (chars.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(*c);
    }
    let mut out = format!("{}{}", if neg { "-" } else { "" }, grouped);
    if let Some(f) = frac {
        out.push('.');
        out.push_str(&f);
    }
    out
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_paths_from_multiline_quotes_and_folder() {
        let dir = std::env::temp_dir().join(format!("letocons-batch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a b.png"), b"x").unwrap();
        std::fs::write(dir.join("c.heic"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        let a = dir.join("a b.png");
        let c = dir.join("c.heic");
        let input = format!("{}\n'{}'\n", a.display(), c.display());
        let (paths, warnings) = collect_batch_paths(&input);
        assert_eq!(paths, vec![a.to_string_lossy().to_string(), c.to_string_lossy().to_string()]);
        assert!(warnings.is_empty());
        // A folder expands recursively to image files only.
        let (from_dir, _) = collect_batch_paths(&dir.to_string_lossy());
        assert_eq!(from_dir.len(), 2);
        // Bare CR from terminal pastes is accepted by append_batch_paste.
        let mut buf = String::new();
        append_batch_paste(&mut buf, &format!("{}\r{}", a.display(), c.display()));
        assert_eq!(buf.lines().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_meter(id: i64, name: &str, serial: &str) -> Meter {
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

    #[test]
    fn rotation_pick_prefers_confident_serial_over_upright_noise() {
        let meters = vec![test_meter(1, "Casa A", "DEMO852"), test_meter(2, "Casa B", "DEMO853")];
        let scans = vec![
            (0u32, "MEDIDOR DE kWh 120V 60Hz KVARH".to_string()),
            (90, "MIAL CFE DEMO852 CL 22NU".to_string()),
            (180, String::new()),
            (270, String::new()),
        ];
        let (rot, res, _) = choose_serial_rotation(&scans, &meters);
        assert_eq!(rot, 90);
        assert_eq!(res.confident_meter_id, Some(1));
    }

    #[test]
    fn rotation_pick_keeps_upright_when_serials_do_not_match() {
        let meters = vec![test_meter(1, "Casa A", "DEMO852")];
        let scans = vec![
            (0u32, "MEDIDOR DE kWh 120V 60Hz AUTOCONTENIDO KILOWATTHORAS".to_string()),
            (90, "XQ 12".to_string()),
            (180, String::new()),
            (270, "12 34".to_string()),
        ];
        let (rot, res, _) = choose_serial_rotation(&scans, &meters);
        assert_eq!(rot, 0);
        assert!(res.confident_meter_id.is_none());
    }

    #[test]
    fn rotation_pick_prefers_cfe_candidate_for_unmatched_photo() {
        let meters = vec![test_meter(1, "Casa A", "DEMO852")];
        let scans = vec![
            (0u32, "MAL MEDIDOR DE kWh CFE DEMO999 F623 22NU".to_string()),
            (180, "uonxauoosap 8HAD 349 4w".to_string()),
        ];
        let (rot, res, _) = choose_serial_rotation(&scans, &meters);
        assert_eq!(rot, 0);
        assert!(res.confident_meter_id.is_none());
    }

    #[test]
    fn rotation_pick_picks_rotated_confusable_match() {
        let meters = vec![test_meter(1, "Casa A", "DEMO852"), test_meter(2, "Casa B", "DEMO853")];
        let scans = vec![
            (0u32, "KVARH MEDIDOR 120V".to_string()),
            (90, String::new()),
            (180, "CFE DEMOB53 F623 22NU".to_string()),
            (270, String::new()),
        ];
        let (rot, res, _) = choose_serial_rotation(&scans, &meters);
        assert_eq!(rot, 180);
        assert_eq!(res.confident_meter_id, Some(2));
    }
}
