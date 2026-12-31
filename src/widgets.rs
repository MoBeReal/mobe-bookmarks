//! Small custom-painted widgets that give the app its look.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Galley, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, Vec2, text::LayoutJob,
};
use std::sync::Arc;

use crate::theme;

/// Lays out one line of text, cutting it with "…" if it is wider than `max_width`.
pub fn truncated(ui: &Ui, text: &str, font: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(10.0));
    ui.fonts_mut(|f| f.layout_job(job))
}

pub fn text_galley(ui: &Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, color))
}

/// Width a pill with this text will take.
pub fn pill_width(ui: &Ui, text: &str) -> f32 {
    text_galley(ui, text, FontId::proportional(12.0), Color32::BLACK).size().x + 18.0
}

/// Paints a rounded "pill" (tag or status badge) at `rect`.
pub fn paint_pill(ui: &Ui, rect: Rect, text: &str, bg: Color32, fg: Color32, outline: bool) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(255), bg);
    if outline {
        p.rect_stroke(rect, CornerRadius::same(255), Stroke::new(1.5, fg), StrokeKind::Inside);
    }
    let g = text_galley(ui, text, FontId::proportional(12.0), fg);
    p.galley(rect.center() - g.size() / 2.0, g, fg);
}

/// A clickable pill laid out in the current flow.
pub fn pill(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, selected: bool) -> Response {
    pill_ex(ui, text, bg, fg, selected, false)
}

/// Like `pill`, and highlighted when something it accepts is dragged over it.
pub fn pill_ex(ui: &mut Ui, text: &str, bg: Color32, fg: Color32, selected: bool, drop_ok: bool) -> Response {
    let size = Vec2::new(pill_width(ui, text), 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let drop_hover = drop_ok && resp.contains_pointer();
    let bg = if (resp.hovered() && !selected) || drop_hover { blend(bg, fg, 0.12) } else { bg };
    paint_pill(ui, rect, text, bg, fg, selected || drop_hover);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Square tile with the site's first letter, used in place of a favicon for now.
pub fn paint_letter_tile(ui: &Ui, rect: Rect, letter: char, bg: Color32, fg: Color32) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, letter.to_uppercase().to_string(), theme::semibold(15.0), fg);
}

/// The tile of a note.
pub fn paint_note_tile(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, CornerRadius::same(8), theme::p().warning_bg);
    paint_icon(ui.painter(), rect.center(), Icon::Note, theme::p().warning);
}

/// Filled accent button for the main action of a view.
pub fn primary_button(ui: &mut Ui, text: &str) -> Response {
    filled_button(ui, text, theme::p().accent, theme::p().accent_hover)
}

/// Red button for confirming a delete.
pub fn danger_button(ui: &mut Ui, text: &str) -> Response {
    filled_button(ui, text, theme::p().danger, blend(theme::p().danger, Color32::BLACK, 0.15))
}

fn filled_button(ui: &mut Ui, text: &str, fill: Color32, hover: Color32) -> Response {
    let font = theme::semibold(14.0);
    let g = text_galley(ui, text, font, Color32::WHITE);
    let size = Vec2::new(g.size().x + 28.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() { hover } else { fill };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, Color32::WHITE);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Quiet button: text only, light background on hover.
pub fn ghost_button(ui: &mut Ui, text: &str) -> Response {
    let g = text_galley(ui, text, FontId::proportional(14.0), theme::p().text);
    let size = Vec2::new(g.size().x + 24.0, 34.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() { theme::p().hover } else { theme::p().field_bg };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().galley(rect.center() - g.size() / 2.0, g, theme::p().text);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// A quiet button that opens a menu.
pub fn ghost_menu(ui: &mut Ui, text: &str, menu: impl FnOnce(&mut Ui)) {
    let button = ghost_button(ui, text);
    egui::Popup::menu(&button).show(menu);
}

/// Small square icon button (e.g. the "+" next to a sidebar section).
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), theme::p().hover);
    }
    let color = if resp.hovered() { theme::p().text } else { theme::p().text_2 };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, FontId::proportional(15.0), color);
    resp.on_hover_text(tooltip).on_hover_cursor(CursorIcon::PointingHand)
}

