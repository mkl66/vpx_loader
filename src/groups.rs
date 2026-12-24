//! Several tables in one folder: the wheel only shows the main table, and launching it opens a second wheel with all of them.

use crate::app::App;
use crate::config::{Config, tr};
use crate::input::Act;
use crate::library::Table;
use crate::media::{draw_rotated, fit_size};
use crate::playlists::{Active, Item};
use crate::view::{ACCENT, font};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Painter, Rect, Sense, Stroke, pos2, text::LayoutJob, vec2};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The open wheel of a group
pub struct Group {
    pub paths: Vec<PathBuf>,
    pub sel: usize,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The tables in the folder of a table, sorted by file name. A tables folder itself is not a group:
/// some keep all their tables there.
fn neighbours(tables: &[Table], i: usize) -> Vec<usize> {
    let Some(dir) = tables[i].path.parent().filter(|d| **d != tables[i].root()) else { return vec![] };
    let mut v: Vec<usize> = (0..tables.len()).filter(|t| tables[*t].path.parent() == Some(dir)).collect();
    v.sort_by_key(|t| tables[*t].key.to_lowercase());
    v
}

/// The main table: the chosen one, otherwise the one named like the folder. Without either, the folder is only a
/// collection of different tables.
fn main_of(tables: &[Table], members: &[usize], cfg: &Config) -> Option<usize> {
    let chosen = |t: &Table| cfg.main_tables.iter().any(|k| same(k, &t.key));
    let find = |f: &dyn Fn(&Table) -> bool| members.iter().copied().find(|t| f(&tables[*t]));
    find(&chosen).or_else(|| find(&|t| same(&t.stem, &t.folder)))
}

/// All groups, the main table first
pub fn groups(tables: &[Table], cfg: &Config) -> Vec<Vec<usize>> {
    if !cfg.group_tables {
        return vec![];
    }
    let mut dirs: BTreeMap<&Path, Vec<usize>> = BTreeMap::new();
    for (i, t) in tables.iter().enumerate() {
        if let Some(d) = t.path.parent() {
            dirs.entry(d).or_default().push(i);
        }
    }
    let several = dirs.into_values().filter(|v| v.len() > 1);
    several
        .filter_map(|v| {
            let mut v = neighbours(tables, v[0]);
            let main = main_of(tables, &v, cfg)?;
            v.retain(|i| *i != main);
            v.insert(0, main);
            Some(v)
        })
        .collect()
}

/// What sets a table apart from the main table: the text in square brackets, otherwise the words the main table lacks
pub fn difference(stem: &str, main: &str) -> String {
    let tags: Vec<&str> = stem.split('[').skip(1).filter_map(|s| s.split_once(']')).map(|s| s.0.trim()).filter(|s| !s.is_empty()).collect();
    if !tags.is_empty() {
        return tags.join(", ");
    }
    let words = |s: &str| s.split(|c: char| c.is_whitespace() || "()[]_".contains(c)).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let known = words(main);
    let own: Vec<String> = words(stem).into_iter().filter(|w| !known.iter().any(|k| same(k, w))).collect();
    if own.is_empty() { stem.to_string() } else { own.join(" ") }
}

impl App {
    /// The tables behind a place in the wheel, the main table first; empty if there is only the one.
    /// Only "All tables" is grouped: elsewhere every table stands for itself.
    pub fn members(&self, i: Item) -> &[usize] {
        match i {
            Item::Table(t) if self.playlists.active == Active::All => self.groups.iter().find(|g| g[0] == t).map_or(&[], |g| g),
            _ => &[],
        }
    }

    /// The table selected in the open group
    pub fn in_group(&self) -> Option<Item> {
        let g = self.group.as_ref()?;
        self.tables.iter().position(|t| t.path == g.paths[g.sel]).map(Item::Table)
    }

    fn paths_at_place(&self) -> Vec<PathBuf> {
        self.place().map_or(vec![], |i| self.members(i).iter().map(|t| self.tables[*t].path.clone()).collect())
    }

    /// Opens the wheel of the group with the main table selected. false: the table stands alone
    pub fn open_group(&mut self) -> bool {
        let paths = self.paths_at_place();
        if self.group.is_some() || paths.is_empty() {
            return false;
        }
        self.group = Some(Group { paths, sel: 0 });
        self.menu = None;
        self.anim = 0.0;
        self.sel_since = Instant::now();
        true
    }

    pub fn close_group(&mut self) {
        if self.group.take().is_some() {
            self.anim = 0.0;
            self.sel_since = Instant::now();
        }
    }

    /// After the list has been built again: keeps the selected table of the open group if it is still there
    pub fn refresh_group(&mut self) {
        let Some(old) = self.group.take() else { return };
        let paths = self.paths_at_place();
        if !paths.is_empty() {
            let sel = paths.iter().position(|p| *p == old.paths[old.sel]).unwrap_or(0);
            self.group = Some(Group { paths, sel });
        }
    }

