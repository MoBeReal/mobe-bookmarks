//! Tidying up tags: merging them, and taking one off several bookmarks.

use std::collections::HashSet;

use eframe::egui::{self, RichText, ScrollArea, Ui, Vec2};

use super::{Action, BookmarkApp, label_of, short};
use crate::db::{Bookmark, Id, Tag};
use crate::{theme, widgets};

impl BookmarkApp {
    /// The tags these bookmarks have, with how many of them have each.
    pub(super) fn tags_on(&self, ids: &[Id]) -> Vec<(&Tag, usize)> {
        let marks: Vec<_> = ids.iter().filter_map(|id| self.lib.bookmark(*id)).collect();
        let count = |t: &Tag| marks.iter().filter(|b| b.tag_ids.contains(&t.id)).count();
        self.lib.tags.iter().map(|t| (t, count(t))).filter(|(_, n)| *n > 0).collect()
    }

    /// "Add tag" in the menu of one bookmark or note, with the tags it doesn't have yet.
    pub(super) fn add_tag_menu(&self, ui: &mut Ui, b: &Bookmark, actions: &mut Vec<Action>) {
        let missing: Vec<&Tag> = self.lib.tags.iter().filter(|t| !b.tag_ids.contains(&t.id)).collect();
        if missing.is_empty() {
            return;
        }
        ui.menu_button("Add tag", |ui| {
            for t in missing {
                if ui.button(&t.name).clicked() {
                    actions.push(Action::TagMany(vec![b.id], t.id));
                }
            }
        });
    }

    /// The entries of a "Remove tag" menu.
    pub(super) fn untag_menu(&self, ui: &mut Ui, ids: &[Id], actions: &mut Vec<Action>) {
        for (t, n) in self.tags_on(ids) {
            let label = if ids.len() > 1 { format!("{}  ({n})", t.name) } else { t.name.clone() };
            if ui.button(label).clicked() {
                actions.push(Action::UntagMany(ids.to_vec(), t.id));
            }
        }
    }

    pub(super) fn untag(&mut self, ids: &[Id], tag: Id) {
        let name = self.lib.tag(tag).map(|t| t.name.clone()).unwrap_or_default();
        let had = ids.iter().filter_map(|id| self.lib.bookmark(*id)).filter(|b| b.tag_ids.contains(&tag));
        let what = label_of(had);
        if self.change(|db| db.remove_tag_from(ids, tag)).is_some() {
            // They have left the list, so they shouldn't stay selected out of sight.
            if self.view == super::View::Tag(tag) && self.search.trim().is_empty() {
                self.selected.clear();
            }
            self.notify_done(format!("Tag \u{201C}{}\u{201D} removed  ·  {}", short(&name), what));
        }
    }

    /// Merging tags: `into` stays, the ones in `from` go. Returns true when the dialog should close.
    pub(super) fn merge_tags_dialog(
        &mut self,
        ui: &mut Ui,
        into: &mut Id,
        from: &mut Vec<Id>,
        error: &mut Option<String>,
    ) -> bool {
        let c = theme::p();
        ui.set_width(460.0);
        // One may have been deleted from the browser meanwhile.
        from.retain(|t| t != into && self.lib.tag(*t).is_some());
        let Some(kept) = self.lib.tag(*into).map(|t| t.name.clone()) else { return true };
        ui.label(RichText::new("Merge tags").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(6.0);
        widgets::field_label(ui, "Tag to keep");
        egui::ComboBox::from_id_salt("merge_into").selected_text(&kept).width(460.0).height(320.0).show_ui(ui, |ui| {
            for t in &self.lib.tags {
                ui.selectable_value(into, t.id, &t.name);
            }
        });
        widgets::field_label(ui, "Tags to merge into it");
        ui.add_space(2.0);
        ScrollArea::vertical().id_salt("merge_from").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 6.0);
                ui.spacing_mut().interact_size.y = 22.0;
                for t in self.lib.tags.iter().filter(|t| t.id != *into) {
                    let on = from.contains(&t.id);
                    let (bg, fg) = if on { theme::tag_colors(t.color) } else { (c.field_bg, c.text_2) };
                    let label = if on { format!("✔ {}", t.name) } else { t.name.clone() };
                    if widgets::pill(ui, &label, bg, fg, false).clicked() {
                        *error = None;
                        if on {
                            from.retain(|x| *x != t.id);
                        } else {
                            from.push(t.id);
                        }
                    }
                }
            });
        });
        ui.add_space(10.0);
        let picked: HashSet<Id> = from.iter().copied().collect();
        let tagged = label_of(self.lib.items().filter(|b| b.tag_ids.iter().any(|t| picked.contains(t))));
        let what = match from.len() {
            0 => "Pick the tags that mean the same thing.".to_string(),
            k => format!(
                "{} will get the tag \u{201C}{kept}\u{201D} instead, and {} will be gone.",
                tagged,
                if k == 1 { "the picked tag".to_string() } else { format!("the {k} picked tags") }
            ),
        };
        ui.label(RichText::new(what).size(13.0).color(c.text_2));
        if let Some(err) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(err.as_str()).size(13.0).color(c.danger));
        }
        let (cancel, merge) = Self::dialog_buttons(ui, "Merge", false);
        if cancel {
            return true;
        }
        if merge {
            if from.is_empty() {
                *error = Some("Pick at least one tag.".into());
                return false;
            }
            return self.merge_tags(from, *into);
        }
        false
    }

    pub(super) fn merge_tags(&mut self, from: &[Id], into: Id) -> bool {
        // Someone looking at a tag that goes sees the one that stays.
        let follow = matches!(self.view, super::View::Tag(t) if from.contains(&t));
        let Some(name) = self.lib.tag(into).map(|t| t.name.clone()) else { return true };
        if self.change(|db| db.merge_tags(from, into)).is_none() {
            return false;
        }
        if follow {
            self.view = super::View::Tag(into);
        }
        let what = if from.len() == 1 { "1 tag".to_string() } else { format!("{} tags", from.len()) };
        self.notify_done(format!("{what} merged into \u{201C}{}\u{201D}", short(&name)));
        true
    }
}
