//! The protected folder: a library of its own, kept encrypted inside the database and opened
//! with a PIN.
//!
//! What is in it is never in the ordinary tables. So nothing that reads those (lists, searches,
//! counts, exports, the browser helper) can come across it, and backups hold it encrypted.
//!
//! While it is open, it is a small SQLite database in memory with the same tables as the main
//! one. After each change it is encrypted as a whole with a random key (AES-256-GCM) and written
//! to the table `vault`. That key is there twice, encrypted with the PIN and with the recovery
//! code, both slowed down by Argon2id. A short PIN can still be guessed by someone who has the
//! file and enough time; a longer one can't.

use std::collections::{HashMap, HashSet};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::json;

use crate::db::{Db, Id, connect, domain_of, next_position};

pub const DEFAULT_NAME: &str = "Protected folder";
/// The shortest PIN that is accepted.
pub const MIN_PIN: usize = 4;

/// Wrong PINs that can be tried in a row before each next one has to wait.
const FREE_TRIES: i64 = 5;
const LONGEST_WAIT: i64 = 5 * 60;

/// How much work it is to try one PIN: memory in KB, and rounds.
const WORK: (u32, u32) = if cfg!(test) { (64, 1) } else { (64 * 1024, 3) };

/// What an encrypted text is for, so one can't be put in the place of another.
const FOR_KEY: &[u8] = b"mobe vault key";
const FOR_DATA: &[u8] = b"mobe vault data";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Pin,
    RecoveryCode,
}

impl Lock {
    fn column(self) -> &'static str {
        match self {
            Lock::Pin => "pin",
            Lock::RecoveryCode => "code",
        }
    }

    /// The same whatever way it was typed.
    fn tidy(self, text: &str) -> String {
        match self {
            Lock::Pin => text.trim().to_string(),
            Lock::RecoveryCode => text
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .map(|c| match c.to_ascii_uppercase() {
                    'O' => '0',
                    'I' | 'L' => '1',
                    c => c,
                })
                .collect(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum OpenError {
    /// Not the right PIN or code.
    Wrong,
    /// Too many wrong PINs: this many seconds to wait.
    Wait(i64),
    Other(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Wrong => f.write_str("That isn\u{2019}t right. Try again."),
            OpenError::Wait(s) if *s < 60 => write!(f, "Too many wrong PINs. Try again in {s} seconds."),
            OpenError::Wait(s) => write!(f, "Too many wrong PINs. Try again in {} minutes.", s.div_euclid(60) + 1),
            OpenError::Other(e) => f.write_str(e),
        }
    }
}

impl From<rusqlite::Error> for OpenError {
    fn from(e: rusqlite::Error) -> Self {
        OpenError::Other(format!("The protected folder could not be used: {e}"))
    }
}

/// The protected folder while it is open: what it takes to save it again.
pub struct Unlocked {
    key: [u8; 32],
    /// Of the saved copy this one comes from, to notice when something else has replaced it.
    revision: i64,
    /// `total_changes` of its database when it was last saved.
    saved: u64,
}

impl Drop for Unlocked {
    fn drop(&mut self) {
        self.key = [0; 32];
        std::hint::black_box(&self.key);
    }
}

/// What to move into the protected folder, or out of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// Bookmarks and notes.
    Items(Vec<Id>),
    /// A folder with everything in it.
    Folder(Id),
}

// ---- encryption -------------------------------------------------------------------

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "Windows gave no random numbers".to_string())?;
    Ok(bytes)
}

fn cipher(key: &[u8; 32]) -> Result<LessSafeKey, String> {
    UnboundKey::new(&AES_256_GCM, key).map(LessSafeKey::new).map_err(|_| "Could not prepare the encryption".into())
}

/// The nonce, then the encrypted bytes.
fn encrypt(key: &[u8; 32], purpose: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    let nonce = random::<NONCE_LEN>()?;
    let mut bytes = plain.to_vec();
    cipher(key)?
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(purpose), &mut bytes)
        .map_err(|_| "Could not encrypt".to_string())?;
    Ok([&nonce[..], &bytes].concat())
}

