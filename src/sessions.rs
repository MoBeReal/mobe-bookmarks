//! Reads the open tabs of Chromium-based browsers (Opera, Chrome, Edge, Brave, Vivaldi…)
//! from their session files.
//!
//! Browsers write these files so they can restore your tabs after a restart. The format
//! ("SNSS") is not documented and may change in a future browser version, so this is a
//! best-effort feature: if anything looks unfamiliar, we report an error instead of guessing.
//!
//! The file is a 4-byte "SNSS" marker and a version number, followed by a log of commands
//! ("tab 5 is in window 2", "tab 5 navigated to this URL", "tab 7 was closed"…). Replaying
//! the log gives the tabs that are open.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// One open tab: the page it is currently showing.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub title: String,
    pub url: String,
    /// Opera only: the id of the workspace the tab is in (names are in Opera's Preferences).
    pub workspace: Option<String>,
}

/// Tabs grouped by browser window, in window and tab order.
pub type Windows = Vec<Vec<Tab>>;

// Command ids from Chromium's session_service_commands.cc
const SET_TAB_WINDOW: u8 = 0;
const SET_TAB_INDEX_IN_WINDOW: u8 = 2;
const PRUNED_FROM_BACK: u8 = 5;
const UPDATE_TAB_NAVIGATION: u8 = 6;
const SET_SELECTED_NAVIGATION_INDEX: u8 = 7;
const PRUNED_FROM_FRONT: u8 = 11;
const TAB_CLOSED: u8 = 16;
const WINDOW_CLOSED: u8 = 17;
const PRUNED: u8 = 24;
/// Opera's own command: a named value attached to a tab, such as "workspaces_state".
const OPERA_TAB_DATA: u8 = 255;

#[derive(Default)]
struct TabState {
    window: Option<i32>,
    index_in_window: i32,
    /// Navigation history: index → (url, title).
    history: BTreeMap<i32, (String, String)>,
    selected: Option<i32>,
    /// Order in which the tab first appeared, used when the index is missing.
    first_seen: usize,
    workspace: Option<String>,
}

/// The newest session file in a profile folder that can be read, if any.
/// Recent versions use `Sessions/Session_<number>`; older ones `Current Session`.
/// While the browser runs, it keeps its current file locked; the previous one (usually only
/// seconds or minutes older) is used then.
pub fn find_session_file(profile_dir: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(profile_dir.join("Sessions")) {
        candidates.extend(
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Session_"))),
        );
    }
    let legacy = profile_dir.join("Current Session");
    if legacy.is_file() {
        candidates.push(legacy);
    }
    let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = candidates
        .into_iter()
        .filter_map(|p| {
            let m = p.metadata().ok()?;
            (m.is_file() && m.len() > 8).then_some((m.modified().ok()?, p))
        })
        .collect();
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidates.into_iter().map(|(_, p)| p).find(|p| fs::File::open(p).is_ok())
}

pub fn read_session_file(path: &Path) -> Result<Windows, String> {
    let bytes = fs::read(path).map_err(|e| format!("Could not read the session file: {e}"))?;
    parse_session(&bytes)
}

