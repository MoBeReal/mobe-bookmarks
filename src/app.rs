//! The main window: sidebar, bookmark list and dialogs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Key, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::db::{self, Bookmark, BookmarkInput, Db, Id, Library, LinkStatus, ReadState};
use crate::search::days_ago;
use crate::theme;
use crate::undo::Change;
use crate::vault::What;
use crate::widgets::{self, Icon, NavItem};

mod backup_ui;
mod board_ui;
mod browser_ui;
mod cards_ui;
mod cleanup_ui;
mod collections_ui;
mod connections_ui;
mod export_ui;
mod icons;
mod import_ui;
mod links_ui;
mod lookback_ui;
mod notes_ui;
mod offline_ui;
mod protected_ui;
mod rescue_ui;
mod searches_ui;
mod settings_ui;
mod suggest_ui;
mod tags_ui;
mod trash_ui;
mod update_ui;
use collections_ui::{CollectionAction, InCollection};
use import_ui::ImportState;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    All,
    /// Bookmarks added lately, grouped by day.
    Recent,
    /// A few forgotten things each day.
    LookBack,
    ReadLater,
    Unsorted,
    Notes,
    Collection(Id),
    Folder(Id),
    Tag(Id),
    Duplicates,
    Trash,
    /// Broken, moved and uncertain links found by the link checker.
    Links,
}

/// Which link problems the Link problems view shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ProblemFilter {
    All,
    Broken,
    Moved,
    Uncertain,
    Works,
    NotChecked,
    /// Found broken by the last weekly check.
    New,
}

impl ProblemFilter {
    fn label(self) -> &'static str {
        match self {
            ProblemFilter::All => "All problems",
            ProblemFilter::Broken => "Broken",
            ProblemFilter::Moved => "Moved",
            ProblemFilter::Uncertain => "Uncertain",
            ProblemFilter::Works => "Works",
            ProblemFilter::NotChecked => "Not checked yet",
            ProblemFilter::New => "Newly broken",
        }
    }
}

/// When the links in the reading list were added.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Age {
    Any,
    Week,
    Month,
    OverMonth,
    OverHalfYear,
    OverYear,
}

impl Age {
    const ALL: [Age; 6] = [Age::Any, Age::Week, Age::Month, Age::OverMonth, Age::OverHalfYear, Age::OverYear];

    fn label(self) -> &'static str {
        match self {
            Age::Any => "Added any time",
            Age::Week => "Last 7 days",
            Age::Month => "Last 30 days",
            Age::OverMonth => "Over a month ago",
            Age::OverHalfYear => "Over 6 months ago",
            Age::OverYear => "Over a year ago",
        }
    }
    /// From when to when, in seconds like `added_at`.
    fn range(self) -> crate::search::Range {
        let (from, to) = match self {
            Age::Any => (i64::MIN, i64::MAX),
            Age::Week => (days_ago(6), i64::MAX),
            Age::Month => (days_ago(29), i64::MAX),
            Age::OverMonth => (i64::MIN, days_ago(30)),
            Age::OverHalfYear => (i64::MIN, days_ago(180)),
            Age::OverYear => (i64::MIN, days_ago(365)),
        };
        crate::search::Range { from, to }
    }
}

/// How far back "Recently added" looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RecentPeriod {
    Today,
    Week,
    Month,
    Quarter,
}

impl RecentPeriod {
    const ALL: [RecentPeriod; 4] =
        [RecentPeriod::Today, RecentPeriod::Week, RecentPeriod::Month, RecentPeriod::Quarter];

    fn label(self) -> &'static str {
        match self {
            RecentPeriod::Today => "Today",
            RecentPeriod::Week => "Last 7 days",
            RecentPeriod::Month => "Last 30 days",
            RecentPeriod::Quarter => "Last 3 months",
        }
    }
    fn days(self) -> i64 {
        match self {
            RecentPeriod::Today => 1,
            RecentPeriod::Week => 7,
            RecentPeriod::Month => 30,
            RecentPeriod::Quarter => 91,
        }
    }
    fn key(self) -> &'static str {
        match self {
            RecentPeriod::Today => "today",
            RecentPeriod::Week => "week",
            RecentPeriod::Month => "month",
            RecentPeriod::Quarter => "quarter",
        }
    }
    fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|p| p.key() == key).unwrap_or(RecentPeriod::Week)
    }
    /// Start of the period (local midnight), in seconds like `added_at`.
    fn since(self) -> i64 {
        days_ago(self.days() - 1)
    }
}

/// "Today", "Yesterday", the weekday this week, else the date. For the Recently added groups.
fn day_label(added_at: i64) -> String {
    use chrono::TimeZone;
    let today = chrono::Local::now().date_naive();
    let Some(day) = chrono::Local.timestamp_opt(added_at, 0).single().map(|t| t.date_naive()) else {
        return String::new();
    };
    match (today - day).num_days() {
        ..=0 => "Today".into(),
        1 => "Yesterday".into(),
        2..=6 => day.format("%A").to_string(),
        _ if day.format("%Y").to_string() == today.format("%Y").to_string() => day.format("%A, %B %-d").to_string(),
        _ => day.format("%B %-d, %Y").to_string(),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Newest,
    Oldest,
    Title,
    /// The order the user arranged by dragging (and imports keep the browser's order).
    Custom,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Sort::Newest => "Newest first",
            Sort::Oldest => "Oldest first",
            Sort::Title => "Title A–Z",
            Sort::Custom => "Custom order",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Sort::Newest => "newest",
            Sort::Oldest => "oldest",
            Sort::Title => "title",
            Sort::Custom => "custom",
        }
    }
    fn from_key(s: &str) -> Self {
        match s {
            "oldest" => Sort::Oldest,
            "title" => Sort::Title,
            "custom" => Sort::Custom,
            _ => Sort::Newest,
        }
    }
}

/// What is being typed about a bookmark or a note.
struct BookmarkForm {
    id: Option<Id>,
    /// A note: its text is in `notes`, and it has no address.
    note: bool,
    /// The note's text when the dialog opened, to notice what isn't saved yet.
    saved_text: String,
    /// Notes: show the title, folder and tags too.
    details: bool,
    /// The collection a new one goes into.
    collection: Option<Id>,
    url: String,
    title: String,
    notes: String,
    folder_id: Option<Id>,
    reading_list: bool,
    original_read_state: ReadState,
    tag_ids: Vec<Id>,
    new_tag: String,
    /// Suggested tags, and the address and title they were worked out for.
    suggested: (String, Vec<Id>),
    connect: Box<connections_ui::ConnectField>,
    error: Option<String>,
    focus_first: bool,
}

enum Dialog {
    Bookmark(BookmarkForm),
    Folder {
        id: Option<Id>,
        parent: Option<Id>,
        name: String,
        error: Option<String>,
        focus_first: bool,
    },
    Tag {
        id: Option<Id>,
        name: String,
        color: usize,
        error: Option<String>,
        focus_first: bool,
    },
    /// Name the folder made by dropping bookmarks onto another bookmark.
    Merge {
        target: Id,
        dragged: Vec<Id>,
        name: String,
        error: Option<String>,
        focus_first: bool,
    },
    Confirm {
        title: String,
        message: String,
        /// Label of the red button, which carries out `target`.
        confirm: String,
        target: DeleteTarget,
        /// An optional second choice, shown as a plain button (e.g. "Keep bookmarks").
        alt: Option<(String, DeleteTarget)>,
    },
    /// Merge the tags `from` into another one.
    MergeTags {
        into: Id,
        from: Vec<Id>,
        error: Option<String>,
    },
    Search(searches_ui::SearchForm),
    Collection(collections_ui::CollectionForm),
    /// A heading or a comment in a collection.
    Line(collections_ui::LineForm),
    ExportCollection(export_ui::ExportForm),
    Import(Box<ImportState>),
    Backups(Box<backup_ui::BackupsState>),
    Browser(Box<browser_ui::BrowserState>),
    Updates,
    Settings,
    CleanUp(Box<cleanup_ui::CleanUpState>),
    Rescue(Box<rescue_ui::RescueState>),
    Protected(Box<protected_ui::ProtectedForm>),
}

#[derive(Clone, Copy)]
enum DeleteTarget {
    /// Move a folder to the Trash, with its bookmarks or keeping them (moved to Unsorted).
    TrashFolder {
        id: Id,
        keep_bookmarks: bool,
    },
    /// Move every bookmark that isn't in a folder to the Trash.
    TrashUnsorted,
    /// Keep one copy of each page that is saved more than once.
    Duplicates,
    /// Tags are deleted directly (they hold no bookmarks).
    Tag(Id),
    /// Permanent deletes, from the Trash.
    BookmarkForever(Id),
    FolderForever(Id),
    CollectionForever(Id),
    EmptyTrash,
    /// Not a delete: moves `BookmarkApp::moving` into the protected folder, or out of it.
    Moving,
}

/// What is being dragged.
#[derive(Clone, Debug)]
enum Drag {
    Bookmarks(Vec<Id>),
    Folder(Id),
    /// A heading in the collection that is showing, by its place there.
    Heading(usize),
}

/// Places in the sidebar that accept a drop.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DropTarget {
    ReadLater,
    Unsorted,
    Trash,
    Folder(Id),
    TopLevel,
    Tag(Id),
    Collection(Id),
    Protected,
}

/// Things the user asked for while the UI was being drawn; applied afterwards.
enum Action {
    Show(View),
    Open(Id),
    /// The page that a note is from.
    OpenSource(Id),
    AddBookmark,
    /// Write a note, in this folder.
    AddNote(Option<Id>),
    EditBookmark(Id),
    /// Edit it, ready to look for something to connect it to.
    Connect(Id),
    ConnectAll(Vec<Id>),
    /// Look for the page's picture again.
    RefreshPicture(Id),
    Collection(CollectionAction),
    /// Look back: these stay as they are, and a few more to look at.
    Keep(Vec<Id>),
    MoreLookBack,
    Select {
        id: Id,
        ctrl: bool,
        shift: bool,
    },
    SelectAll,
    ClearSelection,
    Step(Step, bool),
    OpenMany(Vec<Id>),
    TrashMany(Vec<Id>),
    SetReadState(Vec<Id>, ReadState),
    Move(Vec<Id>, Option<Id>),
    TagMany(Vec<Id>, Id),
    UntagMany(Vec<Id>, Id),
    MoveFolder(Id, Option<Id>),
    AskMerge {
        target: Id,
        dragged: Vec<Id>,
    },
    /// Put `ids` just before or after `target`, in target's folder (custom order).
    Reorder {
        target: Id,
        after: bool,
        ids: Vec<Id>,
    },
    CopyLink(Id),
    NewFolder(Option<Id>),
    RenameFolder(Id),
    AskDeleteFolder(Id),
    NewTag,
    EditTag(Id),
    AskDeleteTag(Id),
    AskMergeTags(Id),
    RunSearch(Id),
    SaveSearch,
    EditSearch(Id),
    DeleteSearch(Id),
    ToggleExpanded(Id),
    OpenImport,
    OpenSettings,
    OpenBackups,
    OpenBrowser,
    OpenUpdates,
    AskDeleteUnsorted,
    RestoreBookmark(Id),
    RestoreFolder(Id),
    AskDeleteForever(DeleteTarget),
    Undo,
    Redo,
    /// Duplicates: keep this copy only.
    KeepOnly(Id),
    AskCleanDuplicates,
    CheckLinks(Vec<Id>),
    StopCheck,
    UseNewAddress(Vec<Id>),
    /// Look for saved links with tracking codes or other extras.
    OpenCleanUp,
    /// Give these bookmarks a shorter address.
    Shorten(Vec<(Id, String)>),
    MarkLinksOk(Vec<Id>),
    OpenArchive(Id),
    /// Look for copies of these pages in the Wayback Machine.
    FindCopies(Vec<Id>),
    /// Back to the address a bookmark had before it was switched to an archived copy.
    UseOriginal(Vec<Id>),
    ShowNewlyBroken,
    DismissNewlyBroken,
    OpenOffline(Id),
    SaveOffline(Vec<Id>),
    DeleteOffline(Id),
    OpenProtected,
    LockProtected,
    /// From the protected folder back to the rest.
    LeaveProtected,
    ProtectedSettings,
    /// Move something into the protected folder, or out of it.
    Protect(What),
    Unprotect(What),
}

struct Toast {
    message: String,
    error: bool,
    /// Time it appeared (0 until first drawn).
    started: f64,
    /// Offer "Undo" for the last change.
    undo: bool,
}

/// A change that can be undone (or done again), and how it was announced.
struct UndoStep {
    label: String,
    change: Change,
}

/// How many changes can be undone.
const UNDO_STEPS: usize = 100;

/// Everything the list depends on; when it changes, the list is worked out again.
#[derive(PartialEq, Eq)]
struct ListKey {
    revision: u64,
    /// Of the offline copies' text.
    words: u64,
    view: View,
    search: String,
    sort: Sort,
    show_read: bool,
    problem_filter: ProblemFilter,
    /// Start of the "Recently added" period and of the reading list's (they move at midnight).
    since: i64,
    age: crate::search::Range,
    /// Of what came up in Look back.
    look_back: u64,
}

const ROW_HEIGHT: f32 = 56.0;
const ROW_GAP: f32 = 2.0;
const HEADING_HEIGHT: f32 = 26.0;

/// The bookmarks in the list and where each one goes, so only those in view are drawn.
#[derive(Default)]
struct ListData {
    ids: Vec<Id>,
    /// Top of each row.
    tops: Vec<f32>,
    /// Headings, such as the days in "Recently added": (top, text, how many bookmarks).
    headings: Vec<(f32, String, usize)>,
    /// Where a new part starts: the place of its first bookmark, and its heading if it has one.
    parts: Vec<(usize, Option<usize>)>,
    /// For bookmarks found by the text of their offline copy: what it says there.
    snippets: HashMap<Id, String>,
    height: f32,
}

/// Moves in the list with the keyboard.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
    /// Among cards.
    Left,
    Right,
}

pub struct BookmarkApp {
    ctx: egui::Context,
    /// The name of the protected folder, if there is one, and the folder itself while it is unlocked.
    vault_name: Option<String>,
    vault: Option<protected_ui::OpenFolder>,
    /// Set in the app that draws the protected folder, not in the main one.
    inside: Option<protected_ui::Inside>,
    /// What a "Move?" question is about, and what moves in once the PIN dialog is gone.
    moving: Option<What>,
    after_dialog: Option<What>,
    db: Db,
    lib: Library,
    /// Goes up each time `lib` is loaded again.
    revision: u64,
    list_cache: RefCell<Option<(ListKey, Rc<ListData>)>>,
    /// Sidebar numbers that take a while to count: extra copies, and bookmarks per folder.
    extra_copies: usize,
    /// Saved links with tracking codes.
    tracked: usize,
    folder_counts: HashMap<Id, usize>,
    /// The row the keyboard is on, and a row to bring into view.
    cursor: Option<Id>,
    scroll_to: Option<Id>,
    /// Go back to the top of the list (another view or search).
    scroll_top: bool,
    /// How many rows fit in the window.
    page_rows: usize,
    /// Show cards with page pictures in place of rows.
    cards: bool,
    /// Collections shown as a board, with their headings as columns.
    boards: HashSet<Id>,
    /// Go to the board's last column: it is new.
    scroll_board_end: bool,
    /// Where each card of the list is, for the arrow keys (empty when it shows rows).
    card_places: Vec<Rect>,
    pictures: RefCell<cards_ui::PictureCache>,
    show_pictures: bool,
    view: View,
    search: String,
    sort: Sort,
    show_read: bool,
    expanded: HashSet<Id>,
    /// Selected bookmarks (Ctrl+click and Shift+click select several).
    selected: Vec<Id>,
    /// Where a Shift+click range starts.
    anchor: Option<Id>,
    dialog: Option<Dialog>,
    toast: Option<Toast>,
    /// Changes that can be undone, and undone ones that can be done again; the latest is last.
    undo: Vec<UndoStep>,
    redo: Vec<UndoStep>,
    /// The last write changed something, and hasn't been announced yet.
    unannounced: bool,
    /// The link check in progress, if any.
    checker: Option<crate::linkcheck::Checker>,
    /// Results not yet saved (they are saved a few times a second, not one by one).
    check_pending: Vec<crate::linkcheck::CheckResult>,
    check_saved_at: f64,
    problem_filter: ProblemFilter,
    recent: RecentPeriod,
    /// Which part of the reading list to show, by when the links were added.
    age: Age,
    /// Weekly check: the setting, whether it is running now, and when to look again if it is due.
    auto_check: bool,
    checking_weekly: bool,
    next_auto_check: f64,
    online_probe: Option<std::sync::mpsc::Receiver<bool>>,
    /// Links the last weekly check found newly broken, and whether the user has seen that.
    new_broken: Vec<Id>,
    new_broken_seen: bool,
    /// Offline copies, and the background work of saving them.
    offline: HashMap<Id, crate::db::OfflineCopy>,
    offline_on: bool,
    offline_requested: HashSet<Id>,
    offline_revision: Option<u64>,
    saver: Option<crate::offline::Saver>,
    theme_choice: theme::ThemeChoice,
    /// Website icons (inside a RefCell: rows are drawn through `&self`).
    icons: RefCell<icons::IconCache>,
    show_icons: bool,
    /// Leave tracking codes out of new addresses.
    clean_links: bool,
    logo: Option<egui::TextureHandle>,
    updates: update_ui::Updates,
    page_words: searches_ui::PageWords,
    search_counts: RefCell<searches_ui::SearchCounts>,
    look_back: lookback_ui::LookBack,
    /// What seems to belong in collections, and whether collections show it.
    suggestions: RefCell<Option<suggest_ui::SuggestionCache>>,
    show_suggestions: bool,
    /// Copies the backups to a second folder, if one was chosen.
    second_copy: crate::backups::SecondCopy,
    /// The window's place when it was last neither minimized nor closed (see `save`).
    window_place: Option<String>,
    /// Last seen database version, to notice bookmarks saved from the browser.
    db_version: i64,
    /// Last "saved from your browser" message already shown.
    browser_seen: Option<String>,
    /// The theme last applied (true = dark), so it is only redone when it changes.
    applied_dark: Option<bool>,
    /// The choice of theme the window's title bar was last told about.
    applied_theme: Option<theme::ThemeChoice>,
    focus_search: bool,
    /// Take the keyboard out of the search box, so it moves in the list.
    leave_search: bool,
}

impl BookmarkApp {
    pub fn new(cc: &eframe::CreationContext<'_>, db: Db) -> Self {
        // Once a day, keep a copy of everything.
        let backup_error = crate::backups::daily(&db).err();
        let mut app = Self::with_db(&cc.egui_ctx, db);
        app.tidy_offline();
        app.tidy_pictures();
        app.window_place = cc.storage.and_then(|s| s.get_string(WINDOW_KEY));
        // Today's backup, and any made while the folder wasn't there.
        app.second_copy.start(&app.db);
        browser_ui::watch_database(cc.egui_ctx.clone(), app.db.path().to_path_buf());
        // Keep the extension's files and the helper up to date with this version.
        std::thread::spawn(crate::browsers::refresh_if_connected);
        app.note_version();
        app.daily_update_check(&cc.egui_ctx);
        if let Some(e) = backup_error {
            app.notify_error(e);
        }
        app
    }