pub struct SectionHeader {
    /// The whole header row (used as a drop target).
    pub row: Response,
    pub add: Option<Response>,
}

/// Muted caption above a sidebar section, with an optional "+" button on the right.
/// `drop_ok` highlights the row when something it accepts is dragged over it.
pub fn section_header(ui: &mut Ui, label: &str, add_tooltip: Option<&str>, drop_ok: bool) -> SectionHeader {
    ui.add_space(14.0);
    let mut add = None;
    let inner = ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(egui::RichText::new(label).size(12.0).color(theme::p().text_3));
        if let Some(tip) = add_tooltip {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                add = Some(icon_button(ui, "+", tip));
            });
        }
    });
    let rect = inner.response.rect.expand2(Vec2::new(0.0, 3.0));
    let key = label.split_whitespace().next().unwrap_or(label);
    let row = ui.interact(rect, ui.scope_id().with(("section", key)), Sense::hover());
    if drop_ok && row.contains_pointer() {
        ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5, theme::p().accent), StrokeKind::Inside);
    }
    SectionHeader { row, add }
}

/// Small line icons painted with shapes, so they look crisp at any size.
#[derive(Clone, Copy)]
pub enum Icon {
    Bookmark,
    Clock,
    Inbox,
    Folder,
    FolderOpen,
    Pencil,
    External,
    Copies,
    Import,
    Trash,
    Restore,
    Unlink,
    Theme,
    Export,
    Browser,
    Calendar,
    Settings,
    Search,
    Note,
    /// The two ways to show a list.
    Rows,
    Cards,
    Board,
    /// Takes something away without deleting it.
    Cross,
    /// Padlocks, closed and open.
    Locked,
    Unlocked,
    /// A clock that runs backwards.
    History,
    /// An arrow to the left.
    Back,
    /// A square of this colour, for collections.
    Swatch(Color32),
}

