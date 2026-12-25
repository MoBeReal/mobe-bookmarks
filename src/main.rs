// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use mobe_bookmarks::{APP_NAME, ICON_PNG, app, database_path, db, glass, updates};

fn open_database() -> Result<db::Db, String> {
    let path = database_path().map_err(|e| format!("Could not create the data folder: {e}"))?;
    let (mut database, fresh) = db::Db::open(&path).map_err(|e| format!("Could not open {}:\n{e}", path.display()))?;
    if fresh {
        database.seed_samples().map_err(|e| format!("Could not set up the database: {e}"))?;
    }
    Ok(database)
}

fn main() -> eframe::Result {
    // The link checker's secure connections use the "ring" crypto library, which builds
    // without extra tools on Windows. (rustls marks it deprecated only because it lacks
    // post-quantum key exchange, which doesn't matter for checking links.)
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let result = start();
    // The window is closed and everything is saved: the new version can take over.
    updates::restart_if_asked();
    result
}

fn start() -> eframe::Result {
    match open_database() {
        Ok(database) => {
            let path = database.path().to_path_buf();
            let glass = glass::start(&database);
            let result = run(database, glass);
            match result {
                // It may only be the see-through window that this computer can't do.
                Err(_) if glass => {
                    let (database, _) = db::Db::open(&path).map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
                    glass::failed(&database);
                    run(database, false)
                }
                r => r,
            }
        }
        Err(message) => eframe::run_ui_native(APP_NAME, options(), move |ui, _frame| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("MoBe Bookmarks could not start");
                ui.add_space(8.0);
                ui.label(&message);
            });
        }),
    }
}

fn options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default())
            .with_title(APP_NAME)
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([780.0, 480.0]),
        // The window's size and position are remembered here, next to the bookmarks.
        persistence_path: database_path().ok().map(|p| p.with_file_name("window.ron")),
        ..Default::default()
    }
}

fn run(database: db::Db, see_through: bool) -> eframe::Result {
    let mut options = options();
    if see_through {
        glass::see_through(&mut options);
    }
    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::BookmarkApp::new(cc, database, see_through)))),
    )
}
