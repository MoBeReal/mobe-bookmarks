//! Running the link checker from the app: starting, progress bar, saving results.

use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, Align, CornerRadius, Layout, Rect, RichText, Sense, Ui, Vec2};

use super::{Action, BookmarkApp};
use crate::db::{Id, LinkStatus};
use crate::linkcheck::{CheckResult, Checker};
use crate::theme;
use crate::widgets;

const DAY: i64 = 24 * 60 * 60;
const WEEK: i64 = 7 * DAY;

impl BookmarkApp {
    pub(super) fn start_check(&mut self, ids: Vec<Id>) {
        if !self.can_check() {
            return;
        }
        // The weekly check makes way; what it hasn't checked yet is still due.
        if let Some(c) = self.checker.take() {
            c.stop();
        }
        self.checking_weekly = false;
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
        // Asked before collecting: a worker may finish in between, with its last result unread.
        let finished = checker.finished();
        let mut results = checker.poll();
        if self.checking_weekly {
            self.note_newly_broken(&mut results);
        }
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
            if self.checking_weekly {
                self.checking_weekly = false;
                if !c.stopped() {
                    self.weekly_check_done();
                }
                return;
            }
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

    /// Whether a check can be started: none is running, or only the weekly one, which makes way.
    pub(super) fn can_check(&self) -> bool {
        self.checker.is_none() || self.checking_weekly
    }

    // ---- weekly check -------------------------------------------------------

    /// Starts the weekly check when it is due and the computer is online.
    pub(super) fn poll_weekly_check(&mut self, ctx: &egui::Context) {
        if !self.auto_check || self.checker.is_some() {
            return;
        }
        let time = ctx.input(|i| i.time);
        if let Some(probe) = &self.online_probe {
            match probe.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(true) => self.start_weekly_check(),
                _ => self.next_auto_check = time + 600.0, // offline: look again in 10 minutes
            }
            self.online_probe = None;
            return;
        }
        // Not in the first seconds, when the app is busy opening. Then looked at once an hour,
        // for when the app stays open for days.
        if self.next_auto_check == 0.0 {
            self.next_auto_check = time + 10.0;
        }
        if time < self.next_auto_check {
            ctx.request_repaint_after(Duration::from_secs_f64(self.next_auto_check - time));
            return;
        }
        self.next_auto_check = time + 3600.0;
        ctx.request_repaint_after(Duration::from_secs(3600));
        if (chrono::Utc::now().timestamp() - self.last_weekly()).abs() < WEEK || self.lib.bookmarks.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::linkcheck::looks_online());
            ctx.request_repaint();
        });
        self.online_probe = Some(rx);
    }

    fn last_weekly(&self) -> i64 {
        self.db.setting("auto_checked").and_then(|s| s.parse().ok()).unwrap_or(0)
    }

    pub(super) fn last_auto_check(&self) -> String {
        match chrono::DateTime::from_timestamp(self.last_weekly(), 0) {
            _ if self.checking_weekly => "Checking now.".into(),
            Some(t) if t.timestamp() > 0 => {
                format!("Last check: {}.", t.with_timezone(&chrono::Local).format("%B %-d"))
            }
            _ => "Not done yet.".into(),
        }
    }

    pub(super) fn start_weekly_check(&mut self) {
        let recent = chrono::Utc::now().timestamp() - (WEEK - DAY);
        let links: Vec<(Id, String)> = self
            .lib
            .bookmarks
            .iter()
            // Checked lately; known to be fine whatever the check says; or a copy that stays put.
            .filter(|b| b.last_checked.is_none_or(|t| t < recent))
            .filter(|b| b.check_detail.as_deref() != Some("Marked as working"))
            .filter(|b| !crate::wayback::is_archived(&b.url))
            .map(|b| (b.id, b.url.clone()))
            .collect();
        if self.new_broken_seen {
            self.new_broken.clear();
            self.new_broken_seen = false;
            self.save_new_broken();
        }
        if links.is_empty() {
            self.weekly_check_done();
            return;
        }
        self.check_pending.clear();
        self.checking_weekly = true;
        self.checker = Some(Checker::with_workers(links, 3));
    }

    fn weekly_check_done(&mut self) {
        let _ = self.db.set_setting("auto_checked", &chrono::Utc::now().timestamp().to_string());
    }

    /// Keeps track of links that worked before and are broken now. A website that doesn't
    /// answer at all this time (a passing problem, or no connection) keeps the result it had.
    pub(super) fn note_newly_broken(&mut self, results: &mut Vec<CheckResult>) {
        let before = |id: Id| self.lib.bookmark(id).map(|b| b.link_status);
        results.retain(|r| {
            let no_answer = r.status == LinkStatus::Uncertain && r.code.is_none();
            !(no_answer && before(r.id).is_some_and(|s| s != LinkStatus::Unchecked))
        });
        let broken: Vec<Id> = results
            .iter()
            .filter(|r| r.status == LinkStatus::Broken && before(r.id).is_some_and(|s| s != LinkStatus::Broken))
            .map(|r| r.id)
            .filter(|id| !self.new_broken.contains(id))
            .collect();
        if !broken.is_empty() {
            self.new_broken.extend(broken);
            self.save_new_broken();
        }
    }

    pub(super) fn save_new_broken(&self) {
        let ids: Vec<String> = self.new_broken.iter().map(Id::to_string).collect();
        let seen = if self.new_broken_seen { "seen" } else { "new" };
        let _ = self.db.set_setting("new_broken", &format!("{seen}:{}", ids.join(",")));
    }

    pub(super) fn load_new_broken(&mut self) {
        let saved = self.db.setting("new_broken").unwrap_or_default();
        let (seen, ids) = saved.split_once(':').unwrap_or(("seen", ""));
        self.new_broken_seen = seen == "seen";
        self.new_broken = ids.split(',').filter_map(|s| s.parse().ok()).collect();
    }

    /// Links found broken by the last weekly check and still broken.
    pub(super) fn newly_broken(&self) -> Vec<Id> {
        let broken = |id: &Id| self.lib.bookmark(*id).is_some_and(|b| b.link_status == LinkStatus::Broken);
        self.new_broken.iter().copied().filter(broken).collect()
    }

    /// "3 links stopped working", until looked at or dismissed. Returns whether it was drawn.
    pub(super) fn newly_broken_banner(&self, ui: &mut Ui, actions: &mut Vec<Action>) -> bool {
        let n = if self.new_broken_seen { 0 } else { self.newly_broken().len() };
        if n == 0 {
            return false;
        }
        let c = theme::p();
        egui::Frame::new()
            .fill(c.danger_bg)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(34.0);
                    let text = if n == 1 {
                        "1 link stopped working since the last weekly check".to_string()
                    } else {
                        format!("{n} links stopped working since the last weekly check")
                    };
                    ui.label(RichText::new(text).size(13.5).color(c.danger));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::ghost_button(ui, "Dismiss").clicked() {
                            actions.push(Action::DismissNewlyBroken);
                        }
                        if widgets::ghost_button(ui, if n == 1 { "Show it" } else { "Show them" }).clicked() {
                            actions.push(Action::ShowNewlyBroken);
                        }
                    });
                });
            });
        true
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
                        let what = if self.checking_weekly { "Weekly link check" } else { "Checking links" };
                        format!("{what}  ·  {} of {}", c.done, c.total)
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