/// A small button at the right of a row. `quiet` ones are always there, so they are drawn lighter.
pub fn row_button(ui: &Ui, center: Pos2, id: egui::Id, icon: Icon, tip: &str, quiet: bool) -> bool {
    let r = Rect::from_center_size(center, Vec2::splat(28.0));
    let resp = ui.interact(r, id, Sense::click()).on_hover_text(tip);
    let p = theme::p();
    let color = match (resp.hovered(), icon) {
        (true, Icon::Trash) => p.danger,
        (true, _) => p.text,
        (false, _) if quiet => p.text_3,
        (false, _) => p.text_2,
    };
    if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(6), p.border);
    }
    paint_icon(ui.painter(), center, icon, color);
    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn paint_icon(p: &egui::Painter, c: Pos2, icon: Icon, color: Color32) {
    let st = Stroke::new(1.4, color);
    let pt = |x: f32, y: f32| Pos2::new(c.x + x, c.y + y);
    match icon {
        Icon::Bookmark => {
            p.add(egui::Shape::closed_line(
                vec![pt(-4.5, -6.5), pt(4.5, -6.5), pt(4.5, 6.5), pt(0.0, 3.0), pt(-4.5, 6.5)],
                st,
            ));
        }
        Icon::Clock => {
            p.circle_stroke(c, 6.5, st);
            p.line_segment([c, pt(0.0, -4.0)], st);
            p.line_segment([c, pt(3.0, 1.5)], st);
        }
        Icon::Inbox => {
            p.add(egui::Shape::closed_line(
                vec![pt(-7.0, -1.0), pt(-4.5, -6.0), pt(4.5, -6.0), pt(7.0, -1.0), pt(7.0, 6.0), pt(-7.0, 6.0)],
                st,
            ));
            p.add(egui::Shape::line(
                vec![pt(-7.0, -1.0), pt(-3.0, -1.0), pt(-2.0, 1.5), pt(2.0, 1.5), pt(3.0, -1.0), pt(7.0, -1.0)],
                st,
            ));
        }
        Icon::Folder | Icon::FolderOpen => {
            let outline =
                vec![pt(-7.0, -5.5), pt(-2.5, -5.5), pt(-1.0, -3.5), pt(7.0, -3.5), pt(7.0, 5.5), pt(-7.0, 5.5)];
            if matches!(icon, Icon::FolderOpen) {
                p.add(egui::Shape::convex_polygon(
                    vec![pt(-7.0, -1.0), pt(7.0, -1.0), pt(7.0, 5.5), pt(-7.0, 5.5)],
                    color.gamma_multiply(0.25),
                    Stroke::NONE,
                ));
            }
            p.add(egui::Shape::closed_line(outline, st));
            p.line_segment([pt(-7.0, -1.0), pt(7.0, -1.0)], st);
        }
        Icon::Pencil => {
            let st = Stroke::new(1.5, color);
            p.add(egui::Shape::closed_line(
                vec![pt(3.0, -6.0), pt(6.0, -3.0), pt(-3.5, 6.5), pt(-6.5, 6.5), pt(-6.5, 3.5)],
                st,
            ));
            p.line_segment([pt(1.0, -4.0), pt(4.0, -1.0)], st);
        }
        Icon::Copies => {
            p.rect_stroke(
                Rect::from_min_max(pt(-6.5, -3.5), pt(3.5, 6.5)),
                CornerRadius::same(2),
                st,
                StrokeKind::Middle,
            );
            p.add(egui::Shape::line(
                vec![pt(-3.5, -4.0), pt(-3.5, -6.5), pt(6.5, -6.5), pt(6.5, 3.5), pt(4.0, 3.5)],
                st,
            ));
        }
        Icon::Import => {
            p.line_segment([pt(0.0, -7.0), pt(0.0, 2.5)], st);
            p.add(egui::Shape::line(vec![pt(-3.5, -1.0), pt(0.0, 2.5), pt(3.5, -1.0)], st));
            p.add(egui::Shape::line(vec![pt(-6.5, 1.5), pt(-6.5, 6.5), pt(6.5, 6.5), pt(6.5, 1.5)], st));
        }
        Icon::Locked | Icon::Unlocked => {
            let body = Rect::from_min_max(pt(-5.5, -0.5), pt(5.5, 6.5));
            p.rect_stroke(body, CornerRadius::same(2), st, StrokeKind::Middle);
            // Open, the shackle is up and its right end is free.
            let (up, right) = if matches!(icon, Icon::Unlocked) { (1.5, -2.5) } else { (0.0, -0.5) };
            let mut shackle = vec![pt(-3.2, -0.5)];
            shackle.extend((0..=10).map(|i| {
                let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
                pt(3.2 * a.cos(), -3.3 - up + 3.2 * a.sin())
            }));
            shackle.push(pt(3.2, right - up));
            p.add(egui::Shape::line(shackle, st));
            p.circle_filled(pt(0.0, 3.0), 1.2, color);
        }
        Icon::Back => {
            p.line_segment([pt(-6.0, 0.0), pt(6.0, 0.0)], st);
            p.add(egui::Shape::line(vec![pt(-2.0, -4.0), pt(-6.0, 0.0), pt(-2.0, 4.0)], st));
        }
        Icon::Cross => {
            p.line_segment([pt(-4.5, -4.5), pt(4.5, 4.5)], st);
            p.line_segment([pt(-4.5, 4.5), pt(4.5, -4.5)], st);
        }
        Icon::Trash => {
            p.line_segment([pt(-6.5, -4.5), pt(6.5, -4.5)], st);
            p.add(egui::Shape::line(vec![pt(-2.5, -4.5), pt(-2.0, -6.5), pt(2.0, -6.5), pt(2.5, -4.5)], st));
            p.add(egui::Shape::line(vec![pt(-5.0, -4.5), pt(-4.2, 6.5), pt(4.2, 6.5), pt(5.0, -4.5)], st));
            p.line_segment([pt(-1.5, -2.0), pt(-1.3, 4.0)], st);
            p.line_segment([pt(1.5, -2.0), pt(1.3, 4.0)], st);
        }
        Icon::Theme => {
            // A circle, half filled.
            p.circle_stroke(c, 6.5, st);
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = std::f32::consts::PI * (-0.5 + i as f32 / 16.0);
                    pt(6.5 * a.cos(), 6.5 * a.sin())
                })
                .collect();
            p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Settings => {
            // Three sliders.
            for (y, x) in [(-4.5, 2.5), (0.0, -2.5), (4.5, 3.5)] {
                p.line_segment([pt(-7.0, y), pt(7.0, y)], st);
                p.circle_filled(pt(x, y), 2.3, color);
            }
        }
        Icon::Note => {
            // A sheet with a folded corner.
            p.add(egui::Shape::closed_line(
                vec![pt(-5.5, -6.5), pt(2.0, -6.5), pt(5.5, -3.0), pt(5.5, 6.5), pt(-5.5, 6.5)],
                st,
            ));
            p.line_segment([pt(-2.5, -1.0), pt(2.5, -1.0)], st);
            p.line_segment([pt(-2.5, 2.5), pt(2.5, 2.5)], st);
        }
        Icon::Swatch(c) => {
            p.rect_filled(Rect::from_center_size(pt(0.0, 0.0), Vec2::splat(12.0)), CornerRadius::same(4), c);
        }
        Icon::Search => {
            p.circle_stroke(pt(-1.5, -1.5), 4.8, st);
            p.line_segment([pt(2.0, 2.0), pt(6.5, 6.5)], Stroke::new(1.8, color));
        }
        Icon::Calendar => {
            p.rect_stroke(
                Rect::from_min_max(pt(-6.5, -5.0), pt(6.5, 6.5)),
                CornerRadius::same(2),
                st,
                StrokeKind::Middle,
            );
            p.line_segment([pt(-6.5, -1.5), pt(6.5, -1.5)], st);
            p.line_segment([pt(-3.0, -7.0), pt(-3.0, -3.5)], st);
            p.line_segment([pt(3.0, -7.0), pt(3.0, -3.5)], st);
            p.circle_filled(pt(2.5, 3.0), 1.3, color);
        }
        Icon::Rows => {
            for y in [-4.5, 0.0, 4.5] {
                p.line_segment([pt(-6.0, y), pt(6.0, y)], Stroke::new(1.6, color));
            }
        }
        Icon::Cards => {
            for (x, y) in [(-3.6, -3.6), (3.6, -3.6), (-3.6, 3.6), (3.6, 3.6)] {
                let square = Rect::from_center_size(pt(x, y), Vec2::splat(5.0));
                p.rect_stroke(square, CornerRadius::same(1), st, StrokeKind::Middle);
            }
        }
        Icon::Board => {
            for (x, bottom) in [(-5.0, 6.0), (0.0, 1.5), (5.0, 4.0)] {
                let column = Rect::from_min_max(pt(x - 1.6, -6.0), pt(x + 1.6, bottom));
                p.rect_stroke(column, CornerRadius::same(1), st, StrokeKind::Middle);
            }
        }
        Icon::Browser => {
            // A browser window with its tab bar.
            p.rect_stroke(
                Rect::from_min_max(pt(-7.0, -6.0), pt(7.0, 6.0)),
                CornerRadius::same(2),
                st,
                StrokeKind::Middle,
            );
            p.line_segment([pt(-7.0, -2.5), pt(7.0, -2.5)], st);
            p.circle_filled(pt(-4.5, -4.3), 0.9, color);
            p.circle_filled(pt(-1.8, -4.3), 0.9, color);
        }
        Icon::Export => {
            p.line_segment([pt(0.0, 2.5), pt(0.0, -7.0)], st);
            p.add(egui::Shape::line(vec![pt(-3.5, -3.5), pt(0.0, -7.0), pt(3.5, -3.5)], st));
            p.add(egui::Shape::line(vec![pt(-6.5, 1.5), pt(-6.5, 6.5), pt(6.5, 6.5), pt(6.5, 1.5)], st));
        }
        Icon::Unlink => {
            // Two chain links pulled apart.
            p.rect_stroke(
                Rect::from_min_max(pt(-7.0, -6.0), pt(-1.0, 0.0)),
                CornerRadius::same(3),
                st,
                StrokeKind::Middle,
            );
            p.rect_stroke(
                Rect::from_min_max(pt(1.0, 0.0), pt(7.0, 6.0)),
                CornerRadius::same(3),
                st,
                StrokeKind::Middle,
            );
            p.line_segment([pt(-2.5, 3.0), pt(-5.0, 5.5)], st);
            p.line_segment([pt(2.5, -3.0), pt(5.0, -5.5)], st);
        }
        Icon::History => {
            let arc = (0..=24).map(|i| {
                let a = std::f32::consts::PI * (-0.85 + 1.75 * i as f32 / 24.0);
                pt(6.5 * a.cos(), 6.5 * a.sin())
            });
            let arc: Vec<Pos2> = arc.collect();
            let start = arc[0];
            p.add(egui::Shape::line(arc, st));
            p.add(egui::Shape::line(
                vec![Pos2::new(start.x - 0.4, start.y - 4.0), start, Pos2::new(start.x + 3.8, start.y - 0.8)],
                st,
            ));
            p.add(egui::Shape::line(vec![pt(0.0, -3.5), pt(0.0, 0.5), pt(2.8, 2.0)], st));
        }
        Icon::Restore => {
            let st = Stroke::new(1.5, color);
            let pts: Vec<Pos2> = (0..=20)
                .map(|i| {
                    let a = std::f32::consts::PI * (-0.85 + 1.55 * i as f32 / 20.0);
                    pt(6.0 * a.cos(), 6.0 * a.sin() + 0.5)
                })
                .collect();
            let start = pts[0];
            p.add(egui::Shape::line(pts, st));
            p.add(egui::Shape::line(
                vec![Pos2::new(start.x - 0.5, start.y - 4.0), start, Pos2::new(start.x + 3.8, start.y - 1.2)],
                st,
            ));
        }
        Icon::External => {
            let st = Stroke::new(1.5, color);
            p.add(egui::Shape::line(vec![pt(1.0, -6.0), pt(6.0, -6.0), pt(6.0, -1.0)], st));
            p.line_segment([pt(6.0, -6.0), pt(-1.0, 1.0)], st);
            p.add(egui::Shape::line(
                vec![pt(-1.5, -4.5), pt(-6.0, -4.5), pt(-6.0, 6.0), pt(4.5, 6.0), pt(4.5, 1.5)],
                st,
            ));
        }
    }
}

