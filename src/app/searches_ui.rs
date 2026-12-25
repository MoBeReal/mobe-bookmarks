//! Saved searches, and the words of the offline copies that searches look through.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Key, RichText, Ui};

use super::{Action, BookmarkApp, Dialog, short};
use crate::db::{Id, SavedSearch};
use crate::pagetext::{self, Pages};
use crate::search::days_ago;
use crate::widgets::{self, Icon, NavItem};
use crate::{offline, theme};

/// The text of the offline copies, read in the background.
#[derive(Default)]
pub(super) struct PageWords {
    pub(super) pages: Pages,
    /// Goes up each time `pages` changes.
    pub(super) revision: u64,
    /// The copies have changed since the text was last read.
    pub(super) stale: bool,
    pub(super) running: Option<Receiver<Option<Pages>>>,
    /// Not again before this time, while many copies are being saved.
    pub(super) next: f64,
}

pub(super) struct SearchForm {
    pub(super) id: Option<Id>,
    pub(super) name: String,
    pub(super) query: String,
    pub(super) error: Option<String>,
    pub(super) focus_first: bool,
}

/// How many bookmarks each saved search finds, and what that was worked out for.
pub(super) type SearchCounts = Option<((u64, u64, i64), HashMap<Id, usize>)>;

impl BookmarkApp {
    /// Keeps the text of the offline copies up to date.
    pub(super) fn poll_page_words(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let w = &mut self.page_words;
        if let Some(rx) = &w.running {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(Some(pages)) => {
                    w.pages = pages;
                    w.revision += 1;
                }
                // Searching still works without it; tried again when the copies change.
                Ok(None) | Err(TryRecvError::Disconnected) => {}
            }
            w.running = None;
        }
        if !w.stale {
            return;
        }
        let saving = self.saver.as_ref().is_some_and(|s| s.waiting > 0);
        if saving && now < w.next {
            return;
        }
        w.stale = false;
        w.next = now + 20.0;
        let (dir, copies, ctx) = (offline::folder(self.db.path()), self.offline.clone(), ctx.clone());
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(pagetext::update(&dir, &copies).ok());
            ctx.request_repaint();
        });
        w.running = Some(rx);
    }

    /// The saved search that is showing, if what is in the search box is one.
    pub(super) fn current_search(&self) -> Option<&SavedSearch> {
        let query = self.search.trim();
        self.lib.searches.iter().find(|s| !query.is_empty() && s.query == query)
    }

    /// The "Searches" section of the sidebar; not shown without any.
    pub(super) fn search_rows(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if self.lib.searches.is_empty() {
            return;
        }
        let key = (self.revision, self.page_words.revision, days_ago(0));
        let mut cache = self.search_counts.borrow_mut();
        if cache.as_ref().is_none_or(|(k, _)| *k != key) {
            let index = crate::search::Index::new(&self.lib);
            let count = |s: &SavedSearch| index.find(&s.query, &self.page_words.pages).len();
            *cache = Some((key, self.lib.searches.iter().map(|s| (s.id, count(s))).collect()));
        }
        let current = self.current_search().map(|s| s.id);
        widgets::section_header(ui, "Searches", None, false);
        for s in &self.lib.searches {
            let r = widgets::nav_item(
                ui,
                NavItem {
                    icon: Icon::Search,
                    label: &s.name,
                    count: cache.as_ref().and_then(|(_, counts)| counts.get(&s.id).copied()),
                    selected: current == Some(s.id),
                    indent: 0.0,
                    chevron: None,
                    danger: false,
                    drop_ok: false,
                },
            );
            if r.row.clicked() {
                actions.push(Action::RunSearch(s.id));
            }
            r.row.on_hover_text(&s.query).context_menu(|ui| {
                if ui.button("Edit search…").clicked() {
                    actions.push(Action::EditSearch(s.id));
                }
                if ui.button("Delete search").clicked() {
                    actions.push(Action::DeleteSearch(s.id));
                }
            });
        }
    }

    pub(super) fn ask_search_name(&mut self) {
        let query = self.search.trim().to_string();
        if !query.is_empty() {
            let form = SearchForm { id: None, name: query.clone(), query, error: None, focus_first: true };
            self.dialog = Some(Dialog::Search(form));
        }
    }

    pub(super) fn edit_search(&mut self, id: Id) {
        if let Some(s) = self.lib.searches.iter().find(|s| s.id == id) {
            let (name, query) = (s.name.clone(), s.query.clone());
            self.dialog =
                Some(Dialog::Search(SearchForm { id: Some(id), name, query, error: None, focus_first: true }));
        }
    }

    /// Returns true when the dialog should close.
    pub(super) fn search_dialog(&mut self, ui: &mut Ui, f: &mut SearchForm) -> bool {
        ui.set_width(420.0);
        let title = if f.id.is_some() { "Edit search" } else { "Save this search" };
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(8.0);
        widgets::field_label(ui, "Name");
        let name = widgets::text_field(ui, &mut f.name, "e.g. Rust articles to read", 420.0);
        if f.focus_first {
            super::focus_and_select(ui, &name, &f.name);
            f.focus_first = false;
        }
        widgets::field_label(ui, "Search for");
        let query = widgets::text_field(ui, &mut f.query, "rust is:unread", 420.0).on_hover_text(crate::search::HELP);
        let enter = (name.lost_focus() || query.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
        if let Some(err) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(theme::p().danger));
        }
        let (cancel, save) = Self::dialog_buttons(ui, "Save", false);
        if cancel {
            return true;
        }
        if !save && !enter {
            return false;
        }
        let (name, query) = (f.name.trim(), f.query.trim());
        if name.is_empty() || query.is_empty() {
            f.error = Some(if name.is_empty() { "Please enter a name." } else { "Enter what to search for." }.into());
            return false;
        }
        if let Some(other) = self.lib.searches.iter().find(|s| Some(s.id) != f.id && s.query == query) {
            f.error = Some(format!("This search is already saved as \u{201C}{}\u{201D}.", short(&other.name)));
            return false;
        }
        let was_showing = f.id.is_some() && self.current_search().map(|s| s.id) == f.id;
        let saved = self.change(|db| match f.id {
            Some(id) => db.update_search(id, name, query),
            None => db.add_search(name, query).map(|_| ()),
        });
        if saved.is_none() {
            return false;
        }
        // The list goes along with the change.
        if was_showing {
            self.search = query.to_string();
            self.scroll_top = true;
        }
        self.notify_done(format!("Search \u{201C}{}\u{201D} saved", short(name)));
        true
    }

    pub(super) fn delete_search(&mut self, id: Id) {
        let name = self.lib.searches.iter().find(|s| s.id == id).map(|s| s.name.clone()).unwrap_or_default();
        if self.change(|db| db.delete_search(id)).is_some() {
            self.notify_done(format!("Search \u{201C}{}\u{201D} deleted", short(&name)));
        }
    }
}
