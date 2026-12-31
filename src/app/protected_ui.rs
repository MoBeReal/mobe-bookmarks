//! The protected folder: its place in the sidebar, the PIN, and moving things in and out.
//!
//! While it is open, it is drawn by a second `BookmarkApp` with its own library (`vault.rs`), in
//! place of the main one. The two never mix: everything that works on "all bookmarks" works on
//! those of one or the other.

use std::collections::HashSet;
use std::time::Duration;

use eframe::egui::{self, FontId, Key, RichText, Ui};

use super::{Action, BookmarkApp, DeleteTarget, Dialog, DropTarget, label_of, short};
use crate::db::{Bookmark, Id};
use crate::vault::{self, Lock, Unlocked, What};
use crate::widgets::{self, Icon, NavItem};
use crate::{offline, pictures, theme};

/// Setting: minutes without use after which the protected folder locks. 0: as soon as it is left.
const LOCK_AFTER: &str = "vault_lock";
const LOCK_CHOICES: [(i64, &str); 5] = [
    (0, "As soon as I leave it"),
    (1, "After 1 minute without use"),
    (5, "After 5 minutes without use"),
    (15, "After 15 minutes without use"),
    (30, "After 30 minutes without use"),
];

/// The protected folder while it is unlocked.
pub(super) struct OpenFolder {
    pub(super) app: Box<BookmarkApp>,
    key: Unlocked,
    /// It is what the window shows. Otherwise it is only unlocked.
    pub(super) showing: bool,
    /// When it was last used (unix seconds).
    pub(super) used: i64,
    /// Not saved again before this time, after that failed.
    retry_at: i64,
}

/// For the app that draws the protected folder.
pub(super) struct Inside {
    pub(super) name: String,
    /// What it needs from the main one.
    requests: Vec<Request>,
}

enum Request {
    Leave,
    Lock,
    Settings,
    MoveOut(What),
    /// Something is about to be deleted for good.
    BackUp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Step {
    SetUp,
    /// Shows the recovery code.
    Code,
    Pin,
    Forgot,
    Settings,
    ChangePin,
    NewCode,
    Delete,
}

pub(super) struct ProtectedForm {
    pub(super) step: Step,
    pub(super) name: String,
    pub(super) pin: String,
    pub(super) new_pin: String,
    /// The new PIN once more.
    pub(super) again: String,
    pub(super) code: String,
    /// The recovery code was written down.
    pub(super) noted: bool,
    pub(super) error: Option<String>,
    message: Option<&'static str>,
    focus_first: bool,
    /// To move in once it is open. Without it, the folder is shown.
    pub(super) pending: Option<What>,
    /// It was just set up, so it opens after this.
    fresh: bool,
}

impl ProtectedForm {
    fn new(step: Step) -> Self {
        ProtectedForm {
            step,
            name: String::new(),
            pin: String::new(),
            new_pin: String::new(),
            again: String::new(),
            code: String::new(),
            noted: false,
            error: None,
            message: None,
            focus_first: true,
            pending: None,
            fresh: false,
        }
    }

    fn go(&mut self, step: Step) {
        *self = ProtectedForm { name: std::mem::take(&mut self.name), pending: self.pending.take(), ..Self::new(step) };
    }

    /// The new PIN, if it is a good one and was typed the same twice.
    fn checked_pin(&mut self) -> Option<String> {
        let pin = self.new_pin.trim();
        self.error = if pin.chars().count() < vault::MIN_PIN {
            Some(format!("Use at least {} digits or letters.", vault::MIN_PIN))
        } else if pin != self.again.trim() {
            Some("The two aren\u{2019}t the same. Type it again.".into())
        } else {
            return Some(pin.to_string());
        };
        None
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::semibold(19.0)).color(theme::p().text));
    ui.add_space(6.0);
}

fn para(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(13.5).color(theme::p().text_2));
}

