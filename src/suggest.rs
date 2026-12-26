//! Suggestions, worked out here from what is saved and nothing else.
//!
//! Tags for a page: how other pages of the same website were tagged, and tags whose name appears
//! in the page's title. And what seems to belong in a collection: things that have a tag, a website
//! or words in common with it. What is rare says more than what is everywhere, and what most of the
//! collection has says more than what one thing in it has.

use std::collections::{HashMap, HashSet};

use crate::db::{self, Bookmark, Collection, Id, Library};
use crate::search::fold;

const MAX: usize = 5;

/// Suggested tags for a page, best first.
pub fn tags(lib: &Library, url: &str, title: &str) -> Vec<Id> {
    let domain = db::domain_of(url);
    if domain.is_empty() {
        return Vec::new();
    }
    let mut score: HashMap<Id, f32> = HashMap::new();
    let mut pages = 0.0;
    // The page itself, if it is saved, says nothing about the others.
    for b in lib.bookmarks.iter().filter(|b| !b.is_page(url) && b.domain() == domain) {
        pages += 1.0;
        for t in &b.tag_ids {
            *score.entry(*t).or_default() += 1.0;
        }
    }
    // On sites about everything (YouTube, Reddit…), a tag used once in a while is a poor guess.
    score.retain(|_, n| *n / pages >= 0.15);
    for s in score.values_mut() {
        *s /= pages;
    }
    // A tag named in the title is a strong hint. Whole words only: "art" isn't in "start".
    let words = |s: &str| -> String {
        let s: String = fold(s).chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        format!(" {} ", s.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let title = words(title);
    for t in &lib.tags {
        let name = words(&t.name);
        if name.trim().chars().count() > 1 && title.contains(&name) {
            *score.entry(t.id).or_default() += 0.6;
        }
    }
    let mut found: Vec<(Id, f32)> = score.into_iter().collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    found.into_iter().take(MAX).map(|(id, _)| id).collect()
}

// ---- collections --------------------------------------------------------------------

/// No more than this many for one collection.
pub const MAX_FOR_COLLECTION: usize = 12;
/// From this score on, something seems to belong.
const ENOUGH: f32 = 0.4;
/// For a tag that the collection is named after: enough, however many things have it.
const NAMED: f32 = 0.6;
/// Only the start of a long note counts.
const NOTE_CHARS: usize = 600;

/// Words that say nothing about a subject, in English and French.
const COMMON: &str = " the and for with from your you this that are was were has have had how what why when where who \
    which will can could should would our their his her its not but all any more most some than then them they into \
    out about over just also only very here there best new top list ideas stuff things misc other others my to of in \
    on at by it is as or an be me we us if so no do go he up am pm vs via get use using make one two com www http https \
    html home page site website online free official blog \
    les des une pour dans avec sur par est aux que qui pas plus son ses nos vos mes comment tout tous de la le du et \
    un en au ce se sa ne ";

/// Why something is suggested.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Tag(Id),
    Site(String),
    Word(String),
    /// It is connected to something in the collection.
    Connected,
}

#[derive(Clone, Debug)]
pub struct Suggestion {
    pub id: Id,
    /// What says it belongs, the strongest first.
    pub why: Vec<Why>,
    score: f32,
}

/// The words of a text that say something about its subject. With "s" at the end left out, so that
/// "recipes" and "recipe" are the same; next to it is the word as it was written.
fn subject_words(text: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for written in text.split(|c: char| !c.is_alphanumeric()) {
        let word = fold(written);
        let short = word.is_ascii() && word.len() < 2;
        if word.is_empty() || short || word.chars().all(|c| c.is_ascii_digit()) || COMMON.contains(&format!(" {word} "))
        {
            continue;
        }
        let stem = match word.strip_suffix('s') {
            Some(s) if s.len() > 2 && !s.ends_with('s') => s.to_string(),
            _ => word,
        };
        out.entry(stem).or_insert_with(|| written.to_lowercase());
    }
    out
}

/// What there is to compare about a bookmark or note.
struct Traits {
    id: Id,
    /// For a page, what it has in common with other copies of itself.
    page: String,
    site: String,
    tags: Vec<Id>,
    words: HashMap<String, String>,
    connected: Vec<Id>,
}

impl Traits {
    fn of(lib: &Library, b: &Bookmark) -> Self {
        let site = if b.is_note() { b.source().map(db::domain_of).unwrap_or_default() } else { b.domain() };
        let mut text = b.title.clone();
        let end = b.notes.char_indices().nth(NOTE_CHARS).map_or(b.notes.len(), |(i, _)| i);
        let notes = if b.is_note() { b.text_without_source() } else { &b.notes };
        for part in std::iter::once(&notes[..end.min(notes.len())])
            .chain(b.tag_ids.iter().filter_map(|t| lib.tag(*t)).map(|t| t.name.as_str()))
        {
            text.push(' ');
            text.push_str(part);
        }
        let words = subject_words(&text);
        Traits {
            id: b.id,
            page: if b.is_note() { String::new() } else { db::url_key(&b.url) },
            site,
            tags: b.tag_ids.clone(),
            words,
            connected: b.connected.clone(),
        }
    }
}

/// How much each tag, website and word says that something belongs in a collection.
struct Profile {
    members: HashSet<Id>,
    declined: HashSet<Id>,
    pages: HashSet<String>,
    tags: HashMap<Id, f32>,
    sites: HashMap<String, f32>,
    words: HashMap<String, f32>,
}

/// Knows what every collection is about. Made anew when the library changes.
pub struct Suggester {
    traits: Vec<Traits>,
    place: HashMap<Id, usize>,
    profiles: HashMap<Id, Profile>,
}

fn count<'a, K: std::hash::Hash + Eq + 'a>(keys: impl Iterator<Item = &'a K>) -> HashMap<&'a K, usize> {
    let mut n = HashMap::new();
    keys.for_each(|k| *n.entry(k).or_default() += 1);
    n
}

impl Suggester {
    pub fn new(lib: &Library) -> Self {
        // Nothing to compare with.
        let items = if lib.collections.is_empty() { Vec::new() } else { lib.items().collect() };
        let traits: Vec<Traits> = items.into_iter().map(|b| Traits::of(lib, b)).collect();
        let place: HashMap<Id, usize> = traits.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
        let tags = count(traits.iter().flat_map(|t| &t.tags));
        let sites = count(traits.iter().map(|t| &t.site));
        let words = count(traits.iter().flat_map(|t| t.words.keys()));
        // From 0 (everything has it) to 1 (only one has it).
        let total = traits.len().max(10) as f32;
        let rare = |n: Option<&usize>| n.map_or(0.0, |n| (total / *n as f32).ln() / total.ln());

        let profile = |c: &Collection| {
            let inside: Vec<&Traits> =
                c.items.iter().filter_map(|i| place.get(&i.bookmark?)).map(|i| &traits[*i]).collect();
            // How much of the collection has it. One thing alone doesn't make a subject.
            let shared = |n: usize| {
                let part = (n as f32 / (inside.len() + 1) as f32).powf(0.75);
                if n == 1 { part / 2.0 } else { part }
            };
            let mut p = Profile {
                members: c.items.iter().filter_map(|i| i.bookmark).collect(),
                declined: c.declined.iter().copied().collect(),
                pages: inside.iter().filter(|t| !t.page.is_empty()).map(|t| t.page.clone()).collect(),
                tags: HashMap::new(),
                sites: HashMap::new(),
                words: HashMap::new(),
            };
            for (tag, n) in count(inside.iter().flat_map(|t| &t.tags)) {
                p.tags.insert(*tag, 1.2 * shared(n) * rare(tags.get(tag)));
            }
            for (site, n) in count(inside.iter().map(|t| &t.site)) {
                if !site.is_empty() {
                    p.sites.insert(site.clone(), shared(n) * rare(sites.get(site)));
                }
            }
            for (word, n) in count(inside.iter().flat_map(|t| t.words.keys())) {
                // Titles often end with the website's name, which counts already.
                if n > 1 && !p.sites.keys().any(|s| s.contains(word.as_str())) {
                    p.words.insert(word.clone(), 0.9 * shared(n) * rare(words.get(word)));
                }
            }
            let name = subject_words(&c.name);
            for tag in &lib.tags {
                let words = subject_words(&tag.name);
                let named = !words.is_empty() && words.keys().all(|w| name.contains_key(w));
                if named || fold(tag.name.trim()) == fold(c.name.trim()) {
                    let w = p.tags.entry(tag.id).or_default();
                    *w = w.max(NAMED);
                }
            }
            // The user's own words for it say most, its name before all.
            let headings = c.items.iter().filter(|i| i.bookmark.is_none()).map(|i| i.text.as_str());
            let own = std::iter::once((c.name.as_str(), 1.1))
                .chain(std::iter::once(c.about.as_str()).chain(headings).map(|t| (t, 0.5)));
            for (text, weight) in own {
                for word in subject_words(text).into_keys() {
                    let w = weight * rare(words.get(&word));
                    let old = p.words.entry(word).or_default();
                    *old = old.max(w);
                }
            }
            p
        };
        let profiles = lib.collections.iter().map(|c| (c.id, profile(c))).collect();
        Suggester { traits, place, profiles }
    }

    fn compare(p: &Profile, t: &Traits) -> Option<Suggestion> {
        if p.members.contains(&t.id) || p.declined.contains(&t.id) || p.pages.contains(&t.page) {
            return None;
        }
        let mut why: Vec<(f32, Why)> = Vec::new();
        if t.connected.iter().any(|c| p.members.contains(c)) {
            why.push((0.6, Why::Connected));
        }
        why.extend(t.tags.iter().filter_map(|tag| Some((*p.tags.get(tag)?, Why::Tag(*tag)))));
        why.extend(p.sites.get(&t.site).map(|w| (*w, Why::Site(t.site.clone()))));
        // A long text has something in common with everything: only its best words count.
        let mut words: Vec<(f32, Why)> = t
            .words
            .iter()
            .filter_map(|(word, written)| Some((*p.words.get(word)?, Why::Word(written.clone()))))
            .collect();
        words.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| format!("{:?}", a.1).cmp(&format!("{:?}", b.1))));
        why.extend(words.into_iter().take(3));
        let score = why.iter().map(|w| w.0).sum();
        if score < ENOUGH {
            return None;
        }
        why.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Not what hardly counted.
        let why = why.into_iter().filter(|w| w.0 > 0.1).map(|w| w.1).collect();
        Some(Suggestion { id: t.id, why, score })
    }

    /// What seems to belong in a collection but isn't there, best first.
    pub fn for_collection(&self, id: Id) -> Vec<Suggestion> {
        let Some(p) = self.profiles.get(&id) else { return Vec::new() };
        let mut found: Vec<Suggestion> = self.traits.iter().filter_map(|t| Self::compare(p, t)).collect();
        found.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        let mut pages = HashSet::new();
        found.retain(|s| {
            let page = &self.traits[self.place[&s.id]].page;
            page.is_empty() || pages.insert(page)
        });
        found.truncate(MAX_FOR_COLLECTION);
        found
    }

    /// The collection this bookmark or note seems to belong in most, if there is one.
    pub fn collection_for(&self, id: Id) -> Option<Id> {
        let t = &self.traits[*self.place.get(&id)?];
        self.profiles
            .iter()
            .filter_map(|(c, p)| Some((Self::compare(p, t)?.score, *c)))
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
            .map(|(_, c)| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{BookmarkInput, Db, ReadState};

    #[test]
    fn suggests_from_the_same_site_and_the_title() {
        let path = std::env::temp_dir().join(format!("mobe-suggest-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = Db::open(&path).unwrap();
        let [news, cooking, rare, art] = ["Zz News", "Cuisine", "Rare", "Art"].map(|n| db.add_tag(n, 0).unwrap());
        let mut add = |url: String, tag_ids| {
            let b = BookmarkInput {
                folder_id: None,
                title: "x".into(),
                url,
                notes: String::new(),
                read_state: ReadState::None,
                tag_ids,
            };
            db.add_bookmark(&b).unwrap();
        };
        for i in 0..10 {
            add(format!("https://www.paper.example/{i}"), if i == 0 { vec![news, rare] } else { vec![news] });
        }
        add("https://other.example/".into(), vec![cooking]);
        let lib = db.load().unwrap();
        assert_eq!(tags(&lib, "https://paper.example/new", ""), [news], "not the tag used once in ten");
        assert_eq!(tags(&lib, "https://paper.example/new", "La cuisine d\u{2019}hiver"), [news, cooking]);
        assert_eq!(tags(&lib, "https://unknown.example/", "How to start"), Vec::<Id>::new());
        assert_eq!(tags(&lib, "https://unknown.example/", "Modern ART!"), [art]);
        assert_eq!(tags(&lib, "https://other.example/", ""), Vec::<Id>::new(), "a page isn't its own example");
        assert_eq!(tags(&lib, "", "Art"), Vec::<Id>::new());
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    /// Fills a database with (title, address or "", notes, tags).
    fn filled(name: &str, items: &[(&str, &str, &str, &[&str])]) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("mobe-suggest-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = Db::open(&path).unwrap();
        for (title, url, notes, tags) in items {
            let mut tag_ids = Vec::new();
            for t in *tags {
                let known = db.load().unwrap().tags.iter().find(|x| x.name == *t).map(|x| x.id);
                tag_ids.push(known.unwrap_or_else(|| db.add_tag(t, 0).unwrap()));
            }
            let b = BookmarkInput {
                folder_id: None,
                title: title.to_string(),
                url: url.to_string(),
                notes: notes.to_string(),
                read_state: ReadState::None,
                tag_ids,
            };
            db.add_bookmark(&b).unwrap();
        }
        (db, path)
    }

    #[test]
    fn suggests_what_belongs_in_a_collection() {
        let mut items: Vec<(&str, &str, &str, &[&str])> = vec![
            ("Kyoto in autumn", "https://travel.example/kyoto", "", &["japan", "web"]), // 1
            ("Rail pass prices", "https://rail.example/pass", "", &["japan"]),          // 2
            ("Tokyo ramen map", "https://food.example/ramen", "", &["japan", "web"]),   // 3
            ("Learning the language of Japan", "https://learn.example/", "", &[]),      // 4
            ("", "", "Ask Sam about the ryokan near Kyoto", &["japan"]),                // 5
            ("Kyoto in autumn", "http://www.travel.example/kyoto/", "", &["japan"]),    // 6: a copy of 1
            ("Borrow checker explained", "https://rust.example/borrow", "", &["code", "web"]), // 7
            ("The best new things of 2024", "https://blog.example/", "trip", &["web"]), // 8
        ];
        let others: Vec<(String, String)> =
            (0..60).map(|i| (format!("Subject{i} number{i}"), format!("https://site{i}.example/"))).collect();
        items.extend(others.iter().map(|(t, u)| (t.as_str(), u.as_str(), "", &["web"] as &[&str])));
        let (mut db, path) = filled("collection", &items);
        let trip = db.add_collection("Japan 2024", "", 0, &[1, 2]).unwrap();
        let code = db.add_collection("Things", "", 0, &[]).unwrap();
        let ids = |db: &Db, c| -> Vec<Id> {
            Suggester::new(&db.load().unwrap()).for_collection(c).iter().map(|s| s.id).collect()
        };
        let mut found = ids(&db, trip);
        found.sort();
        assert_eq!(found, [3, 4, 5], "by tag and by name, but no copy of what is in it, and not by a tag all have");
        assert!(ids(&db, code).is_empty(), "nothing is known about it");
        db.add_to_collection(code, &[3]).unwrap();
        assert!(ids(&db, code).is_empty(), "one thing in it doesn't say what it is about");

        let lib = db.load().unwrap();
        let s = Suggester::new(&lib);
        let japan = lib.tags.iter().find(|t| t.name == "japan").unwrap().id;
        let why = |id| s.for_collection(trip).into_iter().find(|x| x.id == id).unwrap().why;
        assert!(why(3).contains(&Why::Tag(japan)));
        assert_eq!(why(4), [Why::Word("japan".into())]);
        assert_eq!((s.collection_for(5), s.collection_for(7), s.collection_for(1)), (Some(trip), None, None));

        // Said no to, taken out, in the Trash; and one that is connected to something in it.
        db.decline_suggestion(trip, 3).unwrap();
        db.add_to_collection(trip, &[4]).unwrap();
        db.remove_from_collection(trip, &[4]).unwrap();
        db.trash_bookmarks(&[5]).unwrap();
        db.connect_all(&[2, 7]).unwrap();
        assert_eq!(ids(&db, trip), [7]);
        db.delete_bookmark_forever(3).unwrap();
        assert_eq!(db.load().unwrap().collection(trip).unwrap().declined, [4]);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_collection_named_like_a_tag() {
        // A tag that a quarter of everything has, and one that a few have.
        let rows: Vec<(String, String)> =
            (0..400).map(|i| (format!("Subject{i}"), format!("https://site{i}.example/"))).collect();
        let tags = |i: usize| -> &[&str] {
            match i {
                0..100 => &["Software"],
                100..105 => &["restaurants"],
                105 => &["C"],
                _ => &[],
            }
        };
        let items: Vec<(&str, &str, &str, &[&str])> =
            rows.iter().enumerate().map(|(i, (t, u))| (t.as_str(), u.as_str(), "", tags(i))).collect();
        let (mut db, path) = filled("named", &items);
        for (name, n) in [("Restaurants", 5), ("software", 12), ("Useful software", 12), ("C", 1), ("Garden", 0)] {
            let c = db.add_collection(name, "", 0, &[]).unwrap();
            assert_eq!(Suggester::new(&db.load().unwrap()).for_collection(c).len(), n, "{name}");
        }
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn words_about_a_subject() {
        let mut w: Vec<_> =
            subject_words("The 12 Best Crêpes & recipes: AI, glass, l\u{2019}été").into_iter().collect();
        w.sort();
        let w: Vec<(&str, &str)> = w.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(w, [("ai", "ai"), ("crepe", "crêpes"), ("ete", "été"), ("glass", "glass"), ("recipe", "recipes")]);
    }

    /// cargo test --release suggesting_is_fast -- --ignored --nocapture
    #[test]
    #[ignore]
    fn suggesting_is_fast() {
        let notes = "some words of a note that goes on for a while ".repeat(6);
        let rows: Vec<(String, String)> = (0..10_000)
            .map(|i| (format!("Page {i} about topic{}", i % 90), format!("https://s{}.example/{i}", i % 300)))
            .collect();
        let items: Vec<(&str, &str, &str, &[&str])> =
            rows.iter().map(|(t, u)| (t.as_str(), u.as_str(), notes.as_str(), &[] as &[&str])).collect();
        let (mut db, path) = filled("fast", &items);
        for i in 0..30 {
            db.add_collection(&format!("Topic{i}"), "", 0, &[i + 1, i + 91, i + 181]).unwrap();
        }
        let lib = db.load().unwrap();
        let start = std::time::Instant::now();
        let s = Suggester::new(&lib);
        let made = start.elapsed();
        assert!(!s.for_collection(1).is_empty());
        println!("{made:?} to compare 10,000, then {:?} for a collection", start.elapsed() - made);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
