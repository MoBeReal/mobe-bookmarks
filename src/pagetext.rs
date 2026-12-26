//! The words of the offline copies, so that the search box finds them.
//!
//! They are kept in "text.db" next to the copies, not in the bookmarks database: that way the
//! daily backups stay small. The file can be deleted; it is made again from the copies.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};

use crate::db::{Id, OfflineCopy};
use crate::offline;
use crate::search::fold;

const FILE: &str = "text.db";
/// Enough for a very long article (a whole book would slow down every search).
const MAX_TEXT: usize = 400_000;

/// The text of one offline copy.
#[derive(Clone, Debug, Default)]
pub struct PageText {
    /// The address the copy was saved from.
    pub url: String,
    /// As it is on the page (left empty when only searching).
    pub text: String,
    /// In lower case without accents: what is searched.
    pub folded: String,
}

pub type Pages = HashMap<Id, PageText>;

impl PageText {
    pub fn new(url: &str, text: &str) -> Self {
        PageText { url: url.into(), text: text.into(), folded: fold(text) }
    }

    /// Where a word starts with `words` (already folded). In a long text, finding "art" in "start"
    /// or "party" would match nearly everything.
    fn find(&self, words: &str) -> Option<usize> {
        let starts_inside = !words.starts_with(char::is_alphanumeric);
        self.folded
            .match_indices(words)
            .map(|(at, _)| at)
            .find(|at| starts_inside || !self.folded[..*at].ends_with(char::is_alphanumeric))
    }

    pub fn contains(&self, words: &str) -> bool {
        self.find(words).is_some()
    }

    /// The text around the first place where `words` is found.
    pub fn snippet(&self, words: &str) -> Option<String> {
        const BEFORE: usize = 40;
        const AFTER: usize = 160;
        let at = self.find(words)?;
        // Folding can change the length of a letter ("œ" becomes "oe"), so walk along both.
        let mut folded = 0;
        let mut start = self.text.len();
        for (i, c) in self.text.char_indices() {
            if folded >= at {
                start = i;
                break;
            }
            folded += fold(c.encode_utf8(&mut [0; 4])).len();
        }
        let from = self.text[..start].char_indices().rev().take(BEFORE).last().map_or(start, |(i, _)| i);
        // Not in the middle of a word.
        let from = if from == 0 { 0 } else { self.text[from..start].find(' ').map_or(start, |i| from + i + 1) };
        let to = self.text[start..].char_indices().nth(AFTER).map_or(self.text.len(), |(i, _)| start + i);
        Some(format!(
            "{}{}{}",
            if from > 0 { "…" } else { "" },
            &self.text[from..to],
            if to < self.text.len() { "…" } else { "" }
        ))
    }
}

/// What a saved copy says, without the tags and pictures.
fn text_of(html: &str) -> String {
    // The heading repeats the title, and says where and when the page was saved.
    let body = html.split_once("</header>").map_or(html, |(_, b)| b);
    let mut raw = String::new();
    let mut rest = body;
    while let Some(at) = rest.find('<') {
        raw.push_str(&rest[..at]);
        rest = &rest[at..];
        let name: String =
            rest[1..].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        // The end of the tag; a ">" inside quotes isn't it.
        let mut quote = None;
        let end = rest.bytes().position(|b| match (quote, b) {
            (None, b'>') => true,
            (None, b'"' | b'\'') => {
                quote = Some(b);
                false
            }
            (Some(q), _) if q == b => {
                quote = None;
                false
            }
            _ => false,
        });
        let Some(end) = end else {
            rest = "";
            break;
        };
        rest = &rest[end + 1..];
        // Tags inside a word don't split it: "H<sub>2</sub>O".
        let inline = [
            "a", "abbr", "b", "bdi", "bdo", "cite", "code", "del", "dfn", "em", "font", "i", "ins", "kbd", "mark", "q",
            "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var", "wbr",
        ];
        if !inline.contains(&name.to_ascii_lowercase().as_str()) {
            raw.push(' ');
        }
    }
    raw.push_str(rest);
    let text = crate::importer::decode_entities(&raw);
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if out.len() + word.len() > MAX_TEXT {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !matches!(c, '\u{ad}' | '\u{200b}')));
    }
    out
}

/// Reads the text of every copy, first adding those that aren't in the file yet and removing
/// those that are gone. Takes a while with many new copies, so it is run on a background thread.
pub fn update(dir: &Path, copies: &HashMap<Id, OfflineCopy>) -> rusqlite::Result<Pages> {
    let path = dir.join(FILE);
    if copies.values().all(|c| c.file.is_none()) && !path.exists() {
        return Ok(Pages::new());
    }
    match update_file(&path, dir, copies) {
        // Damaged: start again, everything in it comes from the copies.
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)
            ) =>
        {
            let _ = std::fs::remove_file(&path);
            update_file(&path, dir, copies)
        }
        r => r,
    }
}

