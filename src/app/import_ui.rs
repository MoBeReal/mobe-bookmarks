//! The "Import bookmarks" dialog.

use std::collections::HashSet;

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use super::{BookmarkApp, View};
use crate::db::{self, ImportOptions};
use crate::importer::{self, Node, Root, Source, SourceKind};
use crate::theme;
use crate::widgets;

struct SourceEntry {
    source: Source,
    roots: Result<Vec<Root>, String>,
}

pub(super) struct ImportState {
    entries: Vec<SourceEntry>,
    selected: Option<usize>,
    root_enabled: Vec<bool>,
    /// For each root of the selected source: how many of its links are already saved.
    root_duplicates: Vec<usize>,
    into_folder: bool,
    folder_name: String,
    skip_duplicates: bool,
    error: Option<String>,
    /// Scroll the list to the selected row (the list gets shorter once something is selected).
    scroll_to_selected: bool,
    /// Collections, connections and saved searches in a JSON export that aren't here yet.
    extras: usize,
    /// Tag colours from a JSON export.
    tag_colors: std::collections::HashMap<String, usize>,
}

impl ImportState {
    /// Looks for browsers on this computer and reads their bookmarks.
    pub(super) fn open() -> Self {
        let entries: Vec<SourceEntry> = importer::detect_sources()
            .into_iter()
            .map(|source| {
                let roots = importer::load(&source);
                SourceEntry { source, roots }
            })
            .collect();
        ImportState {
            entries,
            selected: None,
            root_enabled: Vec::new(),
            root_duplicates: Vec::new(),
            into_folder: true,
            folder_name: String::new(),
            skip_duplicates: true,
            error: None,
            scroll_to_selected: false,
            extras: 0,
            tag_colors: Default::default(),
        }
    }

    fn select(&mut self, index: usize, app: &BookmarkApp) {
        self.selected = Some(index);
        self.error = None;
        self.scroll_to_selected = true;
        let entry = &self.entries[index];
        self.folder_name = entry.source.folder_name();
        self.tag_colors = if entry.source.kind == SourceKind::Json {
            importer::json_tag_colors(&entry.source.path)
        } else {
            Default::default()
        };
        self.extras = if entry.source.kind == SourceKind::Json {
            let path = &entry.source.path;
            let has = |name: &str| app.lib.collections.iter().any(|c| c.name.to_lowercase() == name.to_lowercase());
            importer::json_collections(path).iter().filter(|c| !has(&c.name)).count()
                + importer::json_searches(path)
                    .iter()
                    .filter(|(_, q)| !app.lib.searches.iter().any(|s| s.query == *q))
                    .count()
                + {
                    let saved = db::Saved::new(&app.lib);
                    let there = |a, b| app.lib.bookmark(a).is_some_and(|a| a.connected.contains(&b));
                    let new = |[a, b]: &&[importer::ImportedItem; 2]| match (saved.find(a), saved.find(b)) {
                        (Some(a), Some(b)) => a != b && !there(a, b),
                        _ => false, // comes with the bookmarks that are new
                    };
                    importer::json_connections(path).iter().filter(new).count()
                }
        } else {
            0
        };
        let roots = entry.roots.as_deref().unwrap_or(&[]);
        self.root_enabled = vec![true; roots.len()];
        let existing: HashSet<String> = app.lib.items().map(key_of).collect();
        self.root_duplicates = roots.iter().map(|r| count_existing(&r.children, &existing)).collect();
    }
}

fn key_of(b: &db::Bookmark) -> String {
    if b.is_note() { db::note_key(&b.title, &b.notes) } else { db::url_key(&b.url) }
}

fn count_existing(nodes: &[Node], existing: &HashSet<String>) -> usize {
    nodes
        .iter()
        .map(|n| match n {
            Node::Link(l) if l.is_note => usize::from(existing.contains(&db::note_key(&l.title, &l.notes))),
            Node::Link(l) => usize::from(existing.contains(&db::url_key(&l.url))),
            Node::Folder { children, .. } => count_existing(children, existing),
        })
        .sum()
}

