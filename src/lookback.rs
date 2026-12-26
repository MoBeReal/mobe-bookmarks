//! Look back: each day, a few things that were saved a while ago and never came up again.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::db::{Bookmark, Id, Library, ReadState, url_key};

/// How many come up each day, and how many more at a time when asked for.
pub const A_FEW: usize = 5;
/// Nothing comes up before it has been saved for this many days…
pub const MIN_AGE: i64 = 30;
/// …or again within this many days after it was kept.
pub const REST: i64 = 180;

const DAY: i64 = 86_400;

/// Whether this could come up at `now` (unix seconds), if it isn't in a collection. What is still
/// to be read isn't forgotten: it has a list of its own.
fn due(b: &Bookmark, now: i64) -> bool {
    b.added_at <= now - MIN_AGE * DAY
        && b.read_state != ReadState::Unread
        && b.looked_at.is_none_or(|t| t <= now - REST * DAY)
}

/// Those of `ids` that the user hasn't dealt with yet: kept, put in a collection or on the reading
/// list, or deleted.
pub fn left(lib: &Library, ids: &[Id], now: i64) -> Vec<Id> {
    let forgotten =
        |id: &Id| lib.bookmark(*id).is_some_and(|b| due(b, now)) && !lib.collections.iter().any(|c| c.contains(*id));
    ids.iter().copied().filter(forgotten).collect()
}

/// Picks up to `n` things for `day`, none of them in `not`. The same day gives the same ones.
/// There is a note among them if there is one to pick.
pub fn pick(lib: &Library, day: &str, now: i64, not: &[Id], n: usize) -> Vec<Id> {
    let collected: HashSet<Id> = lib.collections.iter().flat_map(|c| &c.items).filter_map(|i| i.bookmark).collect();
    let mut list: Vec<&Bookmark> =
        lib.items().filter(|b| due(b, now) && !collected.contains(&b.id) && !not.contains(&b.id)).collect();
    // Shuffled, differently each day.
    list.sort_by_cached_key(|b| {
        let mut h = DefaultHasher::new();
        (day, b.id).hash(&mut h);
        h.finish()
    });
    // A page that is saved twice comes up once.
    let mut pages = HashSet::new();
    list.retain(|b| b.is_note() || pages.insert(url_key(&b.url)));
    if n > 0
        && let Some(note) = list.iter().position(|b| b.is_note()).filter(|i| *i >= n)
    {
        list.swap(n - 1, note);
    }
    list.into_iter().take(n).map(|b| b.id).collect()
}

/// "3 months ago", for something saved at `then`.
pub fn ago(then: i64, now: i64) -> String {
    let days = (now - then).max(0) / DAY;
    let (n, unit) = match days {
        0 => return "today".into(),
        1..30 => (days, "day"),
        30..365 => ((days / 30).min(11), "month"),
        _ => (days / 365, "year"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    #[test]
    fn picks_what_was_forgotten() {
        let path = std::env::temp_dir().join(format!("mobe-lookback-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = Db::open(&path).unwrap();
        let now = 2_000_000_000;
        let conn = rusqlite::Connection::open(&path).unwrap();
        for id in 1..=40 {
            // 1-30 are old pages, 31-39 new ones, 40 an old note.
            let days = if (31..40).contains(&id) { 10 } else { 100 + id };
            let url = if id == 40 { String::new() } else { format!("https://x.example/{id}") };
            conn.execute(
                "INSERT INTO bookmarks (id, title, url, added_at) VALUES (?1, 'x', ?2, ?3)",
                (id, url, now - days * DAY),
            )
            .unwrap();
        }
        // 1 is still to be read, 2 was kept lately, 3 long ago, 5 is the same page as 4.
        conn.execute_batch("UPDATE bookmarks SET read_state = 1 WHERE id = 1").unwrap();
        conn.execute("UPDATE bookmarks SET looked_at = ?1 WHERE id = 2", [now - 20 * DAY]).unwrap();
        conn.execute("UPDATE bookmarks SET looked_at = ?1 WHERE id = 3", [now - 200 * DAY]).unwrap();
        conn.execute_batch("UPDATE bookmarks SET url = 'http://www.x.example/4/' WHERE id = 5").unwrap();
        db.add_collection("C", "", 0, &[6]).unwrap();
        db.trash_bookmarks(&[7]).unwrap();
        let lib = db.load().unwrap();

        let mut all = pick(&lib, "a", now, &[], 100);
        all.sort();
        assert!(all.contains(&4) != all.contains(&5), "one of the two copies");
        all.retain(|id| *id != 4 && *id != 5);
        assert_eq!(all, [vec![3], (8..=30).collect(), vec![40]].concat());

        let day = |d: &str| pick(&lib, d, now, &[], A_FEW);
        assert_eq!(day("2026-01-01"), day("2026-01-01"));
        assert_ne!(day("2026-01-01"), day("2026-01-02"));
        for d in 0..20 {
            assert!(day(&d.to_string()).contains(&40), "always a note");
        }
        let first = day("a");
        let more = pick(&lib, "a", now, &first, A_FEW);
        assert!(more.len() == A_FEW && more.iter().all(|id| !first.contains(id)));

        // What is dealt with is no longer left.
        assert_eq!(left(&lib, &[8, 9, 10, 11, 99], now), [8, 9, 10, 11]);
        conn.execute("UPDATE bookmarks SET looked_at = ?1 WHERE id = 8", [now]).unwrap();
        db.trash_bookmarks(&[9]).unwrap();
        db.add_collection("D", "", 0, &[10]).unwrap();
        assert_eq!(left(&db.load().unwrap(), &[8, 9, 10, 11], now), [11]);
        drop((db, conn));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn says_how_long_ago() {
        let said = |days: i64| ago(1_000 * DAY - days * DAY, 1_000 * DAY);
        assert_eq!([0, 1, 29, 30, 75].map(said), ["today", "1 day ago", "29 days ago", "1 month ago", "2 months ago"]);
        assert_eq!([364, 365, 800].map(said), ["11 months ago", "1 year ago", "2 years ago"]);
    }
}
