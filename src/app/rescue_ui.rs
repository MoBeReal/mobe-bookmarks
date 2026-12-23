//! "Find saved copies": looks for dead pages in the Wayback Machine and switches the bookmarks
//! to the copies found.

use std::time::Duration;

use eframe::egui::{Align, CursorIcon, FontId, Layout, RichText, ScrollArea, Ui};

use super::{BookmarkApp, count_label};
use crate::db::Id;
use crate::wayback::{self, Finder, Found, Wanted};
use crate::{theme, widgets};

struct Item {
    id: Id,
    title: String,
    url: String,
    /// None while still looking.
    found: Option<Found>,
    chosen: bool,
}

pub(super) struct RescueState {
    items: Vec<Item>,
    finder: Finder,
}

impl RescueState {
    pub(super) fn start(app: &BookmarkApp, ids: &[Id]) -> Option<Self> {
        let pages: Vec<_> =
            ids.iter().filter_map(|id| app.lib.bookmark(*id)).filter(|b| !wayback::is_archived(&b.url)).collect();
        if pages.is_empty() {
            return None;
        }
        let wanted = pages.iter().map(|b| Wanted { id: b.id, url: b.url.clone(), added_at: b.added_at }).collect();
        let items = pages
            .iter()
            .map(|b| Item { id: b.id, title: b.title.clone(), url: b.url.clone(), found: None, chosen: false })
            .collect();
        Some(RescueState { items, finder: Finder::start(wanted) })
    }
}

impl BookmarkApp {
    /// Returns true when the dialog should close.
    pub(super) fn rescue_dialog(&mut self, ui: &mut Ui, st: &mut RescueState) -> bool {
        for (id, found) in st.finder.poll() {
            if let Some(item) = st.items.iter_mut().find(|i| i.id == id) {
                item.chosen = matches!(found, Ok(Some(_)));
                item.found = Some(found);
            }
        }
        let looking = st.items.iter().filter(|i| i.found.is_none()).count();
        if looking > 0 {
            ui.ctx().request_repaint_after(Duration::from_millis(200));
        }

        ui.set_width(560.0);
        let c = theme::p();
        ui.label(RichText::new("Rescue from the Wayback Machine").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "The Internet Archive keeps copies of many web pages. These are the ones closest to the day you \
                 saved each bookmark.",
            )
            .size(13.0)
            .color(c.text_2),
        );
        ui.add_space(10.0);

        let max_h = (ui.ctx().content_rect().height() - 300.0).clamp(120.0, 420.0);
        ScrollArea::vertical().id_salt("rescue").max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            for item in &mut st.items {
                let copy = item.found.as_ref().and_then(|f| f.as_ref().ok()).and_then(|f| f.as_ref());
                ui.horizontal(|ui| {
                    if copy.is_some() {
                        widgets::checkbox(ui, &mut item.chosen, "");
                    } else {
                        ui.add_space(26.0 + ui.spacing().item_spacing.x);
                    }
                    ui.vertical(|ui| {
                        let title = widgets::truncated(ui, &item.title, FontId::proportional(14.0), c.text, 470.0);
                        ui.label(title).on_hover_text(&item.url);
                        ui.horizontal(|ui| match (&item.found, copy) {
                            (None, _) => {
                                ui.label(RichText::new("Looking…").size(12.5).color(c.text_3));
                            }
                            (Some(Err(e)), _) => {
                                ui.label(RichText::new(e).size(12.5).color(c.danger));
                            }
                            (_, Some(s)) => {
                                ui.label(
                                    RichText::new(format!("Copy from {}", s.date_text())).size(12.5).color(c.success),
                                );
                                let look = eframe::egui::Button::new(
                                    RichText::new("Look at it").size(12.5).color(c.accent_text),
                                )
                                .frame(false);
                                if ui.add(look).on_hover_cursor(CursorIcon::PointingHand).clicked()
                                    && let Err(e) = webbrowser::open(&s.url)
                                {
                                    self.notify_error(format!("Could not open the browser: {e}"));
                                }
                            }
                            _ => {
                                ui.label(RichText::new("No copy found").size(12.5).color(c.text_3));
                            }
                        });
                    });
                });
                ui.add_space(4.0);
            }
        });

        ui.add_space(8.0);
        let found = st.items.iter().filter(|i| matches!(i.found, Some(Ok(Some(_))))).count();
        let mut status = if looking > 0 {
            format!("Looking for {looking} more…")
        } else if found == 0 {
            "Nothing to rescue this time.".into()
        } else {
            "The original address is remembered: right-click a bookmark to go back to it.".to_string()
        };
        if looking > 0 && found > 0 {
            status += &format!("  {found} found so far");
        }
        ui.label(RichText::new(status).size(12.5).color(c.text_3));
        ui.add_space(12.0);

        let chosen: Vec<(Id, String, String)> = st
            .items
            .iter()
            .filter(|i| i.chosen)
            .filter_map(|i| match &i.found {
                Some(Ok(Some(s))) => {
                    Some((i.id, s.url.clone(), format!("Wayback Machine copy from {}", s.date_text())))
                }
                _ => None,
            })
            .collect();
        let mut close = false;
        let mut switch = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !chosen.is_empty() {
                let label =
                    if chosen.len() == 1 { "Use this copy".into() } else { format!("Use {} copies", chosen.len()) };
                switch = widgets::primary_button(ui, &label).clicked();
            }
            close = widgets::ghost_button(ui, "Close").clicked();
        });
        if switch {
            let r = self.db.use_archived(&chosen);
            if let Some(n) = self.write(r) {
                self.notify(format!(
                    "{} switched to the archived {}",
                    count_label(n),
                    if n == 1 { "copy" } else { "copies" }
                ));
                return true;
            }
        }
        close
    }
}