    /// The app without its background work (also used by the tests).
    fn with_db(ctx: &egui::Context, db: Db) -> Self {
        theme::install_fonts(ctx);
        Self::build(ctx, db)
    }

    fn build(ctx: &egui::Context, db: Db) -> Self {
        let theme_choice = theme::ThemeChoice::from_key(&db.setting("theme").unwrap_or_default());
        let sort = Sort::from_key(&db.setting("sort").unwrap_or_default());
        let recent = RecentPeriod::from_key(&db.setting("recent").unwrap_or_default());
        let clean_links = db.cleans_links();
        let show_icons = db.setting("icons").as_deref() != Some("off");
        let icons = icons::IconCache::new(db.favicons().unwrap_or_default());
        let cards = db.setting("layout").as_deref() == Some("cards");
        let boards = board_ui::load(&db);
        let show_pictures = db.setting("pictures").as_deref() != Some("off");
        let pictures = RefCell::new(cards_ui::PictureCache::new(crate::pictures::folder(db.path())));
        let lib = db.load().unwrap_or_default();
        let expanded = lib.folders.iter().map(|f| f.id).collect();
        let updates = update_ui::Updates::new(&db);
        let on = |key: &str| db.setting(key).as_deref() != Some("off");
        let (auto_check, offline_on) = (on("auto_check"), on("offline"));
        let show_suggestions = on("suggestions");
        let offline = db.offline_copies().unwrap_or_default();
        let mut app = Self {
            ctx: ctx.clone(),
            vault_name: db.vault_name().ok().flatten(),
            vault: None,
            inside: None,
            moving: None,
            after_dialog: None,
            db,
            lib,
            revision: 0,
            list_cache: RefCell::new(None),
            extra_copies: 0,
            tracked: 0,
            folder_counts: HashMap::new(),
            cursor: None,
            scroll_to: None,
            scroll_top: false,
            page_rows: 10,
            cards,
            boards,
            scroll_board_end: false,
            card_places: Vec::new(),
            pictures,
            show_pictures,
            view: View::All,
            search: String::new(),
            sort,
            show_read: false,
            expanded,
            selected: Vec::new(),
            anchor: None,
            dialog: None,
            toast: None,
            undo: Vec::new(),
            redo: Vec::new(),
            unannounced: false,
            checker: None,
            check_pending: Vec::new(),
            check_saved_at: 0.0,
            problem_filter: ProblemFilter::All,
            recent,
            age: Age::Any,
            auto_check,
            checking_weekly: false,
            next_auto_check: 0.0,
            online_probe: None,
            new_broken: Vec::new(),
            new_broken_seen: true,
            offline,
            offline_on,
            offline_requested: HashSet::new(),
            offline_revision: None,
            saver: None,
            theme_choice,
            applied_dark: None,
            applied_theme: None,
            icons,
            show_icons,
            clean_links,
            logo: load_logo(ctx),
            updates,
            page_words: searches_ui::PageWords { stale: true, ..Default::default() },
            search_counts: RefCell::new(None),
            look_back: Default::default(),
            suggestions: RefCell::new(None),
            show_suggestions,
            second_copy: Default::default(),
            window_place: None,
            db_version: 0,
            browser_seen: None,
            focus_search: false,
            leave_search: false,
        };
        app.count_for_sidebar();
        app.load_new_broken();
        app.db_version = app.db.data_version();
        app.browser_seen = app.db.setting(crate::bridge::LAST_SAVED_SETTING);
        app
    }

    fn count_for_sidebar(&mut self) {
        self.extra_copies = self.lib.duplicate_groups().values().map(|ids| ids.len() - 1).sum();
        self.folder_counts = self.lib.folder_counts();
        self.tracked = self.lib.bookmarks.iter().filter(|b| crate::cleanurl::clean(&b.url) != b.url).count();
    }

    fn reload(&mut self) {
        self.reload_and_compare(false);
    }

    /// Loads the library again. With `compare`, returns what is different from before.
    fn reload_and_compare(&mut self, compare: bool) -> Change {
        let mut change = Change::default();
        match self.db.load() {
            Ok(lib) => {
                if compare {
                    change = Change::between(&self.lib, &lib);
                }
                self.lib = lib;
                self.forget_boards();
            }
            Err(e) => self.notify_error(format!("Could not read the database: {e}")),
        }
        self.revision += 1;
        self.count_for_sidebar();
        let lib = &self.lib;
        self.selected.retain(|id| lib.bookmark(*id).is_some());
        let view_gone = match self.view {
            View::Folder(id) => self.lib.folder(id).is_none(),
            View::Tag(id) => self.lib.tag(id).is_none(),
            View::Collection(id) => self.lib.collection(id).is_none(),
            _ => false,
        };
        if view_gone {
            self.view = View::All;
        }
        change
    }

