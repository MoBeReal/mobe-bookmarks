//! What the browser extension can ask for, answered by the helper program
//! (`mobe-bookmarks-host`), which the browser starts through "native messaging".
//!
//! Each message is JSON preceded by its length (4 bytes, in the computer's byte order).
//! Requests look like `{"cmd": "info", "url": "https://…"}`; answers always have `"ok"`.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::time::Duration;

use base64::Engine;
use eframe::egui::Color32;
use serde_json::{Value, json};

use crate::db::{self, BookmarkInput, Db, Id, Library, ReadState};
use crate::theme;

/// The browser never sends more than 4 GB, but a sane limit protects against garbage.
const MAX_MESSAGE: usize = 8 * 1024 * 1024;

/// Setting the app watches to say "Saved from your browser: …".
pub const LAST_SAVED_SETTING: &str = "browser_saved";
/// Folder chosen the last time something was saved from the browser.
const LAST_FOLDER_SETTING: &str = "browser_folder";
/// Collections chosen for the last note written in the browser (ids, with commas).
const NOTE_COLLECTIONS_SETTING: &str = "browser_note_collections";

/// Reads one message. `Ok(None)` when the browser closed the connection.
pub fn read_message(input: &mut impl Read) -> io::Result<Option<Value>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_MESSAGE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "message too large"));
    }
    let mut buf = vec![0u8; len];
    input.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

pub fn write_message(output: &mut impl Write, message: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(message)?;
    output.write_all(&(bytes.len() as u32).to_ne_bytes())?;
    output.write_all(&bytes)?;
    output.flush()
}

/// Answers messages until the browser closes the connection.
pub fn serve(db: &mut Result<Db, String>, input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    while let Some(request) = read_message(input)? {
        let answer = match db {
            Ok(db) => handle(db, &request),
            Err(e) => error(e.clone()),
        };
        write_message(output, &answer)?;
    }
    Ok(())
}

fn error(message: impl Into<String>) -> Value {
    json!({ "ok": false, "error": message.into() })
}

/// Answers one request.
pub fn handle(db: &mut Db, request: &Value) -> Value {
    let cmd = request.get("cmd").and_then(Value::as_str).unwrap_or("");
    let result = match cmd {
        "hello" => Ok(json!({
            "ok": true, "app": crate::APP_NAME, "version": env!("CARGO_PKG_VERSION"),
            // So the extension can tell that the app has replaced its files with newer ones.
            "extension": crate::browsers::installed_extension(),
        })),
        "lookup" => lookup(db, request),
        "info" => info(db, request),
        "save" => save(db, request),
        "save_note" => save_note(db, request),
        "quick_save" => quick_save(db, request),
        "trash" => trash(db, request),
        "tabs_info" => tabs_info(db, request),
        "save_tabs" => save_tabs(db, request),
        "search" => search(db, request),
        _ => Err(format!("Unknown request \u{201C}{cmd}\u{201D}")),
    };
    result.unwrap_or_else(error)
}

type Answer = Result<Value, String>;

fn db_err(e: rusqlite::Error) -> String {
    format!("The bookmarks database could not be used: {e}")
}

fn str_field<'a>(request: &'a Value, key: &str) -> &'a str {
    request.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

fn url_field(request: &Value) -> Result<String, String> {
    let url = str_field(request, "url");
    if !db::is_supported_url(url) {
        return Err("Only web pages (http and https addresses) can be saved.".into());
    }
    Ok(url.to_string())
}

/// The saved bookmark with this address (ignoring small differences such as a trailing slash).
fn find(lib: &Library, url: &str) -> Option<Id> {
    let key = db::url_key(url);
    let same = |u: &str| db::url_key(u) == key;
    // A page switched to its archived copy still counts as saved.
    lib.bookmarks
        .iter()
        .find(|b| same(&b.url))
        .or_else(|| lib.bookmarks.iter().find(|b| b.original_url.as_deref().is_some_and(same)))
        .map(|b| b.id)
}

