//! Export to a bookmarks HTML file (which every browser can import) or to JSON.

use chrono::{DateTime, Local};
use serde_json::{Value, json};

use crate::db::{Bookmark, Collection, CollectionItem, Id, Library, ReadState};

/// What to export: everything, or one folder with its subfolders.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    Folder(Id),
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn sorted(list: &[Bookmark], folder: Option<Id>) -> Vec<&Bookmark> {
    let mut v: Vec<&Bookmark> = list.iter().filter(|b| b.folder_id == folder).collect();
    v.sort_by_key(|b| (b.added_at, b.id));
    v
}

fn tag_names(lib: &Library, b: &Bookmark) -> Vec<String> {
    let mut names: Vec<String> = b.tag_ids.iter().filter_map(|t| lib.tag(*t)).map(|t| t.name.clone()).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Number of bookmarks and notes in what is exported. (Notes only go in JSON files.)
pub fn count(lib: &Library, scope: Scope) -> (usize, usize) {
    match scope {
        Scope::All => (lib.bookmarks.len(), lib.notes.len()),
        Scope::Folder(id) => {
            let ids = lib.descendants(id);
            let inside =
                |list: &[Bookmark]| list.iter().filter(|b| b.folder_id.is_some_and(|f| ids.contains(&f))).count();
            (inside(&lib.bookmarks), inside(&lib.notes))
        }
    }
}

// -------------------------------------------------------------------------
// HTML (Netscape bookmark format)
// -------------------------------------------------------------------------

pub fn to_html(lib: &Library, scope: Scope) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <!-- Exported by MoBe Bookmarks. Import it in any browser (bookmarks → import → HTML file). -->\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    match scope {
        Scope::All => {
            for f in lib.children(None) {
                html_folder(lib, f.id, &f.name, 1, &mut out);
            }
            for b in sorted(&lib.bookmarks, None) {
                html_link(lib, b, 1, &mut out);
            }
        }
        Scope::Folder(id) => {
            if let Some(f) = lib.folder(id) {
                html_folder(lib, f.id, &f.name, 1, &mut out);
            }
        }
    }
    out.push_str("</DL><p>\n");
    out
}

fn html_folder(lib: &Library, id: Id, name: &str, depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    out.push_str(&format!("{pad}<DT><H3>{}</H3>\n{pad}<DL><p>\n", escape(name)));
    for f in lib.children(Some(id)) {
        html_folder(lib, f.id, &f.name, depth + 1, out);
    }
    for b in sorted(&lib.bookmarks, Some(id)) {
        html_link(lib, b, depth + 1, out);
    }
    out.push_str(&format!("{pad}</DL><p>\n"));
}

fn html_link(lib: &Library, b: &Bookmark, depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    let tags = tag_names(lib, b);
    let tags_attr = if tags.is_empty() { String::new() } else { format!(" TAGS=\"{}\"", escape(&tags.join(","))) };
    out.push_str(&format!(
        "{pad}<DT><A HREF=\"{}\" ADD_DATE=\"{}\"{tags_attr}>{}</A>\n",
        escape(&b.url),
        b.added_at,
        escape(&b.title)
    ));
    if !b.notes.trim().is_empty() {
        out.push_str(&format!("{pad}<DD>{}\n", escape(b.notes.trim())));
    }
}

// -------------------------------------------------------------------------
// JSON (everything the app knows, easy to read or process)
// -------------------------------------------------------------------------

fn iso(unix: i64) -> String {
    DateTime::from_timestamp(unix, 0).map(|t| t.with_timezone(&Local).to_rfc3339()).unwrap_or_default()
}

fn json_bookmark(lib: &Library, b: &Bookmark) -> Value {
    let reading = match b.read_state {
        ReadState::None => Value::Null,
        ReadState::Unread => json!("unread"),
        ReadState::Read => json!("read"),
    };
    let mut v = json!({
        "title": b.title,
        "url": b.url,
        "added": iso(b.added_at),
        "tags": tag_names(lib, b),
    });
    let obj = v.as_object_mut().unwrap();
    if !b.notes.trim().is_empty() {
        obj.insert("notes".into(), json!(b.notes));
    }
    if let Some(original) = &b.original_url {
        obj.insert("original_url".into(), json!(original));
    }
    if !reading.is_null() {
        obj.insert("reading_list".into(), reading);
    }
    if b.link_status != crate::db::LinkStatus::Unchecked {
        obj.insert("link_check".into(), json!(format!("{:?}", b.link_status).to_lowercase()));
    }
    v
}

fn json_notes(lib: &Library, folder: Option<Id>) -> Vec<Value> {
    sorted(&lib.notes, folder)
        .into_iter()
        .map(|n| json!({ "title": n.title, "text": n.notes, "added": iso(n.added_at), "tags": tag_names(lib, n) }))
        .collect()
}