    fn poll_icons(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let fetched = self.icons.borrow_mut().poll(now);
        if !fetched.is_empty() {
            // Not worth bothering the user if this fails: icons are fetched again next time.
            let _ = self.db.save_favicons(&fetched);
        }
        if self.icons.borrow().busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    /// Makes a safety backup; a failure is reported but doesn't block what follows.
    fn backup_before(&mut self, reason: crate::backups::Reason) {
        if self.back_up_outside() {
            return;
        }
        if let Err(e) = crate::backups::make(&self.db, reason) {
            self.notify_error(e);
        }
        self.second_copy.start(&self.db);
    }

    fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast { message: msg.into(), error: false, started: 0.0, undo: false });
    }

    /// Announces what `change` just did, with an "Undo" button.
    fn notify_done(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        // Nothing to undo if nothing changed (a tag the bookmarks already had, say).
        let undo = std::mem::take(&mut self.unannounced);
        if undo && let Some(step) = self.undo.last_mut() {
            step.label = msg.clone();
        }
        self.toast = Some(Toast { message: msg, error: false, started: 0.0, undo });
    }

    /// Names the change just made for "Undone: …", without a message now.
    fn label_change(&mut self, label: String) {
        if std::mem::take(&mut self.unannounced)
            && let Some(step) = self.undo.last_mut()
        {
            step.label = label;
        }
    }

    fn notify_error(&mut self, msg: impl Into<String>) {
        self.toast = Some(Toast { message: msg.into(), error: true, started: 0.0, undo: false });
    }

    /// Runs a database write, reloads, and reports failures.
    fn write<T>(&mut self, result: rusqlite::Result<T>) -> Option<T> {
        match result {
            Ok(v) => {
                self.reload();
                Some(v)
            }
            Err(e) => {
                self.notify_error(format!("Could not save: {e}"));
                None
            }
        }
    }

    /// Like `write`, for changes to the bookmarks that can be undone.
    fn change<T>(&mut self, f: impl FnOnce(&mut Db) -> rusqlite::Result<T>) -> Option<T> {
        // Something saved from the browser this very moment isn't part of the change.
        if self.db.data_version() != self.db_version {
            self.reload();
        }
        self.unannounced = false;
        match f(&mut self.db) {
            Ok(v) => {
                let change = self.reload_and_compare(true);
                if !change.is_empty() {
                    self.undo.push(UndoStep { label: "Change".into(), change });
                    if self.undo.len() > UNDO_STEPS {
                        self.undo.remove(0);
                    }
                    self.redo.clear();
                    self.unannounced = true;
                    // The button on an older message would undo this instead.
                    if let Some(t) = &mut self.toast {
                        t.undo = false;
                    }
                }
                Some(v)
            }
            Err(e) => {
                self.notify_error(format!("Could not save: {e}"));
                None
            }
        }
    }

    /// After something that can't be undone: what came before it can't be either.
    fn forget_undo(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// Undoes the last change, or does the last undone one again.
    fn undo_or_redo(&mut self, undo: bool) {
        let Some(step) = (if undo { self.undo.pop() } else { self.redo.pop() }) else {
            self.notify(if undo { "Nothing to undo" } else { "Nothing to redo" });
            return;
        };
        if self.db.data_version() != self.db_version {
            self.reload();
        }
        match self.db.revert(&step.change) {
            Ok(same_ids) => {
                let change = self.reload_and_compare(true);
                self.notify(format!("{}: {}", if undo { "Undone" } else { "Done again" }, step.label));
                let back = UndoStep { label: step.label, change };
                if undo {
                    self.redo.push(back)
                } else {
                    self.undo.push(back)
                }
                if !same_ids {
                    self.forget_undo();
                }
                // Clean-ups move offline copies between bookmarks.
                self.offline = self.db.offline_copies().unwrap_or_default();
                self.page_words.stale = true;
            }
            Err(e) => self.notify_error(format!("Could not undo: {e}")),
        }
    }

    // ---------------------------------------------------------------------
    // Which bookmarks to show
    // ---------------------------------------------------------------------

    /// What the list shows. Worked out again only when something it depends on has changed.
    fn list(&self) -> Rc<ListData> {
        let key = ListKey {
            revision: self.revision,
            words: self.page_words.revision,
            view: self.view,
            search: self.search.trim().to_string(),
            sort: self.sort,
            show_read: self.show_read,
            problem_filter: self.problem_filter,
            since: self.recent.since(),
            age: self.age.range(),
            look_back: self.look_back.revision,
        };
        let mut cache = self.list_cache.borrow_mut();
        if let Some((k, data)) = cache.as_ref()
            && *k == key
        {
            return data.clone();
        }
        let (list, in_page) = self.visible_bookmarks();
        let searching = !key.search.is_empty();
        let by_day = self.view == View::Recent && !searching;
        let grouped = self.view == View::Duplicates && !searching;
        let mut data = ListData::default();
        let mut last = String::new();
        for b in list {
            if let Some(words) = in_page.get(&b.id) {
                if data.snippets.is_empty() {
                    // They come after the others, under a heading.
                    data.height += if data.ids.is_empty() { 0.0 } else { 10.0 };
                    data.parts.push((data.ids.len(), Some(data.headings.len())));
                    data.headings.push((data.height, "In the text of offline copies".into(), in_page.len()));
                    data.height += HEADING_HEIGHT;
                }
                let snippet = self.page_words.pages.get(&b.id).and_then(|p| p.snippet(words));
                data.snippets.insert(b.id, snippet.unwrap_or_default());
            }
            if by_day {
                let day = day_label(b.added_at);
                if day != last {
                    if !last.is_empty() {
                        data.height += 10.0;
                    }
                    data.parts.push((data.ids.len(), Some(data.headings.len())));
                    data.headings.push((data.height, day.clone(), 0));
                    data.height += HEADING_HEIGHT;
                    last = day;
                }
                if let Some(d) = data.headings.last_mut() {
                    d.2 += 1;
                }
            } else if grouped {
                // A little space between each group of copies.
                let key = db::url_key(&b.url);
                if !last.is_empty() && key != last {
                    data.parts.push((data.ids.len(), None));
                    data.height += 12.0;
                }
                last = key;
            }
            data.ids.push(b.id);
            data.tops.push(data.height);
            data.height += ROW_HEIGHT + ROW_GAP;
        }
        let data = Rc::new(data);
        *cache = Some((key, data.clone()));
        data
    }

    /// The bookmarks to show, in order. When searching, also those that were found only by the
    /// text of their offline copy (they come last), with the words found there.
    fn visible_bookmarks(&self) -> (Vec<&Bookmark>, HashMap<Id, String>) {
        let mut in_page = HashMap::new();
        let mut list: Vec<&Bookmark> = if !self.search.trim().is_empty() {
            let hits = crate::search::Index::new(&self.lib).find(&self.search, &self.page_words.pages);
            hits.into_iter()
                .map(|h| {
                    if let Some(words) = h.in_page {
                        in_page.insert(h.bookmark.id, words);
                    }
                    h.bookmark
                })
                .collect()
        } else {
            match self.view {
                // Few enough in there to show the notes too.
                View::All if self.inside.is_some() => self.lib.items().collect(),
                View::All => self.lib.bookmarks.iter().collect(),
                View::Recent => {
                    // Always newest first, so the day groups read from today backwards.
                    let since = self.recent.since();
                    let mut list: Vec<&Bookmark> = self.lib.bookmarks.iter().filter(|b| b.added_at >= since).collect();
                    list.sort_by(|a, b| b.added_at.cmp(&a.added_at).then(b.id.cmp(&a.id)));
                    return (list, in_page);
                }
                View::LookBack => {
                    let list = self.left_to_look_back_on().into_iter().filter_map(|id| self.lib.bookmark(id));
                    return (list.collect(), in_page);
                }
                View::Unsorted => self.lib.bookmarks.iter().filter(|b| b.folder_id.is_none()).collect(),
                View::ReadLater => self
                    .lib
                    .bookmarks
                    .iter()
                    .filter(|b| {
                        b.read_state == ReadState::Unread || (self.show_read && b.read_state == ReadState::Read)
                    })
                    .filter(|b| self.age.range().contains(b.added_at))
                    .collect(),
                View::Folder(id) => {
                    let ids: HashSet<Id> = self.lib.descendants(id).into_iter().collect();
                    self.lib.items().filter(|b| b.folder_id.is_some_and(|f| ids.contains(&f))).collect()
                }
                View::Notes => self.lib.notes.iter().collect(),
                View::Collection(id) => {
                    let list = self.lib.collection(id).map(|c| self.lib.in_collection(c).collect());
                    return (list.unwrap_or_default(), in_page);
                }
                View::Tag(id) => self.lib.items().filter(|b| b.tag_ids.contains(&id)).collect(),
                View::Trash => Vec::new(),
                View::Links => {
                    let f = self.problem_filter;
                    let mut list: Vec<&Bookmark> = self
                        .lib
                        .bookmarks
                        .iter()
                        .filter(|b| match f {
                            ProblemFilter::All => b.link_status.is_problem(),
                            ProblemFilter::Broken => b.link_status == LinkStatus::Broken,
                            ProblemFilter::Moved => b.link_status == LinkStatus::Moved,
                            ProblemFilter::Uncertain => b.link_status == LinkStatus::Uncertain,
                            ProblemFilter::Works => b.link_status == LinkStatus::Ok,
                            ProblemFilter::NotChecked => b.link_status == LinkStatus::Unchecked,
                            ProblemFilter::New => {
                                b.link_status == LinkStatus::Broken && self.new_broken.contains(&b.id)
                            }
                        })
                        .collect();
                    // Most serious first.
                    let rank = |s: LinkStatus| match s {
                        LinkStatus::Broken => 0,
                        LinkStatus::Moved => 1,
                        _ => 2,
                    };
                    list.sort_by_key(|b| (rank(b.link_status), b.title.to_lowercase()));
                    return (list, in_page);
                }
                View::Duplicates => {
                    // Keep each group of copies together, oldest first.
                    let ids: HashSet<Id> = self.lib.duplicate_groups().into_values().flatten().collect();
                    let mut list: Vec<&Bookmark> = self.lib.bookmarks.iter().filter(|b| ids.contains(&b.id)).collect();
                    list.sort_by_cached_key(|b| (db::url_key(&b.url), b.added_at, b.id));
                    return (list, in_page);
                }
            }
        };
        match self.sort {
            Sort::Newest => list.sort_by(|a, b| b.added_at.cmp(&a.added_at).then(b.id.cmp(&a.id))),
            Sort::Oldest => list.sort_by(|a, b| a.added_at.cmp(&b.added_at).then(a.id.cmp(&b.id))),
            Sort::Title => list.sort_by_cached_key(|b| b.name().to_lowercase()),
            Sort::Custom => {
                // Folder by folder (a folder's own bookmarks before its subfolders'), then as arranged.
                list.sort_by_cached_key(|b| {
                    (b.folder_id.map(|f| self.lib.folder_path(f)).unwrap_or_default(), b.position, b.added_at, b.id)
                })
            }
        }
        // Within each part, the order stays as sorted.
        list.sort_by_key(|b| in_page.contains_key(&b.id));
        (list, in_page)
    }

    fn view_title(&self) -> String {
        if !self.search.trim().is_empty() {
            return self.current_search().map_or("Search results".into(), |s| s.name.clone());
        }
        match self.view {
            View::All => self.inside.as_ref().map_or("All bookmarks".into(), |i| i.name.clone()),
            View::Recent => "Recently added".into(),
            View::LookBack => "Look back".into(),
            View::ReadLater => "Read later".into(),
            View::Unsorted => "Unsorted".into(),
            View::Notes => "Notes".into(),
            View::Collection(id) => self.lib.collection(id).map(|c| c.name.clone()).unwrap_or_default(),
            View::Folder(id) => self.lib.folder(id).map(|f| f.name.clone()).unwrap_or_default(),
            View::Tag(id) => self.lib.tag(id).map(|t| format!("Tagged \u{201C}{}\u{201D}", t.name)).unwrap_or_default(),
            View::Duplicates => "Duplicates".into(),
            View::Trash => "Trash".into(),
            View::Links => match self.problem_filter {
                ProblemFilter::All => "Link problems".into(),
                ProblemFilter::Works => "Working links".into(),
                ProblemFilter::NotChecked => "Links not checked yet".into(),
                f => format!("{} links", f.label()),
            },
        }
    }

    // ---------------------------------------------------------------------
    // Sidebar
    // ---------------------------------------------------------------------

    fn sidebar(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
            if let Some(inside) = &self.inside {
                ui.painter().rect_filled(rect, CornerRadius::same(7), theme::p().accent);
                widgets::paint_icon(ui.painter(), rect.center(), Icon::Unlocked, Color32::WHITE);
                let w = ui.available_width() - 8.0;
                let name = widgets::truncated(ui, &inside.name, theme::semibold(16.0), theme::p().text, w);
                ui.label(name);
                return;
            }
            if let Some(logo) = &self.logo {
                let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                ui.painter().image(logo.id(), rect.expand(2.0), whole, Color32::WHITE);
            }
            ui.label(RichText::new("MoBe Bookmarks").font(theme::semibold(16.0)).color(theme::p().text));
        });
        ui.add_space(14.0);
        if self.inside.is_some() {
            if footer_row(ui, Icon::Back, "Back to all bookmarks", "") {
                actions.push(Action::LeaveProtected);
            }
            ui.add_space(8.0);
        }

        let searching = !self.search.trim().is_empty();
        let unread = self.lib.bookmarks.iter().filter(|b| b.read_state == ReadState::Unread).count();
        let unsorted = self.lib.bookmarks.iter().filter(|b| b.folder_id.is_none()).count();
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        let dragging_bookmarks = matches!(drag.as_deref(), Some(Drag::Bookmarks(_)));

        let mut nav = |ui: &mut Ui, icon: Icon, label: &str, count: usize, view: View, target: Option<DropTarget>| {
            let drop_ok = target.is_some_and(|t| self.accepts(drag.as_deref(), t));
            let r = widgets::nav_item(
                ui,
                NavItem {
                    icon,
                    label,
                    count: Some(count),
                    selected: !searching && self.view == view,
                    indent: 0.0,
                    chevron: None,
                    danger: false,
                    drop_ok,
                },
            );
            if r.row.clicked() {
                actions.push(Action::Show(view));
            }
            if let Some(t) = target {
                self.handle_drop(&r.row, t, actions);
            }
        };
        if self.inside.is_some() {
            nav(ui, Icon::Bookmark, "Everything", self.lib.items().count(), View::All, None);
        } else {
            nav(ui, Icon::Bookmark, "All bookmarks", self.lib.bookmarks.len(), View::All, None);
        }
        let since = self.recent.since();
        let recent = self.lib.bookmarks.iter().filter(|b| b.added_at >= since).count();
        nav(ui, Icon::Calendar, "Recently added", recent, View::Recent, None);
        if self.inside.is_none() {
            nav(ui, Icon::History, "Look back", self.left_to_look_back_on().len(), View::LookBack, None);
        }
        nav(ui, Icon::Clock, "Read later", unread, View::ReadLater, Some(DropTarget::ReadLater));
        nav(ui, Icon::Note, "Notes", self.lib.notes.len(), View::Notes, None);
        if unsorted > 0 || self.view == View::Unsorted || dragging_bookmarks {
            nav(ui, Icon::Inbox, "Unsorted", unsorted, View::Unsorted, Some(DropTarget::Unsorted));
        }
        let extra_copies = self.extra_copies;
        if extra_copies > 0 || self.view == View::Duplicates {
            nav(ui, Icon::Copies, "Duplicates", extra_copies, View::Duplicates, None);
        }
        let problems = self.lib.bookmarks.iter().filter(|b| b.link_status.is_problem()).count();
        let any_checked = self.lib.bookmarks.iter().any(|b| b.link_status != LinkStatus::Unchecked);
        if problems > 0 || any_checked || self.view == View::Links || self.checker.is_some() {
            nav(ui, Icon::Unlink, "Link check", problems, View::Links, None);
        }
        nav(ui, Icon::Trash, "Trash", self.lib.trash_bookmarks.len(), View::Trash, Some(DropTarget::Trash));
        // Above the folders, so it is in reach however many there are.
        if self.inside.is_none() {
            self.protected_row(ui, drag.as_deref(), actions);
        }

        let footer_h = if self.inside.is_some() { 84.0 } else { 184.0 };
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - footer_h).max(60.0))
            .show(ui, |ui| {
                self.search_rows(ui, actions);
                self.collection_rows(ui, drag.as_deref(), actions);
                let top_ok = self.accepts(drag.as_deref(), DropTarget::TopLevel);
                let label = if top_ok { "Folders  \u{2014}  drop here for top level" } else { "Folders" };
                let header = widgets::section_header(ui, label, Some("New folder"), top_ok);
                if header.add.is_some_and(|a| a.clicked()) {
                    actions.push(Action::NewFolder(None));
                }
                self.handle_drop(&header.row, DropTarget::TopLevel, actions);

                let counts = &self.folder_counts;
                if self.lib.folders.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(RichText::new("No folders yet").size(13.0).color(theme::p().text_3));
                    });
                }
                self.folder_rows(ui, None, 0, counts, searching, drag.as_deref(), actions);

                let header = widgets::section_header(ui, "Tags", Some("New tag"), false);
                if header.add.is_some_and(|a| a.clicked()) {
                    actions.push(Action::NewTag);
                }
                Frame::new().inner_margin(Margin { left: 10, right: 4, top: 2, bottom: 0 }).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 6.0);
                        if self.lib.tags.is_empty() {
                            ui.label(RichText::new("No tags yet").size(13.0).color(theme::p().text_3));
                        }
                        for tag in &self.lib.tags {
                            let (bg, fg) = theme::tag_colors(tag.color);
                            let selected = !searching && self.view == View::Tag(tag.id);
                            let drop_ok = self.accepts(drag.as_deref(), DropTarget::Tag(tag.id));
                            let r = widgets::pill_ex(ui, &tag.name, bg, fg, selected, drop_ok);
                            if r.clicked() {
                                actions.push(Action::Show(View::Tag(tag.id)));
                            }
                            self.handle_drop(&r, DropTarget::Tag(tag.id), actions);
                            r.context_menu(|ui| {
                                if ui.button("Edit tag…").clicked() {
                                    actions.push(Action::EditTag(tag.id));
                                }
                                if self.lib.tags.len() > 1 && ui.button("Merge with other tags…").clicked() {
                                    actions.push(Action::AskMergeTags(tag.id));
                                }
                                if ui.button("Delete tag…").clicked() {
                                    actions.push(Action::AskDeleteTag(tag.id));
                                }
                            });
                        }
                    })
                });
                ui.add_space(12.0);
            });

        // Footer
        ui.separator();
        if self.inside.is_some() {
            if footer_row(ui, Icon::Settings, "Protected folder settings…", "") {
                actions.push(Action::ProtectedSettings);
            }
            if footer_row(ui, Icon::Locked, "Lock now", "Ctrl+L") {
                actions.push(Action::LockProtected);
            }
            return;
        }
        let r = widgets::nav_item(
            ui,
            NavItem {
                icon: Icon::Import,
                label: "Import bookmarks…",
                count: None,
                selected: false,
                indent: -18.0,
                chevron: None,
                danger: false,
                drop_ok: false,
            },
        );
        if r.row.on_hover_text("From Opera, Chrome, Edge, Firefox… or an HTML file").clicked() {
            actions.push(Action::OpenImport);
        }
        let r = widgets::nav_item(
            ui,
            NavItem {
                icon: Icon::Export,
                label: "Export & backups…",
                count: None,
                selected: false,
                indent: -18.0,
                chevron: None,
                danger: false,
                drop_ok: false,
            },
        );
        if r.row.on_hover_text("Save your bookmarks to a file, or restore a backup").clicked() {
            actions.push(Action::OpenBackups);
        }
        let r = widgets::nav_item(
            ui,
            NavItem {
                icon: Icon::Browser,
                label: "Browser extension…",
                count: None,
                selected: false,
                indent: -18.0,
                chevron: None,
                danger: false,
                drop_ok: false,
            },
        );
        if r.row.on_hover_text("Save pages straight from Opera, Chrome or Edge").clicked() {
            actions.push(Action::OpenBrowser);
        }
        let r = widgets::nav_item(
            ui,
            NavItem {
                icon: Icon::Settings,
                label: "Settings…",
                count: None,
                selected: false,
                indent: -18.0,
                chevron: None,
                danger: false,
                drop_ok: false,
            },
        );
        if r.row.on_hover_text("Theme, weekly link check, offline copies…").clicked() {
            actions.push(Action::OpenSettings);
        }
        if self.version_line(ui) {
            actions.push(Action::OpenUpdates);
        }
    }

    /// Whether `target` would accept what is being dragged.
    fn accepts(&self, drag: Option<&Drag>, target: DropTarget) -> bool {
        match (drag, target) {
            (Some(Drag::Bookmarks(ids)), DropTarget::Folder(f)) => {
                ids.iter().any(|id| self.lib.bookmark(*id).is_some_and(|b| b.folder_id != Some(f)))
            }
            (Some(Drag::Bookmarks(ids)), DropTarget::Unsorted) => {
                ids.iter().any(|id| self.lib.bookmark(*id).is_some_and(|b| b.folder_id.is_some()))
            }
            (Some(Drag::Bookmarks(ids)), DropTarget::ReadLater) => !self.links_in(ids).is_empty(),
            (Some(Drag::Bookmarks(ids)), DropTarget::Collection(c)) => {
                self.lib.collection(c).is_some_and(|c| ids.iter().any(|id| !c.contains(*id)))
            }
            (Some(Drag::Bookmarks(_)), DropTarget::Trash | DropTarget::Tag(_) | DropTarget::Protected) => true,
            (Some(Drag::Folder(src)), DropTarget::Folder(dst)) => {
                *src != dst
                    && !self.lib.descendants(*src).contains(&dst)
                    && self.lib.folder(*src).is_some_and(|f| f.parent_id != Some(dst))
            }
            (Some(Drag::Folder(src)), DropTarget::TopLevel) => {
                self.lib.folder(*src).is_some_and(|f| f.parent_id.is_some())
            }
            (Some(Drag::Folder(_)), DropTarget::Trash | DropTarget::Protected) => true,
            _ => false,
        }
    }

    /// Turns a drop on `resp` into the matching action.
    fn handle_drop(&self, resp: &egui::Response, target: DropTarget, actions: &mut Vec<Action>) {
        let Some(payload) = resp.dnd_hover_payload::<Drag>() else { return };
        if !self.accepts(Some(&payload), target) {
            return;
        }
        let Some(payload) = resp.dnd_release_payload::<Drag>() else { return };
        let action = match (payload.as_ref().clone(), target) {
            (Drag::Bookmarks(ids), DropTarget::Folder(f)) => Action::Move(ids, Some(f)),
            (Drag::Bookmarks(ids), DropTarget::Unsorted) => Action::Move(ids, None),
            (Drag::Bookmarks(ids), DropTarget::ReadLater) => Action::SetReadState(ids, ReadState::Unread),
            (Drag::Bookmarks(ids), DropTarget::Trash) => Action::TrashMany(ids),
            (Drag::Bookmarks(ids), DropTarget::Tag(t)) => Action::TagMany(ids, t),
            (Drag::Bookmarks(ids), DropTarget::Collection(c)) => Action::Collection(CollectionAction::Add(c, ids)),
            (Drag::Folder(src), DropTarget::Folder(dst)) => Action::MoveFolder(src, Some(dst)),
            (Drag::Folder(src), DropTarget::TopLevel) => Action::MoveFolder(src, None),
            (Drag::Folder(src), DropTarget::Trash) => Action::AskDeleteFolder(src),
            (Drag::Bookmarks(ids), DropTarget::Protected) => Action::Protect(What::Items(ids)),
            (Drag::Folder(src), DropTarget::Protected) => Action::Protect(What::Folder(src)),
            _ => return,
        };
        actions.push(action);
    }

    #[allow(clippy::too_many_arguments)]
    fn folder_rows(
        &self,
        ui: &mut Ui,
        parent: Option<Id>,
        depth: usize,
        counts: &HashMap<Id, usize>,
        searching: bool,
        drag: Option<&Drag>,
        actions: &mut Vec<Action>,
    ) {
        for folder in self.lib.children(parent) {
            let has_children = self.lib.folders.iter().any(|f| f.parent_id == Some(folder.id));
            let expanded = self.expanded.contains(&folder.id);
            let target = DropTarget::Folder(folder.id);
            let r = widgets::nav_item(
                ui,
                NavItem {
                    icon: if expanded && has_children { Icon::FolderOpen } else { Icon::Folder },
                    label: &folder.name,
                    count: counts.get(&folder.id).copied(),
                    selected: !searching && self.view == View::Folder(folder.id),
                    indent: depth as f32 * 14.0,
                    chevron: has_children.then_some(expanded),
                    danger: false,
                    drop_ok: self.accepts(drag, target),
                },
            );
            if r.row.drag_started() {
                r.row.dnd_set_drag_payload(Drag::Folder(folder.id));
            }
            self.handle_drop(&r.row, target, actions);
            if r.chevron_clicked || (r.row.double_clicked() && has_children) {
                actions.push(Action::ToggleExpanded(folder.id));
            } else if r.row.clicked() {
                actions.push(Action::Show(View::Folder(folder.id)));
            }
            r.row.context_menu(|ui| {
                if ui.button("New note here…").clicked() {
                    actions.push(Action::AddNote(Some(folder.id)));
                }
                if ui.button("New subfolder…").clicked() {
                    actions.push(Action::NewFolder(Some(folder.id)));
                }
                if ui.button("Rename…").clicked() {
                    actions.push(Action::RenameFolder(folder.id));
                }
                if folder.parent_id.is_some() && ui.button("Move to top level").clicked() {
                    actions.push(Action::MoveFolder(folder.id, None));
                }
                ui.menu_button("Move to", |ui| self.protect_menu(ui, What::Folder(folder.id), actions));
                ui.separator();
                if ui.button("Delete folder…").clicked() {
                    actions.push(Action::AskDeleteFolder(folder.id));
                }
            });
            if has_children && expanded {
                self.folder_rows(ui, Some(folder.id), depth + 1, counts, searching, drag, actions);
            }
        }
    }

    // ---------------------------------------------------------------------
    // Main area
    // ---------------------------------------------------------------------

    fn main_area(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        // Search bar + add button
        ui.horizontal(|ui| {
            let button_w = 150.0;
            let w = (ui.available_width() - button_w - 12.0).max(200.0);
            let hint = if self.inside.is_some() {
                "🔍  Search in this folder   (Ctrl+F)"
            } else {
                "🔍  Search bookmarks, notes, tags and offline copies   (Ctrl+F)"
            };
            let search = widgets::text_field(ui, &mut self.search, hint, w);
            if self.focus_search {
                search.request_focus();
                self.focus_search = false;
            }
            if search.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.search.clear();
            }
            if search.changed() {
                self.scroll_top = true;
            }
            // Down goes from the search box to the results.
            if search.has_focus() && ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                self.leave_search = true;
                actions.push(Action::Step(Step::First, false));
            }
            if self.search.is_empty() {
                search.on_hover_text_at_pointer(crate::search::HELP);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.view == View::Notes && self.search.trim().is_empty() {
                    if widgets::primary_button(ui, "+  Write a note").on_hover_text("Ctrl+Shift+N").clicked() {
                        actions.push(Action::AddNote(None));
                    }
                } else if widgets::primary_button(ui, "+  Add bookmark").on_hover_text("Ctrl+N").clicked() {
                    actions.push(Action::AddBookmark);
                }
            });
        });
        ui.add_space(14.0);
        if self.checker.is_some() && (!self.checking_weekly || self.view == View::Links) {
            self.check_progress(ui, actions);
            ui.add_space(10.0);
        } else if self.newly_broken_banner(ui, actions) {
            ui.add_space(10.0);
        } else {
            ui.add_space(6.0);
        }

        let data = self.list();
        let count = data.ids.len();
        let collection = match self.view {
            View::Collection(id) if self.search.trim().is_empty() => Some(id),
            _ => None,
        };

        // Title row
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(self.view_title()).font(theme::semibold(22.0)).color(theme::p().text));
                let mut sub = match self.view {
                    View::Notes if self.search.trim().is_empty() => count_items(0, count),
                    _ => self.label_of(&data.ids),
                };
                if let (View::Folder(id), true) = (self.view, self.search.trim().is_empty())
                    && self.lib.folder(id).is_some_and(|f| f.parent_id.is_some())
                {
                    sub = format!("{}  ·  {sub}", self.lib.folder_path(id));
                }
                if self.view == View::Recent && self.search.trim().is_empty() {
                    sub = match self.recent {
                        RecentPeriod::Today => format!("{sub} added today"),
                        p => format!("{sub} added in the {}", p.label().to_lowercase()),
                    };
                }
                if self.view == View::LookBack && self.search.trim().is_empty() && count > 0 {
                    sub = format!("{sub} from a while ago  ·  keep, put in a collection, or delete");
                }
                if self.view == View::Duplicates && self.search.trim().is_empty() && count > 0 {
                    sub = format!("{sub} saved more than once");
                }
                if self.view == View::Trash && self.search.trim().is_empty() {
                    sub = self.trash_summary();
                }
                if self.sort == Sort::Custom
                    && self.search.trim().is_empty()
                    && matches!(self.view, View::Folder(_) | View::Unsorted)
                    && count > 1
                {
                    sub = format!("{sub}  ·  drag bookmarks up or down to arrange them");
                }
                if self.view == View::ReadLater && self.search.trim().is_empty() && count > 0 {
                    let copies =
                        data.ids.iter().filter(|id| self.lib.bookmark(**id).is_some_and(|b| self.copy_of(b).is_some()));
                    let saving = self.saver.as_ref().map_or(0, |s| s.waiting);
                    match (copies.count(), saving) {
                        (0, 0) => {}
                        (n, 0) => sub = format!("{sub}  ·  {n} available offline"),
                        (n, _) => sub = format!("{sub}  ·  {n} available offline, saving {saving} more…"),
                    }
                }
                if self.selected.len() > 1 && self.view != View::Trash {
                    sub = format!(
                        "{} selected  ·  drag them to a folder, or right-click for options  ·  Esc to clear",
                        self.selected.len()
                    );
                }
                ui.label(RichText::new(sub).size(13.0).color(theme::p().text_2));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !matches!(self.view, View::Trash | View::LookBack) || !self.search.trim().is_empty() {
                    self.layout_switch(ui);
                    ui.add_space(4.0);
                }
                if !self.search.trim().is_empty() && self.current_search().is_none() {
                    if widgets::ghost_button(ui, "Save search…")
                        .on_hover_text("Keep it in the sidebar, to run it again with a click")
                        .clicked()
                    {
                        actions.push(Action::SaveSearch);
                    }
                    ui.add_space(4.0);
                }
                let in_trash = self.view == View::Trash && self.search.trim().is_empty();
                let trash_has_items = !self.trash_contents().is_empty();
                if in_trash && trash_has_items && widgets::ghost_button(ui, "Empty Trash…").clicked() {
                    actions.push(Action::AskDeleteForever(DeleteTarget::EmptyTrash));
                }
                if self.view == View::Unsorted && self.search.trim().is_empty() && count > 0 {
                    if widgets::ghost_button(ui, "Move all to Trash…")
                        .on_hover_text("Move every bookmark that isn\u{2019}t in a folder to the Trash")
                        .clicked()
                    {
                        actions.push(Action::AskDeleteUnsorted);
                    }
                    ui.add_space(4.0);
                }
                if self.view == View::Duplicates && self.search.trim().is_empty() && count > 0 {
                    if widgets::ghost_button(ui, "Clean up…")
                        .on_hover_text("Keep one copy of each page, with the tags and notes of all its copies")
                        .clicked()
                    {
                        actions.push(Action::AskCleanDuplicates);
                    }
                    ui.add_space(4.0);
                }
                if matches!(self.view, View::All | View::Links) && self.search.trim().is_empty() && self.tracked > 0 {
                    if widgets::ghost_button(ui, &format!("Clean up {}…", links_label(self.tracked)))
                        .on_hover_text("Take tracking codes, such as ?utm_source=…, off saved links")
                        .clicked()
                    {
                        actions.push(Action::OpenCleanUp);
                    }
                    ui.add_space(4.0);
                }
                if self.view == View::Links && self.search.trim().is_empty() {
                    egui::ComboBox::from_id_salt("problem_filter")
                        .selected_text(self.problem_filter.label())
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            for f in [
                                ProblemFilter::All,
                                ProblemFilter::New,
                                ProblemFilter::Broken,
                                ProblemFilter::Moved,
                                ProblemFilter::Uncertain,
                                ProblemFilter::Works,
                                ProblemFilter::NotChecked,
                            ] {
                                ui.selectable_value(&mut self.problem_filter, f, f.label());
                            }
                        });
                    let moved: Vec<Id> = self
                        .lib
                        .bookmarks
                        .iter()
                        .filter(|b| b.link_status == LinkStatus::Moved && b.final_url.is_some())
                        .map(|b| b.id)
                        .collect();
                    let broken: Vec<Id> = match self.problem_filter {
                        ProblemFilter::All | ProblemFilter::Broken | ProblemFilter::New => data
                            .ids
                            .iter()
                            .copied()
                            .filter(|id| self.lib.bookmark(*id).is_some_and(|b| b.link_status == LinkStatus::Broken))
                            .collect(),
                        _ => Vec::new(),
                    };
                    if !broken.is_empty() {
                        ui.add_space(4.0);
                        if widgets::ghost_button(ui, &format!("Rescue broken ({})", broken.len()))
                            .on_hover_text("Look for copies of these pages in the Wayback Machine")
                            .clicked()
                        {
                            actions.push(Action::FindCopies(broken));
                        }
                    }
                    if !moved.is_empty() && matches!(self.problem_filter, ProblemFilter::All | ProblemFilter::Moved) {
                        ui.add_space(4.0);
                        if widgets::ghost_button(ui, &format!("Use new addresses ({})", moved.len()))
                            .on_hover_text("Replace each moved link with the address it now leads to")
                            .clicked()
                        {
                            actions.push(Action::UseNewAddress(moved));
                        }
                    }
                }
                if let Some(id) = collection {
                    self.collection_buttons(ui, id, actions);
                }
                let targets = if self.selected.len() > 1 { self.selected_in_order() } else { data.ids.clone() };
                let targets = self.links_in(&targets);
                let own_buttons = matches!(self.view, View::Trash | View::LookBack);
                if !own_buttons && collection.is_none() && self.can_check() && !targets.is_empty() {
                    ui.add_space(4.0);
                    let label = if targets.len() == 1 {
                        "Check link".to_string()
                    } else {
                        format!("Check {} links", targets.len())
                    };
                    if widgets::ghost_button(ui, &label)
                        .on_hover_text("Find links that are broken or have moved")
                        .clicked()
                    {
                        actions.push(Action::CheckLinks(targets));
                    }
                }
                // Duplicates are always grouped, so sorting doesn't apply there.
                if self.view == View::Recent && self.search.trim().is_empty() {
                    egui::ComboBox::from_id_salt("recent_period")
                        .selected_text(self.recent.label())
                        .width(130.0)
                        .show_ui(ui, |ui| {
                            for p in RecentPeriod::ALL {
                                if ui.selectable_value(&mut self.recent, p, p.label()).changed() {
                                    let _ = self.db.set_setting("recent", p.key());
                                }
                            }
                        });
                }
                if !matches!(
                    self.view,
                    View::Duplicates | View::Trash | View::Links | View::Recent | View::LookBack | View::Collection(_)
                ) || !self.search.trim().is_empty()
                {
                    egui::ComboBox::from_id_salt("sort").selected_text(self.sort.label()).width(130.0).show_ui(
                        ui,
                        |ui| {
                            for s in [Sort::Newest, Sort::Oldest, Sort::Title, Sort::Custom] {
                                if ui.selectable_value(&mut self.sort, s, s.label()).changed() {
                                    let _ = self.db.set_setting("sort", s.key());
                                }
                            }
                        },
                    );
                }
                if self.view == View::ReadLater && self.search.trim().is_empty() {
                    ui.add_space(8.0);
                    egui::ComboBox::from_id_salt("age").selected_text(self.age.label()).width(150.0).show_ui(
                        ui,
                        |ui| {
                            for a in Age::ALL {
                                if ui.selectable_value(&mut self.age, a, a.label()).changed() {
                                    self.scroll_top = true;
                                }
                            }
                        },
                    );
                    ui.add_space(8.0);
                    widgets::checkbox(ui, &mut self.show_read, "Show read");
                }
            });
        });
        if let Some(about) = collection.and_then(|id| self.lib.collection(id)).map(|c| &c.about)
            && !about.is_empty()
        {
            ui.add_space(4.0);
            ui.label(RichText::new(about).size(14.0).color(theme::p().text_2));
        }
        ui.add_space(12.0);
        if let Some(id) = collection {
            self.suggestions_panel(ui, id, actions);
        }

        if self.view == View::Trash && self.search.trim().is_empty() {
            self.trash_list(ui, actions);
            return;
        }
        self.page_rows = ((ui.available_height() / (ROW_HEIGHT + ROW_GAP)) as usize).max(2) - 1;
        self.card_places.clear();
        if let Some(id) = collection {
            let shown = if self.shows_board() {
                self.collection_board(ui, id, actions)
            } else if self.cards {
                self.collection_cards(ui, id, actions)
            } else {
                self.collection_list(ui, id, actions)
            };
            if shown {
                return;
            }
        }
        if self.view == View::LookBack && self.search.trim().is_empty() {
            self.look_back_list(ui, &data, actions);
            return;
        }
        if data.ids.is_empty() {
            self.empty_state(ui, actions);
            return;
        }
        if self.cards {
            self.card_list(ui, &data, actions);
            return;
        }

        let scroll_to = self.scroll_to.take().and_then(|id| data.ids.iter().position(|x| *x == id));
        let mut area = ScrollArea::vertical().auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_viewport(ui, |ui, viewport| {
            // Room at the end, so the selection bar doesn't cover the last rows.
            ui.set_height(data.height + if self.shows_selection_bar() { 76.0 } else { 16.0 });
            let origin = ui.max_rect().min;
            let width = ui.available_width();
            let row =
                |i: usize| Rect::from_min_size(origin + Vec2::new(0.0, data.tops[i]), Vec2::new(width, ROW_HEIGHT));
            if let Some(i) = scroll_to {
                // The first row brings its heading along.
                let r = if i == 0 { row(i).with_min_y(origin.y) } else { row(i) };
                ui.scroll_to_rect(r.expand2(Vec2::new(0.0, 4.0)), None);
            }
            for (top, text, n) in &data.headings {
                if top + HEADING_HEIGHT >= viewport.min.y && *top <= viewport.max.y {
                    paint_heading(ui, origin + Vec2::new(12.0, top + 2.0), text, *n);
                }
            }
            // Only the rows in view are drawn, however long the list is.
            let first = data.tops.partition_point(|t| t + ROW_HEIGHT < viewport.min.y);
            for i in first..data.ids.len() {
                if data.tops[i] > viewport.max.y {
                    break;
                }
                if let Some(b) = self.lib.bookmark(data.ids[i]) {
                    self.bookmark_row(ui, row(i), b, data.snippets.get(&b.id), None, actions);
                }
            }
        });
    }

    fn empty_state(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            let (title, hint) = if !self.search.trim().is_empty() {
                (
                    "No matches",
                    "Try other words, or clear the search with Esc. Filters: tag:  folder:  site:  is:unread  is:broken",
                )
            } else {
                match self.view {
                    View::ReadLater if self.age != Age::Any => {
                        ("Nothing from that time", "Choose \u{201C}Added any time\u{201D} above to see the whole list.")
                    }
                    View::ReadLater => (
                        "Your reading list is empty",
                        "Right-click a bookmark and choose \u{201C}Add to reading list\u{201D}.",
                    ),
                    View::Notes => (
                        "No notes yet",
                        "Write down a thought that has no web address. Press Ctrl+Shift+N at any time.",
                    ),
                    View::Collection(_) => (
                        "Nothing in this collection yet",
                        "Drag bookmarks onto it in the sidebar, or right-click one and choose \u{201C}Collections\u{201D}. \
                         They stay in their folders too.",
                    ),
                    View::Tag(_) => ("Nothing has this tag yet", "Edit a bookmark to add tags to it."),
                    View::Recent if self.recent == RecentPeriod::Today => {
                        ("Nothing added today", "Choose a longer period above, or add a bookmark.")
                    }
                    View::Recent => ("Nothing added lately", "Choose a longer period above, or add a bookmark."),
                    View::Duplicates => ("No duplicates", "Every link is saved only once."),
                    View::Links if self.problem_filter == ProblemFilter::Works => {
                        ("No working links yet", "Links that answer normally will show up here after a check.")
                    }
                    View::Links if self.problem_filter == ProblemFilter::NotChecked => {
                        ("Every link has been checked", "New bookmarks will show up here until their next check.")
                    }
                    View::Links if self.problem_filter == ProblemFilter::New => {
                        ("Nothing newly broken", "Links the weekly check finds broken for the first time show up here.")
                    }
                    View::Links if self.checker.is_some() => {
                        ("No problems found so far", "The check is still running.")
                    }
                    View::Links => (
                        "No link problems",
                        "Use \u{201C}Check links\u{201D} in any folder or list to look for broken or moved links.",
                    ),
                    View::All if self.inside.is_some() => (
                        "Nothing in here yet",
                        "Add something here, or go back, right-click a bookmark, note or folder and use \u{201C}Move to\u{201D}.",
                    ),
                    _ => ("No bookmarks here yet", "Add one with the button above, or press Ctrl+N."),
                }
            };
            ui.label(RichText::new(title).font(theme::semibold(16.0)).color(theme::p().text));
            ui.add_space(4.0);
            ui.label(RichText::new(hint).size(13.0).color(theme::p().text_2));
            if self.view == View::Links && self.can_check() && !self.lib.bookmarks.is_empty() {
                ui.add_space(14.0);
                if widgets::ghost_button(ui, &format!("Check all {} links", self.lib.bookmarks.len())).clicked() {
                    actions.push(Action::CheckLinks(self.lib.bookmarks.iter().map(|b| b.id).collect()));
                }
            }
            if self.view == View::Notes && self.search.trim().is_empty() {
                ui.add_space(14.0);
                if widgets::ghost_button(ui, "+  Write a note").clicked() {
                    actions.push(Action::AddNote(None));
                }
            }
            if self.search.trim().is_empty()
                && !matches!(self.view, View::Notes | View::ReadLater | View::Tag(_) | View::Duplicates | View::Links)
            {
                ui.add_space(14.0);
                if widgets::ghost_button(ui, "+  Add bookmark").clicked() {
                    actions.push(Action::AddBookmark);
                }
                if self.lib.bookmarks.is_empty() && self.inside.is_none() {
                    ui.add_space(6.0);
                    if widgets::ghost_button(ui, "Import from a browser…").clicked() {
                        actions.push(Action::OpenImport);
                    }
                }
            }
        });
    }

    /// `snippet`: what the offline copy says, for a bookmark found by that. `place`: where it is in
    /// the collection that is showing.
    fn bookmark_row(
        &self,
        ui: &mut Ui,
        rect: Rect,
        b: &Bookmark,
        snippet: Option<&String>,
        place: Option<&InCollection>,
        actions: &mut Vec<Action>,
    ) {
        let state = self.row_state(ui, rect, b, place, false);
        let RowState { selected, hovered, merge_hover, zone, .. } = state;
        let resp = &state.resp;

        let card = place.and_then(|p| p.card.as_ref());
        // Where the first lines and the buttons go: a comment comes below them.
        let mid = if card.is_some() { rect.top() + 24.0 } else { rect.top() + ROW_HEIGHT / 2.0 };

        let bg = if card.is_some() {
            let paper = theme::p().warning_bg;
            if hovered { widgets::blend(paper, theme::p().warning, 0.07) } else { paper }
        } else if merge_hover {
            theme::p().accent_bg
        } else if selected {
            widgets::blend(theme::p().accent_bg, theme::p().app_bg, 0.35)
        } else if hovered {
            theme::p().row_hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
        if let Some(after) = zone {
            // Insertion line between rows.
            let y = if after { rect.bottom() + 1.0 } else { rect.top() - 1.0 };
            let x0 = rect.left() + 6.0;
            ui.painter().line_segment(
                [Pos2::new(x0, y), Pos2::new(rect.right() - 6.0, y)],
                Stroke::new(2.5, theme::p().accent),
            );
            ui.painter().circle_filled(Pos2::new(x0, y), 4.0, theme::p().accent);
        } else if merge_hover {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(10),
                Stroke::new(1.5, theme::p().accent),
                StrokeKind::Inside,
            );
        } else if selected {
            let line = if card.is_some() {
                Stroke::new(1.5, theme::p().accent)
            } else {
                Stroke::new(1.0, theme::p().accent_bg)
            };
            ui.painter().rect_stroke(rect, CornerRadius::same(10), line, StrokeKind::Inside);
        }

        // Its icon
        let tile = Rect::from_min_size(Pos2::new(rect.left() + 12.0, mid - 17.0), Vec2::splat(34.0));
        // With a card, the whole row is the note.
        if card.is_none() {
            self.paint_tile(ui, tile, b);
        }

        // Right side: hover actions, then badges and tags (right to left)
        let mut right = rect.right() - 10.0;
        let mut clicked = None;
        let buttons = row_buttons(b, place.is_some());
        let active = hovered || (selected && self.selected.len() == 1);
        for (icon, tip) in buttons {
            // On a note's card, the ways to remove it are always in sight.
            let always = card.is_some() && matches!(icon, Icon::Cross | Icon::Trash);
            let center = Pos2::new(right - 14.0, mid);
            right -= 32.0;
            if (active || always)
                && !egui::DragAndDrop::has_any_payload(ui.ctx())
                && widgets::row_button(ui, center, resp.id.with(tip), icon, tip, !active)
            {
                clicked = Some(icon);
            }
        }
        right -= 6.0;

        let text_left = tile.right() + 14.0;
        let min_text = 180.0;
        let pill_h = 22.0;
        let mut pills: Vec<(String, Color32, Color32)> = Vec::new();
        if merge_hover {
            pills.push(("Drop to make a folder with this".into(), theme::p().accent, Color32::WHITE));
        }
        if card.is_none() {
            pills.extend(status_pills(b));
        }
        // On a note's card, the tags are written below the text.
        if card.is_none() {
            pills.extend(self.tag_pills(b).into_iter().rev());
        }
        let mut hidden = 0;
        for (text, bg, fg) in &pills {
            let w = widgets::pill_width(ui, text);
            if right - w < text_left + min_text {
                hidden += 1;
                continue;
            }
            let r = Rect::from_min_size(Pos2::new(right - w, mid - pill_h / 2.0), Vec2::new(w, pill_h));
            widgets::paint_pill(ui, r, text, *bg, *fg, false);
            right -= w + 6.0;
        }
        if hidden > 0 {
            let t = format!("+{hidden}");
            let w = widgets::pill_width(ui, &t);
            let r = Rect::from_min_size(Pos2::new(right - w, mid - pill_h / 2.0), Vec2::new(w, pill_h));
            widgets::paint_pill(ui, r, &t, theme::p().field_bg, theme::p().text_2, false);
            right -= w + 6.0;
        }

        // Title and second line
        let text_w = right - text_left - 8.0;
        let title_color = if state.being_dragged { theme::p().text_3 } else { theme::p().text };
        let title = widgets::truncated(ui, b.name(), FontId::proportional(14.5), title_color, text_w);
        let second = self.second_line(b, snippet);
        let sub = widgets::truncated(ui, &second, FontId::proportional(12.5), theme::p().text_3, text_w);
        let total_h = title.size().y + 2.0 + sub.size().y;
        let top = mid - total_h / 2.0;
        let title_h = title.size().y;
        if let Some(text) = card {
            ui.painter().galley(rect.min + collections_ui::CARD_MARGIN, text.clone(), theme::p().text);
        } else {
            ui.painter().galley(Pos2::new(text_left, top), title, title_color);
            ui.painter().galley(Pos2::new(text_left, top + title_h + 2.0), sub, theme::p().text_3);
        }
        if let Some(comment) = place.and_then(|p| p.comment.as_ref()) {
            let pos = rect.min + Vec2::new(collections_ui::COMMENT_LEFT, ROW_HEIGHT - 5.0);
            ui.painter().galley(pos, comment.clone(), theme::p().text_2);
        }

        self.row_actions(ui, state, b, place, clicked, card.is_none(), actions);
    }

    /// The website's icon, or its first letter.
    fn paint_tile(&self, ui: &Ui, tile: Rect, b: &Bookmark) {
        if b.is_note() {
            widgets::paint_note_tile(ui, tile);
            return;
        }
        let domain = b.domain();
        let (bg, fg) = theme::domain_colors(&domain);
        let icon = if self.show_icons { self.icons.borrow_mut().texture(ui.ctx(), &domain) } else { None };
        match icon {
            Some(tex) => icons::paint_icon_tile(ui.painter(), tile, &tex),
            None => widgets::paint_letter_tile(ui, tile, domain.chars().next().unwrap_or('?'), bg, fg),
        }
    }

    /// What the mouse is doing with a bookmark's row or card. Cards are side by side: there, what is
    /// dropped goes before or after them `sideways`.
    fn row_state(&self, ui: &Ui, rect: Rect, b: &Bookmark, place: Option<&InCollection>, sideways: bool) -> RowState {
        // The id follows the bookmark, not its place in the list, so scrolling doesn't mix them up.
        let resp = ui.interact(rect, egui::Id::unique(("bookmark", b.id)), Sense::click_and_drag());
        let selected = self.selected.contains(&b.id);
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        // Dropping other bookmarks onto this one puts them all in a new folder. In custom order,
        // dropping on the top or bottom edge places them before or after it instead.
        let over = resp.contains_pointer()
            && match drag.as_deref() {
                Some(Drag::Bookmarks(ids)) => !ids.contains(&b.id),
                Some(Drag::Heading(_)) => place.is_some(),
                _ => false,
            };
        let reorder = self.sort == Sort::Custom
            && self.search.trim().is_empty()
            && !matches!(self.view, View::Links | View::Duplicates | View::Trash | View::LookBack);
        let zone = if over && place.is_some() {
            // A collection only has places between its rows.
            Some(
                ui.ctx()
                    .pointer_latest_pos()
                    .is_some_and(|p| if sideways { p.x > rect.center().x } else { p.y > rect.center().y }),
            )
        } else if over && reorder {
            let along = |p: Pos2| {
                if sideways { (p.x - rect.left()) / rect.width() } else { (p.y - rect.top()) / rect.height() }
            };
            let at = ui.ctx().pointer_latest_pos().map(along).unwrap_or(0.5);
            if at < 0.3 {
                Some(false)
            } else if at > 0.7 {
                Some(true)
            } else {
                None
            }
        } else {
            None
        };
        let merge_hover = over && zone.is_none();
        // contains_pointer, not hovered: the row stops counting as "hovered" while a button
        // inside it has the mouse, which would make the buttons disappear under the pointer.
        let hovered = (resp.contains_pointer() && drag.is_none()) || resp.context_menu_opened();
        let being_dragged = matches!(drag.as_deref(), Some(Drag::Bookmarks(ids)) if ids.contains(&b.id));
        RowState { resp, selected, hovered, being_dragged, over, zone, merge_hover }
    }

    /// Tags as (text, background, text colour), by name.
    fn tag_pills(&self, b: &Bookmark) -> Vec<(String, Color32, Color32)> {
        let mut tags: Vec<_> = b.tag_ids.iter().filter_map(|t| self.lib.tag(*t)).collect();
        tags.sort_by_key(|t| t.name.to_lowercase());
        tags.iter()
            .map(|t| {
                let (bg, fg) = theme::tag_colors(t.color);
                (t.name.clone(), bg, fg)
            })
            .collect()
    }

    /// Below the title: the website, the folder, and more about it.
    fn second_line(&self, b: &Bookmark, snippet: Option<&String>) -> String {
        let mut second = match self.view {
            _ if !b.is_note() => b.domain(),
            View::Notes if self.search.trim().is_empty() => day_label(b.added_at),
            _ => "Note".into(),
        };
        if let Some(snippet) = snippet {
            second = format!("{second}   ·   {snippet}");
        }
        let show_folder =
            !matches!(self.view, View::Folder(id) if b.folder_id == Some(id)) || !self.search.trim().is_empty();
        if show_folder && let Some(f) = b.folder_id {
            second = format!("{second}   ·   {}", self.lib.folder_path(f));
        }
        if self.copy_of(b).is_some() {
            second = format!("{second}   ·   available offline");
        }
        if let Some(connected) = self.connections_label(b) {
            second = format!("{second}   ·   {connected}");
        }
        // A note without a title is called by its first line, so the text goes on from there.
        let mut lines = b.notes.lines().map(str::trim).filter(|l| !l.is_empty());
        if let Some(line) = lines.nth(usize::from(b.is_note() && b.title.is_empty())) {
            second = format!("{second}   ·   {line}");
        }
        second
    }

    /// Tooltip, clicks, dragging and the menu of a row or card. `clicked`: one of its buttons.
    #[allow(clippy::too_many_arguments)]
    fn row_actions(
        &self,
        ui: &Ui,
        state: RowState,
        b: &Bookmark,
        place: Option<&InCollection>,
        clicked: Option<Icon>,
        with_tip: bool,
        actions: &mut Vec<Action>,
    ) {
        let RowState { resp, selected, over, zone, .. } = state;
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        let resp = if drag.is_none() && self.dialog.is_none() {
            let mut tip = if b.is_note() { collections_ui::beginning(&b.notes, 700) } else { b.url.clone() };
            if let (Some(detail), true) = (&b.check_detail, b.link_status != LinkStatus::Unchecked) {
                tip += &format!("\n{detail}");
                if let Some(t) = b.last_checked.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
                    tip += &format!("  \u{00B7}  checked {}", t.with_timezone(&chrono::Local).format("%b %-d, %H:%M"));
                }
            }
            if let Some(original) = &b.original_url {
                tip += &format!("\nOriginal address: {original}");
            }
            if let Some(c) = self.offline.get(&b.id).filter(|_| b.read_state != ReadState::None) {
                match &c.error {
                    Some(e) => tip += &format!("\nNo offline copy: {e}"),
                    None if self.copy_of(b).is_some() => {
                        if let Some(t) = chrono::DateTime::from_timestamp(c.saved_at, 0) {
                            let day = t.with_timezone(&chrono::Local).format("%b %-d, %Y");
                            tip += &format!("\nOffline copy from {day}");
                        }
                    }
                    None => {}
                }
            }
            if with_tip { resp.on_hover_text_at_pointer(tip) } else { resp }
        } else {
            resp
        };
        if resp.drag_started() {
            // Dragging a selected row takes the whole selection along.
            let ids = if selected { self.selected_in_order() } else { vec![b.id] };
            if !selected {
                actions.push(Action::Select { id: b.id, ctrl: false, shift: false });
            }
            resp.dnd_set_drag_payload(Drag::Bookmarks(ids));
        }
        if let Some(place) = place {
            if over && let Some(payload) = resp.dnd_release_payload::<Drag>() {
                let at = place.index + usize::from(zone == Some(true));
                let drag = payload.as_ref().clone();
                actions.push(Action::Collection(CollectionAction::Arrange { collection: place.id, drag, at }));
            }
        } else if let Some(payload) = resp.dnd_release_payload::<Drag>()
            && let Drag::Bookmarks(ids) = payload.as_ref()
            && !ids.contains(&b.id)
        {
            match zone {
                Some(after) => actions.push(Action::Reorder { target: b.id, after, ids: ids.clone() }),
                None => actions.push(Action::AskMerge { target: b.id, dragged: ids.clone() }),
            }
        }
        match (clicked, place) {
            (Some(Icon::Pencil), _) => actions.push(Action::EditBookmark(b.id)),
            (Some(Icon::External), _) if b.is_note() => actions.push(Action::OpenSource(b.id)),
            (Some(Icon::External), _) => actions.push(Action::Open(b.id)),
            (Some(Icon::Trash), _) => actions.push(Action::TrashMany(vec![b.id])),
            (Some(Icon::Cross), Some(place)) => {
                actions.push(Action::Collection(CollectionAction::Remove(place.id, vec![b.id])))
            }
            _ if resp.double_clicked() => actions.push(Action::Open(b.id)),
            _ if resp.clicked() => {
                let m = ui.input(|i| i.modifiers);
                actions.push(Action::Select { id: b.id, ctrl: m.command, shift: m.shift });
            }
            _ => {}
        }
        if resp.secondary_clicked() && !selected {
            actions.push(Action::Select { id: b.id, ctrl: false, shift: false });
        }
        // With several selected, the menu acts on all of them.
        resp.context_menu(|ui| {
            let targets = if selected && self.selected.len() > 1 { self.selected_in_order() } else { vec![b.id] };
            if targets.len() > 1 {
                self.multi_menu(ui, &targets, actions);
            } else {
                self.bookmark_menu(ui, b, actions);
            }
        });
    }

    fn visible_ids(&self) -> Vec<Id> {
        self.list().ids.clone()
    }

    /// The selected bookmarks, in the order they appear in the list.
    fn selected_in_order(&self) -> Vec<Id> {
        let selected: HashSet<Id> = self.selected.iter().copied().collect();
        let mut ids: Vec<Id> = self.list().ids.iter().copied().filter(|id| selected.contains(id)).collect();
        // Selected rows that are no longer visible (e.g. after a search) still come along.
        let listed: HashSet<Id> = ids.iter().copied().collect();
        ids.extend(self.selected.iter().copied().filter(|id| !listed.contains(id) && self.lib.bookmark(*id).is_some()));
        ids
    }

    /// Moves the selection with the keyboard; `extend` (Shift) selects everything on the way.
    fn step(&mut self, step: Step, extend: bool) {
        let data = self.list();
        let Some(last) = data.ids.len().checked_sub(1) else { return };
        let find = |id: Option<Id>| id.and_then(|id| data.ids.iter().position(|x| *x == id));
        let current = find(self.cursor.filter(|c| self.selected.contains(c))).or(find(self.selected.last().copied()));
        let page = self.page_rows;
        // Cards have others above and below them, but not at a fixed distance in the list.
        let places = Some(&self.card_places).filter(|p| p.len() == data.ids.len());
        let height = page as f32 * (ROW_HEIGHT + ROW_GAP);
        let next = match (step, current) {
            (Step::First, _) => 0,
            (Step::Last, _) => last,
            (Step::Up | Step::PageUp | Step::Left, None) => last,
            (Step::Down | Step::PageDown | Step::Right, None) => 0,
            (_, Some(i)) if places.is_some() && self.shows_board() => {
                board_ui::beside(&self.card_places, i, step, height)
            }
            (Step::Left, Some(i)) if places.is_some() => i.saturating_sub(1),
            (Step::Right, Some(i)) if places.is_some() => (i + 1).min(last),
            (Step::Left | Step::Right, Some(_)) => return,
            (Step::Up, Some(i)) if places.is_some() => cards_ui::beside(&self.card_places, i, -1.0),
            (Step::Down, Some(i)) if places.is_some() => cards_ui::beside(&self.card_places, i, 1.0),
            (Step::PageUp, Some(i)) if places.is_some() => cards_ui::beside(&self.card_places, i, -height),
            (Step::PageDown, Some(i)) if places.is_some() => cards_ui::beside(&self.card_places, i, height),
            (Step::Up, Some(i)) => i.saturating_sub(1),
            (Step::Down, Some(i)) => (i + 1).min(last),
            (Step::PageUp, Some(i)) => i.saturating_sub(page),
            (Step::PageDown, Some(i)) => (i + page).min(last),
        };
        let id = data.ids[next];
        match find(self.anchor).filter(|_| extend && !self.selected.is_empty()) {
            Some(a) => self.selected = data.ids[a.min(next)..=a.max(next)].to_vec(),
            None => {
                self.selected = vec![id];
                self.anchor = Some(id);
            }
        }
        self.cursor = Some(id);
        self.scroll_to = Some(id);
    }

    fn move_to_menu(&self, ui: &mut Ui, ids: &[Id], current: Option<Option<Id>>, actions: &mut Vec<Action>) {
        ui.set_min_width(180.0);
        if ui.add_enabled(current != Some(None), egui::Button::new("Unsorted")).clicked() {
            actions.push(Action::Move(ids.to_vec(), None));
        }
        for (depth, f) in self.lib.folder_tree() {
            let label = format!("{}{}", "      ".repeat(depth), f.name);
            if ui.add_enabled(current != Some(Some(f.id)), egui::Button::new(label)).clicked() {
                actions.push(Action::Move(ids.to_vec(), Some(f.id)));
            }
        }
        ui.separator();
        self.protect_menu(ui, What::Items(ids.to_vec()), actions);
    }

    fn multi_menu(&self, ui: &mut Ui, ids: &[Id], actions: &mut Vec<Action>) {
        ui.set_min_width(220.0);
        let n = ids.len();
        // Notes among them have no page to open, read or check.
        let links = self.links_in(ids);
        let l = links.len();
        if l > 0 {
            if ui.button(format!("Open {l} in browser")).clicked() {
                actions.push(Action::OpenMany(links.clone()));
            }
            ui.separator();
            if ui.button(format!("Add {l} to reading list")).clicked() {
                actions.push(Action::SetReadState(links.clone(), ReadState::Unread));
            }
            if ui.button(format!("Mark {l} as read")).clicked() {
                actions.push(Action::SetReadState(links.clone(), ReadState::Read));
            }
        }
        ui.menu_button(format!("Move {n} to"), |ui| self.move_to_menu(ui, ids, None, actions));
        ui.menu_button("Collections", |ui| self.collections_menu(ui, ids, actions));
        if !self.lib.tags.is_empty() {
            ui.menu_button(format!("Tag {n} with"), |ui| {
                for t in &self.lib.tags {
                    if ui.button(&t.name).clicked() {
                        actions.push(Action::TagMany(ids.to_vec(), t.id));
                    }
                }
            });
        }
        if !self.tags_on(ids).is_empty() {
            ui.menu_button(format!("Remove a tag from {n}"), |ui| self.untag_menu(ui, ids, actions));
        }
        // Each gets connected to all the others, which is only useful for a few.
        if n <= 10
            && ui
                .button(format!("Connect these {n} to each other"))
                .on_hover_text("From each one you can then see and open the others")
                .clicked()
        {
            actions.push(Action::ConnectAll(ids.to_vec()));
        }
        if ui.button(format!("Put {n} in a new folder…")).clicked() {
            actions.push(Action::AskMerge { target: ids[0], dragged: ids[1..].to_vec() });
        }
        if l > 0 && self.inside.is_none() && ui.button(format!("Save {l} offline copies")).clicked() {
            actions.push(Action::SaveOffline(links.clone()));
        }
        ui.separator();
        if l > 0 && self.can_check() && ui.button(format!("Check {l} links")).clicked() {
            actions.push(Action::CheckLinks(links));
        }
        let moved: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| self.lib.bookmark(*id).is_some_and(|b| b.link_status == LinkStatus::Moved))
            .collect();
        if !moved.is_empty() && ui.button(format!("Use new addresses ({})", moved.len())).clicked() {
            actions.push(Action::UseNewAddress(moved));
        }
        self.shorten_menu(ui, ids, actions);
        let problems: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| self.lib.bookmark(*id).is_some_and(|b| b.link_status.is_problem()))
            .collect();
        let broken: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| self.lib.bookmark(*id).is_some_and(|b| b.link_status == LinkStatus::Broken))
            .collect();
        if !broken.is_empty() && ui.button(format!("Rescue {} broken links…", broken.len())).clicked() {
            actions.push(Action::FindCopies(broken));
        }
        if !problems.is_empty() && ui.button(format!("Mark {} links as working", problems.len())).clicked() {
            actions.push(Action::MarkLinksOk(problems));
        }
        ui.separator();
        if let Some(c) = self.shown_collection()
            && ui.button(format!("Remove {n} from this collection")).clicked()
        {
            actions.push(Action::Collection(CollectionAction::Remove(c, ids.to_vec())));
        }
        if ui.button(RichText::new(format!("Move {n} to Trash")).color(theme::p().danger)).clicked() {
            actions.push(Action::TrashMany(ids.to_vec()));
        }
    }

    fn bookmark_menu(&self, ui: &mut Ui, b: &Bookmark, actions: &mut Vec<Action>) {
        ui.set_min_width(200.0);
        if b.is_note() {
            self.note_menu(ui, b, actions);
            return;
        }
        if ui.button("Open in browser").clicked() {
            actions.push(Action::Open(b.id));
        }
        let copy = self.copy_of(b).is_some();
        if copy && ui.button("Open offline copy").clicked() {
            actions.push(Action::OpenOffline(b.id));
        }
        if ui.button("Edit…").clicked() {
            actions.push(Action::EditBookmark(b.id));
        }
        if ui.button("Copy link").clicked() {
            actions.push(Action::CopyLink(b.id));
        }
        if self.view == View::Duplicates
            && ui
                .button("Keep only this copy")
                .on_hover_text("It gets the tags and notes of the others, which go to the Trash")
                .clicked()
        {
            actions.push(Action::KeepOnly(b.id));
        }
        ui.separator();
        match b.read_state {
            ReadState::None => {
                if ui.button("Add to reading list").clicked() {
                    actions.push(Action::SetReadState(vec![b.id], ReadState::Unread));
                }
            }
            ReadState::Unread => {
                if ui.button("Mark as read").clicked() {
                    actions.push(Action::SetReadState(vec![b.id], ReadState::Read));
                }
                if ui.button("Remove from reading list").clicked() {
                    actions.push(Action::SetReadState(vec![b.id], ReadState::None));
                }
            }
            ReadState::Read => {
                if ui.button("Mark as unread").clicked() {
                    actions.push(Action::SetReadState(vec![b.id], ReadState::Unread));
                }
                if ui.button("Remove from reading list").clicked() {
                    actions.push(Action::SetReadState(vec![b.id], ReadState::None));
                }
            }
        }
        ui.menu_button("Move to", |ui| self.move_to_menu(ui, &[b.id], Some(b.folder_id), actions));
        ui.menu_button("Collections", |ui| self.collections_menu(ui, &[b.id], actions));
        self.add_tag_menu(ui, b, actions);
        if !self.tags_on(&[b.id]).is_empty() {
            ui.menu_button("Remove tag", |ui| self.untag_menu(ui, &[b.id], actions));
        }
        self.connections_menu(ui, b, actions);
        if self.cards
            && !self.shows_board()
            && self.show_pictures
            && ui.button("Fetch the picture again").on_hover_text("If the page has a new one").clicked()
        {
            actions.push(Action::RefreshPicture(b.id));
        }
        // Those are ordinary files, so not for what is in the protected folder.
        if self.inside.is_none() {
            ui.separator();
            if ui.button(if copy { "Update offline copy" } else { "Save offline copy" }).clicked() {
                actions.push(Action::SaveOffline(vec![b.id]));
            }
            // On the reading list it would only be saved again.
            if copy && b.read_state != ReadState::Unread && ui.button("Delete offline copy").clicked() {
                actions.push(Action::DeleteOffline(b.id));
            }
        }
        ui.separator();
        if self.can_check() && ui.button("Check link").clicked() {
            actions.push(Action::CheckLinks(vec![b.id]));
        }
        if b.link_status == LinkStatus::Moved
            && let Some(new) = &b.final_url
            && ui.button("Use new address").on_hover_text(new).clicked()
        {
            actions.push(Action::UseNewAddress(vec![b.id]));
        }
        self.shorten_menu(ui, &[b.id], actions);
        if matches!(b.link_status, LinkStatus::Broken | LinkStatus::Uncertain) {
            if ui.button("Rescue from the Wayback Machine…").on_hover_text("Look for a copy of the page").clicked() {
                actions.push(Action::FindCopies(vec![b.id]));
            }
            if ui.button("All copies in the Wayback Machine").on_hover_text("Opens in the browser").clicked() {
                actions.push(Action::OpenArchive(b.id));
            }
        }
        if let Some(original) = &b.original_url
            && ui.button("Go back to the original address").on_hover_text(original).clicked()
        {
            actions.push(Action::UseOriginal(vec![b.id]));
        }
        if b.link_status.is_problem() && ui.button("Mark link as working").clicked() {
            actions.push(Action::MarkLinksOk(vec![b.id]));
        }
        ui.separator();
        self.in_collection_menu(ui, b, actions);
        if ui.button(RichText::new("Move to Trash").color(theme::p().danger)).clicked() {
            actions.push(Action::TrashMany(vec![b.id]));
        }
    }

    // ---------------------------------------------------------------------
    // Actions
    // ---------------------------------------------------------------------

    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Show(view) => {
                if self.view != view {
                    self.selected.clear();
                    self.anchor = None;
                }
                self.view = view;
                self.search.clear();
                self.scroll_top = true;
            }
            Action::Step(step, extend) => self.step(step, extend),
            Action::Select { id, ctrl, shift } => {
                self.cursor = Some(id);
                if shift && let Some(anchor) = self.anchor {
                    // Select everything between the anchor and this row, in list order.
                    let order = self.visible_ids();
                    if let (Some(a), Some(b)) =
                        (order.iter().position(|x| *x == anchor), order.iter().position(|x| *x == id))
                    {
                        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                        if !ctrl {
                            self.selected.clear();
                        }
                        let already: HashSet<Id> = self.selected.iter().copied().collect();
                        self.selected.extend(order[lo..=hi].iter().filter(|x| !already.contains(x)));
                    }
                } else if ctrl {
                    if let Some(pos) = self.selected.iter().position(|x| *x == id) {
                        self.selected.remove(pos);
                    } else {
                        self.selected.push(id);
                    }
                    self.anchor = Some(id);
                } else {
                    self.selected = vec![id];
                    self.anchor = Some(id);
                }
            }
            Action::ClearSelection => self.selected.clear(),
            Action::SelectAll => {
                self.selected = self.visible_ids();
            }
            Action::OpenMany(ids) => {
                // Notes open for reading and editing, one at a time.
                let links = self.links_in(&ids);
                if links.is_empty() && ids.len() == 1 {
                    self.apply(ctx, Action::EditBookmark(ids[0]));
                }
                for id in links {
                    self.apply(ctx, Action::Open(id));
                }
            }
            Action::TagMany(ids, tag) => {
                let name = self.lib.tag(tag).map(|t| t.name.clone()).unwrap_or_default();
                if self.change(|db| db.add_tag_to(&ids, tag)).is_some() {
                    self.notify_done(format!("Tagged \u{201C}{name}\u{201D}  ·  {}", self.label_of(&ids)));
                }
            }
            Action::UntagMany(ids, tag) => self.untag(&ids, tag),
            Action::AskMergeTags(into) => {
                self.dialog = Some(Dialog::MergeTags { into, from: Vec::new(), error: None });
            }
            Action::RunSearch(id) => {
                if let Some(s) = self.lib.searches.iter().find(|s| s.id == id) {
                    self.search = s.query.clone();
                    self.selected.clear();
                    self.anchor = None;
                    self.scroll_top = true;
                }
            }
            Action::SaveSearch => self.ask_search_name(),
            Action::EditSearch(id) => self.edit_search(id),
            Action::DeleteSearch(id) => self.delete_search(id),
            Action::MoveFolder(id, parent) => {
                let ok = self.lib.folder(id).is_some() && parent.is_none_or(|p| !self.lib.descendants(id).contains(&p));
                if ok && self.change(|db| db.move_folder(id, parent)).is_some() {
                    if let Some(p) = parent {
                        self.expanded.insert(p);
                    }
                    let name = self.lib.folder(id).map(|f| f.name.clone()).unwrap_or_default();
                    let to = parent.map(|p| self.lib.folder_path(p)).unwrap_or_else(|| "the top level".into());
                    self.notify_done(format!("Moved \u{201C}{}\u{201D} to {to}", short(&name)));
                }
            }
            Action::Reorder { target, after, ids } => {
                let Some(t) = self.lib.bookmark(target) else { return };
                let folder = t.folder_id;
                let mut siblings: Vec<&Bookmark> = self.lib.items().filter(|b| b.folder_id == folder).collect();
                siblings.sort_by_key(|b| (b.position, b.added_at, b.id));
                let mut order: Vec<Id> = siblings.iter().map(|b| b.id).filter(|id| !ids.contains(id)).collect();
                let at = order
                    .iter()
                    .position(|id| *id == target)
                    .map(|i| if after { i + 1 } else { i })
                    .unwrap_or(order.len());
                for (k, id) in ids.iter().enumerate() {
                    order.insert(at + k, *id);
                }
                let moved_in = ids.iter().any(|id| self.lib.bookmark(*id).is_some_and(|b| b.folder_id != folder));
                if self.change(|db| db.set_order(folder, &order)).is_some() {
                    if moved_in {
                        let name = folder.map(|f| self.lib.folder_path(f)).unwrap_or_else(|| "Unsorted".into());
                        self.notify_done(format!("Moved to {name}"));
                    } else {
                        self.label_change("New order".into());
                    }
                }
            }
            Action::AskMerge { target, dragged } => {
                if self.lib.bookmark(target).is_some() {
                    self.dialog = Some(Dialog::Merge {
                        target,
                        dragged,
                        name: "New folder".into(),
                        error: None,
                        focus_first: true,
                    });
                }
            }
            Action::Open(id) => {
                if self.lib.bookmark(id).is_some_and(Bookmark::is_note) {
                    self.apply(ctx, Action::EditBookmark(id));
                } else if let Some(b) = self.lib.bookmark(id)
                    && let Err(e) = webbrowser::open(&b.url)
                {
                    self.notify_error(format!("Could not open the link: {e}"));
                }
            }
            Action::OpenSource(id) => {
                if let Some(url) = self.lib.bookmark(id).and_then(Bookmark::source)
                    && let Err(e) = webbrowser::open(url)
                {
                    self.notify_error(format!("Could not open the page: {e}"));
                }
            }
            Action::CopyLink(id) => {
                if let Some(b) = self.lib.bookmark(id) {
                    let (text, what) = if b.is_note() { (&b.notes, "Text copied") } else { (&b.url, "Link copied") };
                    ctx.copy_text(text.clone());
                    self.notify(what);
                }
            }
            Action::AddNote(folder) => self.write_note(folder),
            Action::Collection(a) => self.apply_to_collection(a),
            Action::Keep(ids) => self.keep_looked_at(&ids),
            Action::MoreLookBack => self.more_to_look_back_on(),
            Action::AddBookmark => {
                let folder_id = match self.view {
                    View::Folder(id) if self.search.trim().is_empty() => Some(id),
                    _ => None,
                };
                let tag_ids = match self.view {
                    View::Tag(id) if self.search.trim().is_empty() => vec![id],
                    _ => vec![],
                };
                // Pre-fill from the clipboard is not possible synchronously in egui; start empty.
                self.dialog = Some(Dialog::Bookmark(BookmarkForm {
                    id: None,
                    note: false,
                    saved_text: String::new(),
                    details: true,
                    collection: self.shown_collection(),
                    url: String::new(),
                    title: String::new(),
                    notes: String::new(),
                    folder_id,
                    reading_list: self.view == View::ReadLater,
                    original_read_state: ReadState::None,
                    tag_ids,
                    new_tag: String::new(),
                    suggested: Default::default(),
                    connect: Default::default(),
                    error: None,
                    focus_first: true,
                }));
            }
            Action::EditBookmark(id) => {
                if let Some(b) = self.lib.bookmark(id) {
                    self.dialog = Some(Dialog::Bookmark(BookmarkForm {
                        id: Some(id),
                        note: b.is_note(),
                        saved_text: b.notes.clone(),
                        details: true,
                        collection: None,
                        url: b.url.clone(),
                        title: b.title.clone(),
                        notes: b.notes.clone(),
                        folder_id: b.folder_id,
                        reading_list: b.read_state != ReadState::None,
                        original_read_state: b.read_state,
                        tag_ids: b.tag_ids.clone(),
                        new_tag: String::new(),
                        suggested: Default::default(),
                        connect: Box::new(connections_ui::ConnectField::of(b)),
                        error: None,
                        focus_first: true,
                    }));
                }
            }
            Action::Connect(id) => {
                self.apply(ctx, Action::EditBookmark(id));
                if let Some(Dialog::Bookmark(f)) = &mut self.dialog {
                    f.focus_first = false;
                    f.connect.focus = true;
                }
            }
            Action::ConnectAll(ids) => {
                if let Some(n) = self.change(|db| db.connect_all(&ids)) {
                    self.notify_done(match n {
                        0 => "Already connected to each other".to_string(),
                        _ => format!("{} connected to each other", self.label_of(&ids)),
                    });
                }
            }
            Action::RefreshPicture(id) => {
                if let Some(b) = self.lib.bookmark(id) {
                    self.pictures.borrow_mut().forget(&b.url);
                }
            }
            Action::TrashMany(ids) => {
                let first =
                    ids.first().and_then(|id| self.lib.bookmark(*id)).map(|b| b.name().to_string()).unwrap_or_default();
                let what = self.label_of(&ids);
                if self.change(|db| db.trash_bookmarks(&ids)).is_some() {
                    let msg = if ids.len() == 1 {
                        format!("\u{201C}{}\u{201D} moved to Trash", short(&first))
                    } else {
                        format!("{what} moved to Trash")
                    };
                    self.notify_done(msg);
                }
            }
            Action::RestoreBookmark(id) => {
                if self.change(|db| db.restore_bookmark(id)).is_some() {
                    let note = self.lib.bookmark(id).is_some_and(Bookmark::is_note);
                    self.notify_done(if note { "Note restored" } else { "Bookmark restored" });
                }
            }
            Action::RestoreFolder(id) => {
                let inside = self.lib.trash_folder_items(id);
                let (n, what) = (inside.len(), label_of(inside.into_iter()));
                if self.change(|db| db.restore_folder(id)).is_some() {
                    self.expanded.insert(id);
                    self.notify_done(if n == 0 {
                        "Folder restored".to_string()
                    } else {
                        format!("Folder and {what} restored")
                    });
                }
            }
            Action::AskDeleteForever(target) => {
                let (title, message, confirm) = match target {
                    DeleteTarget::BookmarkForever(id) => {
                        let name = self
                            .lib
                            .trash_bookmarks
                            .iter()
                            .find(|b| b.id == id)
                            .map(|b| short(b.name()))
                            .unwrap_or_default();
                        (
                            "Delete forever?".to_string(),
                            format!("\u{201C}{}\u{201D} will be deleted for good. This can\u{2019}t be undone.", name),
                            "Delete forever".to_string(),
                        )
                    }
                    DeleteTarget::FolderForever(id) => {
                        let name = self.lib.folder_any(id).map(|f| f.name.clone()).unwrap_or_default();
                        let items = self.lib.trash_folder_items(id);
                        let inside = if items.is_empty() {
                            String::new()
                        } else {
                            format!(" and the {} inside", label_of(items.into_iter()))
                        };
                        (
                            "Delete forever?".to_string(),
                            format!(
                                "The folder \u{201C}{name}\u{201D}{inside} will be deleted for good. This can\u{2019}t be undone."
                            ),
                            "Delete forever".to_string(),
                        )
                    }
                    DeleteTarget::CollectionForever(id) => {
                        let list = &self.lib.trash_collections;
                        let name = list.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_default();
                        (
                            "Delete forever?".to_string(),
                            format!(
                                "The collection \u{201C}{name}\u{201D} will be deleted for good, with its headings and \
                                 comments. The bookmarks and notes in it are kept. This can\u{2019}t be undone."
                            ),
                            "Delete forever".to_string(),
                        )
                    }
                    _ => {
                        let what = self.trash_contents().join(", ");
                        (
                            "Empty the Trash?".to_string(),
                            format!(
                                "Everything in the Trash ({what}) will be deleted for good. This can\u{2019}t be undone."
                            ),
                            "Empty Trash".to_string(),
                        )
                    }
                };
                self.dialog = Some(Dialog::Confirm { title, message, confirm, target, alt: None });
            }
            Action::CheckLinks(ids) => self.start_check(ids),
            Action::StopCheck => {
                if let Some(c) = &self.checker {
                    c.stop();
                }
            }
            Action::UseNewAddress(ids) => {
                if let Some(n) = self.change(|db| db.use_new_addresses(&ids)) {
                    self.notify_done(if n == 1 {
                        "Address updated".to_string()
                    } else {
                        format!("{n} addresses updated")
                    });
                }
            }
            Action::OpenCleanUp => {
                self.dialog = Some(Dialog::CleanUp(Box::new(cleanup_ui::CleanUpState::open(self))));
            }
            Action::Shorten(new) => {
                self.shorten(&new);
            }
            Action::MarkLinksOk(ids) => {
                if self.change(|db| db.mark_links_ok(&ids)).is_some() {
                    self.notify_done(if ids.len() == 1 {
                        "Marked as working".to_string()
                    } else {
                        format!("{} marked as working", count_label(ids.len()))
                    });
                }
            }
            Action::FindCopies(ids) => match rescue_ui::RescueState::start(self, &ids) {
                Some(st) => self.dialog = Some(Dialog::Rescue(Box::new(st))),
                None => self.notify("Already an archived copy"),
            },
            Action::UseOriginal(ids) => {
                if self.change(|db| db.use_original(&ids)).is_some() {
                    self.notify_done("Back to the original address");
                }
            }
            Action::ShowNewlyBroken => {
                self.new_broken_seen = true;
                self.save_new_broken();
                self.problem_filter = ProblemFilter::New;
                self.apply(ctx, Action::Show(View::Links));
            }
            Action::DismissNewlyBroken => {
                self.new_broken_seen = true;
                self.save_new_broken();
            }
            Action::OpenOffline(id) => self.open_offline_copy(id),
            Action::SaveOffline(ids) => {
                self.save_offline_copies(&ids, true);
                self.notify(if ids.len() == 1 {
                    "Saving an offline copy…".to_string()
                } else {
                    format!("Saving {} offline copies…", ids.len())
                });
            }
            Action::DeleteOffline(id) => self.delete_offline_copy(id),
            Action::OpenArchive(id) => {
                if let Some(b) = self.lib.bookmark(id) {
                    let url = format!("https://web.archive.org/web/{}", b.url);
                    if let Err(e) = webbrowser::open(&url) {
                        self.notify_error(format!("Could not open the browser: {e}"));
                    }
                }
            }
            Action::Undo => self.undo_or_redo(true),
            Action::Redo => self.undo_or_redo(false),
            Action::KeepOnly(id) => {
                let others = self.lib.other_copies(id);
                self.merge_copies(&[(id, others)]);
            }
            Action::AskCleanDuplicates => {
                let groups = self.lib.copies_to_merge();
                let n: usize = groups.iter().map(|(_, others)| others.len()).sum();
                if n > 0 {
                    let pages =
                        if groups.len() == 1 { "1 page is".into() } else { format!("{} pages are", groups.len()) };
                    let extra = if n == 1 { "1 extra copy".to_string() } else { format!("{n} extra copies") };
                    self.dialog = Some(Dialog::Confirm {
                        title: "Clean up duplicates?".into(),
                        message: format!(
                            "{pages} saved more than once. One copy of each is kept, with the tags and notes of all \
                             its copies: the oldest one that is in a folder and isn\u{2019}t broken. The {extra} will \
                             go to the Trash.\n\nTo choose which copy stays, right-click it and pick \
                             \u{201C}Keep only this copy\u{201D}."
                        ),
                        confirm: format!("Move {extra} to Trash"),
                        target: DeleteTarget::Duplicates,
                        alt: None,
                    });
                }
            }
            Action::SetReadState(ids, state) => {
                let ids = self.links_in(&ids);
                if self.change(|db| db.set_read_state(&ids, state)).is_some() {
                    let what = match state {
                        ReadState::Unread => "Added to reading list",
                        ReadState::Read => "Marked as read",
                        ReadState::None => "Removed from reading list",
                    };
                    self.notify_done(if ids.len() == 1 {
                        what.to_string()
                    } else {
                        format!("{what}  ·  {}", count_label(ids.len()))
                    });
                }
            }
            Action::Move(ids, folder) => {
                if self.change(|db| db.move_bookmarks(&ids, folder)).is_some() {
                    let name = folder.map(|f| self.lib.folder_path(f)).unwrap_or_else(|| "Unsorted".into());
                    if let Some(f) = folder {
                        self.expanded.insert(f);
                    }
                    self.notify_done(if ids.len() == 1 {
                        format!("Moved to {name}")
                    } else {
                        format!("{} moved to {name}", self.label_of(&ids))
                    });
                }
            }
            Action::NewFolder(parent) => {
                if let Some(p) = parent {
                    self.expanded.insert(p);
                }
                self.dialog =
                    Some(Dialog::Folder { id: None, parent, name: String::new(), error: None, focus_first: true });
            }
            Action::RenameFolder(id) => {
                if let Some(f) = self.lib.folder(id) {
                    self.dialog = Some(Dialog::Folder {
                        id: Some(id),
                        parent: f.parent_id,
                        name: f.name.clone(),
                        error: None,
                        focus_first: true,
                    });
                }
            }
            Action::AskDeleteFolder(id) => {
                if let Some(f) = self.lib.folder(id) {
                    let n = self.lib.folder_counts().get(&id).copied().unwrap_or(0);
                    let name = f.name.clone();
                    if n == 0 {
                        // Nothing inside: no question needed, and it can be undone.
                        if self.change(|db| db.trash_folder(id, false)).is_some() {
                            self.notify_done(format!("Folder \u{201C}{}\u{201D} moved to Trash", short(&name)));
                        }
                    } else {
                        let subs = self.lib.descendants(id).len() - 1;
                        let mut what = format!("The folder \u{201C}{name}\u{201D}");
                        if subs > 0 {
                            what += &format!(" and its {subs} subfolder{}", if subs == 1 { "" } else { "s" });
                        }
                        let ids: HashSet<Id> = self.lib.descendants(id).into_iter().collect();
                        let count =
                            label_of(self.lib.items().filter(|b| b.folder_id.is_some_and(|f| ids.contains(&f))));
                        self.dialog = Some(Dialog::Confirm {
                            title: "Delete folder?".into(),
                            message: format!(
                                "{what} contain{} {count}. Move them to the Trash too, or keep them without a folder?",
                                if subs == 0 { "s" } else { "" }
                            ),
                            confirm: format!("Move folder and {count} to Trash"),
                            target: DeleteTarget::TrashFolder { id, keep_bookmarks: false },
                            alt: Some(("Keep them".into(), DeleteTarget::TrashFolder { id, keep_bookmarks: true })),
                        });
                    }
                }
            }
            Action::AskDeleteUnsorted => {
                let n = self.lib.bookmarks.iter().filter(|b| b.folder_id.is_none()).count();
                if n > 0 {
                    let count = count_label(n);
                    self.dialog = Some(Dialog::Confirm {
                        title: "Move all unsorted bookmarks to the Trash?".into(),
                        message: format!(
                            "The {count} in Unsorted (not in any folder) will be moved to the Trash, \
                             where you can still restore them."
                        ),
                        confirm: format!("Move {count} to Trash"),
                        target: DeleteTarget::TrashUnsorted,
                        alt: None,
                    });
                }
            }
            Action::NewTag => {
                let color = self.lib.tags.len() % theme::TAG_COLOR_COUNT;
                self.dialog =
                    Some(Dialog::Tag { id: None, name: String::new(), color, error: None, focus_first: true });
            }
            Action::EditTag(id) => {
                if let Some(t) = self.lib.tag(id) {
                    self.dialog = Some(Dialog::Tag {
                        id: Some(id),
                        name: t.name.clone(),
                        color: t.color,
                        error: None,
                        focus_first: true,
                    });
                }
            }
            Action::AskDeleteTag(id) => {
                if let Some(t) = self.lib.tag(id) {
                    let tagged: Vec<&Bookmark> = self.lib.items().filter(|b| b.tag_ids.contains(&id)).collect();
                    let mut message = format!("The tag \u{201C}{}\u{201D} will be deleted.", t.name);
                    if !tagged.is_empty() {
                        message +=
                            &format!(" It will be removed from {}, which are kept.", label_of(tagged.into_iter()));
                    }
                    self.dialog = Some(Dialog::Confirm {
                        title: "Delete tag?".into(),
                        message,
                        confirm: "Delete".into(),
                        target: DeleteTarget::Tag(id),
                        alt: None,
                    });
                }
            }
            Action::ToggleExpanded(id) => {
                if !self.expanded.remove(&id) {
                    self.expanded.insert(id);
                }
            }
            Action::OpenUpdates => {
                self.updates_opened(ctx);
                self.dialog = Some(Dialog::Updates);
            }
            Action::OpenBrowser => {
                self.dialog = Some(Dialog::Browser(Box::new(browser_ui::BrowserState::open())));
            }
            Action::OpenBackups => {
                self.dialog = Some(Dialog::Backups(Box::new(backup_ui::BackupsState::open(self))));
            }
            Action::OpenSettings => self.dialog = Some(Dialog::Settings),
            Action::OpenProtected => self.open_protected(),
            Action::LockProtected => self.lock_now(),
            Action::LeaveProtected => self.leave(),
            Action::ProtectedSettings => self.open_protected_settings(),
            Action::Protect(what) => self.protect(what),
            Action::Unprotect(what) => self.unprotect(what),
            Action::OpenImport => {
                self.dialog = Some(Dialog::Import(Box::new(ImportState::open())));
            }
        }
    }

    // ---------------------------------------------------------------------
    // Dialogs
    // ---------------------------------------------------------------------

    fn dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.dialog.take() else { return };
        let frame = Frame::new()
            .fill(theme::p().app_bg)
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(24))
            .shadow(ctx.global_style().visuals.window_shadow);
        // A separate id per dialog kind, so each one gets its own size.
        let kind = match &dialog {
            Dialog::Bookmark(f) if f.note => "note",
            Dialog::Bookmark(_) => "bookmark",
            Dialog::Collection(_) => "collection",
            Dialog::Line(_) => "line",
            Dialog::ExportCollection(_) => "export_collection",
            Dialog::Folder { .. } => "folder",
            Dialog::Tag { .. } => "tag",
            Dialog::MergeTags { .. } => "merge_tags",
            Dialog::Search(_) => "search",
            Dialog::Confirm { .. } => "confirm",
            Dialog::Import(_) => "import",
            Dialog::Merge { .. } => "merge",
            Dialog::Backups(_) => "backups",
            Dialog::Browser(_) => "browser",
            Dialog::Updates => "updates",
            Dialog::Settings => "settings",
            Dialog::CleanUp(_) => "clean_up",
            Dialog::Rescue(_) => "rescue",
            Dialog::Protected(_) => "protected",
        };
        let resp = egui::Modal::new(egui::Id::unique(("dialog", kind)))
            .frame(frame)
            .backdrop_color(Color32::from_black_alpha(if theme::is_dark() { 140 } else { 70 }))
            .show(ctx, |ui| match &mut dialog {
                Dialog::Bookmark(form) => scrolling(ui, "bookmark_dialog", |ui| {
                    if form.note { self.note_dialog(ui, form) } else { self.bookmark_dialog(ui, form) }
                }),
                Dialog::Collection(form) => self.collection_dialog(ui, form),
                Dialog::Line(form) => self.line_dialog(ui, form),
                Dialog::ExportCollection(form) => self.export_collection_dialog(ui, form),
                Dialog::Folder { id, parent, name, error, focus_first } => {
                    self.folder_dialog(ui, *id, *parent, name, error, focus_first)
                }
                Dialog::Tag { id, name, color, error, focus_first } => {
                    self.tag_dialog(ui, *id, name, color, error, focus_first)
                }
                Dialog::Confirm { title, message, confirm, target, alt } => {
                    self.confirm_dialog(ui, title, message, confirm, *target, alt.clone())
                }
                Dialog::MergeTags { into, from, error } => self.merge_tags_dialog(ui, into, from, error),
                Dialog::Search(form) => self.search_dialog(ui, form),
                Dialog::Import(st) => self.import_dialog(ui, st),
                Dialog::Backups(st) => scrolling(ui, "backups_dialog", |ui| self.backups_dialog(ui, st)),
                Dialog::Browser(st) => self.browser_dialog(ui, st),
                Dialog::Updates => self.updates_dialog(ui),
                Dialog::Settings => scrolling(ui, "settings_dialog", |ui| self.settings_dialog(ui)),
                Dialog::CleanUp(st) => self.clean_up_dialog(ui, st),
                Dialog::Rescue(st) => self.rescue_dialog(ui, st),
                Dialog::Protected(form) => self.protected_dialog(ui, form),
                Dialog::Merge { target, dragged, name, error, focus_first } => {
                    self.merge_dialog(ui, *target, dragged, name, error, focus_first)
                }
            });
        let done = resp.inner;
        let mut leave = !done && resp.should_close();
        // Esc or a click beside it shouldn't throw away what was written.
        if leave
            && let Dialog::Bookmark(f) = &mut dialog
            && f.note
            && f.notes.trim() != f.saved_text.trim()
        {
            f.error =
                Some("This isn\u{2019}t saved yet. Save it with Ctrl+Enter, or press Cancel to throw it away.".into());
            leave = false;
        }
        // The recovery code is only shown once.
        if leave
            && let Dialog::Protected(f) = &mut dialog
            && f.step == protected_ui::Step::Code
        {
            f.error = Some("Write the code down first, then press Done.".into());
            leave = false;
        }
        // A connected note was clicked: it opens in place of this one, unless that would lose something.
        if !done
            && !leave
            && let Dialog::Bookmark(f) = &mut dialog
            && let Some(id) = f.connect.open.take()
        {
            if !self.is_changed(f) {
                self.apply(ctx, Action::EditBookmark(id));
                return;
            }
            f.error = Some("Save or cancel your changes first, then open the note.".into());
        }
        if !done && !leave {
            self.dialog = Some(dialog);
        }
    }

    /// Cancel / confirm buttons at the bottom right of a dialog. Returns (cancel, confirm).
    fn dialog_buttons(ui: &mut Ui, confirm: &str, danger: bool) -> (bool, bool) {
        ui.add_space(18.0);
        let mut out = (false, false);
        // As high as the buttons: they would be in the middle of whatever room is left otherwise.
        let size = Vec2::new(ui.available_width(), 34.0);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            out.1 = if danger { widgets::danger_button(ui, confirm) } else { widgets::primary_button(ui, confirm) }
                .clicked();
            out.0 = widgets::ghost_button(ui, "Cancel").clicked();
        });
        out
    }

    fn bookmark_dialog(&mut self, ui: &mut Ui, f: &mut BookmarkForm) -> bool {
        ui.set_width(480.0);
        ui.label(
            RichText::new(if f.id.is_some() { "Edit bookmark" } else { "Add bookmark" })
                .font(theme::semibold(19.0))
                .color(theme::p().text),
        );
        ui.add_space(8.0);

        widgets::field_label(ui, "Web address");
        let url = widgets::text_field(ui, &mut f.url, "https://example.com", 480.0);
        if f.focus_first {
            url.request_focus();
            f.focus_first = false;
        }
        widgets::field_label(ui, "Title");
        let hint = if f.url.trim().is_empty() {
            "Name shown in the list".to_string()
        } else {
            db::domain_of(&db::normalize_url(&f.url))
        };
        widgets::text_field(ui, &mut f.title, &hint, 480.0);

        self.folder_and_tags(ui, f);

        widgets::field_label(ui, "Notes");
        ui.add(
            egui::TextEdit::multiline(&mut f.notes)
                .hint_text(RichText::new("Optional").color(theme::p().text_3))
                .desired_width(480.0)
                .desired_rows(3)
                .margin(Margin::symmetric(10, 7))
                .background_color(theme::p().field_bg),
        );
        ui.add_space(8.0);
        widgets::checkbox(ui, &mut f.reading_list, "Add to reading list");
        self.connect_field(ui, f);

        if let Some(err) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(theme::p().danger));
        }

        let (cancel, mut save) = Self::dialog_buttons(ui, if f.id.is_some() { "Save" } else { "Add bookmark" }, false);
        if ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) {
            save = true;
        }
        if cancel {
            return true;
        }
        save && self.save_bookmark(f)
    }

    /// Returns whether it was saved.
    fn save_bookmark(&mut self, f: &mut BookmarkForm) -> bool {
        let mut url = db::normalize_url(&f.url);
        // Codes put back by hand stay: the page may need them after all.
        let same_page = |b: &Bookmark| db::url_key(&b.url) == db::url_key(&url);
        if self.clean_links && !f.id.and_then(|id| self.lib.bookmark(id)).is_some_and(same_page) {
            url = crate::cleanurl::clean(&url);
        }
        if url.is_empty() {
            f.error = Some("Please enter a web address.".into());
            return false;
        }
        let title = if f.title.trim().is_empty() { db::domain_of(&url) } else { f.title.trim().to_string() };
        let read_state = match (f.reading_list, f.original_read_state) {
            (false, _) => ReadState::None,
            (true, ReadState::None) => ReadState::Unread,
            (true, s) => s,
        };
        let input = BookmarkInput {
            folder_id: f.folder_id,
            title,
            url,
            notes: f.notes.trim().to_string(),
            read_state,
            tag_ids: f.tag_ids.clone(),
        };
        let result = self.change(|db| {
            let id = match f.id {
                Some(id) => db.update_bookmark(id, &input).map(|_| id)?,
                None => {
                    let id = db.add_bookmark(&input)?;
                    if let Some(c) = f.collection {
                        db.add_to_collection(c, &[id])?;
                    }
                    id
                }
            };
            db.set_connections(id, &f.connect.to)?;
            Ok(id)
        });
        if let Some(id) = result {
            self.selected = vec![id];
            self.anchor = Some(id);
            self.notify_done(if f.id.is_some() { "Bookmark saved" } else { "Bookmark added" });
            return true;
        }
        false
    }

    /// The folder and tags fields, for bookmarks and notes.
    fn folder_and_tags(&mut self, ui: &mut Ui, f: &mut BookmarkForm) {
        widgets::field_label(ui, "Folder");
        let none = if f.note { "No folder" } else { "Unsorted" };
        let folder_text = f.folder_id.map(|id| self.lib.folder_path(id)).unwrap_or_else(|| none.into());
        egui::ComboBox::from_id_salt("bm_folder").selected_text(folder_text).width(480.0).height(320.0).show_ui(
            ui,
            |ui| {
                ui.selectable_value(&mut f.folder_id, None, none);
                for (depth, folder) in self.lib.folder_tree() {
                    ui.selectable_value(
                        &mut f.folder_id,
                        Some(folder.id),
                        format!("{}{}", "      ".repeat(depth), folder.name),
                    );
                }
            },
        );

        widgets::field_label(ui, "Tags");
        let mut new_tag_submitted = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 6.0);
            ui.spacing_mut().interact_size.y = 22.0;
            for tag in &self.lib.tags {
                let on = f.tag_ids.contains(&tag.id);
                let (bg, fg) = if on { theme::tag_colors(tag.color) } else { (theme::p().field_bg, theme::p().text_2) };
                let label = if on { format!("✔ {}", tag.name) } else { tag.name.clone() };
                if widgets::pill(ui, &label, bg, fg, false).clicked() {
                    if on {
                        f.tag_ids.retain(|t| *t != tag.id);
                    } else {
                        f.tag_ids.push(tag.id);
                    }
                }
            }
            let r = ui.add(
                egui::TextEdit::singleline(&mut f.new_tag)
                    .hint_text(RichText::new("+ new tag").color(theme::p().text_3))
                    .desired_width(90.0)
                    .font(FontId::proportional(12.5))
                    .margin(Margin::symmetric(8, 2))
                    .background_color(theme::p().field_bg),
            );
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                new_tag_submitted = true;
            }
        });
        // Tags used on the same website or named in the title.
        let words = if f.note { format!("{} {}", f.title, f.notes) } else { f.title.trim().to_string() };
        let about = format!("{}\n{words}", f.url.trim());
        if f.suggested.0 != about {
            f.suggested = (about, crate::suggest::tags(&self.lib, &db::normalize_url(&f.url), &words));
        }
        let suggested: Vec<&db::Tag> =
            f.suggested.1.iter().filter(|t| !f.tag_ids.contains(t)).filter_map(|t| self.lib.tag(*t)).collect();
        if !suggested.is_empty() {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 6.0);
                ui.spacing_mut().interact_size.y = 22.0;
                ui.label(RichText::new("Suggested").size(12.5).color(theme::p().text_3));
                for tag in suggested {
                    let (bg, fg) = theme::tag_colors(tag.color);
                    if widgets::pill(ui, &format!("+ {}", tag.name), bg, fg, false).clicked() {
                        f.tag_ids.push(tag.id);
                    }
                }
            });
        }
        if new_tag_submitted {
            let name = f.new_tag.trim().to_string();
            if !name.is_empty() {
                if let Some(existing) = self.lib.tags.iter().find(|t| t.name.eq_ignore_ascii_case(&name)) {
                    if !f.tag_ids.contains(&existing.id) {
                        f.tag_ids.push(existing.id);
                    }
                } else {
                    let color = self.lib.tags.len() % theme::TAG_COLOR_COUNT;
                    if let Some(id) = self.change(|db| db.add_tag(&name, color)) {
                        self.label_change(format!("New tag \u{201C}{}\u{201D}", short(&name)));
                        f.tag_ids.push(id);
                    }
                }
                f.new_tag.clear();
            }
        }
    }

    fn folder_dialog(
        &mut self,
        ui: &mut Ui,
        id: Option<Id>,
        parent: Option<Id>,
        name: &mut String,
        error: &mut Option<String>,
        focus_first: &mut bool,
    ) -> bool {
        ui.set_width(380.0);
        let title = match (id, parent) {
            (Some(_), _) => "Rename folder".to_string(),
            (None, Some(p)) => {
                format!("New folder in \u{201C}{}\u{201D}", self.lib.folder(p).map(|f| f.name.as_str()).unwrap_or(""))
            }
            (None, None) => "New folder".to_string(),
        };
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(8.0);
        widgets::field_label(ui, "Name");
        let r = widgets::text_field(ui, name, "e.g. Recipes", 380.0);
        if *focus_first {
            r.request_focus();
            *focus_first = false;
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(err.as_str()).size(13.0).color(theme::p().danger));
        }
        let (cancel, save) = Self::dialog_buttons(ui, if id.is_some() { "Rename" } else { "Create" }, false);
        if cancel {
            return true;
        }
        if save || enter {
            let n = name.trim();
            if n.is_empty() {
                *error = Some("Please enter a name.".into());
                return false;
            }
            let result = self.change(|db| match id {
                Some(id) => db.rename_folder(id, n).map(|_| id),
                None => db.add_folder(parent, n),
            });
            if let Some(new_id) = result {
                self.label_change(format!(
                    "{} \u{201C}{}\u{201D}",
                    if id.is_some() { "Folder renamed to" } else { "New folder" },
                    short(n)
                ));
                if id.is_none() {
                    self.view = View::Folder(new_id);
                    self.search.clear();
                }
                return true;
            }
        }
        false
    }

    fn color_field(ui: &mut Ui, color: &mut usize) {
        widgets::field_label(ui, "Colour");
        ui.horizontal(|ui| {
            for (i, cname) in theme::TAG_NAMES.iter().enumerate() {
                let (bg, fg) = theme::tag_colors(i);
                let (bg, fg) = (&bg, &fg);
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                let p = ui.painter();
                p.circle_filled(rect.center(), 12.0, *bg);
                p.circle_stroke(rect.center(), 12.0, Stroke::new(1.0, widgets::blend(*bg, *fg, 0.25)));
                p.circle_filled(rect.center(), 4.0, *fg);
                if *color == i {
                    p.circle_stroke(rect.center(), 14.5, Stroke::new(2.0, *fg));
                }
                if resp.on_hover_text(*cname).on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    *color = i;
                }
            }
        });
    }

    fn tag_dialog(
        &mut self,
        ui: &mut Ui,
        id: Option<Id>,
        name: &mut String,
        color: &mut usize,
        error: &mut Option<String>,
        focus_first: &mut bool,
    ) -> bool {
        ui.set_width(380.0);
        ui.label(
            RichText::new(if id.is_some() { "Edit tag" } else { "New tag" })
                .font(theme::semibold(19.0))
                .color(theme::p().text),
        );
        ui.add_space(8.0);
        widgets::field_label(ui, "Name");
        let r = widgets::text_field(ui, name, "e.g. Gaming", 380.0);
        if *focus_first {
            r.request_focus();
            *focus_first = false;
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));

        Self::color_field(ui, color);
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Preview").size(12.5).color(theme::p().text_2));
            let (bg, fg) = theme::tag_colors(*color);
            let shown = if name.trim().is_empty() { "tag" } else { name.trim() };
            widgets::pill(ui, shown, bg, fg, false);
        });
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(err.as_str()).size(13.0).color(theme::p().danger));
        }
        let (cancel, save) = Self::dialog_buttons(ui, if id.is_some() { "Save" } else { "Create" }, false);
        if cancel {
            return true;
        }
        if save || enter {
            let n = name.trim();
            if n.is_empty() {
                *error = Some("Please enter a name.".into());
                return false;
            }
            if self.lib.tags.iter().any(|t| Some(t.id) != id && t.name.eq_ignore_ascii_case(n)) {
                *error = Some(if id.is_some() {
                    "A tag with this name already exists. To make them one, right-click a tag and pick \
                     \u{201C}Merge with other tags\u{201D}."
                        .into()
                } else {
                    "A tag with this name already exists.".into()
                });
                return false;
            }
            let saved = self.change(|db| match id {
                Some(id) => db.update_tag(id, n, *color).map(|_| id),
                None => db.add_tag(n, *color),
            });
            let what = if id.is_some() { "Tag changed to" } else { "New tag" };
            self.label_change(format!("{what} \u{201C}{}\u{201D}", short(n)));
            return saved.is_some();
        }
        false
    }

    fn merge_dialog(
        &mut self,
        ui: &mut Ui,
        target: Id,
        dragged: &[Id],
        name: &mut String,
        error: &mut Option<String>,
        focus_first: &mut bool,
    ) -> bool {
        let Some(t) = self.lib.bookmark(target) else { return true };
        let parent = t.folder_id;
        let mut ids = vec![target];
        ids.extend(dragged.iter().copied().filter(|id| *id != target && self.lib.bookmark(*id).is_some()));
        ui.set_width(400.0);
        ui.label(RichText::new("New folder").font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(6.0);
        let place = parent
            .map(|p| format!("in \u{201C}{}\u{201D}", self.lib.folder_path(p)))
            .unwrap_or_else(|| "at the top level".into());
        let what = if ids.len() == 2 {
            format!("\u{201C}{}\u{201D} and 1 other", short(t.name()))
        } else {
            format!("\u{201C}{}\u{201D} and {} others", short(t.name()), ids.len() - 1)
        };
        ui.label(
            RichText::new(format!("{what} will go into a new folder {place}.")).size(13.5).color(theme::p().text_2),
        );
        widgets::field_label(ui, "Folder name");
        let r = widgets::text_field(ui, name, "e.g. Recipes", 400.0);
        if *focus_first {
            focus_and_select(ui, &r, name);
            *focus_first = false;
        }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(err.as_str()).size(13.0).color(theme::p().danger));
        }
        let (cancel, create) = Self::dialog_buttons(ui, "Create folder", false);
        if cancel {
            return true;
        }
        if create || enter {
            let n = name.trim();
            if n.is_empty() {
                *error = Some("Please enter a name.".into());
                return false;
            }
            if let Some(folder) = self.change(|db| db.new_folder_with(parent, n, &ids)) {
                if let Some(p) = parent {
                    self.expanded.insert(p);
                }
                self.notify_done(format!("Folder \u{201C}{}\u{201D} created with {}", short(n), self.label_of(&ids)));
                self.selected.clear();
                self.view = View::Folder(folder);
                self.search.clear();
                return true;
            }
        }
        false
    }

    /// Keeps one copy of each page (see `Db::merge_copies`).
    fn merge_copies(&mut self, groups: &[(Id, Vec<Id>)]) {
        if let Some(n) = self.change(|db| db.merge_copies(groups)) {
            self.offline = self.db.offline_copies().unwrap_or_default();
            self.page_words.stale = true;
            self.notify_done(if n == 1 {
                "1 extra copy moved to Trash".to_string()
            } else {
                format!("{n} extra copies moved to Trash")
            });
        }
    }

    /// A small label that follows the mouse while dragging.
    fn drag_badge(&self, ctx: &egui::Context) {
        let Some(drag) = egui::DragAndDrop::payload::<Drag>(ctx) else { return };
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            egui::DragAndDrop::clear_payload(ctx);
            return;
        }
        let Some(pos) = ctx.pointer_latest_pos() else { return };
        let text = match drag.as_ref() {
            Drag::Bookmarks(ids) if ids.len() == 1 => {
                self.lib.bookmark(ids[0]).map(|b| short(b.name())).unwrap_or_default()
            }
            Drag::Bookmarks(ids) => self.label_of(ids),
            Drag::Heading(_) => "Heading".into(),
            Drag::Folder(id) => {
                format!("Folder \u{201C}{}\u{201D}", self.lib.folder(*id).map(|f| short(&f.name)).unwrap_or_default())
            }
        };
        ctx.set_cursor_icon(CursorIcon::Grabbing);
        egui::Area::new(egui::Id::unique("drag_badge"))
            .order(egui::Order::Tooltip)
            .fixed_pos(pos + Vec2::new(16.0, 10.0))
            .interactable(false)
            .show(ctx, |ui| {
                settings_ui::floating_frame(theme::p().inverse_bg, 7).inner_margin(Margin::symmetric(10, 5)).show(
                    ui,
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(text).size(13.0).color(theme::p().inverse_text))
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    },
                );
            });
    }

    fn confirm_dialog(
        &mut self,
        ui: &mut Ui,
        title: &str,
        message: &str,
        confirm: &str,
        target: DeleteTarget,
        alt: Option<(String, DeleteTarget)>,
    ) -> bool {
        ui.set_width(if alt.is_some() { 540.0 } else { 420.0 });
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(8.0);
        ui.label(RichText::new(message).size(14.0).color(theme::p().text_2));
        ui.add_space(18.0);
        let mut chosen = None;
        let mut cancel = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = match target {
                DeleteTarget::Moving => widgets::primary_button(ui, confirm),
                _ => widgets::danger_button(ui, confirm),
            };
            if button.clicked() {
                chosen = Some(target);
            }
            if let Some((label, alt_target)) = &alt
                && widgets::ghost_button(ui, label).clicked()
            {
                chosen = Some(*alt_target);
            }
            cancel = widgets::ghost_button(ui, "Cancel").clicked();
        });
        if cancel {
            return true;
        }
        let Some(target) = chosen else { return false };
        match target {
            DeleteTarget::TrashFolder { id, keep_bookmarks } => {
                let name = self.lib.folder(id).map(|f| f.name.clone()).unwrap_or_default();
                let ids: HashSet<Id> = self.lib.descendants(id).into_iter().collect();
                let inside = label_of(self.lib.items().filter(|b| b.folder_id.is_some_and(|f| ids.contains(&f))));
                if self.change(|db| db.trash_folder(id, keep_bookmarks)).is_some() {
                    let msg = if keep_bookmarks {
                        format!("Folder \u{201C}{}\u{201D} moved to Trash  ·  {inside} kept", short(&name))
                    } else {
                        format!("Folder \u{201C}{}\u{201D} and {inside} moved to Trash", short(&name))
                    };
                    self.notify_done(msg);
                }
            }
            DeleteTarget::Moving => self.move_confirmed(),
            DeleteTarget::TrashUnsorted => {
                if let Some(trashed) = self.change(|db| db.trash_unsorted()) {
                    let msg = format!("{} moved to Trash", count_label(trashed.bookmarks));
                    self.notify_done(msg);
                }
            }
            DeleteTarget::Duplicates => {
                let groups = self.lib.copies_to_merge();
                self.merge_copies(&groups);
            }
            DeleteTarget::Tag(id) => {
                if self.change(|db| db.delete_tag(id)).is_some() {
                    self.notify_done("Tag deleted");
                }
            }
            DeleteTarget::BookmarkForever(id) => {
                let r = self.db.delete_bookmark_forever(id);
                if self.write(r).is_some() {
                    self.forget_undo();
                    self.notify("Deleted for good");
                }
            }
            DeleteTarget::FolderForever(id) => {
                self.backup_before(crate::backups::Reason::BeforeDeletingForever);
                let r = self.db.delete_folder_forever(id);
                if self.write(r).is_some() {
                    self.forget_undo();
                    self.notify("Deleted for good");
                }
            }
            DeleteTarget::CollectionForever(id) => {
                self.backup_before(crate::backups::Reason::BeforeDeletingForever);
                let r = self.db.delete_collection_forever(id);
                if self.write(r).is_some() {
                    self.forget_undo();
                    self.notify("Deleted for good");
                }
            }
            DeleteTarget::EmptyTrash => {
                let what = self.trash_contents().join(", ");
                self.backup_before(crate::backups::Reason::BeforeDeletingForever);
                let r = self.db.empty_trash();
                if self.write(r).is_some() {
                    self.forget_undo();
                    self.notify(format!("Trash emptied  ·  {what} deleted for good"));
                }
            }
        }
        true
    }

    // ---------------------------------------------------------------------
    // Toast
    // ---------------------------------------------------------------------

    /// Draws the message at the bottom of the window. Returns an Undo request if clicked.
    fn toast(&mut self, ctx: &egui::Context) -> Option<Action> {
        let now = ctx.input(|i| i.time);
        let bottom = if self.shows_selection_bar() { -84.0 } else { -24.0 };
        let t = self.toast.as_mut()?;
        if t.started == 0.0 {
            t.started = now;
        }
        let duration = if t.undo {
            8.0
        } else if t.error {
            6.0
        } else {
            2.5
        };
        if now - t.started > duration {
            self.toast = None;
            return None;
        }
        let (fg, bg) = if t.error {
            (theme::p().danger, theme::p().danger_bg)
        } else {
            (theme::p().inverse_text, theme::p().inverse_bg)
        };
        let message = t.message.clone();
        let has_undo = t.undo;

        let mut undo_clicked = false;
        let area = egui::Area::new(egui::Id::unique("toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, bottom))
            .interactable(has_undo)
            .show(ctx, |ui| {
                settings_ui::floating_frame(bg, 8).inner_margin(Margin::symmetric(16, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(message).size(13.5).color(fg))
                                .wrap_mode(egui::TextWrapMode::Extend),
                        );
                        if has_undo {
                            ui.add_space(10.0);
                            let undo = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Undo")
                                            .font(theme::semibold(13.5))
                                            .color(theme::p().inverse_link),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("Ctrl+Z")
                                .on_hover_cursor(CursorIcon::PointingHand);
                            undo_clicked = undo.clicked();
                        }
                    });
                });
            });
        // Keep the message up while the mouse is over it.
        if area.response.contains_pointer() {
            t.started = now - 1.0;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        undo_clicked.then_some(Action::Undo)
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.dialog.is_some() {
            return;
        }
        let typing = ctx.memory(|m| m.focused().is_some());
        // Asked before ctx.input: asking from inside it would wait forever for egui's own lock.
        let dragging = egui::DragAndDrop::has_any_payload(ctx);
        ctx.input(|i| {
            if i.modifiers.command && i.key_pressed(Key::F) {
                self.focus_search = true;
            }
            if i.modifiers.command && i.key_pressed(Key::L) && (self.vault.is_some() || self.inside.is_some()) {
                actions.push(Action::LockProtected);
            }
            if i.modifiers.command && i.key_pressed(Key::N) {
                actions.push(if i.modifiers.shift { Action::AddNote(None) } else { Action::AddBookmark });
            }
            if typing {
                return;
            }
            if i.modifiers.command && i.key_pressed(Key::A) {
                actions.push(Action::SelectAll);
            }
            if i.modifiers.command && i.key_pressed(Key::Z) {
                actions.push(if i.modifiers.shift { Action::Redo } else { Action::Undo });
            }
            if i.modifiers.command && i.key_pressed(Key::Y) {
                actions.push(Action::Redo);
            }
            if !i.modifiers.command && !i.modifiers.alt {
                for (key, step) in [
                    (Key::ArrowUp, Step::Up),
                    (Key::ArrowDown, Step::Down),
                    (Key::PageUp, Step::PageUp),
                    (Key::PageDown, Step::PageDown),
                    (Key::Home, Step::First),
                    (Key::End, Step::Last),
                    (Key::ArrowLeft, Step::Left),
                    (Key::ArrowRight, Step::Right),
                ] {
                    for _ in 0..i.num_presses(key) {
                        actions.push(Action::Step(step, i.modifiers.shift));
                    }
                }
            }
            if !self.selected.is_empty() {
                if i.key_pressed(Key::Escape) && !dragging {
                    self.selected.clear();
                }
                if i.key_pressed(Key::Delete) {
                    let ids = self.selected_in_order();
                    // In a collection, Delete takes them out of it; they stay saved.
                    actions.push(match self.shown_collection() {
                        Some(c) => Action::Collection(CollectionAction::Remove(c, ids)),
                        None => Action::TrashMany(ids),
                    });
                }
                if i.key_pressed(Key::Enter) {
                    actions.push(Action::OpenMany(self.selected_in_order()));
                }
                if i.key_pressed(Key::F2) && self.selected.len() == 1 {
                    actions.push(Action::EditBookmark(self.selected[0]));
                }
            }
        });
    }
}

