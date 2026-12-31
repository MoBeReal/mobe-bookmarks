//! "Clean up links": taking tracking codes, or everything after the "?", off saved addresses.

use eframe::egui::{self, Align, FontId, Layout, RichText, ScrollArea, Ui, Vec2};

use super::{Action, BookmarkApp, links_label};
use crate::cleanurl;
use crate::db::Id;
use crate::{theme, widgets};

const ROW: f32 = 44.0;

struct Item {
    id: Id,
    title: String,
    old: String,
    new: String,
    /// What goes, in short.
    drops: String,
    chosen: bool,
}

pub(super) struct CleanUpState {
    /// Links with tracking codes: safe to clean, so these start ticked.
    tracking: Vec<Item>,
    /// Links with something else after the "?", which the page may or may not need.
    rest: Vec<Item>,
    show_rest: bool,
}

impl CleanUpState {
    pub(super) fn open(app: &BookmarkApp) -> Self {
        let (mut tracking, mut rest) = (Vec::new(), Vec::new());
        for b in app.lib.bookmarks.iter() {
            let item = |new: String, drops: String, chosen: bool| Item {
                id: b.id,
                title: b.title.clone(),
                old: b.url.clone(),
                new,
                drops,
                chosen,
            };
            let clean = cleanurl::clean(&b.url);
            if let Some(bare) = cleanurl::without_query(&clean)
                && !cleanurl::needs_query(&clean)
            {
                rest.push(item(bare, format!("?{}", cleanurl::query(&clean)), false));
            }
            if clean != b.url {
                tracking.push(item(clean, cleanurl::dropped(&b.url).join(", "), true));
            }
        }
        let show_rest = tracking.is_empty() && !rest.is_empty();
        CleanUpState { tracking, rest, show_rest }
    }

    #[cfg(test)]
    pub(super) fn tick_rest(&mut self) {
        self.show_rest = true;
        self.rest.iter_mut().for_each(|i| i.chosen = true);
    }

    /// The new addresses of the links ticked in the list that is showing.
    pub(super) fn chosen(&self) -> Vec<(Id, String)> {
        let list = if self.show_rest { &self.rest } else { &self.tracking };
        list.iter().filter(|i| i.chosen).map(|i| (i.id, i.new.clone())).collect()
    }
}

impl BookmarkApp {
    /// Returns true when the dialog should close.
    pub(super) fn clean_up_dialog(&mut self, ui: &mut Ui, st: &mut CleanUpState) -> bool {
        const WIDTH: f32 = 580.0;
        ui.set_width(WIDTH);
        let c = theme::p();
        ui.label(RichText::new("Clean up links").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, c.text_3);
            ui.radio_value(&mut st.show_rest, false, format!("Tracking codes ({})", st.tracking.len()));
            ui.add_space(8.0);
            ui.radio_value(
                &mut st.show_rest,
                true,
                format!("Other text after a \u{201C}?\u{201D} ({})", st.rest.len()),
            );
        });
        ui.add_space(6.0);
        let about = if st.show_rest {
            "Some pages need this text to open and others don\u{2019}t, so tick only the ones you want shortened. Links \
             that clearly need it, such as videos and searches, aren\u{2019}t listed."
        } else {
            "These only tell a website where you came from. The links open the same pages without them."
        };
        ui.label(RichText::new(about).size(13.0).color(c.text_2));
        ui.add_space(10.0);

        let list = if st.show_rest { &mut st.rest } else { &mut st.tracking };
        if list.is_empty() {
            ui.label(RichText::new("Nothing to clean up here.").size(13.5).color(c.text_3));
        } else {
            let mut all = list.iter().all(|i| i.chosen);
            if widgets::checkbox(ui, &mut all, "All").changed() {
                list.iter_mut().for_each(|i| i.chosen = all);
            }
            ui.add_space(4.0);
            let max_h = (ui.ctx().content_rect().height() - 330.0).clamp(120.0, 420.0);
            let area = ScrollArea::vertical().id_salt(("clean_up", st.show_rest)).max_height(max_h);
            area.auto_shrink([false, true]).show_rows(ui, ROW, list.len(), |ui, rows| {
                for item in &mut list[rows] {
                    let size = Vec2::new(ui.available_width(), ROW);
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_height(ROW);
                        widgets::checkbox(ui, &mut item.chosen, "");
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.add_space(4.0);
                            let hover = format!("Now: {}\n\nAfter: {}", item.old, item.new);
                            let title = widgets::truncated(ui, &item.title, FontId::proportional(14.0), c.text, 500.0);
                            ui.label(title).on_hover_text(&hover);
                            let site = crate::db::domain_of(&item.old);
                            let text = format!("{site}  \u{00B7}  drops {}", item.drops);
                            let text = widgets::truncated(ui, &text, FontId::proportional(12.5), c.text_3, 500.0);
                            ui.label(text).on_hover_text(&hover);
                        });
                    });
                }
            });
        }

        let chosen = st.chosen();
        ui.add_space(14.0);
        let (mut close, mut go) = (false, false);
        let size = Vec2::new(WIDTH, 34.0);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            if !chosen.is_empty() {
                go = widgets::primary_button(ui, &format!("Clean up {}", links_label(chosen.len()))).clicked();
            }
            close = widgets::ghost_button(ui, "Close").clicked();
        });
        close || (go && self.shorten(&chosen))
    }

    /// Returns whether it was saved.
    pub(super) fn shorten(&mut self, new: &[(Id, String)]) -> bool {
        let Some(n) = self.change(|db| db.shorten_addresses(new)) else { return false };
        self.notify_done(format!("{} cleaned up", links_label(n)));
        true
    }

    /// Right-click: the same for the selected bookmarks.
    pub(super) fn shorten_menu(&self, ui: &mut Ui, ids: &[Id], actions: &mut Vec<Action>) {
        let new = |f: &dyn Fn(&str) -> Option<String>| -> Vec<(Id, String)> {
            let marks = ids.iter().filter_map(|id| self.lib.bookmark(*id));
            marks.filter_map(|b| f(&b.url).filter(|url| *url != b.url).map(|url| (b.id, url))).collect()
        };
        let clean = new(&|url| Some(cleanurl::clean(url)));
        let bare = new(&|url| cleanurl::without_query(&cleanurl::clean(url)));
        let count = |n: usize| if ids.len() > 1 { format!(" ({n})") } else { String::new() };
        if !clean.is_empty()
            && ui
                .button(format!("Remove tracking codes{}", count(clean.len())))
                .on_hover_text("The link opens the same page without them")
                .clicked()
        {
            actions.push(Action::Shorten(clean));
        }
        if !bare.is_empty()
            && ui
                .button(format!("Remove everything after \u{201C}?\u{201D}{}", count(bare.len())))
                .on_hover_text("Some pages need it. If the link stops working, undo with Ctrl+Z.")
                .clicked()
        {
            actions.push(Action::Shorten(bare));
        }
    }
}
