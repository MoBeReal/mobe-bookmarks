//! The "Settings" dialog, and the glass look.

use eframe::egui::{self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Shadow, Stroke, Ui};

use super::BookmarkApp;
use crate::theme::ThemeChoice;
use crate::{glass, theme, widgets};

/// Frame for things that float over the list (messages, the selection bar, the drag label).
/// With glass on: slightly see-through, with a bright edge and a soft shadow.
pub(super) fn floating_frame(fill: Color32, glass: bool, radius: u8) -> Frame {
    let frame = Frame::new().fill(fill).corner_radius(CornerRadius::same(radius));
    if !glass {
        return frame;
    }
    // The edge stands out from the fill: light on dark glass, and white on light glass.
    let edge = Color32::from_white_alpha(if fill.intensity() < 0.5 { 60 } else { 200 });
    let opacity = if fill.intensity() < 0.5 { 0.93 } else { 0.96 };
    frame.fill(fill.gamma_multiply(opacity)).stroke(Stroke::new(1.0, edge)).shadow(Shadow {
        offset: [0, 6],
        blur: 22,
        spread: 0,
        color: Color32::from_black_alpha(if theme::is_dark() { 130 } else { 60 }),
    })
}

impl BookmarkApp {
    /// Keeps the window's backdrop in line with the settings and the theme.
    pub(super) fn update_backdrop(&mut self, frame: &eframe::Frame) {
        if !self.see_through {
            return;
        }
        let wanted = (self.glass, theme::is_dark());
        if self.applied_backdrop != Some(wanted) {
            let done = glass::set_backdrop(frame, wanted.0, wanted.1);
            self.backdrop = wanted.0 && done;
            self.applied_backdrop = Some(wanted);
        }
        // A few frames on screen: starting with glass works on this computer.
        if self.frames < 5 {
            self.frames += 1;
            if self.frames == 5 {
                glass::started(&self.db);
            }
        }
    }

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
        if widgets::checkbox(ui, &mut self.glass, "Glass effects").changed() {
            save(self.db.set_setting(glass::SETTING, on_off(self.glass)));
            self.applied_dark = None; // menus change too
        }
        note(
            ui,
            if !glass::backdrop_supported() {
                "Slightly see-through menus and messages. On Windows 11, whatever is behind the \
                 window also shows softly through the sidebar."
            } else if self.glass && !self.see_through {
                "Close and reopen the app to see glass in the sidebar."
            } else if self.glass && !glass::transparency_effects() {
                "Transparency effects are off in Windows, so the sidebar can\u{2019}t be see-through. Turn them \
                 on in Windows Settings > Personalization > Colors."
            } else {
                "Whatever is behind the window shows softly through the sidebar while the app is active. Menus \
                 and messages are slightly see-through."
            },
        );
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
                floating_frame(theme::p().app_bg, self.glass, 12)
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