impl eframe::App for BookmarkApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.draw(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.window_place = keep_window_place(storage, self.window_place.take());
    }

    fn persist_egui_memory(&self) -> bool {
        false // only the window's size and position are kept
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        theme::p().app_bg.to_normalized_gamma_f32()
    }
}

/// Where eframe keeps the window's size and position.
const WINDOW_KEY: &str = "window";

/// Called when eframe has just noted the window's place. Windows puts minimized windows at
/// -32000, with no size: then the place from before is kept. Returns the place to remember.
fn keep_window_place(storage: &mut dyn eframe::Storage, before: Option<String>) -> Option<String> {
    let place = storage.get_string(WINDOW_KEY);
    if !place.as_ref().is_some_and(|p| p.contains("-32000")) {
        return place;
    }
    match &before {
        Some(p) => storage.set_string(WINDOW_KEY, p.clone()),
        None => storage.remove_string(WINDOW_KEY),
    }
    before
}

impl BookmarkApp {
    /// Draws one frame and carries out what the user asked for.
    fn draw(&mut self, ui: &mut Ui) {
        if self.draw_protected(ui) {
            // The rest goes on in the background.
            self.poll(&ui.ctx().clone());
            return;
        }
        let ctx = ui.ctx().clone();
        let dark = match self.theme_choice {
            theme::ThemeChoice::System => ctx.system_theme() == Some(egui::Theme::Dark),
            theme::ThemeChoice::Light => false,
            theme::ThemeChoice::Dark => true,
        };
        if self.applied_dark != Some(dark) {
            theme::apply_style(&ctx, dark);
            self.applied_dark = Some(dark);
        }
        if self.applied_theme != Some(self.theme_choice) {
            // The title bar is drawn by Windows, which has to be told about a theme of the app's own.
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(match self.theme_choice {
                theme::ThemeChoice::System => egui::SystemTheme::SystemDefault,
                theme::ThemeChoice::Light => egui::SystemTheme::Light,
                theme::ThemeChoice::Dark => egui::SystemTheme::Dark,
            }));
            self.applied_theme = Some(self.theme_choice);
        }
        if std::mem::take(&mut self.leave_search)
            && let Some(id) = ctx.memory(|m| m.focused())
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        let mut actions = Vec::new();
        self.shortcuts(&ctx, &mut actions);
        self.poll(&ctx);

