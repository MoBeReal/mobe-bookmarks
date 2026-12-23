//! The search box: words in any order, "exact phrases", -exclusions, and filters such as
//! `tag:gaming`, `folder:news`, `site:cbc.ca`, `title:`, `note:` and `is:broken`.
//! Capitals and accents don't matter ("cafe" finds "Café").

use std::collections::HashMap;

use crate::db::{Bookmark, Id, Library, LinkStatus, ReadState};

/// What `is:` accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Broken,
    Moved,
    Uncertain,
    Working,
    Unchecked,
    Unread,
    Read,
    Unsorted,
    Untagged,
}

/// The first name of each state is the one shown in the help.
const STATES: &[(&str, State)] = &[
    ("broken", State::Broken),
    ("dead", State::Broken),
    ("moved", State::Moved),
    ("uncertain", State::Uncertain),
    ("working", State::Working),
    ("works", State::Working),
    ("ok", State::Working),
    ("unchecked", State::Unchecked),
    ("unread", State::Unread),
    ("later", State::Unread),
    ("read", State::Read),
    ("unsorted", State::Unsorted),
    ("untagged", State::Untagged),
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Test {
    /// In the title, address, notes or a tag.
    Anywhere(String),
    Title(String),
    Note(String),
    Tag(String),
    Folder(String),
    Site(String),
    /// None: a period that isn't understood, which nothing matches.
    Added(Option<Range>),
    /// None: a state that doesn't exist, which nothing matches.
    Is(Option<State>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    exclude: bool,
    test: Test,
}

/// A period, from one moment (included) to another (not included), in seconds like `added_at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub from: i64,
    pub to: i64,
}

impl Range {
    pub fn contains(self, t: i64) -> bool {
        (self.from..self.to).contains(&t)
    }
}

/// Midnight (local time) `days` days before today.
pub fn days_ago(days: i64) -> i64 {
    let day = chrono::Local::now().date_naive() - chrono::Duration::days(days);
    day.and_hms_opt(0, 0, 0)
        .and_then(|t| t.and_local_timezone(chrono::Local).earliest())
        .map(|t| t.timestamp())
        .unwrap_or(0)
}

/// "today", "week" (the last 7 days), "month", "year", "30d", "2w", "6m", "1y": added within that
/// time. With ">" in front (">6m"): added longer ago than that.
fn parse_added(v: &str) -> Option<Range> {
    let (older, v) = match v.strip_prefix('>') {
        Some(rest) => (true, rest),
        None => (false, v.strip_prefix('<').unwrap_or(v)),
    };
    let days = match v {
        "today" | "day" => 1,
        "yesterday" if !older => return Some(Range { from: days_ago(1), to: days_ago(0) }),
        "week" => 7,
        "month" => 30,
        "year" => 365,
        _ => {
            let unit = v.chars().last()?;
            let n: i64 = v[..v.len() - unit.len_utf8()].parse().ok().filter(|n| (1..=10_000).contains(n))?;
            n * match unit {
                'd' => 1,
                'w' => 7,
                'm' => 30,
                'y' => 365,
                _ => return None,
            }
        }
    };
    Some(if older { Range { from: 0, to: days_ago(days) } } else { Range { from: days_ago(days - 1), to: i64::MAX } })
}

/// Lower case without accents.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => out.push('a'),
            'ç' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            // Accents written as separate characters, and curly apostrophes.
            '\u{300}'..='\u{36f}' => {}
            '\u{2019}' => out.push('\''),
            c => out.push(c),
        }
    }
    out
}

/// Splits at spaces, except inside double quotes. The quotes themselves are dropped; the flag
/// says whether the piece started with one (then it is never a filter).
fn pieces(text: &str) -> Vec<(bool, bool, String)> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        if chars.peek().is_none() {
            return out;
        }
        let exclude = chars.next_if_eq(&'-').is_some();
        let quoted = chars.peek() == Some(&'"');
        let mut piece = String::new();
        let mut inside = false;
        while let Some(&c) = chars.peek() {
            if c == '"' {
                inside = !inside;
            } else if c.is_whitespace() && !inside {
                break;
            } else {
                piece.push(c);
            }
            chars.next();
        }
        out.push((exclude, quoted, piece));
    }
}

