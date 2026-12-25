//! The Trash view: deleted folders and bookmarks, with Restore and Delete forever.

use chrono::TimeZone;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Ui, Vec2,
};

use super::collections_ui::CollectionAction;
use super::{Action, BookmarkApp, DeleteTarget, ROW_GAP, ROW_HEIGHT, count_items, label_of};
use crate::db;
use crate::theme;
use crate::widgets::{self, Icon};

/// "Dec 19, 00:31" (or "Dec 19, 2025, 14:02" for another year), in local time.
fn when(ms: Option<i64>) -> String {
    let Some(t) = ms.and_then(|ms| chrono::Local.timestamp_millis_opt(ms).single()) else { return String::new() };
    let this_year = chrono::Local::now().format("%Y").to_string() == t.format("%Y").to_string();
    if this_year { t.format("%b %-d, %H:%M").to_string() } else { t.format("%b %-d, %Y, %H:%M").to_string() }
}

enum Item {
    Folder(db::Id),
    Bookmark(db::Id),
    Collection(db::Id),
}

impl BookmarkApp {
    /// "3 bookmarks and 1 note", "2 folders", "1 collection": what there is of each.
    pub(super) fn trash_contents(&self) -> Vec<String> {
        let mut parts = Vec::new();
        if !self.lib.trash_bookmarks.is_empty() {
            parts.push(label_of(self.lib.trash_bookmarks.iter()));
        }
        for (n, one) in
            [(self.lib.trash_top_folders().len(), "folder"), (self.lib.trash_collections.len(), "collection")]
        {
            match n {
                0 => {}
                1 => parts.push(format!("1 {one}")),
                n => parts.push(format!("{n} {one}s")),
            }
        }
        parts
    }

    pub(super) fn trash_summary(&self) -> String {
        let parts = self.trash_contents();
        if parts.is_empty() {
            return "Empty".into();
        }
        format!("{}  ·  Deleted items stay here until you empty the Trash.", parts.join(", "))
    }

    pub(super) fn trash_list(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let folders = self.lib.trash_top_folders();
        let bookmarks = self.lib.trash_loose_bookmarks();
        let collections = &self.lib.trash_collections;
        if folders.is_empty() && bookmarks.is_empty() && collections.is_empty() {
            ui.add_space(60.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("The Trash is empty").font(theme::semibold(16.0)).color(theme::p().text));
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Deleted bookmarks, notes, folders and collections appear here, so you can bring them back.",
                    )
                    .size(13.0)
                    .color(theme::p().text_2),
                );
            });
            return;
        }
        // Only the rows in view are drawn, however full the Trash is.
        ScrollArea::vertical().id_salt("trash").auto_shrink([false, false]).show_viewport(ui, |ui, viewport| {
            let step = ROW_HEIGHT + ROW_GAP;
            let total = folders.len() + collections.len() + bookmarks.len();
            ui.set_height(total as f32 * step + 16.0);
            let origin = ui.max_rect().min;
            let width = ui.available_width();
            let first = (viewport.min.y / step).max(0.0) as usize;
            let last = ((viewport.max.y / step).max(0.0) as usize + 1).min(total);
            for i in first..last {
                let rect = Rect::from_min_size(origin + Vec2::new(0.0, i as f32 * step), Vec2::new(width, ROW_HEIGHT));
                if let Some(f) = folders.get(i) {
                    let inside = self.lib.trash_folder_items(f.id);
                    let mut detail = "Folder".to_string();
                    if !inside.is_empty() {
                        detail += &format!("  ·  {}", label_of(inside.into_iter()));
                    }
                    if let Some(parent) = f.parent_id.filter(|p| self.lib.folder_any(*p).is_some()) {
                        detail += &format!("  ·  was in {}", self.lib.folder_path(parent));
                    }
                    detail += &format!("  ·  deleted {}", when(f.deleted_at));
                    trash_row(ui, rect, Item::Folder(f.id), &f.name, &detail, Err(Icon::Folder), actions);
                    continue;
                }
                let i = i - folders.len();
                if let Some(c) = collections.get(i) {
                    let notes = self.lib.in_collection(c).filter(|b| b.is_note()).count();
                    let detail = format!(
                        "Collection  ·  {}  ·  deleted {}",
                        count_items(self.lib.in_collection(c).count() - notes, notes),
                        when(c.deleted_at)
                    );
                    let icon = Icon::Swatch(theme::tag_colors(c.color).1.gamma_multiply(0.6));
                    trash_row(ui, rect, Item::Collection(c.id), &c.name, &detail, Err(icon), actions);
                    continue;
                }
                let b = bookmarks[i - collections.len()];
                let domain = b.domain();
                let mut detail = if b.is_note() { "Note".to_string() } else { domain.clone() };
                if let Some(folder) = b.folder_id.filter(|f| self.lib.folder_any(*f).is_some()) {
                    detail += &format!("  ·  was in {}", self.lib.folder_path(folder));
                }
                detail += &format!("  ·  deleted {}", when(b.deleted_at));
                let tile = theme::domain_colors(&domain);
                let letter = domain.chars().next().unwrap_or('?');
                let tile = if b.is_note() { Err(Icon::Note) } else { Ok((letter, tile)) };
                let tip = if b.is_note() { super::collections_ui::beginning(&b.notes, 700) } else { b.url.clone() };
                trash_row(ui, rect, Item::Bookmark(b.id), b.name(), &detail, tile, actions)
                    .on_hover_text_at_pointer(tip);
            }
        });
    }
}

