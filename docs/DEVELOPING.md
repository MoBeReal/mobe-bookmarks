# Developing MoBe Bookmarks

Needs Rust 1.95 or newer and, on Windows, the Visual Studio C++ Build Tools.

- `cargo build --release` makes both the app and the helper for the browser extension. `cargo run --release` alone doesn't make the helper.
- `cargo test` runs the tests, including ones that use the real interface without a window.
- Set `MOBE_BOOKMARKS_DB` to use another data file while trying things out.
- On Linux, the data is in `~/.local/share/MoBe Bookmarks`.

## Code

- `src/main.rs`: startup and window; `src/lib.rs`: what the app and the helper share, data folder
- `src/host/main.rs`: the helper program the browser extension talks to
- `src/bridge.rs`: the helper's requests (look up, save, edit, remove a page; save a note)
- `src/search.rs`: the search box's words and filters
- `src/suggest.rs`: tag suggestions
- `src/pagetext.rs`: the text of the offline copies, for searching
- `src/app/searches_ui.rs`, `src/app/tags_ui.rs`: saved searches; merging and removing tags
- `src/undo.rs`: undo and redo
- `src/vault.rs`, `src/app/protected_ui.rs`: the protected folder: encryption and moving things; its window
- `src/app/collections_ui.rs`, `src/app/notes_ui.rs`: collections; writing notes
- `src/app/cards_ui.rs`, `src/pictures.rs`: the card view; fetching and keeping page pictures
- `src/app/board_ui.rs`: a collection as a board
- `src/app/connections_ui.rs`: connecting notes and bookmarks
- `src/app/export_ui.rs`: exporting a collection
- `src/wayback.rs`, `src/app/rescue_ui.rs`: finding copies of dead pages in the Wayback Machine
- `src/offline.rs`, `src/app/offline_ui.rs`: offline copies of pages
- `src/app/settings_ui.rs`: the Settings dialog, and the bar for several selected bookmarks
- `src/updates.rs`, `src/app/update_ui.rs`: checking GitHub for a new version, and installing it
- `src/app/ui_tests.rs`: tests that run the real interface without a window
- `src/browsers.rs`: Connect browsers: installs the extension's files and registers the helper
- `assets/`: the icon; `assets/draw_icon.py` draws it, `build.rs` puts it in the Windows .exe
- `extension/`: the browser extension (built into the app, which writes it out when connecting)
- `src/app/browser_ui.rs`: the Browser extension dialog, and noticing saves from the browser
- `.github/workflows/build.yml`: the automatic Windows build and release
- `src/db.rs`: SQLite storage, data model, import and duplicate detection
- `src/importer.rs`: finds browsers and reads Chromium, Firefox and HTML bookmark formats
- `src/sessions.rs`: reads open tabs from Chromium/Opera session files
- `src/cleanurl.rs`, `src/app/cleanup_ui.rs`: leaving tracking codes out of links; cleaning up saved ones
- `src/linkcheck.rs`: checks links in background threads
- `src/backups.rs`, `src/export.rs`: automatic backups; HTML, JSON and Markdown export
- `src/favicons.rs`, `src/app/icons.rs`: fetching, storing and drawing website icons
- `src/app/links_ui.rs`, `src/app/trash_ui.rs`: the link-check progress and the Trash view
- `src/app.rs`: the window: sidebar, list, dialogs
- `src/app/import_ui.rs`: the Import bookmarks dialog
- `src/theme.rs`: colours, fonts (Segoe UI on Windows), egui style
- `src/widgets.rs`: custom-painted widgets (rows, pills, icons, buttons)
- `src/lookback.rs`, `src/app/lookback_ui.rs`: Look back

## Releases

1. Set the version in `Cargo.toml` and `extension/manifest.json` (a test checks that they match), run `cargo build`, and add a section to `CHANGELOG.md`.
2. Commit and push, then push a matching tag, such as `v0.18.1`.

GitHub builds both programs and publishes the zip. It stops if the tag doesn't match the version.

## Ideas for later

- A Firefox version of the extension (Firefox needs extensions to be signed by Mozilla)