fn parse(text: &str) -> Vec<Term> {
    let text = fold(text).replace(['\u{201c}', '\u{201d}'], "\"");
    let mut terms = Vec::new();
    for (exclude, quoted, piece) in pieces(&text) {
        let filter = if quoted { None } else { piece.split_once(':') };
        let test = match filter {
            Some(("tag" | "folder" | "site" | "title" | "note" | "notes" | "is" | "added", "" | "<" | ">")) => continue, // still typing
            Some(("tag", v)) => Test::Tag(v.into()),
            Some(("folder", v)) => Test::Folder(v.into()),
            Some(("site", v)) => Test::Site(v.trim_start_matches("www.").into()),
            Some(("title", v)) => Test::Title(v.into()),
            Some(("note" | "notes", v)) => Test::Note(v.into()),
            Some(("added", v)) => Test::Added(parse_added(v)),
            Some(("is", v)) => {
                // A complete name first, else the start of one ("is:bro" while typing).
                let found = STATES.iter().find(|(n, _)| *n == v).or(STATES.iter().find(|(n, _)| n.starts_with(v)));
                Test::Is(found.map(|(_, s)| *s))
            }
            // Not a filter: "https://…" or "c:foo" are searched as they are.
            _ if piece.is_empty() => continue,
            _ => Test::Anywhere(piece),
        };
        terms.push(Term { exclude, test });
    }
    terms
}

/// The bookmarks that match every part of `text`.
pub fn run<'a>(lib: &'a Library, text: &str) -> Vec<&'a Bookmark> {
    let terms = parse(text);
    if terms.is_empty() {
        return lib.bookmarks.iter().collect();
    }
    let tags: HashMap<Id, String> = lib.tags.iter().map(|t| (t.id, fold(&t.name))).collect();
    let folders: HashMap<Id, String> = lib.folders.iter().map(|f| (f.id, fold(&lib.folder_path(f.id)))).collect();
    lib.bookmarks
        .iter()
        .filter(|b| {
            let title = fold(&b.title);
            let url = fold(&b.url);
            let notes = fold(&b.notes);
            let tagged = |v: &str| b.tag_ids.iter().any(|t| tags.get(t).is_some_and(|n| n.contains(v)));
            terms.iter().all(|t| {
                let hit = match &t.test {
                    Test::Anywhere(v) => title.contains(v) || url.contains(v) || notes.contains(v) || tagged(v),
                    Test::Title(v) => title.contains(v),
                    Test::Note(v) => notes.contains(v),
                    Test::Tag(v) => tagged(v),
                    Test::Folder(v) => b.folder_id.and_then(|f| folders.get(&f)).is_some_and(|p| p.contains(v)),
                    Test::Site(v) => fold(&b.domain()).contains(v),
                    Test::Added(range) => range.is_some_and(|r| r.contains(b.added_at)),
                    Test::Is(state) => state.is_some_and(|s| is(b, s)),
                };
                hit != t.exclude
            })
        })
        .collect()
}

fn is(b: &Bookmark, state: State) -> bool {
    match state {
        State::Broken => b.link_status == LinkStatus::Broken,
        State::Moved => b.link_status == LinkStatus::Moved,
        State::Uncertain => b.link_status == LinkStatus::Uncertain,
        State::Working => b.link_status == LinkStatus::Ok,
        State::Unchecked => b.link_status == LinkStatus::Unchecked,
        State::Unread => b.read_state == ReadState::Unread,
        State::Read => b.read_state == ReadState::Read,
        State::Unsorted => b.folder_id.is_none(),
        State::Untagged => b.tag_ids.is_empty(),
    }
}

