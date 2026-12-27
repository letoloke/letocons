mod app;
mod config;
mod i18n;
pub use letocons_ocr as ocr;
mod theme;
mod ui;

use anyhow::{Context, Result};
use app::App;
use clap::{Parser, Subcommand};
use config::{load_config, Config, Paths};
use letocons_core::analysis::missing_alerts;
use letocons_core::db::Db;
use letocons_core::exchange::*;
use letocons_core::model::{parse_date, fmt_num};
use letocons_core::seed;
use letocons_core::tariff::{meter_cost_for_range, cycle_for_meter};
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::Terminal;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(name = "letocons", version, about = "Monitor btop-style de consumo de medidores de luz y agua", long_about = None)]
struct Cli {
    /// Carpeta de datos (por defecto ~/.local/share/letocons o $LETOCONS_DATA_DIR)
    #[arg(long, global = true)]
    data_dir: Option<String>,
    /// Archivo de configuración (por defecto ~/.config/letocons/config.toml)
    #[arg(long, global = true)]
    config: Option<String>,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Abre la interfaz TUI (predeterminado)
    Tui,
    /// Revisa lecturas faltantes y envía notificaciones de escritorio (para systemd timer)
    Remind {
        /// Fecha de referencia AAAA-MM-DD (por defecto hoy)
        #[arg(long)]
        today: Option<String>,
        /// Solo muestra lo que haría, sin notificar ni marcar avisos
        #[arg(long)]
        dry_run: bool,
        /// No enviar notify-send (imprime el resultado)
        #[arg(long)]
        no_notify: bool,
    },
    /// Importa un CSV/TSV/Excel o un paquete .letocons.zip
    Import {
        archivo: PathBuf,
        /// Medidor por defecto para archivos con una sola columna de valores
        #[arg(long)]
        meter: Option<String>,
        /// Previsualiza sin escribir
        #[arg(long)]
        dry_run: bool,
    },
    /// Exporta lecturas a CSV (o a un paquete .letocons.zip si el archivo termina en .zip)
    Export { archivo: PathBuf },
    /// Exporta o importa paquetes .letocons.zip para Android
    Bundle {
        #[command(subcommand)]
        cmd: BundleCmd,
    },
    /// Carga los medidores y lecturas de demostración
    Seed,
    /// Crea un respaldo SQLite ahora en la carpeta configurada
    Backup,
    /// Purga fotos de auditoría con más de 90 días
    PurgePhotos,
    /// Prueba el OCR de una foto e imprime los candidatos
    Ocr { foto: PathBuf },
    /// Muestra rutas, conteos y herramientas disponibles
    Doctor,
}

#[derive(Subcommand, Debug)]
enum BundleCmd {
    /// Exporta un paquete .letocons.zip
    Export {
        archivo: PathBuf,
        /// Incluye solo lecturas desde esta fecha AAAA-MM-DD
        #[arg(long)]
        since: Option<String>,
    },
    /// Importa un paquete .letocons.zip (combina; solo sobrescribe lecturas más nuevas)
    Import {
        archivo: PathBuf,
        #[arg(long)]
        dry_run: bool,
    },
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("letocons: error: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    let cli = Cli::parse();
    let paths = Paths::resolve(cli.data_dir.as_deref(), cli.config.as_deref());
    match cli.command.unwrap_or(Commands::Tui) {
        Commands::Tui => run_tui(paths),
        Commands::Remind { today, dry_run, no_notify } => cmd_remind(&paths, today.as_deref(), dry_run, no_notify),
        Commands::Import { archivo, meter, dry_run } => cmd_import(&paths, &archivo, meter.as_deref(), dry_run),
        Commands::Export { archivo } => cmd_export(&paths, &archivo),
        Commands::Bundle { cmd } => match cmd {
            BundleCmd::Export { archivo, since } => cmd_bundle_export(&paths, &archivo, since.as_deref()),
            BundleCmd::Import { archivo, dry_run } => cmd_bundle_import(&paths, &archivo, dry_run),
        },
        Commands::Seed => cmd_seed(&paths),
        Commands::Backup => cmd_backup(&paths),
        Commands::PurgePhotos => cmd_purge(&paths),
        Commands::Ocr { foto } => cmd_ocr(&paths, &foto),
        Commands::Doctor => cmd_doctor(&paths),
    }
}

fn open_db(paths: &Paths) -> Result<Db> {
    std::fs::create_dir_all(&paths.data_dir)?;
    Ok(Db::open(&paths.db_path)?)
}

fn cmd_seed(paths: &Paths) -> Result<()> {
    let db = open_db(paths)?;
    let n = seed::seed_meters(&db)?;
    println!("Medidores de demostración creados: {n}");
    let cfg = load_config(&paths.config_path, &paths.data_dir);
    let backup_dir = cfg.backup_dir(&paths.data_dir);
    std::fs::create_dir_all(&backup_dir)?;
    let snap = backup_dir.join(format!("letocons-{}.sqlite3", backup_stamp()));
    db.backup_to(&snap)?;
    // Mirror photos once.
    let dst = backup_dir.join("photos");
    std::fs::create_dir_all(&dst)?;
    if let Ok(rd) = std::fs::read_dir(&paths.photos_dir) {
        for e in rd.flatten() {
            let target = dst.join(e.file_name());
            if !target.exists() {
                let _ = std::fs::copy(e.path(), target);
            }
        }
    }
    println!("Respaldo: {}", snap.display());
    Ok(())
}

fn cmd_remind(paths: &Paths, today: Option<&str>, dry_run: bool, no_notify: bool) -> Result<()> {
    let db = open_db(paths)?;
    let cfg = load_config(&paths.config_path, &paths.data_dir);
    let today = match today {
        Some(s) => parse_date(s).with_context(|| format!("fecha inválida: {s}"))?,
        None => chrono::Local::now().date_naive(),
    };
    let alerts = missing_alerts(&db, today)?;
    if alerts.is_empty() {
        println!("Sin lecturas faltantes (más de un día) al {}.", today);
        return Ok(());
    }
    let env_no_notify = std::env::var("LETOCONS_NO_NOTIFY").ok().as_deref() == Some("1");
    let can_notify = !dry_run && !no_notify && cfg.notifications && !env_no_notify;
    let mut sent = 0;
    let today_s = today.format("%Y-%m-%d").to_string();
    for a in &alerts {
        let key = format!("notified:missing:{}:{}", a.meter_id, today_s);
        if db.get_meta(&key)?.is_some() {
            if dry_run {
                println!("[ya avisado] {}: {}", a.title(), a.body());
            }
            continue;
        }
        println!("{}: {}", a.title(), a.body());
        if can_notify {
            let ok = Command::new("notify-send")
                .arg("-a")
                .arg("letocons")
                .arg(a.title())
                .arg(a.body())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                db.set_meta(&key, "1")?;
                sent += 1;
            }
        }
    }
    println!(
        "{} medidor(es) con lectura faltante · {} notificación(es) enviada(s){}",
        alerts.len(),
        sent,
        if dry_run { " · simulación" } else { "" }
    );
    Ok(())
}

