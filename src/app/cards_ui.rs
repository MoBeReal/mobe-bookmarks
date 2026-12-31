//! The card view: bookmarks side by side, each with its page's picture.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2,
    epaint::RectShape,
};

use super::collections_ui::{InCollection, wrapped};
use super::{Action, BookmarkApp, HEADING_HEIGHT, ListData, RowState, day_label, icons, row_buttons, status_pills};
use crate::db::{Bookmark, CollectionItem, Id};
use crate::pictures::{self, Finder};
use crate::theme;
use crate::widgets::{self, Icon};

const GAP: f32 = 14.0;
/// As many cards go side by side as fit at this width; then they share what is left over.
const MIN_WIDTH: f32 = 212.0;
const PADDING: f32 = 12.0;
/// Kept free on the right for the scroll bar.
const BAR: f32 = 8.0;
/// Below the picture: two lines of title, one about the page, and the badges.
const TEXT_HEIGHT: f32 = 104.0;
const RADIUS: u8 = 12;
/// Comments longer than this are cut short.
const COMMENT_LINES: usize = 4;
/// Pictures kept ready to draw; those not seen for the longest time go first.
const MAX_READY: usize = 240;

// ---- pictures -----------------------------------------------------------------

enum Slot {
    Waiting,
    /// The page has no picture, or it can't be reached now.
    None,
    Ready {
        texture: TextureHandle,
        /// The frame it was last drawn in.
        seen: u64,
    },
}

/// The pictures of pages, by address.
pub(super) struct PictureCache {
    dir: PathBuf,
    slots: HashMap<String, Slot>,
    finder: Option<Finder>,
    frame: u64,
}

impl PictureCache {
    pub(super) fn new(dir: PathBuf) -> Self {
        PictureCache { dir, slots: HashMap::new(), finder: None, frame: 0 }
    }

    /// The picture of a page, if it is there. Looks for it in the background if not.
    fn texture(&mut self, url: &str) -> Option<TextureHandle> {
        match self.slots.get_mut(url) {
            Some(Slot::Ready { texture, seen }) => {
                *seen = self.frame;
                Some(texture.clone())
            }
            Some(_) => None,
            None => {
                self.finder.get_or_insert_with(|| Finder::new(self.dir.clone())).ask(url);
                self.slots.insert(url.to_string(), Slot::Waiting);
                None
            }
        }
    }

