mod ai;
mod app;
mod config;
mod imageutil;
mod lang;
mod photo;
mod theme;
mod views;
mod views_photo;
mod widgets;

use anyhow::Result;
use app::GuiApp;
use config::{load_config, Paths};
use eframe::egui;

struct Options {
    data_dir: Option<String>,
    config: Option<String>,
    photos: Vec<std::path::PathBuf>,
    show_version: bool,
    show_help: bool,
}

fn parse_args() -> Options {
    let mut opts = Options {
        data_dir: None,
        config: None,
        photos: Vec::new(),
        show_version: false,
        show_help: false,
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => opts.show_version = true,
            "--help" | "-h" => opts.show_help = true,
            "--data-dir" => {
                i += 1;
                opts.data_dir = args.get(i).cloned();
            }
            "--config" => {
                i += 1;
                opts.config = args.get(i).cloned();
            }
            "--photos" => {
                i += 1;
                while i < args.len() && !args[i].starts_with("--") {
                    opts.photos.push(std::path::PathBuf::from(&args[i]));
                    i += 1;
                }
                continue;
            }
            other if !other.starts_with("--") => opts.photos.push(std::path::PathBuf::from(other)),
            _ => {}
        }
        i += 1;
    }
    opts
}

fn main() -> Result<()> {
    let opts = parse_args();
    if opts.show_version {
        println!("letocons-gui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if opts.show_help {
        println!(
            "letocons-gui {}\n\nUso: letocons-gui [--data-dir DIR] [--config FILE] [--photos FOTO...]\n\nApp de escritorio gráfica para letocons (Rust + egui).\nComparte la base SQLite, fotos y paquetes .letocons.zip con letocons (TUI) y Android.\nCon --photos (o rutas de imágenes) abre directamente el lote de fotos.",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let paths = Paths::resolve(opts.data_dir.as_deref(), opts.config.as_deref());
    let config = load_config(&paths.config_path, &paths.data_dir);
    let initial_photos = opts.photos;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400.0, 900.0])
            .with_min_inner_size([1020.0, 660.0])
            .with_title("letocons"),
        ..Default::default()
    };
    let res = eframe::run_native(
        "letocons",
        options,
        Box::new(move |cc| {
            let app = GuiApp::new(cc, paths, config, initial_photos).map_err(|e| e.to_string())?;
            Ok(Box::new(app))
        }),
    );
    res.map_err(|e| anyhow::anyhow!(e.to_string()))?;
    Ok(())
}

impl eframe::App for GuiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
        let delay = if self.batch.is_some() { 100 } else { 500 };
        ctx.request_repaint_after(std::time::Duration::from_millis(delay));
    }
}
