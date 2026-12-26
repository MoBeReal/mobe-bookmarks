//! Look back: the page with a few things from a while ago, to keep, put in a collection or delete.

use std::rc::Rc;

use eframe::egui::{
    Align, CornerRadius, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use super::{Action, BookmarkApp, CollectionAction, ListData, RowState, collections_ui, short};
use crate::db::{Bookmark, Id};
use crate::{lookback, theme, widgets};

/// Setting: the day, and what came up on it.
const SETTING: &str = "look_back";
const HEIGHT: f32 = 124.0;
const GAP: f32 = 10.0;
const PADDING: f32 = 14.0;

/// What came up today, whether or not it has been dealt with.
#[derive(Default)]
pub(super) struct LookBack {
    day: String,
    pub(super) ids: Vec<Id>,
    /// Goes up when `ids` changes.
    pub(super) revision: u64,
    /// The library in which nothing was found to show.
    nothing_in: Option<u64>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn read(setting: &str) -> Option<(String, Vec<Id>)> {
    let (day, ids) = setting.split_once(' ')?;
    Some((day.to_string(), ids.split(',').filter_map(|id| id.parse().ok()).collect()))
}

impl BookmarkApp {
    /// Picks today's, once a day.
    pub(super) fn poll_look_back(&mut self) {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if self.look_back.day != today {
            let saved = self.db.setting(SETTING).and_then(|s| read(&s)).filter(|(day, _)| *day == today);
            let ids = saved.map(|(_, ids)| ids).unwrap_or_default();
            self.look_back = LookBack { day: today, ids, revision: self.look_back.revision + 1, nothing_in: None };
        }
        // Something may have been imported since.
        if self.look_back.ids.is_empty() && self.look_back.nothing_in != Some(self.revision) {
            self.more_to_look_back_on();
            self.look_back.nothing_in = Some(self.revision);
        }
    }

    /// A few more for today.
    pub(super) fn more_to_look_back_on(&mut self) {
        let l = &self.look_back;
        let more = lookback::pick(&self.lib, &l.day, now(), &l.ids, lookback::A_FEW);
        if more.is_empty() {
            return;
        }
        self.look_back.ids.extend(more);
        self.look_back.revision += 1;
        let ids: Vec<String> = self.look_back.ids.iter().map(Id::to_string).collect();
        // If this fails, others come up the next time the app starts.
        let _ = self.db.set_setting(SETTING, &format!("{} {}", self.look_back.day, ids.join(",")));
    }

    /// Today's that are still to be dealt with.
    pub(super) fn left_to_look_back_on(&self) -> Vec<Id> {
        lookback::left(&self.lib, &self.look_back.ids, now())
    }

    pub(super) fn keep_looked_at(&mut self, ids: &[Id]) {
        let what = match ids {
            [id] => self.lib.bookmark(*id).map(|b| format!("\u{201C}{}\u{201D}", short(b.name()))).unwrap_or_default(),
            _ => self.label_of(ids),
        };
        if self.change(|db| db.keep_looked_at(ids)).is_some() {
            self.selected.retain(|id| !ids.contains(id));
            self.notify_done(format!("{what} kept  ·  won\u{2019}t come up again for six months"));
        }
    }

    pub(super) fn look_back_list(&mut self, ui: &mut Ui, data: &Rc<ListData>, actions: &mut Vec<Action>) {
        if data.ids.is_empty() {
            self.look_back_done(ui, actions);
            return;
        }
        let scroll_to = self.scroll_to.take().and_then(|id| data.ids.iter().position(|x| *x == id));
        let mut area = ScrollArea::vertical().id_salt("look back").auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            let origin = ui.max_rect().min;
            // Kept free on the right for the scroll bar.
            let size = Vec2::new(ui.available_width() - 8.0, HEIGHT);
            // Room at the end, so the selection bar doesn't cover the last one.
            let end = if self.shows_selection_bar() { 76.0 } else { 16.0 };
            ui.set_height(data.ids.len() as f32 * (HEIGHT + GAP) + end);
            for (i, id) in data.ids.iter().enumerate() {
                let rect = Rect::from_min_size(origin + Vec2::new(0.0, i as f32 * (HEIGHT + GAP)), size);
                if scroll_to == Some(i) {
                    ui.scroll_to_rect(rect.expand2(Vec2::new(0.0, GAP)), None);
                }
                if let Some(b) = self.lib.bookmark(*id) {
                    self.look_back_card(ui, rect, b, actions);
                }
            }
        });
    }

    fn look_back_card(&self, ui: &mut Ui, rect: Rect, b: &Bookmark, actions: &mut Vec<Action>) {
        let c = theme::p();
        let state = self.row_state(ui, rect, b, None, false);
        let RowState { selected, hovered, merge_hover, .. } = state;
        let radius = CornerRadius::same(12);
        let fill = match (b.is_note(), hovered) {
            (true, true) => widgets::blend(c.warning_bg, c.warning, 0.07),
            (true, false) => c.warning_bg,
            (false, true) => c.row_hover,
            (false, false) => c.app_bg,
        };
        ui.painter().rect_filled(rect, radius, if merge_hover { c.accent_bg } else { fill });

        // The page's picture, where there is room for it.
        let mut left = rect.left() + PADDING;
        if !b.is_note() {
            if rect.width() >= 640.0 {
                let picture = Rect::from_min_size(rect.min, Vec2::new(190.0, HEIGHT));
                self.paint_picture(ui, picture, b, CornerRadius { nw: 12, sw: 12, ne: 0, se: 0 });
                left = picture.right() + PADDING;
            } else {
                let tile = Rect::from_min_size(rect.min + Vec2::splat(PADDING), Vec2::splat(34.0));
                self.paint_tile(ui, tile, b);
                left = tile.right() + PADDING;
            }
        }
        let width = rect.right() - PADDING - left;
        let line = |ui: &Ui, y: f32, text: &str, font: FontId, color| {
            let g = widgets::truncated(ui, text, font, color, width);
            ui.painter().galley(Pos2::new(left, rect.top() + y), g, color);
        };
        line(ui, 12.0, b.name(), theme::semibold(14.5), if state.being_dragged { c.text_3 } else { c.text });
        let when = format!("Saved {}", lookback::ago(b.added_at, now()));
        let quiet = if b.is_note() { c.warning } else { c.text_3 };
        line(ui, 34.0, &format!("{when}   ·   {}", self.second_line(b, None)), FontId::proportional(12.5), quiet);
        let tags: Vec<String> = self.tag_pills(b).into_iter().map(|t| t.0).collect();
        if !tags.is_empty() {
            line(ui, 53.0, &tags.join(", "), FontId::proportional(12.5), quiet);
        }

        let line = if selected || merge_hover { Stroke::new(2.0, c.accent) } else { Stroke::new(1.0, c.border) };
        ui.painter().rect_stroke(rect, radius, line, StrokeKind::Inside);

        // On top of the card, so they get the clicks.
        let id = state.resp.id;
        self.row_actions(ui, state, b, None, None, true, actions);
        let row = Rect::from_min_size(Pos2::new(left, rect.bottom() - 34.0 - 12.0), Vec2::new(width, 34.0));
        let builder =
            UiBuilder::new().id_salt(id.with("buttons")).max_rect(row).layout(Layout::left_to_right(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let tip = "Leaves it where it is. It won\u{2019}t come up again for six months.";
            if widgets::ghost_button(ui, "Keep").on_hover_text(tip).clicked() {
                actions.push(Action::Keep(vec![b.id]));
            }
            let belongs = self.collection_for(b.id).and_then(|id| self.lib.collection(id));
            if let Some(to) = belongs.filter(|_| width > 480.0) {
                let name = collections_ui::beginning(&to.name, 22);
                let tip = format!("Put it in the collection \u{201C}{}\u{201D}, where it seems to belong", to.name);
                if widgets::ghost_button(ui, &format!("+  {name}")).on_hover_text(tip).clicked() {
                    actions.push(Action::Collection(CollectionAction::Add(to.id, vec![b.id])));
                }
            }
            widgets::ghost_menu(ui, "Collection…", |ui| self.collections_menu(ui, &[b.id], actions));
            if widgets::ghost_button(ui, "Trash").on_hover_text("Move it to the Trash  (Delete)").clicked() {
                actions.push(Action::TrashMany(vec![b.id]));
            }
            if widgets::ghost_button(ui, "Open").on_hover_text("Have a look first").clicked() {
                actions.push(Action::Open(b.id));
            }
        });
    }

    /// Nothing (more) to look back on.
    fn look_back_done(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let any = !self.look_back.ids.is_empty();
        let more = any && self.can_look_back_further();
        let (title, hint) = match (any, more) {
            (true, true) => ("That\u{2019}s all for today", "A few others come up tomorrow."),
            (true, false) => {
                ("That\u{2019}s all for now", "You\u{2019}ve been through everything there was to look back on.")
            }
            _ => (
                "Nothing to look back on yet",
                "Each day, a few things you saved over a month ago come up here. Not those in a collection or \
                 still on your reading list.",
            ),
        };
        ui.add_space(60.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(title).font(theme::semibold(16.0)).color(theme::p().text));
            ui.add_space(4.0);
            ui.label(RichText::new(hint).size(13.0).color(theme::p().text_2));
            if more {
                ui.add_space(14.0);
                if widgets::ghost_button(ui, "Show a few more").clicked() {
                    actions.push(Action::MoreLookBack);
                }
            }
        });
    }

    fn can_look_back_further(&self) -> bool {
        !lookback::pick(&self.lib, &self.look_back.day, now(), &self.look_back.ids, 1).is_empty()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_what_came_up() {
        assert_eq!(super::read("2026-12-26 4,18"), Some(("2026-12-26".into(), vec![4, 18])));
        assert_eq!(super::read("2026-12-26 "), Some(("2026-12-26".into(), vec![])));
        assert_eq!(super::read(""), None);
    }
}
