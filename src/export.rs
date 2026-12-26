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

/// For mentioning one that is elsewhere in the file: bookmarks are named by their address, and
/// notes by their text.
fn json_mention(b: &Bookmark) -> Value {
    if b.is_note() { json!({ "title": b.title, "note": b.notes }) } else { json!({ "title": b.title, "url": b.url }) }
}

/// Each connection once, as a pair.
fn json_connections(lib: &Library) -> Vec<Value> {
    let mut pairs = Vec::new();
    for a in lib.items() {
        for b in a.connected.iter().filter(|b| **b > a.id).filter_map(|b| lib.bookmark(*b)) {
            pairs.push(json!([json_mention(a), json_mention(b)]));
        }
    }
    pairs
}

fn json_collection(lib: &Library, c: &Collection) -> Value {
    let item = |i: &CollectionItem| {
        let Some(id) = i.bookmark else { return Some(json!({ "heading": i.text })) };
        let mut v = json_mention(lib.bookmark(id)?);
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
    let (notes, collections, connections) = match scope {
        Scope::All => (
            json_notes(lib, None),
            lib.collections.iter().map(|c| json_collection(lib, c)).collect::<Vec<_>>(),
            json_connections(lib),
        ),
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
        "connections": connections,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

// -------------------------------------------------------------------------
// One collection, to read or share
// -------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
pub struct CollectionOptions {
    /// Tags, and the notes written in bookmarks.
    pub private: bool,
}

/// What a file for other people can link to. Not "file://", which says how this computer's folders
/// are named, nor "javascript:".
fn is_shareable(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["http://", "https://", "ftp://"].iter().any(|p| lower.starts_with(p))
}

/// Text with its line breaks.
fn html_text(text: &str) -> String {
    escape(text.trim()).replace("\r\n", "\n").replace('\n', "<br>\n")
}

fn css(c: eframe::egui::Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// A web page in one file. `picture` gives the JPEG of a page's picture, if there is one.
pub fn collection_to_html(
    lib: &Library,
    c: &Collection,
    options: CollectionOptions,
    picture: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> String {
    use base64::Engine;
    let mut body = String::new();
    // Bookmarks that follow each other stand side by side.
    let mut in_grid = false;
    let mut grid = |body: &mut String, on: bool| {
        if on != in_grid {
            body.push_str(if on { "<ul class=\"cards\">\n" } else { "</ul>\n" });
            in_grid = on;
        }
    };
    for item in &c.items {
        let Some(id) = item.bookmark else {
            grid(&mut body, false);
            body.push_str(&format!("<h2>{}</h2>\n", escape(&item.text)));
            continue;
        };
        let Some(b) = lib.bookmark(id) else { continue };
        let mut extra = String::new();
        if !item.text.trim().is_empty() {
            extra += &format!("<p class=\"comment\">{}</p>\n", html_text(&item.text));
        }
        if options.private {
            if !b.is_note() && !b.notes.trim().is_empty() {
                extra += &format!("<p class=\"comment\">{}</p>\n", html_text(&b.notes));
            }
            let tags: Vec<String> =
                tag_names(lib, b).iter().map(|t| format!("<span class=\"tag\">{}</span>", escape(t))).collect();
            if !tags.is_empty() {
                extra += &format!("<p class=\"tags\">{}</p>\n", tags.join(" "));
            }
        }
        if b.is_note() {
            grid(&mut body, false);
            body.push_str("<section class=\"note\">\n");
            if !b.title.is_empty() {
                body.push_str(&format!("<h3>{}</h3>\n", escape(&b.title)));
            }
            if !b.notes.trim().is_empty() {
                body.push_str(&format!("<p>{}</p>\n", html_text(b.text_without_source())));
            }
            if let Some(url) = b.source() {
                let (href, site) = (escape(url), escape(&crate::db::domain_of(url)));
                body.push_str(&format!("<p class=\"site\">From <a href=\"{href}\">{site}</a></p>\n"));
            }
            body.push_str(&extra);
            body.push_str("</section>\n");
            continue;
        }
        grid(&mut body, true);
        let domain = b.domain();
        let top = match picture(&b.url) {
            Some(jpeg) => {
                // Logos and covers are shown whole, as on the cards in the app.
                let reader = image::ImageReader::with_format(std::io::Cursor::new(&jpeg), image::ImageFormat::Jpeg);
                let wide = reader.into_dimensions().is_ok_and(|(w, h)| w as f32 > h as f32 * 1.2);
                let whole = if wide { "" } else { " class=\"whole\"" };
                let data = base64::engine::general_purpose::STANDARD.encode(&jpeg);
                format!("<img{whole} alt=\"\" src=\"data:image/jpeg;base64,{data}\">")
            }
            None => {
                let (bg, fg) = crate::theme::LIGHT.tags[crate::theme::domain_color_index(&domain)];
                let letter = domain.chars().next().unwrap_or('?').to_uppercase().to_string();
                format!(
                    "<span class=\"letter\" style=\"background:{};color:{}\">{}</span>",
                    css(bg),
                    css(fg),
                    escape(&letter)
                )
            }
        };
        let name = escape(&b.title);
        let (open, close) = if is_shareable(&b.url) {
            (format!("<a href=\"{}\">", escape(b.url.trim())), "</a>")
        } else {
            (String::new(), "")
        };
        let site = if is_shareable(&b.url) { escape(&domain) } else { String::new() };
        body.push_str(&format!(
            "<li>\n{open}{top}<strong>{name}</strong>{close}\n<p class=\"site\">{site}</p>\n{extra}</li>\n"
        ));
    }
    grid(&mut body, false);

    let name = escape(&c.name);
    let about = if c.about.trim().is_empty() { String::new() } else { format!("<p>{}</p>\n", html_text(&c.about)) };
    let color = css(crate::theme::LIGHT.tags[c.color % crate::theme::TAG_COLOR_COUNT].1);
    let date = Local::now().format("%B %-d, %Y");
    // The policy at the top stops anything in the file from running or connecting.
    format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>{name}</title>
<style>
:root {{ color-scheme: light dark; --bg: #fff; --text: #1f1f1e; --soft: #6b6b68; --line: #e7e7e4; --note: #fcf1da; --note-soft: #85550b; }}
@media (prefers-color-scheme: dark) {{ :root {{ --bg: #1e1f22; --text: #e8e8e5; --soft: #a8a8a4; --line: #333439; --note: #3a3020; --note-soft: #e0b466; }} }}
* {{ box-sizing: border-box; }}
body {{ background: var(--bg); color: var(--text); font: 16px/1.5 "Segoe UI", system-ui, sans-serif; max-width: 62rem; margin: 0 auto; padding: 2.5rem 1.25rem 4rem; overflow-wrap: anywhere; }}
header {{ border-left: 6px solid {color}; padding-left: 1rem; margin-bottom: 1.5rem; }}
h1 {{ font-size: 1.9rem; line-height: 1.25; margin: 0; }}
header p {{ color: var(--soft); margin: .4rem 0 0; }}
h2 {{ font-size: 1.2rem; margin: 2rem 0 .75rem; }}
h3 {{ font-size: 1rem; margin: 0 0 .25rem; }}
.cards {{ list-style: none; margin: 0 0 1rem; padding: 0; display: grid; gap: 1rem; grid-template-columns: repeat(auto-fill, minmax(min(15rem, 100%), 1fr)); }}
.cards li {{ border: 1px solid var(--line); border-radius: 12px; overflow: hidden; padding-bottom: .75rem; break-inside: avoid; }}
.cards img, .letter {{ display: block; width: 100%; aspect-ratio: 16 / 9; }}
.cards img {{ object-fit: cover; background: #fff; }}
.cards img.whole {{ object-fit: contain; }}
.letter {{ display: grid; place-items: center; font-size: 2.25rem; font-weight: 600; }}
.cards a {{ color: inherit; text-decoration: none; display: block; }}
.cards a:hover strong, .cards a:focus-visible strong {{ text-decoration: underline; }}
.cards strong {{ display: block; line-height: 1.35; margin: .7rem .85rem 0; font-weight: 600; }}
.cards p {{ margin: .3rem .85rem 0; }}
.site {{ color: var(--soft); font-size: .82rem; }}
.comment {{ font-size: .92rem; }}
.tags {{ font-size: .78rem; }}
.tag {{ display: inline-block; border: 1px solid var(--line); border-radius: 1rem; padding: .05rem .55rem; }}
.note {{ background: var(--note); border-radius: 12px; padding: .9rem 1.1rem; margin: 0 0 1rem; break-inside: avoid; }}
.note p {{ margin: 0; }}
.note p + p {{ margin-top: .5rem; }}
.note .site, .note a {{ color: var(--note-soft); }}
footer {{ color: var(--soft); font-size: .8rem; margin-top: 2.5rem; }}
</style>
</head>
<body>
<header>
<h1>{name}</h1>
{about}</header>
<main>
{body}</main>
<footer>Made with MoBe Bookmarks on {date}</footer>
</body>
</html>
"#
    )
}

/// Text on one line that Markdown shows as it was typed.
fn md_text(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(line.len());
    for (i, c) in line.char_indices() {
        // Some only mean something at the start of a line.
        let special = r"\`*_[]<>|~".contains(c) || (i == 0 && "#+-=".contains(c));
        // "1. " would start a list.
        let numbered = matches!(c, '.' | ')') && i > 0 && line[..i].bytes().all(|b| b.is_ascii_digit());
        if special || numbered {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Text with its lines and paragraphs, each line after `start`.
fn md_lines(text: &str, start: &str) -> String {
    let lines: Vec<&str> = text.trim().lines().collect();
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        // Two spaces at the end keep the line break within a paragraph.
        let goes_on = !line.trim().is_empty() && lines.get(i + 1).is_some_and(|l| !l.trim().is_empty());
        let line = format!("{start}{}", md_text(line));
        out.push_str(line.trim_end());
        out.push_str(if goes_on { "  \n" } else { "\n" });
    }
    out
}

fn md_link(text: &str, url: &str) -> String {
    let url: String = url
        .trim()
        .chars()
        .map(|c| match c {
            '<' => "%3C".to_string(),
            '>' => "%3E".to_string(),
            c if c.is_whitespace() => "%20".to_string(),
            c => c.to_string(),
        })
        .collect();
    format!("[{}](<{url}>)", md_text(text))
}

pub fn collection_to_markdown(lib: &Library, c: &Collection, options: CollectionOptions) -> String {
    let mut parts: Vec<String> = vec![format!("# {}\n", md_text(&c.name))];
    if !c.about.trim().is_empty() {
        parts.push(md_lines(&c.about, ""));
    }
    // Bookmarks that follow each other are one list.
    let mut in_list = false;
    for item in &c.items {
        let Some(id) = item.bookmark else {
            parts.push(format!("## {}\n", md_text(&item.text)));
            in_list = false;
            continue;
        };
        let Some(b) = lib.bookmark(id) else { continue };
        let mut text = String::new();
        let start = if b.is_note() {
            if !b.title.is_empty() {
                text += &format!("> **{}**\n", md_text(&b.title));
                text += if b.notes.trim().is_empty() { "" } else { ">\n" };
            }
            if !b.notes.trim().is_empty() {
                text += &md_lines(b.text_without_source(), "> ");
            }
            if let Some(url) = b.source() {
                text += &format!(">\n> From {}\n", md_link(&crate::db::domain_of(url), url));
            }
            "> "
        } else {
            let name = if is_shareable(&b.url) { md_link(&b.title, &b.url) } else { md_text(&b.title) };
            text += &format!("- {name}\n");
            "  "
        };
        let mut more = vec![item.text.as_str()];
        if options.private && !b.is_note() {
            more.push(&b.notes);
        }
        for m in more.into_iter().filter(|m| !m.trim().is_empty()) {
            text += &format!("{}\n{}", start.trim_end(), md_lines(m, start));
        }
        let tags = if options.private { tag_names(lib, b) } else { Vec::new() };
        if !tags.is_empty() {
            let tags: Vec<String> = tags.iter().map(|t| md_text(t)).collect();
            text += &format!("{}\n{start}Tags: {}\n", start.trim_end(), tags.join(", "));
        }
        match parts.last_mut() {
            Some(list) if in_list && !b.is_note() => list.push_str(&text),
            _ => parts.push(text),
        }
        in_list = !b.is_note();
    }
    parts.join("\n")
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
        db.set_connections(loose, &[b.id, filed]).unwrap();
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
            db.import_connections(&crate::importer::json_connections(&file)).unwrap();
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
        let thought = back.notes.iter().find(|n| n.title.is_empty()).unwrap();
        let names: Vec<&str> = thought.connected.iter().map(|id| back.bookmark(*id).unwrap().name()).collect();
        assert_eq!((names.len(), names.contains(&"Plan")), (2, true), "connections: {names:?}");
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
    fn a_collection_as_a_file() {
        let mut lib = sample("collection");
        let html = |lib: &Library, private, picture: &dyn Fn(&str) -> Option<Vec<u8>>| {
            collection_to_html(lib, &lib.collections[0], CollectionOptions { private }, picture)
        };
        let page = html(&lib, false, &|_| Some(vec![1, 2, 3]));
        assert!(page.contains("<h1>My game</h1>\n<p>For the winter</p>") && page.contains("<h2>Engines</h2>"));
        assert!(page.contains("Q&amp;A &lt;tips&gt;") && !page.contains("<tips>"));
        assert!(page.contains("A thought<br>\nin two lines") && page.contains("<h3>Plan</h3>"));
        assert!(page.contains("The simple one") && page.contains("data:image/jpeg;base64,AQID"));
        assert!(!page.contains("a note") && !page.contains("class=\"tag\""), "only if asked for");
        assert_eq!(page.matches("<ul").count(), page.matches("</ul>").count());
        let page = html(&lib, true, &|_| None);
        assert!(page.contains("a note") && page.contains("class=\"tag\"") && page.contains("class=\"letter\""));

        let text = collection_to_markdown(&lib, &lib.collections[0], CollectionOptions::default());
        let expected = "# My game\n\nFor the winter\n\n> A thought  \n> in two lines\n\n## Engines\n\n\
                        - [Q&A \\<tips\\> \"quoted\"](<https://docs.rs/macroquad>)\n\n  The simple one\n\n\
                        > **Plan**\n>\n> Pick an engine\n";
        assert_eq!(text, expected);
        assert_eq!(md_text("1. *Not* a list"), "1\\. \\*Not\\* a list");
        assert_eq!(md_text("# no"), "\\# no");
        assert_eq!(md_link("a", "https://x.example/a (b)>c"), "[a](<https://x.example/a%20(b)%3Ec>)");

        // Nothing that runs, or tells about this computer.
        let id = lib.collections[0].items[2].bookmark.unwrap();
        for bad in ["javascript:alert(1)", "file:///C:/Users/me/secret.html"] {
            lib.bookmarks.iter_mut().find(|b| b.id == id).unwrap().url = bad.into();
            let options = CollectionOptions::default();
            assert!(!html(&lib, false, &|_| None).contains(bad));
            assert!(!collection_to_markdown(&lib, &lib.collections[0], options).contains(bad));
        }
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
