//! The search box: words in any order, "exact phrases", -exclusions, and filters such as
//! `tag:gaming`, `folder:news`, `site:cbc.ca`, `title:`, `note:` and `is:broken`.
//! Capitals and accents don't matter ("cafe" finds "Café").

use std::collections::HashMap;

use crate::db::{self, Bookmark, Id, Library, LinkStatus, ReadState};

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
    /// None: a state that doesn't exist, which nothing matches.
    Is(Option<State>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    exclude: bool,
    test: Test,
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
            Some(("tag" | "folder" | "site" | "title" | "note" | "notes" | "is", "")) => continue, // still typing
            Some(("tag", v)) => Test::Tag(v.into()),
            Some(("folder", v)) => Test::Folder(v.into()),
            Some(("site", v)) => Test::Site(v.trim_start_matches("www.").into()),
            Some(("title", v)) => Test::Title(v.into()),
            Some(("note" | "notes", v)) => Test::Note(v.into()),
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
                    Test::Site(v) => fold(&db::domain_of(&b.url)).contains(v),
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
        assert_eq!(find("is:nonsense"), Vec::<Id>::new());
        assert_eq!(find("rust tag:"), [a, b], "an unfinished filter changes nothing");
        assert_eq!(find("https://a.example"), [a], "addresses aren't filters");
        assert_eq!(find("\"rust ga"), [b], "an unfinished quote");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