    /// true if the open group has used the key
    pub fn group_input(&mut self, a: Act) -> bool {
        if self.group.is_none() {
            return false;
        }
        match a {
            Act::Prev | Act::Left | Act::Up | Act::GroupPrev | Act::ListPrev => self.nav(-1),
            Act::Next | Act::Right | Act::Down | Act::GroupNext | Act::ListNext => self.nav(1),
            Act::Play => self.play(),
            Act::Back => self.close_group(),
            _ => return false,
        }
        true
    }

    /// Name under the wheel of a table in a group
    fn group_label(&self, group: &[usize], t: usize) -> String {
        if group[0] == t {
            return tr("Haupttisch", "Main table").into();
        }
        // Another one was chosen as the main table
        if same(&self.tables[t].stem, &self.tables[t].folder) {
            return "Standard".into();
        }
        let label = |i: usize| difference(&self.tables[i].stem, &self.tables[group[0]].stem);
        let own = label(t);
        // Two with the same addition need their whole name
        if group[1..].iter().any(|o| *o != t && same(&label(*o), &own)) { self.tables[t].stem.clone() } else { own }
    }

    /// Main table of the folder of the selected table as shown in the menu. None: the table is alone in its folder
    pub fn main_table_row(&self) -> Option<String> {
        let Some(Item::Table(i)) = self.item() else { return None };
        let v = neighbours(&self.tables, i);
        (v.len() > 1).then(|| main_of(&self.tables, &v, &self.cfg).map_or(tr("keiner", "none").into(), |m| self.tables[m].stem.clone()))
    }

    /// Chooses the next main table of the folder. In a collection without one, the selected table becomes it.
    pub fn change_main_table(&mut self, d: i32) {
        let Some(Item::Table(i)) = self.item() else { return };
        let v = neighbours(&self.tables, i);
        if v.len() < 2 {
            return;
        }
        let named = v.iter().copied().find(|t| same(&self.tables[*t].stem, &self.tables[*t].folder));
        let new = match main_of(&self.tables, &v, &self.cfg) {
            None => Some(i),
            Some(now) => {
                let mut all: Vec<Option<usize>> = v.iter().copied().map(Some).collect();
                if named.is_none() {
                    all.push(None);
                }
                let at = all.iter().position(|t| *t == Some(now)).unwrap_or(0) as i32;
                all[(at + d).rem_euclid(all.len() as i32) as usize]
            }
        };
        let tables = &self.tables;
        self.cfg.main_tables.retain(|k| !v.iter().any(|t| same(k, &tables[*t].key)));
        // The one named like the folder needs no entry
        if let Some(t) = new.filter(|t| Some(*t) != named) {
            self.cfg.main_tables.push(self.tables[t].key.clone());
        }
    }

    /// Discs behind the wheel of a main table and how many tables there are
    pub fn draw_stack(p: &Painter, tex: Option<egui::TextureId>, center: egui::Pos2, size: egui::Vec2, deg: f32, n: usize, alpha: f32) {
        let Some(id) = tex else { return };
        for k in (1..n.min(3)).rev() {
            let shade = Color32::from_gray(if k == 1 { 175 } else { 125 }).gamma_multiply(alpha);
            draw_rotated(p, id, center + vec2(0.075, -0.055) * k as f32 * size.y, size, deg, shade);
        }
    }

    pub fn draw_count(p: &Painter, center: egui::Pos2, size: egui::Vec2, n: usize, alpha: f32) {
        let r = (size.y * 0.085).clamp(8.0, 30.0);
        let c = center + vec2(size.x * 0.43, -size.y * 0.43);
        p.circle(c, r, ACCENT.gamma_multiply(alpha), Stroke::new(r * 0.12, Color32::BLACK.gamma_multiply(alpha)));
        p.text(c, Align2::CENTER_CENTER, n.to_string(), FontId::new(r * 1.25, FontFamily::Name("builtin:bold".into())), Color32::BLACK.gamma_multiply(alpha));
    }

    /// The second wheel: all tables of the group in front of the playfield of the selected one
    pub fn draw_group(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, screen: Rect, u: f32, swallow: bool) {
        let Some(place) = self.place() else { return };
        let group = self.members(place).to_vec();
        let Some(sel) = self.group.as_ref().map(|g| g.sel) else { return };
        if group.is_empty() {
            return;
        }
        let p = ui.painter().clone();
        let cell = (screen.width() * 0.27).min(screen.height() * 0.18);
        let panel = Rect::from_center_size(
            pos2(screen.center().x, screen.top() + screen.height() * 0.765),
            vec2((cell * 3.7).min(screen.width() * 0.98), cell * 1.62),
        );
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(50));
        p.rect_filled(panel, 14.0 * u, Color32::from_black_alpha(175));
        p.rect_stroke(panel, 14.0 * u, Stroke::new(2.0 * u, ACCENT), egui::StrokeKind::Inside);
        let head = format!("{}  {}/{}", tr("Version wählen", "Choose a version"), sel + 1, group.len());
        p.text(panel.center_top() + vec2(0.0, 0.13 * cell), Align2::CENTER_CENTER, head, font(17.0 * u), ACCENT);

