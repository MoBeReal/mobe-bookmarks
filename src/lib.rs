//! MoBe Bookmarks: the code shared by the app and its browser helper
//! (`mobe-bookmarks-host`, which the browser extension talks to).

pub mod app;
pub mod backups;
pub mod bridge;
pub mod browsers;
pub mod cleanurl;
pub mod db;
pub mod export;
pub mod favicons;
pub mod importer;
pub mod linkcheck;
pub mod lookback;
pub mod offline;
pub mod pagetext;
pub mod pictures;
pub mod search;
pub mod sessions;
pub mod suggest;
pub mod theme;
pub mod undo;
pub mod updates;
pub mod vault;
pub mod wayback;
pub mod widgets;

use std::path::PathBuf;

/// The app's icon, for the window, the taskbar and the sidebar.
pub const ICON_PNG: &[u8] = include_bytes!("../assets/icon_256.png");

pub const APP_NAME: &str = "MoBe Bookmarks";

/// The app's data folder: %APPDATA%\MoBe Bookmarks on Windows.
pub fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join(APP_NAME)
}

/// Where the database lives: %APPDATA%\MoBe Bookmarks\bookmarks.db on Windows.
/// Set MOBE_BOOKMARKS_DB to use a different file (handy for testing).
pub fn database_path() -> std::io::Result<PathBuf> {
    if let Ok(p) = std::env::var("MOBE_BOOKMARKS_DB") {
        return Ok(PathBuf::from(p));
    }
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("bookmarks.db"))
}
