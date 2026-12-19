//! Website icons in the list: loading stored ones, asking for missing ones, drawing them.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, TextureHandle, TextureOptions, Vec2};

use crate::favicons::Fetcher;
use crate::theme;

#[derive(Default)]
pub(super) struct IconCache {
    /// Icons in the database: domain → PNG (None: the site has none).
    stored: HashMap<String, Option<Vec<u8>>>,
    textures: HashMap<String, TextureHandle>,
    fetcher: Option<Fetcher>,
    /// Fetched but not saved yet (saved a few times a second).
    pending: Vec<(String, Option<Vec<u8>>)>,
    saved_at: f64,
}

impl IconCache {
    pub(super) fn new(stored: HashMap<String, Option<Vec<u8>>>) -> RefCell<Self> {
        RefCell::new(IconCache { stored, ..Default::default() })
    }

    /// The icon for `domain`, if there is one. Asks for it in the background if not known yet.
    pub(super) fn texture(&mut self, ctx: &egui::Context, domain: &str) -> Option<TextureHandle> {
        if domain.is_empty() || !domain.contains('.') {
            return None;
        }
        if let Some(t) = self.textures.get(domain) {
            return Some(t.clone());
        }
        match self.stored.get(domain) {
            Some(Some(png)) => {
                let (w, h, rgba) = crate::favicons::decode(png)?;
                let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                let tex = ctx.load_texture(format!("icon:{domain}"), image, TextureOptions::LINEAR);
                self.textures.insert(domain.to_string(), tex.clone());
                Some(tex)
            }
            Some(None) => None,
            None => {
                self.fetcher.get_or_insert_with(Fetcher::new).request(domain);
                None
            }
        }
    }

    /// Collects fetched icons. Returns the ones to save in the database, a few times a second.
    pub(super) fn poll(&mut self, now: f64) -> Vec<(String, Option<Vec<u8>>)> {
        let Some(f) = &mut self.fetcher else { return Vec::new() };
        for (domain, png) in f.poll() {
            self.stored.insert(domain.clone(), png.clone());
            self.pending.push((domain, png));
        }
        if !self.pending.is_empty() && (now - self.saved_at > 1.0 || !f.busy()) {
            self.saved_at = now;
            return std::mem::take(&mut self.pending);
        }
        Vec::new()
    }

    pub(super) fn busy(&self) -> bool {
        self.fetcher.as_ref().is_some_and(|f| f.busy()) || !self.pending.is_empty()
    }

    /// Forgets all icons (after "Refresh icons").
    pub(super) fn clear(&mut self) {
        self.stored.clear();
        self.textures.clear();
        self.fetcher = None;
        self.pending.clear();
    }
}

/// Draws a site icon on a light square, in place of the letter tile.
pub(super) fn paint_icon_tile(painter: &egui::Painter, rect: Rect, tex: &TextureHandle) {
    // Icons are made for light backgrounds, so the square stays light in dark mode too.
    let bg = if theme::is_dark() { Color32::from_rgb(0xE9, 0xE9, 0xE6) } else { theme::p().field_bg };
    painter.rect_filled(rect, CornerRadius::same(8), bg);
    let icon = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
    painter.image(tex.id(), icon, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
}
