//! Storage layer: a single SQLite file holding folders, bookmarks and tags.
//!
//! The UI keeps a full in-memory copy (`Library`) and reloads it after every
//! change. That keeps the code simple and is fast even for tens of thousands
//! of bookmarks.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::importer::{Node, Root};

pub type Id = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReadState {
    /// Not on the reading list.
    #[default]
    None,
    /// On the reading list, not read yet.
    Unread,
    /// On the reading list, already read.
    Read,
}

impl ReadState {
    fn from_i64(v: i64) -> Self {
        match v {
            1 => ReadState::Unread,
            2 => ReadState::Read,
            _ => ReadState::None,
        }
    }
    pub(crate) fn to_i64(self) -> i64 {
        match self {
            ReadState::None => 0,
            ReadState::Unread => 1,
            ReadState::Read => 2,
        }
    }
}

/// Result of the most recent link check (filled in by the link checker in a later phase).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Unchecked,
    Ok,
    Moved,
    Broken,
    Uncertain,
}

impl LinkStatus {
    pub(crate) fn to_i64(self) -> i64 {
        match self {
            LinkStatus::Unchecked => 0,
            LinkStatus::Ok => 1,
            LinkStatus::Moved => 2,
            LinkStatus::Broken => 3,
            LinkStatus::Uncertain => 4,
        }
    }

    /// Link problems worth showing (everything but OK and not checked).
    pub fn is_problem(self) -> bool {
        matches!(self, LinkStatus::Moved | LinkStatus::Broken | LinkStatus::Uncertain)
    }

    fn from_i64(v: i64) -> Self {
        match v {
            1 => LinkStatus::Ok,
            2 => LinkStatus::Moved,
            3 => LinkStatus::Broken,
            4 => LinkStatus::Uncertain,
            _ => LinkStatus::Unchecked,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub id: Id,
    pub parent_id: Option<Id>,
    pub name: String,
    /// When it was moved to the Trash (milliseconds), if it is there.
    pub deleted_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    pub id: Id,
    pub folder_id: Option<Id>,
    pub title: String,
    pub url: String,
    pub notes: String,
    pub read_state: ReadState,
    pub link_status: LinkStatus,
    pub added_at: i64,
    /// Place in the folder's custom order (lower comes first).
    pub position: i64,
    pub tag_ids: Vec<Id>,
    /// When it was moved to the Trash (milliseconds), if it is there.
    pub deleted_at: Option<i64>,
    /// Link check: when (unix seconds), what happened, and where a moved link now leads.
    pub last_checked: Option<i64>,
    pub check_detail: Option<String>,
    pub final_url: Option<String>,
    /// For a bookmark switched to the Wayback Machine's copy: the address it had before.
    pub original_url: Option<String>,
    /// Bookmarks and notes the user connected this one to (it goes both ways). Includes those that
    /// are in the Trash now.
    pub connected: Vec<Id>,
    /// When the user last chose to keep it in Look back (unix seconds; see `lookback.rs`).
    pub looked_at: Option<i64>,
}

impl Bookmark {
    /// A note: a thought of its own, kept like a bookmark but without an address.
    pub fn is_note(&self) -> bool {
        self.url.is_empty()
    }

    /// What to call it: the title, or for a note without one, how its text starts.
    pub fn name(&self) -> &str {
        if !self.title.is_empty() || !self.is_note() {
            return &self.title;
        }
        self.notes.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("Empty note")
    }

    /// For a note with the address of a web page as its last line (as quotes saved from the
    /// browser have): that address.
    pub fn source(&self) -> Option<&str> {
        let last = self.notes.trim_end().lines().next_back()?.trim();
        let lower = last.to_ascii_lowercase();
        let web = lower.starts_with("http://") || lower.starts_with("https://");
        (self.is_note() && web && !last.contains(char::is_whitespace)).then_some(last)
    }

    /// A note's text without the address at the end, unless that is all there is.
    pub fn text_without_source(&self) -> &str {
        let text = self.source().and_then(|s| self.notes.trim_end().strip_suffix(s)).map(str::trim_end);
        text.filter(|t| !t.is_empty()).unwrap_or(&self.notes)
    }

    /// The website this is about (for a copy in the Wayback Machine, the original one).
    pub fn domain(&self) -> String {
        domain_of(self.original_url.as_deref().unwrap_or(&self.url))
    }

    /// Whether `url` is this bookmark's page, now or before it was switched to an archived copy.
    pub fn is_page(&self, url: &str) -> bool {
        // The same page with and without tracking codes, too: cleaning up an address keeps its offline copy.
        self.url == url
            || self.original_url.as_deref() == Some(url)
            || crate::cleanurl::clean(&self.url) == crate::cleanurl::clean(url)
    }
}

/// A page kept for reading offline (see `offline.rs`).
#[derive(Clone, Debug)]
pub struct OfflineCopy {
    /// The address it was saved from.
    pub url: String,
    pub saved_at: i64,
    /// File name in the "Offline copies" folder. None: it couldn't be saved.
    pub file: Option<String>,
    pub error: Option<String>,
    pub bytes: i64,
    /// Asked for by hand, so it is kept even when the bookmark leaves the reading list.
    pub manual: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub id: Id,
    pub name: String,
    /// Index into the theme's tag colours (`theme::tag_colors`).
    pub color: usize,
}

/// A search kept under a name, to run again with a click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSearch {
    pub id: Id,
    pub name: String,
    /// What was typed in the search box.
    pub query: String,
}

/// A page put together by hand about one subject: bookmarks and notes, in the user's own order.
/// They stay in their folders, and can be in several collections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collection {
    pub id: Id,
    pub name: String,
    /// What it is for, in the user's words.
    pub about: String,
    /// Index into the theme's tag colours.
    pub color: usize,
    /// Everything in it, in order. Includes what is in the Trash now, so it comes back in its place.
    pub items: Vec<CollectionItem>,
    /// What isn't suggested for it: the user said no, or took it out. By id.
    pub declined: Vec<Id>,
    /// When it was moved to the Trash (milliseconds), if it is there.
    pub deleted_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollectionItem {
    /// None: a heading.
    pub bookmark: Option<Id>,
    /// The heading, or what the user wrote about the bookmark in this collection.
    pub text: String,
}

impl Collection {
    pub fn contains(&self, id: Id) -> bool {
        self.items.iter().any(|i| i.bookmark == Some(id))
    }
}

/// Everything the UI needs, loaded in one go.
#[derive(Default)]
pub struct Library {
    /// Folders and bookmarks in use (not in the Trash).
    pub folders: Vec<Folder>,
    pub bookmarks: Vec<Bookmark>,
    /// Notes in use. Kept apart, so nothing that is about links comes across them.
    pub notes: Vec<Bookmark>,
    pub collections: Vec<Collection>,
    pub tags: Vec<Tag>,
    pub searches: Vec<SavedSearch>,
    /// Everything in the Trash (notes are among the bookmarks).
    pub trash_folders: Vec<Folder>,
    pub trash_bookmarks: Vec<Bookmark>,
    pub trash_collections: Vec<Collection>,
    /// Where each bookmark and note is in `items()`, so finding one doesn't search the whole list.
    index: HashMap<Id, usize>,
}

impl Library {
    pub fn folder(&self, id: Id) -> Option<&Folder> {
        self.folders.iter().find(|f| f.id == id)
    }
    pub fn tag(&self, id: Id) -> Option<&Tag> {
        self.tags.iter().find(|t| t.id == id)
    }
    /// A bookmark or note in use.
    pub fn bookmark(&self, id: Id) -> Option<&Bookmark> {
        let i = *self.index.get(&id)?;
        self.bookmarks.get(i).or_else(|| self.notes.get(i - self.bookmarks.len()))
    }
    /// Bookmarks and notes.
    pub fn items(&self) -> impl Iterator<Item = &Bookmark> {
        self.bookmarks.iter().chain(&self.notes)
    }
    pub fn collection(&self, id: Id) -> Option<&Collection> {
        self.collections.iter().find(|c| c.id == id)
    }
    /// The bookmarks and notes in a collection that aren't in the Trash, in its order.
    pub fn in_collection<'a>(&'a self, c: &'a Collection) -> impl Iterator<Item = &'a Bookmark> {
        c.items.iter().filter_map(|i| self.bookmark(i.bookmark?))
    }

    /// Child folders of `parent` (None = top level), sorted by name.
    pub fn children(&self, parent: Option<Id>) -> Vec<&Folder> {
        let mut v: Vec<&Folder> = self.folders.iter().filter(|f| f.parent_id == parent).collect();
        v.sort_by_key(|f| f.name.to_lowercase());
        v
    }

