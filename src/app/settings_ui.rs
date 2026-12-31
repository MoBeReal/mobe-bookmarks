//! The "Settings" dialog, and the bar for several selected bookmarks.

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};

use super::BookmarkApp;
use crate::theme::ThemeChoice;
use crate::{theme, widgets};

/// Frame for things that float over the list (messages, the selection bar, the drag label).
pub(super) fn floating_frame(fill: Color32, radius: u8) -> Frame {
    Frame::new().fill(fill).corner_radius(CornerRadius::same(radius))
}

impl BookmarkApp {
    /// Returns true when the dialog should close.
    pub(super) fn settings_dialog(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(500.0);
        let c = theme::p();
        let heading = |ui: &mut Ui, text: &str| {
            ui.label(RichText::new(text).font(theme::semibold(14.0)).color(c.text));
            ui.add_space(4.0);
        };
        // Explanation lined up under a checkbox.
        let note = |ui: &mut Ui, text: &str| {
            Frame::new().inner_margin(Margin { left: 26, right: 0, top: 0, bottom: 6 }).show(ui, |ui| {
                ui.label(RichText::new(text).size(12.5).color(c.text_3));
            });
        };
        let on_off = |on: bool| if on { "on" } else { "off" };
        let mut error = None;
        // Another dialog to go to.
        let mut next = None;
        let mut save = |r: rusqlite::Result<()>| {
            if let Err(e) = r {
                error = Some(format!("Could not save the setting: {e}"));
            }
        };

        ui.label(RichText::new("Settings").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(10.0);

        heading(ui, "Appearance");
        ui.horizontal(|ui| {
            // The usual circles hardly show on a white dialog.
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::new(1.0, c.text_3);
            for (choice, label) in
                [(ThemeChoice::System, "Same as Windows"), (ThemeChoice::Light, "Light"), (ThemeChoice::Dark, "Dark")]
            {
                if ui.radio_value(&mut self.theme_choice, choice, label).changed() {
                    save(self.db.set_setting("theme", choice.key()));
                }
                ui.add_space(8.0);
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if widgets::checkbox(ui, &mut self.show_icons, "Website icons").changed() {
                save(self.db.set_setting("icons", on_off(self.show_icons)));
            }
            ui.add_space(8.0);
            if self.show_icons
                && widgets::ghost_button(ui, "Refresh")
                    .on_hover_text("Forget the saved icons and fetch them again")
                    .clicked()
            {
                let _ = self.db.clear_favicons();
                self.icons.borrow_mut().clear();
            }
        });
        if widgets::checkbox(ui, &mut self.show_pictures, "Page pictures on cards").changed() {
            save(self.db.set_setting("pictures", on_off(self.show_pictures)));
        }
        note(ui, "Fetched from each website the first time its card is shown, and kept in the data folder.");

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        heading(ui, "Links");
        if widgets::checkbox(ui, &mut self.clean_links, "Leave out tracking codes when saving links").changed() {
            save(self.db.set_setting("clean_links", on_off(self.clean_links)));
        }
        note(
            ui,
            "Such as \u{201C}?utm_source=\u{2026}\u{201D} or \u{201C}?fbclid=\u{2026}\u{201D}. What a page may need, like a video\u{2019}s \
             number, stays.",
        );
        if widgets::ghost_button(ui, "Clean up saved links…").clicked() {
            next = Some(super::Dialog::CleanUp(Box::new(super::cleanup_ui::CleanUpState::open(self))));
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);
        heading(ui, "In the background");
        if widgets::checkbox(ui, &mut self.auto_check, "Check links once a week").changed() {
            save(self.db.set_setting("auto_check", on_off(self.auto_check)));
            self.next_auto_check = 0.0;
        }
        note(
            ui,
            &format!(
                "While the app is open. You\u{2019}re only told about links that newly broke. {}",
                self.last_auto_check()
            ),
        );
        ui.horizontal(|ui| {
            if widgets::checkbox(ui, &mut self.offline_on, "Keep offline copies of the reading list").changed() {
                save(self.db.set_setting("offline", on_off(self.offline_on)));
                self.offline_revision = None;
            }
            ui.add_space(8.0);
            if widgets::ghost_button(ui, "Open folder").clicked() {
                let dir = crate::offline::folder(self.db.path());
                let _ = std::fs::create_dir_all(&dir);
                super::backup_ui::open_folder(&dir);
            }
        });
        note(
            ui,
            &format!(
                "The text and pictures of each page you add. {}. Pages that need a sign-in can\u{2019}t be saved.",
                self.offline_summary()
            ),
        );
        if widgets::checkbox(ui, &mut self.updates.automatic, "Look for a new version once a day").changed() {
            save(self.db.set_setting("updates", on_off(self.updates.automatic)));
        }

        if let Some(next) = next {
            self.dialog = Some(next);
            return true;
        }
        if let Some(e) = error {
            ui.add_space(6.0);
            ui.label(RichText::new(e).size(13.0).color(c.danger));
        }
        ui.add_space(14.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| widgets::ghost_button(ui, "Close").clicked()).inner
    }

    /// Bar at the bottom of the list with what can be done to several selected bookmarks.
    pub(super) fn selection_bar(&self, ctx: &egui::Context, actions: &mut Vec<super::Action>) {
        use super::Action;
        if !self.shows_selection_bar() || egui::DragAndDrop::has_any_payload(ctx) {
            return;
        }
        egui::Area::new(egui::Id::unique("selection_bar"))
            .order(egui::Order::Middle)
            .anchor(egui::Align2::CENTER_BOTTOM, egui::Vec2::new(125.0, -20.0)) // centred on the list
            .show(ctx, |ui| {
                floating_frame(theme::p().app_bg, 12)
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0, theme::p().border))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let ids = self.selected_in_order();
                            let c = theme::p();
                            ui.label(
                                RichText::new(format!("{} selected", ids.len()))
                                    .font(theme::semibold(13.5))
                                    .color(c.text),
                            );
                            ui.add_space(4.0);
                            if !self.links_in(&ids).is_empty() && ui.button("Read later").clicked() {
                                actions.push(Action::SetReadState(ids.clone(), crate::db::ReadState::Unread));
                            }
                            ui.menu_button("Move to", |ui| self.move_to_menu(ui, &ids, None, actions));
                            ui.menu_button("Collections", |ui| self.collections_menu(ui, &ids, actions));
                            if !self.lib.tags.is_empty() {
                                ui.menu_button("Tag", |ui| {
                                    for t in &self.lib.tags {
                                        if ui.button(&t.name).clicked() {
                                            actions.push(Action::TagMany(ids.clone(), t.id));
                                        }
                                    }
                                });
                            }
                            if !self.tags_on(&ids).is_empty() {
                                ui.menu_button("Remove tag", |ui| self.untag_menu(ui, &ids, actions));
                            }
                            if let Some(c) = self.shown_collection()
                                && ui.button("Take out").on_hover_text("Remove from this collection (Delete)").clicked()
                            {
                                let remove = super::CollectionAction::Remove(c, ids.clone());
                                actions.push(Action::Collection(remove));
                            }
                            if ui.button(RichText::new("Trash").color(c.danger)).clicked() {
                                actions.push(Action::TrashMany(ids.clone()));
                            }
                            if ui.button("Clear").on_hover_text("Esc").clicked() {
                                actions.push(Action::ClearSelection);
                            }
                        });
                    });
            });
    }

    pub(super) fn shows_selection_bar(&self) -> bool {
        self.selected.len() > 1 && self.view != super::View::Trash && self.dialog.is_none()
    }
}