        egui::Panel::left("sidebar")
            .exact_size(250.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme::p().sidebar_bg)
                    .inner_margin(Margin { left: 10, right: 10, top: 18, bottom: 8 })
                    .stroke(Stroke::new(1.0, theme::p().border)),
            )
            .show(ui, |ui| self.sidebar(ui, &mut actions));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::p().app_bg).inner_margin(Margin {
                left: 28,
                right: 28,
                top: 20,
                bottom: 0,
            }))
            .show(ui, |ui| self.main_area(ui, &mut actions));

        self.selection_bar(&ctx, &mut actions);
        self.drag_badge(&ctx);

        for a in actions {
            self.apply(&ctx, a);
        }
        self.dialogs(&ctx);
        if let Some(what) = self.after_dialog.take() {
            self.move_in(&what);
        }
        if let Some(undo) = self.toast(&ctx) {
            self.apply(&ctx, undo);
        }
    }

    /// Takes in what happened in the background and in other programs.
    fn poll(&mut self, ctx: &egui::Context) {
        self.poll_checker(ctx);
        self.poll_icons(ctx);
        self.poll_pictures(ctx);
        self.check_outside_changes();
        self.poll_updates(ctx);
        self.poll_weekly_check(ctx);
        self.poll_offline(ctx);
        self.poll_page_words(ctx);
        self.poll_second_copy(ctx);
        if self.inside.is_none() {
            self.poll_look_back();
        }
    }
}