fn cmd_import(paths: &Paths, file: &Path, meter: Option<&str>, dry_run: bool) -> Result<()> {
    let db = open_db(paths)?;
    let is_zip = file.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false);
    if is_zip {
        let rep = import_bundle(&db, &paths.data_dir, file, dry_run)?;
        println!("Paquete {}: {}", if dry_run { "previsualizado" } else { "importado" }, rep.summary());
        if let Some(n) = &file.file_name() {
            let _ = n;
        }
    } else {
        let rep = import_file(&db, file, meter, dry_run)?;
        println!("{}: {}", if dry_run { "Previsualización" } else { "Importado" }, rep.summary());
        for w in &rep.warnings {
            println!("  aviso: {w}");
        }
    }
    Ok(())
}

fn cmd_export(paths: &Paths, file: &Path) -> Result<()> {
    let db = open_db(paths)?;
    let is_zip = file.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false);
    if is_zip {
        let rep = export_bundle(&db, &paths.data_dir, file, None)?;
        println!("Paquete exportado (sin fotos): {} medidores, {} registros, {} lecturas → {}", rep.meters, rep.registers, rep.readings, file.display());
    } else {
        let n = export_csv(&db, file)?;
        println!("{n} lecturas exportadas a {}", file.display());
    }
    Ok(())
}

fn cmd_bundle_export(paths: &Paths, file: &Path, since: Option<&str>) -> Result<()> {
    let db = open_db(paths)?;
    let since = match since {
        Some(s) => Some(parse_date(s).with_context(|| format!("fecha inválida: {s}"))?),
        None => None,
    };
    let rep = export_bundle(&db, &paths.data_dir, file, since)?;
    println!("Paquete exportado (sin fotos): {} medidores, {} registros, {} lecturas → {}", rep.meters, rep.registers, rep.readings, file.display());
    Ok(())
}

fn cmd_bundle_import(paths: &Paths, file: &Path, dry_run: bool) -> Result<()> {
    let db = open_db(paths)?;
    let rep = import_bundle(&db, &paths.data_dir, file, dry_run)?;
    println!("Paquete {}: {}", if dry_run { "previsualizado" } else { "importado" }, rep.summary());
    Ok(())
}

fn cmd_backup(paths: &Paths) -> Result<()> {
    let db = open_db(paths)?;
    let cfg = load_config(&paths.config_path, &paths.data_dir);
    let dir = cfg.backup_dir(&paths.data_dir);
    std::fs::create_dir_all(&dir)?;
    let snap = dir.join(format!("letocons-{}.sqlite3", backup_stamp()));
    db.backup_to(&snap)?;
    println!("Respaldo creado: {}", snap.display());
    Ok(())
}

