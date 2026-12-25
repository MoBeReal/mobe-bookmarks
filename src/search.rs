//! The search box: words in any order, "exact phrases", -exclusions, and filters such as
//! `tag:gaming`, `folder:news`, `collection:trip`, `site:cbc.ca`, `title:`, `note:`, `page:` and
//! `is:broken`. Finds bookmarks and notes.
//! Capitals and accents don't matter ("cafe" finds "Café").
//!
//! Words are also looked for in the text of the offline copies, where they have to be at the
//! start of a word. Leaving out (`-word`) doesn't look there: one mention somewhere in a long
//! article shouldn't hide it. `-page:word` does.

use std::collections::HashMap;

use crate::db::{Bookmark, Id, Library, LinkStatus, ReadState};
use crate::pagetext::Pages;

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
    Offline,
    Note,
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
    ("offline", State::Offline),
    ("note", State::Note),
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Test {
    /// In the title, address, notes, a tag, a comment in a collection or the offline copy.
    Anywhere(String),
    Title(String),
    Note(String),
    /// In the text of the offline copy.
    Page(String),
    Tag(String),
    Folder(String),
    Collection(String),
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
            Some((
                "tag" | "folder" | "collection" | "site" | "title" | "note" | "notes" | "page" | "is" | "added",
                "" | "<" | ">",
            )) => continue, // still typing
            Some(("tag", v)) => Test::Tag(v.into()),
            Some(("folder", v)) => Test::Folder(v.into()),
            Some(("collection", v)) => Test::Collection(v.into()),
            Some(("site", v)) => Test::Site(v.trim_start_matches("www.").into()),
            Some(("title", v)) => Test::Title(v.into()),
            Some(("note" | "notes", v)) => Test::Note(v.into()),
            Some(("page", v)) => Test::Page(v.into()),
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

/// A bookmark that was found.
pub struct Hit<'a> {
    pub bookmark: &'a Bookmark,
    /// Words that are only in the text of its offline copy; None if that wasn't needed.
    pub in_page: Option<String>,
}

/// A bookmark in the form it is searched in.
struct Row<'a> {
    bookmark: &'a Bookmark,
    title: String,
    url: String,
    notes: String,
    /// The names of the collections it is in, and what is written about it there.
    collections: Vec<(String, String)>,
}

/// A library made ready for searching; worth keeping to run several searches.
pub struct Index<'a> {
    rows: Vec<Row<'a>>,
    tags: HashMap<Id, String>,
    folders: HashMap<Id, String>,
}

impl<'a> Index<'a> {
    pub fn new(lib: &'a Library) -> Self {
        let mut collections: HashMap<Id, Vec<(String, String)>> = HashMap::new();
        for c in &lib.collections {
            for item in &c.items {
                if let Some(id) = item.bookmark {
                    collections.entry(id).or_default().push((fold(&c.name), fold(&item.text)));
                }
            }
        }
        Index {
            rows: lib
                .items()
                .map(|b| Row {
                    bookmark: b,
                    title: fold(&b.title),
                    url: fold(&b.url),
                    notes: fold(&b.notes),
                    collections: collections.remove(&b.id).unwrap_or_default(),
                })
                .collect(),
            tags: lib.tags.iter().map(|t| (t.id, fold(&t.name))).collect(),
            folders: lib.folders.iter().map(|f| (f.id, fold(&lib.folder_path(f.id)))).collect(),
        }
    }