    /// `id` plus every folder nested under it.
    pub fn descendants(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i];
            out.extend(self.folders.iter().filter(|f| f.parent_id == Some(cur)).map(|f| f.id));
            i += 1;
        }
        out
    }

    /// Folder tree flattened depth-first, with nesting depth. Used for pickers.
    pub fn folder_tree(&self) -> Vec<(usize, &Folder)> {
        fn walk<'a>(lib: &'a Library, parent: Option<Id>, depth: usize, out: &mut Vec<(usize, &'a Folder)>) {
            for f in lib.children(parent) {
                out.push((depth, f));
                walk(lib, Some(f.id), depth + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(self, None, 0, &mut out);
        out
    }

    /// "Gaming / Rust gamedev" style path.
    pub fn folder_path(&self, id: Id) -> String {
        let mut parts = Vec::new();
        let mut cur = self.folder_any(id);
        while let Some(f) = cur {
            parts.push(f.name.as_str());
            cur = f.parent_id.and_then(|p| self.folder_any(p));
        }
        parts.reverse();
        parts.join(" / ")
    }

    /// A folder, whether in use or in the Trash.
    pub fn folder_any(&self, id: Id) -> Option<&Folder> {
        self.folder(id).or_else(|| self.trash_folders.iter().find(|f| f.id == id))
    }

    /// Folders shown in the Trash: those deleted on their own, not as part of a parent folder.
    pub fn trash_top_folders(&self) -> Vec<&Folder> {
        let mut v: Vec<&Folder> = self
            .trash_folders
            .iter()
            .filter(|f| {
                let parent = f.parent_id.and_then(|p| self.trash_folders.iter().find(|t| t.id == p));
                parent.is_none_or(|p| p.deleted_at != f.deleted_at)
            })
            .collect();
        v.sort_by_key(|f| std::cmp::Reverse(f.deleted_at));
        v
    }

    /// Bookmarks shown in the Trash on their own (not inside a deleted folder shown above them).
    pub fn trash_loose_bookmarks(&self) -> Vec<&Bookmark> {
        let mut v: Vec<&Bookmark> = self
            .trash_bookmarks
            .iter()
            .filter(|b| {
                let folder = b.folder_id.and_then(|f| self.trash_folders.iter().find(|t| t.id == f));
                folder.is_none_or(|f| f.deleted_at != b.deleted_at)
            })
            .collect();
        v.sort_by_key(|b| (std::cmp::Reverse(b.deleted_at), b.id));
        v
    }

    /// Number of bookmarks and notes deleted together with a deleted folder.
    pub fn trash_folder_count(&self, id: Id) -> usize {
        self.trash_folder_items(id).len()
    }

    /// The bookmarks and notes deleted together with a deleted folder (including its subfolders).
    pub fn trash_folder_items(&self, id: Id) -> Vec<&Bookmark> {
        let Some(top) = self.trash_folders.iter().find(|f| f.id == id) else { return Vec::new() };
        let mut ids = vec![id];
        let mut i = 0;
        while i < ids.len() {
            let cur = ids[i];
            ids.extend(
                self.trash_folders
                    .iter()
                    .filter(|f| f.parent_id == Some(cur) && f.deleted_at == top.deleted_at)
                    .map(|f| f.id),
            );
            i += 1;
        }
        self.trash_bookmarks
            .iter()
            .filter(|b| b.deleted_at == top.deleted_at && b.folder_id.is_some_and(|f| ids.contains(&f)))
            .collect()
    }

    /// Bookmarks whose link is saved more than once, grouped by normalized link.
    pub fn duplicate_groups(&self) -> HashMap<String, Vec<Id>> {
        let mut groups: HashMap<String, Vec<Id>> = HashMap::new();
        for b in &self.bookmarks {
            groups.entry(url_key(&b.url)).or_default().push(b.id);
        }
        groups.retain(|_, ids| ids.len() > 1);
        groups
    }

    /// For cleaning up duplicates: in each group, the copy to keep and the others. Kept is one
    /// that is in a folder, whose link isn't broken, and that was saved first.
    pub fn copies_to_merge(&self) -> Vec<(Id, Vec<Id>)> {
        self.duplicate_groups()
            .into_values()
            .filter_map(|ids| {
                let copies = ids.iter().filter_map(|id| self.bookmark(*id));
                let keep = copies
                    .min_by_key(|b| (b.folder_id.is_none(), b.link_status == LinkStatus::Broken, b.added_at, b.id))?
                    .id;
                Some((keep, ids.into_iter().filter(|id| *id != keep).collect()))
            })
            .collect()
    }

    /// The other saved copies of this bookmark's page.
    pub fn other_copies(&self, id: Id) -> Vec<Id> {
        let Some(key) = self.bookmark(id).map(|b| url_key(&b.url)) else { return Vec::new() };
        self.bookmarks.iter().filter(|b| b.id != id && url_key(&b.url) == key).map(|b| b.id).collect()
    }

    /// Number of bookmarks and notes in each folder, including nested subfolders.
    pub fn folder_counts(&self) -> HashMap<Id, usize> {
        let mut direct: HashMap<Id, usize> = HashMap::new();
        for b in self.items() {
            if let Some(f) = b.folder_id {
                *direct.entry(f).or_default() += 1;
            }
        }
        self.folders
            .iter()
            .map(|f| (f.id, self.descendants(f.id).iter().map(|d| direct.get(d).copied().unwrap_or(0)).sum()))
            .collect()
    }
}

pub struct Db {
    pub(crate) conn: Connection,
    path: PathBuf,
    /// Last Trash batch id handed out, so two deletes never share one.
    last_batch: i64,
}

/// What a move to the Trash did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trashed {
    /// Bookmarks that went to the Trash.
    pub bookmarks: usize,
    /// Bookmarks moved out of a deleted folder ("keep bookmarks") to Unsorted.
    pub kept: usize,
}

/// Fields the user can edit on a bookmark.
pub struct BookmarkInput {
    pub folder_id: Option<Id>,
    pub title: String,
    pub url: String,
    pub notes: String,
    pub read_state: ReadState,
    pub tag_ids: Vec<Id>,
}

/// Creates the tables in a new database, or upgrades an older one. Returns true if it was new.
fn migrate(conn: &Connection) -> rusqlite::Result<bool> {
    let mut version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let fresh = version == 0;
    if fresh {
        conn.execute_batch(
            "CREATE TABLE folders (
                id        INTEGER PRIMARY KEY,
                parent_id INTEGER REFERENCES folders(id) ON DELETE CASCADE,
                name      TEXT NOT NULL,
                position  INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE bookmarks (
                id           INTEGER PRIMARY KEY,
                folder_id    INTEGER REFERENCES folders(id) ON DELETE SET NULL,
                title        TEXT NOT NULL,
                url          TEXT NOT NULL,
                notes        TEXT NOT NULL DEFAULT '',
                read_state   INTEGER NOT NULL DEFAULT 0,
                link_status  INTEGER NOT NULL DEFAULT 0,
                last_checked INTEGER,
                added_at     INTEGER NOT NULL,
                position     INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE tags (
                id    INTEGER PRIMARY KEY,
                name  TEXT NOT NULL UNIQUE COLLATE NOCASE,
                color INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE bookmark_tags (
                bookmark_id INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
                tag_id      INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                PRIMARY KEY (bookmark_id, tag_id)
            );
            CREATE INDEX idx_bookmarks_folder ON bookmarks(folder_id);
            CREATE INDEX idx_folders_parent ON folders(parent_id);",
        )?;
        conn.pragma_update(None, "user_version", 1)?;
        version = 1;
    }
    if version < 2 {
        // Version 2 (app 0.4) adds the Trash.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE bookmarks ADD COLUMN deleted_at INTEGER;
             ALTER TABLE folders ADD COLUMN deleted_at INTEGER;
             PRAGMA user_version = 2;
             COMMIT;",
        )?;
        version = 2;
    }
    if version < 3 {
        // Version 3 (app 0.6) keeps the details of link checks.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE bookmarks ADD COLUMN check_code INTEGER;
             ALTER TABLE bookmarks ADD COLUMN check_detail TEXT;
             ALTER TABLE bookmarks ADD COLUMN final_url TEXT;
             PRAGMA user_version = 3;
             COMMIT;",
        )?;
        version = 3;
    }
    if version < 4 {
        // Version 4 (app 0.7) adds app settings, such as the theme.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             PRAGMA user_version = 4;
             COMMIT;",
        )?;
        version = 4;
    }
    if version < 5 {
        // Version 5 (app 0.8) stores website icons, one per domain.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE favicons (domain TEXT PRIMARY KEY, png BLOB, fetched_at INTEGER NOT NULL);
             PRAGMA user_version = 5;
             COMMIT;",
        )?;
        version = 5;
    }
    if version < 6 {
        // Version 6 (app 0.11) adds rescued links and offline copies.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE bookmarks ADD COLUMN original_url TEXT;
             CREATE TABLE offline (
                bookmark_id INTEGER PRIMARY KEY REFERENCES bookmarks(id) ON DELETE CASCADE,
                url         TEXT NOT NULL,
                saved_at    INTEGER NOT NULL,
                file        TEXT,
                error       TEXT,
                bytes       INTEGER NOT NULL DEFAULT 0,
                manual      INTEGER NOT NULL DEFAULT 0
             );
             PRAGMA user_version = 6;
             COMMIT;",
        )?;
        version = 6;
    }
    if version < 7 {
        // Version 7 (app 0.13) adds saved searches.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE searches (id INTEGER PRIMARY KEY, name TEXT NOT NULL, query TEXT NOT NULL);
             PRAGMA user_version = 7;
             COMMIT;",
        )?;
        version = 7;
    }
    if version < 8 {
        // Version 8 (app 0.14) adds collections. Notes are bookmarks without an address.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE collections (
                id         INTEGER PRIMARY KEY,
                name       TEXT NOT NULL,
                about      TEXT NOT NULL DEFAULT '',
                color      INTEGER NOT NULL DEFAULT 0,
                deleted_at INTEGER
             );
             -- Without a bookmark it is a heading.
             CREATE TABLE collection_items (
                collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
                position      INTEGER NOT NULL,
                bookmark_id   INTEGER REFERENCES bookmarks(id) ON DELETE CASCADE,
                text          TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (collection_id, position)
             );
             CREATE INDEX idx_collection_items_bookmark ON collection_items(bookmark_id);
             PRAGMA user_version = 8;
             COMMIT;",
        )?;
        version = 8;
    }
    if version < 9 {
        // Version 9 (app 0.16) adds connections between bookmarks and notes. Each is there once,
        // with the lower id first.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE connections (
                a INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
                b INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
                PRIMARY KEY (a, b),
                CHECK (a < b)
             );
             CREATE INDEX idx_connections_b ON connections(b);
             PRAGMA user_version = 9;
             COMMIT;",
        )?;
        version = 9;
    }
    if version < 10 {
        // Version 10 (app 0.17) adds the protected folder (see `vault.rs`): one row, encrypted.
        conn.execute_batch(
            "BEGIN;
             CREATE TABLE vault (
                id       INTEGER PRIMARY KEY CHECK (id = 1),
                name     TEXT NOT NULL,
                revision INTEGER NOT NULL,
                -- Its key, encrypted with the PIN and with the recovery code.
                pin      TEXT NOT NULL,
                code     TEXT NOT NULL,
                data     BLOB NOT NULL,
                -- Wrong PINs since the last right one, and when the latest was tried.
                wrong    INTEGER NOT NULL DEFAULT 0,
                wrong_at INTEGER NOT NULL DEFAULT 0
             );
             PRAGMA user_version = 10;
             COMMIT;",
        )?;
        version = 10;
    }
    if version < 11 {
        // Version 11 (app 0.18) adds Look back, and suggestions for collections.
        conn.execute_batch(
            "BEGIN;
             ALTER TABLE bookmarks ADD COLUMN looked_at INTEGER;
             CREATE TABLE collection_declined (
                collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
                bookmark_id   INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
                PRIMARY KEY (collection_id, bookmark_id)
             );
             CREATE INDEX idx_collection_declined_bookmark ON collection_declined(bookmark_id);
             PRAGMA user_version = 11;
             COMMIT;",
        )?;
    }
    Ok(fresh)
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Brings back `folder` and every folder above it that is in the Trash.
fn restore_ancestors(tx: &Transaction, mut folder: Option<Id>) -> rusqlite::Result<()> {
    while let Some(id) = folder {
        tx.execute("UPDATE folders SET deleted_at = NULL WHERE id = ?1", [id])?;
        folder = tx.query_row("SELECT parent_id FROM folders WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
    }
    Ok(())
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Db {
    /// Opens (or creates) the database. Returns `true` as the second value when it was just created.
    pub fn open(path: &Path) -> rusqlite::Result<(Self, bool)> {
        let conn = Connection::open(path)?;
        // The browser helper can write at the same time as the app: wait for each other.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        // What is deleted is overwritten, so nothing of what moved to the protected folder is left.
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA secure_delete = ON;")?;
        let fresh = migrate(&conn)?;
        Ok((Db { conn, path: path.to_path_buf(), last_batch: 0 }, fresh))
    }

    /// A database that is only in memory, for the protected folder: empty, or with what `bytes`
    /// returned. It has no path.
    pub(crate) fn in_memory(bytes: Option<&[u8]>) -> rusqlite::Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        if let Some(b) = bytes {
            conn.deserialize_read_exact(rusqlite::MAIN_DB, b, b.len(), false)?;
        }
        // Without this, SQLite could put parts of it in temporary files.
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY;")?;
        migrate(&conn)?;
        Ok(Db { conn, path: PathBuf::new(), last_batch: 0 })
    }

    /// The whole database as it would be in a file.
    pub(crate) fn bytes(&mut self) -> Result<Vec<u8>, String> {
        self.conn.serialize(rusqlite::MAIN_DB).map(|d| d.to_vec()).map_err(|e| format!("Could not save: {e}"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Changes whenever another program (the browser helper) has changed the database.
    pub fn data_version(&self) -> i64 {
        self.conn.query_row("PRAGMA data_version", [], |r| r.get(0)).unwrap_or(0)
    }

    pub fn load(&self) -> rusqlite::Result<Library> {
        let folders = self
            .conn
            .prepare("SELECT id, parent_id, name, deleted_at FROM folders")?
            .query_map([], |r| {
                Ok(Folder { id: r.get(0)?, parent_id: r.get(1)?, name: r.get(2)?, deleted_at: r.get(3)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let (trash_folders, folders): (Vec<Folder>, Vec<Folder>) =
            folders.into_iter().partition(|f| f.deleted_at.is_some());

        let tags = self
            .conn
            .prepare("SELECT id, name, color FROM tags ORDER BY name COLLATE NOCASE")?
            .query_map([], |r| Ok(Tag { id: r.get(0)?, name: r.get(1)?, color: r.get::<_, i64>(2)? as usize }))?
            .collect::<Result<Vec<_>, _>>()?;

        let mut searches = self
            .conn
            .prepare("SELECT id, name, query FROM searches")?
            .query_map([], |r| Ok(SavedSearch { id: r.get(0)?, name: r.get(1)?, query: r.get(2)? }))?
            .collect::<Result<Vec<_>, _>>()?;
        searches.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id));

        let mut tag_map: HashMap<Id, Vec<Id>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT bookmark_id, tag_id FROM bookmark_tags")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, Id>(0)?, r.get::<_, Id>(1)?)))?;
            for row in rows {
                let (b, t) = row?;
                tag_map.entry(b).or_default().push(t);
            }
        }

        let mut connected: HashMap<Id, Vec<Id>> = HashMap::new();
        {
            let mut stmt = self.conn.prepare("SELECT a, b FROM connections ORDER BY a, b")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, Id>(0)?, r.get::<_, Id>(1)?)))?;
            for row in rows {
                let (a, b) = row?;
                connected.entry(a).or_default().push(b);
                connected.entry(b).or_default().push(a);
            }
            // Always in the same order, so that comparing two libraries finds only real changes.
            connected.values_mut().for_each(|ids| ids.sort_unstable());
        }

        let bookmarks = self
            .conn
            .prepare(
                "SELECT id, folder_id, title, url, notes, read_state, link_status, added_at, deleted_at,
                        last_checked, check_detail, final_url, position, original_url, looked_at
                 FROM bookmarks",
            )?
            .query_map([], |r| {
                let id: Id = r.get(0)?;
                Ok(Bookmark {
                    id,
                    folder_id: r.get(1)?,
                    title: r.get(2)?,
                    url: r.get(3)?,
                    notes: r.get(4)?,
                    read_state: ReadState::from_i64(r.get(5)?),
                    link_status: LinkStatus::from_i64(r.get(6)?),
                    added_at: r.get(7)?,
                    tag_ids: Vec::new(),
                    deleted_at: r.get(8)?,
                    last_checked: r.get(9)?,
                    check_detail: r.get(10)?,
                    final_url: r.get(11)?,
                    position: r.get(12)?,
                    original_url: r.get(13)?,
                    connected: Vec::new(),
                    looked_at: r.get(14)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(|mut b| {
                b.tag_ids = tag_map.remove(&b.id).unwrap_or_default();
                b.connected = connected.remove(&b.id).unwrap_or_default();
                b
            })
            .collect::<Vec<Bookmark>>();

        let (trash_bookmarks, in_use): (Vec<Bookmark>, Vec<Bookmark>) =
            bookmarks.into_iter().partition(|b: &Bookmark| b.deleted_at.is_some());
        let (notes, bookmarks): (Vec<Bookmark>, Vec<Bookmark>) = in_use.into_iter().partition(Bookmark::is_note);
        let index = bookmarks.iter().chain(&notes).enumerate().map(|(i, b)| (b.id, i)).collect();
        let (trash_collections, collections) =
            self.load_collections()?.into_iter().partition(|c| c.deleted_at.is_some());
        Ok(Library {
            folders,
            bookmarks,
            notes,
            collections,
            tags,
            searches,
            trash_folders,
            trash_bookmarks,
            trash_collections,
            index,
        })
    }

    /// All collections, by name.
    fn load_collections(&self) -> rusqlite::Result<Vec<Collection>> {
        let mut items: HashMap<Id, Vec<CollectionItem>> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT collection_id, bookmark_id, text FROM collection_items ORDER BY collection_id, position",
        )?;
        let rows =
            stmt.query_map([], |r| Ok((r.get::<_, Id>(0)?, CollectionItem { bookmark: r.get(1)?, text: r.get(2)? })))?;
        for row in rows {
            let (id, item) = row?;
            items.entry(id).or_default().push(item);
        }
        let mut declined: HashMap<Id, Vec<Id>> = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT collection_id, bookmark_id FROM collection_declined ORDER BY collection_id, bookmark_id",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, Id>(0)?, r.get::<_, Id>(1)?)))? {
            let (id, bookmark) = row?;
            declined.entry(id).or_default().push(bookmark);
        }
        let mut list = self
            .conn
            .prepare("SELECT id, name, about, color, deleted_at FROM collections")?
            .query_map([], |r| {
                let id = r.get(0)?;
                Ok(Collection {
                    id,
                    name: r.get(1)?,
                    about: r.get(2)?,
                    color: r.get::<_, i64>(3)? as usize,
                    items: items.remove(&id).unwrap_or_default(),
                    declined: declined.remove(&id).unwrap_or_default(),
                    deleted_at: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        list.sort_by_cached_key(|c| (c.name.to_lowercase(), c.id));
        Ok(list)
    }

    // ---- bookmarks ------------------------------------------------------

    pub fn add_bookmark(&mut self, b: &BookmarkInput) -> rusqlite::Result<Id> {
        let tx = self.conn.transaction()?;
        let position = next_position(&tx, b.folder_id)?;
        tx.execute(
            "INSERT INTO bookmarks (folder_id, title, url, notes, read_state, added_at, position)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![b.folder_id, b.title, b.url, b.notes, b.read_state.to_i64(), now(), position],
        )?;
        let id = tx.last_insert_rowid();
        for t in &b.tag_ids {
            tx.execute("INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) VALUES (?1, ?2)", params![id, t])?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn update_bookmark(&mut self, id: Id, b: &BookmarkInput) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        // A changed URL means the old link-check result no longer applies.
        let old_url: Option<String> =
            tx.query_row("SELECT url FROM bookmarks WHERE id = ?1", [id], |r| r.get(0)).optional()?;
        let reset_status = old_url.as_deref() != Some(b.url.as_str());
        // Moved to another folder: goes to the end of that folder's custom order.
        let old_folder: Option<Id> =
            tx.query_row("SELECT folder_id FROM bookmarks WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        if old_folder != b.folder_id {
            let position = next_position(&tx, b.folder_id)?;
            tx.execute("UPDATE bookmarks SET position = ?1 WHERE id = ?2", params![position, id])?;
        }
        tx.execute(
            "UPDATE bookmarks SET folder_id = ?1, title = ?2, url = ?3, notes = ?4, read_state = ?5,
                 link_status = CASE WHEN ?6 THEN 0 ELSE link_status END,
                 check_detail = CASE WHEN ?6 THEN NULL ELSE check_detail END,
                 final_url = CASE WHEN ?6 THEN NULL ELSE final_url END,
                 original_url = CASE WHEN ?6 THEN NULL ELSE original_url END
             WHERE id = ?7",
            params![b.folder_id, b.title, b.url, b.notes, b.read_state.to_i64(), reset_status, id],
        )?;
        tx.execute("DELETE FROM bookmark_tags WHERE bookmark_id = ?1", [id])?;
        for t in &b.tag_ids {
            tx.execute("INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) VALUES (?1, ?2)", params![id, t])?;
        }
        tx.commit()
    }

    /// Deletes a bookmark for good (used from the Trash).
    pub fn delete_bookmark_forever(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM bookmarks WHERE id = ?1", [id]).map(|_| ())
    }

    /// Moves bookmarks to the end of another folder (keeping their order).
    pub fn move_bookmarks(&mut self, ids: &[Id], folder: Option<Id>) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        let start = next_position(&tx, folder)?;
        for (position, id) in (start..).zip(ids) {
            tx.execute(
                "UPDATE bookmarks SET folder_id = ?1, position = ?2 WHERE id = ?3",
                params![folder, position, id],
            )?;
        }
        tx.commit()
    }

    /// Puts `ids` in `folder`, in exactly this order (the folder's custom order).
    pub fn set_order(&mut self, folder: Option<Id>, ids: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for (i, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE bookmarks SET folder_id = ?1, position = ?2 WHERE id = ?3",
                params![folder, i as i64, id],
            )?;
        }
        tx.commit()
    }

    pub fn set_read_state(&mut self, ids: &[Id], state: ReadState) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute("UPDATE bookmarks SET read_state = ?1 WHERE id = ?2", params![state.to_i64(), id])?;
        }
        tx.commit()
    }

    /// Adds a tag to several bookmarks. Returns how many didn't have it yet.
    pub fn add_tag_to(&mut self, ids: &[Id], tag: Id) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute(
                "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) VALUES (?1, ?2)",
                params![id, tag],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Takes a tag off several bookmarks. Returns how many had it.
    pub fn remove_tag_from(&mut self, ids: &[Id], tag: Id) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute("DELETE FROM bookmark_tags WHERE bookmark_id = ?1 AND tag_id = ?2", [id, &tag])?;
        }
        tx.commit()?;
        Ok(n)
    }

    // ---- folders --------------------------------------------------------

    pub fn add_folder(&self, parent: Option<Id>, name: &str) -> rusqlite::Result<Id> {
        self.conn.execute("INSERT INTO folders (parent_id, name) VALUES (?1, ?2)", params![parent, name])?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Creates a folder holding these (title, address) pages, in this order.
    pub fn add_folder_of_pages(
        &mut self,
        parent: Option<Id>,
        name: &str,
        pages: &[(String, String)],
        read_state: ReadState,
    ) -> rusqlite::Result<Id> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO folders (parent_id, name) VALUES (?1, ?2)", params![parent, name])?;
        let folder = tx.last_insert_rowid();
        for (i, (title, url)) in pages.iter().enumerate() {
            tx.execute(
                "INSERT INTO bookmarks (folder_id, title, url, notes, read_state, added_at, position)
                 VALUES (?1, ?2, ?3, '', ?4, ?5, ?6)",
                params![folder, title, url, read_state.to_i64(), now(), i as i64],
            )?;
        }
        tx.commit()?;
        Ok(folder)
    }

    pub fn rename_folder(&self, id: Id, name: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE folders SET name = ?1 WHERE id = ?2", params![name, id]).map(|_| ())
    }

    /// Moves a folder under another one (or to the top level). The caller makes sure it isn't
    /// moved into itself or one of its own subfolders.
    pub fn move_folder(&self, id: Id, parent: Option<Id>) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE folders SET parent_id = ?1 WHERE id = ?2", params![parent, id]).map(|_| ())
    }

    /// Creates a folder and moves the given bookmarks into it. Returns the new folder's id.
    pub fn new_folder_with(&mut self, parent: Option<Id>, name: &str, ids: &[Id]) -> rusqlite::Result<Id> {
        let tx = self.conn.transaction()?;
        tx.execute("INSERT INTO folders (parent_id, name) VALUES (?1, ?2)", params![parent, name])?;
        let folder = tx.last_insert_rowid();
        for (i, id) in ids.iter().enumerate() {
            tx.execute(
                "UPDATE bookmarks SET folder_id = ?1, position = ?2 WHERE id = ?3",
                params![folder, i as i64, id],
            )?;
        }
        tx.commit()?;
        Ok(folder)
    }

    // ---- backups --------------------------------------------------------

    /// Writes a complete, compact copy of the database to `target` (which must not exist yet).
    pub fn backup_to(&self, target: &Path) -> rusqlite::Result<()> {
        self.conn.execute("VACUUM INTO ?1", [target.to_string_lossy()]).map(|_| ())
    }

    /// Replaces everything with the contents of a backup file, then upgrades it if it was made
    /// by an older version of the app. A backup from before there was a protected folder doesn't
    /// take it away.
    pub fn restore_from(&mut self, source: &Path) -> rusqlite::Result<()> {
        const VAULT: &str = "id, name, revision, pin, code, data, wrong, wrong_at";
        let vault: Option<Vec<rusqlite::types::Value>> = self
            .conn
            .query_row(&format!("SELECT {VAULT} FROM vault"), [], |r| (0..8).map(|i| r.get(i)).collect())
            .optional()?;
        self.conn.restore(rusqlite::MAIN_DB, source, None::<fn(rusqlite::backup::Progress)>)?;
        self.conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        migrate(&self.conn)?;
        if let Some(vault) = vault {
            self.conn.execute(
                &format!("INSERT OR IGNORE INTO vault ({VAULT}) VALUES (?, ?, ?, ?, ?, ?, ?, ?)"),
                rusqlite::params_from_iter(vault),
            )?;
        }
        Ok(())
    }

    // ---- website icons --------------------------------------------------

    /// Stored icons: domain → PNG (None: the site has no usable icon). Failures older than a
    /// week are left out so they are tried again.
    pub fn favicons(&self) -> rusqlite::Result<HashMap<String, Option<Vec<u8>>>> {
        let week_ago = now() - 7 * 24 * 3600;
        let mut stmt =
            self.conn.prepare("SELECT domain, png FROM favicons WHERE png IS NOT NULL OR fetched_at > ?1")?;
        let rows = stmt.query_map([week_ago], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<Vec<u8>>>(1)?)))?;
        rows.collect()
    }

    pub fn save_favicons(&mut self, icons: &[(String, Option<Vec<u8>>)]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for (domain, png) in icons {
            tx.execute(
                "INSERT INTO favicons (domain, png, fetched_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(domain) DO UPDATE SET png = ?2, fetched_at = ?3",
                params![domain, png, now()],
            )?;
        }
        tx.commit()
    }

    pub fn clear_favicons(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM favicons", []).map(|_| ())
    }

    // ---- settings -------------------------------------------------------

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional().ok().flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn
            .execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                [key, value],
            )
            .map(|_| ())
    }

    // ---- link checks ----------------------------------------------------

    pub fn save_link_results(&mut self, results: &[crate::linkcheck::CheckResult]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        let checked = now();
        for r in results {
            tx.execute(
                "UPDATE bookmarks SET link_status = ?1, check_code = ?2, check_detail = ?3, final_url = ?4,
                     last_checked = ?5
                 WHERE id = ?6",
                params![r.status.to_i64(), r.code, r.detail, r.final_url, checked, r.id],
            )?;
        }
        tx.commit()
    }

    /// For moved links: replaces the saved address with the new one. Returns how many changed.
    pub fn use_new_addresses(&mut self, ids: &[Id]) -> rusqlite::Result<usize> {
        let clean = self.cleans_links();
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for id in ids {
            let new: Option<String> = tx
                .query_row("SELECT final_url FROM bookmarks WHERE id = ?1 AND link_status = 2", [id], |r| r.get(0))
                .optional()?
                .flatten();
            let Some(new) = new else { continue };
            let new = if clean { crate::cleanurl::clean(&new) } else { new };
            n += tx.execute(
                "UPDATE bookmarks SET url = ?2, final_url = NULL, link_status = 1, check_detail = 'Address updated',
                     original_url = NULL
                 WHERE id = ?1",
                params![id, new],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Whether tracking codes are left out of the addresses that get saved.
    pub fn cleans_links(&self) -> bool {
        self.setting("clean_links").as_deref() != Some("off")
    }

    /// The address to save for a page: without tracking codes, unless that is turned off.
    pub fn address_to_save(&self, url: &str) -> String {
        if self.cleans_links() { crate::cleanurl::clean(url) } else { url.to_string() }
    }

    /// Shortens saved addresses. Without only tracking codes it is the same page, so what the
    /// link check said still counts; otherwise the link has to be checked again.
    pub fn shorten_addresses(&mut self, new: &[(Id, String)]) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for (id, url) in new {
            let old: Option<String> =
                tx.query_row("SELECT url FROM bookmarks WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            let Some(old) = old.filter(|old| old != url) else { continue };
            let other_page = crate::cleanurl::clean(&old) != crate::cleanurl::clean(url);
            n += tx.execute(
                "UPDATE bookmarks SET url = ?1,
                     link_status = CASE WHEN ?2 THEN 0 ELSE link_status END,
                     check_detail = CASE WHEN ?2 THEN NULL ELSE check_detail END,
                     final_url = CASE WHEN ?2 THEN NULL ELSE final_url END,
                     last_checked = CASE WHEN ?2 THEN NULL ELSE last_checked END
                 WHERE id = ?3",
                params![url, other_page, id],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Switches bookmarks to an archived copy: (id, copy's address, description). The address
    /// they had is remembered, so this can be reversed.
    pub fn use_archived(&mut self, copies: &[(Id, String, String)]) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for (id, url, detail) in copies {
            n += tx.execute(
                "UPDATE bookmarks SET original_url = COALESCE(original_url, url), url = ?1, final_url = NULL,
                     link_status = 1, check_detail = ?2
                 WHERE id = ?3",
                params![url, detail, id],
            )?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Undoes `use_archived`. The link has to be checked again.
    pub fn use_original(&mut self, ids: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE bookmarks SET url = original_url, original_url = NULL, final_url = NULL, link_status = 0,
                     check_detail = NULL, last_checked = NULL
                 WHERE id = ?1 AND original_url IS NOT NULL",
                [id],
            )?;
        }
        tx.commit()
    }

    // ---- offline copies ---------------------------------------------------

    pub fn offline_copies(&self) -> rusqlite::Result<HashMap<Id, OfflineCopy>> {
        let mut stmt =
            self.conn.prepare("SELECT bookmark_id, url, saved_at, file, error, bytes, manual FROM offline")?;
        let rows = stmt.query_map([], |r| {
            let copy = OfflineCopy {
                url: r.get(1)?,
                saved_at: r.get(2)?,
                file: r.get(3)?,
                error: r.get(4)?,
                bytes: r.get(5)?,
                manual: r.get(6)?,
            };
            Ok((r.get::<_, Id>(0)?, copy))
        })?;
        rows.collect()
    }

    /// Records a copy. Does nothing if the bookmark was deleted for good in the meantime.
    pub fn save_offline(&self, id: Id, c: &OfflineCopy) -> rusqlite::Result<bool> {
        self.conn
            .execute(
                "INSERT INTO offline (bookmark_id, url, saved_at, file, error, bytes, manual)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 WHERE EXISTS (SELECT 1 FROM bookmarks WHERE id = ?1)
                 ON CONFLICT(bookmark_id) DO UPDATE SET
                     url = ?2, saved_at = ?3, file = ?4, error = ?5, bytes = ?6, manual = ?7",
                params![id, c.url, c.saved_at, c.file, c.error, c.bytes, c.manual],
            )
            .map(|n| n > 0)
    }

    pub fn forget_offline(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM offline WHERE bookmark_id = ?1", [id]).map(|_| ())
    }

    /// Clears a link problem the user knows is fine.
    pub fn mark_links_ok(&mut self, ids: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE bookmarks SET link_status = 1, check_detail = 'Marked as working', final_url = NULL WHERE id = ?1",
                [id],
            )?;
        }
        tx.commit()
    }

    // ---- trash ----------------------------------------------------------

    pub(crate) fn next_batch(&mut self) -> i64 {
        let t = now_ms().max(self.last_batch + 1);
        self.last_batch = t;
        t
    }

    /// Moves bookmarks to the Trash together.
    pub fn trash_bookmarks(&mut self, ids: &[Id]) -> rusqlite::Result<Trashed> {
        let batch = self.next_batch();
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for id in ids {
            n += tx.execute(
                "UPDATE bookmarks SET deleted_at = ?1 WHERE id = ?2 AND deleted_at IS NULL",
                params![batch, id],
            )?;
        }
        tx.commit()?;
        Ok(Trashed { bookmarks: n, kept: 0 })
    }

    /// Cleans up duplicates: (copy to keep, other copies). The kept one gets the others' tags and
    /// notes, and stays unread if any copy was; the others go to the Trash. Returns how many went.
    pub fn merge_copies(&mut self, groups: &[(Id, Vec<Id>)]) -> rusqlite::Result<usize> {
        let lib = self.load()?;
        let batch = self.next_batch();
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for (keep, others) in groups {
            let Some(kept) = lib.bookmark(*keep) else { continue };
            let mut notes: Vec<&str> = vec![kept.notes.trim()];
            let mut read_state = kept.read_state;
            for other in others.iter().filter(|id| *id != keep).filter_map(|id| lib.bookmark(*id)) {
                let note = other.notes.trim();
                if !notes.iter().any(|n| n.contains(note)) {
                    notes.push(note);
                }
                read_state = match (read_state, other.read_state) {
                    (ReadState::Unread, _) | (_, ReadState::Unread) => ReadState::Unread,
                    (ReadState::Read, _) | (_, ReadState::Read) => ReadState::Read,
                    _ => ReadState::None,
                };
                for t in &other.tag_ids {
                    tx.execute(
                        "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) VALUES (?1, ?2)",
                        [*keep, *t],
                    )?;
                }
                for c in other.connected.iter().filter(|c| *c != keep) {
                    connect(&tx, *keep, *c)?;
                }
                // An offline copy moves along, unless the kept bookmark has one.
                tx.execute(
                    "DELETE FROM offline WHERE bookmark_id = ?1 AND file IS NULL
                         AND EXISTS (SELECT 1 FROM offline WHERE bookmark_id = ?2 AND file IS NOT NULL)",
                    [*keep, other.id],
                )?;
                tx.execute(
                    "UPDATE OR IGNORE offline SET bookmark_id = ?1, url = ?2 WHERE bookmark_id = ?3 AND file IS NOT NULL",
                    params![keep, kept.url, other.id],
                )?;
                n += tx.execute("UPDATE bookmarks SET deleted_at = ?1 WHERE id = ?2", [batch, other.id])?;
                // The kept bookmark takes its place in collections, or gets its comment there.
                for c in lib.collections.iter().chain(&lib.trash_collections) {
                    let Some(item) = c.items.iter().find(|i| i.bookmark == Some(other.id)) else { continue };
                    let there = "SELECT 1 FROM collection_items WHERE collection_id = ?1 AND bookmark_id = ?2";
                    if !tx.prepare(there)?.exists([c.id, *keep])? {
                        tx.execute(
                            "UPDATE collection_items SET bookmark_id = ?1 WHERE collection_id = ?2 AND bookmark_id = ?3",
                            [*keep, c.id, other.id],
                        )?;
                    } else if !item.text.is_empty() {
                        tx.execute(
                            "UPDATE collection_items SET text = CASE text WHEN '' THEN ?1 ELSE text || char(10) || ?1 END
                             WHERE collection_id = ?2 AND bookmark_id = ?3 AND instr(text, ?1) = 0",
                            params![item.text, c.id, keep],
                        )?;
                    }
                }
            }
            notes.retain(|n| !n.is_empty());
            // Only written if something was added, so the kept note stays exactly as it was typed.
            if notes.len() > usize::from(!kept.notes.trim().is_empty()) {
                tx.execute("UPDATE bookmarks SET notes = ?1 WHERE id = ?2", params![notes.join("\n\n"), keep])?;
            }
            tx.execute("UPDATE bookmarks SET read_state = ?1 WHERE id = ?2", [read_state.to_i64(), *keep])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// Moves a folder and its subfolders to the Trash. Their bookmarks go to the Trash too,
    /// or, with `keep_bookmarks`, are moved to Unsorted.
    pub fn trash_folder(&mut self, id: Id, keep_bookmarks: bool) -> rusqlite::Result<Trashed> {
        let batch = self.next_batch();
        let tx = self.conn.transaction()?;
        tx.execute_batch("CREATE TEMP TABLE IF NOT EXISTS sub_ids (id INTEGER PRIMARY KEY); DELETE FROM sub_ids;")?;
        tx.execute(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION ALL
                 SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id WHERE f.deleted_at IS NULL
             )
             INSERT INTO sub_ids SELECT id FROM sub",
            [id],
        )?;
        let mut kept = 0;
        let mut count = 0;
        if keep_bookmarks {
            kept = tx.execute(
                "UPDATE bookmarks SET folder_id = NULL WHERE deleted_at IS NULL AND folder_id IN (SELECT id FROM sub_ids)",
                [],
            )?;
        } else {
            count = tx.execute(
                "UPDATE bookmarks SET deleted_at = ?1 WHERE deleted_at IS NULL AND folder_id IN (SELECT id FROM sub_ids)",
                [batch],
            )?;
        }
        tx.execute("UPDATE folders SET deleted_at = ?1 WHERE id IN (SELECT id FROM sub_ids)", [batch])?;
        tx.execute("DELETE FROM sub_ids", [])?;
        tx.commit()?;
        Ok(Trashed { bookmarks: count, kept })
    }

    /// Moves every bookmark that isn't in a folder to the Trash. Notes don't need a folder: they stay.
    pub fn trash_unsorted(&mut self) -> rusqlite::Result<Trashed> {
        let batch = self.next_batch();
        let n = self.conn.execute(
            "UPDATE bookmarks SET deleted_at = ?1 WHERE folder_id IS NULL AND deleted_at IS NULL AND url <> ''",
            [batch],
        )?;
        Ok(Trashed { bookmarks: n, kept: 0 })
    }

    /// Takes a bookmark out of the Trash. If its folder is in the Trash, the folder (and the
    /// folders above it) come back too, empty apart from this bookmark.
    pub fn restore_bookmark(&mut self, id: Id) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE bookmarks SET deleted_at = NULL WHERE id = ?1", [id])?;
        let folder: Option<Id> =
            tx.query_row("SELECT folder_id FROM bookmarks WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        restore_ancestors(&tx, folder)?;
        tx.commit()
    }

    /// Takes a folder out of the Trash with everything that was deleted along with it.
    pub fn restore_folder(&mut self, id: Id) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        let batch: Option<i64> =
            tx.query_row("SELECT deleted_at FROM folders WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        if let Some(batch) = batch {
            let sub = "WITH RECURSIVE sub(id) AS (
                           SELECT ?1 UNION ALL
                           SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id WHERE f.deleted_at = ?2
                       )";
            tx.execute(
                &format!(
                    "{sub} UPDATE bookmarks SET deleted_at = NULL
                     WHERE deleted_at = ?2 AND folder_id IN (SELECT id FROM sub)"
                ),
                params![id, batch],
            )?;
            tx.execute(
                &format!("{sub} UPDATE folders SET deleted_at = NULL WHERE id IN (SELECT id FROM sub)"),
                params![id, batch],
            )?;
        }
        let parent: Option<Id> =
            tx.query_row("SELECT parent_id FROM folders WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        restore_ancestors(&tx, parent)?;
        tx.commit()
    }

    /// Deletes a folder from the Trash for good, with its subfolders and the bookmarks in them.
    /// Returns how many bookmarks were deleted.
    pub fn delete_folder_forever(&mut self, id: Id) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "WITH RECURSIVE sub(id) AS (
                 SELECT ?1 UNION ALL SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id
             )
             DELETE FROM bookmarks WHERE deleted_at IS NOT NULL AND folder_id IN (SELECT id FROM sub)",
            [id],
        )?;
        tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(n)
    }

    /// Deletes everything in the Trash for good. Returns how many bookmarks were deleted.
    pub fn empty_trash(&mut self) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let n = tx.execute("DELETE FROM bookmarks WHERE deleted_at IS NOT NULL", [])?;
        tx.execute("DELETE FROM folders WHERE deleted_at IS NOT NULL", [])?;
        tx.execute("DELETE FROM collections WHERE deleted_at IS NOT NULL", [])?;
        tx.commit()?;
        Ok(n)
    }

    // ---- tags -----------------------------------------------------------

    pub fn add_tag(&self, name: &str, color: usize) -> rusqlite::Result<Id> {
        self.conn.execute("INSERT INTO tags (name, color) VALUES (?1, ?2)", params![name, color as i64])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_tag(&self, id: Id, name: &str, color: usize) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE tags SET name = ?1, color = ?2 WHERE id = ?3", params![name, color as i64, id])
            .map(|_| ())
    }

    pub fn delete_tag(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM tags WHERE id = ?1", [id]).map(|_| ())
    }

    /// Gives `into` to every bookmark that has one of the tags `from` (in the Trash too), then
    /// deletes those tags.
    pub fn merge_tags(&mut self, from: &[Id], into: Id) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for tag in from.iter().filter(|t| **t != into) {
            tx.execute(
                "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id)
                 SELECT bookmark_id, ?1 FROM bookmark_tags WHERE tag_id = ?2",
                [into, *tag],
            )?;
            tx.execute("DELETE FROM tags WHERE id = ?1", [tag])?;
        }
        tx.commit()
    }

    // ---- collections ------------------------------------------------------

    /// Creates a collection with these bookmarks in it.
    pub fn add_collection(&mut self, name: &str, about: &str, color: usize, ids: &[Id]) -> rusqlite::Result<Id> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO collections (name, about, color) VALUES (?1, ?2, ?3)",
            params![name, about, color as i64],
        )?;
        let id = tx.last_insert_rowid();
        append_items(&tx, id, ids)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn update_collection(&self, id: Id, name: &str, about: &str, color: usize) -> rusqlite::Result<()> {
        self.conn
            .execute(
                "UPDATE collections SET name = ?1, about = ?2, color = ?3 WHERE id = ?4",
                params![name, about, color as i64, id],
            )
            .map(|_| ())
    }

    /// Adds bookmarks at the end of a collection. Returns how many weren't in it yet.
    pub fn add_to_collection(&mut self, collection: Id, ids: &[Id]) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let n = append_items(&tx, collection, ids)?;
        tx.commit()?;
        Ok(n)
    }

    /// Replaces what is in a collection, in this order.
    pub fn set_collection_items(&mut self, collection: Id, items: &[CollectionItem]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        write_items(&tx, collection, items)?;
        tx.commit()
    }

    /// Takes bookmarks and notes out of a collection. They aren't suggested for it afterwards.
    pub fn remove_from_collection(&mut self, collection: Id, ids: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "DELETE FROM collection_items WHERE collection_id = ?1 AND bookmark_id = ?2",
                [collection, *id],
            )?;
            decline(&tx, collection, *id)?;
        }
        tx.commit()
    }

    /// Doesn't suggest this for the collection any more.
    pub fn decline_suggestion(&mut self, collection: Id, bookmark: Id) -> rusqlite::Result<()> {
        decline(&self.conn, collection, bookmark)
    }

    /// Notes that the user looked at these in Look back and keeps them.
    pub fn keep_looked_at(&mut self, ids: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute("UPDATE bookmarks SET looked_at = ?1 WHERE id = ?2", [now(), *id])?;
        }
        tx.commit()
    }

    /// Moves a collection to the Trash. The bookmarks in it stay where they are.
    pub fn trash_collection(&mut self, id: Id) -> rusqlite::Result<()> {
        let batch = self.next_batch();
        self.conn.execute("UPDATE collections SET deleted_at = ?1 WHERE id = ?2", [batch, id]).map(|_| ())
    }

    pub fn restore_collection(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE collections SET deleted_at = NULL WHERE id = ?1", [id]).map(|_| ())
    }

    pub fn delete_collection_forever(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM collections WHERE id = ?1", [id]).map(|_| ())
    }

    /// Adds the collections of a JSON export, after its bookmarks. One that exists by name gets
    /// what it doesn't have yet. What wasn't imported and isn't saved either is left out.
    pub fn import_collections(&mut self, list: &[crate::importer::ImportedCollection]) -> rusqlite::Result<()> {
        use crate::importer::ImportedItem;
        if list.is_empty() {
            return Ok(());
        }
        let lib = self.load()?;
        let saved = Saved::new(&lib);
        let tx = self.conn.transaction()?;
        for c in list {
            let existing = lib.collections.iter().find(|x| x.name.to_lowercase() == c.name.to_lowercase());
            let mut items = existing.map(|x| x.items.clone()).unwrap_or_default();
            for item in &c.items {
                let bookmark = saved.find(item);
                let text = match item {
                    ImportedItem::Heading(text) => text,
                    ImportedItem::Link { comment, .. } | ImportedItem::Note { comment, .. } => comment,
                };
                let heading = matches!(item, ImportedItem::Heading(_));
                let known = items.iter().any(|i| i.bookmark == bookmark && (!heading || i.text == *text));
                if (heading || bookmark.is_some()) && !known {
                    items.push(CollectionItem { bookmark, text: text.clone() });
                }
            }
            let id = match existing {
                Some(x) => x.id,
                None => {
                    tx.execute(
                        "INSERT INTO collections (name, about, color) VALUES (?1, ?2, ?3)",
                        params![c.name, c.about, c.color as i64],
                    )?;
                    tx.last_insert_rowid()
                }
            };
            write_items(&tx, id, &items)?;
        }
        tx.commit()
    }

    // ---- connections ------------------------------------------------------

    /// Connects a bookmark or note to exactly these.
    pub fn set_connections(&mut self, id: Id, to: &[Id]) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM connections WHERE a = ?1 OR b = ?1", [id])?;
        for other in to {
            connect(&tx, id, *other)?;
        }
        tx.commit()
    }

    /// Connects all of these to each other. Returns how many connections are new.
    pub fn connect_all(&mut self, ids: &[Id]) -> rusqlite::Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                n += connect(&tx, *a, *b)?;
            }
        }
        tx.commit()?;
        Ok(n)
    }

    /// Adds the connections of a JSON export, after its bookmarks and notes.
    pub fn import_connections(&mut self, list: &[[crate::importer::ImportedItem; 2]]) -> rusqlite::Result<()> {
        if list.is_empty() {
            return Ok(());
        }
        let lib = self.load()?;
        let saved = Saved::new(&lib);
        let tx = self.conn.transaction()?;
        for [a, b] in list {
            if let (Some(a), Some(b)) = (saved.find(a), saved.find(b)) {
                connect(&tx, a, b)?;
            }
        }
        tx.commit()
    }

    // ---- saved searches ---------------------------------------------------

    pub fn add_search(&self, name: &str, query: &str) -> rusqlite::Result<Id> {
        self.conn.execute("INSERT INTO searches (name, query) VALUES (?1, ?2)", [name, query])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_search(&self, id: Id, name: &str, query: &str) -> rusqlite::Result<()> {
        self.conn
            .execute("UPDATE searches SET name = ?1, query = ?2 WHERE id = ?3", params![name, query, id])
            .map(|_| ())
    }

    pub fn delete_search(&self, id: Id) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM searches WHERE id = ?1", [id]).map(|_| ())
    }

    /// Adds the (name, query) pairs that aren't saved yet (from a JSON export).
    pub fn import_searches(&self, searches: &[(String, String)]) -> rusqlite::Result<()> {
        for (name, query) in searches {
            self.conn.execute(
                "INSERT INTO searches (name, query) SELECT ?1, ?2
                 WHERE NOT EXISTS (SELECT 1 FROM searches WHERE query = ?2)",
                [name, query],
            )?;
        }
        Ok(())
    }

    // ---- import ---------------------------------------------------------

    /// Saves bookmarks read from a browser or file, all in one transaction.
    ///
    /// Folders with the same name at the same level are merged rather than duplicated, so
    /// importing the same browser twice only adds what is new.
    pub fn import(&mut self, roots: &[&Root], opts: &ImportOptions) -> rusqlite::Result<ImportReport> {
        let clean = self.cleans_links();
        let tx = self.conn.transaction()?;
        let mut ctx = ImportCtx {
            clean,
            keys: HashSet::new(),
            undated: 0,
            tags: HashMap::new(),
            tag_count: 0,
            skip_duplicates: opts.skip_duplicates,
            report: ImportReport::default(),
            tag_colors: opts.tag_colors.cloned().unwrap_or_default(),
            positions: HashMap::new(),
        };
        {
            let mut stmt = tx.prepare("SELECT url FROM bookmarks WHERE deleted_at IS NULL AND url <> ''")?;
            for url in stmt.query_map([], |r| r.get::<_, String>(0))? {
                ctx.keys.insert(url_key(&url?));
            }
            let mut stmt = tx.prepare("SELECT title, notes FROM bookmarks WHERE deleted_at IS NULL AND url = ''")?;
            for key in stmt.query_map([], |r| Ok(note_key(&r.get::<_, String>(0)?, &r.get::<_, String>(1)?)))? {
                ctx.keys.insert(key?);
            }
            let mut stmt = tx.prepare("SELECT id, name FROM tags")?;
            for row in stmt.query_map([], |r| Ok((r.get::<_, Id>(0)?, r.get::<_, String>(1)?)))? {
                let (id, name) = row?;
                ctx.tags.insert(name.to_lowercase(), id);
            }
            ctx.tag_count = ctx.tags.len();
        }

        let container = match opts.container.map(str::trim).filter(|n| !n.is_empty()) {
            Some(name) => Some(get_or_create_folder(&tx, None, name, &mut ctx.report)?),
            None => None,
        };
        let mut total = 0;
        for root in roots {
            // A group without a name goes straight into the container folder.
            // Without a container it goes to Unsorted.
            let (fid, created) = match (root.name.trim().is_empty(), container) {
                (true, Some((id, _))) => (Some(id), false),
                (true, None) => (None, false),
                (false, _) => {
                    let (id, created) = get_or_create_folder(&tx, container.map(|c| c.0), &root.name, &mut ctx.report)?;
                    (Some(id), created)
                }
            };
            let n = import_nodes(&tx, &root.children, fid, &mut ctx)?;
            if let (0, true, Some(id)) = (n, created, fid) {
                drop_empty_folder(&tx, id, &mut ctx.report)?;
            }
            total += n;
        }
        if let Some((id, created)) = container {
            if total == 0 && created {
                drop_empty_folder(&tx, id, &mut ctx.report)?;
            } else {
                ctx.report.container_id = Some(id);
            }
        }
        tx.commit()?;
        Ok(ctx.report)
    }

    // ---- first run ------------------------------------------------------

    /// A few example folders, tags and bookmarks so the app isn't empty on first launch.
    pub fn seed_samples(&mut self) -> rusqlite::Result<()> {
        let gaming = self.add_folder(None, "Gaming")?;
        let gamedev = self.add_folder(Some(gaming), "Rust gamedev")?;
        let reviews = self.add_folder(Some(gaming), "Reviews")?;
        let news = self.add_folder(None, "News")?;
        let learning = self.add_folder(None, "Learning")?;

        let rust = self.add_tag("rust", 0)?;
        let games = self.add_tag("games", 1)?;
        let art = self.add_tag("art", 2)?;
        let tnews = self.add_tag("news", 4)?;
        let tools = self.add_tag("tools", 3)?;

        // (folder, title, url, tags, reading-list state)
        type Sample<'a> = (Option<Id>, &'a str, &'a str, &'a [Id], ReadState);
        let samples: [Sample; 10] = [
            (Some(gamedev), "macroquad documentation", "https://docs.rs/macroquad", &[rust, games], ReadState::None),
            (Some(gamedev), "Bevy engine — learn", "https://bevyengine.org/learn/", &[rust, games], ReadState::Unread),
            (Some(gamedev), "Game physics articles", "https://gafferongames.com/", &[games], ReadState::Unread),
            (Some(gamedev), "Free game art on OpenGameArt", "https://opengameart.org/", &[art, games], ReadState::None),
            (Some(reviews), "Game jams on itch.io", "https://itch.io/jams", &[games], ReadState::None),
            (Some(news), "CBC News", "https://www.cbc.ca/news", &[tnews], ReadState::None),
            (Some(news), "Radio-Canada Info", "https://ici.radio-canada.ca/info", &[tnews], ReadState::None),
            (
                Some(learning),
                "The Rust Programming Language",
                "https://doc.rust-lang.org/book/",
                &[rust],
                ReadState::Unread,
            ),
            (Some(learning), "egui web demo", "https://www.egui.rs/", &[rust, tools], ReadState::Read),
            (None, "crates.io", "https://crates.io/", &[rust, tools], ReadState::None),
        ];
        for (folder, title, url, tags, read) in samples {
            self.add_bookmark(&BookmarkInput {
                folder_id: folder,
                title: title.into(),
                url: url.into(),
                notes: String::new(),
                read_state: read,
                tag_ids: tags.to_vec(),
            })?;
        }
        Ok(())
    }
}