        let inner = p.with_clip_rect(panel.shrink(3.0 * u).intersect(p.clip_rect()));
        let (n, step) = (group.len() as i32, cell * 1.18);
        let mut order: Vec<i32> = (-(n - 1) / 2..=n / 2).collect();
        order.sort_by(|a, b| (*b as f32 + self.anim).abs().total_cmp(&(*a as f32 + self.anim).abs()));
        let mut cells = vec![];
        for k in order {
            let off = k as f32 + self.anim;
            let near = 1.0 - off.abs().min(1.0);
            let at = (sel as i32 + k).rem_euclid(n) as usize;
            let max = egui::Vec2::splat(cell * (0.72 + 0.28 * near));
            let c = pos2(panel.center().x + off * step, panel.top() + 0.77 * cell);
            if !panel.expand2(max / 2.0).contains(c) {
                continue;
            }
            let alpha = 0.6 + 0.4 * near;
            let (tex, _) = self.wheel_tex(ctx, Item::Table(group[at]), false);
            let size = tex.as_ref().map_or(max, |t| fit_size(t.size(), max, false));
            if let Some(t) = &tex {
                draw_rotated(&inner, t.full.id(), c, size, 0.0, Color32::WHITE.gamma_multiply(alpha));
            }
            let color = if k == 0 { Color32::WHITE } else { Color32::from_gray(175) };
            let mut job = LayoutJob::simple(self.group_label(&group, group[at]), font(if k == 0 { 17.0 } else { 14.5 } * u), color, step * 0.96);
            job.halign = egui::Align::Center;
            job.wrap.max_rows = 2;
            inner.galley(pos2(c.x, panel.top() + 1.31 * cell), inner.layout_job(job), color);
            cells.push((k, Rect::from_center_size(c, max)));
        }
        if self.menu.is_some() || self.extra.is_some() || swallow {
            return;
        }
        let resp = ui.interact(screen, ui.id().with("group"), Sense::click());
        if resp.clicked()
            && let Some(q) = resp.interact_pointer_pos()
        {
            match cells.iter().rev().find(|c| c.1.contains(q)).map(|c| c.0) {
                Some(0) => self.play(),
                Some(k) => self.nav(k),
                None if !panel.contains(q) => self.close_group(),
                None => {}
            }
        }
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0.0 {
            self.nav(if scroll > 0.0 { -1 } else { 1 });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Filter;
    use crate::playlists::Playlists;

    fn table(key: &str) -> Table {
        let path = PathBuf::from("root").join(key.replace('\\', std::path::MAIN_SEPARATOR_STR));
        let s = |o: Option<&std::ffi::OsStr>| o.unwrap_or_default().to_string_lossy().into_owned();
        let (stem, folder) = (s(path.file_stem()), s(path.parent().and_then(Path::file_name)));
        Table { title: stem.clone(), key: key.into(), stem, folder, path, ..Default::default() }
    }

    #[test]
    fn groups_need_a_main_table() {
        let mut t: Vec<Table> = [r"A\A [JP].vpx", r"A\A.vpx", r"B\B.vpx", r"SS\One.vpx", r"SS\Two.vpx", "x.vpx", "root.vpx"].map(table).into();
        let mut cfg = Config::default();
        // The collection SS and the tables folder itself are no groups, not even with a table of the same name
        assert_eq!(groups(&t, &cfg), [[1, 0]]);
        cfg.main_tables = vec![r"a\a [jp].VPX".into(), r"SS\Two.vpx".into(), r"B\missing.vpx".into()];
        assert_eq!(groups(&t, &cfg), [[0, 1], [4, 3]]);
        cfg.main_tables.clear();

        let dir = std::env::temp_dir().join("vpx_loader_no_such_folder");
        let p = Playlists::load(&dir, "");
        assert_eq!(p.view(Active::All, &t, &cfg), [1, 2, 3, 6, 4, 5]);
        // One matching table keeps the whole group in the list
        t[0].favorite = true;
        cfg.filter = Filter::Favorites;
        assert_eq!(p.view(Active::All, &t, &cfg), [1]);
        // Everywhere else the table itself is shown
        assert_eq!(p.view(Active::Favorites, &t, &cfg), [0]);
        cfg.filter = Filter::None;
        cfg.group_tables = false;
        assert!(groups(&t, &cfg).is_empty());
        assert_eq!(p.view(Active::All, &t, &cfg).len(), 7);
    }

    #[test]
    fn names_the_difference() {
        let d = difference;
        assert_eq!(d("Pirates of the Caribbean [Roche MOD]( Stern 2006)", "Pirates of the Caribbean (Stern 2006)"), "Roche MOD");
        assert_eq!(d("Captain Fantastic [JP](Bally 1975)", "Captain Fantastic (Bally 1976)"), "JP");
        assert_eq!(d("AC-DC Pro (Stern 2012)", "AC-DC Luci Premium (Stern 2013)"), "Pro 2012");
        assert_eq!(d("Elvira (Stern 2019) VR MOD v0.8", "Elvira (Original 2021)"), "Stern 2019 VR MOD v0.8");
        assert_eq!(d("A (B 1)", "B A (1)"), "A (B 1)");
    }
}
