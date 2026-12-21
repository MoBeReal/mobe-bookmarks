// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use mobe_bookmarks::{APP_NAME, ICON_PNG, app, database_path, db};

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

    let icon = eframe::icon_data::from_png_bytes(ICON_PNG).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_title(APP_NAME)
            .with_inner_size([1120.0, 720.0])
            .with_min_inner_size([780.0, 480.0]),
        ..Default::default()
    };

    match open_database() {
        Ok(database) => {
            eframe::run_native(APP_NAME, options, Box::new(move |cc| Ok(Box::new(app::BookmarkApp::new(cc, database)))))
        }
        Err(message) => eframe::run_ui_native(APP_NAME, options, move |ui, _frame| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("MoBe Bookmarks could not start");
                ui.add_space(8.0);
                ui.label(&message);
            });
        }),
    }
}
