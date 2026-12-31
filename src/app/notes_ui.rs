//! Notes: thoughts without a web address.

use eframe::egui::{self, FontId, Key, Margin, RichText, ScrollArea, Ui};

use super::{Action, BookmarkApp, BookmarkForm, Dialog, View, label_of, short};
use crate::db::{Bookmark, BookmarkInput, Id, ReadState};
use crate::{theme, widgets};

impl BookmarkApp {
    /// Those that aren't notes: they have an address to open, read and check.
    pub(super) fn links_in(&self, ids: &[Id]) -> Vec<Id> {
        ids.iter().copied().filter(|id| self.lib.bookmark(*id).is_some_and(|b| !b.is_note())).collect()
    }

    /// "2 bookmarks and 1 note"
    pub(super) fn label_of(&self, ids: &[Id]) -> String {
        label_of(ids.iter().filter_map(|id| self.lib.bookmark(*id)))
    }

    /// Opens an empty note. It goes where the user is: the folder, tag or collection that is showing.
    pub(super) fn write_note(&mut self, folder: Option<Id>) {
        let view = if self.search.trim().is_empty() { self.view } else { View::Notes };
        let folder_id = folder.or(match view {
            View::Folder(id) => Some(id),
            _ => None,
        });
        self.dialog = Some(Dialog::Bookmark(BookmarkForm {
            id: None,
            note: true,
            saved_text: String::new(),
            details: false,
            collection: if folder.is_none() { self.shown_collection() } else { None },
            url: String::new(),
            title: String::new(),
            notes: String::new(),
            folder_id,
            reading_list: false,
            original_read_state: ReadState::None,
            tag_ids: match view {
                View::Tag(id) if folder.is_none() => vec![id],
                _ => vec![],
            },
            new_tag: String::new(),
            suggested: Default::default(),
            connect: Default::default(),
            error: None,
            focus_first: true,
        }));
    }

    /// Returns true when the dialog should close.
    pub(super) fn note_dialog(&mut self, ui: &mut Ui, f: &mut BookmarkForm) -> bool {
        let c = theme::p();
        ui.set_width(480.0);
        let title = if f.id.is_some() { "Note" } else { "New note" };
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(c.text));
        ui.add_space(8.0);
        // A long note scrolls, so the buttons stay in the window.
        let room = ui.ctx().content_rect().height() - if f.details { 530.0 } else { 240.0 };
        ScrollArea::vertical().id_salt("note_text").max_height(room.max(120.0)).show(ui, |ui| {
            let text = ui.add(
                egui::TextEdit::multiline(&mut f.notes)
                    .hint_text(RichText::new("What\u{2019}s on your mind?").color(c.text_3))
                    .font(FontId::proportional(14.5))
                    .desired_width(f32::INFINITY)
                    .desired_rows(7)
                    .margin(Margin::symmetric(12, 10))
                    .background_color(c.field_bg),
            );
            if f.focus_first {
                text.request_focus();
                f.focus_first = false;
            }
            if text.changed() {
                f.error = None;
            }
        });
        if f.details {
            widgets::field_label(ui, "Title");
            widgets::text_field(ui, &mut f.title, "Optional: without one, the first line is shown", 480.0);
            self.folder_and_tags(ui, f);
            self.connect_field(ui, f);
        } else {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let place = if let Some(x) = f.collection.and_then(|id| self.lib.collection(id)) {
                    Some(format!("Goes into the collection \u{201C}{}\u{201D}", short(&x.name)))
                } else if let Some(folder) = f.folder_id {
                    Some(format!("Goes into {}", self.lib.folder_path(folder)))
                } else {
                    f.tag_ids.first().and_then(|t| self.lib.tag(*t)).map(|t| format!("Gets the tag {}", t.name))
                };
                if let Some(place) = place {
                    ui.label(RichText::new(place).size(12.5).color(c.text_2));
                    ui.add_space(8.0);
                }
                let more = egui::Button::new(
                    RichText::new("Add a title, folder, tags or connections").size(12.5).color(c.accent_text),
                );
                if ui.add(more.frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    f.details = true;
                }
            });
        }
        if let Some(err) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(c.danger));
        }
        let (cancel, mut save) = Self::dialog_buttons(ui, "Save note", false);
        save |= ui.input(|i| i.modifiers.command && i.key_pressed(Key::Enter));
        if cancel {
            return true;
        }
        save && self.save_note(f)
    }

    /// Returns whether it was saved.
    pub(super) fn save_note(&mut self, f: &mut BookmarkForm) -> bool {
        let (title, notes) = (f.title.trim(), f.notes.trim());
        if title.is_empty() && notes.is_empty() {
            f.error = Some("Write something first.".into());
            return false;
        }
        let input = BookmarkInput {
            folder_id: f.folder_id,
            title: title.into(),
            url: String::new(),
            notes: notes.into(),
            read_state: ReadState::None,
            tag_ids: f.tag_ids.clone(),
        };
        let saved = self.change(|db| {
            let id = match f.id {
                Some(id) => db.update_bookmark(id, &input).map(|_| id)?,
                None => {
                    let id = db.add_bookmark(&input)?;
                    if let Some(c) = f.collection {
                        db.add_to_collection(c, &[id])?;
                    }
                    id
                }
            };
            db.set_connections(id, &f.connect.to)?;
            Ok(id)
        });
        let Some(id) = saved else { return false };
        self.selected = vec![id];
        self.anchor = Some(id);
        self.scroll_to = Some(id);
        self.notify_done("Note saved");
        true
    }

    pub(super) fn note_menu(&self, ui: &mut Ui, b: &Bookmark, actions: &mut Vec<Action>) {
        if ui.button("Open…").clicked() {
            actions.push(Action::EditBookmark(b.id));
        }
        if b.source().is_some() && ui.button("Open the page it\u{2019}s from").clicked() {
            actions.push(Action::OpenSource(b.id));
        }
        if ui.button("Copy text").clicked() {
            actions.push(Action::CopyLink(b.id));
        }
        ui.separator();
        ui.menu_button("Move to", |ui| self.move_to_menu(ui, &[b.id], Some(b.folder_id), actions));
        ui.menu_button("Collections", |ui| self.collections_menu(ui, &[b.id], actions));
        self.add_tag_menu(ui, b, actions);
        if !self.tags_on(&[b.id]).is_empty() {
            ui.menu_button("Remove tag", |ui| self.untag_menu(ui, &[b.id], actions));
        }
        self.connections_menu(ui, b, actions);
        ui.separator();
        self.in_collection_menu(ui, b, actions);
        if ui.button(RichText::new("Move to Trash").color(theme::p().danger)).clicked() {
            actions.push(Action::TrashMany(vec![b.id]));
        }
    }
}