/// Connects two bookmarks or notes, if both exist. Returns 1, or 0 if they were connected already.
pub(crate) fn connect(tx: &Transaction, a: Id, b: Id) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO connections (a, b)
         SELECT x.id, y.id FROM bookmarks x, bookmarks y WHERE x.id = ?1 AND y.id = ?2 AND x.id < y.id",
        [a.min(b), a.max(b)],
    )
}

/// Finds what a JSON export mentions: bookmarks by their address, notes by their title and text.
pub struct Saved<'a> {
    links: HashMap<String, Id>,
    notes: HashMap<(&'a str, &'a str), Id>,
}

impl<'a> Saved<'a> {
    pub fn new(lib: &'a Library) -> Self {
        Saved {
            links: lib.bookmarks.iter().rev().map(|b| (url_key(&b.url), b.id)).collect(),
            notes: lib.notes.iter().map(|n| ((n.title.as_str(), n.notes.as_str()), n.id)).collect(),
        }
    }

    pub fn find(&self, item: &crate::importer::ImportedItem) -> Option<Id> {
        use crate::importer::ImportedItem;
        match item {
            ImportedItem::Heading(_) => None,
            ImportedItem::Link { url, .. } => self.links.get(&url_key(url)).copied(),
            ImportedItem::Note { title, text, .. } => self.notes.get(&(title.as_str(), text.as_str())).copied(),
        }
    }
}

