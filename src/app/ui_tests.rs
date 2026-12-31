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
        for key in ["icons", "pictures", "auto_check", "offline"] {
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
    let views = [
        View::All,
        View::Notes,
        View::Recent,
        View::LookBack,
        View::Folder(1),
        View::ReadLater,
        View::Duplicates,
        View::Links,
        View::Trash,
    ];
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

/// Draws every dialog and the selection bar, in both themes.
#[test]
fn draws_everything() {
    let mut b = Bench::new("draw", 30);
    for theme in [theme::ThemeChoice::Light, theme::ThemeChoice::Dark] {
        b.app.theme_choice = theme;
        b.app.selected = vec![1, 2, 3];
        b.app.notify("Hello");
        b.frame(vec![]);
        b.frame(vec![]);
        let ctx = b.ctx.clone();
        b.app.db.add_search("Pages", "page").unwrap();
        let tag = b.app.db.add_tag(&format!("tag {}", theme.key()), 1).unwrap();
        b.app.reload();
        b.app.search = "page 1".into();
        let actions = [
            Action::OpenSettings,
            Action::AddBookmark,
            Action::OpenBackups,
            Action::OpenUpdates,
            Action::AskMergeTags(tag),
            Action::SaveSearch,
            Action::EditSearch(1),
            Action::AddNote(None),
            Action::Collection(CollectionAction::New(vec![1])),
        ];
        for action in actions {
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
fn cleaning_up_links() {
    let mut b = Bench::new("cleanup", 10);
    let ctx = b.ctx.clone();
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    for (id, url) in [
        (1, "https://a.example/x?utm_source=n&fbclid=1"),
        (2, "https://a.example/y?lang=en&utm_source=n"),
        (3, "https://a.example/z?view=full"),
        (4, "https://www.youtube.com/watch?v=abc"),
    ] {
        conn.execute("UPDATE bookmarks SET url = ?1 WHERE id = ?2", (url, id)).unwrap();
    }
    drop(conn);
    b.app.reload();
    assert_eq!(b.app.tracked, 2);
    let url = |b: &Bench, id: Id| b.app.lib.bookmark(id).unwrap().url.clone();

    let clean_up = |b: &mut Bench, everything: bool| {
        b.app.apply(&ctx, Action::OpenCleanUp);
        b.frame(vec![]);
        b.frame(vec![]);
        let Some(Dialog::CleanUp(st)) = &mut b.app.dialog else { panic!() };
        if everything {
            st.tick_rest();
            b.frame(vec![]);
        }
        let Some(Dialog::CleanUp(st)) = &b.app.dialog else { panic!() };
        let chosen = st.chosen();
        b.app.dialog = None;
        b.app.shorten(&chosen);
        b.frame(vec![]);
        chosen.len()
    };
    // Only tracking codes are ticked to begin with.
    assert_eq!(clean_up(&mut b, false), 2);
    assert_eq!((url(&b, 1), url(&b, 2)), ("https://a.example/x".into(), "https://a.example/y?lang=en".into()));
    assert_eq!((url(&b, 3), b.app.tracked), ("https://a.example/z?view=full".into(), 0));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((url(&b, 1), b.app.tracked), ("https://a.example/x?utm_source=n&fbclid=1".into(), 2));

    // The other list: everything after the "?" goes, tracking codes too. The video keeps what it needs.
    assert_eq!((clean_up(&mut b, true), b.app.tracked), (2, 1));
    assert_eq!((url(&b, 2), url(&b, 3)), ("https://a.example/y".into(), "https://a.example/z".into()));
    assert_eq!(url(&b, 4), "https://www.youtube.com/watch?v=abc");

    // Adding one by hand; putting codes back by hand is allowed.
    let save = |b: &mut Bench, action: Action, address: &str| {
        b.app.apply(&ctx, action);
        let Some(Dialog::Bookmark(mut form)) = b.app.dialog.take() else { panic!() };
        form.url = address.into();
        assert!(b.app.save_bookmark(&mut form));
        b.app.selected[0]
    };
    let id = save(&mut b, Action::AddBookmark, "new.example/?gclid=1");
    assert_eq!(url(&b, id), "https://new.example/");
    save(&mut b, Action::EditBookmark(id), "https://new.example/?gclid=1");
    assert_eq!(url(&b, id), "https://new.example/?gclid=1");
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

#[test]
fn tidying_up_tags() {
    let mut b = Bench::new("tags", 6);
    let ctx = b.ctx.clone();
    let [game, games, other] = ["game", "games", "other"].map(|n| b.app.db.add_tag(n, 0).unwrap());
    b.app.db.add_tag_to(&[1, 2], game).unwrap();
    b.app.db.add_tag_to(&[2, 3, 4], games).unwrap();
    b.app.db.add_tag_to(&[4], other).unwrap();
    b.app.db.trash_bookmarks(&[1]).unwrap();
    b.app.reload();
    let with = |b: &Bench, t: Id| {
        let mut v: Vec<Id> = b.app.lib.bookmarks.iter().filter(|x| x.tag_ids.contains(&t)).map(|x| x.id).collect();
        v.sort();
        v
    };

    b.app.apply(&ctx, Action::Show(View::Tag(game)));
    b.app.apply(&ctx, Action::AskMergeTags(games));
    b.frame(vec![]);
    b.frame(vec![]);
    let Some(Dialog::MergeTags { into, from, .. }) = &mut b.app.dialog else { panic!() };
    assert_eq!((*into, from.len()), (games, 0));
    // Choosing the picked tag as the one to keep takes it out of the picked ones.
    *from = vec![game, games];
    b.frame(vec![]);
    let Some(Dialog::MergeTags { from, .. }) = &b.app.dialog else { panic!() };
    assert_eq!(*from, [game]);
    b.app.dialog = None;
    assert!(b.app.merge_tags(&[game], games));
    assert_eq!(with(&b, games), [2, 3, 4]);
    assert!(b.app.lib.trash_bookmarks[0].tag_ids.contains(&games), "in the Trash too");
    assert!(b.app.lib.tag(game).is_none() && b.app.view == View::Tag(games));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((with(&b, game), with(&b, games)), (vec![2], vec![2, 3, 4]));
    b.key(Key::Y, Modifiers::COMMAND);
    assert!(b.app.lib.tag(game).is_none());

    // One tag off several bookmarks.
    let on: Vec<(Id, usize)> = b.app.tags_on(&[3, 4, 5]).iter().map(|(t, n)| (t.id, *n)).collect();
    assert_eq!(on, [(games, 2), (other, 1)]);
    b.app.selected = vec![3, 4];
    b.app.apply(&ctx, Action::UntagMany(vec![3, 4, 5], games));
    assert_eq!((with(&b, games), with(&b, other)), (vec![2], vec![4]));
    assert!(b.app.toast.as_ref().unwrap().message.ends_with("2 bookmarks"));
    assert!(b.app.selected.is_empty(), "nothing stays selected out of sight");
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(with(&b, games), [2, 3, 4]);
}

/// Where a text is drawn, if it is on screen.
fn text_at(b: &mut Bench, text: &str) -> Option<Pos2> {
    fn find(shape: &egui::Shape, text: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            _ => None,
        }
    }
    b.time += 0.1;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1120.0, 720.0))),
        time: Some(b.time),
        ..Default::default()
    };
    let app = &mut b.app;
    let mut out = b.ctx.run_ui(input, |ui| app.draw(ui));
    out.textures_delta.clear();
    // Menus are drawn last, over the rest.
    out.shapes.iter().rev().find_map(|s| find(&s.shape, text))
}

