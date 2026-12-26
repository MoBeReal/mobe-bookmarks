//! Reads bookmarks from browsers and from bookmark HTML files.
//!
//! Supported:
//! - Chromium-based browsers (Chrome, Edge, Brave, Vivaldi, Chromium, Opera, Opera GX…):
//!   they all keep a JSON file named `Bookmarks` in each profile folder.
//! - Firefox: bookmarks live in the `places.sqlite` database of each profile. Firefox keeps it
//!   open while running, so we read a temporary copy.
//! - Bookmark HTML files ("Netscape bookmark format"), which every browser can export.
//!
//! Nothing here writes to the browsers' files.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// A bookmark or folder read from a browser, before it is saved.
#[derive(Clone, Debug)]
pub enum Node {
    Folder { name: String, children: Vec<Node> },
    Link(Link),
}

#[derive(Clone, Debug, Default)]
pub struct Link {
    pub title: String,
    pub url: String,
    /// Unix seconds, when the browser recorded it.
    pub added_at: Option<i64>,
    pub tags: Vec<String>,
    pub notes: String,
    pub read_state: crate::db::ReadState,
    /// For an archived copy (our own JSON files only): the page's address before.
    pub original_url: Option<String>,
    /// A note without an address (our own JSON files only). Its text is in `notes`.
    pub is_note: bool,
}

/// A collection in one of our own JSON files.
pub struct ImportedCollection {
    pub name: String,
    pub about: String,
    pub color: usize,
    pub items: Vec<ImportedItem>,
}

pub enum ImportedItem {
    Heading(String),
    Link { url: String, comment: String },
    Note { title: String, text: String, comment: String },
}

/// A top-level group in a browser, such as "Bookmarks bar" or "Speed Dial".
#[derive(Clone, Debug)]
pub struct Root {
    pub name: String,
    pub children: Vec<Node>,
}

impl Root {
    pub fn link_count(&self) -> usize {
        count_links(&self.children)
    }
}

/// Counts what can be imported (web and file links, and notes).
pub fn count_links(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            Node::Link(l) => usize::from(l.is_note || crate::db::is_supported_url(&l.url)),
            Node::Folder { children, .. } => count_links(children),
        })
        .sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Chromium,
    Firefox,
    Html,
    /// A JSON file exported by this app.
    Json,
    /// The open tabs of a Chromium-based browser, read from its session file.
    OpenTabs,
}

/// Somewhere bookmarks can be imported from.
#[derive(Clone, Debug)]
pub struct Source {
    /// "Opera", "Chrome", "Firefox", or the file name for HTML files.
    pub browser: String,
    /// Profile name ("Default", "Work"…). Empty for HTML files.
    pub profile: String,
    pub path: PathBuf,
    pub kind: SourceKind,
}