/// Adds bookmarks at the end of a collection, except those that are in it. Returns how many.
fn append_items(tx: &Transaction, collection: Id, ids: &[Id]) -> rusqlite::Result<usize> {
    let mut n = 0;
    for id in ids {
        n += tx.execute(
            "INSERT INTO collection_items (collection_id, position, bookmark_id)
             SELECT ?1, (SELECT IFNULL(MAX(position), -1) + 1 FROM collection_items WHERE collection_id = ?1), ?2
             WHERE NOT EXISTS (SELECT 1 FROM collection_items WHERE collection_id = ?1 AND bookmark_id = ?2)",
            [collection, *id],
        )?;
    }
    Ok(n)
}

/// Notes that something isn't to be suggested for a collection.
pub(crate) fn decline(conn: &Connection, collection: Id, bookmark: Id) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO collection_declined (collection_id, bookmark_id)
         SELECT ?1, id FROM bookmarks WHERE id = ?2",
        [collection, bookmark],
    )
    .map(|_| ())
}

/// Replaces what is in a collection. Bookmarks that no longer exist are left out.
pub(crate) fn write_items(tx: &Transaction, collection: Id, items: &[CollectionItem]) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM collection_items WHERE collection_id = ?1", [collection])?;
    let mut stmt = tx.prepare(
        "INSERT INTO collection_items (collection_id, position, bookmark_id, text)
         SELECT ?1, ?2, ?3, ?4 WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM bookmarks WHERE id = ?3)",
    )?;
    for (i, item) in items.iter().enumerate() {
        stmt.execute(params![collection, i as i64, item.bookmark, item.text])?;
    }
    Ok(())
}