pub struct NavItem<'a> {
    pub icon: Icon,
    pub label: &'a str,
    pub count: Option<usize>,
    pub selected: bool,
    pub indent: f32,
    /// `Some(expanded)` draws a disclosure arrow that can be clicked separately.
    pub chevron: Option<bool>,
    pub danger: bool,
    /// True while something is being dragged that this row would accept.
    pub drop_ok: bool,
}

pub struct NavResponse {
    pub row: Response,
    pub chevron_clicked: bool,
}

/// One row in the sidebar (navigation entry or folder).
pub fn nav_item(ui: &mut Ui, item: NavItem<'_>) -> NavResponse {
    let width = ui.available_width();
    let (rect, row) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click_and_drag());
    let p = ui.painter();

    let drop_hover = item.drop_ok && row.contains_pointer();
    let (bg, fg) = if drop_hover || item.selected {
        (theme::p().accent_bg, theme::p().accent_text)
    } else if row.hovered() {
        (theme::p().hover, theme::p().text)
    } else {
        (Color32::TRANSPARENT, if item.danger { theme::p().danger } else { theme::p().text })
    };
    p.rect_filled(rect, CornerRadius::same(6), bg);
    if drop_hover {
        p.rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.5, theme::p().accent), StrokeKind::Inside);
    }

    let mut x = rect.left() + 8.0 + item.indent;
    let mut chevron_clicked = false;
    if let Some(expanded) = item.chevron {
        let crect = Rect::from_center_size(Pos2::new(x + 7.0, rect.center().y), Vec2::splat(18.0));
        let cresp = ui.interact(crect, row.id.with("chevron"), Sense::click());
        if cresp.hovered() {
            p.rect_filled(crect, CornerRadius::same(4), theme::p().border);
        }
        paint_chevron(p, crect.center(), expanded, theme::p().text_2);
        chevron_clicked = cresp.clicked();
    }
    x += 18.0;

    let icon_color = if item.selected { theme::p().accent_text } else { theme::p().text_2 };
    paint_icon(p, Pos2::new(x + 8.0, rect.center().y), item.icon, icon_color);
    x += 22.0;

    let mut right = rect.right() - 10.0;
    if let Some(n) = item.count {
        let g = text_galley(ui, &n.to_string(), FontId::proportional(12.0), theme::p().text_3);
        right -= g.size().x;
        p.galley(Pos2::new(right, rect.center().y - g.size().y / 2.0), g, theme::p().text_3);
        right -= 8.0;
    }
    let font = if item.selected { theme::semibold(14.0) } else { FontId::proportional(14.0) };
    let g = truncated(ui, item.label, font, fg, right - x);
    p.galley(Pos2::new(x, rect.center().y - g.size().y / 2.0), g, fg);

    NavResponse { row: row.on_hover_cursor(CursorIcon::PointingHand), chevron_clicked }
}