/// Little-endian reader over a byte slice.
struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }
    fn i32(&mut self) -> Option<i32> {
        let b = self.data.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_le_bytes(b.try_into().ok()?))
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let b = self.data.get(self.pos..self.pos.checked_add(n)?)?;
        // Strings in a "pickle" are padded to a multiple of 4 bytes.
        self.pos += n.div_ceil(4) * 4;
        Some(b)
    }
    fn string(&mut self) -> Option<String> {
        let len = usize::try_from(self.i32()?).ok()?;
        Some(String::from_utf8_lossy(self.bytes(len)?).into_owned())
    }
    fn string16(&mut self) -> Option<String> {
        let len = usize::try_from(self.i32()?).ok()?;
        let raw = self.bytes(len.checked_mul(2)?)?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

pub fn parse_session(bytes: &[u8]) -> Result<Windows, String> {
    if bytes.len() < 8 || &bytes[..4] != b"SNSS" {
        return Err("This isn't a browser session file.".into());
    }
    let version = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if !(1..=3).contains(&version) || version == 2 {
        // Version 2 is the encrypted format, which can't be read from outside the browser.
        return Err(format!("This session file uses a format the app doesn't know (version {version})."));
    }

    let mut tabs: HashMap<i32, TabState> = HashMap::new();
    let mut closed_windows: HashSet<i32> = HashSet::new();
    let mut window_order: Vec<i32> = Vec::new();
    let mut seen = 0usize;
    fn tab<'m>(tabs: &'m mut HashMap<i32, TabState>, id: i32, seen: &mut usize) -> &'m mut TabState {
        tabs.entry(id).or_insert_with(|| {
            *seen += 1;
            TabState { first_seen: *seen, ..Default::default() }
        })
    }

    let mut pos = 8;
    while pos + 2 <= bytes.len() {
        let size = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        pos += 2;
        if size == 0 {
            continue;
        }
        let Some(cmd) = bytes.get(pos..pos + size) else { break }; // truncated last command
        pos += size;
        let (id, payload) = (cmd[0], &cmd[1..]);
        let mut r = Reader::new(payload);

        match id {
            SET_TAB_WINDOW => {
                if let (Some(window), Some(tab_id)) = (r.i32(), r.i32()) {
                    tab(&mut tabs, tab_id, &mut seen).window = Some(window);
                    if !window_order.contains(&window) {
                        window_order.push(window);
                    }
                }
            }
            SET_TAB_INDEX_IN_WINDOW => {
                if let (Some(tab_id), Some(index)) = (r.i32(), r.i32()) {
                    tab(&mut tabs, tab_id, &mut seen).index_in_window = index;
                }
            }
            UPDATE_TAB_NAVIGATION => {
                // A pickle: 4-byte size header, then tab id, navigation index, URL, title, …
                r.i32();
                let parsed = (|| Some((r.i32()?, r.i32()?, r.string()?, r.string16()?)))();
                if let Some((tab_id, index, url, title)) = parsed {
                    tab(&mut tabs, tab_id, &mut seen).history.insert(index, (url, title));
                }
            }
            SET_SELECTED_NAVIGATION_INDEX => {
                if let (Some(tab_id), Some(index)) = (r.i32(), r.i32()) {
                    tab(&mut tabs, tab_id, &mut seen).selected = Some(index);
                }
            }
            PRUNED_FROM_BACK => {
                if let (Some(tab_id), Some(index)) = (r.i32(), r.i32())
                    && let Some(t) = tabs.get_mut(&tab_id)
                {
                    t.history.retain(|i, _| *i < index);
                }
            }
            PRUNED_FROM_FRONT => {
                if let (Some(tab_id), Some(count)) = (r.i32(), r.i32())
                    && let Some(t) = tabs.get_mut(&tab_id)
                {
                    t.history = t.history.split_off(&count).into_iter().map(|(i, v)| (i - count, v)).collect();
                    t.selected = t.selected.map(|s| (s - count).max(0));
                }
            }
            PRUNED => {
                if let (Some(tab_id), Some(index), Some(count)) = (r.i32(), r.i32(), r.i32())
                    && let Some(t) = tabs.get_mut(&tab_id)
                {
                    t.history = std::mem::take(&mut t.history)
                        .into_iter()
                        .filter(|(i, _)| *i < index || *i >= index + count)
                        .map(|(i, v)| if i >= index + count { (i - count, v) } else { (i, v) })
                        .collect();
                }
            }
            OPERA_TAB_DATA => {
                // A pickle: 4-byte size header, then tab id, name, value.
                r.i32();
                if let Some((tab_id, key, value)) = (|| Some((r.i32()?, r.string()?, r.string()?)))()
                    && key == "workspaces_state"
                {
                    tab(&mut tabs, tab_id, &mut seen).workspace = Some(value);
                }
            }
            TAB_CLOSED => {
                if let Some(tab_id) = r.i32() {
                    tabs.remove(&tab_id);
                }
            }
            WINDOW_CLOSED => {
                if let Some(window) = r.i32() {
                    closed_windows.insert(window);
                }
            }
            _ => {} // commands we don't need (pinning, groups, window size…)
        }
    }

    // Collect the current page of every tab, grouped by window.
    let mut by_window: BTreeMap<usize, Vec<(i32, usize, Tab)>> = BTreeMap::new();
    for t in tabs.values() {
        let Some(window) = t.window else { continue };
        if closed_windows.contains(&window) {
            continue;
        }
        let current = t.selected.and_then(|s| t.history.get(&s)).or_else(|| t.history.values().next_back());
        let Some((url, title)) = current else { continue };
        let order = window_order.iter().position(|w| *w == window).unwrap_or(usize::MAX);
        by_window.entry(order).or_default().push((
            t.index_in_window,
            t.first_seen,
            Tab { title: title.clone(), url: url.clone(), workspace: t.workspace.clone() },
        ));
    }
    Ok(by_window
        .into_values()
        .map(|mut v| {
            v.sort_by_key(|(index, seen, _)| (*index, *seen));
            v.into_iter().map(|(_, _, tab)| tab).collect()
        })
        .filter(|w: &Vec<Tab>| !w.is_empty())
        .collect())
}

/// Builds session files for tests (and for the app's own screenshots during development).
#[cfg(test)]
pub mod testing {
    pub struct Writer(pub Vec<u8>);