impl Source {
    /// A bookmarks file chosen by the user: JSON (exported by this app) or HTML.
    pub fn file(path: PathBuf) -> Self {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"))
            || fs::read(&path).is_ok_and(|b| b.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{'));
        let kind = if is_json { SourceKind::Json } else { SourceKind::Html };
        Source { browser: name, profile: String::new(), path, kind }
    }

    /// Suggested name for the folder the import goes into.
    pub fn folder_name(&self) -> String {
        match self.kind {
            SourceKind::Html => "Imported from bookmarks file".into(),
            SourceKind::Json => "Imported from JSON file".into(),
            // Dated, so tabs saved on different days stay apart (same day: merged).
            SourceKind::OpenTabs => {
                format!("{} tabs \u{2014} {}", self.browser, chrono::Local::now().format("%b %-d, %Y"))
            }
            _ => format!("Imported from {}", self.browser),
        }
    }

    pub fn is_tabs(&self) -> bool {
        self.kind == SourceKind::OpenTabs
    }
}

/// Reads the bookmarks of a source.
pub fn load(source: &Source) -> Result<Vec<Root>, String> {
    let roots = match source.kind {
        SourceKind::Chromium => load_chromium(&source.path),
        SourceKind::Firefox => load_firefox(&source.path),
        SourceKind::Html => load_html(&source.path),
        SourceKind::Json => load_json(&source.path),
        SourceKind::OpenTabs => load_tabs(&source.path),
    }?;
    Ok(roots.into_iter().filter(|r| r.link_count() > 0).collect())
}

// -------------------------------------------------------------------------
// Finding browsers
// -------------------------------------------------------------------------

/// Looks for browser profiles that have bookmarks on this computer.
pub fn detect_sources() -> Vec<Source> {
    let mut out = Vec::new();
    for (browser, base) in chromium_bases() {
        out.extend(chromium_profiles(&browser, &base));
    }
    for base in firefox_bases() {
        out.extend(firefox_profiles(&base));
    }
    out
}

fn chromium_bases() -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = Vec::new();

    #[cfg(windows)]
    {
        if let Some(local) = dirs::data_local_dir() {
            for (name, rel) in [
                ("Chrome", "Google\\Chrome\\User Data"),
                ("Edge", "Microsoft\\Edge\\User Data"),
                ("Brave", "BraveSoftware\\Brave-Browser\\User Data"),
                ("Vivaldi", "Vivaldi\\User Data"),
                ("Chromium", "Chromium\\User Data"),
            ] {
                v.push((name.into(), local.join(rel)));
            }
        }
        // Opera keeps its profiles in Roaming: "Opera Stable", "Opera GX Stable", …
        if let Some(roaming) = dirs::config_dir() {
            v.extend(opera_bases(&roaming.join("Opera Software")));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(support) = dirs::data_dir() {
            for (name, rel) in [
                ("Chrome", "Google/Chrome"),
                ("Edge", "Microsoft Edge"),
                ("Brave", "BraveSoftware/Brave-Browser"),
                ("Vivaldi", "Vivaldi"),
                ("Chromium", "Chromium"),
                ("Opera", "com.operasoftware.Opera"),
                ("Opera GX", "com.operasoftware.OperaGX"),
            ] {
                v.push((name.into(), support.join(rel)));
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(config) = dirs::config_dir() {
            for (name, rel) in [
                ("Chrome", "google-chrome"),
                ("Edge", "microsoft-edge"),
                ("Brave", "BraveSoftware/Brave-Browser"),
                ("Vivaldi", "vivaldi"),
                ("Chromium", "chromium"),
                ("Opera", "opera"),
                ("Opera Beta", "opera-beta"),
                ("Opera Developer", "opera-developer"),
            ] {
                v.push((name.into(), config.join(rel)));
            }
        }
    }

    v
}

/// Every Opera variant installed under "Opera Software" (Opera, Opera GX, Opera Air…).
#[cfg_attr(not(windows), allow(dead_code))]
fn opera_bases(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| {
            let folder = e.file_name().to_string_lossy().into_owned();
            let name = folder.strip_suffix(" Stable").unwrap_or(&folder).to_string();
            (name, e.path())
        })
        .collect();
    v.sort();
    v
}

/// Profiles of one Chromium-based browser. Each profile folder ("Default", "Profile 1", …)
/// has its own `Bookmarks` file. Some Opera versions keep it directly in the base folder.
fn chromium_profiles(browser: &str, base: &Path) -> Vec<Source> {
    if !base.is_dir() {
        return Vec::new();
    }
    let names = chromium_profile_names(base);

    // Candidate profile folders: the base itself (older Opera) and its subfolders.
    let mut dirs: Vec<(String, PathBuf)> = vec![("Default".into(), base.to_path_buf())];
    if let Ok(entries) = fs::read_dir(base) {
        let mut subs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        subs.sort();
        for dir in subs {
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if folder == "System Profile" || folder == "Guest Profile" {
                continue;
            }
            dirs.push((names.get(&folder).cloned().unwrap_or(folder), dir));
        }
    }

    let mut out = Vec::new();
    let mut default_count = 0;
    let mut from_base = Vec::new();
    for (profile, dir) in dirs {
        let bookmarks = dir.join("Bookmarks");
        let session = crate::sessions::find_session_file(&dir);
        if !bookmarks.is_file() && session.is_none() {
            continue;
        }
        if profile == "Default" {
            default_count += 1;
        }
        let before = out.len();
        if bookmarks.is_file() {
            out.push(Source {
                browser: browser.into(),
                profile: profile.clone(),
                path: bookmarks,
                kind: SourceKind::Chromium,
            });
        }
        if let Some(path) = session {
            out.push(Source { browser: browser.into(), profile, path, kind: SourceKind::OpenTabs });
        }
        if dir == base {
            from_base.extend(before..out.len());
        }
    }
    // If both the base and "Default" have files, they are usually the same profile written by
    // different versions; label the older one so the user can tell them apart.
    if default_count > 1 {
        for i in from_base {
            out[i].profile = "Default (older location)".into();
        }
    }
    out
}

/// Friendly profile names ("Work", "Person 1") from the browser's "Local State" file.
fn chromium_profile_names(base: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Ok(bytes) = fs::read(base.join("Local State")) else { return map };
    let Ok(json) = serde_json::from_slice::<Value>(&bytes) else { return map };
    if let Some(cache) = json.pointer("/profile/info_cache").and_then(|v| v.as_object()) {
        for (folder, info) in cache {
            if let Some(name) = info.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
                map.insert(folder.clone(), name.to_string());
            }
        }
    }
    map
}

fn firefox_bases() -> Vec<PathBuf> {
    let mut v = Vec::new();
    #[cfg(windows)]
    if let Some(roaming) = dirs::config_dir() {
        v.push(roaming.join("Mozilla\\Firefox\\Profiles"));
    }
    #[cfg(target_os = "macos")]
    if let Some(support) = dirs::data_dir() {
        v.push(support.join("Firefox/Profiles"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(home) = dirs::home_dir() {
        v.push(home.join(".mozilla/firefox"));
        v.push(home.join("snap/firefox/common/.mozilla/firefox"));
        v.push(home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"));
    }
    v
}

fn firefox_profiles(base: &Path) -> Vec<Source> {
    let Ok(entries) = fs::read_dir(base) else { return Vec::new() };
    let mut out: Vec<Source> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("places.sqlite").is_file())
        .map(|dir| {
            // Folder names look like "abcd1234.default-release"; show the part after the dot.
            let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let profile = folder.split_once('.').map(|(_, n)| n.to_string()).unwrap_or(folder);
            Source { browser: "Firefox".into(), profile, path: dir.join("places.sqlite"), kind: SourceKind::Firefox }
        })
        .collect();
    out.sort_by(|a, b| a.profile.cmp(&b.profile));
    out
}

// -------------------------------------------------------------------------
// Open tabs
// -------------------------------------------------------------------------

/// Groups open tabs for import.
/// - Opera with workspaces: one group per workspace, named and ordered as in Opera.
/// - Otherwise: one group per browser window. With a single window the group has no name, so
///   the tabs go straight into the import folder.
fn load_tabs(path: &Path) -> Result<Vec<Root>, String> {
    let windows = crate::sessions::read_session_file(path)?;
    let link = |t: crate::sessions::Tab| Node::Link(Link { title: t.title, url: t.url, ..Default::default() });

    // Opera keeps workspace names in the profile's Preferences file (next to "Sessions").
    let workspaces =
        path.parent().and_then(|sessions| sessions.parent()).and_then(|p| opera_workspaces(&p.join("Preferences")));
    let has_workspaces = windows.iter().flatten().any(|t| t.workspace.is_some());
    if let (true, Some((names, order))) = (has_workspaces, workspaces) {
        let mut groups: Vec<(String, Vec<Node>)> = Vec::new();
        for tab in windows.into_iter().flatten() {
            let id = tab.workspace.clone().unwrap_or_default();
            match groups.iter_mut().find(|(g, _)| *g == id) {
                Some((_, v)) => v.push(link(tab)),
                None => groups.push((id, vec![link(tab)])),
            }
        }
        // Opera's own order first; anything else after, by id.
        let rank = |id: &str| order.iter().position(|o| o == id).unwrap_or(usize::MAX);
        groups.sort_by_key(|(id, _)| (rank(id), id.parse::<i64>().unwrap_or(i64::MAX)));
        return Ok(groups
            .into_iter()
            .map(|(id, children)| Root {
                name: names
                    .get(&id)
                    .filter(|n| !n.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| if id.is_empty() { "No workspace".into() } else { format!("Workspace {id}") }),
                children,
            })
            .collect());
    }

    let single = windows.len() == 1;
    Ok(windows
        .into_iter()
        .enumerate()
        .map(|(i, tabs)| Root {
            name: if single { String::new() } else { format!("Window {}", i + 1) },
            children: tabs.into_iter().map(link).collect(),
        })
        .collect())
}

/// Opera's workspaces: names by id, and the order they appear in (Preferences →
/// ui.workspaces.config).
fn opera_workspaces(preferences: &Path) -> Option<(HashMap<String, String>, Vec<String>)> {
    let json: Value = serde_json::from_slice(&fs::read(preferences).ok()?).ok()?;
    let config = json.pointer("/ui/workspaces/config")?;
    let names: HashMap<String, String> = config
        .get("names")?
        .as_object()?
        .iter()
        .filter_map(|(id, n)| Some((id.clone(), n.as_str()?.to_string())))
        .collect();
    let order = config
        .get("order")
        .and_then(|o| o.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        .unwrap_or_default();
    Some((names, order))
}

// -------------------------------------------------------------------------
// Chromium JSON
// -------------------------------------------------------------------------

/// Chromium stores dates as microseconds since 1 January 1601.
fn chromium_time(v: Option<&Value>) -> Option<i64> {
    let micros: i64 = v?.as_str()?.parse().ok()?;
    if micros <= 0 {
        return None;
    }
    Some(micros / 1_000_000 - 11_644_473_600)
}

fn root_display_name(key: &str, node: &Value) -> String {
    if let Some(n) = node.get("name").and_then(|n| n.as_str()).filter(|n| !n.trim().is_empty()) {
        return n.to_string();
    }
    match key {
        "bookmark_bar" => "Bookmarks bar",
        "other" => "Other bookmarks",
        "synced" => "Mobile bookmarks",
        "speedDial" => "Speed Dial",
        "unsorted" => "Unsorted bookmarks",
        "userRoot" => "My folders",
        _ => key,
    }
    .to_string()
}

fn is_trash(key: &str, node: &Value) -> bool {
    let name = node.get("name").and_then(|n| n.as_str()).unwrap_or("");
    key.eq_ignore_ascii_case("trash") || name.eq_ignore_ascii_case("trash")
}

pub fn parse_chromium(bytes: &[u8]) -> Result<Vec<Root>, String> {
    let json: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("The bookmarks file could not be read: {e}"))?;
    let roots = json.get("roots").and_then(|r| r.as_object()).ok_or("This doesn't look like a bookmarks file.")?;
    let mut out = Vec::new();
    for (key, node) in roots {
        collect_chromium_root(key, node, &mut out);
    }
    Ok(out)
}

fn collect_chromium_root(key: &str, node: &Value, out: &mut Vec<Root>) {
    let Some(obj) = node.as_object() else { return };
    if is_trash(key, node) {
        return;
    }
    if let Some(children) = obj.get("children").and_then(|c| c.as_array()) {
        let children = children.iter().filter_map(chromium_node).collect();
        out.push(Root { name: root_display_name(key, node), children });
    } else {
        // Opera groups some roots inside "custom_root".
        for (k, v) in obj {
            collect_chromium_root(k, v, out);
        }
    }
}

fn chromium_node(v: &Value) -> Option<Node> {
    let kind = v.get("type")?.as_str()?;
    let name = v.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string();
    match kind {
        "url" => Some(Node::Link(Link {
            title: name,
            url: v.get("url")?.as_str()?.to_string(),
            added_at: chromium_time(v.get("date_added")),
            ..Default::default()
        })),
        "folder" if !is_trash("", v) => Some(Node::Folder {
            name,
            children: v
                .get("children")
                .and_then(|c| c.as_array())
                .map(|a| a.iter().filter_map(chromium_node).collect())
                .unwrap_or_default(),
        }),
        _ => None,
    }
}

fn load_chromium(path: &Path) -> Result<Vec<Root>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    parse_chromium(&bytes)
}

// -------------------------------------------------------------------------
// Firefox places.sqlite
// -------------------------------------------------------------------------

fn load_firefox(path: &Path) -> Result<Vec<Root>, String> {
    // Firefox keeps the database open, so work on a private copy (with its write-ahead log).
    let tmp = std::env::temp_dir().join(format!("mobe-bookmarks-firefox-{}.sqlite", std::process::id()));
    let cleanup = |p: &Path| {
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", p.display()));
        }
    };
    cleanup(&tmp);
    fs::copy(path, &tmp).map_err(|e| format!("Could not copy the Firefox database: {e}"))?;
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    if wal.is_file() {
        let _ = fs::copy(&wal, format!("{}-wal", tmp.display()));
    }
    let result = parse_firefox(&tmp);
    cleanup(&tmp);
    result
}

struct FxRow {
    id: i64,
    kind: i64,
    parent: i64,
    title: String,
    position: i64,
    added: Option<i64>,
    url: Option<String>,
    guid: String,
}

pub fn parse_firefox(db_path: &Path) -> Result<Vec<Root>, String> {
    let conn = rusqlite::Connection::open(db_path).map_err(|e| format!("Could not open the Firefox database: {e}"))?;
    let mut stmt = conn
        .prepare(
            "SELECT b.id, b.type, IFNULL(b.parent, 0), IFNULL(b.title, ''), b.position, b.dateAdded, p.url, IFNULL(b.guid, '')
             FROM moz_bookmarks b LEFT JOIN moz_places p ON b.fk = p.id",
        )
        .map_err(|e| format!("This doesn't look like a Firefox profile: {e}"))?;
    let rows: Vec<FxRow> = stmt
        .query_map([], |r| {
            Ok(FxRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                parent: r.get(2)?,
                title: r.get(3)?,
                position: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                added: r.get::<_, Option<i64>>(5)?.map(|us| us / 1_000_000),
                url: r.get(6)?,
                guid: r.get(7)?,
            })
        })
        .and_then(|it| it.collect())
        .map_err(|e| format!("Could not read Firefox bookmarks: {e}"))?;

    let mut children: HashMap<i64, Vec<&FxRow>> = HashMap::new();
    for r in &rows {
        children.entry(r.parent).or_default().push(r);
    }
    for v in children.values_mut() {
        v.sort_by_key(|r| r.position);
    }

    // Firefox tags are folders under the "tags" root holding entries that point to the URL.
    let mut tags_by_url: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(tag_root) = rows.iter().find(|r| r.guid == "tags________") {
        for tag in children.get(&tag_root.id).into_iter().flatten().filter(|r| r.kind == 2) {
            for entry in children.get(&tag.id).into_iter().flatten() {
                if let Some(url) = &entry.url {
                    tags_by_url.entry(url.clone()).or_default().push(tag.title.clone());
                }
            }
        }
    }

    fn build(parent: i64, children: &HashMap<i64, Vec<&FxRow>>, tags: &HashMap<String, Vec<String>>) -> Vec<Node> {
        let mut out = Vec::new();
        for r in children.get(&parent).into_iter().flatten() {
            match r.kind {
                1 => {
                    if let Some(url) = &r.url {
                        out.push(Node::Link(Link {
                            title: r.title.clone(),
                            url: url.clone(),
                            added_at: r.added,
                            tags: tags.get(url).cloned().unwrap_or_default(),
                            ..Default::default()
                        }));
                    }
                }
                2 => out.push(Node::Folder { name: r.title.clone(), children: build(r.id, children, tags) }),
                _ => {} // separators
            }
        }
        out
    }

    let mut roots = Vec::new();
    for (guid, name) in [
        ("toolbar_____", "Bookmarks toolbar"),
        ("menu________", "Bookmarks menu"),
        ("unfiled_____", "Other bookmarks"),
        ("mobile______", "Mobile bookmarks"),
    ] {
        if let Some(root) = rows.iter().find(|r| r.guid == guid) {
            roots.push(Root { name: name.into(), children: build(root.id, &children, &tags_by_url) });
        }
    }
    Ok(roots)
}

// -------------------------------------------------------------------------
// Bookmark HTML files
// -------------------------------------------------------------------------

fn load_html(path: &Path) -> Result<Vec<Root>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let nodes = parse_html(&text);
    if count_links(&nodes) == 0 {
        return Err("No bookmarks were found in this file.".into());
    }
    // Browsers usually wrap everything in one or two top folders; show those as the groups.
    let mut roots = Vec::new();
    let mut loose = Vec::new();
    for n in nodes {
        match n {
            Node::Folder { name, children } => roots.push(Root { name, children }),
            link => loose.push(link),
        }
    }
    if !loose.is_empty() {
        roots.insert(0, Root { name: "Bookmarks".into(), children: loose });
    }
    Ok(roots)
}

// -------------------------------------------------------------------------
// JSON exported by this app
// -------------------------------------------------------------------------

fn load_json(path: &Path) -> Result<Vec<Root>, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|e| format!("This file isn't valid JSON: {e}"))?;
    if v.get("exported_by").and_then(|x| x.as_str()) != Some("MoBe Bookmarks") {
        return Err("This JSON file wasn't exported by MoBe Bookmarks.".into());
    }
    let mut roots: Vec<Root> = v
        .get("folders")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .map(|f| Root {
                    name: f.get("name").and_then(|n| n.as_str()).unwrap_or("Untitled folder").to_string(),
                    children: json_children(f),
                })
                .collect()
        })
        .unwrap_or_default();
    let list = |key: &str| v.get(key).and_then(Value::as_array).into_iter().flatten();
    let unsorted: Vec<Node> =
        list("unsorted").filter_map(json_link).chain(list("notes").filter_map(json_note)).collect();
    if !unsorted.is_empty() {
        // No name: goes into the import folder, or Unsorted without one.
        roots.push(Root { name: String::new(), children: unsorted });
    }
    Ok(roots)
}

