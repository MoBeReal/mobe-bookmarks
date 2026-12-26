//! At the top of a collection: saved things that seem to belong in it.

use std::collections::HashMap;
use std::rc::Rc;

use eframe::egui::{
    self, Align, CornerRadius, CursorIcon, FontId, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Ui,
    Vec2,
};

use super::{Action, BookmarkApp, CollectionAction, short};
use crate::db::{Bookmark, Id};
use crate::suggest::{MAX_FOR_COLLECTION, Suggester, Suggestion, Why};
use crate::{theme, widgets};

const ROW: f32 = 44.0;
/// How many are in view at once; the others are a scroll away. Half of one shows that there are more.
const IN_VIEW: f32 = 3.5;

/// Suggestions for the library as it is at `revision`.
pub(super) struct SuggestionCache {
    revision: u64,
    engine: Suggester,
    for_collection: HashMap<Id, Rc<Vec<Suggestion>>>,
    collection_for: HashMap<Id, Option<Id>>,
}

impl BookmarkApp {
    fn with_suggestions<T>(&self, f: impl FnOnce(&mut SuggestionCache) -> T) -> T {
        let mut cache = self.suggestions.borrow_mut();
        if cache.as_ref().is_none_or(|c| c.revision != self.revision) {
            *cache = None;
        }
        f(cache.get_or_insert_with(|| SuggestionCache {
            revision: self.revision,
            engine: Suggester::new(&self.lib),
            for_collection: HashMap::new(),
            collection_for: HashMap::new(),
        }))
    }

    pub(super) fn suggestions_for(&self, collection: Id) -> Rc<Vec<Suggestion>> {
        self.with_suggestions(|c| {
            let engine = &c.engine;
            let made = c.for_collection.entry(collection);
            made.or_insert_with(|| Rc::new(engine.for_collection(collection))).clone()
        })
    }

    /// The collection that this seems to belong in most.
    pub(super) fn collection_for(&self, id: Id) -> Option<Id> {
        self.with_suggestions(|c| *c.collection_for.entry(id).or_insert_with(|| c.engine.collection_for(id)))
    }

    fn reason(&self, why: &[Why]) -> String {
        // "Tagged japan" says it already.
        let tagged = |word: &str| {
            let mut tags = why.iter().filter_map(|w| if let Why::Tag(id) = w { self.lib.tag(*id) } else { None });
            tags.any(|t| t.name.to_lowercase() == word)
        };
        let said = why.iter().filter_map(|w| match w {
            Why::Tag(id) => self.lib.tag(*id).map(|t| format!("tagged {}", t.name)),
            Why::Site(site) => Some(format!("from {site}")),
            Why::Word(word) if tagged(word) => None,
            Why::Word(word) => Some(format!("about \u{201C}{word}\u{201D}")),
            Why::Connected => Some("connected to something here".into()),
        });
        let text = said.take(3).collect::<Vec<_>>().join(", ");
        // With a capital, as it starts the line.
        let mut chars = text.chars();
        chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
    }