/// Bookmarks are named by their address, and notes by their text.
fn json_collection(lib: &Library, c: &Collection) -> Value {
    let item = |i: &CollectionItem| {
        let Some(id) = i.bookmark else { return Some(json!({ "heading": i.text })) };
        let b = lib.bookmark(id)?;
        let mut v = if b.is_note() {
            json!({ "title": b.title, "note": b.notes })
        } else {
            json!({ "title": b.title, "url": b.url })
        };
        if !i.text.is_empty() {
            v["comment"] = json!(i.text);
        }
        Some(v)
    };
    json!({
        "name": c.name,
        "about": c.about,
        "color": color_name(c.color),
        "items": c.items.iter().filter_map(item).collect::<Vec<_>>(),
    })
}

fn color_name(color: usize) -> &'static str {
    crate::theme::TAG_NAMES[color % crate::theme::TAG_COLOR_COUNT]
}

fn json_folder(lib: &Library, id: Id, name: &str) -> Value {
    json!({
        "name": name,
        "folders": lib.children(Some(id)).iter().map(|f| json_folder(lib, f.id, &f.name)).collect::<Vec<_>>(),
        "bookmarks": sorted(&lib.bookmarks, Some(id)).iter().map(|b| json_bookmark(lib, b)).collect::<Vec<_>>(),
        "notes": json_notes(lib, Some(id)),
    })
}