#[test]
fn adding_a_tag_from_the_menu_of_one() {
    let mut b = Bench::new("tag-one", 2);
    let [has, new] = ["Quokka has", "Quokka new"].map(|n| b.app.db.add_tag(n, 0).unwrap());
    b.app.db.add_tag_to(&[1], has).unwrap();
    let ctx = b.ctx.clone();
    b.app.reload();
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    b.frame(vec![Event::Text("A thought".into())]);
    b.key(Key::Enter, Modifiers::COMMAND);
    let note = b.app.lib.notes[0].id;
    b.app.db.add_tag_to(&[note], has).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Tag(has)));

    for id in [1, note] {
        b.frame(vec![]);
        b.frame(vec![]);
        let pos = b.ctx.read_response(egui::Id::unique(("bookmark", id))).unwrap().rect.center();
        b.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Secondary;
            b.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
        b.frame(vec![]);
        let menu = text_at(&mut b, "Add tag").expect("in the menu");
        click(&mut b, menu);
        b.frame(vec![]);
        let entry = text_at(&mut b, "Quokka new").unwrap();
        assert!(entry.x > menu.x, "in the submenu, not in the sidebar");
        click(&mut b, entry);
        let tags = |b: &Bench| b.app.lib.bookmark(id).unwrap().tag_ids.clone();
        assert!(tags(&b).contains(&has) && tags(&b).contains(&new));
        assert_eq!(b.app.lib.items().filter(|x| x.tag_ids.contains(&new)).count(), 1, "only this one");
        b.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(tags(&b), [has]);
    }
}

#[test]
fn saved_searches() {
    let mut b = Bench::new("searches", 60);
    let ctx = b.ctx.clone();
    b.app.search = " page 0001 ".into();
    b.app.apply(&ctx, Action::SaveSearch);
    b.frame(vec![]);
    b.frame(vec![]);
    // The suggested name is selected: typing replaces it.
    b.frame(vec![Event::Text("Teens".into())]);
    b.press(Key::Enter);
    assert!(b.app.dialog.is_none());
    let s = b.app.lib.searches[0].clone();
    assert_eq!((s.name.as_str(), s.query.as_str()), ("Teens", "page 0001"));
    assert_eq!(b.app.view_title(), "Teens");
    b.app.apply(&ctx, Action::Show(View::All));
    b.frame(vec![]);
    assert_eq!(b.app.search_counts.borrow().as_ref().unwrap().1[&s.id], 11);
    b.app.apply(&ctx, Action::RunSearch(s.id));
    assert_eq!(b.app.visible_ids().len(), 11);

    // The same search isn't saved twice.
    b.app.apply(&ctx, Action::SaveSearch);
    b.frame(vec![]);
    b.frame(vec![]);
    b.press(Key::Enter);
    let Some(Dialog::Search(form)) = &b.app.dialog else { panic!() };
    assert!(form.error.as_ref().unwrap().contains("Teens"));
    b.app.dialog = None;

    // Changing the one that is showing changes the list.
    b.app.apply(&ctx, Action::EditSearch(s.id));
    let Some(Dialog::Search(form)) = &mut b.app.dialog else { panic!() };
    form.query = "page 0002".into();
    b.frame(vec![]);
    b.frame(vec![]);
    b.press(Key::Enter);
    assert_eq!(b.app.search, "page 0002");
    b.app.apply(&ctx, Action::DeleteSearch(s.id));
    assert!(b.app.lib.searches.is_empty() && b.app.view_title() == "Search results");
    b.app.apply(&ctx, Action::Undo);
    assert_eq!(b.app.lib.searches[0].query, "page 0002");
    b.app.apply(&ctx, Action::Undo);
    assert_eq!(b.app.lib.searches[0], s);
}