/// Shown when the mouse rests on the search box.
pub const HELP: &str = "Words can be in any order. You can also use:\n\
    \"exact words\"     words side by side\n\
    -word     leave out what matches\n\
    tag:gaming     folder:news     site:cbc.ca\n\
    title:word     note:word\n\
    is:unread     is:read     is:unsorted     is:untagged\n\
    is:broken     is:moved     is:working     is:unchecked\n\
    added:week     added:30d     added:>6m  (longer ago)\n\
    Names with spaces need quotes: tag:\"to try\"";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{BookmarkInput, Db};

    #[test]
    fn finds_words_phrases_and_filters() {
        let path = std::env::temp_dir().join(format!("mobe-search-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = Db::open(&path).unwrap();
        // Start from nothing (a new database holds samples).
        let all: Vec<Id> = db.load().unwrap().bookmarks.iter().map(|b| b.id).collect();
        db.trash_bookmarks(&all).unwrap();
        let news = db.add_folder(None, "Zone News").unwrap();
        let local = db.add_folder(Some(news), "Local").unwrap();
        let to_try = db.add_tag("Zz to try", 0).unwrap();
        let mut add = |title: &str, url: &str, notes: &str, folder, read_state, tag_ids| {
            let b = BookmarkInput {
                folder_id: folder,
                title: title.into(),
                url: url.into(),
                notes: notes.into(),
                read_state,
                tag_ids,
            };
            db.add_bookmark(&b).unwrap()
        };
        let a = add("Game development in Rust", "https://a.example/x", "", None, ReadState::Unread, vec![to_try]);
        let b = add("Rust game list", "https://www.b.example/", "Très bon café", Some(local), ReadState::None, vec![]);
        let c = add("Cooking", "https://c.example/game", "", Some(news), ReadState::Read, vec![]);
        db.mark_links_ok(&[c]).unwrap();
        let lib = db.load().unwrap();
        let find = |q: &str| {
            let mut ids: Vec<Id> = run(&lib, q).iter().map(|b| b.id).collect();
            ids.sort();
            ids
        };
        assert_eq!(find("rust game"), [a, b], "any order");
        assert_eq!(find("\"rust game\""), [b], "exact words");
        assert_eq!(find("game -rust"), [c]);
        assert_eq!(find("CAFE tres"), [b], "accents and capitals don't matter");
        assert_eq!(find("rust try"), [a], "words can match in different places");
        assert_eq!(find("tag:\"to try\""), [a]);
        assert_eq!(find("-tag:\"to try\" game"), [b, c]);
        assert_eq!(find("folder:news"), [b, c], "includes subfolders");
        assert_eq!(find("folder:local"), [b]);
        assert_eq!(find("site:www.b.example"), [b]);
        assert_eq!(find("title:game"), [a, b]);
        assert_eq!(find("note:bon"), [b]);
        assert_eq!(find("is:unread"), [a]);
        assert_eq!(find("is:read"), [c], "not confused with is:unread");
        assert_eq!(find("is:unsorted"), [a]);
        assert_eq!(find("is:working"), [c]);
        assert_eq!(find("is:unch"), [a, b], "half typed");
        assert_eq!(find("added:today"), [a, b, c]);
        assert_eq!(find("added:week rust"), [a, b]);
        assert_eq!(find("added:>1y"), Vec::<Id>::new());
        assert_eq!(find("-added:>30d game"), [a, b, c]);
        assert_eq!(find("added:"), [a, b, c], "still typing");
        assert_eq!(find("added:soon"), Vec::<Id>::new());
        let now = chrono::Utc::now().timestamp();
        let old = parse_added(">6m").unwrap();
        assert!(old.contains(now - 200 * 86_400) && !old.contains(now - 170 * 86_400));
        let two_weeks = parse_added("2w").unwrap();
        assert!(two_weeks.contains(now - 13 * 86_400) && !two_weeks.contains(now - 15 * 86_400));
        assert_eq!(parse_added("é"), None);
        assert_eq!(find("is:nonsense"), Vec::<Id>::new());
        assert_eq!(find("rust tag:"), [a, b], "an unfinished filter changes nothing");
        assert_eq!(find("https://a.example"), [a], "addresses aren't filters");
        assert_eq!(find("\"rust ga"), [b], "an unfinished quote");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
