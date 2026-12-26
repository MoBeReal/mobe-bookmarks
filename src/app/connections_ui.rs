//! Connections: bookmarks and notes that belong together, each leading to the others.

use eframe::egui::{self, CornerRadius, CursorIcon, FontId, Key, Pos2, Rect, Sense, Ui, Vec2};

use super::{Action, BookmarkApp, BookmarkForm, short};
use crate::db::{Bookmark, Id, ReadState};
use crate::theme;
use crate::widgets::{self, Icon};

/// How many matches are offered while typing.
const OFFERED: usize = 4;

/// "Connected to" in the bookmark and note dialogs.
#[derive(Default)]
pub(super) struct ConnectField {
    /// Includes those in the Trash, which aren't shown, so that saving keeps them.
    pub(super) to: Vec<Id>,
    find: String,
    /// What matches, and what that was worked out for.
    found: (String, Vec<Id>),
    /// Put the keyboard in it.
    pub(super) focus: bool,
    /// A note that was clicked, to open next.
    pub(super) open: Option<Id>,
}

impl ConnectField {
    pub(super) fn of(b: &Bookmark) -> Self {
        ConnectField { to: b.connected.clone(), ..Default::default() }
    }
}

impl BookmarkApp {
    /// Those connected to this one that aren't in the Trash, by name.
    pub(super) fn connected_to(&self, b: &Bookmark) -> Vec<&Bookmark> {
        self.by_name(&b.connected)
    }

    fn by_name(&self, ids: &[Id]) -> Vec<&Bookmark> {
        let mut list: Vec<&Bookmark> = ids.iter().filter_map(|id| self.lib.bookmark(*id)).collect();
        list.sort_by_cached_key(|b| (b.name().to_lowercase(), b.id));
        list
    }

    /// "connected to 2", for the line below a title.
    pub(super) fn connections_label(&self, b: &Bookmark) -> Option<String> {
        if b.connected.is_empty() {
            return None;
        }
        match self.connected_to(b)[..] {
            [] => None,
            [one] => Some(format!("connected to \u{201C}{}\u{201D}", short(one.name()))),
            ref several => Some(format!("{} connections", several.len())),
        }
    }

    /// Entries in the menu of a bookmark or note.
    pub(super) fn connections_menu(&self, ui: &mut Ui, b: &Bookmark, actions: &mut Vec<Action>) {
        ui.menu_button("Connections", |ui| {
            ui.set_min_width(200.0);
            let connected = self.connected_to(b);
            for other in &connected {
                let note = other.is_note();
                let label = if note { format!("Note: {}", short(other.name())) } else { short(other.name()) };
                let tip = if note { "Opens the note" } else { "Opens in the browser" };
                if ui.button(label).on_hover_text(tip).clicked() {
                    actions.push(Action::Open(other.id));
                }
            }
            if !connected.is_empty() {
                ui.separator();
            }
            if ui.button("Connect to…").on_hover_text("A note or bookmark that belongs with this one").clicked() {
                actions.push(Action::Connect(b.id));
            }
        });
    }

    /// Whether the dialog holds something that isn't saved.
    pub(super) fn is_changed(&self, f: &BookmarkForm) -> bool {
        let Some(b) = f.id.and_then(|id| self.lib.bookmark(id)) else { return true };
        let sorted = |ids: &[Id]| {
            let mut ids = ids.to_vec();
            ids.sort_unstable();
            ids
        };
        f.title.trim() != b.title.trim()
            || f.notes.trim() != b.notes.trim()
            || f.url.trim() != b.url.trim()
            || f.folder_id != b.folder_id
            || f.reading_list != (b.read_state != ReadState::None)
            || sorted(&f.tag_ids) != sorted(&b.tag_ids)
            || sorted(&f.connect.to) != sorted(&b.connected)
    }

