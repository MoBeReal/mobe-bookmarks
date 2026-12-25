//! Automatic copies of the database, kept in a "Backups" folder next to it.
//!
//! A backup is made once a day when the app starts, before each import, before the Trash is
//! emptied or a folder is deleted forever, before restoring a backup or installing an update, and
//! on request.
//! The newest `KEEP_DAILY` daily backups are kept, and the newest `KEEP_OTHERS` of the rest.
//! They are counted apart, so a day with many deletes or imports never pushes out the daily ones.
//!
//! The same backups can also be copied to a second folder (another drive, or one that syncs
//! such as OneDrive), so they survive a broken disk.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};

use crate::db::Db;

const KEEP_DAILY: usize = 30;
const KEEP_OTHERS: usize = 20;

/// Setting: the folder chosen for a second copy of the backups. Empty or missing: none.
pub const SECOND_FOLDER: &str = "backup_folder";

#[derive(Clone, Debug)]
pub struct Backup {
    pub path: PathBuf,
    pub created: DateTime<Local>,
    pub bytes: u64,
    /// Why it was made: "daily", "before import", "manual"…
    pub reason: String,
    /// Only in the second folder, not in the usual one.
    pub second: bool,
}

impl Backup {
    fn is_daily(&self) -> bool {
        self.reason == label("daily")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Daily,
    BeforeImport,
    BeforeDeletingForever,
    BeforeRestore,
    BeforeUpdate,
    Manual,
}

impl Reason {
    fn slug(self) -> &'static str {
        match self {
            Reason::Daily => "daily",
            Reason::BeforeImport => "before-import",
            Reason::BeforeDeletingForever => "before-deleting",
            Reason::BeforeRestore => "before-restore",
            Reason::BeforeUpdate => "before-update",
            Reason::Manual => "manual",
        }
    }
}

fn label(slug: &str) -> String {
    match slug {
        "daily" => "Daily",
        "before-import" => "Before an import",
        "before-deleting" => "Before deleting for good",
        "before-restore" => "Before restoring a backup",
        "before-update" => "Before an update",
        "manual" => "Made by you",
        other => other,
    }
    .to_string()
}

pub fn folder(db_path: &Path) -> PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join("Backups")
}

/// The second folder for backups, if one was chosen.
pub fn second_folder(db: &Db) -> Option<PathBuf> {
    db.setting(SECOND_FOLDER).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// All backups, newest first.
pub fn list(db_path: &Path) -> Vec<Backup> {
    list_in(&folder(db_path))
}

/// All backups, with those that are only in the second folder, newest first.
pub fn list_both(db_path: &Path, second: Option<&Path>) -> Vec<Backup> {
    let mut v = list(db_path);
    let Some(second) = second else { return v };
    let here: HashSet<OsString> = v.iter().filter_map(|b| b.path.file_name()).map(|n| n.to_os_string()).collect();
    v.extend(
        list_in(second)
            .into_iter()
            .filter(|b| b.path.file_name().is_some_and(|n| !here.contains(n)))
            .map(|b| Backup { second: true, ..b }),
    );
    v.sort_by_key(|b| std::cmp::Reverse(b.created));
    v
}

fn list_in(dir: &Path) -> Vec<Backup> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<Backup> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            // bookmarks-2026-12-19-013102-daily.db
            let rest = name.strip_prefix("bookmarks-")?.strip_suffix(".db")?;
            let reason = rest.get(18..).unwrap_or("").to_string();
            let meta = e.metadata().ok()?;
            // The name says when; a copied file may have another date.
            let created = rest
                .get(..17)
                .and_then(|t| NaiveDateTime::parse_from_str(t, "%Y-%m-%d-%H%M%S").ok())
                .and_then(|t| Local.from_local_datetime(&t).earliest())
                .unwrap_or_else(|| meta.modified().unwrap_or(SystemTime::UNIX_EPOCH).into());
            Some(Backup { path, created, bytes: meta.len(), reason: label(&reason), second: false })
        })
        .collect();
    v.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.path.cmp(&a.path)));
    v
}

/// Makes a backup now. Returns its path.
pub fn make(db: &Db, reason: Reason) -> Result<PathBuf, String> {
    let dir = folder(db.path());
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create the backups folder: {e}"))?;
    let stamp = Local::now().format("%Y-%m-%d-%H%M%S");
    let mut path = dir.join(format!("bookmarks-{stamp}-{}.db", reason.slug()));
    // Two backups in the same second (rare): add a counter.
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("bookmarks-{stamp}-{}-{n}.db", reason.slug()));
        n += 1;
    }
    db.backup_to(&path).map_err(|e| format!("Could not make a backup: {e}"))?;
    prune(&folder(db.path()));
    Ok(path)
}