/// Small triangle pointing right (collapsed) or down (expanded).
pub fn paint_chevron(p: &egui::Painter, c: Pos2, expanded: bool, color: Color32) {
    let s = 3.5;
    let pts = if expanded {
        vec![Pos2::new(c.x - s, c.y - s * 0.6), Pos2::new(c.x + s, c.y - s * 0.6), Pos2::new(c.x, c.y + s * 0.8)]
    } else {
        vec![Pos2::new(c.x - s * 0.6, c.y - s), Pos2::new(c.x - s * 0.6, c.y + s), Pos2::new(c.x + s * 0.8, c.y)]
    };
    p.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Mixes `t` (0..1) of colour `b` into colour `a`.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// Text field with a light rounded background and placeholder.
pub fn text_field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(egui::RichText::new(hint).color(theme::p().text_3))
            .desired_width(width)
            .margin(egui::Margin::symmetric(10, 7))
            .background_color(theme::p().field_bg),
    )
}

/// Label above a form field.
pub fn field_label(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(text).size(12.5).color(theme::p().text_2));
}

/// Checkbox with a visible rounded box, matching the rest of the theme.
pub fn checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let g = text_galley(ui, label, FontId::proportional(14.0), theme::p().text);
    let size = Vec2::new(18.0 + 8.0 + g.size().x, 22.0_f32.max(g.size().y));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let p = ui.painter();
    let bx = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - 9.0), Vec2::splat(18.0));
    if *value {
        p.rect_filled(bx, CornerRadius::same(5), theme::p().accent);
        let c = bx.center();
        p.add(egui::Shape::line(
            vec![Pos2::new(c.x - 4.5, c.y + 0.2), Pos2::new(c.x - 1.3, c.y + 3.3), Pos2::new(c.x + 4.5, c.y - 3.5)],
            Stroke::new(2.0, Color32::WHITE),
        ));
    } else {
        let border = if resp.hovered() { theme::p().text_3 } else { widgets_border() };
        p.rect_filled(bx, CornerRadius::same(5), theme::p().app_bg);
        p.rect_stroke(bx, CornerRadius::same(5), Stroke::new(1.3, border), StrokeKind::Inside);
    }
    p.galley(Pos2::new(bx.right() + 8.0, rect.center().y - g.size().y / 2.0), g, theme::p().text);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn widgets_border() -> Color32 {
    blend(theme::p().border, theme::p().text_3, 0.5)
}