pub struct ImportOptions<'a> {
    /// Put everything inside a top-level folder with this name (merged if it already exists).
    pub container: Option<&'a str>,
    /// Leave out links that are already saved.
    pub skip_duplicates: bool,
    /// Colours for new tags, by lower-case name (from a JSON export). Others get the next colour.
    pub tag_colors: Option<&'a HashMap<String, usize>>,
}

#[derive(Default, Debug)]
pub struct ImportReport {
    pub added: usize,
    /// Notes among them.
    pub notes: usize,
    pub duplicates: usize,
    /// Browser-internal links (javascript:, chrome://, opera://…) that were left out.
    pub unsupported: usize,
    pub folders_created: usize,
    pub container_id: Option<Id>,
}

struct ImportCtx {
    /// Leave out tracking codes.
    clean: bool,
    tag_colors: HashMap<String, usize>,
    /// Next custom-order position in each folder, so imports keep the browser's order.
    positions: HashMap<Option<Id>, i64>,
    keys: HashSet<String>,
    /// Links without a date (such as open tabs) get "now", one second apart, so that
    /// "Newest first" shows them in their original order.
    undated: i64,
    tags: HashMap<String, Id>,
    tag_count: usize,
    skip_duplicates: bool,
    report: ImportReport,
}

/// Returns the folder's id and whether it was just created.
fn get_or_create_folder(
    tx: &Transaction,
    parent: Option<Id>,
    name: &str,
    report: &mut ImportReport,
) -> rusqlite::Result<(Id, bool)> {
    let name = if name.trim().is_empty() { "Untitled folder" } else { name.trim() };
    let existing: Option<Id> = tx
        .query_row(
            "SELECT id FROM folders WHERE parent_id IS ?1 AND name = ?2 COLLATE NOCASE AND deleted_at IS NULL
             ORDER BY id LIMIT 1",
            params![parent, name],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        return Ok((id, false));
    }
    tx.execute("INSERT INTO folders (parent_id, name) VALUES (?1, ?2)", params![parent, name])?;
    report.folders_created += 1;
    Ok((tx.last_insert_rowid(), true))
}