/// A row at the bottom of the sidebar. Returns whether it was clicked.
fn footer_row(ui: &mut Ui, icon: Icon, label: &str, tip: &str) -> bool {
    let row = NavItem {
        icon,
        label,
        count: None,
        selected: false,
        indent: -18.0,
        chevron: None,
        danger: false,
        drop_ok: false,
    };
    let row = widgets::nav_item(ui, row).row;
    if tip.is_empty() { row.clicked() } else { row.on_hover_text(tip).clicked() }
}

/// The app's icon, for the top of the sidebar.
fn load_logo(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let picture = image::load_from_memory(crate::ICON_PNG).ok()?;
    // Reduced here: letting the graphics card shrink it this much would look rough.
    let picture = picture.resize_exact(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
    let pixels = egui::ColorImage::from_rgba_unmultiplied([64, 64], &picture);
    Some(ctx.load_texture(
        "logo",
        pixels,
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    ))
}

/// Puts the keyboard in a text field with its suggested text selected, so typing replaces it.
fn focus_and_select(ui: &Ui, field: &egui::Response, text: &str) {
    field.request_focus();
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), field.id) {
        let range =
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), field.id);
    }
}

/// A dialog that scrolls if the window is too low for all of it.
fn scrolling(ui: &mut Ui, name: &str, dialog: impl FnOnce(&mut Ui) -> bool) -> bool {
    let height = (ui.ctx().content_rect().height() - 80.0).max(200.0);
    // Otherwise it would stay as low as the dialog was when it was first drawn.
    ui.set_max_height(height);
    ScrollArea::vertical().id_salt(name).max_height(height).show(ui, dialog).inner
}