fn cmd_purge(paths: &Paths) -> Result<()> {
    let db = open_db(paths)?;
    let n = seed::purge_due_photos(&db, &paths.data_dir, &chrono::Utc::now().to_rfc3339())?;
    println!("Fotos purgadas: {n}");
    Ok(())
}

fn cmd_ocr(paths: &Paths, file: &Path) -> Result<()> {
    let res = ocr::ocr_photo(file)?;
    println!("Candidatos de lectura ({}):", res.candidates.len());
    for c in &res.candidates {
        println!("  {:>10}  score {:>6.1}  conf {:>5.1}  variantes {}", c.digits, c.score, c.confidence, c.variants);
    }
    for e in &res.excerpts {
        println!("  · {e}");
    }
    println!("--- Serie (texto OCR) ---");
    match ocr::ocr_serial_text(file) {
        Ok(text) => {
            println!("{}", text.replace('\n', " | "));
            if paths.db_path.exists() {
                if let Ok(db) = Db::open(&paths.db_path) {
                    let meters = db.list_meters(false)?;
                    let m = letocons_core::serial::match_serial_text(&text, &meters);
                    println!("Trozos: {}", m.tokens.join(" · "));
                    for g in &m.guesses {
                        println!(
                            "  {} → medidor {} ({}) · {} {}",
                            g.matched_text,
                            g.meter_id,
                            meters.iter().find(|x| x.id == g.meter_id).map(|x| x.name.as_str()).unwrap_or("?"),
                            g.kind.label_es(),
                            g.score
                        );
                    }
                    if let Some(id) = m.confident_meter_id {
                        println!("Confianza automática: medidor {} ({})", id, meters.iter().find(|x| x.id == id).map(|x| x.name.as_str()).unwrap_or("?"));
                    } else if m.ambiguous {
                        println!("Confianza automática: ambigua (elige el humano)");
                    } else {
                        println!("Confianza automática: ninguna (elige el humano)");
                    }
                }
            }
        }
        Err(e) => println!("Error OCR de serie: {e}"),
    }
    Ok(())
}

fn cmd_doctor(paths: &Paths) -> Result<()> {
    println!("letocons {}", env!("CARGO_PKG_VERSION"));
    println!("Datos:   {}", paths.data_dir.display());
    println!("DB:      {}", paths.db_path.display());
    println!("Fotos:   {}", paths.photos_dir.display());
    println!("Config:  {}", paths.config_path.display());
    if paths.db_path.exists() {
        let db = Db::open(&paths.db_path)?;
        let meters = db.list_meters(true)?;
        let readings = db.list_all_readings()?;
        let photos = db.list_photos()?;
        println!("Contenido: {} medidores ({} activos), {} lecturas, {} fotos", meters.len(), meters.iter().filter(|m| !m.archived).count(), readings.len(), photos.len());
        let today = chrono::Local::now().date_naive();
        for m in meters.iter().filter(|m| !m.archived).take(3) {
            if let Ok(Some(c)) = cycle_for_meter(&db, m.id, today) {
                let cost = meter_cost_for_range(&db, m.id, c.start, today.min(c.last_day()))?;
                println!("  {} · ciclo {}→{} · costo {}", m.name, c.start, c.last_day(), fmt_num(cost.total, 2));
            }
        }
    } else {
        println!("La base de datos aún no existe (se crea al abrir la TUI o ejecutar `letocons seed`).");
    }
    for tool in ["magick", "heif-convert", "tesseract", "notify-send", "hyprctl"] {
        let found = Command::new("sh").arg("-c").arg(format!("command -v {tool}")).output().map(|o| o.status.success()).unwrap_or(false);
        println!("  {:<14} {}", tool, if found { "disponible" } else { "no encontrado" });
    }
    Ok(())
}

fn run_tui(paths: Paths) -> Result<()> {
    if !io::stdout().is_terminal() {
        anyhow::bail!("letocons TUI necesita una terminal interactiva; usa `letocons --help` para los comandos");
    }
    let cfg = load_config(&paths.config_path, &paths.data_dir);
    let mut app = App::new(paths, cfg)?;
    enable_raw_mode().context("no se pudo activar el modo raw")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste).context("no se pudo preparar la terminal")?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;
    let res = tui_loop(&mut terminal, &mut app);
    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture, DisableBracketedPaste);
    let _ = terminal.show_cursor();
    res
}

fn tui_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    loop {
        app.tick();
        terminal.draw(|f| app.draw(f))?;
        if app.has_pending_ocr() {
            // The busy overlay is already on screen; run the blocking OCR job, then redraw.
            app.run_pending_ocr();
            continue;
        }
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => app.on_key(key),
                Event::Mouse(m) => app.on_mouse(m),
                Event::Paste(text) => app.on_paste(&text),
                _ => {}
            }
        }
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

#[allow(dead_code)]
fn _keep_config_type_used(_: Config) {}