fn browser_colors(source: &Source) -> (Color32, Color32) {
    let index = match source.kind {
        SourceKind::Html | SourceKind::Json => 7,
        SourceKind::Firefox => 6,
        SourceKind::Chromium | SourceKind::OpenTabs => {
            let b = source.browser.to_lowercase();
            if b.starts_with("opera") {
                5
            } else if b.starts_with("edge") {
                1
            } else if b.starts_with("brave") {
                2
            } else if b.starts_with("vivaldi") {
                0
            } else {
                4
            }
        }
    };
    theme::tag_colors(index)
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "bookmark(s)", "tab(s)" or "item(s)" depending on the source.
fn items(source: &Source, n: usize) -> String {
    match source.kind {
        // They can hold notes too.
        SourceKind::Json => plural(n, "item", "items"),
        _ if source.is_tabs() => plural(n, "tab", "tabs"),
        _ => plural(n, "bookmark", "bookmarks"),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

impl BookmarkApp {
    /// Draws the import dialog. Returns true when it should close.
    pub(super) fn import_dialog(&mut self, ui: &mut Ui, st: &mut ImportState) -> bool {
        ui.set_width(560.0);
        ui.label(RichText::new("Import bookmarks").font(theme::semibold(19.0)).color(theme::p().text));
        ui.add_space(2.0);
        ui.label(
            RichText::new("Bookmarks are copied into MoBe Bookmarks. Your browsers are not changed.")
                .size(13.0)
                .color(theme::p().text_2),
        );
        ui.add_space(12.0);

        // ---- source list ------------------------------------------------
        if st.entries.is_empty() {
            ui.label(
                RichText::new(
                    "No browser bookmarks were found on this computer. You can still import a bookmarks \
                     HTML file exported from any browser.",
                )
                .size(13.5)
                .color(theme::p().text_2),
            );
            ui.add_space(8.0);
        }
        let mut clicked = None;
        // Shrink the list on small windows so the whole dialog stays visible.
        // With a source selected the options below need room, so the list gets shorter.
        let screen_h = ui.ctx().content_rect().height();
        let reserved = if st.selected.is_some() { 610.0 } else { 480.0 };
        let list_height = (screen_h - reserved).clamp(112.0, 236.0);
        ScrollArea::vertical().id_salt("sources").max_height(list_height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, entry) in st.entries.iter().enumerate() {
                let r = source_row(ui, entry, st.selected == Some(i));
                if st.selected == Some(i) && st.scroll_to_selected {
                    r.scroll_to_me(Some(egui::Align::Center));
                    st.scroll_to_selected = false;
                }
                if r.clicked() {
                    clicked = Some(i);
                }
            }
        });
        if let Some(i) = clicked {
            st.select(i, self);
        }
        ui.add_space(6.0);
        if widgets::ghost_button(ui, "Choose a bookmarks file (HTML or JSON)…").clicked()
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Choose a bookmarks file")
                .add_filter("Bookmark files", &["html", "htm", "json"])
                .add_filter("All files", &["*"])
                .pick_file()
        {
            let source = Source::file(path);
            let roots = importer::load(&source);
            st.entries.insert(0, SourceEntry { source, roots });
            st.select(0, self);
        }

        // ---- options for the selected source ----------------------------
        let Some(sel) = st.selected else {
            ui.add_space(4.0);
            let mut cancel = false;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                cancel = widgets::ghost_button(ui, "Cancel").clicked();
            });
            return cancel;
        };
        let roots = match &st.entries[sel].roots {
            Ok(r) => r.clone(),
            Err(e) => {
                ui.add_space(10.0);
                ui.label(RichText::new(e).size(13.0).color(theme::p().danger));
                let (cancel, _) = Self::dialog_buttons(ui, "Import", false);
                return cancel;
            }
        };

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("What to import").font(theme::semibold(14.0)).color(theme::p().text));
            if roots.len() > 2 {
                ui.add_space(8.0);
                let link = |ui: &mut Ui, text: &str| {
                    ui.add(egui::Button::new(RichText::new(text).size(12.5).color(theme::p().accent_text)).frame(false))
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                };
                if link(ui, "All") {
                    st.root_enabled.iter_mut().for_each(|on| *on = true);
                }
                if link(ui, "None") {
                    st.root_enabled.iter_mut().for_each(|on| *on = false);
                }
            }
        });
        if st.entries[sel].source.is_tabs() {
            let grouped = roots.len() > 1 && !roots.iter().any(|r| r.name.starts_with("Window "));
            ui.label(
                RichText::new(format!(
                    "{}As of {}\u{2019}s last session save (usually seconds ago). Browsers don\u{2019}t \
                     document this file, so an update could break it; \u{201C}Save all tabs as Speed Dial \
                     folder\u{201D} then a bookmarks import always works.",
                    if grouped { "Grouped by workspace. " } else { "" },
                    st.entries[sel].source.browser
                ))
                .size(12.5)
                .color(theme::p().text_3),
            );
        }
        ui.add_space(4.0);
        let roots_height = (screen_h - 470.0 - list_height).clamp(90.0, 150.0);
        ScrollArea::vertical().id_salt("roots").max_height(roots_height).show(ui, |ui| {
            for (i, root) in roots.iter().enumerate() {
                let name = if root.name.is_empty() { "All open tabs" } else { root.name.as_str() };
                let label = format!("{}   ({})", name, thousands(root.link_count()));
                widgets::checkbox(ui, &mut st.root_enabled[i], &label);
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            widgets::checkbox(ui, &mut st.into_folder, "Put everything in a new folder:");
            ui.add_enabled_ui(st.into_folder, |ui| {
                widgets::text_field(ui, &mut st.folder_name, "Folder name", ui.available_width());
            });
        });
        ui.add_space(4.0);

        let total: usize = roots.iter().zip(&st.root_enabled).filter(|(_, on)| **on).map(|(r, _)| r.link_count()).sum();
        let dups: usize = st.root_duplicates.iter().zip(&st.root_enabled).filter(|(_, on)| **on).map(|(d, _)| *d).sum();
        let dup_label = if dups > 0 {
            format!("Skip links I already have   ({} already saved)", thousands(dups))
        } else {
            "Skip links I already have".to_string()
        };
        widgets::checkbox(ui, &mut st.skip_duplicates, &dup_label);

        if let Some(err) = &st.error {
            ui.add_space(6.0);
            ui.label(RichText::new(err).size(13.0).color(theme::p().danger));
        }

        let count = if st.skip_duplicates { total.saturating_sub(dups) } else { total };
        let source = st.entries[sel].source.clone();
        let (cancel, import) = Self::dialog_buttons(ui, &format!("Import {}", items(&source, count)), false);
        if cancel {
            return true;
        }
        if import {
            if count == 0 && st.extras == 0 {
                st.error = Some(if total == 0 {
                    "Select at least one group to import.".into()
                } else {
                    "Everything selected is already saved.".into()
                });
                return false;
            }
            let selected: Vec<&Root> =
                roots.iter().zip(&st.root_enabled).filter(|(_, on)| **on).map(|(r, _)| r).collect();
            let opts = ImportOptions {
                container: if st.into_folder { Some(st.folder_name.as_str()) } else { None },
                skip_duplicates: st.skip_duplicates,
                tag_colors: Some(&st.tag_colors),
            };
            self.backup_before(crate::backups::Reason::BeforeImport);
            let searches =
                if source.kind == SourceKind::Json { importer::json_searches(&source.path) } else { Vec::new() };
            let collections =
                if source.kind == SourceKind::Json { importer::json_collections(&source.path) } else { Vec::new() };
            let connections =
                if source.kind == SourceKind::Json { importer::json_connections(&source.path) } else { Vec::new() };
            let imported = self.change(|db| {
                let report = db.import(&selected, &opts)?;
                db.import_searches(&searches)?;
                db.import_collections(&collections)?;
                db.import_connections(&connections)?;
                Ok(report)
            });
            if let Some(report) = imported {
                let mut msg = match report.notes {
                    0 if source.kind == SourceKind::Json => format!("Imported {}", super::count_label(report.added)),
                    0 => format!("Imported {}", items(&source, report.added)),
                    n => format!("Imported {}", super::count_items(report.added - n, n)),
                };
                if report.duplicates > 0 {
                    msg += &format!("  ·  {} already saved", thousands(report.duplicates));
                }
                if report.unsupported > 0 {
                    let what = if source.is_tabs() {
                        plural(report.unsupported, "browser page", "browser pages")
                    } else {
                        plural(report.unsupported, "browser-internal link", "browser-internal links")
                    };
                    msg += &format!("  ·  {what} skipped");
                }
                self.notify_done(msg);
                self.search.clear();
                self.expanded.extend(self.lib.folders.iter().map(|f| f.id));
                self.view = match report.container_id {
                    Some(id) => View::Folder(id),
                    None => View::All,
                };
                return true;
            }
        }
        false
    }
}

