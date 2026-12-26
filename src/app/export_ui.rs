//! Saving a collection as a file to keep or share.

use std::path::{Path, PathBuf};

use eframe::egui::{RichText, Ui};

use super::{BookmarkApp, short};
use crate::db::Id;
use crate::export::{self, CollectionOptions};
use crate::{pictures, theme, widgets};

pub(super) struct ExportForm {
    collection: Id,
    markdown: bool,
    pictures: bool,
    /// Tags, and the notes written in bookmarks: often only meant for oneself.
    private: bool,
    error: Option<String>,
}

impl ExportForm {
    pub(super) fn new(collection: Id) -> Self {
        ExportForm { collection, markdown: false, pictures: true, private: false, error: None }
    }
}

/// A name that Windows accepts for a file.
fn file_name(name: &str) -> String {
    let clean: String =
        name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean: String = clean.trim_matches(['.', ' ']).chars().take(80).collect();
    let device = clean.split('.').next().unwrap_or("").trim().to_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (device.len() == 4
            && (device.starts_with("COM") || device.starts_with("LPT"))
            && device.ends_with(|c: char| c.is_ascii_digit()));
    if clean.is_empty() || reserved { format!("Collection {clean}").trim_end().to_string() } else { clean }
}

impl BookmarkApp {
    /// Returns true when the dialog should close.
    pub(super) fn export_collection_dialog(&mut self, ui: &mut Ui, f: &mut ExportForm) -> bool {
        let Some(c) = self.lib.collection(f.collection) else { return true };
        let p = theme::p();
        ui.set_width(440.0);
        let title = format!("Export \u{201C}{}\u{201D}", short(&c.name));
        ui.label(RichText::new(title).font(theme::semibold(19.0)).color(p.text));
        ui.add_space(4.0);
        let what = "A copy as it is now, with its headings, notes and comments, to keep or give to someone.";
        ui.label(RichText::new(what).size(13.0).color(p.text_2));
        ui.add_space(10.0);
        ui.radio_value(&mut f.markdown, false, "Web page: one file that opens in any browser");
        ui.radio_value(&mut f.markdown, true, "Markdown: plain text for note apps such as Obsidian");
        ui.add_space(8.0);
        if !f.markdown {
            widgets::checkbox(ui, &mut f.pictures, "Page pictures")
                .on_hover_text("Those that were already fetched for the card view");
            ui.add_space(2.0);
        }
        widgets::checkbox(ui, &mut f.private, "Tags, and my notes on bookmarks")
            .on_hover_text("What you wrote in the Notes box of a bookmark, for yourself");
        if let Some(e) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(e).size(13.0).color(p.danger));
        }
        let suggested = format!("{}.{}", file_name(&c.name), if f.markdown { "md" } else { "html" });
        let (cancel, export) = Self::dialog_buttons(ui, "Export…", false);
        if cancel {
            return true;
        }
        if !export {
            return false;
        }
        let (kind, ext) = if f.markdown { ("Markdown", "md") } else { ("Web page", "html") };
        let chosen: Option<PathBuf> = rfd::FileDialog::new()
            .set_title("Export the collection")
            .set_file_name(&suggested)
            .add_filter(kind, &[ext])
            .save_file();
        let Some(path) = chosen else { return false };
        match self.write_collection(f, &path) {
            Ok(()) => {
                self.notify(format!("Saved as {}", path.display()));
                true
            }
            Err(e) => {
                f.error = Some(e);
                false
            }
        }
    }

    pub(super) fn write_collection(&self, f: &ExportForm, path: &Path) -> Result<(), String> {
        let c = self.lib.collection(f.collection).ok_or("The collection is no longer there")?;
        let options = CollectionOptions { private: f.private };
        let text = if f.markdown {
            export::collection_to_markdown(&self.lib, c, options)
        } else {
            let dir = pictures::folder(self.db.path());
            let picture = |url: &str| if f.pictures { pictures::file(&dir, url) } else { None };
            export::collection_to_html(&self.lib, c, options, &picture)
        };
        std::fs::write(path, text).map_err(|e| format!("Could not write the file: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn names_for_files() {
        assert_eq!(file_name("Trip: Québec / Montréal?"), "Trip Québec Montréal");
        assert_eq!(file_name("..."), "Collection");
        assert_eq!(file_name("con"), "Collection con");
        assert_eq!(file_name("Console"), "Console");
    }
}