fn json_children(folder: &Value) -> Vec<Node> {
    let mut out: Vec<Node> = folder
        .get("folders")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .map(|f| Node::Folder {
                    name: f.get("name").and_then(|n| n.as_str()).unwrap_or("Untitled folder").to_string(),
                    children: json_children(f),
                })
                .collect()
        })
        .unwrap_or_default();
    let list = |key: &str| folder.get(key).and_then(Value::as_array).into_iter().flatten();
    out.extend(list("bookmarks").filter_map(json_link));
    out.extend(list("notes").filter_map(json_note));
    out
}

/// A note: like a bookmark, with "text" and no address.
fn json_note(v: &Value) -> Option<Node> {
    let mut b = v.clone();
    let text = v.get("text")?.as_str()?;
    let fields = b.as_object_mut()?;
    fields.insert("url".into(), "".into());
    fields.insert("notes".into(), text.into());
    let Some(Node::Link(link)) = json_link(&b) else { return None };
    Some(Node::Link(Link { is_note: true, ..link }))
}

fn json_link(b: &Value) -> Option<Node> {
    let s = |k: &str| b.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Some(Node::Link(Link {
        title: s("title"),
        url: b.get("url")?.as_str()?.to_string(),
        added_at: chrono::DateTime::parse_from_rfc3339(&s("added")).ok().map(|t| t.timestamp()),
        tags: b
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        notes: s("notes"),
        read_state: match s("reading_list").as_str() {
            "unread" => crate::db::ReadState::Unread,
            "read" => crate::db::ReadState::Read,
            _ => crate::db::ReadState::None,
        },
        original_url: Some(s("original_url")).filter(|u| crate::db::is_supported_url(u)),
        is_note: false,
    }))
}

