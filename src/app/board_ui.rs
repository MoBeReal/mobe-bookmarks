//! The board: a collection's headings side by side as columns, with cards to drag between them.

use std::collections::HashSet;

use eframe::egui::{
    self, CornerRadius, FontId, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use super::collections_ui::{CollectionAction, InCollection, beginning, wrapped};
use super::{Action, BookmarkApp, Drag, RowState, Step, row_buttons, status_pills};
use crate::db::{Bookmark, CollectionItem, Db, Id};
use crate::theme;
use crate::widgets::{self, Icon};

/// Between columns, and between the cards in one.
const GAP: f32 = 12.0;
const CARD_GAP: f32 = 8.0;
/// Columns share the window's width, within these limits.
const MIN_WIDTH: f32 = 244.0;
const MAX_WIDTH: f32 = 340.0;
const HEADER: f32 = 42.0;
/// From a column's edge to its cards; its scroll bar is there too.
const MARGIN: f32 = 10.0;
const PADDING: f32 = 11.0;
/// Kept free below the columns for the scroll bar.
const BAR: f32 = 12.0;
const TILE: f32 = 24.0;
const TITLE_LINES: usize = 3;
const NOTE_LINES: usize = 8;
const COMMENT_LINES: usize = 4;
const RADIUS: u8 = 10;
/// Something dragged this close to an edge scrolls.
const EDGE: f32 = 44.0;
/// Collections shown as a board, by id.
const SETTING: &str = "boards";

pub(super) fn load(db: &Db) -> HashSet<Id> {
    db.setting(SETTING).unwrap_or_default().split(',').filter_map(|id| id.parse().ok()).collect()
}

/// A heading and what is below it, by their places in the collection.
#[derive(Debug, PartialEq)]
struct Column {
    /// None: what comes before the first heading.
    heading: Option<usize>,
    start: usize,
    /// The place after its last item.
    end: usize,
    /// Its bookmarks and notes, without those in the Trash.
    cards: Vec<(usize, Id)>,
}

fn columns(items: &[CollectionItem], exists: impl Fn(Id) -> bool) -> Vec<Column> {
    let mut columns = vec![Column { heading: None, start: 0, end: 0, cards: Vec::new() }];
    for (i, item) in items.iter().enumerate() {
        if item.bookmark.is_none() {
            columns.push(Column { heading: Some(i), start: i, end: i, cards: Vec::new() });
        }
        if let Some(column) = columns.last_mut() {
            column.end = i + 1;
            column.cards.extend(item.bookmark.filter(|b| exists(*b)).map(|b| (i, b)));
        }
    }
    if columns.len() > 1 && columns[0].cards.is_empty() {
        columns.remove(0);
    }
    columns
}

/// Moves a heading with everything below it to just before the item at place `at`.
pub(super) fn move_column(items: &mut Vec<CollectionItem>, from: usize, at: usize) {
    let is_heading = |i: &CollectionItem| i.bookmark.is_none();
    if !items.get(from).is_some_and(is_heading) {
        return;
    }
    let end = items[from + 1..].iter().position(is_heading).map_or(items.len(), |n| from + 1 + n);
    // What has no heading stays first: it would end up below this one.
    let first = items.iter().position(is_heading).unwrap_or(0);
    let at = at.clamp(first, items.len());
    if (from..=end).contains(&at) {
        return;
    }
    let column: Vec<CollectionItem> = items.drain(from..end).collect();
    let at = if at > from { at - column.len() } else { at };
    items.splice(at..at, column);
}

/// The card to go to from card `from`. `places`: their columns from left to right, and where they
/// are in them.
pub(super) fn beside(places: &[Rect], from: usize, step: Step, page: f32) -> usize {
    let here = places[from];
    let same = |i: &usize| places[*i].left() == here.left();
    let closest = |among: &mut dyn Iterator<Item = usize>, y: f32| {
        among.min_by(|a, b| (places[*a].top() - y).abs().total_cmp(&(places[*b].top() - y).abs()))
    };
    let next = match step {
        Step::Up => from.checked_sub(1).filter(same),
        Step::Down => Some(from + 1).filter(|i| *i < places.len()).filter(same),
        Step::PageUp => closest(&mut (0..from).filter(same), here.top() - page),
        Step::PageDown => closest(&mut (from + 1..places.len()).filter(same), here.top() + page),
        // Past columns without cards.
        Step::Left | Step::Right => {
            let away = |i: &usize| {
                let x = places[*i].left() - here.left();
                if step == Step::Left { -x } else { x }
            };
            let next = (0..places.len()).filter(|i| away(i) > 0.0).min_by(|a, b| away(a).total_cmp(&away(b)));
            next.and_then(|n| {
                closest(&mut (0..places.len()).filter(|i| places[*i].left() == places[n].left()), here.top())
            })
        }
        Step::First => Some(0),
        Step::Last => Some(places.len() - 1),
    };
    next.unwrap_or(from)
}

/// How far to scroll in this frame while something is dragged near the start or end.
fn edge_scroll(ui: &Ui, at: f32, start: f32, end: f32) -> f32 {
    let into = if at < start + EDGE {
        start + EDGE - at
    } else if at > end - EDGE {
        end - EDGE - at
    } else {
        return 0.0;
    };
    ui.ctx().request_repaint();
    into.clamp(-EDGE, EDGE) / EDGE * 900.0 * ui.input(|i| i.stable_dt.min(0.05))
}

impl BookmarkApp {
    /// Whether the list is a collection's board.
    pub(super) fn shows_board(&self) -> bool {
        self.shown_collection().is_some_and(|id| self.boards.contains(&id))
    }

    pub(super) fn set_board(&mut self, collection: Id, on: bool) {
        let changed = if on { self.boards.insert(collection) } else { self.boards.remove(&collection) };
        if changed {
            self.save_boards();
        }
    }

    /// Those deleted for good: a new collection can get their number.
    pub(super) fn forget_boards(&mut self) {
        let before = self.boards.len();
        let known: HashSet<Id> = self.lib.collections.iter().chain(&self.lib.trash_collections).map(|c| c.id).collect();
        self.boards.retain(|id| known.contains(id));
        if self.boards.len() != before {
            self.save_boards();
        }
    }

    fn save_boards(&self) {
        let mut ids: Vec<Id> = self.boards.iter().copied().collect();
        ids.sort_unstable();
        let ids: Vec<String> = ids.iter().map(Id::to_string).collect();
        let _ = self.db.set_setting(SETTING, &ids.join(","));
    }

    /// Draws what is in a collection. False if there is nothing to draw.
    pub(super) fn collection_board(&mut self, ui: &mut Ui, id: Id, actions: &mut Vec<Action>) -> bool {
        let Some(c) = self.lib.collection(id) else { return false };
        let items = c.items.clone();
        let columns = columns(&items, |b| self.lib.bookmark(b).is_some());
        if columns.iter().all(|c| c.heading.is_none() && c.cards.is_empty()) {
            return false;
        }
        let area = ui.available_size();
        let n = columns.len() as f32;
        let width = ((area.x - GAP * (n - 1.0)) / n).clamp(MIN_WIDTH, MAX_WIDTH).floor();
        let left = |i: usize| i as f32 * (width + GAP);

        // Where each card goes in its column.
        let mut places = Vec::new();
        let layout: Vec<Vec<(InCollection, Rect)>> = columns
            .iter()
            .enumerate()
            .map(|(n, column)| {
                let mut y = 0.0;
                let mut cards = Vec::with_capacity(column.cards.len());
                for (index, b) in &column.cards {
                    let mut place = InCollection { id, index: *index, comment: None, card: None };
                    let w = width - 2.0 * MARGIN;
                    let height = match self.lib.bookmark(*b) {
                        Some(b) => self.lay_out_board_card(ui, b, &items[*index].text, w, &mut place),
                        None => 0.0,
                    };
                    let rect = Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(w, height));
                    places.push(rect.translate(Vec2::new(left(n), 0.0)));
                    cards.push((place, rect));
                    y += height + CARD_GAP;
                }
                cards
            })
            .collect();
        self.card_places = places;

        let scroll_to = self.scroll_to.take();
        let to_top = std::mem::take(&mut self.scroll_top);
        let to_end = std::mem::take(&mut self.scroll_board_end);
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        let mut board = ScrollArea::horizontal().id_salt(("board", id)).auto_shrink([false, false]);
        if to_top {
            board = board.horizontal_scroll_offset(0.0);
        }
        board.show(ui, |ui| {
            let origin = ui.max_rect().min;
            let height = (area.y - BAR).max(HEADER + 60.0);
            ui.set_min_size(Vec2::new(left(columns.len()) - GAP, height));
            for (n, (column, cards)) in columns.iter().zip(&layout).enumerate() {
                let rect = Rect::from_min_size(origin + Vec2::new(left(n), 0.0), Vec2::new(width, height));
                let bring = scroll_to.filter(|id| column.cards.iter().any(|(_, b)| b == id));
                if !ui.is_rect_visible(rect) && bring.is_none() {
                    continue;
                }
                let title = column.heading.map(|h| items[h].text.as_str());
                self.board_column(ui, rect, id, column, title, cards, (bring, to_top), actions);
                if bring.is_some() {
                    // The column's own scrolling only goes up and down.
                    ui.scroll_to_rect(rect.expand2(Vec2::new(GAP, 0.0)), None);
                }
            }
            if to_end {
                let last = Vec2::new(left(columns.len() - 1), 0.0);
                ui.scroll_to_rect(Rect::from_min_size(origin + last, Vec2::new(width, height)), None);
            }
            if drag.is_some()
                && let Some(pos) = ui.ctx().pointer_latest_pos()
                && ui.clip_rect().contains(pos)
            {
                let by = edge_scroll(ui, pos.x, ui.clip_rect().left(), ui.clip_rect().right());
                ui.scroll_with_delta_animation(Vec2::new(by, 0.0), egui::style::ScrollAnimation::none());
            }
        });
        true
    }

    /// `(bring, to_top)`: a card to bring into view, and whether to go back to the top.
    #[allow(clippy::too_many_arguments)]
    fn board_column(
        &self,
        ui: &mut Ui,
        rect: Rect,
        id: Id,
        column: &Column,
        title: Option<&str>,
        cards: &[(InCollection, Rect)],
        (bring, to_top): (Option<Id>, bool),
        actions: &mut Vec<Action>,
    ) {
        let p = theme::p();
        let resp = ui.interact(rect, egui::Id::unique(("column", id, column.heading)), Sense::hover());
        let drag = egui::DragAndDrop::payload::<Drag>(ui.ctx());
        let pointer = ui.ctx().pointer_latest_pos().filter(|_| resp.contains_pointer());
        let cards_over = pointer.filter(|_| matches!(drag.as_deref(), Some(Drag::Bookmarks(_))));
        ui.painter().rect_filled(rect, CornerRadius::same(12), p.sidebar_bg);
        if cards_over.is_some() {
            let line = Stroke::new(1.5, p.accent);
            ui.painter().rect_stroke(rect, CornerRadius::same(12), line, StrokeKind::Inside);
        }

        // The heading; the column is dragged by it.
        let header = rect.with_max_y(rect.top() + HEADER);
        let moving = matches!(drag.as_deref(), Some(Drag::Heading(h)) if Some(*h) == column.heading);
        let color = if title.is_none() || moving { p.text_3 } else { p.text };
        let count = widgets::text_galley(ui, &cards.len().to_string(), FontId::proportional(12.5), p.text_3);
        let room = rect.width() - 2.0 * MARGIN - count.size().x - 14.0 - if title.is_some() { 60.0 } else { 0.0 };
        let text = widgets::truncated(ui, title.unwrap_or("No heading"), theme::semibold(14.5), color, room);
        let middle = |h: f32| header.center().y - h / 2.0;
        let x = header.left() + MARGIN + 4.0;
        let count_at = Pos2::new(x + text.size().x + 8.0, middle(count.size().y));
        ui.painter().galley(Pos2::new(x, middle(text.size().y)), text, color);
        ui.painter().galley(count_at, count, p.text_3);
        if let Some(index) = column.heading {
            let resp = ui.interact(header, egui::Id::unique(("heading", id, index)), Sense::click_and_drag());
            self.heading_actions(ui, &resp, header, id, index, "Remove this heading. Its cards are kept.", actions);
        }

        // The cards.
        let inside = Rect::from_min_max(header.left_bottom(), rect.max - Vec2::new(0.0, 6.0));
        let mut drop_at = None;
        ui.scope_builder(UiBuilder::new().max_rect(inside), |ui| {
            let mut area = ScrollArea::vertical().id_salt(("column", id, column.heading)).auto_shrink([false, false]);
            if to_top {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_viewport(ui, |ui, viewport| {
                let origin = ui.max_rect().min + Vec2::new(MARGIN, 0.0);
                let end = cards.last().map_or(0.0, |(_, r)| r.bottom() + CARD_GAP);
                // Room at the end, so the selection bar doesn't cover the last cards.
                ui.set_height(end + if self.shows_selection_bar() { 66.0 } else { 0.0 });
                for ((place, r), (_, b)) in cards.iter().zip(&column.cards) {
                    let rect = r.translate(origin.to_vec2());
                    if bring == Some(*b) {
                        ui.scroll_to_rect(rect.expand2(Vec2::new(MARGIN, CARD_GAP)), None);
                    }
                    // Only what is in view is drawn.
                    if r.bottom() >= viewport.min.y
                        && r.top() <= viewport.max.y
                        && let Some(b) = self.lib.bookmark(*b)
                    {
                        self.board_card(ui, rect, b, place, actions);
                    }
                }
                if cards.is_empty() {
                    let hint = widgets::text_galley(ui, "Drag cards here", FontId::proportional(13.0), p.text_3);
                    ui.painter().galley(origin + Vec2::new(4.0, 6.0), hint, p.text_3);
                }
                let Some(pos) = cards_over else { return };
                // Before the first card whose middle is below the mouse, or at the end.
                let before = cards.iter().find(|(_, r)| pos.y < origin.y + r.center().y);
                let (at, y) = match before {
                    Some((place, r)) => (place.index, r.top() - CARD_GAP / 2.0),
                    None => (column.end, end - CARD_GAP / 2.0),
                };
                drop_at = Some(at);
                let y = (origin.y + y).clamp(ui.clip_rect().top() + 4.0, ui.clip_rect().bottom() - 4.0);
                let x = origin.x..=origin.x + rect.width() - 2.0 * MARGIN;
                ui.painter().circle_filled(Pos2::new(*x.start(), y), 4.0, p.accent);
                ui.painter().hline(x, y, Stroke::new(2.5, p.accent));
                let by = edge_scroll(ui, pos.y, inside.top(), inside.bottom());
                ui.scroll_with_delta_animation(Vec2::new(0.0, by), egui::style::ScrollAnimation::none());
            });
        });

        let mut arrange = |action| actions.push(Action::Collection(action));
        if let Some(at) = drop_at
            && let Some(payload) = resp.dnd_release_payload::<Drag>()
        {
            arrange(CollectionAction::Arrange { collection: id, drag: payload.as_ref().clone(), at });
        }
        // Another column goes before or after this one.
        if let (Some(pos), Some(Drag::Heading(from))) = (pointer, drag.as_deref())
            && !moving
        {
            let after = column.heading.is_none() || pos.x > rect.center().x;
            let x = if after { rect.right() + GAP / 2.0 } else { rect.left() - GAP / 2.0 };
            let x = x.clamp(ui.clip_rect().left() + 2.0, ui.clip_rect().right() - 2.0);
            ui.painter().circle_filled(Pos2::new(x, rect.top() + 4.0), 4.0, p.accent);
            ui.painter().vline(x, rect.top() + 4.0..=rect.bottom(), Stroke::new(2.5, p.accent));
            if resp.dnd_release_payload::<Drag>().is_some() {
                let at = if after { column.end } else { column.start };
                arrange(CollectionAction::MoveColumn { collection: id, from: *from, at });
            }
        }
    }

    /// Lays out a card's text and comment. Returns the card's height.
    fn lay_out_board_card(&self, ui: &Ui, b: &Bookmark, comment: &str, width: f32, place: &mut InCollection) -> f32 {
        let p = theme::p();
        let inside = width - 2.0 * PADDING;
        let mut height = 2.0 * PADDING;
        if b.is_note() {
            let mut text_height = 0.0;
            if !b.title.is_empty() {
                text_height += self.note_title(ui, b, inside).size().y;
            }
            let text = beginning(b.text_without_source().trim(), 1200);
            if !text.is_empty() {
                let text = wrapped(ui, &[(&text, FontId::proportional(13.5), p.text)], inside, NOTE_LINES);
                text_height += text.size().y;
                place.card = Some(text);
            }
            // Below it, when it was written and the buttons.
            height += text_height + 26.0;
        } else {
            let parts = [(b.name(), theme::semibold(13.5), p.text)];
            let title = wrapped(ui, &parts, inside - TILE - 9.0, TITLE_LINES);
            height += (title.size().y + 18.0).max(TILE);
            place.card = Some(title);
            if !comment.is_empty() {
                let text = wrapped(ui, &[(comment, FontId::proportional(13.0), p.text_2)], inside, COMMENT_LINES);
                height += text.size().y + 6.0;
                place.comment = Some(text);
            }
            if !status_pills(b).is_empty() || !b.tag_ids.is_empty() {
                height += 30.0;
            }
        }
        height
    }

    fn note_title(&self, ui: &Ui, b: &Bookmark, width: f32) -> std::sync::Arc<egui::Galley> {
        wrapped(ui, &[(&b.title, theme::semibold(14.0), theme::p().text)], width, 2)
    }

    fn board_card(&self, ui: &mut Ui, rect: Rect, b: &Bookmark, place: &InCollection, actions: &mut Vec<Action>) {
        let c = theme::p();
        // The column takes what is dropped, also between its cards.
        let state = RowState { over: false, zone: None, ..self.row_state(ui, rect, b, Some(place), false) };
        let RowState { selected, hovered, being_dragged, .. } = state;
        let radius = CornerRadius::same(RADIUS);
        let note = b.is_note();
        let paper = if note { c.warning_bg } else { c.app_bg };
        let bg = match (hovered, note) {
            (true, true) => widgets::blend(paper, c.warning, 0.07),
            (true, false) => c.row_hover,
            _ => paper,
        };
        ui.painter().rect_filled(rect, radius, bg);
        let line = if selected { Stroke::new(2.0, c.accent) } else { Stroke::new(1.0, c.border) };
        ui.painter().rect_stroke(rect, radius, line, StrokeKind::Inside);

        let inside = rect.shrink(PADDING);
        let mut y = inside.top();
        if note {
            if !b.title.is_empty() {
                let title = self.note_title(ui, b, inside.width());
                let h = title.size().y;
                ui.painter().galley(Pos2::new(inside.left(), y), title, c.text);
                y += h;
            }
            if let Some(text) = &place.card {
                ui.painter().galley(Pos2::new(inside.left(), y), text.clone(), c.text);
            }
            let font = FontId::proportional(12.0);
            let caption = widgets::truncated(ui, &self.note_card_caption(b), font, c.warning, inside.width() - 62.0);
            let at = Pos2::new(inside.left(), inside.bottom() - 9.0 - caption.size().y / 2.0);
            ui.painter().galley(at, caption, c.warning);
        } else {
            self.paint_tile(ui, Rect::from_min_size(inside.min, Vec2::splat(TILE)), b);
            let left = inside.left() + TILE + 9.0;
            if let Some(title) = &place.card {
                ui.painter().galley(Pos2::new(left, y - 1.0), title.clone(), c.text);
                y += title.size().y;
            }
            let font = FontId::proportional(12.0);
            let second = widgets::truncated(ui, &self.second_line(b, None), font, c.text_3, inside.right() - left);
            ui.painter().galley(Pos2::new(left, y), second, c.text_3);
            y = (y + 18.0).max(inside.top() + TILE);
            if let Some(comment) = &place.comment {
                ui.painter().galley(Pos2::new(inside.left(), y + 6.0), comment.clone(), c.text_2);
            }
            let mut pills = status_pills(b);
            pills.extend(self.tag_pills(b));
            let row = inside.with_min_y(inside.bottom() - 22.0);
            self.paint_pills(ui, row, pills);
        }
        if being_dragged {
            ui.painter().rect_filled(rect, radius, c.sidebar_bg.gamma_multiply(0.6));
        }

        let mut clicked = None;
        // As in the list, a note always shows the ways to remove it.
        let always = |icon: Icon| note && matches!(icon, Icon::Cross | Icon::Trash);
        let buttons: Vec<_> = row_buttons(b, true).into_iter().filter(|(i, _)| hovered || always(*i)).collect();
        if !egui::DragAndDrop::has_any_payload(ui.ctx()) && !buttons.is_empty() {
            let size = Vec2::new(30.0 * buttons.len() as f32 + 4.0, 32.0);
            // Over the badges, not the title.
            let plate = Rect::from_min_size(rect.max - size - Vec2::new(5.0, 4.0), size);
            ui.painter().rect_filled(plate, CornerRadius::same(8), bg);
            for (i, (icon, tip)) in buttons.into_iter().enumerate() {
                let center = Pos2::new(plate.right() - 17.0 - 30.0 * i as f32, plate.center().y);
                if widgets::row_button(ui, center, state.resp.id.with(tip), icon, tip, !hovered) {
                    clicked = Some(icon);
                }
            }
        }
        self.row_actions(ui, state, b, Some(place), clicked, true, actions);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(what: &[i64]) -> Vec<CollectionItem> {
        // 0 is a heading.
        what.iter().map(|n| CollectionItem { bookmark: (*n > 0).then_some(*n), text: String::new() }).collect()
    }

    #[test]
    fn headings_make_columns() {
        let ids = |c: &Column| c.cards.iter().map(|(_, b)| *b).collect::<Vec<_>>();
        let c = columns(&items(&[1, 0, 2, 3, 0]), |b| b != 3);
        assert_eq!(
            c.iter().map(|c| (c.heading, c.start, c.end)).collect::<Vec<_>>(),
            [(None, 0, 1), (Some(1), 1, 4), (Some(4), 4, 5)]
        );
        assert_eq!((ids(&c[0]), ids(&c[1]), ids(&c[2])), (vec![1], vec![2], vec![]));
        assert_eq!(columns(&items(&[0, 1]), |_| true).len(), 1, "nothing without a heading");
        assert_eq!(columns(&items(&[1, 2]), |_| true).len(), 1);
    }

    #[test]
    fn columns_move_whole() {
        let mut list = items(&[9, 0, 1, 2, 0, 3, 0]);
        for (item, name) in list.iter_mut().filter(|i| i.bookmark.is_none()).zip(["a", "b", "c"]) {
            item.text = name.into();
        }
        let moved = |from, at| {
            let mut l = list.clone();
            move_column(&mut l, from, at);
            l.iter().map(|i| i.bookmark.map_or(i.text.clone(), |b| b.to_string())).collect::<String>()
        };
        assert_eq!(moved(1, 7), "9b3ca12");
        assert_eq!(moved(1, 6), "9b3a12c");
        assert_eq!(moved(4, 1), "9b3a12c");
        assert_eq!(moved(6, 0), "9ca12b3", "not above what has no heading");
        for (from, at) in [(1, 1), (1, 4), (2, 7), (99, 0)] {
            assert_eq!(moved(from, at), "9a12b3c");
        }
    }

    #[test]
    fn keys_move_between_columns() {
        let card = |x: f32, y: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(90.0, 40.0));
        let places = [card(0.0, 0.0), card(0.0, 50.0), card(0.0, 100.0), card(200.0, 0.0), card(200.0, 90.0)];
        let go = |from, step| beside(&places, from, step, 80.0);
        assert_eq!((go(0, Step::Up), go(0, Step::Down), go(2, Step::Down), go(3, Step::Up)), (0, 1, 2, 3));
        assert_eq!((go(2, Step::Right), go(1, Step::Left), go(4, Step::Left), go(4, Step::Right)), (4, 1, 2, 4));
        assert_eq!((go(0, Step::PageDown), go(2, Step::PageUp), go(3, Step::PageUp)), (2, 0, 3));
    }
}