    /// Draws nothing if there is nothing to suggest.
    pub(super) fn suggestions_panel(&mut self, ui: &mut Ui, collection: Id, actions: &mut Vec<Action>) {
        let list = self.suggestions_for(collection);
        if list.is_empty() {
            return;
        }
        let c = theme::p();
        let open = self.show_suggestions;
        let margin = Margin { left: 14, right: 8, top: 6, bottom: if open { 8 } else { 6 } };
        Frame::new().fill(c.field_bg).corner_radius(CornerRadius::same(10)).inner_margin(margin).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Suggestions").font(theme::semibold(13.5)).color(c.text));
                let n = list.len();
                let what = match n {
                    1 => "1 saved item seems to belong here".to_string(),
                    // There may be more of them.
                    MAX_FOR_COLLECTION => format!("The {n} best matches, with more to follow"),
                    _ => format!("{n} saved items seem to belong here"),
                };
                ui.label(RichText::new(what).size(13.0).color(c.text_2));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let text = RichText::new(if open { "Hide" } else { "Show" }).size(13.0).color(c.accent_text);
                    let button = ui.add(egui::Button::new(text).frame(false)).on_hover_cursor(CursorIcon::PointingHand);
                    if button.clicked() {
                        self.show_suggestions = !open;
                        let _ = self.db.set_setting("suggestions", if open { "off" } else { "on" });
                    }
                });
            });
            if !open {
                return;
            }
            ui.add_space(2.0);
            let height = ROW * IN_VIEW.min(list.len() as f32);
            ScrollArea::vertical().id_salt(("suggestions", collection)).max_height(height).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for s in list.iter() {
                    if let Some(b) = self.lib.bookmark(s.id) {
                        self.suggestion_row(ui, collection, b, &self.reason(&s.why), actions);
                    }
                }
            });
        });
        ui.add_space(10.0);
    }

    fn suggestion_row(&self, ui: &mut Ui, collection: Id, b: &Bookmark, reason: &str, actions: &mut Vec<Action>) {
        let c = theme::p();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
        let id = egui::Id::unique(("suggestion", collection, b.id));
        // Up to the scroll bar.
        let rect = rect.with_max_x(rect.right() - 10.0);
        let resp = ui.interact(rect, id, Sense::click());
        let tip = if b.is_note() { super::collections_ui::beginning(&b.notes, 700) } else { b.url.clone() };
        let resp = resp.on_hover_text_at_pointer(tip).on_hover_cursor(CursorIcon::PointingHand);
        let mid = rect.center().y;
        self.paint_tile(ui, Rect::from_center_size(Pos2::new(rect.left() + 17.0, mid), Vec2::splat(32.0)), b);

        let mut right = rect.right();
        let cross = Pos2::new(right - 14.0, mid);
        if widgets::row_button(
            ui,
            cross,
            id.with("no"),
            widgets::Icon::Cross,
            "Don\u{2019}t suggest it here again",
            true,
        ) {
            actions.push(Action::Collection(CollectionAction::Decline(collection, b.id)));
        }
        right -= 34.0;
        let add = Rect::from_min_max(Pos2::new(right - 58.0, mid - 14.0), Pos2::new(right, mid + 14.0));
        let button = ui.interact(add, id.with("add"), Sense::click()).on_hover_text("Put it in this collection");
        let fill = if button.hovered() { widgets::blend(c.accent_bg, c.accent, 0.15) } else { c.accent_bg };
        ui.painter().rect_filled(add, CornerRadius::same(7), fill);
        let g = widgets::text_galley(ui, "+  Add", FontId::proportional(13.0), c.accent_text);
        ui.painter().galley(add.center() - g.size() / 2.0, g, c.accent_text);
        if button.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            actions.push(Action::Collection(CollectionAction::Add(collection, vec![b.id])));
        }
        right -= 70.0;

        let left = rect.left() + 46.0;
        let title = widgets::truncated(ui, b.name(), FontId::proportional(14.0), c.text, right - left);
        let why = widgets::truncated(ui, reason, FontId::proportional(12.0), c.text_2, right - left);
        let top = mid - (title.size().y + why.size().y) / 2.0;
        let below = top + title.size().y;
        ui.painter().galley(Pos2::new(left, top), title, c.text);
        ui.painter().galley(Pos2::new(left, below), why, c.text_2);
        if resp.clicked() {
            actions.push(Action::Open(b.id));
        }
    }

    pub(super) fn decline_suggestion(&mut self, collection: Id, id: Id) {
        let name = self.lib.bookmark(id).map(|b| short(b.name())).unwrap_or_default();
        if self.change(|db| db.decline_suggestion(collection, id)).is_some() {
            self.notify_done(format!("\u{201C}{name}\u{201D} won\u{2019}t be suggested here again"));
        }
    }
}