/// Tag colours stored in a JSON export, by lower-case tag name.
pub fn json_tag_colors(path: &Path) -> HashMap<String, usize> {
    let Ok(v) = fs::read(path).map_err(|_| ()).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ())) else {
        return HashMap::new();
    };
    v.get("tags")
        .and_then(|t| t.as_array())
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let name = t.get("name")?.as_str()?.to_lowercase();
            let color = t.get("color")?.as_str()?;
            Some((name, crate::theme::TAG_NAMES.iter().position(|c| *c == color)?))
        })
        .collect()
}

/// Saved searches stored in a JSON export: (name, what to search for).
pub fn json_searches(path: &Path) -> Vec<(String, String)> {
    let Some(v) = fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let list = v.get("searches").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|s| Some((s.get("name")?.as_str()?.to_string(), s.get("search")?.as_str()?.to_string())))
        .filter(|(name, search)| !name.trim().is_empty() && !search.trim().is_empty())
        .collect()
}

/// A bookmark or note mentioned in a JSON export, as in a collection.
fn json_item(i: &Value) -> Option<ImportedItem> {
    let s = |key: &str| i.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let comment = s("comment");
    if i.get("heading").is_some() {
        Some(ImportedItem::Heading(s("heading")))
    } else if i.get("url").is_some() {
        Some(ImportedItem::Link { url: s("url"), comment })
    } else {
        i.get("note").map(|_| ImportedItem::Note { title: s("title"), text: s("note"), comment })
    }
}

