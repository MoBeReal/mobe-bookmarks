//! The "Browser extension" dialog: connects the app to the browsers and explains how to add
//! the extension. Also watches for bookmarks saved from the browser while the app is open.

use std::time::Duration;

use eframe::egui::{self, Align2, FontId, RichText, Sense, Ui, Vec2};

use super::BookmarkApp;
use crate::{bridge, browsers, theme, widgets};

pub(super) struct BrowserState {
    connected: bool,
    /// Result of the last action: (message, is_error).
    message: Option<(String, bool)>,
}

impl BrowserState {
    pub(super) fn open() -> Self {
        BrowserState { connected: browsers::is_connected(), message: None }
    }
}

/// Wakes the app when another program (the browser helper) changes the database, so new
/// bookmarks appear without clicking anything. The app then checks what changed.
pub(super) fn watch_database(ctx: egui::Context, path: std::path::PathBuf) {
    std::thread::spawn(move || {
        let Ok(conn) = rusqlite::Connection::open(&path) else { return };
        let version = || conn.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        let mut last = version();
        loop {
            std::thread::sleep(Duration::from_millis(800));
            let now = version();
            if now != last {
                last = now;
                ctx.request_repaint();
            }
        }
    });
}

/// A numbered step heading.
fn step(ui: &mut Ui, n: u32, text: &str) {
    let c = theme::p();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 11.0, c.accent_bg);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, n.to_string(), theme::semibold(12.5), c.accent_text);
        ui.add_space(4.0);
        ui.label(RichText::new(text).font(theme::semibold(14.0)).color(c.text));
    });
}

/// Content lined up under a step's heading; long lines wrap at the same indent.
fn indented<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.add_space(30.0);
        ui.vertical(add).inner
    })
    .inner
}

fn text(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(theme::p().text));
}

fn note(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(theme::p().text_3));
}

impl BookmarkApp {
    /// Reloads when the browser helper changed the database, and says what it did.
    pub(super) fn check_outside_changes(&mut self) {
        let version = self.db.data_version();
        if version == self.db_version {
            return;
        }
        self.db_version = version;
        // Something else changed: doing undone things again could now mix with it.
        self.redo.clear();
        self.reload();
        let latest = self.db.setting(bridge::LAST_SAVED_SETTING);
        if latest.is_some() && latest != self.browser_seen {
            if let Some((_, message)) = latest.as_deref().and_then(|s| s.split_once('\t')) {
                self.notify(message.to_string());
            }
            self.browser_seen = latest;
        }
    }

    /// Returns true when the dialog should close.
    pub(super) fn browser_dialog(&mut self, ui: &mut Ui, st: &mut BrowserState) -> bool {
        ui.set_width(560.0);
        let c = theme::p();
        let mut close = false;
        ui.label(RichText::new("Save pages from your browser").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(4.0);
        ui.label(
            RichText::new(
                "With the MoBe Bookmarks extension, a button in Opera, Chrome or Edge saves the page you\u{2019}re on, \
                 with a folder, tags, collections and the reading list. It also keeps text you select, \
                 and quick notes. It works even when this app is closed.",
            )
            .size(13.0)
            .color(c.text_2),
        );
        ui.add_space(12.0);

        let max_h = (ui.ctx().content_rect().height() - 190.0).max(160.0);
        egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            // ---- 1. Connect --------------------------------------------------
            step(ui, 1, "Connect this app to your browsers");
            indented(ui, |ui| {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if st.connected {
                        ui.label(RichText::new("\u{2713} Connected").font(theme::semibold(13.5)).color(c.success));
                        ui.add_space(8.0);
                        if widgets::ghost_button(ui, "Disconnect")
                            .on_hover_text("The extension will no longer be able to reach your bookmarks")
                            .clicked()
                        {
                            let _ = browsers::disconnect();
                            st.connected = browsers::is_connected();
                            st.message = Some((
                                "Disconnected. You can also remove the extension from the browser.".into(),
                                false,
                            ));
                        }
                    } else if widgets::primary_button(ui, "Connect browsers").clicked() {
                        match browsers::connect() {
                            Ok(_) => {
                                st.connected = true;
                                st.message = Some(("Connected. Now add the extension (step 2).".into(), false));
                            }
                            Err(e) => st.message = Some((e, true)),
                        }
                    }
                });
                ui.add_space(2.0);
                note(
                    ui,
                    "Installs a small helper that lets the extension reach your bookmarks, on this computer only.",
                );
                if let Some((msg, error)) = &st.message {
                    let color = if *error { c.danger } else { c.success };
                    ui.label(RichText::new(msg.as_str()).size(12.5).color(color));
                }
            });
            ui.add_space(12.0);

            // ---- 2. Add the extension -----------------------------------------
            step(ui, 2, "Add the extension to Opera (once)");
            let dir = browsers::extension_dir();
            indented(ui, |ui| {
                ui.horizontal(|ui| {
                    text(ui, "a. Go to");
                    ui.label(RichText::new("opera://extensions").font(FontId::monospace(12.5)).color(c.text));
                    if widgets::ghost_button(ui, "Copy").clicked() {
                        ui.ctx().copy_text("opera://extensions".into());
                        st.message = Some(("Copied: paste it in Opera\u{2019}s address bar.".into(), false));
                    }
                });
                text(ui, "b. Turn on Developer mode (top right of that page).");
                ui.add_space(4.0);
                text(ui, "c. Click Load unpacked and choose this folder:");
                ui.add_space(2.0);
                ui.label(RichText::new(dir.display().to_string()).font(FontId::monospace(12.0)).color(c.text_2));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    if widgets::ghost_button(ui, "Copy folder path").clicked() {
                        ui.ctx().copy_text(dir.display().to_string());
                        st.message = Some((
                            "Copied the folder path: paste it in the folder box of \u{201C}Load unpacked\u{201D}."
                                .into(),
                            false,
                        ));
                    }
                    if widgets::ghost_button(ui, "Open folder").clicked() {
                        if !dir.is_dir() {
                            let _ = browsers::write_extension(&dir);
                        }
                        super::backup_ui::open_folder(&dir);
                    }
                });
                ui.add_space(2.0);
                note(ui, "Chrome or Edge: the same steps at chrome://extensions or edge://extensions.");
            });
            ui.add_space(12.0);

            // ---- 3. Use it --------------------------------------------------
            step(ui, 3, "Use it");
            indented(ui, |ui| {
                for line in [
                    "\u{2022} Click the MoBe Bookmarks button in the toolbar, or press Alt+Shift+B. \
                     A \u{2713} on it means the page is saved: click it to edit or remove it.",
                    "\u{2022} Search your bookmarks at the top of that window, or press Alt+Shift+F. In the address \
                     bar: type mobe, a space, and what you\u{2019}re looking for.",
                    "\u{2022} Right-click a page or a link to save it to Unsorted or to your reading list.",
                    "\u{2022} Save all tabs, at the bottom of the same window, puts them in a new folder.",
                    "\u{2022} In Opera, pin the button: click the cube in the toolbar, then the pin.",
                ] {
                    text(ui, line);
                    ui.add_space(2.0);
                }
            });
        });

        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::ghost_button(ui, "Close").clicked() {
                close = true;
            }
        });
        close
    }
}
