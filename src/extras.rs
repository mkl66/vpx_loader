//! Additional pictures of a table in full size: logo, flyer, help and info card.

use crate::app::App;
use crate::config::tr;
use crate::input::Act;
use crate::library::Table;
use crate::media::{draw_rotated, fit_size};
use crate::view::font;
use eframe::egui::{self, Align2, Color32, Rect, Sense, vec2};
use std::path::PathBuf;

/// The kind of a media type. Several pages such as "(Flyer 2)" belong to the same kind.
fn kind(ty: &str) -> Option<usize> {
    const KINDS: [&[&str]; 4] = [&["logo"], &["flyer"], &["gamehelp", "help"], &["gameinfo", "info"]];
    KINDS.iter().position(|k| k.iter().any(|n| ty.starts_with(n)))
}

/// Name and file of every additional picture, sorted by kind
pub fn files(t: &Table) -> Vec<(&'static str, PathBuf)> {
    let mut v: Vec<(usize, &PathBuf)> = t.media.iter().filter_map(|(ty, p)| Some((kind(ty)?, p))).collect();
    v.sort_by_key(|e| e.0);
    let names = ["Logo", "Flyer", tr("Hilfe", "Help"), "Info"];
    v.into_iter().map(|(k, p)| (names[k], p.clone())).collect()
}

impl App {
    pub fn open_extras(&mut self) {
        let Some(t) = self.selected() else { return };
        if files(t).is_empty() {
            self.toast(tr(
                "Kein Logo, kein Flyer und keine Hilfe vorhanden. Die Dateien gehören in den Ordner medias des Tisches, zum Beispiel (Flyer) <Tischdatei>.png",
                "No logo, flyer or help found. The files belong in the medias folder of the table, for example (Flyer) <table file>.png",
            ));
        } else {
            self.extra = Some(0);
        }
    }

    pub fn extra_input(&mut self, a: Act) {
        let n = self.selected().map_or(0, |t| files(t).len());
        let Some(i) = self.extra else { return };
        self.extra = match a.in_menu() {
            _ if n == 0 => None,
            Act::Left | Act::Up | Act::ListPrev => Some((i + n - 1) % n),
            Act::Right | Act::Down | Act::ListNext => Some((i + 1) % n),
            Act::Back | Act::Play | Act::Menu | Act::Extras => None,
            _ => Some(i),
        };
    }

    pub fn draw_extra(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, screen: Rect, u: f32) {
        let list = self.selected().map(files).unwrap_or_default();
        let Some((name, file)) = self.extra.and_then(|i| list.get(i)) else {
            // The table has changed in the meantime
            self.extra = None;
            return;
        };
        let at = self.extra.unwrap_or(0);
        let area = ui.interact(screen, ui.id().with("extra-bg"), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(235));
        let bar = 34.0 * u;
        let room = Rect::from_min_max(screen.min + vec2(0.0, bar), screen.max - vec2(0.0, bar)).shrink(8.0 * u);
        match self.table_media(ctx, file, screen) {
            Some(t) => draw_rotated(&p, t.full.id(), room.center(), fit_size(t.size(), room.size(), false), 0.0, Color32::WHITE),
            None => {
                p.text(room.center(), Align2::CENTER_CENTER, "…", font(30.0 * u), Color32::GRAY);
            }
        }
        let title = if list.len() > 1 { format!("{name}  ({}/{})", at + 1, list.len()) } else { name.to_string() };
        p.text(screen.center_top() + vec2(0.0, bar / 2.0), Align2::CENTER_CENTER, title, font(17.0 * u), crate::view::ACCENT);
        let hint = if list.len() > 1 { tr("←→ blättern   Esc schließen", "←→ browse   Esc close") } else { tr("Esc schließen", "Esc close") };
        p.text(screen.center_bottom() - vec2(0.0, bar / 2.0), Align2::CENTER_CENTER, hint, font(13.0 * u), Color32::from_gray(190));
        // The outer thirds browse, the middle closes
        if area.clicked()
            && let Some(q) = area.interact_pointer_pos()
        {
            let x = (q.x - screen.left()) / screen.width();
            self.extra_input(match x {
                x if list.len() > 1 && x < 0.33 => Act::Left,
                x if list.len() > 1 && x > 0.67 => Act::Right,
                _ => Act::Back,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_of_the_pictures() {
        let mut t = Table::default();
        for ty in ["wheel", "help", "flyer 2", "flyer", "logo", "loading", "playfield", "gameinfo"] {
            t.media.insert(ty.into(), PathBuf::from(ty));
        }
        let v: Vec<String> = files(&t).into_iter().map(|f| f.1.to_string_lossy().into_owned()).collect();
        assert_eq!(v, ["logo", "flyer", "flyer 2", "help", "gameinfo"]);
    }
}