fn folder_name(lib: &Library, folder: Option<Id>) -> String {
    match folder {
        Some(id) => lib.folder_path(id),
        None => "Unsorted".into(),
    }
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// Leaves a message for the app to show ("Saved from your browser: …").
fn remember_save(db: &Db, message: &str) {
    let stamp = chrono::Utc::now().timestamp_millis();
    // Failing to write it changes nothing else.
    let _ = db.set_setting(LAST_SAVED_SETTING, &format!("{stamp}\t{message}"));
}

/// Is this address saved? (For the mark on the toolbar button.)
fn lookup(db: &Db, request: &Value) -> Answer {
    let url = str_field(request, "url");
    if !db::is_supported_url(url) {
        return Ok(json!({ "ok": true, "saved": false }));
    }
    let lib = db.load().map_err(db_err)?;
    Ok(json!({ "ok": true, "saved": find(&lib, url).is_some() }))
}

/// Everything the save window needs: folders, tags, and the bookmark if the page is saved.
fn info(db: &Db, request: &Value) -> Answer {
    let lib = db.load().map_err(db_err)?;
    let folders: Vec<Value> = lib
        .folder_tree()
        .into_iter()
        .map(|(depth, f)| json!({ "id": f.id, "name": f.name, "path": lib.folder_path(f.id), "depth": depth }))
        .collect();
    let mut tags: Vec<&db::Tag> = lib.tags.iter().collect();
    tags.sort_by_key(|t| t.name.to_lowercase());
    let tags: Vec<Value> = tags.iter().map(|t| json!({ "name": t.name, "color": t.color })).collect();
    let style =
        |p: &theme::Palette| -> Vec<Value> { p.tags.iter().map(|(bg, fg)| json!([hex(*bg), hex(*fg)])).collect() };

    let url = str_field(request, "url");
    let bookmark = find(&lib, url).and_then(|id| lib.bookmark(id)).map(|b| {
        json!({
            "id": b.id,
            "title": b.title,
            "url": b.url,
            "folder_id": b.folder_id,
            "folder": folder_name(&lib, b.folder_id),
            "tags": b.tag_ids.iter().filter_map(|t| lib.tag(*t)).map(|t| t.name.clone()).collect::<Vec<_>>(),
            "notes": b.notes,
            "read_later": b.read_state != ReadState::None,
            "added_at": b.added_at,
            "collections": lib.collections.iter().filter(|c| c.contains(b.id)).map(|c| c.id).collect::<Vec<_>>(),
        })
    });
    let collections: Vec<Value> =
        lib.collections.iter().map(|c| json!({ "id": c.id, "name": c.name, "color": c.color })).collect();
    let note_collections: Vec<Id> = db
        .setting(NOTE_COLLECTIONS_SETTING)
        .map(|s| s.split(',').filter_map(|id| id.parse().ok()).filter(|id| lib.collection(*id).is_some()).collect())
        .unwrap_or_default();
    let suggested: Vec<String> = crate::suggest::tags(&lib, url, str_field(request, "title"))
        .into_iter()
        .filter_map(|id| lib.tag(id))
        .map(|t| t.name.clone())
        .collect();
    // The last folder used, if it still exists.
    let last_folder: Option<Id> =
        db.setting(LAST_FOLDER_SETTING).and_then(|s| s.parse().ok()).filter(|id| lib.folder(*id).is_some());
    Ok(json!({
        "ok": true,
        "folders": folders,
        "tags": tags,
        "tag_styles": { "light": style(&theme::LIGHT), "dark": style(&theme::DARK) },
        "last_folder": last_folder,
        "bookmark": bookmark,
        // The address it would be saved with.
        "address": db.address_to_save(url),
        "suggested": suggested,
        "collections": collections,
        "note_collections": note_collections,
    }))
}

/// Tag ids for these names, creating the tags that don't exist yet.
fn tag_ids(db: &Db, lib: &Library, names: &[String]) -> Result<Vec<Id>, String> {
    let mut ids = Vec::new();
    let mut created = 0;
    for name in names {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        let id = match lib.tags.iter().find(|t| t.name.eq_ignore_ascii_case(name)) {
            Some(t) => t.id,
            None => {
                // Same colour choice as the app's "New tag".
                let color = (lib.tags.len() + created) % theme::TAG_COLOR_COUNT;
                created += 1;
                db.add_tag(name, color).map_err(db_err)?
            }
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    Ok(ids)
}

/// The collections chosen in the save window. None if it didn't say (an older extension).
fn chosen_collections(lib: &Library, request: &Value) -> Result<Option<Vec<Id>>, String> {
    let Some(list) = request.get("collections").and_then(Value::as_array) else { return Ok(None) };
    let ids: Vec<Id> = list.iter().filter_map(Value::as_i64).collect();
    if ids.iter().any(|id| lib.collection(*id).is_none()) {
        return Err("That collection no longer exists. Close this window and try again.".into());
    }
    Ok(Some(ids))
}

/// Puts a bookmark or note in exactly these collections, and in the new one if a name was
/// given for it. Returns the names of the collections it is in.
fn set_collections(db: &mut Db, request: &Value, id: Id, mut chosen: Vec<Id>) -> Result<Vec<String>, String> {
    let lib = db.load().map_err(db_err)?;
    let name = str_field(request, "new_collection");
    if !name.is_empty() {
        // One with this name is used rather than making a second.
        let same = lib.collections.iter().find(|c| c.name.to_lowercase() == name.to_lowercase());
        chosen.push(match same {
            Some(c) => c.id,
            None => db.add_collection(name, "", lib.collections.len() % theme::TAG_COLOR_COUNT, &[]).map_err(db_err)?,
        });
    }
    for c in lib.collections.iter().filter(|c| c.contains(id) && !chosen.contains(&c.id)) {
        let items: Vec<_> = c.items.iter().filter(|i| i.bookmark != Some(id)).cloned().collect();
        db.set_collection_items(c.id, &items).map_err(db_err)?;
    }
    for c in &chosen {
        db.add_to_collection(*c, &[id]).map_err(db_err)?;
    }
    let lib = db.load().map_err(db_err)?;
    Ok(lib.collections.iter().filter(|c| c.contains(id)).map(|c| c.name.clone()).collect())
}

/// Saves a page from the save window: new, or changes to a saved one.
fn save(db: &mut Db, request: &Value) -> Answer {
    let mut url = url_field(request)?;
    let lib = db.load().map_err(db_err)?;
    let mut folder: Option<Id> = request.get("folder_id").and_then(Value::as_i64);
    if let Some(id) = folder
        && lib.folder(id).is_none()
    {
        return Err("That folder no longer exists. Close this window and try again.".into());
    }
    let collections = chosen_collections(&lib, request)?;
    let new_folder = str_field(request, "new_folder");
    if !new_folder.is_empty() {
        folder = Some(db.add_folder(folder, new_folder).map_err(db_err)?);
    }
    let names: Vec<String> = request
        .get("tags")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let tag_ids = tag_ids(db, &lib, &names)?;
    let read_later = request.get("read_later").and_then(Value::as_bool).unwrap_or(false);
    // The bookmark being edited, or the one already saved with this address.
    let existing =
        request.get("id").and_then(Value::as_i64).filter(|id| lib.bookmark(*id).is_some()).or(find(&lib, &url));
    // A page that is saved already keeps the address it has.
    url = match existing.and_then(|id| lib.bookmark(id)) {
        Some(b) if db::url_key(&b.url) == db::url_key(&url) => b.url.clone(),
        _ => db.address_to_save(&url),
    };
    let mut title = str_field(request, "title").to_string();
    if title.is_empty() {
        title = url.clone();
    }
    let read_state = match (read_later, existing.and_then(|id| lib.bookmark(id))) {
        (false, _) => ReadState::None,
        // Keep "already read" if it was.
        (true, Some(b)) if b.read_state != ReadState::None => b.read_state,
        (true, _) => ReadState::Unread,
    };
    let input = BookmarkInput {
        folder_id: folder,
        title: title.clone(),
        url,
        notes: request.get("notes").and_then(Value::as_str).unwrap_or("").to_string(),
        read_state,
        tag_ids,
    };
    let id = match existing {
        Some(id) => {
            db.update_bookmark(id, &input).map_err(db_err)?;
            id
        }
        None => db.add_bookmark(&input).map_err(db_err)?,
    };
    let collections = match collections {
        Some(chosen) => set_collections(db, request, id, chosen)?,
        None => Vec::new(),
    };
    let _ = db.set_setting(LAST_FOLDER_SETTING, &folder.map(|f| f.to_string()).unwrap_or_default());
    let lib = db.load().map_err(db_err)?;
    let folder = folder_name(&lib, folder);
    remember_save(db, &format!("Saved from your browser: {title}"));
    Ok(json!({ "ok": true, "id": id, "updated": existing.is_some(), "folder": folder, "collections": collections }))
}

/// Saves a note written in the browser, and the text that was selected on the page as a quote.
fn save_note(db: &mut Db, request: &Value) -> Answer {
    let quote = str_field(request, "quote");
    let text = str_field(request, "text");
    if quote.is_empty() && text.is_empty() {
        return Err("Write something first.".into());
    }
    let lib = db.load().map_err(db_err)?;
    let collections = chosen_collections(&lib, request)?.unwrap_or_default();
    let input = BookmarkInput {
        folder_id: None,
        title: String::new(),
        url: String::new(),
        notes: note_text(
            quote,
            text,
            str_field(request, "page_title"),
            &db.address_to_save(str_field(request, "page_url")),
        ),
        read_state: ReadState::None,
        tag_ids: Vec::new(),
    };
    let id = db.add_bookmark(&input).map_err(db_err)?;
    let names = set_collections(db, request, id, collections)?;
    // The next note starts with the same ones, for collecting several things in a row.
    let lib = db.load().map_err(db_err)?;
    let ids: Vec<String> = lib.collections.iter().filter(|c| c.contains(id)).map(|c| c.id.to_string()).collect();
    let _ = db.set_setting(NOTE_COLLECTIONS_SETTING, &ids.join(","));
    let what = if quote.is_empty() { "Note" } else { "Quote" };
    let place = if names.is_empty() { String::new() } else { format!(" in {}", names.join(", ")) };
    remember_save(db, &format!("{what} saved{place} from your browser"));
    Ok(json!({ "ok": true, "id": id, "collections": names }))
}

/// The quote, then the user's own words, then the page. Its address comes last, on a line of
/// its own, where `Bookmark::source` finds it.
fn note_text(quote: &str, text: &str, page_title: &str, page_url: &str) -> String {
    let mut parts = Vec::new();
    if !quote.is_empty() {
        parts.push(format!("\u{201C}{quote}\u{201D}"));
    }
    if !text.is_empty() {
        parts.push(text.to_string());
    }
    if db::is_supported_url(page_url) {
        let title = if page_title.is_empty() { db::domain_of(page_url) } else { page_title.to_string() };
        parts.push(format!("\u{2014} {title}\n{page_url}"));
    }
    parts.join("\n\n")
}

/// Right-click "Save link" / "Add to reading list": saves to Unsorted without asking anything.
fn quick_save(db: &mut Db, request: &Value) -> Answer {
    let url = url_field(request)?;
    let read_later = request.get("read_later").and_then(Value::as_bool).unwrap_or(false);
    let lib = db.load().map_err(db_err)?;
    if let Some(b) = find(&lib, &url).and_then(|id| lib.bookmark(id)) {
        // Already saved: only add it to the reading list if that was asked.
        if read_later && b.read_state == ReadState::None {
            db.set_read_state(&[b.id], ReadState::Unread).map_err(db_err)?;
            remember_save(db, &format!("Added to your reading list from your browser: {}", b.title));
            return Ok(json!({ "ok": true, "id": b.id, "already": true, "added_to_reading_list": true }));
        }
        return Ok(json!({ "ok": true, "id": b.id, "already": true, "folder": folder_name(&lib, b.folder_id) }));
    }
    let url = db.address_to_save(&url);
    // The browser doesn't say what a right-clicked link's text was, so the page is asked.
    let mut title = str_field(request, "title").to_string();
    if title.is_empty() {
        title = page_title(&url).unwrap_or_else(|| url.clone());
    }
    let input = BookmarkInput {
        folder_id: None,
        title: title.clone(),
        url,
        notes: String::new(),
        read_state: if read_later { ReadState::Unread } else { ReadState::None },
        tag_ids: Vec::new(),
    };
    let id = db.add_bookmark(&input).map_err(db_err)?;
    let list = if read_later { "your reading list" } else { "Unsorted" };
    remember_save(db, &format!("Saved to {list} from your browser: {title}"));
    Ok(json!({ "ok": true, "id": id, "already": false }))
}

/// For "Save all tabs": the folders, and which of these addresses are saved already.
fn tabs_info(db: &Db, request: &Value) -> Answer {
    let lib = db.load().map_err(db_err)?;
    let folders: Vec<Value> = lib
        .folder_tree()
        .into_iter()
        .map(|(depth, f)| json!({ "id": f.id, "name": f.name, "path": lib.folder_path(f.id), "depth": depth }))
        .collect();
    let known: HashSet<String> = lib.bookmarks.iter().map(|b| db::url_key(&b.url)).collect();
    let urls = request.get("urls").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let saved: Vec<bool> = urls.iter().map(|u| u.as_str().is_some_and(|u| known.contains(&db::url_key(u)))).collect();
    Ok(json!({ "ok": true, "folders": folders, "saved": saved }))
}

/// "Save all tabs": puts the chosen tabs in a new folder. The same page open twice is saved once.
fn save_tabs(db: &mut Db, request: &Value) -> Answer {
    let name = str_field(request, "folder");
    if name.is_empty() {
        return Err("Give the new folder a name.".into());
    }
    let parent = request.get("parent_id").and_then(Value::as_i64);
    let lib = db.load().map_err(db_err)?;
    if parent.is_some_and(|id| lib.folder(id).is_none()) {
        return Err("That folder no longer exists. Close this window and try again.".into());
    }
    let mut seen = HashSet::new();
    let mut pages: Vec<(String, String)> = Vec::new();
    for tab in request.get("tabs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
        let url = str_field(tab, "url");
        if db::is_supported_url(url) && seen.insert(db::url_key(url)) {
            let title = str_field(tab, "title");
            let url = &db.address_to_save(url);
            pages.push((if title.is_empty() { url } else { title }.to_string(), url.to_string()));
        }
    }
    if pages.is_empty() {
        return Err("Choose at least one tab.".into());
    }
    let read_later = request.get("read_later").and_then(Value::as_bool).unwrap_or(false);
    let read_state = if read_later { ReadState::Unread } else { ReadState::None };
    let id = db.add_folder_of_pages(parent, name, &pages, read_state).map_err(db_err)?;
    let count = if pages.len() == 1 { "1 tab".to_string() } else { format!("{} tabs", pages.len()) };
    remember_save(db, &format!("Saved {count} from your browser in {name}"));
    let folder = db.load().map_err(db_err)?.folder_path(id);
    Ok(json!({ "ok": true, "saved": pages.len(), "folder": folder }))
}

/// Searches the bookmarks, as the app's search box does. Pages with the words in their title
/// come first, then the newest; those with the words only in their offline copy come last.
fn search(db: &Db, request: &Value) -> Answer {
    let query = str_field(request, "query");
    let limit = request.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 50) as usize;
    let lib = db.load().map_err(db_err)?;
    if query.is_empty() {
        return Ok(json!({ "ok": true, "total": 0, "results": [] }));
    }
    let pages = crate::pagetext::for_searching(db);
    let mut found = crate::search::Index::new(&lib).find(query, &pages);
    found.retain(|h| db::is_supported_url(&h.bookmark.url));
    let words: Vec<String> = crate::search::fold(query).split_whitespace().map(str::to_string).collect();
    found.sort_by_cached_key(|h| {
        let b = h.bookmark;
        let title = crate::search::fold(&b.title);
        (h.in_page.is_some(), !words.iter().all(|w| title.contains(w)), std::cmp::Reverse((b.added_at, b.id)))
    });
    let total = found.len();
    found.truncate(limit);
    let icons = if request.get("icons").and_then(Value::as_bool).unwrap_or(false) {
        db.favicons().unwrap_or_default()
    } else {
        Default::default()
    };
    let results: Vec<Value> = found
        .iter()
        .map(|h| {
            let b = h.bookmark;
            // The browser takes answers of up to 1 MB: very large icons are left out.
            let icon = icons.get(&b.domain()).and_then(Option::as_ref).filter(|png| png.len() < 12_000).map(|png| {
                format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
            });
            json!({
                "title": b.title.chars().take(300).collect::<String>(),
                "url": b.url,
                "site": b.domain(),
                "folder": folder_name(&lib, b.folder_id),
                "tags": b.tag_ids.iter().filter_map(|t| lib.tag(*t)).map(|t| t.name.as_str()).take(10).collect::<Vec<_>>(),
                "broken": b.link_status == db::LinkStatus::Broken,
                "icon": icon,
                "in_page": h.in_page.is_some(),
            })
        })
        .collect();
    Ok(json!({ "ok": true, "total": total, "results": results }))
}

/// Downloads the start of a page to read its title. None if that fails or takes too long.
pub fn page_title(url: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(6)))
        .user_agent(concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) MoBeBookmarks/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let resp = agent.get(url).call().ok()?;
    let mut bytes = Vec::new();
    resp.into_body().into_reader().take(512 * 1024).read_to_end(&mut bytes).ok()?;
    title_from_html(&String::from_utf8_lossy(&bytes))
}