/// Makes the daily backup if there isn't one from today yet.
pub fn daily(db: &Db) -> Result<Option<PathBuf>, String> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let done = list(db.path()).iter().any(|b| {
        b.is_daily()
            && b.path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("bookmarks-{today}")))
    });
    if done { Ok(None) } else { make(db, Reason::Daily).map(Some) }
}

/// The backups to keep, of a list with the newest first.
fn keep(all: Vec<Backup>) -> (Vec<Backup>, Vec<Backup>) {
    let (mut daily, mut others) = (0, 0);
    all.into_iter().partition(|b| {
        let (n, max) = if b.is_daily() { (&mut daily, KEEP_DAILY) } else { (&mut others, KEEP_OTHERS) };
        *n += 1;
        *n <= max
    })
}

fn prune(dir: &Path) {
    for old in keep(list_in(dir)).1 {
        let _ = fs::remove_file(old.path);
    }
}

/// Copies the backups that `second` doesn't have yet, and removes its old ones. Returns how many
/// were copied.
fn copy_missing(main: &Path, second: &Path) -> Result<usize, String> {
    // Not created when it is gone: a drive that isn't plugged in must not be mistaken for a folder.
    if !second.is_dir() {
        return Err("the folder can\u{2019}t be found".into());
    }
    let there = list_in(second);
    let has: HashSet<OsString> = there.iter().filter_map(|b| b.path.file_name()).map(|n| n.to_os_string()).collect();
    let here = list_in(main);
    let ours: HashSet<PathBuf> = here.iter().map(|b| b.path.clone()).collect();
    // Of both together, so nothing is copied only to be removed again.
    let mut all: Vec<Backup> =
        here.into_iter().filter(|b| b.path.file_name().is_some_and(|n| !has.contains(n))).chain(there).collect();
    all.sort_by_key(|b| std::cmp::Reverse(b.created));
    let (kept, old) = keep(all);
    let mut n = 0;
    for b in kept.iter().filter(|b| ours.contains(&b.path)) {
        let Some(name) = b.path.file_name() else { continue };
        // Under another name first, so a half-copied file is never taken for a backup.
        let temp = second.join(format!("{}.part", name.to_string_lossy()));
        let copied = fs::copy(&b.path, &temp).and_then(|_| fs::rename(&temp, second.join(name)));
        if let Err(e) = copied {
            let _ = fs::remove_file(&temp);
            // Removed here meanwhile, to make room for a newer one: nothing is wrong.
            if !b.path.is_file() {
                continue;
            }
            return Err(e.to_string());
        }
        n += 1;
    }
    for b in old.iter().filter(|b| !ours.contains(&b.path)) {
        let _ = fs::remove_file(&b.path);
    }
    Ok(n)
}

/// Copies backups to the second folder in the background: it may be on a slow or sleeping drive.
#[derive(Default)]
pub struct SecondCopy {
    running: Option<Receiver<Result<usize, String>>>,
    /// Asked for again while running.
    again: Option<(PathBuf, PathBuf)>,
    /// How the last one went.
    pub last: Option<Result<usize, String>>,
}

impl SecondCopy {
    pub fn start(&mut self, db: &Db) {
        let Some(second) = second_folder(db) else {
            *self = Self::default();
            return;
        };
        let job = (folder(db.path()), second);
        if self.running.is_some() {
            self.again = Some(job);
        } else {
            self.run(job);
        }
    }

    fn run(&mut self, (main, second): (PathBuf, PathBuf)) {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(copy_missing(&main, &second));
        });
        self.running = Some(rx);
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// The result, once, when a run has finished.
    pub fn poll(&mut self) -> Option<Result<usize, String>> {
        let done = match self.running.as_ref()?.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("it stopped unexpectedly".into()),
        };
        self.running = None;
        if let Some(job) = self.again.take() {
            self.run(job);
            return None;
        }
        self.last = Some(done.clone());
        Some(done)
    }
}