    /// The bookmarks that match every part of `text`.
    pub fn find(&self, text: &str, pages: &Pages) -> Vec<Hit<'a>> {
        let terms = parse(text);
        self.rows.iter().filter_map(|row| self.test(row, &terms, pages)).collect()
    }

    fn test(&self, row: &Row<'a>, terms: &[Term], pages: &Pages) -> Option<Hit<'a>> {
        let b = row.bookmark;
        // A copy of the address the bookmark had before it was edited doesn't count.
        let page = pages.get(&b.id).filter(|p| b.is_page(&p.url));
        let on_page = |v: &str| page.is_some_and(|p| p.contains(v));
        let tagged = |v: &str| b.tag_ids.iter().any(|t| self.tags.get(t).is_some_and(|n| n.contains(v)));
        let mut in_page = None;
        for t in terms {
            let hit = match &t.test {
                Test::Anywhere(v) => {
                    let commented = || row.collections.iter().any(|(_, comment)| comment.contains(v));
                    if row.title.contains(v) || row.url.contains(v) || row.notes.contains(v) || tagged(v) || commented()
                    {
                        true
                    } else if !t.exclude && on_page(v) {
                        in_page.get_or_insert_with(|| v.clone());
                        true
                    } else {
                        false
                    }
                }
                Test::Page(v) => {
                    let hit = on_page(v);
                    if hit && !t.exclude {
                        in_page.get_or_insert_with(|| v.clone());
                    }
                    hit
                }
                Test::Title(v) => row.title.contains(v),
                Test::Note(v) => row.notes.contains(v),
                Test::Tag(v) => tagged(v),
                Test::Folder(v) => b.folder_id.and_then(|f| self.folders.get(&f)).is_some_and(|p| p.contains(v)),
                Test::Collection(v) => row.collections.iter().any(|(name, _)| name.contains(v)),
                Test::Site(v) => fold(&b.domain()).contains(v),
                Test::Added(range) => range.is_some_and(|r| r.contains(b.added_at)),
                Test::Is(Some(State::Offline)) => page.is_some(),
                Test::Is(state) => state.is_some_and(|s| is(b, s)),
            };
            if hit == t.exclude {
                return None;
            }
        }
        Some(Hit { bookmark: b, in_page })
    }
}

fn is(b: &Bookmark, state: State) -> bool {
    match state {
        State::Broken => b.link_status == LinkStatus::Broken,
        State::Moved => b.link_status == LinkStatus::Moved,
        State::Uncertain => b.link_status == LinkStatus::Uncertain,
        State::Working => b.link_status == LinkStatus::Ok,
        State::Unchecked => b.link_status == LinkStatus::Unchecked && !b.is_note(),
        State::Unread => b.read_state == ReadState::Unread,
        State::Read => b.read_state == ReadState::Read,
        State::Unsorted => b.folder_id.is_none() && !b.is_note(),
        State::Untagged => b.tag_ids.is_empty(),
        State::Note => b.is_note(),
        State::Offline => false, // answered from the copies
    }
}

/// Shown when the mouse rests on the search box.
pub const HELP: &str = "Words can be in any order. You can also use:\n\
    \"exact words\"     words side by side\n\
    -word     leave out what matches\n\
    tag:gaming     folder:news     collection:trip     site:cbc.ca\n\
    title:word     note:word\n\
    page:word     only in the text of offline copies\n\
    is:note     is:unread     is:read     is:unsorted     is:untagged     is:offline\n\
    is:broken     is:moved     is:working     is:unchecked\n\
    added:week     added:30d     added:>6m  (longer ago)\n\
    Names with spaces need quotes: tag:\"to try\"";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{BookmarkInput, Db};
    use crate::pagetext::PageText;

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
            let mut ids: Vec<Id> = Index::new(&lib).find(q, &Pages::new()).iter().map(|h| h.bookmark.id).collect();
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

        // In offline copies.
        let mut pages = Pages::from([
            (a, PageText::new("https://a.example/x", "Un moteur de jeu, le café en plus")),
            (c, PageText::new("https://c.example/game", "Du beurre et des ferrugineux")),
        ]);
        let index = Index::new(&lib);
        let found = |q: &str, pages: &Pages| -> Vec<(Id, Option<String>)> {
            let mut v: Vec<_> = index.find(q, pages).into_iter().map(|h| (h.bookmark.id, h.in_page)).collect();
            v.sort();
            v
        };
        let word = |w: &str| Some(w.to_string());
        assert_eq!(found("cafe", &pages), [(a, word("cafe")), (b, None)], "found in the notes, or only on the page");
        assert_eq!(found("rust jeu", &pages), [(a, word("jeu"))], "one word in the title, the other on the page");
        assert_eq!(found("rug", &pages), [], "not in the middle of a word");
        assert_eq!(found("rust -moteur", &pages), [(a, None), (b, None)], "leaving out doesn't look on the page");
        assert_eq!(found("rust -page:moteur", &pages), [(b, None)]);
        assert_eq!(found("page:\"moteur de\"", &pages), [(a, word("moteur de"))]);
        assert_eq!(found("is:offline", &pages), [(a, None), (c, None)]);
        assert_eq!(found("page:", &pages).len(), 3, "still typing");
        pages.get_mut(&a).unwrap().url = "https://a.example/before".into();
        assert_eq!(found("moteur", &pages), [], "a copy of another address");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
