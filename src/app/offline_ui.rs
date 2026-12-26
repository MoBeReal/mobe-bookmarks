//! Offline copies: saving reading list pages in the background, opening them, tidying up.

use std::time::Duration;

use eframe::egui;

use super::{BookmarkApp, count_label};
use crate::db::{Bookmark, Id, OfflineCopy, ReadState};
use crate::offline::{self, Job, Saver};

/// Pages that couldn't be saved are tried again after this long.
const RETRY: i64 = 3 * 24 * 60 * 60;

impl BookmarkApp {
    /// The usable offline copy of a bookmark's page.
    pub(super) fn copy_of(&self, b: &Bookmark) -> Option<&OfflineCopy> {
        self.offline.get(&b.id).filter(|c| c.file.is_some() && b.is_page(&c.url))
    }

    pub(super) fn save_offline_copies(&mut self, ids: &[Id], manual: bool) {
        for id in ids {
            let Some(b) = self.lib.bookmark(*id) else { continue };
            let job = Job { id: b.id, url: b.url.clone(), title: b.title.clone(), manual };
            self.offline_requested.insert(b.id);
            self.saver.get_or_insert_with(|| Saver::new(offline::folder(self.db.path()))).add(job);
        }
    }

    pub(super) fn poll_offline(&mut self, ctx: &egui::Context) {
        let done = self.saver.as_mut().map(Saver::poll).unwrap_or_default();
        for (id, copy) in done {
            self.record_copy(id, copy);
        }
        // Reading list pages without a copy; only looked for when something has changed.
        if self.offline_on && self.offline_revision != Some(self.revision) {
            self.offline_revision = Some(self.revision);
            let now = chrono::Utc::now().timestamp();
            let failed_lately = |b: &Bookmark| {
                self.offline.get(&b.id).is_some_and(|c| c.file.is_none() && c.url == b.url && now - c.saved_at < RETRY)
            };
            let wanted: Vec<Id> = self
                .lib
                .bookmarks
                .iter()
                .filter(|b| b.read_state == ReadState::Unread && !self.offline_requested.contains(&b.id))
                .filter(|b| self.copy_of(b).is_none() && !failed_lately(b))
                .map(|b| b.id)
                .collect();
            self.save_offline_copies(&wanted, false);
        }
        if self.saver.as_ref().is_some_and(|s| s.waiting > 0) {
            ctx.request_repaint_after(Duration::from_millis(400));
        }
    }

    pub(super) fn record_copy(&mut self, id: Id, mut copy: OfflineCopy) {
        let manual = copy.manual;
        let error = copy.error.clone();
        let old = self.offline.get(&id).filter(|c| c.file.is_some()).cloned();
        copy.manual |= old.as_ref().is_some_and(|o| o.manual);
        // A failed update keeps the copy there is. Without a connection, nothing is noted, so
        // the page is tried again the next time the app starts.
        let unreachable = error.as_deref().is_some_and(|e| e.starts_with("Could not reach"));
        if !(error.is_some() && (old.is_some() || unreachable)) {
            match self.db.save_offline(id, &copy) {
                Ok(true) => {
                    if let Some(file) = old.and_then(|o| o.file).filter(|f| copy.file.as_ref() != Some(f)) {
                        let _ = std::fs::remove_file(offline::folder(self.db.path()).join(file));
                    }
                    self.offline.insert(id, copy);
                    self.page_words.stale = true;
                }
                // Deleted for good or moved to the protected folder meanwhile.
                Ok(false) => {
                    if let Some(file) = &copy.file {
                        let _ = std::fs::remove_file(offline::folder(self.db.path()).join(file));
                    }
                }
                Err(e) => self.notify_error(format!("Could not save: {e}")),
            }
        }
        if manual && self.saver.as_ref().is_none_or(|s| s.waiting == 0) {
            match error {
                Some(e) => self.notify_error(format!("No offline copy: {e}")),
                None => self.notify("Offline copy saved"),
            }
        }
    }

    pub(super) fn open_offline_copy(&mut self, id: Id) {
        let file = self.lib.bookmark(id).and_then(|b| self.copy_of(b)).and_then(|c| c.file.clone());
        let Some(path) = file.map(|f| offline::folder(self.db.path()).join(f)) else { return };
        if path.is_file() {
            super::backup_ui::open_folder(&path); // opens files too, with the default browser
        } else {
            let _ = self.db.forget_offline(id);
            self.offline.remove(&id);
            self.page_words.stale = true;
            self.notify_error("The offline copy is no longer there");
        }
    }

    pub(super) fn delete_offline_copy(&mut self, id: Id) {
        if let Some(c) = self.offline.remove(&id) {
            self.page_words.stale = true;
            let _ = self.db.forget_offline(id);
            if let Some(file) = c.file {
                let _ = std::fs::remove_file(offline::folder(self.db.path()).join(file));
            }
            self.notify("Offline copy deleted");
        }
    }

    /// At startup and after restoring a backup: matches the files with the bookmarks. Copies
    /// made for the reading list go once their bookmark has left it (or is gone for good).
    pub(super) fn tidy_offline(&mut self) {
        let dir = offline::folder(self.db.path());
        let Ok(mut copies) = self.db.offline_copies() else { return };
        let gone: Vec<Id> = copies
            .iter()
            .filter(|(id, c)| {
                let missing = c.file.as_ref().is_some_and(|f| !dir.join(f).is_file());
                let left = !c.manual && self.lib.bookmark(**id).is_some_and(|b| b.read_state == ReadState::None);
                missing || left
            })
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            if self.db.forget_offline(id).is_ok() {
                copies.remove(&id);
            }
        }
        offline::clean(&dir, &copies);
        self.offline = copies;
        self.page_words.stale = true;
        self.offline_requested.clear();
        self.offline_revision = None;
    }

    /// "12 pages, 8.4 MB", for the settings.
    pub(super) fn offline_summary(&self) -> String {
        let (n, bytes) =
            self.offline.values().filter(|c| c.file.is_some()).fold((0, 0), |(n, b), c| (n + 1, b + c.bytes));
        match n {
            0 => "None saved yet".into(),
            _ => format!(
                "{} saved, {}",
                count_label(n).replace("bookmark", "page"),
                super::backup_ui::size(bytes as u64)
            ),
        }
    }
}