/// See `BookmarkApp::row_state`.
struct RowState {
    resp: egui::Response,
    selected: bool,
    hovered: bool,
    being_dragged: bool,
    /// Something that can be dropped here is above it.
    over: bool,
    /// Dropping it puts it before (false) or after (true).
    zone: Option<bool>,
    /// Dropping it makes a folder with both.
    merge_hover: bool,
}

/// The buttons on a row or card, from right to left.
fn row_buttons(b: &Bookmark, in_collection: bool) -> Vec<(Icon, &'static str)> {
    let mut buttons = vec![(Icon::Pencil, "Edit  (F2)")];
    if b.is_note() {
        buttons.insert(0, (Icon::Trash, "Delete this note: moves it to the Trash"));
        if b.source().is_some() {
            buttons.push((Icon::External, "Open the page this is from"));
        }
    } else {
        buttons.push((Icon::External, "Open in browser"));
    }
    if in_collection {
        let tip = if b.is_note() {
            "Take out of this collection. The note is kept, under Notes."
        } else {
            "Take out of this collection. The bookmark is kept."
        };
        buttons.insert(0, (Icon::Cross, tip));
    }
    buttons
}

/// Badges for the reading list and the last link check, as (text, background, text colour).
fn status_pills(b: &Bookmark) -> Vec<(String, Color32, Color32)> {
    let mut pills = Vec::new();
    match b.read_state {
        ReadState::Unread => pills.push(("Read later".into(), theme::p().accent_bg, theme::p().accent_text)),
        ReadState::Read => pills.push(("Read".into(), theme::p().field_bg, theme::p().text_2)),
        ReadState::None => {}
    }
    match b.link_status {
        LinkStatus::Broken => pills.insert(0, ("Broken".into(), theme::p().danger_bg, theme::p().danger)),
        LinkStatus::Moved => pills.insert(0, ("Moved".into(), theme::p().warning_bg, theme::p().warning)),
        LinkStatus::Uncertain => pills.insert(0, ("Uncertain".into(), theme::p().field_bg, theme::p().text_2)),
        LinkStatus::Ok if b.original_url.is_some() => {
            pills.insert(0, ("Archived copy".into(), theme::p().success_bg, theme::p().success))
        }
        LinkStatus::Ok => pills.insert(0, ("\u{2713} Works".into(), theme::p().success_bg, theme::p().success)),
        LinkStatus::Unchecked => {}
    }
    pills
}

