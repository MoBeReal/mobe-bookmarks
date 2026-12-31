//! Collections: pages put together by hand from bookmarks, notes and headings.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Galley, Key, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui,
    Vec2,
    text::{LayoutJob, TextFormat},
};

use super::{Action, BookmarkApp, Dialog, Drag, DropTarget, ROW_GAP, ROW_HEIGHT, View, day_label, short};
use crate::db::{Bookmark, CollectionItem, Id};
use crate::theme;
use crate::widgets::{self, Icon, NavItem};

/// Where the text starts in a note's card, and a comment in a bookmark's row.
pub(super) const CARD_MARGIN: Vec2 = Vec2::new(16.0, 12.0);
pub(super) const COMMENT_LEFT: f32 = 60.0;
/// Notes longer than this are cut short in a collection.
const CARD_LINES: usize = 14;

/// Things to do with collections.
pub(super) enum CollectionAction {
    /// Name a new one, with these bookmarks in it.
    New(Vec<Id>),
    Edit(Id),
    /// Save it as a web page or Markdown.
    Export(Id),
    Trash(Id),
    Restore(Id),
    Add(Id, Vec<Id>),
    Remove(Id, Vec<Id>),
    /// Don't suggest this for it again.
    Decline(Id, Id),
    /// A new heading: at this place, or at the end.
    NewHeading(Id, Option<usize>),
    EditHeading(Id, usize),
    RemoveHeading(Id, usize),
    /// What the user has to say about this bookmark in this collection.
    Comment(Id, Id),
    /// Put what was dragged before the item at place `at`.
    Arrange {
        collection: Id,
        drag: Drag,
        at: usize,
    },
    /// Put the heading at place `from`, with what is below it, before the item at place `at`.
    MoveColumn {
        collection: Id,
        from: usize,
        at: usize,
    },
}

pub(super) struct CollectionForm {
    id: Option<Id>,
    name: String,
    about: String,
    color: usize,
    /// What goes into a new one.
    bookmarks: Vec<Id>,
    error: Option<String>,
    focus_first: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    NewHeading(Option<usize>),
    Heading(usize),
    /// About this bookmark.
    Comment(Id),
}

pub(super) struct LineForm {
    collection: Id,
    line: Line,
    text: String,
    error: Option<String>,
    focus_first: bool,
}

/// A row's place in the collection that is showing.
pub(super) struct InCollection {
    pub(super) id: Id,
    pub(super) index: usize,
    pub(super) comment: Option<Arc<Galley>>,
    /// Notes show their text.
    pub(super) card: Option<Arc<Galley>>,
}

/// The first `max` characters of a text.
pub(super) fn beginning(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", text[..i].trim_end()),
        None => text.to_string(),
    }
}

/// Lays out wrapped text, cut after `lines`.
pub(super) fn wrapped(ui: &Ui, parts: &[(&str, FontId, Color32)], width: f32, lines: usize) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for (text, font, color) in parts {
        job.append(
            text,
            0.0,
            TextFormat { line_height: Some(font.size * 1.4), ..TextFormat::simple(font.clone(), *color) },
        );
    }
    job.wrap.max_width = width.max(60.0);
    job.wrap.max_rows = lines;
    ui.fonts_mut(|f| f.layout_job(job))
}

impl BookmarkApp {
    /// The collection the list shows, if it shows one.
    pub(super) fn shown_collection(&self) -> Option<Id> {
        match self.view {
            View::Collection(id) if self.search.trim().is_empty() => Some(id),
            _ => None,
        }
    }

    // ---- sidebar ----------------------------------------------------------

