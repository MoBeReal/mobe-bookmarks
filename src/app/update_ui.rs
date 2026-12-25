//! Checking for a new version, once a day in the background, and installing it: the "Updates" dialog.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};

use super::{BookmarkApp, Dialog};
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
    pub(super) installing: Option<Installing>,
    /// The version that is in place now, and opens the next time the app starts.
    pub(super) installed: Option<String>,
    /// This program. Asked for at startup: after an update, the system may give its old copy.
    app: Option<PathBuf>,
}

/// An update being downloaded and put in place.
pub(super) struct Installing {
    version: String,
    pub(super) result: Receiver<Result<(), String>>,
    done: Arc<AtomicU64>,
    size: u64,
}

impl Updates {
    pub(super) fn new(db: &crate::db::Db) -> Self {
        Updates {
            automatic: db.setting("updates").as_deref() != Some("off"),
            newer: db.setting("update_found").and_then(|s| Release::from_setting(&s)).filter(Release::is_newer),
            running: None,
            message: None,
            installing: None,
            installed: None,
            app: std::env::current_exe().ok(),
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

impl Installing {
    pub(super) fn new(release: &Release, result: Receiver<Result<(), String>>) -> Self {
        Installing { version: release.version.clone(), result, done: Arc::default(), size: release.size }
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

    /// At startup: says so when this version is a new one, and removes what the update replaced.
    pub(super) fn note_version(&mut self) {
        const LAST_VERSION: &str = "version";
        let last = self.db.setting(LAST_VERSION);
        if last.as_deref() != Some(updates::CURRENT) {
            let _ = self.db.set_setting(LAST_VERSION, updates::CURRENT);
            if last.is_some() {
                self.notify(format!("MoBe Bookmarks is now version {}", updates::CURRENT));
            }
        }
        if let Some(app) = self.updates.app.clone() {
            std::thread::spawn(move || updates::clean_up(&app));
        }
    }

    pub(super) fn updates_opened(&mut self, ctx: &egui::Context) {
        // Forgets the last outcome, so the dialog doesn't open on an old message.
        self.updates.message = None;
        // The download appears some minutes after the version: look whether it is there by now.
        if self.updates.newer.as_ref().is_some_and(|r| !r.is_installable()) {
            self.updates.start(ctx);
        }
    }

    fn install_update(&mut self, ctx: &egui::Context, release: Release) {
        let Some(app) = self.updates.app.clone() else {
            self.updates.message = Some(("Could not find the app\u{2019}s own folder.".into(), true));
            return;
        };
        // The new version may change the database, so there is a copy from before.
        self.backup_before(crate::backups::Reason::BeforeUpdate);
        let (tx, rx) = channel();
        let installing = Installing::new(&release, rx);
        let (done, ctx) = (installing.done.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(updates::download_and_install(&release, &app, &done));
            ctx.request_repaint();
        });
        self.updates.message = None;
        self.updates.installing = Some(installing);
    }

    fn poll_install(&mut self, ctx: &egui::Context) {
        let Some(i) = &self.updates.installing else { return };
        let result = match i.result.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(200));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("The update stopped unexpectedly.".into()),
            Ok(r) => r,
        };
        let version = i.version.clone();
        self.updates.installing = None;
        let watching = matches!(self.dialog, Some(Dialog::Updates));
        match result {
            Ok(()) => {
                self.updates.installed = Some(version.clone());
                // Never closes the app under someone who has gone on with something else.
                if watching {
                    self.restart(ctx);
                } else {
                    self.notify(format!("Version {version} is installed. It opens the next time you start the app"));
                }
            }
            Err(e) => {
                if !watching {
                    self.notify_error(e.clone());
                }
                self.updates.message = Some((e, true));
            }
        }
    }

    /// Closes the window; the new version is started once everything is saved.
    fn restart(&mut self, ctx: &egui::Context) {
        if let Some(app) = self.updates.app.clone() {
            updates::restart_with(app);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        self.poll_install(ctx);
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
            let news = |text: String| RichText::new(text).font(theme::semibold(12.0)).color(c.accent_text);
            let text = match (&self.updates.installed, &self.updates.newer) {
                (Some(v), _) => news(format!("Restart to use version {v}")),
                (None, Some(r)) => news(format!("Update available: {}", r.version)),
                (None, None) => RichText::new(format!("Version {}", updates::CURRENT)).size(12.0).color(c.text_3),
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
        if let Some(version) = self.updates.installed.clone() {
            ui.label(
                RichText::new(format!("Version {version} is installed"))
                    .font(theme::semibold(15.0))
                    .color(c.accent_text),
            );
            ui.add_space(8.0);
            if widgets::primary_button(ui, "Restart now").clicked() {
                self.restart(ui.ctx());
            }
        } else if let Some(r) = self.updates.newer.clone() {
            ui.label(
                RichText::new(format!("Version {} is available", r.version))
                    .font(theme::semibold(15.0))
                    .color(c.accent_text),
            );
            if !r.notes.is_empty() {
                ui.add_space(4.0);
                ScrollArea::vertical().id_salt("release_notes").max_height(180.0).show(ui, |ui| {
                    // Written for GitHub: without the marks for bold text and list items.
                    let notes = r.notes.replace("**", "").replace("\n- ", "\n\u{2022} ");
                    ui.label(RichText::new(notes.trim_start_matches("- ")).size(13.0).color(c.text));
                });
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let open = |url: &str| webbrowser::open(url).map_err(|e| format!("Could not open the browser: {e}"));
                let mut result = Ok(());
                let mut install = false;
                if let Some(i) = &self.updates.installing {
                    let done = i.done.load(Ordering::Relaxed);
                    let part = if i.size > 0 { (done as f32 / i.size as f32).min(1.0) } else { 0.0 };
                    let text = if part < 1.0 {
                        format!("Downloading… {:.0}%", part * 100.0)
                    } else {
                        "Installing…".into()
                    };
                    ui.add(egui::ProgressBar::new(part).desired_width(240.0).text(text));
                } else if r.is_installable() {
                    install = widgets::primary_button(ui, "Install and restart").clicked();
                } else if let Some(url) = &r.download_url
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
                if install {
                    self.install_update(ui.ctx(), r.clone());
                }
            });
            ui.add_space(4.0);
            let note = if r.is_installable() {
                "The app closes and opens again by itself. Your bookmarks are kept separately; they are backed \
                 up first."
            } else if r.download_url.is_some() {
                "To install it, close MoBe Bookmarks and unzip the new files over the old ones. \
                 Your bookmarks are kept separately and aren\u{2019}t touched."
            } else if self.updates.running.is_some() {
                "Looking for the download…"
            } else {
                "GitHub is still preparing the download. It is usually ready about 10 minutes after a new \
                 version comes out."
            };
            ui.label(RichText::new(note).size(12.5).color(c.text_3));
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
            RichText::new("Only asks GitHub for the latest version. Nothing is installed until you choose to.")
                .size(12.5)
                .color(c.text_3),
        );
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| widgets::ghost_button(ui, "Close").clicked()).inner
    }
}
