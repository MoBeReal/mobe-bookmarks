//! Tag suggestions: how other pages of the same website were tagged, and tags whose name
//! appears in the page's title.

use std::collections::HashMap;

use crate::db::{self, Id, Library};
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
}