pub fn title_from_html(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower[open..].find('>')? + 1;
    let end = start + lower[start..].find("</title")?;
    let title = crate::importer::decode_entities(&html[start..end]);
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(title)
}

/// "Remove" in the save window: moves the bookmark to the Trash (it can be restored in the app).
fn trash(db: &mut Db, request: &Value) -> Answer {
    let id = request.get("id").and_then(Value::as_i64).ok_or("Which bookmark?")?;
    let lib = db.load().map_err(db_err)?;
    let title = lib.bookmark(id).map(|b| b.title.clone()).ok_or("That bookmark is no longer saved.")?;
    db.trash_bookmarks(&[id]).map_err(db_err)?;
    remember_save(db, &format!("Moved to the Trash from your browser: {title}"));
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> (Db, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!("mobe-bridge-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let (db, _) = Db::open(&path).unwrap();
        (db, path)
    }

    #[test]
    fn titles_from_pages() {
        let html = "<html><head><meta charset=utf-8><TITLE data-x=1>\n  Café &amp; Games\n</title></head>";
        assert_eq!(title_from_html(html).as_deref(), Some("Café & Games"));
        assert_eq!(title_from_html("<title></title>"), None);
        assert_eq!(title_from_html("no title here"), None);
    }

    #[test]
    fn framing_round_trip() {
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"cmd": "hello"})).unwrap();
        write_message(&mut buf, &json!({"cmd": "lookup", "url": "https://é.example/"})).unwrap();
        let mut input = &buf[..];
        assert_eq!(read_message(&mut input).unwrap().unwrap()["cmd"], "hello");
        assert_eq!(read_message(&mut input).unwrap().unwrap()["url"], "https://é.example/");
        assert!(read_message(&mut input).unwrap().is_none());
    }

    #[test]
    fn save_lookup_edit_and_trash() {
        let (mut db, path) = temp_db("save");
        let games = db.add_folder(None, "Games").unwrap();
        db.add_tag("rust", 0).unwrap();

        let url = "https://example.com/page";
        assert_eq!(handle(&mut db, &json!({"cmd": "lookup", "url": url}))["saved"], false);
        let saved = handle(
            &mut db,
            &json!({"cmd": "save", "url": url, "title": "A page", "folder_id": games,
                    "new_folder": "Puzzles", "tags": ["Rust", "new one"], "read_later": true}),
        );
        assert_eq!(saved["ok"], true, "{saved}");
        assert_eq!(saved["folder"], "Games / Puzzles");
        // Same page with a trailing slash counts as saved.
        assert_eq!(handle(&mut db, &json!({"cmd": "lookup", "url": "https://example.com/page/"}))["saved"], true);

        let info = handle(&mut db, &json!({"cmd": "info", "url": url}));
        let b = &info["bookmark"];
        assert_eq!(b["title"], "A page");
        assert_eq!(b["tags"], json!(["rust", "new one"]), "existing tag reused, new one created");
        assert_eq!(b["read_later"], true);
        assert_eq!(info["folders"].as_array().unwrap().len(), 2);
        assert_eq!(info["last_folder"], b["folder_id"]);
        assert_eq!(info["tag_styles"]["dark"].as_array().unwrap().len(), 8);

        // Editing changes the same bookmark rather than adding another.
        let id = b["id"].as_i64().unwrap();
        let edited = handle(
            &mut db,
            &json!({"cmd": "save", "id": id, "url": url, "title": "Renamed", "folder_id": null, "tags": []}),
        );
        assert_eq!(edited["updated"], true);
        assert_eq!(edited["folder"], "Unsorted");
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), 1);
        assert_eq!(lib.bookmarks[0].title, "Renamed");
        assert_eq!(lib.bookmarks[0].read_state, ReadState::None);
        assert!(db.setting(LAST_SAVED_SETTING).unwrap().ends_with("\tSaved from your browser: Renamed"));

        assert_eq!(handle(&mut db, &json!({"cmd": "trash", "id": id}))["ok"], true);
        assert_eq!(handle(&mut db, &json!({"cmd": "lookup", "url": url}))["saved"], false);
        assert_eq!(db.load().unwrap().trash_bookmarks.len(), 1);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn collections_when_saving() {
        let (mut db, path) = temp_db("collections");
        let trip = db.add_collection("Trip", "", 2, &[]).unwrap();
        let url = "https://example.com/";
        let page = |extra: Value| {
            let mut m = json!({"cmd": "save", "url": url, "title": "A page"});
            m.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            m
        };
        let saved = handle(&mut db, &page(json!({"collections": [trip], "new_collection": "Ideas"})));
        assert_eq!(saved["collections"], json!(["Ideas", "Trip"]), "{saved}");
        let info = handle(&mut db, &json!({"cmd": "info", "url": url}));
        assert_eq!(info["collections"].as_array().unwrap().len(), 2);
        assert_eq!(info["bookmark"]["collections"].as_array().unwrap().len(), 2);

        // An extension that doesn't know about collections leaves them alone.
        handle(&mut db, &page(json!({"title": "Renamed"})));
        let id = db.load().unwrap().bookmarks[0].id;
        assert!(db.load().unwrap().collections.iter().all(|c| c.contains(id)));

        // Taken out of one; the name of an existing one doesn't make a second.
        let ideas = db.load().unwrap().collections.iter().find(|c| c.name == "Ideas").unwrap().id;
        let saved = handle(&mut db, &page(json!({"collections": [ideas], "new_collection": "IDEAS"})));
        assert_eq!(saved["collections"], json!(["Ideas"]));
        let lib = db.load().unwrap();
        assert_eq!((lib.collections.len(), lib.collection(ideas).unwrap().items.len()), (2, 1));

        let gone = handle(&mut db, &json!({"cmd": "save", "url": "https://b.example/", "collections": [999]}));
        assert!(gone["error"].as_str().unwrap().contains("no longer exists"));
        assert_eq!(db.load().unwrap().bookmarks.len(), 1, "nothing half saved");
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn quotes_and_notes() {
        let (mut db, path) = temp_db("notes");
        let trip = db.add_collection("Trip", "", 0, &[]).unwrap();
        let url = "https://example.com/a?b=1#c";
        let saved = handle(
            &mut db,
            &json!({"cmd": "save_note", "quote": " First.\nSecond. ", "text": "Mine", "page_title": "A page",
                    "page_url": url, "collections": [trip]}),
        );
        assert_eq!(saved["collections"], json!(["Trip"]), "{saved}");
        let lib = db.load().unwrap();
        let note = &lib.notes[0];
        assert_eq!(note.notes, format!("\u{201C}First.\nSecond.\u{201D}\n\nMine\n\n\u{2014} A page\n{url}"));
        assert_eq!(note.source(), Some(url));
        assert!(note.text_without_source().ends_with("Mine\n\n\u{2014} A page"));
        assert_eq!(note.name(), "\u{201C}First.");
        assert!(lib.collection(trip).unwrap().contains(note.id));
        assert!(db.setting(LAST_SAVED_SETTING).unwrap().ends_with("\tQuote saved in Trip from your browser"));
        // The page itself isn't saved by this, and the next note starts in the same collection.
        let info = handle(&mut db, &json!({"cmd": "info", "url": url}));
        assert_eq!(info["bookmark"], Value::Null);
        assert_eq!(info["note_collections"], json!([trip]));

        // A plain note, not in a collection.
        handle(&mut db, &json!({"cmd": "save_note", "text": "Just a thought", "page_url": "chrome://x"}));
        let lib = db.load().unwrap();
        let note = lib.notes.iter().find(|n| n.notes == "Just a thought").unwrap();
        assert_eq!((note.source(), note.text_without_source()), (None, "Just a thought"));
        assert_eq!(handle(&mut db, &json!({"cmd": "info", "url": url}))["note_collections"], json!([]));
        assert_eq!(handle(&mut db, &json!({"cmd": "save_note", "text": " "}))["ok"], false);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saving_all_tabs() {
        let (mut db, path) = temp_db("tabs");
        let work = db.add_folder(None, "Work").unwrap();
        handle(&mut db, &json!({"cmd": "quick_save", "url": "https://a.example/", "title": "A"}));
        let info = handle(
            &mut db,
            &json!({"cmd": "tabs_info", "urls": ["https://a.example", "https://b.example/x", "chrome://x"]}),
        );
        assert_eq!(info["saved"], json!([true, false, false]));
        assert_eq!(info["folders"][0]["name"], "Work");
        let answer = handle(
            &mut db,
            &json!({"cmd": "save_tabs", "folder": " Trip ", "parent_id": work, "read_later": true, "tabs": [
                {"url": "https://b.example/x", "title": "B"},
                {"url": "https://b.example/x/", "title": "B again"},
                {"url": "chrome://settings", "title": "Settings"},
                {"url": "https://c.example/", "title": ""}]}),
        );
        assert_eq!(answer, json!({"ok": true, "saved": 2, "folder": "Work / Trip"}));
        let lib = db.load().unwrap();
        let mut pages: Vec<_> = lib.bookmarks.iter().filter(|b| b.folder_id.is_some()).collect();
        pages.sort_by_key(|b| b.position);
        assert_eq!(pages.iter().map(|b| b.title.as_str()).collect::<Vec<_>>(), ["B", "https://c.example/"]);
        assert!(pages.iter().all(|b| b.read_state == ReadState::Unread));
        assert_eq!(handle(&mut db, &json!({"cmd": "save_tabs", "folder": "X", "tabs": []}))["ok"], false);
        assert_eq!(handle(&mut db, &json!({"cmd": "save_tabs", "folder": "", "tabs": []}))["ok"], false);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn searching() {
        let (mut db, path) = temp_db("search");
        for (url, title) in [
            ("https://a.example/zebra", "Stripes"),
            ("https://b.example/", "Zebra facts"),
            ("https://c.example/", "More z\u{e9}bra facts"),
        ] {
            handle(&mut db, &json!({"cmd": "quick_save", "url": url, "title": title}));
        }
        db.save_favicons(&[("b.example".into(), Some(vec![1, 2, 3]))]).unwrap();
        let mut titles = |query: &str, limit: u64| -> (u64, Vec<String>) {
            let a = handle(&mut db, &json!({"cmd": "search", "query": query, "limit": limit, "icons": true}));
            assert_eq!(a["ok"], true);
            let results = a["results"].as_array().unwrap();
            for r in results {
                assert_eq!(r["icon"].is_string(), r["site"] == "b.example");
                assert_eq!(r["folder"], "Unsorted");
            }
            (a["total"].as_u64().unwrap(), results.iter().map(|r| r["title"].as_str().unwrap().to_string()).collect())
        };
        assert_eq!(titles("zebra", 20).1, ["More z\u{e9}bra facts", "Zebra facts", "Stripes"], "titles first");
        assert_eq!(titles("zebra", 1), (3, vec!["More z\u{e9}bra facts".to_string()]));
        assert_eq!(titles("zebra site:b.example", 20).1, ["Zebra facts"]);
        assert_eq!(titles("  ", 20), (0, vec![]));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn saves_without_tracking_codes() {
        let (mut db, path) = temp_db("clean");
        let long = "https://a.example/x?id=1&utm_source=n&fbclid=2";
        let short = "https://a.example/x?id=1";
        let first = |db: &Db| db.load().unwrap().bookmarks[0].clone();
        assert_eq!(handle(&mut db, &json!({"cmd": "info", "url": long}))["address"], short);
        handle(&mut db, &json!({"cmd": "save", "url": long, "title": "A"}));
        assert_eq!(first(&db).url, short);
        assert_eq!(handle(&mut db, &json!({"cmd": "lookup", "url": long}))["saved"], true, "still found from the tab");
        handle(&mut db, &json!({"cmd": "save_note", "text": "n", "page_url": long, "page_title": "A"}));
        assert_eq!(db.load().unwrap().notes[0].source(), Some(short));
        handle(&mut db, &json!({"cmd": "save_tabs", "folder": "F", "tabs": [{"url": "https://b.example/?gclid=1"}]}));
        assert!(db.load().unwrap().bookmarks.iter().any(|b| b.url == "https://b.example/"));

        // Turned off: new pages keep them, and a saved one keeps the address it has.
        db.set_setting("clean_links", "off").unwrap();
        handle(&mut db, &json!({"cmd": "quick_save", "url": "https://c.example/?gclid=1", "title": "C"}));
        assert!(db.load().unwrap().bookmarks.iter().any(|b| b.url == "https://c.example/?gclid=1"));
        handle(&mut db, &json!({"cmd": "save", "url": long, "title": "B"}));
        assert!(db.load().unwrap().bookmarks.iter().any(|b| b.title == "B" && b.url == short));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn quick_save_and_errors() {
        let (mut db, path) = temp_db("quick");
        // Nothing answers on port 9, so reading the page's title fails at once.
        let url = "http://127.0.0.1:9/";
        let first = handle(&mut db, &json!({"cmd": "quick_save", "url": url, "title": ""}));
        assert_eq!(first["already"], false);
        let again = handle(&mut db, &json!({"cmd": "quick_save", "url": url, "read_later": true}));
        assert_eq!(again["added_to_reading_list"], true);
        let lib = db.load().unwrap();
        assert_eq!(lib.bookmarks.len(), 1);
        assert_eq!(lib.bookmarks[0].title, url, "no title: the address is used");
        assert_eq!(lib.bookmarks[0].read_state, ReadState::Unread);

        assert_eq!(handle(&mut db, &json!({"cmd": "save", "url": "chrome://settings"}))["ok"], false);
        assert_eq!(handle(&mut db, &json!({"cmd": "nope"}))["ok"], false);
        let gone = handle(&mut db, &json!({"cmd": "save", "url": url, "folder_id": 999}));
        assert!(gone["error"].as_str().unwrap().contains("no longer exists"));

        // A broken database still answers, with the reason.
        let mut broken: Result<Db, String> = Err("Could not open it".into());
        let mut buf = Vec::new();
        write_message(&mut buf, &json!({"cmd": "hello"})).unwrap();
        let mut out = Vec::new();
        serve(&mut broken, &mut &buf[..], &mut out).unwrap();
        let answer = read_message(&mut &out[..]).unwrap().unwrap();
        assert_eq!(answer, json!({"ok": false, "error": "Could not open it"}));
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