    /// Forgets a page's picture, so that it is looked for again.
    pub(super) fn forget(&mut self, url: &str) {
        if !matches!(self.slots.get(url), Some(Slot::Waiting)) {
            pictures::forget(&self.dir, url);
            self.slots.remove(url);
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        self.frame += 1;
        let Some(finder) = &mut self.finder else { return };
        for (url, picture) in finder.poll() {
            let slot = match picture {
                Some(p) => {
                    let pixels = egui::ColorImage::from_rgba_unmultiplied(p.size, &p.rgba);
                    let texture = ctx.load_texture("page picture", pixels, egui::TextureOptions::LINEAR);
                    Slot::Ready { texture, seen: self.frame }
                }
                None => Slot::None,
            };
            self.slots.insert(url, slot);
        }
        if finder.waiting > 0 {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
        let mut seen: Vec<u64> = self
            .slots
            .values()
            .filter_map(|s| if let Slot::Ready { seen, .. } = s { Some(*seen) } else { None })
            .collect();
        if seen.len() > MAX_READY {
            // They are still in the folder, for the next time.
            seen.sort_unstable();
            let oldest = seen[seen.len() - MAX_READY];
            let now = self.frame;
            self.slots.retain(|_, s| !matches!(s, Slot::Ready { seen, .. } if *seen < oldest && *seen + 1 < now));
        }
    }
}

// ---- where the cards go ---------------------------------------------------------

/// How many cards go side by side, and how wide they are.
fn columns(width: f32) -> (usize, f32) {
    let n = (((width + GAP) / (MIN_WIDTH + GAP)) as usize).max(1);
    (n, (width - GAP * (n - 1) as f32) / n as f32)
}

fn picture_height(card_width: f32) -> f32 {
    (card_width * 9.0 / 16.0).round()
}

enum Cell {
    /// Something as wide as the list, this high.
    Wide(f32),
    /// A card, with this much more than usual to show.
    Card(f32),
    /// The next card starts a new row.
    Break,
}

/// The place of each cell, and the height of them all. Cards in a row are equally high.
fn arrange(width: f32, cells: &[Cell]) -> (Vec<Rect>, f32) {
    let (n, card) = columns(width);
    let usual = picture_height(card) + TEXT_HEIGHT;
    let mut places: Vec<Rect> = Vec::with_capacity(cells.len());
    let mut y = 0.0;
    // Of the row being filled: its first cell, how many cards it has, and its height.
    let (mut first, mut filled, mut height) = (0, 0, 0.0_f32);
    let end_row = |places: &mut Vec<Rect>, first: usize, filled: &mut usize, height: &mut f32, y: &mut f32| {
        if *filled > 0 {
            for place in &mut places[first..] {
                place.max.y = place.min.y + *height;
            }
            *y += *height + GAP;
            (*filled, *height) = (0, 0.0);
        }
    };
    for cell in cells {
        match cell {
            Cell::Card(more) => {
                if filled == n {
                    end_row(&mut places, first, &mut filled, &mut height, &mut y);
                }
                if filled == 0 {
                    first = places.len();
                }
                let x = filled as f32 * (card + GAP);
                places.push(Rect::from_min_size(Pos2::new(x, y), Vec2::new(card, usual)));
                height = height.max(usual + more);
                filled += 1;
            }
            Cell::Wide(h) => {
                end_row(&mut places, first, &mut filled, &mut height, &mut y);
                y += if places.is_empty() { 0.0 } else { 6.0 };
                places.push(Rect::from_min_size(Pos2::new(0.0, y), Vec2::new(width, *h)));
                y += h + 4.0;
            }
            Cell::Break => {
                end_row(&mut places, first, &mut filled, &mut height, &mut y);
                places.push(Rect::from_min_size(Pos2::new(0.0, y), Vec2::ZERO));
            }
        }
    }
    end_row(&mut places, first, &mut filled, &mut height, &mut y);
    (places, y)
}

/// The card to go to from card `from`: in the row about `down` further (at least one row away, and
/// up if it is negative), the one closest to being straight below it.
pub(super) fn beside(places: &[Rect], from: usize, down: f32) -> usize {
    let here = places[from];
    let away = |r: &Rect| if down > 0.0 { r.top() > here.top() + 1.0 } else { r.top() < here.top() - 1.0 };
    let distance = |r: &Rect| (r.top() - here.top() - down).abs();
    let row = places.iter().filter(|r| away(r)).min_by(|a, b| distance(a).total_cmp(&distance(b))).map(|r| r.top());
    let Some(top) = row else { return from };
    let sideways = |r: &Rect| (r.center().x - here.center().x).abs();
    (0..places.len())
        .filter(|i| (places[*i].top() - top).abs() < 1.0)
        .min_by(|a, b| sideways(&places[*a]).total_cmp(&sideways(&places[*b])))
        .unwrap_or(from)
}

impl BookmarkApp {
    pub(super) fn poll_pictures(&mut self, ctx: &egui::Context) {
        self.pictures.borrow_mut().poll(ctx);
    }

    /// At startup, in the background: pictures of pages that are no longer bookmarked go.
    pub(super) fn tidy_pictures(&self) {
        let dir = pictures::folder(self.db.path());
        let urls: Vec<String> =
            self.lib.bookmarks.iter().chain(&self.lib.trash_bookmarks).map(|b| b.url.clone()).collect();
        std::thread::spawn(move || pictures::clean(&dir, urls.iter().map(String::as_str)));
    }

    /// Rows or cards; a collection can also be a board.
    pub(super) fn layout_switch(&mut self, ui: &mut Ui) {
        let c = theme::p();
        let (collection, board) = (self.shown_collection(), self.shows_board());
        let width = if collection.is_some() { 100.0 } else { 68.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::same(8), c.field_bg);
        let choices = [
            (Icon::Rows, "Show as a list", !board && !self.cards),
            (Icon::Cards, "Show as cards, with page pictures", !board && self.cards),
            (Icon::Board, "Show as a board: each heading is a column", board),
        ];
        for (i, (icon, tip, on)) in choices.into_iter().take(if collection.is_some() { 3 } else { 2 }).enumerate() {
            let x = rect.left() + 18.0 + 32.0 * i as f32;
            let half = Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(30.0, 28.0));
            let resp = ui.interact(half, egui::Id::unique(("layout", i)), Sense::click()).on_hover_text(tip);
            if on {
                ui.painter().rect_filled(half, CornerRadius::same(6), c.accent_bg);
            } else if resp.hovered() {
                ui.painter().rect_filled(half, CornerRadius::same(6), c.hover);
            }
            widgets::paint_icon(ui.painter(), half.center(), icon, if on { c.accent_text } else { c.text_2 });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on {
                if let Some(id) = collection {
                    self.set_board(id, i == 2);
                }
                // A board is only for that collection; the rest stays as it was.
                if i < 2 {
                    self.cards = i == 1;
                    let _ = self.db.set_setting("layout", if self.cards { "cards" } else { "list" });
                }
                // Stay where the user was, if something is selected.
                self.scroll_to = self.selected.last().copied();
                self.scroll_top = self.scroll_to.is_none();
            }
        }
    }

    /// Any list but a collection.
    pub(super) fn card_list(&mut self, ui: &mut Ui, data: &ListData, actions: &mut Vec<Action>) {
        let mut cells = Vec::with_capacity(data.ids.len() + data.parts.len());
        // Which cell each part and each bookmark is.
        let (mut headings, mut cards) = (Vec::new(), Vec::with_capacity(data.ids.len()));
        let mut parts = data.parts.iter().peekable();
        for i in 0..data.ids.len() {
            while let Some((_, heading)) = parts.next_if(|(at, _)| *at == i) {
                match heading {
                    Some(h) => {
                        headings.push((cells.len(), *h));
                        cells.push(Cell::Wide(HEADING_HEIGHT));
                    }
                    None => cells.push(Cell::Break),
                }
            }
            cards.push(cells.len());
            cells.push(Cell::Card(0.0));
        }
        let (places, height) = arrange(ui.available_width() - BAR, &cells);
        self.card_places = cards.iter().map(|c| places[*c]).collect();
        self.card_area(ui, "cards", height, &data.ids, |app, ui, origin, in_view| {
            for (cell, h) in &headings {
                let (_, text, n) = &data.headings[*h];
                if in_view(places[*cell]) {
                    super::paint_heading(ui, origin + places[*cell].min.to_vec2() + Vec2::new(4.0, 2.0), text, *n);
                }
            }
            for (i, id) in data.ids.iter().enumerate() {
                let rect = places[cards[i]];
                if in_view(rect)
                    && let Some(b) = app.lib.bookmark(*id)
                {
                    let rect = rect.translate(origin.to_vec2());
                    app.bookmark_card(ui, rect, b, data.snippets.get(id), None, actions);
                }
            }
        });
    }

    /// Draws what is in a collection. False if there is nothing to draw.
    pub(super) fn collection_cards(&mut self, ui: &mut Ui, id: Id, actions: &mut Vec<Action>) -> bool {
        let Some(c) = self.lib.collection(id) else { return false };
        // What is in the Trash keeps its place, but isn't shown.
        let shown: Vec<(usize, CollectionItem)> = c
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.bookmark.is_none_or(|b| self.lib.bookmark(b).is_some()))
            .map(|(i, item)| (i, item.clone()))
            .collect();
        if shown.is_empty() {
            return false;
        }
        let width = ui.available_width() - BAR;
        let text_width = columns(width).1 - 2.0 * PADDING;
        let mut cells = Vec::with_capacity(shown.len());
        let mut contents = Vec::with_capacity(shown.len());
        for (index, item) in &shown {
            let mut place = InCollection { id, index: *index, comment: None, card: None };
            cells.push(if item.bookmark.is_none() {
                Cell::Wide(32.0)
            } else if item.text.is_empty() {
                Cell::Card(0.0)
            } else {
                let part = (item.text.as_str(), FontId::proportional(13.0), theme::p().text_2);
                let comment = wrapped(ui, &[part], text_width, COMMENT_LINES);
                let height = comment.size().y + 8.0;
                place.comment = Some(comment);
                Cell::Card(height)
            });
            contents.push(place);
        }
        let (places, height) = arrange(width, &cells);
        let (ids, spots) = shown.iter().zip(&places).filter_map(|((_, i), r)| Some((i.bookmark?, *r))).unzip();
        self.card_places = spots;
        let ids: Vec<Id> = ids;
        self.card_area(ui, ("collection cards", id), height, &ids, |app, ui, origin, in_view| {
            for (((_, item), place), rect) in shown.iter().zip(&contents).zip(&places) {
                if !in_view(*rect) {
                    continue;
                }
                let rect = rect.translate(origin.to_vec2());
                match item.bookmark {
                    Some(b) => {
                        if let Some(b) = app.lib.bookmark(b) {
                            app.bookmark_card(ui, rect, b, None, Some(place), actions);
                        }
                    }
                    None => app.heading_row(ui, rect, place, &item.text, actions),
                }
            }
        });
        true
    }