#[test]
fn searches_in_offline_copies() {
    let mut b = Bench::new("words", 5);
    let dir = std::env::temp_dir().join(format!("mobe-ui-words-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    b.app.db.backup_to(&dir.join("bookmarks.db")).unwrap();
    b.app.db = Db::open(&dir.join("bookmarks.db")).unwrap().0;
    b.app.reload();
    let files = crate::offline::folder(b.app.db.path());
    std::fs::create_dir_all(&files).unwrap();
    let save = |b: &mut Bench, id: Id, text: &str| {
        let name = format!("{id}-0000000a.html");
        std::fs::write(files.join(&name), format!("<body><p>{text}</p></body>")).unwrap();
        let url = b.app.lib.bookmark(id).unwrap().url.clone();
        let copy = crate::db::OfflineCopy { url, saved_at: id, file: Some(name), error: None, bytes: 1, manual: true };
        b.app.record_copy(id, copy);
    };
    let wait = |b: &mut Bench, n: usize| {
        let started = Instant::now();
        while b.app.page_words.pages.len() != n && started.elapsed().as_secs() < 20 {
            b.frame(vec![]);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(b.app.page_words.pages.len(), n);
    };
    save(&mut b, 2, "Le Québec en hiver");
    save(&mut b, 4, "Un été à Québec");
    wait(&mut b, 2);
    b.app.db.rename_folder(5, "Quebec").unwrap();
    rusqlite::Connection::open(b.app.db.path())
        .unwrap()
        .execute("UPDATE bookmarks SET title = 'Quebec', added_at = 1 WHERE id = 5", [])
        .unwrap();
    b.app.reload();
    b.app.search = "quebec".into();
    b.frame(vec![]);
    let list = b.app.list();
    assert_eq!(list.ids, [5, 2, 4], "titles first, though it is the oldest");
    assert_eq!((list.headings.len(), list.headings[0].2), (1, 2));
    assert_eq!(list.snippets[&2], "Le Québec en hiver");
    assert!(list.tops[1] > list.headings[0].0 && list.headings[0].0 > list.tops[0]);

    // The browser helper finds them as well.
    let (mut other, _) = Db::open(b.app.db.path()).unwrap();
    let ask = |db: &mut Db| crate::bridge::handle(db, &serde_json::json!({"cmd": "search", "query": "quebec"}));
    let answer = ask(&mut other);
    assert_eq!(answer["total"], 3);
    assert_eq!(answer["results"][0]["in_page"], false);
    assert_eq!(answer["results"][1]["in_page"], true);

    b.app.delete_offline_copy(2);
    wait(&mut b, 1);
    assert_eq!(b.app.visible_ids(), [5, 4]);
    assert_eq!(ask(&mut other)["total"], 2);
    drop((b, other));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn installing_an_update() {
    use crate::updates::Release;
    let mut b = Bench::new("update", 2);
    let ctx = b.ctx.clone();
    let release = Release {
        version: "99.0.0".into(),
        notes: "- Faster".into(),
        page_url: "https://github.com/".into(),
        download_url: Some("https://github.com/MoBeReal/mobe-bookmarks/releases/download/v99.0.0/a.zip".into()),
        sha256: Some("0".repeat(64)),
        size: 10,
    };
    assert!(release.is_installable());
    b.app.updates.newer = Some(release.clone());
    let start = |b: &mut Bench| {
        let (tx, rx) = std::sync::mpsc::channel();
        b.app.updates.installing = Some(update_ui::Installing::new(&release, rx));
        b.frame(vec![]);
        b.frame(vec![]);
        assert!(b.app.updates.installing.is_some());
        tx
    };
    // A failure is shown, and it can be tried again.
    b.app.apply(&ctx, Action::OpenUpdates);
    start(&mut b).send(Err("No space".into())).unwrap();
    b.frame(vec![]);
    assert!(b.app.updates.installing.is_none() && b.app.updates.installed.is_none());
    b.frame(vec![]);
    // The dialog was closed meanwhile: the app stays open, and says what to do.
    b.app.dialog = None;
    start(&mut b).send(Ok(())).unwrap();
    b.frame(vec![]);
    assert_eq!(b.app.updates.installed.as_deref(), Some("99.0.0"));
    assert!(b.app.toast.as_ref().unwrap().message.contains("next time"));
    b.app.apply(&ctx, Action::OpenUpdates);
    b.frame(vec![]);
    b.frame(vec![]);

    // The first start of another version says so, once.
    b.app.db.set_setting("version", "0.1.0").unwrap();
    b.app.toast = None;
    b.app.note_version();
    assert!(b.app.toast.take().unwrap().message.contains(crate::updates::CURRENT));
    b.app.note_version();
    assert!(b.app.toast.is_none());
}

#[test]
fn writing_notes() {
    let mut b = Bench::new("notes", 40);
    let ctx = b.ctx.clone();
    // Anywhere, with the keyboard only.
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    b.frame(vec![Event::Text("Buy a lighthouse".into())]);
    b.press(Key::Escape);
    b.press(Key::Escape);
    assert!(b.app.dialog.is_some(), "Esc doesn't throw away what was written");
    b.key(Key::Enter, Modifiers::COMMAND);
    assert!(b.app.dialog.is_none());
    assert_eq!(b.app.lib.notes.len(), 1);
    let note = b.app.lib.notes[0].clone();
    assert_eq!((note.name(), note.title.as_str(), note.folder_id), ("Buy a lighthouse", "", None));
    assert_eq!(b.app.lib.bookmarks.len(), 40, "not among the bookmarks");
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.press(Key::Escape);
    assert!(b.app.dialog.is_none(), "nothing was written: Esc closes it");

    // It is in its own list, in searches, and in the folder and tag it is given.
    b.app.apply(&ctx, Action::Show(View::Notes));
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), [note.id]);
    b.app.apply(&ctx, Action::Show(View::All));
    assert!(!b.app.visible_ids().contains(&note.id));
    for (query, n) in [("lighthouse", 1), ("is:note", 1), ("is:unsorted", 0), ("-is:note", 40)] {
        b.app.search = query.into();
        b.frame(vec![]);
        assert_eq!(b.app.visible_ids().len(), n, "{query}");
    }
    let tag = b.app.db.add_tag("ideas", 0).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Move(vec![note.id, 1], Some(5)));
    assert_eq!(b.app.toast.as_ref().unwrap().message, "1 bookmark and 1 note moved to Folder 04");
    b.app.apply(&ctx, Action::TagMany(vec![note.id], tag));
    for view in [View::Folder(5), View::Tag(tag)] {
        b.app.apply(&ctx, Action::Show(view));
        b.frame(vec![]);
        assert!(b.app.visible_ids().contains(&note.id));
    }

    // What is about links leaves notes alone.
    let all = vec![1, note.id];
    b.app.apply(&ctx, Action::SetReadState(all.clone(), ReadState::Unread));
    assert_eq!(b.app.lib.bookmark(note.id).unwrap().read_state, ReadState::None);
    assert_eq!(b.app.links_in(&all), [1]);
    b.app.apply(&ctx, Action::Open(note.id));
    assert!(matches!(&b.app.dialog, Some(Dialog::Bookmark(f)) if f.note && f.id == Some(note.id)));
    b.app.dialog = None;
    b.app.apply(&ctx, Action::Move(vec![note.id], None));
    b.app.db.trash_unsorted().unwrap();
    b.app.reload();
    assert_eq!(b.app.lib.notes.len(), 1, "clearing out Unsorted keeps it");

    // Trash and back.
    b.app.apply(&ctx, Action::TrashMany(vec![note.id]));
    b.app.apply(&ctx, Action::Show(View::Trash));
    b.frame(vec![]);
    assert!(b.app.lib.notes.is_empty());
    assert_eq!(b.app.trash_contents(), ["1 note"]);
    b.app.apply(&ctx, Action::RestoreBookmark(note.id));
    assert_eq!(b.app.lib.notes.len(), 1);
}

#[test]
fn putting_a_collection_together() {
    let mut b = Bench::new("collections", 40);
    let ctx = b.ctx.clone();
    let act = |b: &mut Bench, a| {
        b.app.apply(&ctx, Action::Collection(a));
        b.frame(vec![]);
    };
    act(&mut b, CollectionAction::New(vec![3, 7]));
    b.frame(vec![Event::Text("My game".into())]);
    b.key(Key::Enter, Modifiers::COMMAND);
    let c = b.app.lib.collections[0].id;
    assert!(b.app.view == View::Collection(c));
    let raw = |b: &Bench| b.app.lib.collection(c).unwrap().items.iter().map(|i| i.bookmark).collect::<Vec<_>>();
    assert_eq!(raw(&b), [Some(3), Some(7)]);
    let folder = b.app.lib.bookmark(3).unwrap().folder_id;
    assert!(folder.is_some(), "they stay in their folders");

    // A heading above the second, a comment, and one more bookmark from elsewhere (once).
    act(&mut b, CollectionAction::NewHeading(c, Some(1)));
    b.frame(vec![Event::Text("Engines".into())]);
    b.press(Key::Enter);
    act(&mut b, CollectionAction::Comment(c, 7));
    b.frame(vec![Event::Text("Start here".into())]);
    b.key(Key::Enter, Modifiers::COMMAND);
    act(&mut b, CollectionAction::Add(c, vec![9, 3]));
    assert_eq!(b.app.toast.as_ref().unwrap().message, "1 bookmark added to \u{201C}My game\u{201D}");
    assert_eq!(raw(&b), [Some(3), None, Some(7), Some(9)]);
    assert_eq!(b.app.lib.collection(c).unwrap().items[2].text, "Start here");
    // A note written here goes into it.
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    b.frame(vec![Event::Text("Line\n".repeat(40))]);
    b.key(Key::Enter, Modifiers::COMMAND);
    let note = b.app.lib.notes[0].id;
    assert_eq!(b.app.visible_ids(), [3, 7, 9, note]);

    act(&mut b, CollectionAction::Arrange { collection: c, drag: Drag::Bookmarks(vec![note]), at: 0 });
    act(&mut b, CollectionAction::Arrange { collection: c, drag: Drag::Heading(2), at: 1 });
    assert_eq!(raw(&b), [Some(note), None, Some(3), Some(7), Some(9)]);
    b.app.search = "collection:game start".into();
    assert_eq!(b.app.visible_ids(), [7], "comments are searched too");
    b.app.search.clear();

    // In the Trash it keeps its place; Delete only takes out of the collection.
    b.app.apply(&ctx, Action::TrashMany(vec![3]));
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), [note, 7, 9]);
    b.app.apply(&ctx, Action::RestoreBookmark(3));
    assert_eq!(b.app.visible_ids(), [note, 3, 7, 9]);
    b.app.selected = vec![3, 9];
    b.press(Key::Delete);
    assert_eq!(b.app.visible_ids(), [note, 7]);
    assert!(b.app.lib.bookmark(3).is_some() && b.app.selected.is_empty());
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.visible_ids(), [note, 3, 7, 9]);

    // To the Trash and back, with everything in it.
    let before = raw(&b);
    act(&mut b, CollectionAction::Trash(c));
    assert!(b.app.view == View::All && b.app.lib.bookmark(7).is_some());
    b.app.apply(&ctx, Action::Show(View::Trash));
    b.frame(vec![]);
    assert_eq!(b.app.trash_contents(), ["1 collection"]);
    act(&mut b, CollectionAction::Restore(c));
    assert_eq!(raw(&b), before);
}

