//! The "Export & backups" dialog.

use eframe::egui::{self, Align, CursorIcon, Layout, RichText, ScrollArea, Ui};

use super::{BookmarkApp, View, count_items};
use crate::backups::{self, Backup, Reason};
use crate::db::Id;
use crate::export::{self, Scope};
use crate::theme;
use crate::widgets;

pub(super) struct BackupsState {
    html: bool,
    /// The folder being viewed when the dialog opened, offered as an export choice.
    folder: Option<Id>,
    only_folder: bool,
    list: Vec<Backup>,
    confirm_restore: Option<usize>,
    /// Result of the last action: (message, is_error).
    message: Option<(String, bool)>,
}

impl BackupsState {
    pub(super) fn open(app: &BookmarkApp) -> Self {
        let folder = match app.view {
            View::Folder(id) => Some(id),
            _ => None,
        };
        BackupsState {
            html: true,
            folder,
            only_folder: false,
            list: backups::list_both(app.db.path(), backups::second_folder(&app.db).as_deref()),
            confirm_restore: None,
            message: None,
        }
    }
}

pub(super) fn size(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

impl BookmarkApp {
    /// Chooses where the second copy of the backups goes (None: nowhere).
    pub(super) fn set_second_folder(&mut self, dir: Option<&std::path::Path>) -> Result<(), String> {
        if let Some(dir) = dir {
            backups::check_second(self.db.path(), dir)?;
        }
        let text = dir.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        self.db.set_setting(backups::SECOND_FOLDER, &text).map_err(|e| format!("Could not save the setting: {e}"))?;
        self.second_copy.last = None;
        self.second_copy.start(&self.db);
        Ok(())
    }

    /// Says so when the backups could not be copied to the second folder.
    pub(super) fn poll_second_copy(&mut self, ctx: &egui::Context) {
        // With the dialog open, it is shown there.
        if let Some(Err(e)) = self.second_copy.poll()
            && !matches!(self.dialog, Some(super::Dialog::Backups(_)))
        {
            self.notify_error(format!("Your backups could not be copied to the second folder: {e}"));
        }
        if self.second_copy.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(300));
        }
    }

    /// Returns true when the dialog should close.
    pub(super) fn backups_dialog(&mut self, ui: &mut Ui, st: &mut BackupsState) -> bool {
        ui.set_width(540.0);
        let c = theme::p();
        ui.label(RichText::new("Export & backups").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(10.0);

        // ---- Export ---------------------------------------------------------
        ui.label(RichText::new("Export").font(theme::semibold(14.0)).color(c.text));
        ui.add_space(2.0);
        ui.radio_value(&mut st.html, true, "Bookmarks HTML file: can be imported into any browser");
        ui.radio_value(&mut st.html, false, "JSON file: everything, including notes, collections and tags");
        if st.html && !(self.lib.notes.is_empty() && self.lib.collections.is_empty()) {
            ui.label(
                RichText::new("Browsers don\u{2019}t know notes and collections, so those are only in the JSON file.")
                    .size(12.5)
                    .color(c.text_3),
            );
        }
        if self.vault_name.is_some() {
            let text = format!(
                "\u{201C}{}\u{201D} isn\u{2019}t exported. Backups have it, encrypted.",
                super::short(self.protected_name())
            );
            ui.label(RichText::new(text).size(12.5).color(c.text_3));
        }
        let scope = match (st.folder, st.only_folder) {
            (Some(id), true) => Scope::Folder(id),
            _ => Scope::All,
        };
        // What the file will hold.
        let label = |scope| {
            let (bookmarks, notes) = export::count(&self.lib, scope);
            count_items(bookmarks, if st.html { 0 } else { notes })
        };
        if let Some(id) = st.folder.filter(|id| self.lib.folder(*id).is_some()) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.only_folder, false, format!("Everything ({})", label(Scope::All)));
                ui.add_space(10.0);
                let name = self.lib.folder(id).map(|f| f.name.clone()).unwrap_or_default();
                let n = label(Scope::Folder(id));
                ui.radio_value(&mut st.only_folder, true, format!("Only \u{201C}{name}\u{201D} ({n})"));
            });
        }
        ui.add_space(8.0);
        let n = label(scope);
        if widgets::primary_button(ui, &format!("Export {n}…")).clicked() {
            let (ext, filter) = if st.html { ("html", "Bookmarks HTML") } else { ("json", "JSON") };
            let date = chrono::Local::now().format("%Y-%m-%d");
            let suggested = match scope {
                Scope::Folder(id) => {
                    let name: String = self
                        .lib
                        .folder(id)
                        .map(|f| f.name.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect())
                        .unwrap_or_default();
                    format!("{} {date}.{ext}", name.trim())
                }
                Scope::All => format!("bookmarks {date}.{ext}"),
            };
            if let Some(path) = rfd::FileDialog::new()
                .set_title("Export bookmarks")
                .set_file_name(&suggested)
                .add_filter(filter, &[ext])
                .save_file()
            {
                let text = if st.html { export::to_html(&self.lib, scope) } else { export::to_json(&self.lib, scope) };
                st.message = Some(match std::fs::write(&path, text) {
                    Ok(()) => (format!("Exported {n} to {}", path.display()), false),
                    Err(e) => (format!("Could not write the file: {e}"), true),
                });
            }
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(8.0);

        // ---- Backups --------------------------------------------------------
        ui.label(RichText::new("Backups").font(theme::semibold(14.0)).color(c.text));
        ui.label(
            RichText::new(
                "A copy of all your bookmarks is saved automatically once a day, before each import, and \
                 before the Trash is emptied. The last 30 daily ones are kept, and the last 20 others.",
            )
            .size(13.0)
            .color(c.text_2),
        );
        ui.add_space(6.0);
        let mut restore: Option<usize> = None;
        if st.list.is_empty() {
            ui.label(RichText::new("No backups yet.").size(13.0).color(c.text_3));
        } else {
            let list_h = (ui.ctx().content_rect().height() - 630.0).clamp(64.0, 240.0);
            ScrollArea::vertical().id_salt("backups").max_height(list_h).show(ui, |ui| {
                for (i, b) in st.list.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(b.created.format("%b %-d, %Y  %H:%M").to_string()).size(13.5).color(c.text),
                        );
                        ui.label(
                            RichText::new(format!(
                                "·  {}  ·  {}{}",
                                b.reason,
                                size(b.bytes),
                                if b.second { "  ·  in the second folder" } else { "" }
                            ))
                            .size(13.0)
                            .color(c.text_2),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(6.0);
                            if st.confirm_restore != Some(i)
                                && ui
                                    .add(
                                        egui::Button::new(RichText::new("Restore…").size(13.0).color(c.accent_text))
                                            .frame(false),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                            {
                                st.confirm_restore = Some(i);
                            }
                        });
                    });
                    if st.confirm_restore == Some(i) {
                        egui::Frame::new().fill(c.danger_bg).corner_radius(8).inner_margin(10).show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "Replace all your bookmarks with this backup? Your current bookmarks are \
                                     backed up first, so this can be reversed.",
                                )
                                .size(13.0)
                                .color(c.text),
                            );
                            if self.vault_name.is_some() {
                                let text = "If the backup has a protected folder, it replaces the one you have now, \
                                            and opens with the PIN it had then.";
                                ui.label(RichText::new(text).size(13.0).color(c.text));
                            }
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if widgets::danger_button(ui, "Restore this backup").clicked() {
                                    restore = Some(i);
                                }
                                if widgets::ghost_button(ui, "Cancel").clicked() {
                                    st.confirm_restore = None;
                                }
                            });
                        });
                    }
                }
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, "Back up now").clicked() {
                st.message = Some(match backups::make(&self.db, Reason::Manual) {
                    Ok(_) => ("Backup made".into(), false),
                    Err(e) => (e, true),
                });
                self.second_copy.start(&self.db);
                st.list = backups::list_both(self.db.path(), backups::second_folder(&self.db).as_deref());
            }
            if widgets::ghost_button(ui, "Open backups folder").clicked() {
                let dir = backups::folder(self.db.path());
                let _ = std::fs::create_dir_all(&dir);
                open_folder(&dir);
            }
            if widgets::ghost_button(ui, "Open data folder")
                .on_hover_text(self.db.path().display().to_string())
                .clicked()
                && let Some(dir) = self.db.path().parent()
            {
                open_folder(dir);
            }
        });

        // ---- Second folder -----------------------------------------------------
        ui.add_space(12.0);
        ui.label(RichText::new("Second copy").font(theme::semibold(14.0)).color(c.text));
        let second = backups::second_folder(&self.db);
        let mut chosen: Option<Option<std::path::PathBuf>> = None;
        match &second {
            None => {
                ui.label(
                    RichText::new(
                        "Backups are on the same drive as your bookmarks. Choose a folder on another drive, or one \
                         that syncs such as OneDrive, to keep a copy of each backup there too.",
                    )
                    .size(13.0)
                    .color(c.text_2),
                );
            }
            Some(dir) => {
                let path = dir.display().to_string();
                let shown = widgets::truncated(ui, &path, eframe::egui::FontId::proportional(13.0), c.text, 520.0);
                ui.label(shown).on_hover_text(&path);
                let (text, color) = match (&self.second_copy.last, self.second_copy.busy()) {
                    (_, true) => ("Copying…".to_string(), c.text_3),
                    (Some(Err(e)), _) => (format!("The backups could not be copied: {e}"), c.danger),
                    (Some(Ok(_)), _) => ("\u{2713} Has a copy of each backup".to_string(), c.success),
                    (None, _) => (String::new(), c.text_3),
                };
                ui.label(RichText::new(text).size(12.5).color(color));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let label = if second.is_some() { "Change folder…" } else { "Choose folder…" };
            if widgets::ghost_button(ui, label).clicked() {
                let mut dialog = rfd::FileDialog::new().set_title("Folder for a second copy of the backups");
                if let Some(dir) = second.as_ref().filter(|d| d.is_dir()) {
                    dialog = dialog.set_directory(dir);
                }
                chosen = dialog.pick_folder().map(Some);
            }
            if second.is_some() {
                if matches!(self.second_copy.last, Some(Err(_)))
                    && !self.second_copy.busy()
                    && widgets::ghost_button(ui, "Try again").clicked()
                {
                    self.second_copy.start(&self.db);
                }
                if widgets::ghost_button(ui, "Stop copying")
                    .on_hover_text("The copies already there are left alone")
                    .clicked()
                {
                    chosen = Some(None);
                }
            }
        });
        if let Some(folder) = chosen {
            st.message = self.set_second_folder(folder.as_deref()).err().map(|e| (e, true));
            st.confirm_restore = None;
            st.list = backups::list_both(self.db.path(), backups::second_folder(&self.db).as_deref());
        }

        if let Some(i) = restore {
            let backup = st.list[i].clone();
            self.lock_protected();
            if self.vault.is_some() {
                st.message = Some(("The protected folder could not be saved. Nothing was restored.".into(), true));
            } else if let Err(e) = backups::make(&self.db, Reason::BeforeRestore) {
                st.message = Some((format!("{e}. Nothing was restored."), true));
            } else {
                let r = self.db.restore_from(&backup.path);
                if self.write(r).is_some() {
                    self.forget_undo();
                    // The backup may be from before the second folder was chosen.
                    let folder = second.as_ref().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                    let _ = self.db.set_setting(backups::SECOND_FOLDER, &folder);
                    self.second_copy.start(&self.db);
                    self.vault_name = self.db.vault_name().ok().flatten();
                    self.load_new_broken();
                    self.tidy_offline();
                    self.view = View::All;
                    self.selected.clear();
                    self.search.clear();
                    self.expanded.extend(self.lib.folders.iter().map(|f| f.id));
                    self.notify(format!(
                        "Backup from {} restored  ·  {}",
                        backup.created.format("%b %-d, %H:%M"),
                        count_items(self.lib.bookmarks.len(), self.lib.notes.len())
                    ));
                    return true;
                }
            }
            st.confirm_restore = None;
            st.list = backups::list_both(self.db.path(), backups::second_folder(&self.db).as_deref());
        }

        if let Some((msg, error)) = &st.message {
            ui.add_space(8.0);
            ui.label(RichText::new(msg).size(13.0).color(if *error { c.danger } else { c.accent_text }));
        }
        ui.add_space(14.0);
        let mut close = false;
        let size = egui::Vec2::new(ui.available_width(), 34.0);
        ui.allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            close = widgets::ghost_button(ui, "Close").clicked();
        });
        close
    }
}

/// Opens a folder, or a file with its usual program.
pub(super) fn open_folder(dir: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(dir).spawn();
}