    pub(super) fn collection_rows(&self, ui: &mut Ui, drag: Option<&Drag>, actions: &mut Vec<Action>) {
        let push = |actions: &mut Vec<Action>, a| actions.push(Action::Collection(a));
        let header = widgets::section_header(ui, "Collections", Some("New collection"), false);
        if header.add.is_some_and(|a| a.clicked()) {
            push(actions, CollectionAction::New(Vec::new()));
        }
        if self.lib.collections.is_empty() {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(RichText::new("No collections yet").size(13.0).color(theme::p().text_3)).on_hover_text(
                    "A page you put together about a project, a trip or a topic.\n\
                     A bookmark can be in several, and stays in its folder.",
                );
            });
        }
        for c in &self.lib.collections {
            let target = DropTarget::Collection(c.id);
            let r = widgets::nav_item(
                ui,
                NavItem {
                    icon: Icon::Swatch(theme::tag_colors(c.color).1),
                    label: &c.name,
                    count: Some(self.lib.in_collection(c).count()),
                    selected: self.shown_collection() == Some(c.id),
                    indent: 0.0,
                    chevron: None,
                    danger: false,
                    drop_ok: self.accepts(drag, target),
                },
            );
            if r.row.clicked() {
                actions.push(Action::Show(View::Collection(c.id)));
            }
            self.handle_drop(&r.row, target, actions);
            r.row.context_menu(|ui| {
                if ui.button("Edit collection…").clicked() {
                    push(actions, CollectionAction::Edit(c.id));
                }
                if ui.button("Export…").clicked() {
                    push(actions, CollectionAction::Export(c.id));
                }
                ui.separator();
                if ui.button("Move to Trash").on_hover_text("What is in it stays in its folders").clicked() {
                    push(actions, CollectionAction::Trash(c.id));
                }
            });
        }
    }

    // ---- menus ------------------------------------------------------------

    /// A tick by the collections these are in; a click puts them in or takes them out.
    pub(super) fn collections_menu(&self, ui: &mut Ui, ids: &[Id], actions: &mut Vec<Action>) {
        ui.set_min_width(180.0);
        let mut push = |a| actions.push(Action::Collection(a));
        for c in &self.lib.collections {
            let all = ids.iter().all(|id| c.contains(*id));
            let label = if all { format!("✔ {}", c.name) } else { c.name.clone() };
            if ui.button(label).clicked() {
                push(if all {
                    CollectionAction::Remove(c.id, ids.to_vec())
                } else {
                    CollectionAction::Add(c.id, ids.to_vec())
                });
            }
        }
        if !self.lib.collections.is_empty() {
            ui.separator();
        }
        if ui.button("New collection…").clicked() {
            push(CollectionAction::New(ids.to_vec()));
        }
    }

    /// For a row in a collection: what only makes sense there.
    pub(super) fn in_collection_menu(&self, ui: &mut Ui, b: &Bookmark, actions: &mut Vec<Action>) {
        let Some(c) = self.shown_collection().and_then(|id| self.lib.collection(id)) else { return };
        let Some(index) = c.items.iter().position(|i| i.bookmark == Some(b.id)) else { return };
        let mut push = |a| actions.push(Action::Collection(a));
        if !b.is_note() {
            let label = if c.items[index].text.is_empty() { "Add a comment…" } else { "Edit the comment…" };
            if ui.button(label).on_hover_text("Shown only in this collection").clicked() {
                push(CollectionAction::Comment(c.id, b.id));
            }
        }
        if ui.button("Add a heading above…").clicked() {
            push(CollectionAction::NewHeading(c.id, Some(index)));
        }
        if ui.button("Remove from this collection").on_hover_text("It stays saved  (Delete)").clicked() {
            push(CollectionAction::Remove(c.id, vec![b.id]));
        }
        ui.separator();
    }

    // ---- the page ---------------------------------------------------------

    /// Next to the title (laid out from right to left).
    pub(super) fn collection_buttons(&self, ui: &mut Ui, id: Id, actions: &mut Vec<Action>) {
        let buttons = [
            ("Edit…", "Name, description and colour", Action::Collection(CollectionAction::Edit(id))),
            ("Export…", "Save it as a web page or Markdown", Action::Collection(CollectionAction::Export(id))),
            ("+  Heading", "Splits the page into parts", Action::Collection(CollectionAction::NewHeading(id, None))),
            ("+  Note", "Ctrl+Shift+N", Action::AddNote(None)),
        ];
        // In a narrow window, or next to a long name, they go into a menu.
        if ui.available_width() < 350.0 {
            ui.menu_button("Add or edit", |ui| {
                for (label, tip, action) in buttons.into_iter().rev() {
                    if ui.button(label).on_hover_text(tip).clicked() {
                        actions.push(action);
                    }
                }
            });
            return;
        }
        for (label, tip, action) in buttons {
            if widgets::ghost_button(ui, label).on_hover_text(tip).clicked() {
                actions.push(action);
            }
        }
    }

    /// Below a note's text: when it was written, its folder and its tags.
    pub(super) fn note_caption(&self, b: &Bookmark) -> String {
        let mut parts = vec!["Note".to_string(), day_label(b.added_at)];
        parts.extend(b.source().map(|url| format!("From {}", crate::db::domain_of(url))));
        parts.extend(b.folder_id.map(|f| self.lib.folder_path(f)));
        let mut tags: Vec<&str> = b.tag_ids.iter().filter_map(|t| self.lib.tag(*t)).map(|t| t.name.as_str()).collect();
        tags.sort_by_key(|t| t.to_lowercase());
        if !tags.is_empty() {
            parts.push(tags.join(", "));
        }
        parts.extend(self.connections_label(b));
        parts.join("   ·   ")
    }

    /// Draws what is in the collection. False if there is nothing to draw.
    pub(super) fn collection_list(&mut self, ui: &mut Ui, id: Id, actions: &mut Vec<Action>) -> bool {
        let scroll_to = self.scroll_to.take();
        let to_top = std::mem::take(&mut self.scroll_top);
        let Some(c) = self.lib.collection(id) else { return false };
        // What is in the Trash keeps its place, but isn't shown.
        let shown: Vec<(usize, &CollectionItem, Option<&Bookmark>)> = c
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| (i, item, item.bookmark.and_then(|b| self.lib.bookmark(b))))
            .filter(|(_, item, b)| item.bookmark.is_none() || b.is_some())
            .collect();
        if shown.is_empty() {
            return false;
        }
        let mut area = ScrollArea::vertical().id_salt(("collection", id)).auto_shrink([false, false]);
        if to_top {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_viewport(ui, |ui, viewport| {
            let p = theme::p();
            let origin = ui.max_rect().min;
            let width = ui.available_width();
            let small = FontId::proportional(13.0);
            let mut y = 0.0;
            for (n, (index, item, b)) in shown.iter().enumerate() {
                let index = *index;
                let mut place = InCollection { id, index, comment: None, card: None };
                let height = match b {
                    None => {
                        y += if n == 0 { 0.0 } else { 12.0 };
                        32.0
                    }
                    Some(b) if b.is_note() => {
                        // Room for the buttons on the right.
                        let buttons = if b.source().is_some() { 130.0 } else { 98.0 };
                        let w = width - 2.0 * CARD_MARGIN.x - buttons;
                        let body_text = b.text_without_source();
                        let caption = format!("\n{}", self.note_caption(b));
                        let (bold, body) = (theme::semibold(14.5), FontId::proportional(14.0));
                        // Cut here, so the caption below it isn't.
                        let text = wrapped(ui, &[(body_text, body.clone(), p.text)], w, CARD_LINES);
                        let mut shown_text: String = text.rows.iter().map(|r| r.text() + "\n").collect();
                        if !text.elided {
                            shown_text = body_text.to_string();
                        }
                        let title = if b.title.is_empty() || b.notes.is_empty() {
                            b.title.clone()
                        } else {
                            format!("{}\n", b.title)
                        };
                        let parts = [
                            (title.as_str(), bold, p.text),
                            (shown_text.trim_end(), body, p.text),
                            (caption.as_str(), FontId::proportional(12.0), p.warning),
                        ];
                        let text = wrapped(ui, &parts, w, usize::MAX);
                        let height = text.size().y + 2.0 * CARD_MARGIN.y;
                        place.card = Some(text);
                        height
                    }
                    Some(_) if item.text.is_empty() => ROW_HEIGHT,
                    Some(_) => {
                        let w = width - COMMENT_LEFT - 20.0;
                        let text = wrapped(ui, &[(&item.text, small.clone(), p.text_2)], w, usize::MAX);
                        let height = ROW_HEIGHT + text.size().y + 5.0;
                        place.comment = Some(text);
                        height
                    }
                };
                let rect = Rect::from_min_size(origin + Vec2::new(0.0, y), Vec2::new(width, height));
                if b.is_some_and(|b| scroll_to == Some(b.id)) {
                    let r = if n == 0 { rect.with_min_y(origin.y) } else { rect };
                    ui.scroll_to_rect(r.expand2(Vec2::new(0.0, 4.0)), None);
                }
                // Only what is in view is drawn, however much there is.
                if y + height >= viewport.min.y && y <= viewport.max.y {
                    match b {
                        Some(b) => self.bookmark_row(ui, rect, b, None, Some(&place), actions),
                        None => self.heading_row(ui, rect, &place, &item.text, actions),
                    }
                }
                y += height + if place.card.is_some() { 6.0 } else { ROW_GAP };
            }
            // Room at the end, so the selection bar doesn't cover the last rows.
            ui.set_height(y + if self.shows_selection_bar() { 76.0 } else { 16.0 });
        });
        true
    }

    pub(super) fn heading_row(
        &self,
        ui: &mut Ui,
        rect: Rect,
        place: &InCollection,
        text: &str,
        actions: &mut Vec<Action>,
    ) {
        let p = theme::p();
        let resp = ui.interact(rect, egui::Id::unique(("heading", place.id, place.index)), Sense::click_and_drag());
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        let over = resp.contains_pointer()
            && match drag.as_deref() {
                Some(Drag::Bookmarks(_)) => true,
                Some(Drag::Heading(i)) => *i != place.index,
                _ => false,
            };
        let after = ui.ctx().pointer_latest_pos().is_some_and(|m| m.y > rect.center().y);
        if over {
            let y = if after { rect.bottom() + 1.0 } else { rect.top() - 1.0 };
            let x = rect.left() + 6.0;
            ui.painter().line_segment([Pos2::new(x, y), Pos2::new(rect.right() - 6.0, y)], Stroke::new(2.5, p.accent));
            ui.painter().circle_filled(Pos2::new(x, y), 4.0, p.accent);
        } else if resp.contains_pointer() && drag.is_none() {
            ui.painter().rect_filled(rect, CornerRadius::same(8), p.row_hover);
        }
        let color =
            if matches!(drag.as_deref(), Some(Drag::Heading(i)) if *i == place.index) { p.text_3 } else { p.text };
        let g = widgets::truncated(ui, text, theme::semibold(15.0), color, rect.width() - 90.0);
        ui.painter().galley(Pos2::new(rect.left() + 12.0, rect.center().y - g.size().y / 2.0), g, color);

        if over && let Some(payload) = resp.dnd_release_payload::<Drag>() {
            let at = place.index + usize::from(after);
            let drag = payload.as_ref().clone();
            actions.push(Action::Collection(CollectionAction::Arrange { collection: place.id, drag, at }));
        }
        let tip = "Remove this heading. What is below it stays.";
        self.heading_actions(ui, &resp, rect, place.id, place.index, tip, actions);
    }

    /// The buttons, dragging and the menu of a heading.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn heading_actions(
        &self,
        ui: &Ui,
        resp: &egui::Response,
        rect: Rect,
        id: Id,
        index: usize,
        remove_tip: &str,
        actions: &mut Vec<Action>,
    ) {
        let mut push = |a| actions.push(Action::Collection(a));
        if !egui::DragAndDrop::has_any_payload(ui.ctx()) {
            let active = resp.contains_pointer() || resp.context_menu_opened();
            let button = |x: f32, icon, tip: &str| {
                let center = Pos2::new(rect.right() - x, rect.center().y);
                widgets::row_button(ui, center, resp.id.with(tip), icon, tip, !active)
            };
            if button(24.0, Icon::Cross, remove_tip) {
                push(CollectionAction::RemoveHeading(id, index));
            }
            if active && button(56.0, Icon::Pencil, "Edit heading") {
                push(CollectionAction::EditHeading(id, index));
            }
        }
        if resp.drag_started() {
            resp.dnd_set_drag_payload(Drag::Heading(index));
        }
        if resp.double_clicked() {
            push(CollectionAction::EditHeading(id, index));
        }
        resp.context_menu(|ui| {
            if ui.button("Edit heading…").clicked() {
                push(CollectionAction::EditHeading(id, index));
            }
            if ui.button("Remove heading").on_hover_text("What is below it stays").clicked() {
                push(CollectionAction::RemoveHeading(id, index));
            }
        });
    }

    // ---- actions ----------------------------------------------------------

    pub(super) fn apply_to_collection(&mut self, action: CollectionAction) {
        let name = |app: &Self, id: Id| app.lib.collection(id).map(|c| short(&c.name)).unwrap_or_default();
        let line = |collection, line, text: String| {
            Some(Dialog::Line(LineForm { collection, line, text, error: None, focus_first: true }))
        };
        match action {
            CollectionAction::New(bookmarks) => {
                self.dialog = Some(Dialog::Collection(CollectionForm {
                    id: None,
                    name: String::new(),
                    about: String::new(),
                    color: self.lib.collections.len() % theme::TAG_COLOR_COUNT,
                    bookmarks,
                    error: None,
                    focus_first: true,
                }));
            }
            CollectionAction::Edit(id) => {
                if let Some(c) = self.lib.collection(id) {
                    self.dialog = Some(Dialog::Collection(CollectionForm {
                        id: Some(id),
                        name: c.name.clone(),
                        about: c.about.clone(),
                        color: c.color,
                        bookmarks: Vec::new(),
                        error: None,
                        focus_first: true,
                    }));
                }
            }
            CollectionAction::Export(id) => {
                self.dialog = Some(Dialog::ExportCollection(super::export_ui::ExportForm::new(id)));
            }
            CollectionAction::Trash(id) => {
                let name = name(self, id);
                if self.change(|db| db.trash_collection(id)).is_some() {
                    self.notify_done(format!("Collection \u{201C}{name}\u{201D} moved to Trash"));
                }
            }
            CollectionAction::Restore(id) => {
                if self.change(|db| db.restore_collection(id)).is_some() {
                    self.notify_done("Collection restored");
                }
            }
            CollectionAction::Add(id, ids) => {
                let new: Vec<Id> = match self.lib.collection(id) {
                    Some(c) => ids.iter().copied().filter(|b| !c.contains(*b)).collect(),
                    None => return,
                };
                if self.change(|db| db.add_to_collection(id, &ids)).is_some() {
                    self.notify_done(format!("{} added to \u{201C}{}\u{201D}", self.label_of(&new), name(self, id)));
                }
            }
            CollectionAction::Remove(id, ids) => {
                if self.change(|db| db.remove_from_collection(id, &ids)).is_none() {
                    return;
                }
                self.selected.retain(|b| !ids.contains(b) || self.view != View::Collection(id));
                self.notify_done(format!("{} removed from \u{201C}{}\u{201D}", self.label_of(&ids), name(self, id)));
            }
            CollectionAction::Decline(id, b) => self.decline_suggestion(id, b),
            CollectionAction::NewHeading(id, at) => self.dialog = line(id, Line::NewHeading(at), String::new()),
            CollectionAction::EditHeading(id, i) => {
                if let Some(item) = self.lib.collection(id).and_then(|c| c.items.get(i)) {
                    self.dialog = line(id, Line::Heading(i), item.text.clone());
                }
            }
            CollectionAction::Comment(id, b) => {
                let items = self.lib.collection(id).map(|c| &c.items);
                if let Some(item) = items.and_then(|items| items.iter().find(|i| i.bookmark == Some(b))) {
                    self.dialog = line(id, Line::Comment(b), item.text.clone());
                }
            }
            CollectionAction::RemoveHeading(id, at) => {
                self.set_items(id, |items| {
                    if items.get(at).is_some_and(|i| i.bookmark.is_none()) {
                        items.remove(at);
                    }
                });
                self.notify_done("Heading removed");
            }
            CollectionAction::Arrange { collection, drag, at } => {
                self.set_items(collection, |items| arrange(items, &drag, at));
                self.label_change("New order".into());
            }
            CollectionAction::MoveColumn { collection, from, at } => {
                self.set_items(collection, |items| super::board_ui::move_column(items, from, at));
                self.label_change("New order".into());
            }
        }
    }

    /// Changes what is in a collection.
    fn set_items(&mut self, id: Id, f: impl FnOnce(&mut Vec<CollectionItem>)) -> bool {
        let Some(mut items) = self.lib.collection(id).map(|c| c.items.clone()) else { return false };
        f(&mut items);
        self.change(|db| db.set_collection_items(id, &items)).is_some()
    }

    // ---- dialogs ----------------------------------------------------------

    pub(super) fn collection_dialog(&mut self, ui: &mut Ui, f: &mut CollectionForm) -> bool {
        ui.set_width(420.0);
        let title = if f.id.is_some() { "Edit collection" } else { "New collection" };
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(4.0);
        if f.id.is_none() {
            let what = if f.bookmarks.is_empty() {
                "A page you put together about a project, a trip or a topic. Bookmarks in it stay in their folders."
                    .to_string()
            } else {
                format!("Starts with {}, which also stay where they are.", self.label_of(&f.bookmarks))
            };
            ui.label(RichText::new(what).size(13.0).color(theme::p().text_2));
        }
        widgets::field_label(ui, "Name");
        let name = widgets::text_field(ui, &mut f.name, "e.g. Trip to Japan", 420.0);
        if std::mem::take(&mut f.focus_first) {
            name.request_focus();
        }
        let enter = name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        widgets::field_label(ui, "What is it about?");
        ui.add(
            egui::TextEdit::multiline(&mut f.about)
                .hint_text(RichText::new("Optional").color(theme::p().text_3))
                .desired_width(420.0)
                .desired_rows(2)
                .margin(Margin::symmetric(10, 7))
                .background_color(theme::p().field_bg),
        );
        Self::color_field(ui, &mut f.color);
        if let Some(err) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(theme::p().danger));
        }
        let (cancel, save) = Self::dialog_buttons(ui, if f.id.is_some() { "Save" } else { "Create" }, false);
        if cancel {
            return true;
        }
        if !save && !enter && !ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) {
            return false;
        }
        let (name, about) = (f.name.trim(), f.about.trim());
        if name.is_empty() {
            f.error = Some("Please enter a name.".into());
            return false;
        }
        let taken = |c: &&crate::db::Collection| Some(c.id) != f.id && c.name.to_lowercase() == name.to_lowercase();
        if self.lib.collections.iter().any(|c| taken(&c)) {
            f.error = Some("There is already a collection with this name.".into());
            return false;
        }
        let saved = self.change(|db| match f.id {
            Some(id) => db.update_collection(id, name, about, f.color).map(|_| id),
            None => db.add_collection(name, about, f.color, &f.bookmarks),
        });
        let Some(id) = saved else { return false };
        if f.id.is_some() {
            self.notify_done(format!("Collection \u{201C}{}\u{201D} saved", short(name)));
        } else {
            self.notify_done(format!("Collection \u{201C}{}\u{201D} created", short(name)));
            self.view = View::Collection(id);
            self.search.clear();
            self.selected.clear();
            self.scroll_top = true;
        }
        true
    }

    /// A heading or a comment. Returns true when the dialog should close.
    pub(super) fn line_dialog(&mut self, ui: &mut Ui, f: &mut LineForm) -> bool {
        ui.set_width(420.0);
        let comment = match f.line {
            Line::Comment(id) => self.lib.bookmark(id),
            _ => None,
        };
        let title = match f.line {
            Line::NewHeading(_) => "New heading",
            Line::Heading(_) => "Edit heading",
            Line::Comment(_) => "Comment",
        };
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(4.0);
        let mut enter = false;
        let field = if let Some(b) = comment {
            let about = format!("About \u{201C}{}\u{201D}, shown only in this collection.", short(b.name()));
            ui.label(RichText::new(about).size(13.0).color(theme::p().text_2));
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::multiline(&mut f.text)
                    .hint_text(RichText::new("e.g. Start with this one").color(theme::p().text_3))
                    .desired_width(420.0)
                    .desired_rows(3)
                    .margin(Margin::symmetric(10, 7))
                    .background_color(theme::p().field_bg),
            )
        } else {
            ui.add_space(4.0);
            let field = widgets::text_field(ui, &mut f.text, "e.g. Places to stay", 420.0);
            enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            field
        };
        if std::mem::take(&mut f.focus_first) {
            field.request_focus();
        }
        if let Some(err) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(theme::p().danger));
        }
        let (cancel, save) = Self::dialog_buttons(ui, "Save", false);
        if cancel {
            return true;
        }
        if !save && !enter && !ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter)) {
            return false;
        }
        let text = f.text.trim().to_string();
        let is_comment = matches!(f.line, Line::Comment(_));
        if text.is_empty() && !is_comment {
            f.error = Some("Please enter a heading.".into());
            return false;
        }
        let line = f.line;
        let saved = self.set_items(f.collection, |items| match line {
            Line::NewHeading(at) => {
                items.insert(at.unwrap_or(items.len()).min(items.len()), CollectionItem { bookmark: None, text })
            }
            Line::Heading(i) => {
                if let Some(item) = items.get_mut(i).filter(|i| i.bookmark.is_none()) {
                    item.text = text;
                }
            }
            Line::Comment(id) => {
                if let Some(item) = items.iter_mut().find(|i| i.bookmark == Some(id)) {
                    item.text = text;
                }
            }
        });
        if saved {
            self.scroll_board_end = line == Line::NewHeading(None) && self.shows_board();
            self.notify_done(if is_comment { "Comment saved" } else { "Heading saved" });
        }
        saved
    }
}