    pub(super) fn connect_field(&mut self, ui: &mut Ui, f: &mut BookmarkForm) {
        widgets::field_label(ui, "Connected to");
        let field = &mut f.connect;
        let connected = self.by_name(&field.to);
        let mut remove = None;
        if !connected.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 6.0);
                for b in connected {
                    let (open, cross) = connection_chip(ui, b);
                    if cross {
                        remove = Some(b.id);
                    } else if open && b.is_note() {
                        field.open = Some(b.id);
                    } else if open {
                        // The browser opens beside the app, so nothing here is lost.
                        let _ = webbrowser::open(&b.url);
                    }
                }
            });
            ui.add_space(4.0);
        }
        if let Some(id) = remove {
            field.to.retain(|x| *x != id);
            field.found = Default::default();
        }

        let search = widgets::text_field(ui, &mut field.find, "Find a note or bookmark that belongs with this", 480.0);
        if std::mem::take(&mut field.focus) {
            search.request_focus();
            search.scroll_to_me(None);
        }
        let query = field.find.trim();
        if query.is_empty() {
            field.found = Default::default();
            return;
        }
        let new = field.found.0 != query;
        if new {
            let hits = crate::search::Index::new(&self.lib).find(query, &Default::default());
            let ids = hits.iter().map(|h| h.bookmark).filter(|b| Some(b.id) != f.id && !field.to.contains(&b.id));
            // Those named like it first, then notes, which are what connections are mostly for.
            let folded = crate::search::fold(query);
            let mut list: Vec<&Bookmark> = ids.collect();
            list.sort_by_cached_key(|b| {
                (!crate::search::fold(b.name()).contains(&folded), !b.is_note(), std::cmp::Reverse(b.added_at))
            });
            field.found = (query.to_string(), list.iter().take(OFFERED).map(|b| b.id).collect());
        }
        let mut chosen = None;
        if search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.command) {
            chosen = field.found.1.first().copied();
        }
        ui.add_space(2.0);
        for b in field.found.1.iter().filter_map(|id| self.lib.bookmark(*id)) {
            if offered_row(ui, b) {
                chosen = Some(b.id);
            }
        }
        if new {
            ui.scroll_to_cursor(None); // in a low window, they may be out of sight
        }
        if field.found.1.is_empty() {
            ui.label(egui::RichText::new("Nothing else matches").size(12.5).color(theme::p().text_3));
        }
        if let Some(id) = chosen {
            field.to.push(id);
            field.find.clear();
            field.found = Default::default();
            // Ready for another one.
            field.focus = true;
        }
    }
}

fn colors(b: &Bookmark) -> (egui::Color32, egui::Color32) {
    let c = theme::p();
    if b.is_note() { (c.warning_bg, c.warning) } else { (c.field_bg, c.text) }
}

/// Something that is connected. Returns (clicked, its cross was clicked).
fn connection_chip(ui: &mut Ui, b: &Bookmark) -> (bool, bool) {
    let (bg, fg) = colors(b);
    let name = widgets::truncated(ui, b.name(), FontId::proportional(13.0), fg, 260.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(name.size().x + 38.0, 26.0), Sense::click());
    let cross = Rect::from_min_max(Pos2::new(rect.right() - 24.0, rect.top()), rect.max);
    let removing = ui.interact(cross, resp.id.with("remove"), Sense::click()).on_hover_text("Disconnect");
    let fill = if resp.hovered() { widgets::blend(bg, fg, 0.10) } else { bg };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    ui.painter().galley(Pos2::new(rect.left() + 10.0, rect.center().y - name.size().y / 2.0), name, fg);
    let color = if removing.hovered() { theme::p().danger } else { theme::p().text_3 };
    widgets::paint_icon(ui.painter(), cross.center(), Icon::Cross, color);
    let tip = if b.is_note() {
        super::collections_ui::beginning(&b.notes, 500)
    } else {
        format!("Open in the browser: {}", b.url)
    };
    let clicked = resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked();
    (clicked, removing.on_hover_cursor(CursorIcon::PointingHand).clicked())
}

/// A match that can be connected with a click.
fn offered_row(ui: &mut Ui, b: &Bookmark) -> bool {
    let c = theme::p();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(480.0), 28.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), c.hover);
    }
    let icon = if b.is_note() { Icon::Note } else { Icon::Bookmark };
    let color = if b.is_note() { c.warning } else { c.text_2 };
    widgets::paint_icon(ui.painter(), Pos2::new(rect.left() + 16.0, rect.center().y), icon, color);
    let about = if b.is_note() { "Note".to_string() } else { b.domain() };
    let about = widgets::truncated(ui, &about, FontId::proportional(12.0), c.text_3, 160.0);
    let left = rect.left() + 32.0;
    let right = rect.right() - 10.0 - about.size().x;
    let name = widgets::truncated(ui, b.name(), FontId::proportional(13.5), c.text, right - left - 12.0);
    ui.painter().galley(Pos2::new(left, rect.center().y - name.size().y / 2.0), name, c.text);
    ui.painter().galley(Pos2::new(right, rect.center().y - about.size().y / 2.0), about, c.text_3);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