/// Drags with the mouse, from where a row is to where another one is.
#[test]
fn dragging_in_a_collection() {
    let mut b = Bench::new("collection-drag", 10);
    let ctx = b.ctx.clone();
    let c = b.app.db.add_collection("Mine", "", 0, &[1, 2, 3]).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Collection(c)));
    b.frame(vec![]);
    b.frame(vec![]);
    let at = |b: &Bench, id: Id| b.ctx.read_response(egui::Id::unique(("bookmark", id))).unwrap().rect;
    let (from, to) = (at(&b, 1).center(), at(&b, 3).center_bottom() - Vec2::new(0.0, 5.0));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    b.frame(vec![Event::PointerMoved(from)]);
    b.frame(vec![button(from, true)]);
    b.frame(vec![Event::PointerMoved(from + Vec2::new(0.0, 20.0))]);
    b.frame(vec![Event::PointerMoved(to)]);
    b.frame(vec![]);
    b.frame(vec![button(to, false)]);
    assert_eq!(b.app.visible_ids(), [2, 3, 1]);
    assert_eq!(b.app.undo.len(), 1);
}

/// The buttons on notes and headings: a cross takes out of the collection, the bin deletes the note.
#[test]
fn remove_buttons_in_a_collection() {
    let mut b = Bench::new("collection-buttons", 5);
    let ctx = b.ctx.clone();
    let c = b.app.db.add_collection("Mine", "", 0, &[1]).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Collection(c)));
    b.app.apply(&ctx, Action::Collection(CollectionAction::NewHeading(c, Some(0))));
    b.frame(vec![]);
    b.frame(vec![Event::Text("Start".into())]);
    b.press(Key::Enter);
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    b.frame(vec![Event::Text("A thought".into())]);
    b.key(Key::Enter, Modifiers::COMMAND);
    b.frame(vec![]);
    let note = b.app.lib.notes[0].id;
    let row = |id: Id| egui::Id::unique(("bookmark", id));
    let click = |b: &mut Bench, row: egui::Id, from_right: f32, y: f32| {
        // Rows are read where the last frame but one had them.
        b.frame(vec![]);
        b.frame(vec![]);
        let r = b.ctx.read_response(row).unwrap().rect;
        let pos = egui::Pos2::new(r.right() - from_right, r.top() + y);
        b.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            b.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
        b.frame(vec![]);
    };
    let count = |b: &Bench| b.app.lib.collection(c).unwrap().items.len();
    assert_eq!(count(&b), 3);

    click(&mut b, egui::Id::unique(("heading", c, 0usize)), 24.0, 16.0);
    assert_eq!((count(&b), b.app.visible_ids()), (2, vec![1, note]), "only the heading goes");

    click(&mut b, row(note), 24.0, 24.0);
    assert_eq!(b.app.visible_ids(), [1]);
    assert_eq!(b.app.lib.notes.len(), 1, "the note is kept");
    b.key(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);

    click(&mut b, row(note), 56.0, 24.0);
    assert_eq!(b.app.visible_ids(), [1]);
    assert!(b.app.lib.notes.is_empty(), "in the Trash");
    b.key(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), [1, note]);

    click(&mut b, row(1), 24.0, 24.0);
    assert_eq!(b.app.visible_ids(), [note]);
    assert!(b.app.lib.bookmark(1).is_some());
}

#[test]
fn cards_in_place_of_rows() {
    let mut b = Bench::new("cards", 200);
    let ctx = b.ctx.clone();
    b.app.cards = true;
    b.frame(vec![]);
    let across = b.app.card_places.iter().filter(|r| r.top() == b.app.card_places[0].top()).count();
    assert!(across >= 3 && b.app.card_places.len() == 200);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [0]);
    b.press(Key::ArrowRight);
    b.press(Key::ArrowDown);
    assert_eq!(b.selected(), [1 + across]);
    b.press(Key::ArrowLeft);
    b.press(Key::ArrowUp);
    assert_eq!(b.selected(), [0]);
    b.press(Key::End);
    for _ in 0..20 {
        b.frame(vec![]); // it scrolls there smoothly
    }
    // The last card was scrolled to, and only those in view are drawn.
    let ids = b.app.visible_ids();
    let card = |b: &Bench, id: Id| b.ctx.read_response(egui::Id::unique(("bookmark", id))).map(|r| r.rect);
    let last = card(&b, ids[199]).unwrap();
    assert!(last.bottom() <= 720.0 && last.top() > 0.0, "{last:?}");
    assert!(card(&b, ids[0]).is_none());
    // By day, by copies, and found in searches.
    for view in [View::Recent, View::Duplicates, View::Trash, View::Folder(3)] {
        b.app.apply(&ctx, Action::Show(view));
        b.frame(vec![]);
        assert_eq!(b.app.card_places.len(), b.app.visible_ids().len());
    }
    // In rows, left and right do nothing.
    b.app.cards = false;
    b.frame(vec![]);
    b.press(Key::Home);
    b.press(Key::ArrowRight);
    assert_eq!(b.selected(), [0]);
}

/// A card dragged past another one lands beside it.
#[test]
fn dragging_cards_in_a_collection() {
    let mut b = Bench::new("card-drag", 10);
    let ctx = b.ctx.clone();
    let c = b.app.db.add_collection("Mine", "", 0, &[1, 2, 3]).unwrap();
    let mut items = b.app.db.load().unwrap().collections[0].items.clone();
    items[1].text = "Long comment ".repeat(40);
    items.insert(0, db::CollectionItem { bookmark: None, text: "Start".into() });
    b.app.db.set_collection_items(c, &items).unwrap();
    b.app.cards = true;
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Collection(c)));
    b.frame(vec![]);
    b.frame(vec![]);
    let at = |b: &Bench, id: Id| b.ctx.read_response(egui::Id::unique(("bookmark", id))).unwrap().rect;
    assert_eq!(at(&b, 1).height(), at(&b, 2).height());
    let (from, to) = (at(&b, 1).center(), at(&b, 3).right_center() - Vec2::new(30.0, 0.0));
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    b.frame(vec![Event::PointerMoved(from)]);
    b.frame(vec![button(from, true)]);
    b.frame(vec![Event::PointerMoved(from + Vec2::new(20.0, 0.0))]);
    b.frame(vec![Event::PointerMoved(to)]);
    b.frame(vec![]);
    b.frame(vec![button(to, false)]);
    assert_eq!(b.app.visible_ids(), [2, 3, 1]);
}