    /// The scrolling part; `draw` gets its top left corner and what tells whether a place is in view.
    fn card_area(
        &mut self,
        ui: &mut Ui,
        name: impl std::hash::Hash + std::fmt::Debug,
        height: f32,
        ids: &[Id],
        draw: impl FnOnce(&Self, &mut Ui, Pos2, &dyn Fn(Rect) -> bool),
    ) {
        let scroll_to = self.scroll_to.take().and_then(|id| ids.iter().position(|x| *x == id));
        let mut area = ScrollArea::vertical().id_salt(name).auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_top) {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show_viewport(ui, |ui, viewport| {
            // Room at the end, so the selection bar doesn't cover the last cards.
            ui.set_height(height + if self.shows_selection_bar() { 76.0 } else { 16.0 });
            let origin = ui.max_rect().min;
            if let Some(i) = scroll_to {
                let mut rect = self.card_places[i].translate(origin.to_vec2()).expand2(Vec2::new(0.0, 6.0));
                if i == 0 {
                    rect.min.y = origin.y; // its heading comes along
                }
                ui.scroll_to_rect(rect, None);
            }
            // Only what is in view is drawn, however much there is.
            draw(self, ui, origin, &|r| r.bottom() >= viewport.min.y && r.top() <= viewport.max.y);
        });
    }