/// Connections stored in a JSON export.
pub fn json_connections(path: &Path) -> Vec<[ImportedItem; 2]> {
    let Some(v) = fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let list = v.get("connections").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|pair| Some([json_item(pair.get(0)?)?, json_item(pair.get(1)?)?])).collect()
}

/// Collections stored in a JSON export.
pub fn json_collections(path: &Path) -> Vec<ImportedCollection> {
    let Some(v) = fs::read(path).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return Vec::new() };
    let s = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let list = |v: &Value, key: &str| v.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    list(&v, "collections")
        .iter()
        .map(|c| ImportedCollection {
            name: s(c, "name").trim().to_string(),
            about: s(c, "about"),
            color: crate::theme::TAG_NAMES.iter().position(|n| *n == s(c, "color")).unwrap_or(0),
            items: list(c, "items").iter().filter_map(json_item).collect(),
        })
        .filter(|c| !c.name.is_empty())
        .collect()
}

/// A forgiving parser for the Netscape bookmark format:
/// `<DT><H3>Folder</H3><DL><p> … </DL>` for folders and `<DT><A HREF="…">Title</A>` for links.
pub fn parse_html(text: &str) -> Vec<Node> {
    // Each stack entry is (folder name, children). The bottom entry is the top level.
    let mut stack: Vec<(String, Vec<Node>)> = vec![(String::new(), Vec::new())];
    let mut pending_folder: Option<String> = None;
    let mut depth_started = false;
    let lower = text.to_ascii_lowercase();
    let mut i = 0;

    while let Some(rel) = lower[i..].find('<') {
        let start = i + rel;
        let Some(end_rel) = lower[start..].find('>') else { break };
        let end = start + end_rel;
        let tag = &lower[start + 1..end];
        let tag_name = tag.split(|c: char| c.is_whitespace()).next().unwrap_or("");
        i = end + 1;

        match tag_name {
            "h3" => {
                let close = lower[i..].find("</h3").map(|p| i + p).unwrap_or(i);
                pending_folder = Some(decode_entities(strip_tags(&text[i..close]).trim()));
                i = close;
            }
            "dl" => {
                if let Some(name) = pending_folder.take() {
                    stack.push((name, Vec::new()));
                } else if depth_started {
                    stack.push((String::new(), Vec::new()));
                }
                depth_started = true;
            }
            "/dl" => {
                if stack.len() > 1 {
                    let (name, children) = stack.pop().unwrap();
                    let parent = &mut stack.last_mut().unwrap().1;
                    if name.is_empty() {
                        parent.extend(children);
                    } else {
                        parent.push(Node::Folder { name, children });
                    }
                }
            }
            "a" => {
                let attrs = &text[start + 1..end];
                let close = lower[i..].find("</a").map(|p| i + p).unwrap_or(i);
                let title = decode_entities(strip_tags(&text[i..close]).trim());
                i = close;
                if let Some(href) = attr(attrs, "href") {
                    let added_at =
                        attr(attrs, "add_date").and_then(|d| d.trim().parse::<i64>().ok()).filter(|d| *d > 0);
                    let tags = attr(attrs, "tags")
                        .map(|t| t.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                        .unwrap_or_default();
                    stack.last_mut().unwrap().1.push(Node::Link(Link {
                        title,
                        url: decode_entities(&href),
                        added_at,
                        tags,
                        ..Default::default()
                    }));
                }
            }
            "dd" => {
                // A description right after a link: our exports use it for notes.
                let next = lower[i..].find('<').map(|p| i + p).unwrap_or(text.len());
                let note = decode_entities(text[i..next].trim());
                if let Some(Node::Link(l)) = stack.last_mut().unwrap().1.last_mut()
                    && !note.is_empty()
                {
                    l.notes = note;
                }
                i = next;
            }
            _ => {}
        }
    }
    // Close anything left open by a truncated file.
    while stack.len() > 1 {
        let (name, children) = stack.pop().unwrap();
        let parent = &mut stack.last_mut().unwrap().1;
        if name.is_empty() {
            parent.extend(children);
        } else {
            parent.push(Node::Folder { name, children });
        }
    }
    stack.pop().map(|(_, c)| c).unwrap_or_default()
}

/// Value of an HTML attribute, quoted or not (case-insensitive name).
fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(name) {
        let at = from + pos;
        from = at + name.len();
        // Must be a whole attribute name.
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = lower[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let value_start = tag.len() - rest.len() + 1;
        let value = tag[value_start..].trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_string(),
            _ => value.split(|c: char| c.is_whitespace()).next().unwrap_or("").to_string(),
        });
    }
    None
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(semi) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => {
                u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
            }
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chromium_and_opera_roots() {
        let json = r#"{
          "roots": {
            "bookmark_bar": { "type": "folder", "name": "Bookmarks bar", "children": [
              { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/", "date_added": "13300000000000000" },
              { "type": "folder", "name": "Games", "children": [
                { "type": "url", "name": "itch", "url": "https://itch.io/" } ] } ] },
            "other": { "type": "folder", "name": "", "children": [] },
            "custom_root": {
              "speedDial": { "type": "folder", "name": "", "children": [
                { "type": "url", "name": "CBC", "url": "https://www.cbc.ca/" } ] },
              "trash": { "type": "folder", "name": "Trash", "children": [
                { "type": "url", "name": "old", "url": "https://old.example/" } ] }
            }
          }
        }"#;
        let roots = parse_chromium(json.as_bytes()).unwrap();
        let names: Vec<_> = roots.iter().map(|r| r.name.as_str()).collect();
        assert!(names.contains(&"Bookmarks bar"));
        assert!(names.contains(&"Speed Dial"));
        assert!(!names.iter().any(|n| n.contains("Trash")));
        let bar = roots.iter().find(|r| r.name == "Bookmarks bar").unwrap();
        assert_eq!(bar.link_count(), 2);
        let Node::Link(l) = &bar.children[0] else { panic!() };
        // 13300000000000000 µs since 1601 = 1655526400 s since 1970 (June 2022)
        assert_eq!(l.added_at, Some(1_655_526_400));
    }

    #[test]
    fn opera_tabs_grouped_by_workspace() {
        use crate::sessions::testing::Writer;
        let dir = std::env::temp_dir().join(format!("opera-ws-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Sessions")).unwrap();
        fs::write(
            dir.join("Preferences"),
            r#"{"ui":{"workspaces":{"config":{"names":{"0":"Workspace 1","5":"Video Games","9":"Work"},"order":["5","0"]}}}}"#,
        )
        .unwrap();
        let mut w = Writer::new();
        for (tab, ws, url) in [
            (1, "0", "https://a.example/"),
            (2, "5", "https://b.example/"),
            (3, "0", "https://c.example/"),
            (4, "7", "https://d.example/"),
        ] {
            w.tab_window(1, tab);
            w.tab_index(tab, tab);
            w.navigate(tab, 0, url, url);
            w.opera_data(tab, "workspaces_state", ws);
        }
        let file = dir.join("Sessions").join("Session_1");
        fs::write(&file, &w.0).unwrap();

        let src = Source { browser: "Opera".into(), profile: "Default".into(), path: file, kind: SourceKind::OpenTabs };
        let roots = load(&src).unwrap();
        let _ = fs::remove_dir_all(&dir);
        let names: Vec<&str> = roots.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["Video Games", "Workspace 1", "Workspace 7"]);
        assert_eq!(roots[1].link_count(), 2);
    }

    /// Runs against a real Opera profile when MOBE_TEST_OPERA_SESSION points to a session file.
    #[test]
    fn real_opera_session_if_available() {
        let Ok(path) = std::env::var("MOBE_TEST_OPERA_SESSION") else { return };
        let src = Source {
            browser: "Opera".into(),
            profile: "Default".into(),
            path: path.into(),
            kind: SourceKind::OpenTabs,
        };
        let roots = load(&src).unwrap();
        for r in &roots {
            println!("{:4}  {}", r.link_count(), r.name);
        }
        println!("total {}", roots.iter().map(Root::link_count).sum::<usize>());
        assert!(!roots.is_empty());
    }

    #[test]
    fn html_format() {
        let html = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<TITLE>Bookmarks</TITLE><H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1" PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
        <DT><A HREF="https://a.example/?x=1&amp;y=2" ADD_DATE="1700000000" TAGS="news,daily">A &amp; B</A>
        <DT><H3>Sub</H3>
        <DL><p>
            <DT><A HREF='https://b.example/'>B</A>
        </DL><p>
    </DL><p>
    <DT><A HREF="https://loose.example/">Loose</A>
</DL><p>"#;
        let nodes = parse_html(html);
        assert_eq!(count_links(&nodes), 3);
        let Node::Folder { name, children } = &nodes[0] else { panic!("{nodes:?}") };
        assert_eq!(name, "Bookmarks bar");
        let Node::Link(a) = &children[0] else { panic!() };
        assert_eq!(a.title, "A & B");
        assert_eq!(a.url, "https://a.example/?x=1&y=2");
        assert_eq!(a.added_at, Some(1_700_000_000));
        assert_eq!(a.tags, vec!["news", "daily"]);
        assert!(matches!(&children[1], Node::Folder { name, .. } if name == "Sub"));
    }

    #[test]
    fn firefox_places() {
        let path = std::env::temp_dir().join(format!("fx-test-{}.sqlite", std::process::id()));
        let _ = fs::remove_file(&path);
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER,
                 position INTEGER, title TEXT, dateAdded INTEGER, guid TEXT);
             INSERT INTO moz_places VALUES (1, 'https://mozilla.org/'), (2, 'https://example.com/');
             INSERT INTO moz_bookmarks VALUES
               (1, 2, NULL, 0, 0, '', 0, 'root________'),
               (2, 2, NULL, 1, 0, 'menu', 0, 'menu________'),
               (3, 2, NULL, 1, 1, 'toolbar', 0, 'toolbar_____'),
               (4, 2, NULL, 1, 2, 'tags', 0, 'tags________'),
               (10, 1, 1, 3, 0, 'Mozilla', 1700000000000000, 'a'),
               (11, 2, NULL, 2, 0, 'Work', 0, 'b'),
               (12, 1, 2, 11, 0, 'Example', 0, 'c'),
               (13, 3, NULL, 11, 1, '', 0, 'sep'),
               (20, 2, NULL, 4, 0, 'reading', 0, 'd'),
               (21, 1, 2, 20, 0, NULL, 0, 'e');",
        )
        .unwrap();
        drop(c);
        let roots = parse_firefox(&path).unwrap();
        let _ = fs::remove_file(&path);
        let toolbar = roots.iter().find(|r| r.name == "Bookmarks toolbar").unwrap();
        let Node::Link(m) = &toolbar.children[0] else { panic!() };
        assert_eq!(m.added_at, Some(1_700_000_000));
        let menu = roots.iter().find(|r| r.name == "Bookmarks menu").unwrap();
        let Node::Folder { children, .. } = &menu.children[0] else { panic!() };
        assert_eq!(children.len(), 1, "separator skipped");
        let Node::Link(e) = &children[0] else { panic!() };
        assert_eq!(e.tags, vec!["reading"]);
    }
}