/// The position after the last bookmark in `folder` (for appending in custom order).
pub(crate) fn next_position(conn: &Connection, folder: Option<Id>) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT IFNULL(MAX(position), -1) + 1 FROM bookmarks WHERE folder_id IS ?1 AND deleted_at IS NULL",
        [folder],
        |r| r.get(0),
    )
}

fn drop_empty_folder(tx: &Transaction, id: Id, report: &mut ImportReport) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
    report.folders_created = report.folders_created.saturating_sub(1);
    Ok(())
}

/// Imports `nodes` into `folder`; returns how many bookmarks were added (including subfolders).
fn import_nodes(tx: &Transaction, nodes: &[Node], folder: Option<Id>, ctx: &mut ImportCtx) -> rusqlite::Result<usize> {
    let mut added = 0;
    for node in nodes {
        match node {
            Node::Folder { name, children } => {
                let (fid, created) = get_or_create_folder(tx, folder, name, &mut ctx.report)?;
                let n = import_nodes(tx, children, Some(fid), ctx)?;
                if n == 0 && created {
                    drop_empty_folder(tx, fid, &mut ctx.report)?;
                }
                added += n;
            }
            Node::Link(link) => {
                let url = if link.is_note { "" } else { link.url.trim() };
                if !link.is_note && !is_supported_url(url) {
                    ctx.report.unsupported += 1;
                    continue;
                }
                let key = if link.is_note { note_key(&link.title, &link.notes) } else { url_key(url) };
                if ctx.skip_duplicates && ctx.keys.contains(&key) {
                    ctx.report.duplicates += 1;
                    continue;
                }
                let cleaned = if ctx.clean { crate::cleanurl::clean(url) } else { url.to_string() };
                let url = cleaned.as_str();
                let title = if link.title.trim().is_empty() { domain_of(url) } else { link.title.trim().to_string() };
                ctx.report.notes += usize::from(link.is_note);
                let position = match ctx.positions.get_mut(&folder) {
                    Some(p) => {
                        *p += 1;
                        *p
                    }
                    None => {
                        let p = next_position(tx, folder)?;
                        ctx.positions.insert(folder, p);
                        p
                    }
                };
                tx.execute(
                    "INSERT INTO bookmarks (folder_id, title, url, notes, read_state, added_at, position, original_url)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        folder,
                        title,
                        url,
                        link.notes,
                        link.read_state.to_i64(),
                        link.added_at.unwrap_or_else(|| {
                            ctx.undated += 1;
                            now() - ctx.undated
                        }),
                        position,
                        link.original_url
                    ],
                )?;
                let bid = tx.last_insert_rowid();
                for tag in &link.tags {
                    let tag_id = match ctx.tags.get(&tag.to_lowercase()) {
                        Some(id) => *id,
                        None => {
                            tx.execute(
                                "INSERT INTO tags (name, color) VALUES (?1, ?2)",
                                params![
                                    tag,
                                    ctx.tag_colors.get(&tag.to_lowercase()).copied().unwrap_or(ctx.tag_count % 8)
                                        as i64
                                ],
                            )?;
                            ctx.tag_count += 1;
                            let id = tx.last_insert_rowid();
                            ctx.tags.insert(tag.to_lowercase(), id);
                            id
                        }
                    };
                    tx.execute(
                        "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id) VALUES (?1, ?2)",
                        params![bid, tag_id],
                    )?;
                }
                ctx.keys.insert(key);
                ctx.report.added += 1;
                added += 1;
            }
        }
    }
    Ok(added)
}