/// Presses the mouse at `from`, moves it to `to` and lets go there.
fn drag(b: &mut Bench, from: Pos2, to: Pos2) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    b.frame(vec![Event::PointerMoved(from)]);
    b.frame(vec![button(from, true)]);
    b.frame(vec![Event::PointerMoved(from + Vec2::new(12.0, 12.0))]);
    b.frame(vec![Event::PointerMoved(to)]);
    b.frame(vec![]);
    b.frame(vec![button(to, false)]);
    b.frame(vec![]);
    b.frame(vec![]);
}

#[test]
fn a_collection_as_a_board() {
    let mut b = Bench::new("board", 60);
    let ctx = b.ctx.clone();
    let c = b.app.db.add_collection("Mine", "", 0, &[]).unwrap();
    // 0 is a heading: To do (1, 2), Doing (nothing), Done (3).
    let set = |b: &mut Bench, what: &[i64]| {
        let mut names = ["To do", "Doing", "Done"].iter().cycle();
        let item = |n: &i64| match n {
            0 => db::CollectionItem { bookmark: None, text: names.next().unwrap().to_string() },
            n => db::CollectionItem { bookmark: Some(*n), text: String::new() },
        };
        let items: Vec<_> = what.iter().map(item).collect();
        b.app.db.set_collection_items(c, &items).unwrap();
        b.app.reload();
        b.frame(vec![]);
        b.frame(vec![]);
    };
    let order = |b: &Bench| {
        let items = &b.app.lib.collection(c).unwrap().items;
        items.iter().map(|i| i.bookmark.map_or(i.text.clone(), |b| b.to_string())).collect::<Vec<_>>().join(" ")
    };
    b.app.apply(&ctx, Action::Show(View::Collection(c)));
    set(&mut b, &[0, 1, 2, 0, 0, 3]);
    // The third choice next to the title.
    let choice = b.ctx.read_response(egui::Id::unique(("layout", 2usize))).unwrap().rect.center();
    click(&mut b, choice);
    b.frame(vec![]);
    assert!(b.app.shows_board() && !b.app.cards);
    assert!(board_ui::load(&b.app.db).contains(&c), "remembered");

    let card = |b: &Bench, id: Id| b.ctx.read_response(egui::Id::unique(("bookmark", id))).unwrap().rect;
    let column = |b: &Bench, h: usize| b.ctx.read_response(egui::Id::unique(("column", c, Some(h)))).unwrap().rect;
    assert!(card(&b, 1).bottom() < card(&b, 2).top() && card(&b, 3).left() > card(&b, 1).right());

    // Into an empty column, above another card, and to the end of a column.
    let (from, to) = (card(&b, 1).center(), column(&b, 3).center());
    drag(&mut b, from, to);
    assert_eq!(order(&b), "To do 2 Doing 1 Done 3");
    let (from, to) = (card(&b, 2).center(), card(&b, 3).center_top() + Vec2::new(0.0, 4.0));
    drag(&mut b, from, to);
    assert_eq!(order(&b), "To do Doing 1 Done 2 3");
    let (from, to) = (card(&b, 2).center(), column(&b, 1).center());
    drag(&mut b, from, to);
    assert_eq!(order(&b), "To do Doing 1 2 Done 3");
    assert_eq!(b.app.undo.len(), 3);
    // A heading takes its column along; the list moves only the heading.
    let (from, to) = (column(&b, 1).left_top() + Vec2::new(30.0, 20.0), column(&b, 0).left_center());
    drag(&mut b, from, to + Vec2::new(20.0, 0.0));
    assert_eq!(order(&b), "Doing 1 2 To do Done 3");
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(order(&b), "To do Doing 1 2 Done 3");

    // The keyboard goes past the empty column.
    b.app.selected = vec![2];
    b.press(Key::ArrowRight);
    assert_eq!(b.app.selected, [3]);
    b.press(Key::ArrowLeft);
    b.press(Key::ArrowDown);
    assert_eq!(b.app.selected, [2]);

    // Something in the Trash keeps its place; many columns and cards scroll to the selected one.
    b.app.apply(&ctx, Action::TrashMany(vec![1]));
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), [2, 3]);
    let mut many = Vec::new();
    for column in 0..6 {
        many.push(0);
        many.extend((1..=9).map(|n| column * 9 + n + 1));
    }
    set(&mut b, &many);
    assert_eq!(b.app.card_places.len(), 54);
    b.press(Key::End);
    for _ in 0..20 {
        b.frame(vec![]);
    }
    let last = card(&b, 55);
    assert!(last.right() <= 1120.0 && last.bottom() <= 720.0, "{last:?}");
    // Held near the left edge, something dragged scrolls the board back.
    let first = |b: &Bench| b.ctx.read_response(egui::Id::unique(("column", c, Some(0usize))));
    assert!(first(&b).is_none(), "out of view");
    let at = last.center();
    b.frame(vec![Event::PointerMoved(at)]);
    let button = egui::PointerButton::Primary;
    b.frame(vec![Event::PointerButton { pos: at, button, pressed: true, modifiers: Modifiers::NONE }]);
    b.frame(vec![Event::PointerMoved(at - Vec2::new(20.0, 0.0))]);
    let edge = Pos2::new(290.0, 400.0);
    b.frame(vec![Event::PointerMoved(edge)]);
    for _ in 0..200 {
        b.frame(vec![]);
    }
    assert!(first(&b).is_some_and(|r| r.rect.left() >= 250.0));
    b.frame(vec![Event::PointerButton { pos: edge, button, pressed: false, modifiers: Modifiers::NONE }]);
    assert!(order(&b).starts_with("To do") && order(&b).find(" 55 ").unwrap() < 40, "{}", order(&b));

    // A new heading is the last column, and comes into view.
    assert!(b.ctx.read_response(egui::Id::unique(("column", c, Some(60usize)))).is_none());
    b.app.apply(&ctx, Action::Collection(CollectionAction::NewHeading(c, None)));
    b.frame(vec![]);
    b.frame(vec![Event::Text("Later".into())]);
    b.press(Key::Enter);
    for _ in 0..20 {
        b.frame(vec![]);
    }
    assert!(column(&b, 60).right() <= 1120.0);

    // Searches in it, and other lists, aren't boards. Deleted for good, it is forgotten.
    b.app.search = "page".into();
    assert!(!b.app.shows_board());
    b.app.search.clear();
    b.app.apply(&ctx, Action::Collection(CollectionAction::Trash(c)));
    b.app.apply(&ctx, Action::Collection(CollectionAction::Restore(c)));
    assert!(b.app.boards.contains(&c));
    b.app.apply(&ctx, Action::Collection(CollectionAction::Trash(c)));
    b.app.db.delete_collection_forever(c).unwrap();
    b.app.reload();
    assert!(b.app.boards.is_empty());
}

