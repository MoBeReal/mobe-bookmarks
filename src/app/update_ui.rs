//! Checking for a new version: once a day in the background, and the "Updates" dialog.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};

use super::BookmarkApp;
use crate::updates::{self, Release};
use crate::{theme, widgets};

const DAY: i64 = 24 * 60 * 60;

pub(super) struct Updates {
    /// Check once a day.
    pub(super) automatic: bool,
    /// A newer version, once one is known.
    pub(super) newer: Option<Release>,
    running: Option<Receiver<Result<Release, String>>>,
    /// Outcome of the check asked for in the dialog: (message, is_error).
    message: Option<(String, bool)>,
}

impl Updates {
    pub(super) fn new(db: &crate::db::Db) -> Self {
        Updates {
            automatic: db.setting("updates").as_deref() != Some("off"),
            newer: db.setting("update_found").and_then(|s| Release::from_setting(&s)).filter(Release::is_newer),
            running: None,
            message: None,
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if self.running.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(updates::latest());
            ctx.request_repaint();
        });
        self.running = Some(rx);
        self.message = None;
    }
}

impl BookmarkApp {
    /// At startup: checks if the last check was more than a day ago.
    pub(super) fn daily_update_check(&mut self, ctx: &egui::Context) {
        let last: i64 = self.db.setting("update_checked").and_then(|s| s.parse().ok()).unwrap_or(0);
        if self.updates.automatic && (chrono::Utc::now().timestamp() - last).abs() > DAY {
            self.updates.start(ctx);
        }
    }

    /// Forgets the last outcome, so the dialog doesn't open on an old message.
    pub(super) fn updates_opened(&mut self) {
        self.updates.message = None;
    }

    pub(super) fn poll_updates(&mut self) {
        let Some(rx) = &self.updates.running else { return };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The check stopped unexpectedly.".into()),
            Ok(r) => r,
        };
        self.updates.running = None;
        match result {
            Ok(release) => {
                let _ = self.db.set_setting("update_checked", &chrono::Utc::now().timestamp().to_string());
                if release.is_newer() {
                    let _ = self.db.set_setting("update_found", &release.to_setting());
                    if self.dialog.is_none() {
                        self.notify(format!("MoBe Bookmarks {} is available", release.version));
                    }
                    self.updates.newer = Some(release);
                } else {
                    self.updates.newer = None;
                    self.updates.message = Some(("You have the latest version.".into(), false));
                }
            }
            // In the background, being offline isn't worth a message; the dialog shows it.
            Err(e) => self.updates.message = Some((e, true)),
        }
    }

    /// The version at the bottom of the sidebar. Returns true when clicked.
    pub(super) fn version_line(&self, ui: &mut Ui) -> bool {
        let c = theme::p();
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            let text = match &self.updates.newer {
                Some(r) => RichText::new(format!("Update available: {}", r.version))
                    .font(theme::semibold(12.0))
                    .color(c.accent_text),
                None => RichText::new(format!("Version {}", updates::CURRENT)).size(12.0).color(c.text_3),
            };
            ui.add(egui::Button::new(text).frame(false))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Check for updates")
                .clicked()
        })
        .inner
    }

    /// Returns true when the dialog should close.
    pub(super) fn updates_dialog(&mut self, ui: &mut Ui) -> bool {
        ui.set_width(460.0);
        let c = theme::p();
        ui.label(RichText::new("Updates").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(6.0);
        ui.label(RichText::new(format!("You have MoBe Bookmarks {}.", updates::CURRENT)).size(13.5).color(c.text_2));
        ui.add_space(10.0);
        if let Some(r) = self.updates.newer.clone() {
            ui.label(
                RichText::new(format!("Version {} is available", r.version))
                    .font(theme::semibold(15.0))
                    .color(c.accent_text),
            );
            if !r.notes.is_empty() {
                ui.add_space(4.0);
                ScrollArea::vertical().id_salt("release_notes").max_height(180.0).show(ui, |ui| {
                    ui.label(RichText::new(&r.notes).size(13.0).color(c.text));
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let open = |url: &str| webbrowser::open(url).map_err(|e| format!("Could not open the browser: {e}"));
                let mut result = Ok(());
                if let Some(url) = &r.download_url
                    && widgets::primary_button(ui, "Download").clicked()
                {
                    result = open(url);
                }
                if widgets::ghost_button(ui, "See it on GitHub").clicked() {
                    result = open(&r.page_url);
                }
                if let Err(e) = result {
                    self.updates.message = Some((e, true));
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "To install it, close MoBe Bookmarks and unzip the new files over the old ones. \
                     Your bookmarks are kept separately and aren\u{2019}t touched.",
                )
                .size(12.5)
                .color(c.text_3),
            );
        } else if self.updates.running.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Asking GitHub…").size(13.5).color(c.text_2));
            });
        } else if widgets::primary_button(ui, "Check now").clicked() {
            self.updates.start(ui.ctx());
        }
        if let Some((message, error)) = &self.updates.message {
            ui.add_space(6.0);
            ui.label(RichText::new(message).size(13.0).color(if *error { c.danger } else { c.success }));
        }
        ui.add_space(12.0);
        if widgets::checkbox(ui, &mut self.updates.automatic, "Check once a day").changed() {
            let _ = self.db.set_setting("updates", if self.updates.automatic { "on" } else { "off" });
        }
        ui.label(
            RichText::new("Only asks GitHub for the latest version number. Nothing is installed by itself.")
                .size(12.5)
                .color(c.text_3),
        );
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| widgets::ghost_button(ui, "Close").clicked()).inner
    }
}