/// Web and file links only; browser-internal pages and bookmarklets are skipped on import.
pub fn is_supported_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    ["http://", "https://", "ftp://", "file://"].iter().any(|p| lower.starts_with(p))
}

/// Like `url_key`, for notes: the same title and text.
pub fn note_key(title: &str, text: &str) -> String {
    format!("note\n{}\n{}", title.trim(), text)
}

/// A normalized form of a link used to spot duplicates: ignores http vs https, "www.",
/// letter case in the host, a trailing slash, the #fragment and tracking codes.
pub fn url_key(url: &str) -> String {
    let url = crate::cleanurl::clean(url.trim());
    let url = url.as_str();
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s.to_ascii_lowercase(), r),
        None => ("https".to_string(), url),
    };
    let scheme = if scheme == "http" || scheme == "https" { "web".to_string() } else { scheme };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (before_query, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    let (host, path) = match before_query.find('/') {
        Some(i) => (&before_query[..i], &before_query[i..]),
        None => (before_query, ""),
    };
    let mut host = host.to_ascii_lowercase();
    if let Some(h) = host.strip_prefix("www.") {
        host = h.to_string();
    }
    for port in [":80", ":443"] {
        if let Some(h) = host.strip_suffix(port) {
            host = h.to_string();
        }
    }
    let path = path.trim_end_matches('/');
    let query: Vec<&str> = query.unwrap_or("").split('&').filter(|p| !p.is_empty()).collect();
    if query.is_empty() {
        format!("{scheme}://{host}{path}")
    } else {
        format!("{scheme}://{host}{path}?{}", query.join("&"))
    }
}

/// Lower-cased host without "www.", e.g. "docs.rs". Falls back to the input.
pub fn domain_of(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map(|(_, h)| h).unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.trim_start_matches("www.").to_lowercase()
}

