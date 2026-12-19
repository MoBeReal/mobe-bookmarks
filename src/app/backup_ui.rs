//! The "Export & backups" dialog.

use eframe::egui::{self, Align, CursorIcon, Layout, RichText, ScrollArea, Ui};

use super::{BookmarkApp, View, count_label};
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
            list: backups::list(app.db.path()),
            confirm_restore: None,
            message: None,
        }
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

impl BookmarkApp {
    /// Returns true when the dialog should close.
    pub(super) fn backups_dialog(&mut self, ui: &mut Ui, st: &mut BackupsState) -> bool {
        ui.set_width(540.0);
        let c = theme::p();
        ui.label(RichText::new("Export, backups & icons").font(theme::semibold(19.0)).color(c.text));
        ui.add_space(10.0);

        // ---- Export ---------------------------------------------------------
        ui.label(RichText::new("Export").font(theme::semibold(14.0)).color(c.text));
        ui.add_space(2.0);
        ui.radio_value(&mut st.html, true, "Bookmarks HTML file: can be imported into any browser");
        ui.radio_value(&mut st.html, false, "JSON file: everything, including notes, tags and reading list");
        let scope = match (st.folder, st.only_folder) {
            (Some(id), true) => Scope::Folder(id),
            _ => Scope::All,
        };
        if let Some(id) = st.folder.filter(|id| self.lib.folder(*id).is_some()) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.radio_value(&mut st.only_folder, false, format!("All bookmarks ({})", self.lib.bookmarks.len()));
                ui.add_space(10.0);
                let name = self.lib.folder(id).map(|f| f.name.clone()).unwrap_or_default();
                let n = export::count(&self.lib, Scope::Folder(id));
                ui.radio_value(&mut st.only_folder, true, format!("Only \u{201C}{name}\u{201D} ({n})"));
            });
        }
        ui.add_space(8.0);
        let n = export::count(&self.lib, scope);
        if widgets::primary_button(ui, &format!("Export {}…", count_label(n))).clicked() {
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
                    Ok(()) => (format!("Exported {} to {}", count_label(n), path.display()), false),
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
                "A copy of all your bookmarks is saved automatically once a day, before each import and \
                 before anything is deleted for good. The 30 most recent are kept.",
            )
            .size(13.0)
            .color(c.text_2),
        );
        ui.add_space(6.0);
        let mut restore: Option<usize> = None;
        if st.list.is_empty() {
            ui.label(RichText::new("No backups yet.").size(13.0).color(c.text_3));
        } else {
            let list_h = (ui.ctx().content_rect().height() - 600.0).clamp(64.0, 190.0);
            ScrollArea::vertical().id_salt("backups").max_height(list_h).show(ui, |ui| {
                for (i, b) in st.list.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(b.created.format("%b %-d, %Y  %H:%M").to_string()).size(13.5).color(c.text),
                        );
                        ui.label(
                            RichText::new(format!("·  {}  ·  {}", b.reason, size(b.bytes))).size(13.0).color(c.text_2),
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
                st.list = backups::list(self.db.path());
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

        if let Some(i) = restore {
            let backup = st.list[i].clone();
            if let Err(e) = backups::make(&self.db, Reason::BeforeRestore) {
                st.message = Some((format!("{e}. Nothing was restored."), true));
            } else {
                let r = self.db.restore_from(&backup.path);
                if self.write(r).is_some() {
                    self.view = View::All;
                    self.selected.clear();
                    self.search.clear();
                    self.expanded.extend(self.lib.folders.iter().map(|f| f.id));
                    self.notify(format!(
                        "Backup from {} restored  ·  {}",
                        backup.created.format("%b %-d, %H:%M"),
                        count_label(self.lib.bookmarks.len())
                    ));
                    return true;
                }
            }
            st.confirm_restore = None;
            st.list = backups::list(self.db.path());
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(8.0);

        // ---- Website icons --------------------------------------------------
        ui.label(RichText::new("Website icons").font(theme::semibold(14.0)).color(c.text));
        ui.horizontal(|ui| {
            if widgets::checkbox(ui, &mut self.show_icons, "Show each website\u{2019}s icon").changed() {
                let _ = self.db.set_setting("icons", if self.show_icons { "on" } else { "off" });
            }
            ui.add_space(8.0);
            if widgets::ghost_button(ui, "Refresh icons")
                .on_hover_text("Forget the saved icons and fetch them again")
                .clicked()
            {
                let _ = self.db.clear_favicons();
                self.icons.borrow_mut().clear();
                st.message = Some(("Icons will be fetched again".into(), false));
            }
        });
        ui.label(
            RichText::new(
                "Each site\u{2019}s icon is fetched once from the site and saved. Sites without one keep their \
                 letter.",
            )
            .size(12.5)
            .color(c.text_3),
        );

        if let Some((msg, error)) = &st.message {
            ui.add_space(8.0);
            ui.label(RichText::new(msg).size(13.0).color(if *error { c.danger } else { c.accent_text }));
        }
        ui.add_space(14.0);
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close = widgets::ghost_button(ui, "Close").clicked();
        });
        close
    }
}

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
