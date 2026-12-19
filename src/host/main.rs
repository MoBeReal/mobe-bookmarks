//! MoBe Bookmarks helper: the browser extension talks to this small program.
//!
//! The browser starts it when the extension needs it (it doesn't stay running), and talks to it
//! through its standard input and output. It reads and writes the same database as the app, so
//! saving from the browser works even when the app is closed.

use std::io;

use mobe_bookmarks::{bridge, database_path, db::Db};

fn main() {
    // Secure connections (reading a page's title) use the "ring" crypto library, like the app.
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut db = database_path()
        .map_err(|e| format!("Could not find the MoBe Bookmarks data folder: {e}"))
        .and_then(|path| Db::open(&path).map(|(db, _)| db).map_err(|e| format!("Could not open the bookmarks: {e}")));
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    if let Err(e) = bridge::serve(&mut db, &mut input, &mut output) {
        // Standard output belongs to the browser; problems go to the browser's log instead.
        eprintln!("mobe-bookmarks-host: {e}");
        std::process::exit(1);
    }
}