/// One row in the Trash. `tile` is (letter, colours) for bookmarks, and an icon for the rest.
fn trash_row(
    ui: &mut Ui,
    rect: Rect,
    item: Item,
    title: &str,
    detail: &str,
    tile: Result<(char, (Color32, Color32)), Icon>,
    actions: &mut Vec<Action>,
) -> egui::Response {
    let id = match item {
        Item::Folder(id) => egui::Id::unique(("trash_folder", id)),
        Item::Bookmark(id) => egui::Id::unique(("trash_bookmark", id)),
        Item::Collection(id) => egui::Id::unique(("trash_collection", id)),
    };
    let resp = ui.interact(rect, id, Sense::click());
    // contains_pointer, not hovered: the row stops counting as "hovered" while a button
    // inside it has the mouse, which would make the buttons disappear under the pointer.
    let hovered = resp.contains_pointer() || resp.context_menu_opened();
    if hovered {
        ui.painter().rect_filled(rect, CornerRadius::same(10), theme::p().row_hover);
    }

    // Faded tile, to show the item is deleted.
    let tile_rect = Rect::from_min_size(Pos2::new(rect.left() + 12.0, rect.center().y - 17.0), Vec2::splat(34.0));
    match tile {
        Ok((letter, (bg, fg))) => {
            widgets::paint_letter_tile(ui, tile_rect, letter, bg.gamma_multiply(0.55), fg.gamma_multiply(0.6))
        }
        Err(icon) => {
            ui.painter().rect_filled(tile_rect, CornerRadius::same(8), theme::p().field_bg);
            widgets::paint_icon(ui.painter(), tile_rect.center(), icon, theme::p().text_2);
        }
    }

    // Buttons on the right, shown on hover.
    let mut right = rect.right() - 10.0;
    let mut restore = false;
    let mut forever = false;
    if hovered {
        let fg = widgets::text_galley(ui, "Delete forever", FontId::proportional(13.0), theme::p().danger);
        let fr = Rect::from_min_size(
            Pos2::new(right - fg.size().x - 20.0, rect.center().y - 14.0),
            Vec2::new(fg.size().x + 20.0, 28.0),
        );
        let fresp = ui.interact(fr, resp.id.with("forever"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        if fresp.hovered() {
            ui.painter().rect_filled(fr, CornerRadius::same(6), theme::p().danger_bg);
        }
        ui.painter().galley(fr.center() - fg.size() / 2.0, fg, theme::p().danger);
        forever = fresp.clicked();
        right = fr.left() - 6.0;

        let rg = widgets::text_galley(ui, "Restore", theme::semibold(13.0), theme::p().accent_text);
        let rr = Rect::from_min_size(
            Pos2::new(right - rg.size().x - 38.0, rect.center().y - 14.0),
            Vec2::new(rg.size().x + 38.0, 28.0),
        );
        let rresp = ui.interact(rr, resp.id.with("restore"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let rbg = if rresp.hovered() {
            widgets::blend(theme::p().accent_bg, theme::p().accent, 0.12)
        } else {
            theme::p().accent_bg
        };
        ui.painter().rect_filled(rr, CornerRadius::same(6), rbg);
        widgets::paint_icon(
            ui.painter(),
            Pos2::new(rr.left() + 17.0, rr.center().y),
            Icon::Restore,
            theme::p().accent_text,
        );
        ui.painter().galley(Pos2::new(rr.left() + 30.0, rr.center().y - rg.size().y / 2.0), rg, theme::p().accent_text);
        restore = rresp.clicked();
        right = rr.left() - 8.0;
    }

    let text_left = tile_rect.right() + 14.0;
    let w = right - text_left;
    let t = widgets::truncated(ui, title, FontId::proportional(14.5), theme::p().text_2, w);
    let d = widgets::truncated(ui, detail, FontId::proportional(12.5), theme::p().text_3, w);
    let th = t.size().y;
    let top = rect.center().y - (th + 2.0 + d.size().y) / 2.0;
    ui.painter().galley(Pos2::new(text_left, top), t, theme::p().text_2);
    ui.painter().galley(Pos2::new(text_left, top + th + 2.0), d, theme::p().text_3);

    let (restore_action, forever_target) = match item {
        Item::Folder(id) => (Action::RestoreFolder(id), DeleteTarget::FolderForever(id)),
        Item::Bookmark(id) => (Action::RestoreBookmark(id), DeleteTarget::BookmarkForever(id)),
        Item::Collection(id) => {
            (Action::Collection(CollectionAction::Restore(id)), DeleteTarget::CollectionForever(id))
        }
    };
    let mut menu_restore = false;
    let mut menu_forever = false;
    resp.context_menu(|ui| {
        ui.set_min_width(170.0);
        menu_restore = ui.button("Restore").clicked();
        ui.separator();
        menu_forever = ui.button(RichText::new("Delete forever…").color(theme::p().danger)).clicked();
    });
    if restore || menu_restore || resp.double_clicked() {
        actions.push(restore_action);
    } else if forever || menu_forever {
        actions.push(Action::AskDeleteForever(forever_target));
    }
    resp
}
