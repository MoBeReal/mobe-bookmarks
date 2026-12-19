//! Automatic copies of the database, kept in a "Backups" folder next to it.
//!
//! A backup is made once a day when the app starts, before each import, before the Trash is
//! emptied or something is deleted forever, before restoring a backup, and on request.
//! The newest `KEEP` backups are kept; older ones are removed.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};

use crate::db::Db;

const KEEP: usize = 30;

#[derive(Clone, Debug)]
pub struct Backup {
    pub path: PathBuf,
    pub created: DateTime<Local>,
    pub bytes: u64,
    /// Why it was made: "daily", "before import", "manual"…
    pub reason: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Daily,
    BeforeImport,
    BeforeDeletingForever,
    BeforeRestore,
    Manual,
}

impl Reason {
    fn slug(self) -> &'static str {
        match self {
            Reason::Daily => "daily",
            Reason::BeforeImport => "before-import",
            Reason::BeforeDeletingForever => "before-deleting",
            Reason::BeforeRestore => "before-restore",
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
        "manual" => "Made by you",
        other => other,
    }
    .to_string()
}

pub fn folder(db_path: &Path) -> PathBuf {
    db_path.parent().unwrap_or(Path::new(".")).join("Backups")
}

/// All backups, newest first.
pub fn list(db_path: &Path) -> Vec<Backup> {
    let Ok(entries) = fs::read_dir(folder(db_path)) else { return Vec::new() };
    let mut v: Vec<Backup> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_string_lossy().into_owned();
            // bookmarks-2026-12-19-013102-daily.db
            let rest = name.strip_prefix("bookmarks-")?.strip_suffix(".db")?;
            let reason = rest.get(18..).unwrap_or("").to_string();
            let meta = e.metadata().ok()?;
            let created: DateTime<Local> = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH).into();
            Some(Backup { path, created, bytes: meta.len(), reason: label(&reason) })
        })
        .collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.created));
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
    prune(db.path());
    Ok(path)
}

/// Makes the daily backup if there isn't one from today yet.
pub fn daily(db: &Db) -> Result<Option<PathBuf>, String> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let done = list(db.path()).iter().any(|b| {
        b.reason == label("daily")
            && b.path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("bookmarks-{today}")))
    });
    if done { Ok(None) } else { make(db, Reason::Daily).map(Some) }
}

fn prune(db_path: &Path) {
    for old in list(db_path).into_iter().skip(KEEP) {
        let _ = fs::remove_file(old.path);
    }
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
        for _ in 0..(KEEP + 3) {
            make(&db, Reason::Manual).unwrap();
        }
        assert_eq!(list(db.path()).len(), KEEP);
        let _ = fs::remove_dir_all(&dir);
    }
}