/// Adds "https://" when the user typed a bare address like "example.com".
pub fn normalize_url(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() || s.contains("://") || s.starts_with("mailto:") || s.starts_with("about:") {
        s.to_string()
    } else {
        format!("https://{s}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::Change;

    fn temp_db(name: &str) -> Db {
        let path = std::env::temp_dir().join(format!("mobe-bookmarks-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, fresh) = Db::open(&path).unwrap();
        assert!(fresh);
        db.seed_samples().unwrap();
        db
    }

    #[test]
    fn folder_to_trash_keeping_bookmarks_and_undo() {
        let mut db = temp_db("trash-keep");
        let lib = db.load().unwrap();
        let gaming = lib.folders.iter().find(|f| f.name == "Gaming").unwrap().id;
        let unsorted_before = lib.bookmarks.iter().filter(|b| b.folder_id.is_none()).count();

        let before = lib;
        assert_eq!(db.trash_folder(gaming, true).unwrap(), Trashed { bookmarks: 0, kept: 5 });
        let lib = db.load().unwrap();
        assert!(lib.folders.iter().all(|f| f.name != "Gaming" && f.name != "Rust gamedev"));
        assert_eq!(lib.trash_top_folders().len(), 1, "only the top folder is listed");
        assert_eq!(lib.bookmarks.iter().filter(|b| b.folder_id.is_none()).count(), unsorted_before + 5);

        db.revert(&Change::between(&before, &lib)).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.folder_counts()[&gaming], 5, "bookmarks are back in their folders");
        assert!(lib.trash_folders.is_empty());
    }

    #[test]
    fn folder_with_bookmarks_to_trash_restore_and_empty() {
        let mut db = temp_db("trash-all");
        let lib = db.load().unwrap();
        let total = lib.bookmarks.len();
        let gaming = lib.folders.iter().find(|f| f.name == "Gaming").unwrap().id;
        let gamedev = lib.folders.iter().find(|f| f.name == "Rust gamedev").unwrap().id;

        // A bookmark deleted earlier on its own stays separate from the folder's batch.
        let lone = lib.bookmarks.iter().find(|b| b.folder_id == Some(gamedev)).unwrap().id;
        db.trash_bookmarks(&[lone]).unwrap();
        let r = db.trash_folder(gaming, false).unwrap();
        assert_eq!(r.bookmarks, 4);
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), total - 5);
        assert_eq!(lib.trash_folder_count(gaming), 4);
        assert_eq!(lib.trash_loose_bookmarks().len(), 1);
        assert_eq!(lib.folder_path(gamedev), "Gaming / Rust gamedev", "paths still work in the Trash");

        // Restoring the lone bookmark brings back its folders, but not the folder's other bookmarks.
        db.restore_bookmark(lone).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.folder_counts()[&gaming], 1);
        assert!(lib.folder(gamedev).is_some());

        // "Rust gamedev" is back in use, so its other deleted bookmarks are now listed one by
        // one; the "Reviews" subfolder is still in the Trash and now listed on its own.
        let top: Vec<&str> = lib.trash_top_folders().iter().map(|f| f.name.as_str()).collect();
        assert_eq!(top, vec!["Reviews"]);
        let reviews = lib.trash_top_folders()[0].id;
        assert_eq!(lib.trash_folder_count(reviews), 1);
        let loose: Vec<Id> = lib.trash_loose_bookmarks().iter().map(|b| b.id).collect();
        assert_eq!(loose.len(), 3);
        for id in loose {
            db.restore_bookmark(id).unwrap();
        }
        db.restore_folder(reviews).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), total);
        assert!(lib.trash_bookmarks.is_empty() && lib.trash_folders.is_empty());

        // Restoring a whole folder brings back everything deleted with it.
        db.trash_folder(gaming, false).unwrap();
        db.restore_folder(gaming).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), total);
        assert_eq!(lib.folder_counts()[&gaming], 5);

        // Move it all to the Trash again, plus Unsorted, then empty the Trash.
        db.trash_folder(gaming, false).unwrap();
        let unsorted = db.trash_unsorted().unwrap();
        assert_eq!(unsorted.bookmarks, 1);
        assert_eq!(db.empty_trash().unwrap(), 6);
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), total - 6);
        assert!(lib.folder_any(gaming).is_none());
    }

    #[test]
    fn cleaning_up_duplicates() {
        let mut db = temp_db("copies");
        let lib = db.load().unwrap();
        let folder = lib.folders[0].id;
        let (t1, t2) = (db.add_tag("Zz one", 0).unwrap(), db.add_tag("Zz two", 0).unwrap());
        let mut add = |url: &str, folder_id, notes: &str, read_state, tag_ids| {
            let b = BookmarkInput {
                folder_id,
                title: "T".into(),
                url: url.into(),
                notes: notes.into(),
                read_state,
                tag_ids,
            };
            db.add_bookmark(&b).unwrap()
        };
        let loose = add("http://www.dup.example/", None, "first", ReadState::Unread, vec![t1]);
        let filed = add("https://dup.example", Some(folder), "second ", ReadState::None, vec![t2]);
        let third = add("https://dup.example/?utm_source=x", None, "second", ReadState::Read, vec![]);
        let single = add("https://single.example", None, "", ReadState::None, vec![]);
        let copy = OfflineCopy {
            url: "http://www.dup.example/".into(),
            saved_at: 1,
            file: Some("1-0000000a.html".into()),
            error: None,
            bytes: 1,
            manual: true,
        };
        db.save_offline(loose, &copy).unwrap();

        db.set_connections(loose, &[single]).unwrap();

        // In one collection only the copy that goes, in the other both.
        let one = db.add_collection("One", "", 0, &[single, loose]).unwrap();
        let both = db.add_collection("Two", "", 0, &[filed, loose]).unwrap();
        let comments = [(filed, "mine"), (loose, "theirs")]
            .map(|(id, text)| CollectionItem { bookmark: Some(id), text: text.into() });
        db.set_collection_items(both, &comments).unwrap();

        let before = db.load().unwrap();
        let groups = before.copies_to_merge();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, filed, "the one in a folder is kept");
        let mut others = before.other_copies(filed);
        others.sort();
        assert_eq!(others, [loose, third]);
        assert_eq!(db.merge_copies(&groups).unwrap(), 2);
        let after = db.load().unwrap();
        let b = after.bookmark(filed).unwrap();
        let mut tags = b.tag_ids.clone();
        tags.sort();
        assert_eq!(tags, [t1, t2]);
        assert_eq!(b.notes, "second\n\nfirst");
        assert_eq!((b.read_state, b.folder_id), (ReadState::Unread, Some(folder)));
        assert_eq!(db.offline_copies().unwrap()[&filed].url, b.url, "the offline copy is kept");
        assert_eq!(b.connected, [single], "with the connections of its copies");
        assert_eq!(after.collection(one).unwrap().items[1].bookmark, Some(filed), "it takes its place");
        assert_eq!(after.collection(both).unwrap().items[0].text, "mine\ntheirs");
        assert!(after.bookmark(loose).is_none() && after.bookmark(third).is_none() && after.bookmark(single).is_some());
        assert!(after.copies_to_merge().is_empty());

        db.revert(&Change::between(&before, &after)).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmark(filed).unwrap().notes, "second ");
        assert_eq!(lib.bookmark(filed).unwrap().tag_ids, [t2]);
        assert_eq!(lib.duplicate_groups().len(), 1);
        assert_eq!(lib.bookmark(loose).unwrap().connected, before.bookmark(loose).unwrap().connected);
        assert_eq!(lib.collections, before.collections);
    }

    #[test]
    fn upgrades_a_version_1_database() {
        let path = std::env::temp_dir().join(format!("mobe-bookmarks-v1-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE folders (id INTEGER PRIMARY KEY, parent_id INTEGER REFERENCES folders(id) ON DELETE CASCADE,
                     name TEXT NOT NULL, position INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE bookmarks (id INTEGER PRIMARY KEY, folder_id INTEGER REFERENCES folders(id) ON DELETE SET NULL,
                     title TEXT NOT NULL, url TEXT NOT NULL, notes TEXT NOT NULL DEFAULT '', read_state INTEGER NOT NULL DEFAULT 0,
                     link_status INTEGER NOT NULL DEFAULT 0, last_checked INTEGER, added_at INTEGER NOT NULL,
                     position INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE tags (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE, color INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE bookmark_tags (bookmark_id INTEGER NOT NULL REFERENCES bookmarks(id) ON DELETE CASCADE,
                     tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY (bookmark_id, tag_id));
                 INSERT INTO folders (id, name) VALUES (1, 'Old folder');
                 INSERT INTO bookmarks (folder_id, title, url, added_at) VALUES (1, 'Kept', 'https://kept.example/', 1);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let (mut db, fresh) = Db::open(&path).unwrap();
        assert!(!fresh);
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), 1);
        assert_eq!(lib.folders.len(), 1);
        db.trash_folder(1, false).unwrap();
        assert_eq!(db.load().unwrap().trash_bookmarks.len(), 1);
        drop(db);
        // Opening again doesn't try to upgrade twice.
        assert!(Db::open(&path).is_ok());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn moving_folders_and_grouping_bookmarks() {
        let mut db = temp_db("moves");
        let lib = db.load().unwrap();
        let news = lib.folders.iter().find(|f| f.name == "News").unwrap().id;
        let gaming = lib.folders.iter().find(|f| f.name == "Gaming").unwrap().id;
        db.move_folder(news, Some(gaming)).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.folder_path(news), "Gaming / News");
        assert_eq!(lib.folder_counts()[&gaming], 7);

        let two: Vec<Id> = lib.bookmarks.iter().filter(|b| b.folder_id == Some(news)).map(|b| b.id).collect();
        let f = db.new_folder_with(Some(news), "Canadian news", &two).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.folder_path(f), "Gaming / News / Canadian news");
        assert_eq!(lib.folder_counts()[&f], 2);

        let tag = lib.tags.iter().find(|t| t.name == "art").unwrap().id;
        assert_eq!(db.add_tag_to(&two, tag).unwrap(), 2);
        assert_eq!(db.add_tag_to(&two, tag).unwrap(), 0, "already tagged");
        db.set_read_state(&two, ReadState::Unread).unwrap();
        let before = db.load().unwrap();
        assert_eq!(db.trash_bookmarks(&two).unwrap().bookmarks, 2);
        let after = db.load().unwrap();
        db.revert(&Change::between(&before, &after)).unwrap();
        db.move_bookmarks(&two, None).unwrap();
        let lib = db.load().unwrap();
        assert!(two.iter().all(|id| lib.bookmark(*id).unwrap().folder_id.is_none()));
        assert!(two.iter().all(|id| lib.bookmark(*id).unwrap().read_state == ReadState::Unread));
    }

    #[test]
    fn link_results_are_saved() {
        use crate::linkcheck::CheckResult;
        let mut db = temp_db("links");
        let lib = db.load().unwrap();
        let a = lib.bookmarks[0].id;
        let b = lib.bookmarks[1].id;
        db.save_link_results(&[
            CheckResult {
                id: a,
                status: LinkStatus::Moved,
                code: Some(200),
                final_url: Some("https://new.example/".into()),
                detail: "Now at https://new.example/".into(),
            },
            CheckResult {
                id: b,
                status: LinkStatus::Broken,
                code: Some(404),
                final_url: None,
                detail: "Page not found (404)".into(),
            },
        ])
        .unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmark(a).unwrap().link_status, LinkStatus::Moved);
        assert!(lib.bookmark(b).unwrap().last_checked.is_some());
        assert_eq!(db.use_new_addresses(&[a, b]).unwrap(), 1, "only moved links change");
        db.mark_links_ok(&[b]).unwrap();
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmark(a).unwrap().url, "https://new.example/");
        assert_eq!(lib.bookmark(a).unwrap().link_status, LinkStatus::Ok);
        assert_eq!(lib.bookmark(b).unwrap().link_status, LinkStatus::Ok);
    }

    #[test]
    fn custom_order() {
        let mut db = temp_db("order");
        let lib = db.load().unwrap();
        let gamedev = lib.folders.iter().find(|f| f.name == "Rust gamedev").unwrap().id;
        let order = |db: &Db| -> Vec<Id> {
            let lib = db.load().unwrap();
            let mut v: Vec<&Bookmark> = lib.bookmarks.iter().filter(|b| b.folder_id == Some(gamedev)).collect();
            v.sort_by_key(|b| (b.position, b.added_at, b.id));
            v.iter().map(|b| b.id).collect()
        };
        let first = order(&db);
        assert_eq!(first.len(), 4);
        let mut rev = first.clone();
        rev.reverse();
        db.set_order(Some(gamedev), &rev).unwrap();
        assert_eq!(order(&db), rev);

        // Moving a bookmark in appends it at the end.
        let crates = lib.bookmarks.iter().find(|b| b.folder_id.is_none()).unwrap().id;
        db.move_bookmarks(&[crates], Some(gamedev)).unwrap();
        assert_eq!(*order(&db).last().unwrap(), crates);
    }

    #[test]
    fn tags_are_saved_and_removed() {
        let mut db = temp_db("tags");
        let lib = db.load().unwrap();
        let b = lib.bookmarks.iter().find(|b| b.title == "crates.io").unwrap().clone();
        let tag = db.add_tag("Recipes", 5).unwrap();
        let mut tags = b.tag_ids.clone();
        tags.push(tag);
        db.update_bookmark(
            b.id,
            &BookmarkInput {
                folder_id: b.folder_id,
                title: b.title.clone(),
                url: b.url.clone(),
                notes: "note".into(),
                read_state: ReadState::Unread,
                tag_ids: tags,
            },
        )
        .unwrap();
        let lib = db.load().unwrap();
        let saved = lib.bookmark(b.id).unwrap();
        assert!(saved.tag_ids.contains(&tag));
        assert_eq!(saved.read_state, ReadState::Unread);

        db.delete_tag(tag).unwrap();
        assert!(!db.load().unwrap().bookmark(b.id).unwrap().tag_ids.contains(&tag));
    }

    #[test]
    fn duplicate_keys() {
        assert_eq!(url_key("http://www.Example.com/page/"), url_key("https://example.com/page"));
        assert_eq!(url_key("https://example.com/a?utm_source=x&id=3#top"), url_key("https://example.com/a?id=3"));
        assert_ne!(url_key("https://example.com/a?id=3"), url_key("https://example.com/a?id=4"));
        assert_ne!(url_key("https://example.com/A"), url_key("https://example.com/a"));
    }

    #[test]
    fn import_merges_folders_and_skips_duplicates() {
        use crate::importer::{Link, Node, Root};
        let link = |t: &str, u: &str, tags: &[&str]| {
            Node::Link(Link {
                title: t.into(),
                url: u.into(),
                added_at: None,
                tags: tags.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            })
        };
        let root = Root {
            name: "Bookmarks bar".into(),
            children: vec![
                link("crates (again)", "http://www.crates.io", &[]),
                link("New one", "https://new.example/?utm_source=x", &["Rust", "fresh"]),
                link("Bookmarklet", "javascript:alert(1)", &[]),
                Node::Folder {
                    name: "Empty after dedupe".into(),
                    children: vec![link("dup", "https://crates.io/", &[])],
                },
                Node::Folder { name: "Kept".into(), children: vec![link("k", "https://kept.example/", &[])] },
            ],
        };
        let mut db = temp_db("import");
        let before = db.load().unwrap();
        let opts = ImportOptions { container: Some("Imported from Test"), skip_duplicates: true, tag_colors: None };
        let r = db.import(&[&root], &opts).unwrap();
        assert_eq!((r.added, r.duplicates, r.unsupported), (2, 2, 1));
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), before.bookmarks.len() + 2);
        assert!(lib.bookmarks.iter().any(|b| b.url == "https://new.example/"), "without tracking codes");
        assert!(lib.folders.iter().all(|f| f.name != "Empty after dedupe"));
        assert_eq!(
            lib.folder_path(lib.folders.iter().find(|f| f.name == "Kept").unwrap().id),
            "Imported from Test / Bookmarks bar / Kept"
        );
        // "Rust" matches the existing "rust" tag; "fresh" is created.
        assert_eq!(lib.tags.len(), before.tags.len() + 1);

        // Importing again adds nothing and creates no new folders.
        let r2 = db.import(&[&root], &opts).unwrap();
        assert_eq!((r2.added, r2.folders_created), (0, 0));
        assert_eq!(db.load().unwrap().folders.len(), lib.folders.len());
    }

    #[test]
    fn shortening_addresses() {
        let mut db = temp_db("shorten");
        let id = db.load().unwrap().bookmarks[0].id;
        let set = |db: &Db, url: &str| {
            db.conn
                .execute(
                    "UPDATE bookmarks SET url = ?1, link_status = 1, last_checked = 5 WHERE id = ?2",
                    params![url, id],
                )
                .unwrap();
        };
        let now = |db: &Db| {
            let b = db.load().unwrap().bookmark(id).unwrap().clone();
            (b.url, b.link_status, b.last_checked)
        };
        let page = "https://a.example/x".to_string();
        set(&db, "https://a.example/x?utm_source=n");
        assert_eq!(db.shorten_addresses(&[(id, page.clone())]).unwrap(), 1);
        assert_eq!(now(&db), (page.clone(), LinkStatus::Ok, Some(5)), "the same page: the check still counts");
        assert_eq!(db.shorten_addresses(&[(id, page.clone())]).unwrap(), 0);
        set(&db, "https://a.example/x?lang=en");
        db.shorten_addresses(&[(id, page.clone())]).unwrap();
        assert_eq!(now(&db), (page, LinkStatus::Unchecked, None));

        assert_eq!(db.address_to_save("https://a.example/?fbclid=1"), "https://a.example/");
        db.set_setting("clean_links", "off").unwrap();
        assert_eq!(db.address_to_save("https://a.example/?fbclid=1"), "https://a.example/?fbclid=1");
    }

    #[test]
    fn url_helpers() {
        assert_eq!(domain_of("https://www.Example.com:8080/a?b#c"), "example.com");
        assert_eq!(domain_of("docs.rs/macroquad"), "docs.rs");
        assert_eq!(normalize_url("  example.com "), "https://example.com");
        assert_eq!(normalize_url("http://x.org"), "http://x.org");
    }
}