/// A heading in the list, such as a day, with how many there are below it.
fn paint_heading(ui: &Ui, pos: Pos2, text: &str, n: usize) {
    let text = widgets::text_galley(ui, text, theme::semibold(13.0), theme::p().text);
    let n = widgets::text_galley(ui, &count_label(n), FontId::proportional(12.5), theme::p().text_3);
    let next = pos + Vec2::new(text.size().x + 10.0, (text.size().y - n.size().y) / 2.0);
    ui.painter().galley(pos, text, theme::p().text);
    ui.painter().galley(next, n, theme::p().text_3);
}

/// "1 bookmark" / "12 bookmarks".
fn links_label(n: usize) -> String {
    if n == 1 { "1 link".to_string() } else { format!("{n} links") }
}

fn count_label(n: usize) -> String {
    if n == 1 { "1 bookmark".to_string() } else { format!("{n} bookmarks") }
}

/// "5 bookmarks", "2 notes", or "5 bookmarks and 2 notes".
fn count_items(bookmarks: usize, notes: usize) -> String {
    let n = if notes == 1 { "1 note".to_string() } else { format!("{notes} notes") };
    match (bookmarks, notes) {
        (b, 0) => count_label(b),
        (0, _) => n,
        (b, _) => format!("{} and {n}", count_label(b)),
    }
}

/// Says how many bookmarks and notes these are.
fn label_of<'a>(items: impl Iterator<Item = &'a Bookmark>) -> String {
    let (notes, links): (Vec<_>, Vec<_>) = items.partition(|b| b.is_note());
    count_items(links.len(), notes.len())
}

/// Shortens long titles for messages.
fn short(text: &str) -> String {
    if text.chars().count() > 40 {
        format!("{}…", text.chars().take(38).collect::<String>())
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod ui_tests;

#[cfg(test)]
mod recent_tests {
    use super::*;

    #[test]
    fn recent_periods_and_day_names() {
        let now = chrono::Local::now().timestamp();
        // Each longer period starts earlier, and "Today" starts at most a day ago.
        let starts: Vec<i64> = RecentPeriod::ALL.iter().map(|p| p.since()).collect();
        assert!(starts.windows(2).all(|w| w[0] > w[1]));
        assert!(now - starts[0] < 86_400 && now >= starts[0]);
        assert_eq!(RecentPeriod::from_key("month"), RecentPeriod::Month);
        assert_eq!(RecentPeriod::from_key("???"), RecentPeriod::Week);

        assert_eq!(day_label(now), "Today");
        let midday_yesterday = (chrono::Local::now().date_naive() - chrono::Days::new(1))
            .and_hms_opt(12, 0, 0)
            .and_then(|t| t.and_local_timezone(chrono::Local).earliest())
            .unwrap()
            .timestamp();
        assert_eq!(day_label(midday_yesterday), "Yesterday");
        assert!(day_label(now - 400 * 86_400).contains(", 20"), "older than a year shows the year");
    }
}