fn pin_field(ui: &mut Ui, label: &str, value: &mut String) -> egui::Response {
    widgets::field_label(ui, label);
    ui.add(
        egui::TextEdit::singleline(value)
            .password(true)
            .desired_width(260.0)
            .margin(egui::Margin::symmetric(10, 7))
            .background_color(theme::p().field_bg),
    )
}

fn link(ui: &mut Ui, text: &str) -> bool {
    let text = RichText::new(text).size(13.0).color(theme::p().accent_text);
    ui.add(egui::Button::new(text).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

impl BookmarkApp {
    // ---- in the main app ----------------------------------------------------------

    /// What the protected folder is called, whether or not it exists yet.
    pub(super) fn protected_name(&self) -> &str {
        self.vault_name.as_deref().unwrap_or(vault::DEFAULT_NAME)
    }

    /// Its row in the sidebar.
    pub(super) fn protected_row(&self, ui: &mut Ui, drag: Option<&super::Drag>, actions: &mut Vec<Action>) {
        let target = DropTarget::Protected;
        let open = self.vault.is_some();
        let r = widgets::nav_item(
            ui,
            NavItem {
                icon: if open { Icon::Unlocked } else { Icon::Locked },
                label: self.protected_name(),
                // How much is in it is nobody's business either.
                count: None,
                selected: false,
                indent: 0.0,
                chevron: None,
                danger: false,
                drop_ok: self.accepts(drag, target),
            },
        );
        self.handle_drop(&r.row, target, actions);
        let tip = match (&self.vault_name, open) {
            (None, _) => "A folder that opens with a PIN. What is in it shows nowhere else.",
            (_, true) => "Unlocked. Ctrl+L locks it.",
            _ => "Opens with your PIN",
        };
        let row = r.row.on_hover_text(tip);
        if row.clicked() {
            actions.push(Action::OpenProtected);
        }
        if self.vault_name.is_some() {
            row.context_menu(|ui| {
                if ui.button("Open…").clicked() {
                    actions.push(Action::OpenProtected);
                }
                if open && ui.button("Lock now").clicked() {
                    actions.push(Action::LockProtected);
                }
                ui.separator();
                if ui.button("Protected folder settings…").clicked() {
                    actions.push(Action::ProtectedSettings);
                }
            });
        }
    }

    /// In "Move to" menus: into the protected folder, or out of it.
    pub(super) fn protect_menu(&self, ui: &mut Ui, what: What, actions: &mut Vec<Action>) {
        if self.inside.is_some() {
            if ui
                .button("Out of the protected folder")
                .on_hover_text("Back to your other bookmarks, where they can be seen without the PIN")
                .clicked()
            {
                actions.push(Action::Unprotect(what));
            }
        } else if ui.button(format!("{}…", short(self.protected_name()))).on_hover_text("Needs your PIN").clicked() {
            actions.push(Action::Protect(what));
        }
    }

    pub(super) fn open_protected(&mut self) {
        match &mut self.vault {
            Some(v) => {
                v.showing = true;
                v.used = now();
                // Settings may have changed since.
                v.app.theme_choice = self.theme_choice;
                v.app.show_icons = self.show_icons;
                v.app.clean_links = self.clean_links;
                v.app.applied_dark = None;
                self.selected.clear();
            }
            None => self.ask_pin(None),
        }
    }

    fn ask_pin(&mut self, pending: Option<What>) {
        let step = if self.vault_name.is_some() { Step::Pin } else { Step::SetUp };
        let name = self.protected_name().to_string();
        self.dialog = Some(Dialog::Protected(Box::new(ProtectedForm { name, pending, ..ProtectedForm::new(step) })));
    }

    pub(super) fn protected_settings(&mut self) {
        let name = self.protected_name().to_string();
        self.dialog = Some(Dialog::Protected(Box::new(ProtectedForm { name, ..ProtectedForm::new(Step::Settings) })));
    }

    /// Bookmarks and notes (not those in the Trash) that this is about.
    fn items_of(&self, what: &What) -> Vec<&Bookmark> {
        match what {
            What::Items(ids) => ids.iter().filter_map(|id| self.lib.bookmark(*id)).collect(),
            What::Folder(id) => {
                let folders: HashSet<Id> = self.lib.descendants(*id).into_iter().collect();
                self.lib.items().filter(|b| b.folder_id.is_some_and(|f| folders.contains(&f))).collect()
            }
        }
    }

    fn name_of(&self, what: &What) -> String {
        match what {
            What::Items(ids) => match self.items_of(what)[..] {
                [one] => format!("\u{201C}{}\u{201D}", short(one.name())),
                _ => self.label_of(ids),
            },
            What::Folder(id) => {
                let name = self.lib.folder(*id).map(|f| short(&f.name)).unwrap_or_default();
                format!("The folder \u{201C}{name}\u{201D}")
            }
        }
    }

    /// What moving these to the other side loses: their places in collections, and connections to
    /// what stays behind.
    fn left_behind(&self, what: &What) -> Option<String> {
        let ids: HashSet<Id> = self.items_of(what).iter().map(|b| b.id).collect();
        let collections: Vec<&str> = self
            .lib
            .collections
            .iter()
            .filter(|c| c.items.iter().any(|i| i.bookmark.is_some_and(|b| ids.contains(&b))))
            .map(|c| c.name.as_str())
            .collect();
        let connected = self.items_of(what).iter().any(|b| b.connected.iter().any(|c| !ids.contains(c)));
        let mut parts = Vec::new();
        match collections[..] {
            [] => {}
            [one] => parts.push(format!("taken out of the collection \u{201C}{}\u{201D}", short(one))),
            _ => parts.push(format!("taken out of {} collections", collections.len())),
        }
        if connected {
            parts.push("disconnected from what stays behind".into());
        }
        (!parts.is_empty()).then(|| format!("On the way, this is {}.", parts.join(" and ")))
    }

    /// Moves something in, after asking for the PIN if it is locked.
    pub(super) fn protect(&mut self, what: What) {
        if self.vault.is_none() {
            self.ask_pin(Some(what));
        } else if let Some(lost) = self.left_behind(&what) {
            self.confirm_move(what, &lost);
        } else {
            self.move_in(&what);
        }
    }

    fn confirm_move(&mut self, what: What, lost: &str) {
        let name = self.name_of(&what);
        let to = if self.inside.is_some() {
            "out of the protected folder".to_string()
        } else {
            format!("to \u{201C}{}\u{201D}", self.protected_name())
        };
        self.dialog = Some(Dialog::Confirm {
            title: format!("Move {to}?"),
            message: format!("{name} will move {to}. {lost}"),
            confirm: "Move".into(),
            target: DeleteTarget::Moving,
            alt: None,
        });
        self.moving = Some(what);
    }

    /// Asked for in the "Move?" question, and confirmed.
    pub(super) fn move_confirmed(&mut self) {
        let Some(what) = self.moving.take() else { return };
        match &mut self.inside {
            Some(inside) => inside.requests.push(Request::MoveOut(what)),
            None => self.move_in(&what),
        }
    }

    pub(super) fn move_in(&mut self, what: &What) {
        let name = self.name_of(what);
        let items = self.items_of(what);
        let ids: HashSet<Id> = items.iter().map(|b| b.id).collect();
        let count = label_of(items.into_iter());
        let copies = self.db.offline_copies().unwrap_or_default();
        let before: Vec<Bookmark> = self.lib.bookmarks.iter().chain(&self.lib.trash_bookmarks).cloned().collect();
        let Some(v) = &mut self.vault else { return };
        if let Err(e) = self.db.move_into_vault(&mut v.key, &mut v.app.db, what) {
            // On disk nothing has changed: what is in memory is no longer the same as that.
            self.vault = None;
            self.notify_error(e);
            return;
        }
        v.used = now();
        v.app.reload();
        // Undoing something from before would mix up the two.
        v.app.forget_undo();
        self.forget_undo();
        self.browser_seen = self.db.setting(crate::bridge::LAST_SAVED_SETTING);
        self.reload();
        self.offline = self.db.offline_copies().unwrap_or_default();
        self.page_words.stale = true;

        // Copies of the pages and their pictures are files anyone can open.
        let dir = offline::folder(self.db.path());
        for file in copies.iter().filter(|(id, _)| !self.offline.contains_key(id)).filter_map(|(_, c)| c.file.as_ref())
        {
            let _ = std::fs::remove_file(dir.join(file));
        }
        let left: HashSet<&str> =
            self.lib.bookmarks.iter().chain(&self.lib.trash_bookmarks).map(|b| b.url.as_str()).collect();
        for b in before.iter().filter(|b| !left.contains(b.url.as_str())) {
            pictures::forget(&pictures::folder(self.db.path()), &b.url);
        }
        self.offline_requested.retain(|id| !ids.contains(id));
        self.new_broken.retain(|id| !ids.contains(id));
        self.save_new_broken();

        let to = self.protected_name();
        self.notify(match what {
            What::Folder(_) => format!("{name} moved to {to}  ·  {count}"),
            _ => format!("{name} moved to {to}"),
        });
    }

    /// Locks the protected folder: what is in it is no longer in memory.
    pub(super) fn lock_protected(&mut self) {
        let Some(v) = &mut self.vault else { return };
        v.app.keep_what_is_written();
        // If it can't be saved now, it stays open rather than losing something.
        if self.save_protected(true) {
            self.vault = None;
            self.applied_dark = None;
            self.notify(format!("{} is locked", self.protected_name()));
        }
    }

    fn lock_minutes(&self) -> i64 {
        self.db.setting(LOCK_AFTER).and_then(|s| s.parse().ok()).unwrap_or(5)
    }

    /// Locks it when it hasn't been used for a while. Checked before anything of it is drawn.
    fn lock_when_idle(&mut self, ctx: &egui::Context) {
        let after = self.lock_minutes() * 60;
        let Some(v) = &mut self.vault else { return };
        let idle = now() - v.used;
        // "As soon as I leave it": also when it is left alone for a long time.
        let after = if after == 0 && v.showing { 5 * 60 } else { after };
        // A clock that was set back doesn't keep it open.
        if idle >= after || idle < -60 {
            self.lock_protected();
            return;
        }
        if v.showing && ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving()) {
            v.used = now();
        }
        ctx.request_repaint_after(Duration::from_secs((after - idle).max(1) as u64));
    }

    /// Writes changes in it to disk. Returns false if that failed: it is tried again soon.
    fn save_protected(&mut self, at_once: bool) -> bool {
        let Some(v) = &mut self.vault else { return true };
        if !crate::db::Db::vault_changed(&v.key, &v.app.db) || (!at_once && now() < v.retry_at) {
            return true;
        }
        match self.db.save_vault(&mut v.key, &mut v.app.db, |_| Ok(())) {
            Ok(()) => true,
            Err(e) if self.db.vault_replaced(&v.key) => {
                // What is on disk is newer. This copy can never be saved.
                self.vault = None;
                self.applied_dark = None;
                self.notify_error(e);
                false
            }
            Err(e) => {
                v.used = now();
                v.retry_at = v.used + 5;
                v.app.notify_error(e.clone());
                if !v.showing {
                    self.notify_error(e);
                }
                false
            }
        }
    }

    /// Draws the protected folder in place of everything else, if it is open. Returns whether it did.
    pub(super) fn draw_protected(&mut self, ui: &mut Ui) -> bool {
        let ctx = ui.ctx().clone();
        self.lock_when_idle(&ctx);
        let Some(v) = self.vault.as_mut().filter(|v| v.showing) else { return false };
        v.app.draw(ui);
        let requests = v.app.inside.as_mut().map(|i| std::mem::take(&mut i.requests)).unwrap_or_default();
        // The backup is of how it was before.
        if requests.iter().any(|r| matches!(r, Request::BackUp)) {
            self.backup_before(crate::backups::Reason::BeforeDeletingForever);
        }
        self.save_protected(false);
        for request in requests {
            match request {
                Request::BackUp => {}
                Request::Leave => self.leave_protected(),
                Request::Lock => self.lock_protected(),
                Request::Settings => {
                    self.leave_protected();
                    self.protected_settings();
                }
                Request::MoveOut(what) => self.move_out(&what),
            }
        }
        if self.vault.as_ref().is_none_or(|v| !v.showing) {
            ctx.request_repaint();
        }
        true
    }

    fn leave_protected(&mut self) {
        egui::DragAndDrop::clear_payload(&self.ctx);
        self.applied_dark = None;
        if self.lock_minutes() == 0 {
            self.lock_protected();
        } else if let Some(v) = &mut self.vault {
            v.showing = false;
            v.used = now();
        }
    }

    fn move_out(&mut self, what: &What) {
        let Some(v) = &mut self.vault else { return };
        let name = v.app.name_of(what);
        let to = match what {
            What::Folder(_) => "your other folders",
            What::Items(ids) if v.app.links_in(ids).is_empty() => "Notes",
            What::Items(_) => "Unsorted",
        };
        if let Err(e) = self.db.move_out_of_vault(&mut v.key, &mut v.app.db, what) {
            self.vault = None;
            self.applied_dark = None;
            self.notify_error(e);
            return;
        }
        v.app.reload();
        v.app.forget_undo();
        v.app.notify(format!("{name} moved out, to {to}"));
        self.forget_undo();
        self.reload();
        self.expanded.extend(self.lib.folders.iter().map(|f| f.id));
    }

    fn unlock(&mut self, lock: Lock, secret: &str, show: bool) -> Result<(), String> {
        let (key, db) = self.db.open_vault(lock, secret).map_err(|e| e.to_string())?;
        self.use_vault(key, db, show);
        Ok(())
    }

    fn use_vault(&mut self, key: Unlocked, db: crate::db::Db, show: bool) {
        let mut app = Box::new(BookmarkApp::build(&self.ctx, db));
        app.inside = Some(Inside { name: self.protected_name().to_string(), requests: Vec::new() });
        // These would put pages and pictures in ordinary files, or work while nobody looks.
        app.show_pictures = false;
        app.offline_on = false;
        app.auto_check = false;
        app.page_words.stale = false;
        self.vault = Some(OpenFolder { app, key, showing: false, used: now(), retry_at: 0 });
        if show {
            self.open_protected();
        }
    }

    // ---- in the app that draws the protected folder ---------------------------------

    /// Asks the main app for a backup. Returns false if this is the main app.
    pub(super) fn back_up_outside(&mut self) -> bool {
        let Some(inside) = &mut self.inside else { return false };
        inside.requests.push(Request::BackUp);
        true
    }

    fn request(&mut self, r: Request) {
        if let Some(inside) = &mut self.inside {
            inside.requests.push(r);
        }
    }

    pub(super) fn leave(&mut self) {
        self.request(Request::Leave);
    }

    /// From either app.
    pub(super) fn lock_now(&mut self) {
        if self.inside.is_some() { self.request(Request::Lock) } else { self.lock_protected() }
    }

    pub(super) fn open_protected_settings(&mut self) {
        if self.inside.is_some() { self.request(Request::Settings) } else { self.protected_settings() }
    }

    pub(super) fn unprotect(&mut self, what: What) {
        match self.left_behind(&what) {
            Some(lost) => self.confirm_move(what, &lost),
            None => self.request(Request::MoveOut(what)),
        }
    }

    /// Before it locks by itself: saves the note or bookmark that is being written.
    fn keep_what_is_written(&mut self) {
        let Some(Dialog::Bookmark(mut f)) = self.dialog.take() else { return };
        if !self.is_changed(&f) || (f.title.trim().is_empty() && f.notes.trim().is_empty() && f.url.trim().is_empty()) {
            return;
        }
        if f.note {
            self.save_note(&mut f);
        } else if !self.save_bookmark(&mut f) {
            // Without an address it can only be a note.
            f.note = f.id.is_none();
            self.save_note(&mut f);
        }
    }

    // ---- dialogs --------------------------------------------------------------------

    /// Returns true when the dialog should close.
    pub(super) fn protected_dialog(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        ui.set_width(440.0);
        let done = match f.step {
            Step::SetUp => self.set_up_step(ui, f),
            Step::Code => self.code_step(ui, f),
            Step::Pin => self.pin_step(ui, f),
            Step::Forgot => self.forgot_step(ui, f),
            Step::Settings => self.settings_step(ui, f),
            Step::ChangePin => self.change_pin_step(ui, f),
            Step::NewCode => self.new_code_step(ui, f),
            Step::Delete => self.delete_step(ui, f),
        };
        // Moved in only once the dialog is gone: that may ask something of its own.
        if done && let Some(what) = f.pending.take() {
            self.after_dialog = Some(what);
        }
        done
    }

    /// The error, then Cancel and `confirm`. Returns (cancel, confirm).
    fn protected_buttons(ui: &mut Ui, f: &ProtectedForm, confirm: &str, danger: bool) -> (bool, bool) {
        if let Some(e) = &f.error {
            ui.add_space(8.0);
            ui.label(RichText::new(e).size(13.0).color(theme::p().danger));
        }
        let (cancel, ok) = Self::dialog_buttons(ui, confirm, danger);
        (cancel, ok || (!danger && ui.input(|i| i.key_pressed(Key::Enter))))
    }

    fn what_moves(&self, ui: &mut Ui, f: &ProtectedForm) {
        let Some(what) = &f.pending else { return };
        ui.add_space(4.0);
        let lost = self.left_behind(what).map(|l| format!(" {l}")).unwrap_or_default();
        para(ui, &format!("{} will move there.{lost}", self.name_of(what)));
    }

    fn focus(f: &mut ProtectedForm, field: &egui::Response) {
        if std::mem::take(&mut f.focus_first) {
            field.request_focus();
        }
    }

    fn set_up_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Set up a protected folder");
        para(
            ui,
            "A folder that only opens with a PIN. The bookmarks and notes in it don\u{2019}t show anywhere else: \
             not in lists, searches, counts, exports or the browser extension. They are encrypted, in your backups too.",
        );
        self.what_moves(ui, f);
        ui.add_space(4.0);
        widgets::field_label(ui, "Name (this one can be seen)");
        widgets::text_field(ui, &mut f.name, vault::DEFAULT_NAME, 260.0);
        let pin = pin_field(ui, "PIN: at least 4 digits or letters. Longer is safer.", &mut f.new_pin);
        Self::focus(f, &pin);
        pin_field(ui, "The PIN again", &mut f.again);
        ui.add_space(8.0);
        ui.label(
            RichText::new(
                "Backups made before today still have what you move here, without protection. The app replaces them \
                 with newer ones over time.",
            )
            .size(12.5)
            .color(theme::p().text_3),
        );
        let (cancel, ok) = Self::protected_buttons(ui, f, "Set up", false);
        if cancel {
            f.pending = None;
            return true;
        }
        if ok && let Some(pin) = f.checked_pin() {
            let name = if f.name.trim().is_empty() { vault::DEFAULT_NAME } else { f.name.trim() }.to_string();
            match self.db.create_vault(&name, &pin) {
                Ok((key, db, code)) => {
                    self.vault_name = Some(name);
                    self.use_vault(key, db, false);
                    f.go(Step::Code);
                    f.code = code;
                    f.fresh = true;
                }
                Err(e) => f.error = Some(e),
            }
        }
        false
    }

    fn code_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Write down this recovery code");
        para(
            ui,
            "If you forget your PIN, this code is the only way to set a new one. Without either, nobody can open the \
             folder again, and what is in it is lost. Keep it somewhere other than this app.",
        );
        ui.add_space(12.0);
        egui::Frame::new().fill(theme::p().field_bg).corner_radius(8).inner_margin(14).show(ui, |ui| {
            ui.set_width(412.0);
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Label::new(RichText::new(&f.code).font(FontId::monospace(18.0)).color(theme::p().text))
                        .selectable(true),
                );
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, "Copy").clicked() {
                ui.ctx().copy_text(f.code.clone());
                f.message = Some("Copied");
            }
            if let Some(m) = f.message {
                ui.label(RichText::new(m).size(13.0).color(theme::p().success));
            }
        });
        ui.add_space(8.0);
        widgets::checkbox(ui, &mut f.noted, "I have written it down");
        if f.noted {
            f.error = None;
        }
        if let Some(e) = &f.error {
            ui.add_space(6.0);
            ui.label(RichText::new(e).size(13.0).color(theme::p().danger));
        }
        ui.add_space(14.0);
        let mut done = false;
        ui.vertical_centered(|ui| done = widgets::primary_button(ui, "Done").clicked());
        if done && !f.noted {
            f.error = Some("Write it down first, then tick the box.".into());
            return false;
        }
        if done && f.fresh && f.pending.is_none() {
            self.open_protected();
        }
        done
    }

    fn pin_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, &format!("Open \u{201C}{}\u{201D}", short(&f.name)));
        self.what_moves(ui, f);
        let pin = pin_field(ui, "PIN", &mut f.pin);
        Self::focus(f, &pin);
        ui.add_space(6.0);
        if link(ui, "Forgot your PIN?") {
            f.go(Step::Forgot);
            return false;
        }
        let (cancel, ok) = Self::protected_buttons(ui, f, if f.pending.is_some() { "Move" } else { "Open" }, false);
        if cancel {
            f.pending = None;
            return true;
        }
        if ok {
            match self.unlock(Lock::Pin, &f.pin, f.pending.is_none()) {
                Ok(()) => return true,
                Err(e) => f.error = Some(e),
            }
            f.pin.clear();
            f.focus_first = true;
        }
        false
    }

    fn forgot_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Set a new PIN");
        para(ui, "Type the recovery code you wrote down when you set up the folder.");
        widgets::field_label(ui, "Recovery code");
        let code = widgets::text_field(ui, &mut f.code, "XXXX-XXXX-XXXX-XXXX-XXXX", 260.0);
        Self::focus(f, &code);
        pin_field(ui, "New PIN", &mut f.new_pin);
        pin_field(ui, "The new PIN again", &mut f.again);
        ui.add_space(8.0);
        if link(ui, "I don\u{2019}t have the code either") {
            f.go(Step::Delete);
            return false;
        }
        let (cancel, ok) = Self::protected_buttons(ui, f, "Set new PIN", false);
        if cancel {
            f.pending = None;
            return true;
        }
        if ok && let Some(pin) = f.checked_pin() {
            let changed = self.db.change_pin(Lock::RecoveryCode, &f.code, &pin).map_err(|e| e.to_string());
            match changed.and_then(|_| self.unlock(Lock::Pin, &pin, f.pending.is_none())) {
                Ok(()) => return true,
                Err(e) => f.error = Some(e),
            }
        }
        false
    }

    fn settings_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Protected folder settings");
        widgets::field_label(ui, "Name (this one can be seen)");
        if widgets::text_field(ui, &mut f.name, vault::DEFAULT_NAME, 260.0).changed() && !f.name.trim().is_empty() {
            let name = f.name.trim().to_string();
            match self.db.rename_vault(&name) {
                Ok(()) => {
                    if let Some(inside) = self.vault.as_mut().and_then(|v| v.app.inside.as_mut()) {
                        inside.name = name.clone();
                    }
                    self.vault_name = Some(name);
                }
                Err(e) => f.error = Some(format!("Could not save: {e}")),
            }
        }
        widgets::field_label(ui, "Lock it");
        let minutes = self.lock_minutes();
        let label = LOCK_CHOICES.iter().find(|c| c.0 == minutes).map_or("", |c| c.1);
        egui::ComboBox::from_id_salt("lock_after").selected_text(label).width(260.0).show_ui(ui, |ui| {
            for (n, label) in LOCK_CHOICES {
                if ui.selectable_label(n == minutes, label).clicked()
                    && let Err(e) = self.db.set_setting(LOCK_AFTER, &n.to_string())
                {
                    f.error = Some(format!("Could not save the setting: {e}"));
                }
            }
        });
        ui.add_space(12.0);
        let mut next = None;
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, "Change PIN…").clicked() {
                next = Some(Step::ChangePin);
            }
            if widgets::ghost_button(ui, "New recovery code…").clicked() {
                next = Some(Step::NewCode);
            }
            if widgets::ghost_button(ui, "Delete…").clicked() {
                next = Some(Step::Delete);
            }
        });
        if let Some(m) = f.message {
            ui.add_space(8.0);
            ui.label(RichText::new(m).size(13.0).color(theme::p().success));
        }
        if let Some(e) = &f.error {
            ui.add_space(8.0);
            ui.label(RichText::new(e).size(13.0).color(theme::p().danger));
        }
        ui.add_space(14.0);
        let mut close = false;
        ui.vertical_centered(|ui| close = widgets::ghost_button(ui, "Close").clicked());
        if let Some(step) = next {
            f.go(step);
        }
        close
    }

    fn change_pin_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Change PIN");
        let pin = pin_field(ui, "PIN until now", &mut f.pin);
        Self::focus(f, &pin);
        pin_field(ui, "New PIN: at least 4 digits or letters. Longer is safer.", &mut f.new_pin);
        pin_field(ui, "The new PIN again", &mut f.again);
        ui.add_space(6.0);
        para(ui, "Your recovery code stays the same. Older backups still open with the PIN they had.");
        let (cancel, ok) = Self::protected_buttons(ui, f, "Change PIN", false);
        if cancel {
            f.go(Step::Settings);
        } else if ok && let Some(new) = f.checked_pin() {
            match self.db.change_pin(Lock::Pin, &f.pin, &new) {
                Ok(()) => {
                    f.go(Step::Settings);
                    f.message = Some("\u{2713} PIN changed");
                }
                Err(e) => f.error = Some(e.to_string()),
            }
        }
        false
    }

    fn new_code_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "New recovery code");
        para(ui, "For when you lost the one you have, or someone else saw it. The old one stops working.");
        let pin = pin_field(ui, "PIN", &mut f.pin);
        Self::focus(f, &pin);
        let (cancel, ok) = Self::protected_buttons(ui, f, "Make a new code", false);
        if cancel {
            f.go(Step::Settings);
        } else if ok {
            match self.db.change_code(&f.pin) {
                Ok(code) => {
                    f.go(Step::Code);
                    f.code = code;
                }
                Err(e) => f.error = Some(e.to_string()),
            }
        }
        false
    }

    fn delete_step(&mut self, ui: &mut Ui, f: &mut ProtectedForm) -> bool {
        heading(ui, "Delete the protected folder?");
        para(
            ui,
            "Everything in it will be deleted, also its Trash. To keep something, open the folder first and move it out.\
             \n\nA backup is made before, which still has the folder. It opens with the same PIN or recovery code, so \
             without those, what is in it can\u{2019}t be brought back.",
        );
        ui.add_space(8.0);
        widgets::checkbox(ui, &mut f.noted, "Delete everything in it");
        let (cancel, ok) = Self::protected_buttons(ui, f, "Delete folder", true);
        if cancel {
            f.pending = None;
            return true;
        }
        if !ok {
            return false;
        }
        if !f.noted {
            f.error = Some("Tick the box first.".into());
            return false;
        }
        // Without the backup it would be gone for good.
        if let Err(e) = crate::backups::make(&self.db, crate::backups::Reason::BeforeDeletingForever) {
            f.error = Some(format!("{e}. Nothing was deleted."));
            return false;
        }
        self.second_copy.start(&self.db);
        self.vault = None;
        match self.db.delete_vault() {
            Ok(()) => {
                self.vault_name = None;
                f.pending = None;
                self.notify("Protected folder deleted");
                true
            }
            Err(e) => {
                f.error = Some(format!("Could not delete it: {e}"));
                false
            }
        }
    }
}