/// Moves what was dragged to just before the item that is at place `at` now.
fn arrange(items: &mut Vec<CollectionItem>, drag: &Drag, at: usize) {
    let moves = |i: usize, item: &CollectionItem| match drag {
        Drag::Heading(h) => i == *h && item.bookmark.is_none(),
        Drag::Bookmarks(ids) => item.bookmark.is_some_and(|b| ids.contains(&b)),
        Drag::Folder(_) => false,
    };
    let (mut before, mut moved, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for (i, item) in std::mem::take(items).into_iter().enumerate() {
        if moves(i, &item) {
            moved.push(item);
        } else if i < at {
            before.push(item);
        } else {
            after.push(item);
        }
    }
    // Several go in the order they were selected in the list, which is the one they have here.
    before.append(&mut moved);
    before.append(&mut after);
    *items = before;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arranging() {
        let start: Vec<CollectionItem> = [Some(1), None, Some(2), Some(3), Some(4)]
            .map(|bookmark| CollectionItem { bookmark, text: String::new() })
            .to_vec();
        let after = |drag: Drag, at| {
            let mut items = start.clone();
            arrange(&mut items, &drag, at);
            items.iter().map(|i| i.bookmark.unwrap_or(0)).collect::<Vec<_>>()
        };
        assert_eq!(after(Drag::Bookmarks(vec![1]), 4), [0, 2, 3, 1, 4], "down");
        assert_eq!(after(Drag::Bookmarks(vec![4, 3]), 0), [3, 4, 1, 0, 2], "several, up");
        assert_eq!(after(Drag::Bookmarks(vec![2, 4]), 5), [1, 0, 3, 2, 4], "to the end");
        assert_eq!(after(Drag::Heading(1), 0), [0, 1, 2, 3, 4]);
        assert_eq!(after(Drag::Heading(1), 3), [1, 2, 0, 3, 4]);
        assert_eq!(after(Drag::Heading(0), 5), [1, 0, 2, 3, 4], "not a heading: nothing happens");
        assert_eq!(beginning("né à", 2), "né…");
    }
}