    fn bookmark_card(
        &self,
        ui: &mut Ui,
        rect: Rect,
        b: &Bookmark,
        snippet: Option<&String>,
        place: Option<&InCollection>,
        actions: &mut Vec<Action>,
    ) {
        let c = theme::p();
        let state = self.row_state(ui, rect, b, place, true);
        let RowState { selected, hovered, being_dragged, merge_hover, zone, .. } = state;
        let radius = CornerRadius::same(RADIUS);
        let note = b.is_note();
        let paper = if note { c.warning_bg } else { c.app_bg };
        let bg = match (note, hovered, merge_hover) {
            (_, _, true) => c.accent_bg,
            (true, true, _) => widgets::blend(paper, c.warning, 0.07),
            (false, true, _) => c.row_hover,
            _ => paper,
        };
        ui.painter().rect_filled(rect, radius, bg);

        let text_color = if being_dragged { c.text_3 } else { c.text };
        let inside = rect.shrink2(Vec2::new(PADDING, 0.0));
        let comment = place.and_then(|p| p.comment.as_ref());
        let comment_height = comment.map_or(0.0, |g| g.size().y + 8.0);
        // Up from the bottom: badges, and above them the comment.
        let pills_top = rect.bottom() - 10.0 - 22.0;
        if note {
            let caption =
                wrapped(ui, &[(&self.note_card_caption(b), FontId::proportional(12.0), c.warning)], inside.width(), 1);
            let caption_top = rect.bottom() - 12.0 - caption.size().y;
            let top = rect.top() + if place.is_some() { 38.0 } else { 14.0 };
            let body_bottom = caption_top - 8.0 - comment_height;
            let mut y = top;
            if !b.title.is_empty() {
                let title = wrapped(ui, &[(&b.title, theme::semibold(14.5), text_color)], inside.width(), 2);
                let h = title.size().y;
                ui.painter().galley(Pos2::new(inside.left(), y), title, text_color);
                y += h + 4.0;
            }
            let font = FontId::proportional(14.0);
            let lines = ((body_bottom - y) / (font.size * 1.4)).floor().max(1.0) as usize;
            let text = snippet.map_or(b.text_without_source(), String::as_str);
            let text = super::collections_ui::beginning(text.trim(), 1200);
            let text = wrapped(ui, &[(&text, font, text_color)], inside.width(), lines);
            ui.painter().galley(Pos2::new(inside.left(), y), text, text_color);
            if let Some(g) = comment {
                ui.painter().galley(Pos2::new(inside.left(), body_bottom + 6.0), g.clone(), c.text_2);
            }
            ui.painter().galley(Pos2::new(inside.left(), caption_top), caption, c.warning);
        } else {
            let picture = rect.with_max_y(rect.top() + picture_height(rect.width()));
            let top = CornerRadius { nw: RADIUS, ne: RADIUS, sw: 0, se: 0 };
            self.paint_picture(ui, picture, b, top);
            let mut y = picture.bottom() + 9.0;
            let title = wrapped(ui, &[(b.name(), theme::semibold(14.0), text_color)], inside.width(), 2);
            let (h, rows) = (title.size().y, title.rows.len());
            ui.painter().galley(Pos2::new(inside.left(), y), title, text_color);
            y += h + 2.0;
            // With what was searched for, if that is only in the offline copy.
            let line = snippet.cloned().unwrap_or_else(|| self.second_line(b, None));
            // A short title leaves room for a second line.
            let font = FontId::proportional(12.0);
            let line = wrapped(ui, &[(&line, font, c.text_3)], inside.width(), if rows > 1 { 1 } else { 2 });
            let h = line.size().y;
            ui.painter().galley(Pos2::new(inside.left(), y), line, c.text_3);
            if let Some(g) = comment {
                ui.painter().galley(Pos2::new(inside.left(), y + h + 6.0), g.clone(), c.text_2);
            }
            let mut pills = status_pills(b);
            pills.extend(self.tag_pills(b));
            self.paint_pills(ui, Rect::from_min_max(Pos2::new(inside.left(), pills_top), inside.max), pills);
        }

        // Edges, over the picture.
        let line = if selected || merge_hover { Stroke::new(2.0, c.accent) } else { Stroke::new(1.0, c.border) };
        ui.painter().rect_stroke(rect, radius, line, StrokeKind::Inside);
        if merge_hover {
            let text = "Drop to make a folder";
            let size = Vec2::new(widgets::pill_width(ui, text), 22.0);
            let r = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 24.0), size);
            widgets::paint_pill(ui, r, text, c.accent, Color32::WHITE, false);
        }
        if let Some(after) = zone {
            // Between two cards.
            let x = if after { rect.right() + GAP / 2.0 } else { rect.left() - GAP / 2.0 };
            let x = x.clamp(ui.clip_rect().left() + 2.0, ui.clip_rect().right() - 2.0);
            let line = [Pos2::new(x, rect.top() + 4.0), Pos2::new(x, rect.bottom() - 4.0)];
            ui.painter().line_segment(line, Stroke::new(2.5, c.accent));
            ui.painter().circle_filled(line[0], 4.0, c.accent);
        }

        let mut clicked = None;
        let active = hovered || (selected && self.selected.len() == 1);
        // As in the list, a note in a collection always shows the ways to remove it.
        let always = |icon: Icon| note && place.is_some() && matches!(icon, Icon::Cross | Icon::Trash);
        let buttons: Vec<_> =
            row_buttons(b, place.is_some()).into_iter().filter(|(icon, _)| active || always(*icon)).collect();
        if !egui::DragAndDrop::has_any_payload(ui.ctx()) && !buttons.is_empty() {
            let right = rect.right() - 8.0;
            if !note || place.is_none() {
                // So they can be seen on any picture, or over a note's first line.
                let size = Vec2::new(30.0 * buttons.len() as f32 + 4.0, 32.0);
                let plate = Rect::from_min_size(Pos2::new(right - size.x, rect.top() + 8.0), size);
                ui.painter().rect_filled(plate, CornerRadius::same(8), paper);
                ui.painter().rect_stroke(plate, CornerRadius::same(8), Stroke::new(1.0, c.border), StrokeKind::Inside);
            }
            for (i, (icon, tip)) in buttons.into_iter().enumerate() {
                let center = Pos2::new(right - 17.0 - 30.0 * i as f32, rect.top() + 24.0);
                if widgets::row_button(ui, center, state.resp.id.with(tip), icon, tip, !active) {
                    clicked = Some(icon);
                }
            }
        }
        self.row_actions(ui, state, b, place, clicked, true, actions);
    }

    /// One line below a note's text on a card.
    pub(super) fn note_card_caption(&self, b: &Bookmark) -> String {
        let mut parts = vec![day_label(b.added_at)];
        parts.extend(b.source().map(crate::db::domain_of));
        parts.extend(self.tag_pills(b).into_iter().map(|(name, ..)| name));
        parts.extend(self.connections_label(b));
        parts.join("  ·  ")
    }

    /// Badges from left to right, as many as fit.
    pub(super) fn paint_pills(&self, ui: &Ui, area: Rect, pills: Vec<(String, Color32, Color32)>) {
        let more = |n: usize| format!("+{n}");
        let mut x = area.left();
        let total = pills.len();
        for (i, (text, bg, fg)) in pills.into_iter().enumerate() {
            let left = total - i - 1;
            let room = if left > 0 { widgets::pill_width(ui, &more(left)) + 5.0 } else { 0.0 };
            let w = widgets::pill_width(ui, &text);
            let fits = x + w + room <= area.right();
            let (text, bg, fg) =
                if fits { (text, bg, fg) } else { (more(left + 1), theme::p().field_bg, theme::p().text_2) };
            let w = widgets::pill_width(ui, &text);
            widgets::paint_pill(
                ui,
                Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(w, 22.0)),
                &text,
                bg,
                fg,
                false,
            );
            if !fits {
                break;
            }
            x += w + 5.0;
        }
    }

    /// The page's picture; without one, the website's icon on its colour.
    pub(super) fn paint_picture(&self, ui: &Ui, rect: Rect, b: &Bookmark, corners: CornerRadius) {
        let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let picture = if self.show_pictures { self.pictures.borrow_mut().texture(&b.url) } else { None };
        if let Some(texture) = picture {
            let size = texture.resolution_vec2();
            let (shape, space) = (size.x / size.y, rect.width() / rect.height());
            if shape > 1.2 && size.x >= 200.0 {
                // Fills the space; what sticks out is cut off evenly.
                let shown = if shape > space { Vec2::new(space / shape, 1.0) } else { Vec2::new(1.0, shape / space) };
                let uv = Rect::from_center_size(Pos2::new(0.5, 0.5), shown);
                let filled = RectShape::filled(rect, corners, Color32::WHITE).with_texture(texture.id(), uv);
                ui.painter().add(filled);
            } else {
                // Logos, covers and portraits are shown whole, and never blown up.
                ui.painter().rect_filled(rect, corners, Color32::WHITE);
                let scale = ((rect.width() - 16.0) / size.x).min((rect.height() - 16.0) / size.y).min(1.0);
                let place = Rect::from_center_size(rect.center(), size * scale);
                ui.painter().image(texture.id(), place, whole, Color32::WHITE);
            }
            return;
        }
        let domain = b.domain();
        let (bg, fg) = theme::domain_colors(&domain);
        ui.painter().rect_filled(rect, corners, bg);
        let icon = if self.show_icons { self.icons.borrow_mut().texture(ui.ctx(), &domain) } else { None };
        match icon {
            Some(texture) => {
                let tile = Rect::from_center_size(rect.center(), Vec2::splat(44.0));
                icons::paint_icon_tile(ui.painter(), tile, &texture);
            }
            None => {
                let letter = domain.chars().next().unwrap_or('?').to_uppercase().to_string();
                let center = egui::Align2::CENTER_CENTER;
                ui.painter().text(rect.center(), center, letter, theme::semibold(34.0), fg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_fill_rows() {
        let width = 3.0 * MIN_WIDTH + 2.0 * GAP + 30.0;
        assert_eq!(columns(width).0, 3);
        assert_eq!(columns(100.0), (1, 100.0));
        let card = || Cell::Card(0.0);
        let cells = [
            Cell::Wide(20.0),
            card(),
            card(),
            card(),
            Cell::Card(50.0),
            card(),
            Cell::Wide(20.0),
            card(),
            Cell::Break,
            card(),
        ];
        let (p, height) = arrange(width, &cells);
        assert!((p[3].right() - width).abs() < 0.1, "they share the whole width");
        assert_eq!((p[1].top(), p[1].height()), (p[3].top(), p[3].height()));
        assert!(p[4].top() > p[1].bottom() && p[4].left() == 0.0);
        assert_eq!(p[5].height(), p[1].height() + 50.0, "as high as the highest in the row");
        assert!(p[6].top() > p[5].bottom() && p[7].top() > p[6].bottom());
        assert!(p[9].top() > p[7].bottom() && p[9].left() == 0.0, "a new part starts a new row");
        assert!(height >= p[9].bottom());

        // The keyboard goes to the closest card above or below: these are cards 1-5, 7 and 9.
        let cards: Vec<Rect> = [1, 2, 3, 4, 5, 7, 9].map(|i| p[i]).to_vec();
        assert_eq!(beside(&cards, 1, 1.0), 4);
        assert_eq!(beside(&cards, 2, 1.0), 4, "the row below is shorter");
        assert_eq!(beside(&cards, 4, 1.0), 5);
        assert_eq!(beside(&cards, 6, 1.0), 6, "nothing below");
        assert_eq!(beside(&cards, 4, -1.0), 1);
        assert_eq!(beside(&cards, 0, 10_000.0), 6);
    }
}
