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
        // Nothing that would use the network.
        for key in ["icons", "auto_check", "offline"] {
            db.set_setting(key, "off").unwrap();
        }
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

fn result(id: Id, status: LinkStatus, code: Option<u16>) -> crate::linkcheck::CheckResult {
    crate::linkcheck::CheckResult { id, status, code, final_url: None, detail: "x".into() }
}

#[test]
fn weekly_check_reports_only_newly_broken_links() {
    let mut b = Bench::new("weekly", 0);
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    // Nothing listens on port 9: every address "can't connect", as when a site is down.
    for id in 1..=6 {
        conn.execute(
            "INSERT INTO bookmarks (id, title, url, added_at) VALUES (?1, 'x', 'http://127.0.0.1:9/' || ?1, 1)",
            [id],
        )
        .unwrap();
    }
    drop(conn);
    b.app.reload();
    let save = |b: &mut Bench, r: &[crate::linkcheck::CheckResult]| {
        let r = b.app.db.save_link_results(r);
        b.app.write(r).unwrap();
    };
    save(
        &mut b,
        &[
            result(1, LinkStatus::Ok, Some(200)),
            result(2, LinkStatus::Broken, Some(404)),
            result(3, LinkStatus::Ok, Some(200)),
        ],
    );
    b.app.db.mark_links_ok(&[4]).unwrap();
    b.app.db.use_archived(&[(5, "https://web.archive.org/web/2020/http://x.example/".into(), "copy".into())]).unwrap();
    b.app.reload();

    // What a weekly check makes of its results.
    let mut results = vec![
        result(1, LinkStatus::Broken, Some(404)),
        result(2, LinkStatus::Broken, Some(404)),
        result(3, LinkStatus::Uncertain, None),
        result(6, LinkStatus::Uncertain, None),
    ];
    b.app.checking_weekly = true;
    b.app.new_broken_seen = false;
    b.app.note_newly_broken(&mut results);
    b.app.checking_weekly = false;
    assert_eq!(results.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 6], "a site that is down keeps its result");
    save(&mut b, &results);
    assert_eq!(b.app.newly_broken(), [1], "2 was broken already");
    b.frame(vec![]);
    b.app.load_new_broken();
    assert_eq!((b.app.newly_broken(), b.app.new_broken_seen), (vec![1], false), "survives a restart");
    b.app.apply(&b.ctx.clone(), Action::ShowNewlyBroken);
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), [1]);
    assert!(b.app.new_broken_seen);

    // A real run, a week later: skips the one marked as working and the archived copy.
    rusqlite::Connection::open(&b.path).unwrap().execute("UPDATE bookmarks SET last_checked = 1", []).unwrap();
    b.app.reload();
    b.app.start_weekly_check();
    assert_eq!(b.app.checker.as_ref().unwrap().total, 4);
    assert!(b.app.newly_broken().is_empty(), "last week's news is cleared");
    // Windows tries a refused connection again for about two seconds, so this can take a while.
    let started = Instant::now();
    while b.app.checker.is_some() && started.elapsed().as_secs() < 60 {
        b.frame(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(b.app.checker.is_none() && !b.app.checking_weekly);
    let status = |b: &Bench, id| b.app.lib.bookmark(id).unwrap().link_status;
    assert_eq!(status(&b, 3), LinkStatus::Ok);
    assert!(b.app.db.setting("auto_checked").is_some());

    // A check asked for by hand takes over from the weekly one.
    b.app.start_weekly_check();
    assert!(b.app.can_check());
    b.app.start_check(vec![1, 2]);
    assert!(!b.app.checking_weekly);
    assert_eq!(b.app.checker.as_ref().unwrap().total, 2);
}

#[test]
fn rescued_links_can_go_back() {
    let mut b = Bench::new("rescue", 5);
    let r = b.app.db.save_link_results(&[result(1, LinkStatus::Broken, Some(404))]);
    b.app.write(r).unwrap();
    let before = b.app.lib.bookmark(1).unwrap().url.clone();
    let copy = format!("https://web.archive.org/web/20190304112233/{before}");
    let r = b.app.db.use_archived(&[(1, copy.clone(), "Wayback Machine copy".into())]);
    b.app.write(r).unwrap();
    let x = b.app.lib.bookmark(1).unwrap();
    assert_eq!((x.url.as_str(), x.link_status), (copy.as_str(), LinkStatus::Ok));
    assert_eq!(x.domain(), "site0.example", "still shown under its own website");
    assert!(x.is_page(&before));
    b.app.search = "site:site0".into();
    b.frame(vec![]);
    assert!(b.app.visible_ids().contains(&1));
    b.app.apply(&b.ctx.clone(), Action::UseOriginal(vec![1]));
    let x = b.app.lib.bookmark(1).unwrap();
    assert_eq!((x.url.as_str(), x.original_url.as_deref()), (before.as_str(), None));
    assert_eq!(x.link_status, LinkStatus::Unchecked);
}

#[test]
fn offline_copies_follow_the_reading_list() {
    let mut b = Bench::new("offline", 3);
    // A folder of its own: copies are kept next to the database.
    let dir = std::env::temp_dir().join(format!("mobe-ui-offline-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    b.app.db.backup_to(&dir.join("bookmarks.db")).unwrap();
    b.app.db = Db::open(&dir.join("bookmarks.db")).unwrap().0;
    b.app.reload();
    let files = crate::offline::folder(b.app.db.path());
    std::fs::create_dir_all(&files).unwrap();
    let copy = |b: &Bench, id: Id, file: Option<&str>, manual| crate::db::OfflineCopy {
        url: b.app.lib.bookmark(id).unwrap().url.clone(),
        saved_at: 1,
        file: file.map(Into::into),
        error: file.is_none().then(|| "No article".into()),
        bytes: 10,
        manual,
    };
    let r = b.app.db.set_read_state(&[1, 2], ReadState::Unread);
    b.app.write(r).unwrap();
    for (id, name, manual) in
        [(1, "1-0000000a.html", false), (2, "2-0000000b.html", false), (3, "3-0000000c.html", true)]
    {
        std::fs::write(files.join(name), "page").unwrap();
        let c = copy(&b, id, Some(name), manual);
        b.app.record_copy(id, c);
    }
    // An update that fails keeps the copy there is.
    let c = copy(&b, 1, None, false);
    b.app.record_copy(1, c);
    assert!(b.app.copy_of(b.app.lib.bookmark(1).unwrap()).is_some());
    // Read and taken off the list: the copy goes at the next start. By hand: it stays.
    let r = b.app.db.set_read_state(&[1], ReadState::None);
    b.app.write(r).unwrap();
    b.app.tidy_offline();
    assert!(!files.join("1-0000000a.html").exists());
    assert!(files.join("2-0000000b.html").exists() && files.join("3-0000000c.html").exists());
    // A file that disappeared is noticed.
    std::fs::remove_file(files.join("2-0000000b.html")).unwrap();
    b.app.tidy_offline();
    assert_eq!(b.app.offline.len(), 1);
    // Windows doesn't delete a database that is still open.
    drop(b);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reading_list_by_age() {
    let mut b = Bench::new("age", 4);
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    for (id, days) in [(1, 0), (2, 20), (3, 100), (4, 500)] {
        conn.execute("UPDATE bookmarks SET read_state = 1, added_at = ?1 WHERE id = ?2", (days_ago(days) + 60, id))
            .unwrap();
    }
    drop(conn);
    b.app.reload();
    b.app.view = View::ReadLater;
    for (age, n) in Age::ALL.into_iter().zip([4, 1, 2, 2, 1, 1]) {
        b.app.age = age;
        b.frame(vec![]);
        assert_eq!(b.app.visible_ids().len(), n, "{}", age.label());
    }
}

/// Draws every dialog and the selection bar, with glass on and off.
#[test]
fn draws_everything() {
    let mut b = Bench::new("draw", 30);
    for glass in [true, false] {
        b.app.glass = glass;
        b.app.applied_dark = None;
        b.app.selected = vec![1, 2, 3];
        b.app.notify("Hello");
        b.frame(vec![]);
        b.frame(vec![]);
        let ctx = b.ctx.clone();
        for action in [Action::OpenSettings, Action::AddBookmark, Action::OpenBackups, Action::OpenUpdates] {
            b.app.apply(&ctx, action);
            b.frame(vec![]);
            b.frame(vec![]);
            assert!(b.app.dialog.is_some());
            b.press(Key::Escape);
            b.app.dialog = None;
        }
    }
}

#[test]
fn undo_and_redo() {
    let mut b = Bench::new("undo", 40);
    let ctx = b.ctx.clone();
    let folder = |b: &Bench, id: Id| b.app.lib.bookmark(id).unwrap().folder_id;
    let (first, second) = (folder(&b, 1), folder(&b, 2));
    b.app.apply(&ctx, Action::Move(vec![1, 2], Some(9)));
    assert!(b.app.toast.as_ref().unwrap().undo);
    b.app.apply(&ctx, Action::SetReadState(vec![1], ReadState::Unread));
    b.app.apply(&ctx, Action::Reorder { target: 9, after: false, ids: vec![1] });
    b.frame(vec![]);
    assert_eq!(b.app.undo.len(), 3);
    assert!(!b.app.toast.as_ref().unwrap().undo, "an older message can't undo a newer change");
    b.key(Key::Z, Modifiers::COMMAND);
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.lib.bookmark(1).unwrap().read_state, ReadState::None);
    assert_eq!(folder(&b, 1), Some(9));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((folder(&b, 1), folder(&b, 2)), (first, second));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.toast.as_ref().unwrap().message, "Nothing to undo");
    b.key(Key::Y, Modifiers::COMMAND);
    assert_eq!((folder(&b, 1), folder(&b, 2)), (Some(9), Some(9)));
    b.key(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(b.app.lib.bookmark(1).unwrap().read_state, ReadState::Unread);
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.lib.bookmark(1).unwrap().read_state, ReadState::None);
    assert!(b.app.toast.as_ref().unwrap().message.starts_with("Undone: Added to reading list"));

    // While typing, Ctrl+Z belongs to the text.
    b.app.focus_search = true;
    b.frame(vec![]);
    b.frame(vec![]);
    let steps = b.app.undo.len();
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.undo.len(), steps);

    // A save from the browser isn't part of what gets undone.
    let (mut other, _) = Db::open(&b.path).unwrap();
    crate::bridge::handle(
        &mut other,
        &serde_json::json!({"cmd": "quick_save", "url": "https://new.example/", "title": "New"}),
    );
    b.app.apply(&ctx, Action::TrashMany(vec![5]));
    b.app.apply(&ctx, Action::Undo);
    assert!(b.app.lib.bookmark(5).is_some());
    assert!(b.app.lib.bookmarks.iter().any(|x| x.title == "New"));
    b.app.apply(&ctx, Action::TagMany(vec![1], 999));
    assert!(b.app.dialog.is_none());
}

#[test]
fn cleaning_up_duplicates_from_the_list() {
    let mut b = Bench::new("clean", 10);
    let ctx = b.ctx.clone();
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    conn.execute("UPDATE bookmarks SET url = 'https://same.example/' WHERE id IN (1, 2, 3)", []).unwrap();
    conn.execute("UPDATE bookmarks SET url = 'https://twice.example/' WHERE id IN (4, 5)", []).unwrap();
    drop(conn);
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Duplicates));
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids().len(), 5);
    b.app.apply(&ctx, Action::KeepOnly(2));
    assert!(b.app.lib.bookmark(2).is_some() && b.app.lib.bookmark(1).is_none() && b.app.lib.bookmark(3).is_none());
    b.app.apply(&ctx, Action::AskCleanDuplicates);
    b.frame(vec![]);
    b.frame(vec![]);
    let Some(Dialog::Confirm { target: DeleteTarget::Duplicates, message, .. }) = &b.app.dialog else { panic!() };
    assert!(message.starts_with("1 page is saved more than once"), "{message}");
    b.app.dialog = None;
    let groups = b.app.lib.copies_to_merge();
    b.app.merge_copies(&groups);
    assert_eq!((b.app.lib.bookmarks.len(), b.app.extra_copies), (7, 0));
    b.key(Key::Z, Modifiers::COMMAND);
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((b.app.lib.bookmarks.len(), b.app.extra_copies), (10, 3));
}

#[test]
fn minimized_windows_keep_their_place() {
    #[derive(Default)]
    struct Store(HashMap<String, String>);
    impl eframe::Storage for Store {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.into(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }
    let mut store = Store::default();
    let minimized = "(normal_geometry:(outer_position_pixels:Some((x:-32000.0,y:-32000.0))))";
    store.0.insert(WINDOW_KEY.into(), minimized.into());
    assert_eq!(keep_window_place(&mut store, None), None);
    assert!(store.0.is_empty(), "never opens off the screen");
    store.0.insert(WINDOW_KEY.into(), "good".into());
    let place = keep_window_place(&mut store, None);
    store.0.insert(WINDOW_KEY.into(), minimized.into());
    assert_eq!(keep_window_place(&mut store, place).as_deref(), Some("good"));
    assert_eq!(store.0[WINDOW_KEY], "good");
}