#[test]
fn connecting_notes_and_bookmarks() {
    let mut b = Bench::new("connections", 20);
    let ctx = b.ctx.clone();
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    b.frame(vec![Event::Text("Compare the lighthouses".into())]);
    b.key(Key::Enter, Modifiers::COMMAND);
    let note = b.app.lib.notes[0].id;
    let connected = |b: &Bench, id: Id| b.app.lib.bookmark(id).unwrap().connected.clone();

    // From the bookmark's side, with the keyboard only.
    b.app.apply(&ctx, Action::Connect(4));
    b.frame(vec![]);
    b.frame(vec![]);
    b.frame(vec![Event::Text("lighth".into())]);
    b.press(Key::Enter);
    let form = |b: &Bench| {
        let Some(Dialog::Bookmark(f)) = &b.app.dialog else { panic!("no dialog") };
        (f.id, f.connect.to.clone(), f.error.is_some())
    };
    assert_eq!(form(&b), (Some(4), vec![note], false));
    assert!(connected(&b, 4).is_empty(), "not before it is saved");
    // Opening the note now would lose that.
    let open = |b: &mut Bench| {
        let Some(Dialog::Bookmark(f)) = &mut b.app.dialog else { panic!() };
        f.connect.open = Some(note);
        b.frame(vec![]);
    };
    open(&mut b);
    assert_eq!(form(&b), (Some(4), vec![note], true));
    b.key(Key::Enter, Modifiers::COMMAND);
    assert!(b.app.dialog.is_none());
    assert_eq!((connected(&b, 4), connected(&b, note)), (vec![note], vec![4]), "it goes both ways");
    b.app.apply(&ctx, Action::EditBookmark(4));
    b.frame(vec![]);
    open(&mut b);
    assert_eq!(form(&b), (Some(note), vec![4], false));
    b.app.dialog = None;
    b.frame(vec![]);
    b.frame(vec![]);

    // Several at once, and undone.
    b.app.apply(&ctx, Action::ConnectAll(vec![4, note, 7]));
    assert_eq!((connected(&b, 7), connected(&b, note)), (vec![4, note], vec![4, 7]));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((connected(&b, 7), connected(&b, note)), (vec![], vec![4]));
    b.key(Key::Y, Modifiers::COMMAND);

    // One in the Trash isn't shown, and saving another meanwhile doesn't forget it.
    b.app.apply(&ctx, Action::TrashMany(vec![7]));
    let label = |b: &Bench| b.app.connections_label(b.app.lib.bookmark(note).unwrap());
    assert_eq!(label(&b).unwrap(), "connected to \u{201C}Page 00003\u{201D}");
    b.app.apply(&ctx, Action::EditBookmark(note));
    b.frame(vec![]);
    b.key(Key::Enter, Modifiers::COMMAND);
    b.app.apply(&ctx, Action::RestoreBookmark(7));
    assert_eq!(label(&b).unwrap(), "2 connections");
}

#[test]
fn exporting_a_collection() {
    let mut b = Bench::new("export", 5);
    let ctx = b.ctx.clone();
    let c = b.app.db.add_collection("Mine", "", 0, &[1, 2]).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Collection(CollectionAction::Export(c)));
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(b.app.dialog.is_some());
    let path = std::env::temp_dir().join(format!("mobe-ui-export-{}.html", std::process::id()));
    b.app.write_collection(&export_ui::ExportForm::new(c), &path).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains("Page 00001"));
    let _ = std::fs::remove_file(&path);
    assert!(b.app.write_collection(&export_ui::ExportForm::new(c), &path.join("no/such/folder")).is_err());
}

fn click(b: &mut Bench, pos: Pos2) {
    b.frame(vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        let button = egui::PointerButton::Primary;
        b.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
    }
    b.frame(vec![]);
}

#[test]
fn looking_back() {
    let mut b = Bench::new("look-back", 40);
    let ctx = b.ctx.clone();
    b.app.apply(&ctx, Action::Show(View::LookBack));
    b.frame(vec![]);
    assert!(b.app.visible_ids().is_empty(), "nothing is old enough");
    // As after an import: 20 old ones.
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    conn.execute_batch("UPDATE bookmarks SET added_at = 1000000 * id WHERE id <= 20").unwrap();
    b.app.reload();
    b.frame(vec![]);
    let today = b.app.visible_ids();
    assert_eq!(today.len(), crate::lookback::A_FEW);
    // The same ones after a restart.
    let again = BookmarkApp::with_db(&ctx, Db::open(&b.path).unwrap().0);
    let before = std::mem::replace(&mut b.app, again);
    b.app.apply(&ctx, Action::Show(View::LookBack));
    b.frame(vec![]);
    assert_eq!(b.app.visible_ids(), today);
    drop(before);

    // Each way to deal with one takes it off the page, and can be undone.
    let c = b.app.db.add_collection("Mine", "", 0, &[]).unwrap();
    b.app.reload();
    let deals = [
        Action::Keep(vec![today[0]]),
        Action::Collection(CollectionAction::Add(c, vec![today[0]])),
        Action::TrashMany(vec![today[0]]),
        Action::SetReadState(vec![today[0]], ReadState::Unread),
    ];
    for deal in deals {
        b.app.apply(&ctx, deal);
        b.frame(vec![]);
        assert_eq!(b.app.visible_ids(), today[1..]);
        b.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(b.app.visible_ids(), today);
    }

    // With the mouse: "Keep" is the first button of the first card.
    b.frame(vec![]);
    let card = b.ctx.read_response(egui::Id::unique(("bookmark", today[0]))).unwrap().rect;
    click(&mut b, Pos2::new(card.left() + 190.0 + 14.0 + 20.0, card.bottom() - 25.0));
    assert_eq!(b.app.visible_ids(), today[1..]);
    assert!(b.app.lib.bookmark(today[0]).unwrap().looked_at.is_some());

    // The keyboard works as in other lists.
    b.press(Key::ArrowDown);
    b.press(Key::Delete);
    assert_eq!(b.app.visible_ids(), today[2..]);
    b.app.apply(&ctx, Action::Keep(today[2..].to_vec()));
    b.frame(vec![]);
    assert!(b.app.visible_ids().is_empty());
    b.app.reload();
    b.frame(vec![]);
    assert!(b.app.visible_ids().is_empty(), "that was all for today");
    b.app.apply(&ctx, Action::MoreLookBack);
    let more = b.app.visible_ids();
    assert!(more.len() == crate::lookback::A_FEW && more.iter().all(|id| !today.contains(id)));
}

#[test]
fn suggestions_in_a_collection() {
    let mut b = Bench::new("suggestions", 100);
    let ctx = b.ctx.clone();
    let tag = b.app.db.add_tag("boats", 0).unwrap();
    b.app.db.add_tag_to(&[1, 2, 3, 4, 5], tag).unwrap();
    let c = b.app.db.add_collection("Sailing", "", 0, &[1, 2]).unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::Show(View::Collection(c)));
    let suggested = |b: &Bench| b.app.suggestions_for(c).iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(suggested(&b), [3, 4, 5]);
    let at = |b: &mut Bench, id: Id, from_right: f32| {
        b.frame(vec![]);
        b.frame(vec![]);
        let r = b.ctx.read_response(egui::Id::unique(("suggestion", c, id))).unwrap().rect;
        Pos2::new(r.right() - from_right, r.center().y)
    };
    let pos = at(&mut b, 4, 60.0);
    click(&mut b, pos);
    assert_eq!((b.app.visible_ids(), suggested(&b)), (vec![1, 2, 4], vec![3, 5]), "added");
    let pos = at(&mut b, 3, 14.0);
    click(&mut b, pos);
    assert_eq!((b.app.visible_ids(), suggested(&b)), (vec![1, 2, 4], vec![5]), "not wanted");
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(suggested(&b), [3, 5]);
    // What is taken out isn't offered again right away.
    b.app.apply(&ctx, Action::Collection(CollectionAction::Remove(c, vec![4])));
    assert_eq!((b.app.visible_ids(), suggested(&b)), (vec![1, 2], vec![3, 5]));
    b.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(b.app.visible_ids(), [1, 2, 4]);
    assert!(b.app.lib.collection(c).unwrap().declined.is_empty());

    // Hidden, and still so the next time.
    b.app.show_suggestions = false;
    b.app.cards = true;
    b.frame(vec![]);
    b.frame(vec![]);
    assert!(b.ctx.read_response(egui::Id::unique(("suggestion", c, 5 as Id))).is_none());
}