pub fn to_json(lib: &Library, scope: Scope) -> String {
    let (folders, loose): (Vec<Value>, Vec<Value>) = match scope {
        Scope::All => (
            lib.children(None).iter().map(|f| json_folder(lib, f.id, &f.name)).collect(),
            sorted(&lib.bookmarks, None).iter().map(|b| json_bookmark(lib, b)).collect(),
        ),
        Scope::Folder(id) => {
            (lib.folder(id).map(|f| vec![json_folder(lib, f.id, &f.name)]).unwrap_or_default(), Vec::new())
        }
    };
    let tags: Vec<Value> = lib.tags.iter().map(|t| json!({ "name": t.name, "color": color_name(t.color) })).collect();
    let searches: Vec<Value> = match scope {
        Scope::All => lib.searches.iter().map(|s| json!({ "name": s.name, "search": s.query })).collect(),
        Scope::Folder(_) => Vec::new(),
    };
    let (notes, collections) = match scope {
        Scope::All => {
            (json_notes(lib, None), lib.collections.iter().map(|c| json_collection(lib, c)).collect::<Vec<_>>())
        }
        Scope::Folder(_) => Default::default(),
    };
    let doc = json!({
        "exported_by": "MoBe Bookmarks",
        "format": 1,
        "exported_at": Local::now().to_rfc3339(),
        "bookmark_count": count(lib, scope).0,
        "tags": tags,
        "searches": searches,
        "folders": folders,
        "unsorted": loose,
        "notes": notes,
        "collections": collections,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::importer::{Node, count_links, parse_html};

    fn sample(name: &str) -> Library {
        let path = std::env::temp_dir().join(format!("mobe-export-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = crate::db::Db::open(&path).unwrap();
        db.seed_samples().unwrap();
        let lib = db.load().unwrap();
        // A title that needs escaping.
        let b = lib.bookmarks[0].clone();
        db.update_bookmark(
            b.id,
            &crate::db::BookmarkInput {
                folder_id: b.folder_id,
                title: "Q&A <tips> \"quoted\"".into(),
                url: b.url.clone(),
                notes: "a note".into(),
                read_state: b.read_state,
                tag_ids: b.tag_ids.clone(),
            },
        )
        .unwrap();
        // One switched to an archived copy.
        let old = &lib.bookmarks[1];
        let copy = format!("https://web.archive.org/web/2020/{}", old.url);
        db.use_archived(&[(old.id, copy, "copy".into())]).unwrap();
        db.add_search("To read", "is:unread \"rust\"").unwrap();
        let mut note = |folder_id, title: &str, notes: &str| {
            let n = crate::db::BookmarkInput {
                folder_id,
                title: title.into(),
                url: String::new(),
                notes: notes.into(),
                read_state: ReadState::None,
                tag_ids: vec![lib.tags[0].id],
            };
            db.add_bookmark(&n).unwrap()
        };
        let loose = note(None, "", "A thought\nin two lines");
        let filed = note(b.folder_id, "Plan", "Pick an engine");
        let c = db.add_collection("My game", "For the winter", 3, &[loose, b.id, filed]).unwrap();
        let mut items = db.load().unwrap().collections[0].items.clone();
        items.insert(1, CollectionItem { bookmark: None, text: "Engines".into() });
        items[2].text = "The simple one".into();
        db.set_collection_items(c, &items).unwrap();
        db.load().unwrap()
    }

    #[test]
    fn html_round_trip() {
        let lib = sample("html");
        let html = to_html(&lib, Scope::All);
        let nodes = parse_html(&html);
        assert_eq!(count_links(&nodes), lib.bookmarks.len());
        let names: Vec<&str> = nodes
            .iter()
            .filter_map(|n| if let Node::Folder { name, .. } = n { Some(name.as_str()) } else { None })
            .collect();
        assert_eq!(names, vec!["Gaming", "Learning", "News"]);
        assert!(html.contains("Q&amp;A &lt;tips&gt; &quot;quoted&quot;"));
        // Tags come back on re-import.
        fn find<'a>(nodes: &'a [Node], url: &str) -> Option<&'a crate::importer::Link> {
            nodes.iter().find_map(|n| match n {
                Node::Link(l) if l.url == url => Some(l),
                Node::Folder { children, .. } => find(children, url),
                _ => None,
            })
        }
        let l = find(&nodes, "https://docs.rs/macroquad").unwrap();
        assert_eq!(l.tags, vec!["games", "rust"]);
    }

    #[test]
    fn json_round_trip() {
        let lib = sample("jsonrt");
        let file = std::env::temp_dir().join(format!("mobe-export-rt-{}.json", std::process::id()));
        std::fs::write(&file, to_json(&lib, Scope::All)).unwrap();
        let src = crate::importer::Source::file(file.clone());
        assert!(src.kind == crate::importer::SourceKind::Json);
        let roots = crate::importer::load(&src).unwrap();
        let colors = crate::importer::json_tag_colors(&file);
        assert_eq!(colors.get("art"), Some(&2));

        // Import into an empty database: everything comes back, without a container folder.
        let path = std::env::temp_dir().join(format!("mobe-export-rt-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (mut db, _) = crate::db::Db::open(&path).unwrap();
        let refs: Vec<&crate::importer::Root> = roots.iter().collect();
        let opts = crate::db::ImportOptions { container: None, skip_duplicates: true, tag_colors: Some(&colors) };
        let r = db.import(&refs, &opts).unwrap();
        for _ in 0..2 {
            db.import_searches(&crate::importer::json_searches(&file)).unwrap();
            db.import_collections(&crate::importer::json_collections(&file)).unwrap();
        }
        assert_eq!((r.added, r.notes), (lib.bookmarks.len() + 2, 2));
        let again = db.import(&refs, &opts).unwrap();
        assert_eq!((again.added, again.duplicates), (0, r.added), "notes that are there already are skipped too");
        let back = db.load().unwrap();
        // Titles, texts and comments, as the ids are others now.
        let picture = |lib: &Library| {
            let c = &lib.collections[0];
            let items = c.items.iter().map(|i| {
                let b = i.bookmark.map(|b| lib.bookmark(b).unwrap());
                (b.map(|b| (b.title.clone(), b.url.clone(), b.notes.clone(), b.tag_ids.len())), i.text.clone())
            });
            (c.name.clone(), c.about.clone(), c.color, items.collect::<Vec<_>>())
        };
        assert_eq!(back.collections.len(), 1);
        assert_eq!(picture(&back), picture(&lib));
        assert_eq!(back.notes.iter().filter(|n| n.folder_id.is_none()).count(), 1);
        assert_eq!(back.searches, lib.searches, "saved searches too, once each");
        assert_eq!(back.bookmarks.iter().filter(|b| b.folder_id.is_none()).count(), 1, "crates.io stays unsorted");
        let q = back.bookmarks.iter().find(|b| b.title.starts_with("Q&A")).unwrap();
        assert_eq!(q.notes, "a note");
        let rescued = back.bookmarks.iter().find(|b| b.url.starts_with("https://web.archive.org/")).unwrap();
        assert_eq!(rescued.original_url, lib.bookmarks.iter().find_map(|b| b.original_url.clone()));
        assert_ne!(rescued.domain(), "web.archive.org");
        assert_eq!(back.bookmarks.iter().filter(|b| b.read_state == ReadState::Unread).count(), 3);
        assert_eq!(back.tags.iter().find(|t| t.name == "art").unwrap().color, 2);
        assert_eq!(
            back.folder_path(back.folders.iter().find(|f| f.name == "Rust gamedev").unwrap().id),
            "Gaming / Rust gamedev"
        );

        // HTML keeps notes too.
        let nodes = parse_html(&to_html(&lib, Scope::All));
        fn notes(nodes: &[Node]) -> Vec<String> {
            nodes
                .iter()
                .flat_map(|n| match n {
                    Node::Link(l) if !l.notes.is_empty() => vec![l.notes.clone()],
                    Node::Folder { children, .. } => notes(children),
                    _ => vec![],
                })
                .collect()
        }
        assert_eq!(notes(&nodes), vec!["a note"]);
    }

    #[test]
    fn folder_scope_and_json() {
        let lib = sample("json");
        let gaming = lib.folders.iter().find(|f| f.name == "Gaming").unwrap().id;
        let html = to_html(&lib, Scope::Folder(gaming));
        assert_eq!(count_links(&parse_html(&html)), 5);
        assert_eq!(count(&lib, Scope::Folder(gaming)), (5, 1));

        let v: Value = serde_json::from_str(&to_json(&lib, Scope::All)).unwrap();
        assert_eq!(v["bookmark_count"], lib.bookmarks.len());
        assert_eq!(v["folders"][0]["name"], "Gaming");
        assert_eq!(v["unsorted"][0]["url"], "https://crates.io/");
    }
}