/// None: another key, or the bytes were changed.
fn decrypt(key: &[u8; 32], purpose: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, bytes) = sealed.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut bytes = bytes.to_vec();
    let n = cipher(key).ok()?.open_in_place(nonce, Aad::from(purpose), &mut bytes).ok()?.len();
    bytes.truncate(n);
    Some(bytes)
}

fn stretch(secret: &str, salt: &[u8], (memory, rounds): (u32, u32)) -> Result<[u8; 32], String> {
    let failed = |e: argon2::Error| format!("Could not work with the PIN: {e}");
    let params = Params::new(memory, rounds, 1, Some(32)).map_err(failed)?;
    let mut key = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret.as_bytes(), salt, &mut key)
        .map_err(failed)?;
    Ok(key)
}

/// The vault's key, encrypted with a PIN or recovery code.
fn wrap(key: &[u8; 32], lock: Lock, secret: &str) -> Result<String, String> {
    let salt = random::<16>()?;
    let sealed = encrypt(&stretch(&lock.tidy(secret), &salt, WORK)?, FOR_KEY, key)?;
    Ok(json!({ "memory": WORK.0, "rounds": WORK.1, "salt": BASE64.encode(salt), "key": BASE64.encode(sealed) })
        .to_string())
}

/// None: not the right PIN or code.
fn unwrap(wrapped: &str, lock: Lock, secret: &str) -> Result<Option<[u8; 32]>, String> {
    let damaged = || "The protected folder is damaged. Restore a backup.".to_string();
    let v: serde_json::Value = serde_json::from_str(wrapped).map_err(|_| damaged())?;
    let bytes = |name: &str| v[name].as_str().and_then(|s| BASE64.decode(s).ok()).ok_or_else(damaged);
    let number = |name: &str| v[name].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(damaged);
    let work = (number("memory")?, number("rounds")?);
    // More than any version of the app uses: it would only make the app hang.
    if work.0 > 1024 * 1024 || work.1 > 100 {
        return Err(damaged());
    }
    let key = stretch(&lock.tidy(secret), &bytes("salt")?, work)?;
    Ok(decrypt(&key, FOR_KEY, &bytes("key")?).and_then(|k| k.try_into().ok()))
}