fn update_file(path: &Path, dir: &Path, copies: &HashMap<Id, OfflineCopy>) -> rusqlite::Result<Pages> {
    let mut conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA secure_delete = ON;
         CREATE TABLE IF NOT EXISTS pages (
            file TEXT PRIMARY KEY, saved_at INTEGER NOT NULL, text TEXT NOT NULL, folded TEXT NOT NULL)",
    )?;
    let known: HashSet<(String, i64)> = conn
        .prepare("SELECT file, saved_at FROM pages")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let wanted: HashSet<(String, i64)> = copies.values().filter_map(|c| Some((c.file.clone()?, c.saved_at))).collect();
    let tx = conn.transaction()?;
    for (file, saved_at) in known.difference(&wanted) {
        tx.execute("DELETE FROM pages WHERE file = ?1 AND saved_at = ?2", params![file, saved_at])?;
    }
    for (file, saved_at) in wanted.difference(&known) {
        // One that can't be read now is tried again next time.
        let Ok(html) = std::fs::read(dir.join(file)) else { continue };
        let text = text_of(&String::from_utf8_lossy(&html));
        tx.execute(
            "INSERT OR REPLACE INTO pages (file, saved_at, text, folded) VALUES (?1, ?2, ?3, ?4)",
            params![file, saved_at, text, fold(&text)],
        )?;
    }
    tx.commit()?;
    // Versions before 0.17 didn't overwrite the text they deleted: once, leave that out.
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? < 1 {
        conn.execute_batch("VACUUM; PRAGMA user_version = 1")?;
    }
    read(&conn, copies, true)
}

fn read(conn: &Connection, copies: &HashMap<Id, OfflineCopy>, with_text: bool) -> rusqlite::Result<Pages> {
    let mut by_file: HashMap<(String, i64), PageText> = conn
        .prepare(if with_text {
            "SELECT file, saved_at, folded, text FROM pages"
        } else {
            "SELECT file, saved_at, folded, '' FROM pages"
        })?
        .query_map([], |r| {
            Ok(((r.get(0)?, r.get(1)?), PageText { url: String::new(), folded: r.get(2)?, text: r.get(3)? }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(copies
        .iter()
        .filter_map(|(id, c)| {
            let page = by_file.remove(&(c.file.clone()?, c.saved_at))?;
            Some((*id, PageText { url: c.url.clone(), ..page }))
        })
        .collect())
}

/// For the browser helper: what the app has put in the file, without changing it. Only for
/// searching, so without the text itself.
pub fn for_searching(db: &crate::db::Db) -> Pages {
    let path = offline::folder(db.path()).join(FILE);
    if !path.is_file() {
        return Pages::new();
    }
    let read = || {
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::from_millis(500))?;
        read(&conn, &db.offline_copies()?, false)
    };
    read().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_without_tags() {
        let html = "<head><title>No</title></head><body><header><h1>Title</h1><p>Saved from x</p></header>\
                    <p>L\u{2019}<b>hiv</b>er&nbsp;arrive</p><p>H<sub>2</sub>O &lt;b&gt; <img alt=\"a > b\" \
                    src=\"data:image/png;base64,AAAA\">fin</p><li>un</li><li>deux ca\u{ad}fé</li><br";
        assert_eq!(text_of(html), "L\u{2019}hiver arrive H2O <b> fin un deux café");
        assert!(text_of(&"mot ".repeat(200_000)).len() <= MAX_TEXT);
    }

    #[test]
    fn finds_the_start_of_words_and_shows_what_is_around() {
        let p = PageText::new("", "Un cœur d\u{2019}Été : le départ de l\u{2019}art moderne, à Montréal");
        assert!(p.contains("coeur") && p.contains("art mod") && p.contains("mont"));
        assert!(!p.contains("part") && !p.contains("real"), "only the start of a word");
        assert_eq!(p.snippet("coeur").unwrap(), p.text, "short enough to show all of it");
        assert!(p.snippet("montreal").unwrap().ends_with("à Montréal"));
        assert_eq!(p.snippet("nothing"), None);
        let long =
            PageText::new("", &format!("{}aiguille dans le foin {}", "œuf été ".repeat(100), "mot ".repeat(100)));
        let s = long.snippet("aiguille").unwrap();
        assert!(s.starts_with("…") && s.ends_with('…') && s.contains(" été aiguille dans le foin mot"), "{s}");
        assert!(long.snippet("oeuf").unwrap().starts_with("œuf"));
    }

    #[test]
    fn follows_the_copies() {
        let dir = std::env::temp_dir().join(format!("mobe-pagetext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let copy = |file: Option<&str>, saved_at| OfflineCopy {
            url: "https://a.example/".into(),
            saved_at,
            file: file.map(Into::into),
            error: None,
            bytes: 1,
            manual: false,
        };
        let mut copies = HashMap::from([(3, copy(None, 1))]);
        assert!(update(&dir, &copies).unwrap().is_empty());
        assert!(!dir.join(FILE).exists(), "nothing is made without copies");
        std::fs::write(dir.join("1-0000000a.html"), "<p>premier</p>").unwrap();
        copies.insert(1, copy(Some("1-0000000a.html"), 1));
        copies.insert(2, copy(Some("2-0000000b.html"), 1));
        let pages = update(&dir, &copies).unwrap();
        assert_eq!(pages.keys().collect::<Vec<_>>(), [&1], "a missing file is left out");
        // The same file, saved again.
        std::fs::write(dir.join("1-0000000a.html"), "<p>second</p>").unwrap();
        assert_eq!(update(&dir, &copies).unwrap()[&1].text, "premier");
        copies.insert(1, copy(Some("1-0000000a.html"), 2));
        assert_eq!(update(&dir, &copies).unwrap()[&1].text, "second");
        // A damaged file is made again.
        std::fs::write(dir.join(FILE), "garbage ".repeat(1000)).unwrap();
        assert_eq!(update(&dir, &copies).unwrap()[&1].text, "second");
        copies.clear();
        assert!(update(&dir, &copies).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