    impl Writer {
        #[allow(clippy::new_without_default)]
        pub fn new() -> Self {
            let mut v = b"SNSS".to_vec();
            v.extend(3i32.to_le_bytes());
            Writer(v)
        }
        fn cmd(&mut self, id: u8, payload: &[u8]) {
            self.0.extend(((payload.len() + 1) as u16).to_le_bytes());
            self.0.push(id);
            self.0.extend(payload);
        }
        fn ints(v: &[i32]) -> Vec<u8> {
            v.iter().flat_map(|i| i.to_le_bytes()).collect()
        }
        fn pad(v: &mut Vec<u8>) {
            while !v.len().is_multiple_of(4) {
                v.push(0);
            }
        }
        pub fn tab_window(&mut self, window: i32, tab: i32) {
            self.cmd(super::SET_TAB_WINDOW, &Self::ints(&[window, tab]));
        }
        pub fn tab_index(&mut self, tab: i32, index: i32) {
            self.cmd(super::SET_TAB_INDEX_IN_WINDOW, &Self::ints(&[tab, index]));
        }
        pub fn navigate(&mut self, tab: i32, index: i32, url: &str, title: &str) {
            let mut body = Self::ints(&[tab, index]);
            body.extend((url.len() as i32).to_le_bytes());
            body.extend(url.as_bytes());
            Self::pad(&mut body);
            let units: Vec<u16> = title.encode_utf16().collect();
            body.extend((units.len() as i32).to_le_bytes());
            body.extend(units.iter().flat_map(|u| u.to_le_bytes()));
            Self::pad(&mut body);
            body.extend(Self::ints(&[0, 0])); // the browser stores more fields after the title
            let mut payload = (body.len() as u32).to_le_bytes().to_vec();
            payload.extend(body);
            self.cmd(super::UPDATE_TAB_NAVIGATION, &payload);
        }
        pub fn selected(&mut self, tab: i32, index: i32) {
            self.cmd(super::SET_SELECTED_NAVIGATION_INDEX, &Self::ints(&[tab, index]));
        }
        pub fn close_tab(&mut self, tab: i32) {
            self.cmd(super::TAB_CLOSED, &Self::ints(&[tab, 0, 0, 0]));
        }
        pub fn close_window(&mut self, window: i32) {
            self.cmd(super::WINDOW_CLOSED, &Self::ints(&[window, 0, 0, 0]));
        }
        pub fn opera_data(&mut self, tab: i32, key: &str, value: &str) {
            let mut body = Self::ints(&[tab]);
            for s in [key, value] {
                body.extend((s.len() as i32).to_le_bytes());
                body.extend(s.as_bytes());
                Self::pad(&mut body);
            }
            let mut payload = (body.len() as u32).to_le_bytes().to_vec();
            payload.extend(body);
            self.cmd(super::OPERA_TAB_DATA, &payload);
        }
        pub fn unknown(&mut self) {
            self.cmd(21, &Self::ints(&[1, 2, 3]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::Writer;
    use super::*;

    #[test]
    fn replays_tabs_windows_and_history() {
        let mut w = Writer::new();
        w.tab_window(1, 10);
        w.tab_index(10, 1);
        w.navigate(10, 0, "https://first.example/", "First page");
        w.navigate(10, 1, "https://second.example/", "Deuxième page é");
        w.selected(10, 1); // went forward: second page is showing
        w.tab_window(1, 11);
        w.tab_index(11, 0);
        w.navigate(11, 0, "https://a.example/", "A");
        w.unknown();
        w.tab_window(1, 12);
        w.navigate(12, 0, "https://closed.example/", "Closed");
        w.close_tab(12);
        w.tab_window(2, 20);
        w.navigate(20, 0, "https://window2.example/", "W2");
        w.tab_window(3, 30);
        w.navigate(30, 0, "https://gone.example/", "Gone");
        w.close_window(3);

        w.opera_data(11, "workspaces_state", "5");
        w.opera_data(11, "tab_text", "some page text");
        w.0.extend([9, 0, 6, 1]); // truncated command at the end is ignored

        let windows = parse_session(&w.0).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(
            windows[0],
            vec![
                Tab { title: "A".into(), url: "https://a.example/".into(), workspace: Some("5".into()) },
                Tab { title: "Deuxième page é".into(), url: "https://second.example/".into(), workspace: None },
            ]
        );
        assert_eq!(windows[1][0].url, "https://window2.example/");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse_session(b"not a session").is_err());
        let mut enc = b"SNSS".to_vec();
        enc.extend(2i32.to_le_bytes());
        assert!(parse_session(&enc).is_err());
    }
}