fn type_in(b: &mut Bench, text: &str) {
    b.frame(vec![Event::Text(text.into())]);
}

fn protected_form(b: &mut Bench) -> &mut protected_ui::ProtectedForm {
    let Some(Dialog::Protected(f)) = &mut b.app.dialog else { panic!("no dialog") };
    f
}

/// Sets up the protected folder through its dialog, with the PIN 2468. Returns the recovery code.
fn set_up_protected(b: &mut Bench) -> String {
    b.frame(vec![]);
    b.frame(vec![]);
    type_in(b, "2468");
    b.press(Key::Enter);
    assert!(protected_form(b).error.is_some(), "the PIN has to be typed twice");
    protected_form(b).again = "2468".into();
    b.press(Key::Enter);
    let f = protected_form(b);
    assert_eq!(f.step, protected_ui::Step::Code);
    f.code.clone()
}

/// Closes the dialog with the recovery code.
fn code_noted(b: &mut Bench) {
    b.press(Key::Escape);
    assert!(b.app.dialog.is_some(), "Esc doesn't close it");
    let mut f = b.app.dialog.take();
    let Some(Dialog::Protected(form)) = &mut f else { panic!() };
    b.app.after_dialog = form.pending.take();
    b.frame(vec![]);
}

#[test]
fn protected_things_show_nowhere_else() {
    let mut b = Bench::new("protected", 40);
    let ctx = b.ctx.clone();
    // Three things about "zebra": two bookmarks in a folder, one of them unread, tagged and in a
    // collection, and a note.
    let conn = rusqlite::Connection::open(&b.path).unwrap();
    conn.execute_batch(
        "UPDATE bookmarks SET title = 'Zebra ' || id, url = 'https://zebra.example/' || id WHERE id IN (3, 23);
         UPDATE bookmarks SET title = 'zebra crossing', added_at = 1000 WHERE id = 24;
         UPDATE bookmarks SET added_at = 1000 WHERE id = 23;",
    )
    .unwrap();
    drop(conn);
    b.app.reload();
    let folder = b.app.lib.bookmark(3).unwrap().folder_id.unwrap();
    assert_eq!(b.app.lib.bookmark(23).unwrap().folder_id, Some(folder));
    b.app.db.rename_folder(folder, "Zebra folder").unwrap();
    let tag = b.app.db.add_tag("Zebra tag", 1).unwrap();
    b.app.db.add_tag_to(&[3], tag).unwrap();
    b.app.db.set_read_state(&[3], ReadState::Unread).unwrap();
    b.app.db.add_collection("Animals", "", 0, &[3, 4]).unwrap();
    b.app.db.add_search("Stripes", "zebra -crossing").unwrap();
    b.app.reload();
    b.app.apply(&ctx, Action::AddNote(Some(folder)));
    b.frame(vec![]);
    type_in(&mut b, "Zebra thoughts");
    b.key(Key::Enter, Modifiers::COMMAND);
    assert_eq!(b.app.lib.notes.len(), 1);
    b.app.apply(&ctx, Action::Move(vec![5], Some(1)));
    // Until then, they are suggested for a collection and come up in Look back.
    let animals = b.app.lib.collections[0].id;
    b.app.db.update_collection(animals, "zebra", "", 0).unwrap();
    b.app.reload();
    let suggested = |b: &Bench| b.app.suggestions_for(animals).iter().map(|s| s.id).collect::<Vec<_>>();
    assert!(suggested(&b).contains(&23) && suggested(&b).contains(&24));
    b.frame(vec![]);
    assert!(b.app.left_to_look_back_on().contains(&23));
    b.app.apply(&ctx, Action::Move(vec![24], Some(1)));

    // Dropped on it before there is one: it is set up first.
    b.app.apply(&ctx, Action::Protect(What::Folder(folder)));
    let code = set_up_protected(&mut b);
    assert_eq!(b.app.lib.bookmarks.len(), 40, "nothing has moved yet");
    code_noted(&mut b);
    let v = b.app.vault.as_ref().unwrap();
    assert!(!v.showing);
    assert_eq!((v.app.lib.bookmarks.len(), v.app.lib.notes.len(), v.app.lib.folders.len()), (2, 1, 1));
    let toast = &b.app.toast.as_ref().unwrap().message;
    assert_eq!(toast, "The folder \u{201C}Zebra folder\u{201D} moved to Protected folder  ·  2 bookmarks and 1 note");

    // While it is unlocked, and after.
    for _ in 0..2 {
        assert_eq!((b.app.lib.bookmarks.len(), b.app.lib.notes.len()), (38, 0));
        assert!(b.app.lib.trash_bookmarks.is_empty());
        for view in [
            View::All,
            View::Recent,
            View::LookBack,
            View::ReadLater,
            View::Unsorted,
            View::Notes,
            View::Links,
            View::Duplicates,
        ] {
            b.app.apply(&ctx, Action::Show(view));
            b.frame(vec![]);
            let name = |id: &Id| b.app.lib.bookmark(*id).unwrap().name().to_string();
            assert!(b.app.visible_ids().iter().all(|id| *id == 24 || !name(id).contains("Zebra")));
        }
        assert_eq!(suggested(&b), [24], "only what is still outside");
        assert_eq!(b.app.left_to_look_back_on(), [24]);
        let day = "another day";
        assert_eq!(crate::lookback::pick(&b.app.lib, day, chrono::Utc::now().timestamp(), &[], 50), [24]);
        b.app.search = "zebra -crossing".into();
        b.frame(vec![]);
        assert!(b.app.visible_ids().is_empty());
        let counts = b.app.search_counts.borrow().as_ref().unwrap().1.clone();
        assert!(counts.values().all(|n| *n == 0), "saved searches don't count them");
        assert_eq!(b.app.lib.in_collection(&b.app.lib.collections[0]).count(), 1);
        assert!(b.app.lib.tags.is_empty(), "nor does the tag only they had show");
        for json in [true, false] {
            let lib = &b.app.lib;
            let text = if json {
                crate::export::to_json(lib, crate::export::Scope::All)
            } else {
                crate::export::to_html(lib, crate::export::Scope::All)
            };
            assert!(text.contains("Page 00001") && !text.to_lowercase().contains("zebra thoughts"));
            assert!(!text.contains("zebra.example"));
        }
        // The browser extension, which has the database to itself.
        let (mut other, _) = Db::open(&b.path).unwrap();
        for request in [
            serde_json::json!({"cmd": "lookup", "url": "https://zebra.example/3"}),
            serde_json::json!({"cmd": "info", "url": "https://zebra.example/3", "title": "Zebra"}),
            serde_json::json!({"cmd": "search", "query": "zebra"}),
            serde_json::json!({"cmd": "tabs_info", "urls": ["https://zebra.example/3"]}),
        ] {
            let answer = crate::bridge::handle(&mut other, &request).to_string();
            assert!(answer.contains("\"ok\":true") && !answer.contains("Zebra"), "{answer}");
            assert!(!answer.contains("\"saved\":true") && !answer.contains("[true]"), "{answer}");
        }
        b.app.search.clear();
        b.key(Key::Z, Modifiers::COMMAND);
        assert_eq!(b.app.lib.bookmarks.len(), 38, "undo doesn't bring them back");
        b.key(Key::L, Modifiers::COMMAND);
        assert!(b.app.vault.is_none());
    }

    // Wrong PIN, right PIN.
    b.app.apply(&ctx, Action::OpenProtected);
    b.frame(vec![]);
    b.frame(vec![]);
    type_in(&mut b, "1357");
    b.press(Key::Enter);
    assert!(protected_form(&mut b).error.is_some() && b.app.vault.is_none());
    b.frame(vec![]);
    type_in(&mut b, "2468");
    b.press(Key::Enter);
    assert!(b.app.dialog.is_none() && b.app.vault.as_ref().unwrap().showing);
    b.frame(vec![]);
    let inner = &b.app.vault.as_ref().unwrap().app;
    assert_eq!(inner.visible_ids().len(), 3, "bookmarks and notes");

    // The recovery code sets another PIN.
    b.key(Key::L, Modifiers::COMMAND);
    b.app.apply(&ctx, Action::OpenProtected);
    let f = protected_form(&mut b);
    f.step = protected_ui::Step::Forgot;
    f.code = code;
    (f.new_pin, f.again) = ("98765".into(), "98765".into());
    b.press(Key::Enter);
    assert!(b.app.vault.is_some());
    assert!(b.app.db.open_vault(crate::vault::Lock::Pin, "98765").is_ok());
}

