//! Running the link checker from the app: starting, progress bar, saving results.

use eframe::egui::{self, Align, CornerRadius, Layout, Rect, RichText, Sense, Ui, Vec2};

use super::{Action, BookmarkApp};
use crate::db::Id;
use crate::linkcheck::Checker;
use crate::theme;
use crate::widgets;

impl BookmarkApp {
    pub(super) fn start_check(&mut self, ids: Vec<Id>) {
        if self.checker.is_some() {
            return;
        }
        let links: Vec<(Id, String)> =
            ids.iter().filter_map(|id| self.lib.bookmark(*id)).map(|b| (b.id, b.url.clone())).collect();
        if links.is_empty() {
            return;
        }
        self.check_pending.clear();
        self.checker = Some(Checker::start(links));
    }

    /// Collects results from the background check and saves them a few times a second.
    pub(super) fn poll_checker(&mut self, ctx: &egui::Context) {
        let Some(checker) = &mut self.checker else { return };
        let results = checker.poll();
        let finished = checker.finished();
        self.check_pending.extend(results);
        let now = ctx.input(|i| i.time);
        if !self.check_pending.is_empty() && (finished || now - self.check_saved_at > 0.5) {
            let batch = std::mem::take(&mut self.check_pending);
            let r = self.db.save_link_results(&batch);
            self.write(r);
            self.check_saved_at = now;
        }
        if finished {
            let c = self.checker.take().unwrap();
            let msg = if c.stopped() {
                format!("Link check stopped  ·  {} of {} checked", c.done, c.total)
            } else if c.broken + c.moved + c.uncertain == 0 {
                if c.total == 1 { "The link works".to_string() } else { format!("All {} links work", c.total) }
            } else {
                let mut parts = Vec::new();
                if c.broken > 0 {
                    parts.push(format!("{} broken", c.broken));
                }
                if c.moved > 0 {
                    parts.push(format!("{} moved", c.moved));
                }
                if c.uncertain > 0 {
                    parts.push(format!("{} uncertain", c.uncertain));
                }
                format!("Link check finished  ·  {}  ·  see Link problems", parts.join(", "))
            };
            self.notify(msg);
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(150));
        }
    }

    /// Progress bar shown above the list while links are being checked.
    pub(super) fn check_progress(&self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let Some(c) = &self.checker else { return };
        egui::Frame::new()
            .fill(theme::p().accent_bg)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let problems = c.broken + c.moved + c.uncertain;
                    let mut text = if c.stopped() {
                        "Stopping…".to_string()
                    } else {
                        format!("Checking links  ·  {} of {}", c.done, c.total)
                    };
                    if problems > 0 {
                        text += &format!(
                            "  ·  {} found so far",
                            if problems == 1 { "1 problem".to_string() } else { format!("{problems} problems") }
                        );
                    }
                    ui.label(RichText::new(text).size(13.5).color(theme::p().accent_text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !c.stopped() && widgets::ghost_button(ui, "Stop").clicked() {
                            actions.push(Action::StopCheck);
                        }
                        ui.add_space(8.0);
                        // The bar itself.
                        let w = ui.available_width().clamp(80.0, 320.0);
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), Sense::hover());
                        ui.painter().rect_filled(rect, CornerRadius::same(3), theme::p().app_bg);
                        let frac = if c.total == 0 { 0.0 } else { c.done as f32 / c.total as f32 };
                        let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * frac, rect.height()));
                        ui.painter().rect_filled(fill, CornerRadius::same(3), theme::p().accent);
                    });
                });
            });
    }
}