/// Twenty letters and digits, without those that look alike: "7KQF-2M9X-…".
fn new_code() -> Result<String, String> {
    const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let letters: Vec<u8> = random::<20>()?.iter().map(|b| LETTERS[usize::from(b % 32)]).collect();
    Ok(letters.chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("-"))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Seconds until the next PIN can be tried.
fn wait_left(wrong: i64, wrong_at: i64, now: i64) -> i64 {
    if wrong < FREE_TRIES {
        return 0;
    }
    let wait = (30 << (wrong - FREE_TRIES).min(10)).min(LONGEST_WAIT);
    // Never longer than that, also when the computer's clock was set back.
    (wrong_at + wait - now).clamp(0, wait)
}

// ---- the table `vault` ------------------------------------------------------------

impl Db {
    /// What the protected folder is called. None: there isn't one.
    pub fn vault_name(&self) -> rusqlite::Result<Option<String>> {
        self.conn.query_row("SELECT name FROM vault", [], |r| r.get(0)).optional()
    }

    pub fn rename_vault(&self, name: &str) -> rusqlite::Result<()> {
        self.conn.execute("UPDATE vault SET name = ?1", [name]).map(|_| ())
    }

    /// Makes an empty protected folder. Returns it open, with its recovery code.
    pub fn create_vault(&mut self, name: &str, pin: &str) -> Result<(Unlocked, Db, String), String> {
        let key = random::<32>()?;
        let code = new_code()?;
        let mut inside = Db::in_memory(None).map_err(|e| e.to_string())?;
        let data = encrypt(&key, FOR_DATA, &inside.bytes()?)?;
        let (pin, wrapped) = (wrap(&key, Lock::Pin, pin)?, wrap(&key, Lock::RecoveryCode, &code)?);
        self.conn
            .execute(
                "INSERT INTO vault (id, name, revision, pin, code, data) VALUES (1, ?1, ?2, ?3, ?4, ?5)",
                params![name, i64::from_ne_bytes(random()?), pin, wrapped, data],
            )
            .map_err(|e| format!("Could not save: {e}"))?;
        let revision = self.vault_revision().map_err(|e| e.to_string())?;
        Ok((Unlocked { key, revision, saved: inside.conn.total_changes() }, inside, code))
    }

    fn vault_revision(&self) -> rusqlite::Result<i64> {
        self.conn.query_row("SELECT revision FROM vault", [], |r| r.get(0))
    }

    /// The vault's key, for the right PIN or recovery code. Counts wrong PINs.
    fn vault_key(&self, lock: Lock, secret: &str) -> Result<[u8; 32], OpenError> {
        let (wrapped, wrong, wrong_at): (String, i64, i64) =
            self.conn.query_row(&format!("SELECT {}, wrong, wrong_at FROM vault", lock.column()), [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        // The recovery code is too long to guess.
        let wait = if lock == Lock::Pin { wait_left(wrong, wrong_at, now()) } else { 0 };
        if wait > 0 {
            return Err(OpenError::Wait(wait));
        }
        match unwrap(&wrapped, lock, secret).map_err(OpenError::Other)? {
            Some(key) => {
                if wrong > 0 {
                    self.conn.execute("UPDATE vault SET wrong = 0", [])?;
                }
                Ok(key)
            }
            None => {
                if lock == Lock::Pin {
                    self.conn.execute("UPDATE vault SET wrong = wrong + 1, wrong_at = ?1", [now()])?;
                }
                Err(OpenError::Wrong)
            }
        }
    }

    /// Opens the protected folder.
    pub fn open_vault(&self, lock: Lock, secret: &str) -> Result<(Unlocked, Db), OpenError> {
        let key = self.vault_key(lock, secret)?;
        let (revision, data): (i64, Vec<u8>) =
            self.conn.query_row("SELECT revision, data FROM vault", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let bytes = decrypt(&key, FOR_DATA, &data)
            .ok_or_else(|| OpenError::Other("The protected folder is damaged. Restore a backup.".into()))?;
        let inside = Db::in_memory(Some(&bytes))?;
        Ok((Unlocked { key, revision, saved: inside.conn.total_changes() }, inside))
    }

    /// Sets a new PIN. `lock` and `secret`: the PIN until now, or the recovery code.
    pub fn change_pin(&self, lock: Lock, secret: &str, new: &str) -> Result<(), OpenError> {
        let key = self.vault_key(lock, secret)?;
        let pin = wrap(&key, Lock::Pin, new).map_err(OpenError::Other)?;
        self.conn.execute("UPDATE vault SET pin = ?1, wrong = 0", [pin])?;
        Ok(())
    }

    /// Makes a new recovery code; the one until now no longer works.
    pub fn change_code(&self, pin: &str) -> Result<String, OpenError> {
        let key = self.vault_key(Lock::Pin, pin)?;
        let code = new_code().map_err(OpenError::Other)?;
        let wrapped = wrap(&key, Lock::RecoveryCode, &code).map_err(OpenError::Other)?;
        self.conn.execute("UPDATE vault SET code = ?1", [wrapped])?;
        Ok(code)
    }

    pub fn delete_vault(&self) -> rusqlite::Result<()> {
        self.conn.execute("DELETE FROM vault", [])?;
        self.forget_deleted()
    }

    /// Whether the saved copy is no longer the one this came from.
    pub fn vault_replaced(&self, open: &Unlocked) -> bool {
        matches!(self.conn.query_row("SELECT revision FROM vault", [], |r| r.get(0)).optional(), Ok(r) if r != Some(open.revision))
    }

    /// Whether `inside` has changed since it was saved.
    pub fn vault_changed(open: &Unlocked, inside: &Db) -> bool {
        inside.conn.total_changes() != open.saved
    }

    /// Saves the protected folder, along with what `also` does to the main database: either both
    /// happen or neither.
    pub fn save_vault(
        &mut self,
        open: &mut Unlocked,
        inside: &mut Db,
        also: impl FnOnce(&Transaction) -> rusqlite::Result<()>,
    ) -> Result<(), String> {
        let changes = inside.conn.total_changes();
        let data = encrypt(&open.key, FOR_DATA, &inside.bytes()?)?;
        let failed = |e: rusqlite::Error| format!("The protected folder could not be saved: {e}");
        let tx = self.conn.transaction().map_err(failed)?;
        let n = tx
            .execute(
                "UPDATE vault SET data = ?1, revision = ?2 WHERE revision = ?3",
                params![data, open.revision.wrapping_add(1), open.revision],
            )
            .map_err(failed)?;
        if n == 0 {
            return Err("The protected folder was changed in another window.".into());
        }
        also(&tx).map_err(failed)?;
        tx.commit().map_err(failed)?;
        open.revision = open.revision.wrapping_add(1);
        open.saved = changes;
        Ok(())
    }

    /// Moves bookmarks, notes or a folder into the protected folder. If this fails, nothing has
    /// changed on disk, but `inside` must be thrown away.
    pub fn move_into_vault(&mut self, open: &mut Unlocked, inside: &mut Db, what: &What) -> Result<(), String> {
        let failed = |e: rusqlite::Error| format!("Could not move it: {e}");
        let load = Load::find(&self.conn, what).map_err(failed)?;
        let tx = inside.conn.transaction().map_err(failed)?;
        load.copy(&self.conn, &tx).map_err(failed)?;
        tx.commit().map_err(failed)?;
        self.save_vault(open, inside, |tx| {
            load.remove(tx)?;
            // The title of what was last saved from the browser may be one of these.
            tx.execute("UPDATE settings SET value = '' WHERE key = ?1", [crate::bridge::LAST_SAVED_SETTING])?;
            Ok(())
        })?;
        // It has happened by now, whether or not this works.
        let _ = self.forget_deleted();
        Ok(())
    }

    /// The other way: back to the ordinary bookmarks. As with `move_into_vault`, `inside` must be
    /// thrown away if this fails.
    pub fn move_out_of_vault(&mut self, open: &mut Unlocked, inside: &mut Db, what: &What) -> Result<(), String> {
        let failed = |e: rusqlite::Error| format!("Could not move it: {e}");
        let load = Load::find(&inside.conn, what).map_err(failed)?;
        // Read apart, as what is moved is already gone from `inside` when it is saved.
        let mut between = Db::in_memory(None).map_err(failed)?;
        let tx = between.conn.transaction().map_err(failed)?;
        load.copy(&inside.conn, &tx).map_err(failed)?;
        tx.commit().map_err(failed)?;
        let tx = inside.conn.transaction().map_err(failed)?;
        load.remove(&tx).map_err(failed)?;
        tx.commit().map_err(failed)?;
        self.save_vault(open, inside, |tx| Load::all(&between.conn)?.copy(&between.conn, tx))
    }

    /// Deleted things are overwritten in the database file, but not what versions before 0.17
    /// deleted or changed: writing the file again leaves that out. Then the journal next to it is
    /// emptied.
    fn forget_deleted(&self) -> rusqlite::Result<()> {
        let written = self.conn.execute_batch("VACUUM");
        self.conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        written
    }
}

// ---- moving -----------------------------------------------------------------------

const COLUMNS: &str = "title, url, notes, read_state, link_status, last_checked, added_at, deleted_at, check_code, \
                       check_detail, final_url, original_url";

/// What goes from one database to the other.
struct Load {
    /// The folders, each after the one it is in.
    folders: Vec<Id>,
    bookmarks: Vec<Id>,
}

fn column<T: rusqlite::types::FromSql>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<T>> {
    conn.prepare_cached(sql)?.query_map(params, |r| r.get(0))?.collect()
}

fn domains(conn: &Connection) -> rusqlite::Result<HashSet<String>> {
    let urls: Vec<String> = column(conn, "SELECT IFNULL(original_url, url) FROM bookmarks WHERE url <> ''", [])?;
    Ok(urls.iter().map(|u| domain_of(u)).collect())
}

impl Load {
    fn find(conn: &Connection, what: &What) -> rusqlite::Result<Load> {
        match what {
            What::Items(ids) => {
                let mut bookmarks = Vec::new();
                for id in ids {
                    bookmarks.extend(column::<Id>(conn, "SELECT id FROM bookmarks WHERE id = ?1", [id])?);
                }
                Ok(Load { folders: Vec::new(), bookmarks })
            }
            // With what was deleted from it: that would stay in the ordinary Trash otherwise.
            What::Folder(id) => {
                let mut folders: Vec<Id> = column(conn, "SELECT id FROM folders WHERE id = ?1", [id])?;
                let mut bookmarks = Vec::new();
                let mut i = 0;
                while i < folders.len() {
                    folders.extend(column::<Id>(conn, "SELECT id FROM folders WHERE parent_id = ?1", [folders[i]])?);
                    let sql = "SELECT id FROM bookmarks WHERE folder_id = ?1 ORDER BY position, added_at, id";
                    bookmarks.extend(column::<Id>(conn, sql, [folders[i]])?);
                    i += 1;
                }
                Ok(Load { folders, bookmarks })
            }
        }
    }

    fn all(conn: &Connection) -> rusqlite::Result<Load> {
        let mut load = Load { folders: Vec::new(), bookmarks: Vec::new() };
        for id in column(conn, "SELECT id FROM folders WHERE parent_id IS NULL", [])? {
            let part = Load::find(conn, &What::Folder(id))?;
            load.folders.extend(part.folders);
            load.bookmarks.extend(part.bookmarks);
        }
        let sql = "SELECT id FROM bookmarks WHERE folder_id IS NULL ORDER BY position, added_at, id";
        load.bookmarks.extend(column::<Id>(conn, sql, [])?);
        Ok(load)
    }

    fn copy(&self, from: &Connection, to: &Transaction) -> rusqlite::Result<()> {
        let mut folders: HashMap<Id, Id> = HashMap::new();
        for id in &self.folders {
            let (parent, name, deleted): (Option<Id>, String, Option<i64>) =
                from.query_row("SELECT parent_id, name, deleted_at FROM folders WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
            to.execute(
                "INSERT INTO folders (parent_id, name, deleted_at) VALUES (?1, ?2, ?3)",
                params![parent.and_then(|p| folders.get(&p)), name, deleted],
            )?;
            folders.insert(*id, to.last_insert_rowid());
        }

        let mut bookmarks: HashMap<Id, Id> = HashMap::new();
        let n = COLUMNS.split(',').count();
        let marks = vec!["?"; n + 2].join(", ");
        let mut read = from.prepare(&format!("SELECT {COLUMNS}, folder_id FROM bookmarks WHERE id = ?1"))?;
        let mut write =
            to.prepare(&format!("INSERT INTO bookmarks ({COLUMNS}, folder_id, position) VALUES ({marks})"))?;
        for id in &self.bookmarks {
            let mut row: Vec<Value> = read.query_row([id], |r| (0..=n).map(|i| r.get(i)).collect())?;
            let folder = match row[n] {
                Value::Integer(f) => folders.get(&f).copied(),
                _ => None,
            };
            row[n] = folder.into();
            row.push(next_position(to, folder)?.into());
            write.execute(rusqlite::params_from_iter(row))?;
            bookmarks.insert(*id, to.last_insert_rowid());
        }

        for (old, new) in &bookmarks {
            let mut tags = from.prepare_cached(
                "SELECT t.name, t.color FROM tags t JOIN bookmark_tags b ON b.tag_id = t.id WHERE b.bookmark_id = ?1",
            )?;
            let tags = tags.query_map([old], |r| Ok((r.get(0)?, r.get(1)?)))?;
            for tag in tags.collect::<rusqlite::Result<Vec<(String, i64)>>>()? {
                to.execute("INSERT OR IGNORE INTO tags (name, color) VALUES (?1, ?2)", params![tag.0, tag.1])?;
                to.execute(
                    "INSERT OR IGNORE INTO bookmark_tags (bookmark_id, tag_id)
                     SELECT ?1, id FROM tags WHERE name = ?2 COLLATE NOCASE",
                    params![new, tag.0],
                )?;
            }
            // Only those between two things that move.
            for other in column::<Id>(from, "SELECT b FROM connections WHERE a = ?1", [old])? {
                if let Some(other) = bookmarks.get(&other) {
                    connect(to, *new, *other)?;
                }
            }
        }

        // The websites' icons, so they aren't fetched again.
        let here = domains(to)?;
        let mut icons = from.prepare("SELECT domain, png, fetched_at FROM favicons")?;
        let mut rows = icons.query([])?;
        while let Some(r) = rows.next()? {
            let domain: String = r.get(0)?;
            if here.contains(&domain) {
                to.execute(
                    "INSERT OR IGNORE INTO favicons (domain, png, fetched_at) VALUES (?1, ?2, ?3)",
                    params![domain, r.get::<_, Value>(1)?, r.get::<_, Value>(2)?],
                )?;
            }
        }
        Ok(())
    }

    /// Deletes what was copied for good, with the tags and website icons that only it had.
    fn remove(&self, tx: &Transaction) -> rusqlite::Result<()> {
        let before = domains(tx)?;
        let mut tags: HashSet<Id> = HashSet::new();
        for id in &self.bookmarks {
            tags.extend(column::<Id>(tx, "SELECT tag_id FROM bookmark_tags WHERE bookmark_id = ?1", [id])?);
            tx.execute("DELETE FROM bookmarks WHERE id = ?1", [id])?;
        }
        for id in self.folders.iter().rev() {
            tx.execute("DELETE FROM folders WHERE id = ?1", [id])?;
        }
        for id in tags {
            tx.execute(
                "DELETE FROM tags WHERE id = ?1 AND NOT EXISTS (SELECT 1 FROM bookmark_tags WHERE tag_id = ?1)",
                [id],
            )?;
        }
        for domain in before.difference(&domains(tx)?) {
            tx.execute("DELETE FROM favicons WHERE domain = ?1", [domain])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{BookmarkInput, ReadState};

    fn temp_db(name: &str) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("mobe-vault-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        (Db::open(&path).unwrap().0, path)
    }

    fn add(db: &mut Db, folder: Option<Id>, title: &str, url: &str, tags: &[Id]) -> Id {
        db.add_bookmark(&BookmarkInput {
            folder_id: folder,
            title: title.into(),
            url: url.into(),
            notes: format!("about {title}"),
            read_state: ReadState::Unread,
            tag_ids: tags.to_vec(),
        })
        .unwrap()
    }

    fn holds(path: &std::path::Path, text: &str) -> bool {
        ["", "-wal"].iter().any(|ext| {
            let bytes = std::fs::read(format!("{}{ext}", path.display())).unwrap_or_default();
            bytes.windows(text.len()).any(|w| w == text.as_bytes())
        })
    }

    #[test]
    fn pins_and_codes() {
        let (mut db, path) = temp_db("pins");
        assert_eq!(db.vault_name().unwrap(), None);
        let (_, _, code) = db.create_vault("Mine", "2468").unwrap();
        assert!(db.create_vault("Second", "1111").is_err(), "there is only one");
        assert_eq!(db.vault_name().unwrap().as_deref(), Some("Mine"));
        assert!(db.open_vault(Lock::Pin, " 2468 ").is_ok());
        assert_eq!(db.open_vault(Lock::Pin, "2469").err(), Some(OpenError::Wrong));
        let sloppy = code.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
        assert!(db.open_vault(Lock::RecoveryCode, &sloppy).is_ok());
        assert!(db.open_vault(Lock::RecoveryCode, "2468").is_err());

        // A forgotten PIN; the code still works afterwards, until there is a new one.
        db.change_pin(Lock::RecoveryCode, &code, "new pin").unwrap();
        assert!(db.open_vault(Lock::Pin, "2468").is_err());
        assert!(db.open_vault(Lock::Pin, "new pin").is_ok());
        let newer = db.change_code("new pin").unwrap();
        assert!(db.open_vault(Lock::RecoveryCode, &code).is_err());
        assert!(db.open_vault(Lock::RecoveryCode, &newer).is_ok());

        // Guessing: also after a restart, the right one has to wait then.
        for _ in 0..FREE_TRIES {
            assert_eq!(db.open_vault(Lock::Pin, "0000").err(), Some(OpenError::Wrong));
        }
        let db = Db::open(&path).unwrap().0;
        assert!(matches!(db.open_vault(Lock::Pin, "new pin"), Err(OpenError::Wait(1..=30))));
        assert!(db.open_vault(Lock::RecoveryCode, &newer).is_ok(), "the code doesn't");
        assert!(db.open_vault(Lock::Pin, "new pin").is_ok(), "and it ends the wait");
        assert_eq!((wait_left(4, 100, 100), wait_left(5, 100, 100), wait_left(6, 100, 130)), (0, 30, 30));
        assert_eq!((wait_left(60, 100, 100), wait_left(9, 100, 0)), (LONGEST_WAIT, LONGEST_WAIT));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn moving_in_and_out() {
        let (mut db, path) = temp_db("moving");
        let outer = db.add_folder(None, "Zebra folder").unwrap();
        let inner = db.add_folder(Some(outer), "Yak folder").unwrap();
        let (shared, only) = (db.add_tag("shared", 1).unwrap(), db.add_tag("Quokka tag", 3).unwrap());
        let stays = add(&mut db, None, "Stays", "https://stays.example/", &[shared]);
        let a = add(&mut db, Some(outer), "Walrus page", "https://walrus.example/a", &[shared, only]);
        let b = add(&mut db, Some(inner), "Narwhal note", "", &[]);
        let gone = add(&mut db, Some(inner), "Ocelot page", "https://ocelot.example/", &[]);
        db.trash_bookmarks(&[gone]).unwrap();
        db.connect_all(&[a, b, stays]).unwrap();
        db.add_collection("Trip", "", 0, &[a, stays]).unwrap();
        db.save_favicons(&[("walrus.example".into(), Some(vec![1])), ("stays.example".into(), Some(vec![2]))]).unwrap();
        db.set_setting(crate::bridge::LAST_SAVED_SETTING, "1\tSaved from your browser: Walrus page").unwrap();

        // What an older version left behind in the file when it deleted something.
        db.conn.execute_batch("PRAGMA secure_delete = OFF").unwrap();
        let old: Vec<Id> =
            (0..40).map(|_| add(&mut db, None, "Walrus before", "https://walrus.example/old", &[])).collect();
        for id in old {
            db.conn.execute("DELETE FROM bookmarks WHERE id = ?1", [id]).unwrap();
        }
        db.conn.execute_batch("PRAGMA secure_delete = ON").unwrap();

        let (mut open, mut inside, _) = db.create_vault("Secret", "2468").unwrap();
        db.move_into_vault(&mut open, &mut inside, &What::Folder(outer)).unwrap();
        let lib = db.load().unwrap();
        assert_eq!((lib.bookmarks.len(), lib.notes.len(), lib.folders.len()), (1, 0, 0));
        assert!(lib.trash_bookmarks.is_empty(), "what was deleted from the folder goes along");
        assert_eq!(lib.tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["shared"]);
        assert!(lib.bookmark(stays).unwrap().connected.is_empty());
        assert_eq!(lib.collections[0].items.len(), 1);
        assert_eq!(db.favicons().unwrap().len(), 1);
        // Not in the file in any form, nor in a backup.
        let backup = path.with_extension("backup");
        let _ = std::fs::remove_file(&backup);
        db.backup_to(&backup).unwrap();
        // Whole names: three letters turn up in encrypted data by chance.
        for word in ["Zebra", "Yak folder", "Walrus", "walrus", "Narwhal", "Ocelot", "ocelot", "Quokka"] {
            assert!(!holds(&path, word) && !holds(&backup, word), "{word}");
        }
        assert!(holds(&path, "Stays"));

        // Opened again from what was saved.
        let check = |inside: &Db| {
            let lib = inside.load().unwrap();
            let page = lib.bookmarks.iter().find(|b| b.title == "Walrus page").unwrap();
            assert_eq!(lib.folder_path(page.folder_id.unwrap()), "Zebra folder");
            assert_eq!(page.read_state, ReadState::Unread);
            let mut tags: Vec<_> = page.tag_ids.iter().map(|t| lib.tag(*t).unwrap().clone()).collect();
            tags.sort_by(|a, b| a.name.cmp(&b.name));
            assert_eq!((tags[0].name.as_str(), tags[0].color, tags.len()), ("Quokka tag", 3, 2));
            let note = &lib.notes[0];
            assert_eq!(lib.folder_path(note.folder_id.unwrap()), "Zebra folder / Yak folder");
            assert_eq!((note.notes.as_str(), &note.connected[..]), ("about Narwhal note", &[page.id][..]));
            assert_eq!(lib.trash_bookmarks[0].title, "Ocelot page");
        };
        drop((open, inside));
        let (mut open, mut inside) = db.open_vault(Lock::Pin, "2468").unwrap();
        check(&inside);
        assert_eq!(inside.favicons().unwrap().len(), 1);

        // One thing back out, then the rest.
        let note = inside.load().unwrap().notes[0].id;
        db.move_out_of_vault(&mut open, &mut inside, &What::Items(vec![note])).unwrap();
        let lib = db.load().unwrap();
        assert_eq!((lib.notes[0].title.as_str(), lib.notes[0].folder_id), ("Narwhal note", None));
        assert!(inside.load().unwrap().notes.is_empty());
        db.move_into_vault(&mut open, &mut inside, &What::Items(vec![lib.notes[0].id])).unwrap();
        assert!(db.load().unwrap().notes.is_empty());
        let top = inside.load().unwrap().folders.iter().find(|f| f.parent_id.is_none()).unwrap().id;
        db.move_out_of_vault(&mut open, &mut inside, &What::Folder(top)).unwrap();
        let (_, inside) = db.open_vault(Lock::Pin, "2468").unwrap();
        let lib = inside.load().unwrap();
        assert_eq!((lib.bookmarks.len(), lib.notes.len(), lib.folders.len(), lib.tags.len()), (0, 1, 0, 0));
        let lib = db.load().unwrap();
        assert_eq!((lib.bookmarks.len(), lib.trash_bookmarks.len(), lib.folders.len()), (2, 1, 2));
        assert_eq!(lib.tags.len(), 2);
        drop(db);
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(backup);
    }

    #[test]
    fn saving_what_changed() {
        let (mut db, path) = temp_db("saving");
        let (mut open, mut inside, _) = db.create_vault("Secret", "2468").unwrap();
        assert!(!Db::vault_changed(&open, &inside));
        add(&mut inside, None, "New", "https://new.example/", &[]);
        assert!(Db::vault_changed(&open, &inside));
        db.save_vault(&mut open, &mut inside, |_| Ok(())).unwrap();
        assert!(!Db::vault_changed(&open, &inside));

        // Open twice: the second to save doesn't throw away what the first did.
        let (mut open2, mut inside2) = db.open_vault(Lock::Pin, "2468").unwrap();
        add(&mut inside, None, "First", "https://first.example/", &[]);
        db.save_vault(&mut open, &mut inside, |_| Ok(())).unwrap();
        let id = add(&mut db, None, "Kept", "https://kept.example/", &[]);
        assert!(db.move_into_vault(&mut open2, &mut inside2, &What::Items(vec![id])).is_err());
        assert!(db.load().unwrap().bookmark(id).is_some(), "nothing is lost when it can't be saved");
        assert_eq!(db.open_vault(Lock::Pin, "2468").unwrap().1.load().unwrap().bookmarks.len(), 2);

        // Restoring a backup from before there was one keeps it.
        let backup = path.with_extension("backup");
        let _ = std::fs::remove_file(&backup);
        let (old, old_path) = temp_db("saving-old");
        old.backup_to(&backup).unwrap();
        db.restore_from(&backup).unwrap();
        assert!(db.load().unwrap().bookmarks.is_empty());
        assert_eq!(db.open_vault(Lock::Pin, "2468").unwrap().1.load().unwrap().bookmarks.len(), 2);
        db.delete_vault().unwrap();
        assert_eq!(db.vault_name().unwrap(), None);
        drop((db, old));
        for p in [path, backup, old_path] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn a_changed_file_is_noticed() {
        let key = [7; 32];
        let sealed = encrypt(&key, FOR_DATA, b"hello").unwrap();
        assert_eq!(decrypt(&key, FOR_DATA, &sealed).as_deref(), Some(&b"hello"[..]));
        assert_eq!(decrypt(&key, FOR_KEY, &sealed), None);
        let mut other = sealed.clone();
        other[NONCE_LEN] ^= 1;
        assert_eq!(decrypt(&key, FOR_DATA, &other), None);
        assert_eq!(decrypt(&key, FOR_DATA, &sealed[..5]), None);
        assert_ne!(encrypt(&key, FOR_DATA, b"hello").unwrap(), sealed, "never the same twice");
    }
}