#[test]
fn working_in_the_protected_folder() {
    let mut b = Bench::new("protected-use", 10);
    let ctx = b.ctx.clone();
    b.app.apply(&ctx, Action::OpenProtected);
    set_up_protected(&mut b);
    code_noted(&mut b);
    b.app.apply(&ctx, Action::OpenProtected);
    b.frame(vec![]);
    let inner = |b: &mut Bench, a: Action| {
        let ctx = b.ctx.clone();
        b.app.vault.as_mut().unwrap().app.apply(&ctx, a);
        b.frame(vec![]);
        b.frame(vec![]);
    };
    let saved = |b: &Bench| b.app.db.open_vault(crate::vault::Lock::Pin, "2468").unwrap().1.load().unwrap();

    // The usual shortcuts work on what is in it, and it is saved right away.
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    type_in(&mut b, "Only here");
    b.key(Key::Enter, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(saved(&b).notes[0].notes, "Only here");
    assert!(b.app.lib.notes.is_empty());
    let note = saved(&b).notes[0].id;
    inner(&mut b, Action::TrashMany(vec![note]));
    assert!(saved(&b).notes.is_empty());
    b.key(Key::Z, Modifiers::COMMAND);
    b.frame(vec![]);
    assert_eq!(saved(&b).notes.len(), 1);

    // Every dialog and view draws.
    for a in [
        Action::AddBookmark,
        Action::NewFolder(None),
        Action::NewTag,
        Action::Collection(CollectionAction::New(vec![note])),
    ] {
        inner(&mut b, a);
        assert!(b.app.vault.as_ref().unwrap().app.dialog.is_some());
        b.app.vault.as_mut().unwrap().app.dialog = None;
    }
    for view in [View::Notes, View::Recent, View::Trash, View::Links, View::All] {
        inner(&mut b, Action::Show(view));
    }

    // Deleting for good: the backup is of the main database, with the folder as it was before.
    b.app.vault.as_mut().unwrap().app.backup_before(crate::backups::Reason::BeforeDeletingForever);
    b.frame(vec![]);
    let backups = crate::backups::list(&b.path);
    let made = backups.iter().find(|x| x.reason == "Before deleting for good").unwrap();
    assert!(made.bytes > 0);
    assert!(!std::path::Path::new("Backups").exists());
    let _ = std::fs::remove_file(&made.path);

    // Out again.
    inner(&mut b, Action::Unprotect(What::Items(vec![note])));
    assert_eq!((b.app.lib.notes.len(), saved(&b).notes.len()), (1, 0));
    assert!(b.app.vault.as_ref().unwrap().app.toast.as_ref().unwrap().message.ends_with("moved out, to Notes"));

    // Back to the rest and in again without the PIN, until it has been left alone for a while.
    inner(&mut b, Action::LeaveProtected);
    assert!(!b.app.vault.as_ref().unwrap().showing);
    b.app.apply(&ctx, Action::Protect(What::Items(vec![1])));
    assert_eq!((b.app.lib.bookmarks.len(), saved(&b).bookmarks.len()), (9, 1));
    b.app.apply(&ctx, Action::OpenProtected);
    b.key(Key::N, Modifiers::COMMAND | Modifiers::SHIFT);
    b.frame(vec![]);
    type_in(&mut b, "Half a thou");
    b.app.vault.as_mut().unwrap().used -= 301;
    b.frame(vec![]);
    assert!(b.app.vault.is_none(), "it locks by itself");
    assert_eq!(saved(&b).notes[0].notes, "Half a thou", "and keeps what was being written");

    // As soon as it is left.
    b.app.db.set_setting("vault_lock", "0").unwrap();
    b.app.apply(&ctx, Action::OpenProtected);
    b.frame(vec![]);
    b.frame(vec![]);
    type_in(&mut b, "2468");
    b.press(Key::Enter);
    inner(&mut b, Action::Show(View::Notes));
    b.app.vault.as_mut().unwrap().app.apply(&ctx, Action::LeaveProtected);
    b.frame(vec![]);
    assert!(b.app.vault.is_none());

    // Its settings, and deleting it.
    for step in [
        protected_ui::Step::Settings,
        protected_ui::Step::ChangePin,
        protected_ui::Step::NewCode,
        protected_ui::Step::Delete,
    ] {
        b.app.apply(&ctx, Action::ProtectedSettings);
        protected_form(&mut b).step = step;
        b.frame(vec![]);
        b.frame(vec![]);
        b.press(Key::Escape);
        assert!(b.app.dialog.is_none(), "{step:?}");
    }
}

#[test]
fn moving_says_what_is_lost() {
    let mut b = Bench::new("protected-ask", 10);
    let ctx = b.ctx.clone();
    b.app.apply(&ctx, Action::OpenProtected);
    set_up_protected(&mut b);
    code_noted(&mut b);
    b.app.db.add_collection("Trip", "", 0, &[1, 2]).unwrap();
    b.app.db.connect_all(&[2, 3]).unwrap();
    b.app.reload();
    let asked = |b: &Bench| match &b.app.dialog {
        Some(Dialog::Confirm { message, .. }) => message.clone(),
        _ => String::new(),
    };
    b.app.apply(&ctx, Action::Protect(What::Items(vec![2])));
    assert!(asked(&b).ends_with(
        "On the way, this is taken out of the collection \u{201C}Trip\u{201D} and disconnected from what stays behind."
    ));
    b.frame(vec![]);
    b.frame(vec![]);
    assert_eq!(b.app.lib.bookmarks.len(), 10);
    b.app.dialog = None;
    b.app.move_confirmed();
    assert_eq!(b.app.lib.bookmarks.len(), 9);
    b.app.apply(&ctx, Action::Protect(What::Items(vec![5, 6])));
    assert!(b.app.dialog.is_none(), "nothing to ask");
    assert_eq!(b.app.lib.bookmarks.len(), 7);
}
