//! Runs the real interface without a window: keys go in, and the state is checked.

use std::path::PathBuf;
use std::time::Instant;

use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};

use super::*;

struct Bench {
    ctx: egui::Context,
    app: BookmarkApp,
    path: PathBuf,
    time: f64,
}

impl Bench {
    fn new(name: &str, bookmarks: usize) -> Self {
        let path = std::env::temp_dir().join(format!("mobe-ui-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (db, _) = Db::open(&path).unwrap();
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("BEGIN; DELETE FROM bookmarks; DELETE FROM folders;").unwrap();
        for f in 0..20 {
            conn.execute("INSERT INTO folders (id, name) VALUES (?1, ?2)", (f + 1, format!("Folder {f:02}"))).unwrap();
        }
        let now = chrono::Utc::now().timestamp();
        for i in 0..bookmarks as i64 {
            conn.execute(
                "INSERT INTO bookmarks (id, folder_id, title, url, notes, read_state, added_at, position)
                 VALUES (?1, ?2, ?3, ?4, '', 0, ?5, ?1)",
                (
                    i + 1,
                    i % 20 + 1,
                    format!("Page {i:05}"),
                    format!("https://site{}.example/page/{i}", i % 300),
                    now - i * 60,
                ),
            )
            .unwrap();
        }
        conn.execute_batch("COMMIT;").unwrap();
        drop(conn);
        db.set_setting("icons", "off").unwrap();
        let ctx = egui::Context::default();
        let app = BookmarkApp::with_db(&ctx, db);
        let mut bench = Bench { ctx, app, path, time: 0.0 };
        bench.frame(vec![]);
        bench.frame(vec![]);
        bench
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1120.0, 720.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).textures_delta.clear();
    }
}

impl Bench {
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let event = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        // Held modifiers come from the events themselves in this version of egui, or from the input.
        self.time += 0.1;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1120.0, 720.0))),
            time: Some(self.time),
            events: vec![Event::ModifiersChanged(modifiers), event(true)],
            ..Default::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).textures_delta.clear();
        self.frame(vec![event(false), Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn press(&mut self, key: Key) {
        self.key(key, Modifiers::NONE);
    }

    /// Places in the list of the selected bookmarks.
    fn selected(&self) -> Vec<usize> {
        let ids = self.app.visible_ids();
        self.app.selected_in_order().iter().filter_map(|id| ids.iter().position(|x| x == id)).collect()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", self.path.display()));
        }
    }
}

/// How long one frame takes with many bookmarks. Run with:
/// cargo test --release frame_time -- --ignored --nocapture
#[test]
#[ignore]
fn frame_time() {
    for n in [1_000, 10_000] {
        let mut b = Bench::new("speed", n);
        let start = Instant::now();
        for _ in 0..10 {
            b.frame(vec![]);
        }
        println!("{n} bookmarks: {:.1} ms per frame", start.elapsed().as_secs_f64() * 100.0);
    }
}

#[test]
fn arrow_keys_move_in_the_list() {
    let mut b = Bench::new("keys", 200);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [0]);
    b.press(Key::ArrowDown);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [2]);
    b.key(Key::ArrowDown, Modifiers::SHIFT);
    b.key(Key::ArrowDown, Modifiers::SHIFT);
    assert_eq!(b.selected(), [2, 3, 4], "Shift extends");
    b.key(Key::ArrowUp, Modifiers::SHIFT);
    b.key(Key::ArrowUp, Modifiers::SHIFT);
    b.key(Key::ArrowUp, Modifiers::SHIFT);
    assert_eq!(b.selected(), [1, 2], "and turns back past where it started");
    b.press(Key::ArrowUp);
    assert_eq!(b.selected(), [0]);
    b.press(Key::ArrowUp);
    assert_eq!(b.selected(), [0], "stops at the top");
    b.press(Key::PageDown);
    let page = b.selected()[0];
    assert!((5..15).contains(&page), "a page is what fits in the window: {page}");
    b.press(Key::End);
    assert_eq!(b.selected(), [199]);
    b.press(Key::Home);
    assert_eq!(b.selected(), [0]);
    b.press(Key::Escape);
    assert!(b.app.selected.is_empty(), "Esc clears the selection (and doesn't hang)");
}

#[test]
fn from_the_search_box_to_the_results() {
    let mut b = Bench::new("search", 200);
    b.app.focus_search = true;
    b.frame(vec![]);
    b.frame(vec![Event::Text("page 0001".into())]);
    b.frame(vec![]);
    assert_eq!(b.app.search, "page 0001");
    assert_eq!(b.app.visible_ids().len(), 11);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [0]);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [1], "the keyboard is in the list now");
    b.press(Key::Delete);
    assert_eq!(b.app.visible_ids().len(), 10, "the list follows changes");
    assert_eq!(b.app.lib.trash_bookmarks.len(), 1);
}

/// Every shortcut, with and without a selection, in every kind of list.
#[test]
fn shortcuts_never_hang() {
    let mut b = Bench::new("shortcuts", 60);
    let views = [View::All, View::Recent, View::Folder(1), View::ReadLater, View::Duplicates, View::Links, View::Trash];
    for view in views {
        b.app.view = view;
        for key in [Key::ArrowDown, Key::End, Key::F2, Key::Escape, Key::Delete, Key::PageUp, Key::Escape] {
            b.press(key);
        }
        for key in [Key::A, Key::Z, Key::N, Key::Escape, Key::F, Key::Escape] {
            b.key(key, Modifiers::COMMAND);
            b.press(Key::Escape);
        }
    }
    assert_eq!(b.app.lib.bookmarks.len(), 60, "Ctrl+Z brought back each deleted bookmark");
}