/// Whether backups can be copied to `dir`: an existing folder that isn't where they already are.
pub fn check_second(db_path: &Path, dir: &Path) -> Result<(), String> {
    let same = |a: &Path, b: &Path| match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    if same(dir, &folder(db_path)) {
        return Err("The backups are already in that folder. Choose another one.".into());
    }
    let test = dir.join("mobe-bookmarks-test.part");
    fs::write(&test, "test").map_err(|e| format!("Files can\u{2019}t be saved in that folder: {e}"))?;
    let _ = fs::remove_file(test);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_and_restore() {
        let dir = std::env::temp_dir().join(format!("mobe-backups-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (mut db, _) = Db::open(&dir.join("bookmarks.db")).unwrap();
        db.seed_samples().unwrap();
        let before = db.load().unwrap().bookmarks.len();

        assert!(daily(&db).unwrap().is_some());
        assert!(daily(&db).unwrap().is_none(), "only one daily backup per day");
        let all = list(db.path());
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].reason, "Daily");

        // Change things, then restore the backup.
        let ids: Vec<_> = db.load().unwrap().bookmarks.iter().map(|b| b.id).collect();
        let r = db.trash_bookmarks(&ids).unwrap();
        db.empty_trash().unwrap();
        assert_eq!(db.load().unwrap().bookmarks.len(), 0);
        let _ = r;
        db.restore_from(&all[0].path).unwrap();
        assert_eq!(db.load().unwrap().bookmarks.len(), before);
        assert!(db.setting("missing").is_none(), "upgraded database still works");

        // Old backups are removed beyond the limit.
        for _ in 0..(KEEP_OTHERS + 3) {
            make(&db, Reason::Manual).unwrap();
        }
        let count = |daily| list(db.path()).iter().filter(|b| b.is_daily() == daily).count();
        assert_eq!((count(true), count(false)), (1, KEEP_OTHERS), "the daily one is still there");
        drop(db);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn daily_backups_are_kept_apart() {
        let dir = std::env::temp_dir().join(format!("mobe-backups-days-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for d in 1..=31 {
            for m in ["10", "12"] {
                fs::write(dir.join(format!("bookmarks-2026-{m}-{d:02}-090000-daily.db")), "x").unwrap();
            }
            fs::write(dir.join(format!("bookmarks-2027-01-{d:02}-100000-before-deleting.db")), "x").unwrap();
        }
        fs::write(dir.join("my own file.db"), "x").unwrap();
        prune(&dir);
        let left = list_in(&dir);
        let daily: Vec<_> = left.iter().filter(|b| b.is_daily()).collect();
        assert_eq!((daily.len(), left.len()), (KEEP_DAILY, KEEP_DAILY + KEEP_OTHERS));
        assert_eq!(daily.last().unwrap().created.format("%Y-%m-%d").to_string(), "2026-12-02");
        assert!(dir.join("my own file.db").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn second_folder_gets_the_same_backups() {
        let dir = std::env::temp_dir().join(format!("mobe-backups-second-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let second = dir.join("Other drive");
        fs::create_dir_all(&second).unwrap();
        let (db, _) = Db::open(&dir.join("bookmarks.db")).unwrap();
        let mut copy = SecondCopy::default();
        copy.start(&db);
        assert!(!copy.busy(), "nothing chosen");
        let finish = |copy: &mut SecondCopy| {
            loop {
                if let Some(r) = copy.poll() {
                    return r;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };

        make(&db, Reason::Daily).unwrap();
        assert!(check_second(db.path(), &folder(db.path())).is_err());
        assert!(check_second(db.path(), &dir.join("Missing")).is_err());
        check_second(db.path(), &second).unwrap();
        db.set_setting(SECOND_FOLDER, &second.to_string_lossy()).unwrap();
        copy.start(&db);
        assert_eq!(finish(&mut copy), Ok(1));
        make(&db, Reason::Manual).unwrap();
        copy.start(&db);
        copy.start(&db);
        assert_eq!(finish(&mut copy), Ok(0), "the second run finds nothing left to do");
        assert_eq!(list_in(&second).len(), 2);
        assert!(fs::read_dir(&second).unwrap().flatten().all(|e| e.path().extension().is_some_and(|x| x == "db")));
        assert_eq!(list_both(db.path(), Some(&second)).len(), 2, "each one is listed once");

        // A new computer, or a lost disk: they are still offered from the second folder.
        fs::remove_dir_all(folder(db.path())).unwrap();
        let left = list_both(db.path(), Some(&second));
        assert!(left.len() == 2 && left.iter().all(|b| b.second));

        // The drive isn't there: that is said, and no folder is made in its place.
        fs::remove_dir_all(&second).unwrap();
        copy.start(&db);
        assert!(finish(&mut copy).is_err());
        assert!(!second.exists());
        drop(db);
        let _ = fs::remove_dir_all(&dir);
    }
}