/// One selectable browser profile in the list.
fn source_row(ui: &mut Ui, entry: &SourceEntry, selected: bool) -> egui::Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 52.0), Sense::click());
    let p = ui.painter();
    let fill = if selected {
        widgets::blend(theme::p().accent_bg, theme::p().app_bg, 0.4)
    } else if resp.hovered() {
        theme::p().row_hover
    } else {
        theme::p().app_bg
    };
    let stroke = if selected { Stroke::new(1.5, theme::p().accent) } else { Stroke::new(1.0, theme::p().border) };
    p.rect_filled(rect, CornerRadius::same(10), fill);
    p.rect_stroke(rect, CornerRadius::same(10), stroke, StrokeKind::Inside);

    let (bg, fg) = browser_colors(&entry.source);
    let tile = Rect::from_min_size(Pos2::new(rect.left() + 12.0, rect.center().y - 15.0), Vec2::splat(30.0));
    let letter = match entry.source.kind {
        SourceKind::Html => 'H',
        SourceKind::Json => 'J',
        _ => entry.source.browser.chars().next().unwrap_or('?'),
    };
    widgets::paint_letter_tile(ui, tile, letter, bg, fg);

    let right_text = match &entry.roots {
        Ok(roots) => items(&entry.source, roots.iter().map(Root::link_count).sum()),
        Err(_) => "Can\u{2019}t read".into(),
    };
    let right_color = if entry.roots.is_ok() { theme::p().text_2 } else { theme::p().danger };
    let rg = widgets::text_galley(ui, &right_text, FontId::proportional(13.0), right_color);
    let rx = rect.right() - 14.0 - rg.size().x;
    let rgy = rect.center().y - rg.size().y / 2.0;
    ui.painter().galley(Pos2::new(rx, rgy), rg, right_color);

    let x = tile.right() + 12.0;
    let max_w = rx - x - 12.0;
    let mut title = entry.source.browser.clone();
    if !entry.source.profile.is_empty() {
        title = format!("{title}  ·  {}", entry.source.profile);
    }
    if entry.source.is_tabs() {
        title = format!("{title}  ·  open tabs");
    }
    let tg = widgets::truncated(ui, &title, theme::semibold(14.0), theme::p().text, max_w);
    let path = entry.source.path.display().to_string();
    let pg = widgets::truncated(ui, &path, FontId::proportional(11.5), theme::p().text_3, max_w);
    let h = tg.size().y + 1.0 + pg.size().y;
    let top = rect.center().y - h / 2.0;
    let th = tg.size().y;
    ui.painter().galley(Pos2::new(x, top), tg, theme::p().text);
    ui.painter().galley(Pos2::new(x, top + th + 1.0), pg, theme::p().text_3);

    let hover = match &entry.roots {
        Err(e) => e.clone(),
        Ok(_) => path,
    };
    resp.on_hover_text(hover).on_hover_cursor(CursorIcon::PointingHand)
}
