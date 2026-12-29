//! Display: theme elements, table wheel, loading video and extra windows.

use crate::app::App;
use crate::config::{Fit, tr};
use crate::details::format_date;
use crate::launcher::Phase;
use crate::library::Table;
use crate::playlists::{Active, Item};
use crate::media::{Tex, draw_rotated, fit_size};
use crate::theme::{Element, Font, Kind, Source, Style, TextSpec, WheelSpec, band_at, expand};
use eframe::egui::{
    self, Align2, Color32, FontFamily, FontId, Painter, Rect, Sense, Stroke, TextFormat, pos2, text::LayoutJob, vec2,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const ACCENT: Color32 = Color32::from_rgb(255, 150, 40);
const WHEEL_DIM: u32 = 512;
/// Centre of the plate on the built-in wheels, measured from the centre of the picture
const BANNER: f32 = 0.2617;
/// Manufacturer and year as all supplied themes write them
const MAKER: &str = "{manufacturer}{#year}{#manufacturer} {/manufacturer}({year}){/year}";

/// Label of a wheel cell
#[derive(PartialEq)]
pub enum Label {
    None,
    /// in the middle of an empty wheel
    Center,
    /// on the plate of the built-in wheels
    Banner,
}

/// Duration of the crossfade between two tables
const FADE: f32 = 0.22;
/// The old picture stays this long while the new one is still loading
const PATIENCE: Duration = Duration::from_millis(1200);

/// What a picture area shows and what it is fading from
#[derive(Default)]
pub struct Fade {
    now: Option<(PathBuf, Tex)>,
    old: Option<Tex>,
    since: Option<Instant>,
    waiting: Option<Instant>,
}

impl Fade {
    /// Takes the wanted picture; `tex` is missing while it is loading.
    fn set(&mut self, want: Option<&PathBuf>, tex: Option<Tex>) {
        match (want, tex) {
            (Some(p), Some(t)) => {
                self.waiting = None;
                if self.now.as_ref().is_some_and(|n| n.0 == *p) {
                    self.now = Some((p.clone(), t));
                } else {
                    self.change(Some((p.clone(), t)));
                }
            }
            (Some(p), None) if self.now.as_ref().is_none_or(|n| n.0 != *p) && self.waiting.get_or_insert_with(Instant::now).elapsed() < PATIENCE => {}
            _ if self.now.is_some() => self.change(None),
            _ => {}
        }
    }

    fn change(&mut self, to: Option<(PathBuf, Tex)>) {
        self.old = std::mem::replace(&mut self.now, to).map(|n| n.1);
        self.since = Some(Instant::now());
    }

    /// The pictures from bottom to top with their opacity. `full`: every picture fills the whole area
    fn layers(&mut self, full: bool) -> Vec<(Tex, f32)> {
        let x = self.since.map_or(1.0, |s| (s.elapsed().as_secs_f32() / FADE).min(1.0));
        let a = x * x * (3.0 - 2.0 * x);
        if a >= 1.0 {
            self.old = None;
        }
        // Pictures of the same shape cover each other; the lower one then stays fully opaque, otherwise it would get dark in between
        let same = |o: &Tex| self.now.as_ref().is_some_and(|n| ((n.1.size().x / n.1.size().y) / (o.size().x / o.size().y) - 1.0).abs() < 0.03);
        let old = self.old.clone().map(|o| (o.clone(), if full || same(&o) { 1.0 } else { 1.0 - a }));
        old.into_iter().chain(self.now.clone().map(|n| (n.1, a))).collect()
    }
}

fn rgba(c: [f32; 4]) -> Color32 {
    let b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    Color32::from_rgba_unmultiplied(b[0], b[1], b[2], b[3])
}

/// Draws a picture into a rectangle. rotation None: rotate landscape pictures in portrait areas.
fn draw_media(p: &Painter, tex: &Tex, rect: Rect, fit: Fit, rotation: Option<f32>, blur: bool, alpha: f32) {
    let img = tex.size();
    let deg = rotation.unwrap_or(if img.x > img.y && rect.height() > rect.width() { 90.0 } else { 0.0 });
    let quarter = (deg / 90.0).round() as i32 % 2 != 0;
    let target = if quarter { vec2(rect.height(), rect.width()) } else { rect.size() };
    let size = match fit {
        Fit::Stretch => target,
        f => fit_size(img, target, f == Fit::Cover),
    };
    let id = if blur { tex.tiny.id() } else { tex.full.id() };
    let tint = if blur { Color32::from_gray(150) } else { Color32::WHITE }.gamma_multiply(alpha);
    draw_rotated(&p.with_clip_rect(rect.intersect(p.clip_rect())), id, rect.center(), size, deg, tint);
}

/// Scale of the controls
pub fn unit(r: Rect) -> f32 {
    (r.height() / 1080.0).min(r.width() / 760.0).max(0.4)
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

fn runtime(secs: i64) -> String {
    match (secs / 3600, secs / 60 % 60) {
        (0, 0) => format!("{secs} s"),
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// "2026-12-13T13:04:40Z" → "13.12.2026"
fn date(iso: &str) -> String {
    let d: Vec<&str> = iso.get(..10).unwrap_or(iso).split('-').collect();
    match d[..] {
        [y, m, d] => tr(&format!("{d}.{m}.{y}"), &format!("{y}-{m}-{d}")).to_string(),
        _ => iso.to_string(),
    }
}

fn placeholder(t: &Table, k: &str) -> Option<String> {
    let n = |v: i64| if v > 0 { v.to_string() } else { String::new() };
    let flag = |b: bool| Some(if b { "1".into() } else { String::new() });
    if let Some(m) = k.strip_prefix("media:") {
        return flag(t.media(m).is_some());
    }
    if let Some(m) = k.strip_prefix("no-media:") {
        return flag(t.media(m).is_none());
    }
    Some(match k {
        "title" => t.title.clone(),
        "manufacturer" => t.manufacturer.clone(),
        "year" => n(t.year as i64),
        "description" => t.description.clone(),
        "authors" => t.authors.join(", "),
        "playcount" => n(t.play_count),
        "runtime" => if t.runtime > 0 { runtime(t.runtime) } else { String::new() },
        "last-played" => if t.last_played.is_empty() { String::new() } else { date(&t.last_played) },
        "rating" => n(t.rating),
        "table-filename" => t.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        _ => return None,
    })
}

impl App {
    pub fn draw(&mut self, ctx: &egui::Context, swallow_mouse: bool) {
        let fonts_ready = ctx.cumulative_pass_nr() >= self.fonts_from;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
            let screen = ui.max_rect();
            if !fonts_ready {
                return;
            }
            match self.session.as_ref().map(|s| (s.phase, s.video.is_some())) {
                Some((Phase::Playing, true)) => {
                    self.draw_loading(ctx, ui.painter(), screen, false);
                    return;
                }
                Some((Phase::Playing, _)) => return,
                // Until the first picture of the video is there, the selection stays rather than a black screen
                Some((Phase::Loading, true)) if self.draw_loading(ctx, ui.painter(), screen, true) => return,
                _ => {}
            }
            self.draw_theme(ctx, ui, screen, swallow_mouse);
            let u = unit(screen);
            if self.session.is_some() {
                self.draw_progress(ui.painter(), screen, u);
            } else if self.extra.is_some() {
                self.draw_extra(ctx, ui, screen, u);
            } else if self.menu.is_some() {
                self.draw_menu(ctx, ui, screen, u);
            } else if !(self.jukebox && self.cfg.jukebox_hide_overlays) {
                self.draw_hints(ui.painter(), screen, u);
            }
            self.draw_toast(ui.painter(), screen, u);
        });
        self.draw_outputs(ctx);
        if fonts_ready {
            self.draw_capture(ctx);
        }
    }

    /// The loading video fills the playfield; a blurred copy fills the border. False while it has no picture yet.
    fn draw_loading(&mut self, ctx: &egui::Context, p: &Painter, screen: Rect, progress: bool) -> bool {
        let fit = self.cfg.loading_fit;
        let Some(t) = self.session.as_mut().and_then(|s| s.video.as_mut()).and_then(|v| v.poll(ctx)) else { return false };
        draw_media(p, t, screen, Fit::Cover, None, true, 1.0);
        draw_media(p, t, screen, fit, None, false, 1.0);
        if progress && self.cfg.loading_progress {
            self.draw_progress(p, screen, unit(screen));
        }
        true
    }

    fn draw_progress(&self, p: &Painter, screen: Rect, u: f32) {
        let Some(s) = &self.session else { return };
        let bar = Rect::from_min_max(pos2(screen.left(), screen.bottom() - 6.0 * u), screen.max);
        p.rect_filled(bar, 0.0, Color32::from_black_alpha(160));
        p.rect_filled(bar.with_max_x(bar.left() + bar.width() * s.log.progress), 0.0, ACCENT);
        let msg = if s.log.message.is_empty() { tr("VPX startet", "Starting VPX") } else { &s.log.message };
        let text = format!("{msg} …");
        for (d, c) in [(1.5 * u, Color32::BLACK), (0.0, Color32::from_gray(225))] {
            p.text(bar.left_top() + vec2(12.0 * u + d, -6.0 * u + d), Align2::LEFT_BOTTOM, &text, font(15.0 * u), c);
        }
    }

    fn draw_theme(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, screen: Rect, swallow_mouse: bool) {
        let p = ui.painter().clone();
        let table = self.shown();
        let w = self.theme.aspect * screen.height();
        let x0 = screen.center().x - w / 2.0;
        let grouped = self.group.is_some() && self.session.is_none();
        let mut elements = std::mem::take(&mut self.theme.elements);
        for e in elements.iter_mut().filter(|e| e.visible) {
            if self.jukebox && !e.attract {
                continue;
            }
            if self.jukebox && self.cfg.jukebox_hide_overlays && matches!(&e.kind, Kind::Media { source: Source::File(f), .. } if f.extension().is_some_and(|x| x == "webm")) {
                continue;
            }
            // The wheel of the group takes the place of the main wheel
            if grouped && matches!(e.kind, Kind::Wheel(_) | Kind::List(_)) {
                continue;
            }
            let [x, y, rw, rh] = e.rect;
            let mut r = Rect::from_min_size(pos2(x0 + x * w, screen.top() + y * screen.height()), vec2(rw * w, rh * screen.height()));
            // If the window is wider than the theme, backgrounds still reach the edge
            if x <= 0.0 && x + rw >= 1.0 && w < screen.width() && matches!(e.kind, Kind::Media { .. }) && rh >= 1.0 {
                r = screen;
            }
            self.draw_element(ctx, ui, &p, e, r, screen, table.as_ref(), swallow_mouse);
        }
        self.theme.elements = elements;
        if grouped {
            self.draw_group(ctx, ui, screen, unit(screen), swallow_mouse);
        }
        self.preload(ctx, screen);
        if self.tables.is_empty() {
            let u = unit(screen);
            let msg = if self.scanning() {
                tr("Tische werden gesucht …", "Scanning tables …").to_string()
            } else if self.cfg.table_folders.is_empty() {
                tr("Kein Tabellenordner eingestellt. F10 öffnet das Menü.", "No tables folder set. F10 opens the menu.").to_string()
            } else {
                format!("{}: {}", self.playlists.name(self.playlists.active), tr("keine Tische", "no tables"))
            };
            p.text(screen.center(), Align2::CENTER_CENTER, msg, font(22.0 * u), Color32::WHITE);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_element(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &Painter, e: &Element, r: Rect, screen: Rect, table: Option<&Table>, swallow: bool) {
        match &e.kind {
            Kind::Media { source, cover, blur, rotation } => {
                // The own setting only counts for real playfields, not for a backglass in their place
                let own = self.cfg.playfield_fit.filter(|_| {
                    !*blur && matches!(source, Source::Table(ty) if ty.eq_ignore_ascii_case("playfield")) && table.is_some_and(|t| t.media("playfield").is_some())
                });
                let fit = own.unwrap_or(if *cover { Fit::Cover } else { Fit::Contain });
                // Where the theme fills the area, a blurred copy fills the border
                let border = own == Some(Fit::Contain) && *cover;
                let layers = match source {
                    Source::File(f) => self.media.moving(ctx, f, (r.width().max(r.height()) as u32).min(2560)).map(|t| (t, 1.0)).into_iter().collect(),
                    Source::Table(ty) => {
                        let file = table.and_then(|t| {
                            let m = t.media(ty).or_else(|| match ty.to_lowercase().as_str() {
                                "playfield" => t.media("backglass"),
                                "backglass" if *blur => t.media("playfield"),
                                _ => None,
                            });
                            m.cloned()
                        });
                        self.faded(ctx, format!("{ty}{blur}"), file, screen, own.is_some() && (border || fit != Fit::Contain))
                    }
                };
                for (t, alpha) in layers {
                    if border {
                        draw_media(p, &t, r, Fit::Cover, *rotation, true, alpha);
                    }
                    draw_media(p, &t, r, fit, *rotation, *blur, alpha);
                }
            }
            Kind::Text(spec) => {
                if let Some(t) = table {
                    self.draw_text(ctx, p, spec, t, r, screen);
                }
            }
            Kind::Wheel(spec) => self.draw_wheel(ctx, ui, p, spec, r, swallow),
            Kind::List(f) => self.draw_list(ui, p, f, r, screen, swallow),
        }
    }

    /// The medium of an area together with the one it is fading from
    fn faded(&mut self, ctx: &egui::Context, place: String, file: Option<PathBuf>, screen: Rect, full: bool) -> Vec<(Tex, f32)> {
        let tex = file.as_ref().and_then(|f| self.table_media(ctx, f, screen));
        let fade = self.fades.entry(place).or_default();
        fade.set(file.as_ref(), tex);
        fade.layers(full)
    }

    /// Loads the pictures of the neighbours in the wheel, so that they are there at once when browsing.
    fn preload(&mut self, ctx: &egui::Context, screen: Rect) {
        let n = self.view.len() as i32;
        if self.sel_since.elapsed() < Duration::from_millis(350) || n < 2 {
            return;
        }
        let dim = (screen.width().max(screen.height()) * ctx.pixels_per_point()) as u32;
        for d in [1, -1, 2, -2, 3, -3] {
            let near = match &self.group {
                Some(g) => self.tables.iter().position(|t| t.path == g.paths[(g.sel as i32 + d).rem_euclid(g.paths.len() as i32) as usize]).map(Item::Table),
                None => self.view.get((self.sel as i32 + d).rem_euclid(n) as usize).copied(),
            };
            let Some(Item::Table(t)) = near else { continue };
            for ty in ["playfield", "backglass"].into_iter().chain(self.outputs.iter().map(|o| o.media)) {
                if let Some(f) = self.tables[t].media(ty) {
                    self.media.preload(f, dim);
                }
            }
        }
    }

    /// Medium of the selected table. Videos only start once the wheel has rested briefly; until then their first frame is shown.
    pub fn table_media(&mut self, ctx: &egui::Context, f: &PathBuf, screen: Rect) -> Option<Tex> {
        let dim = (screen.width().max(screen.height()) * ctx.pixels_per_point()) as u32;
        if self.sel_since.elapsed() > Duration::from_millis(250) {
            self.media.moving(ctx, f, dim)
        } else if self.sel_since.elapsed() < Duration::from_millis(60) {
            // While browsing quickly, only show what is already there
            self.media.cached(f, dim)
        } else {
            self.media.still(f, dim)
        }
    }

    fn family(&self, file: &str) -> FontFamily {
        if self.families.contains(file) { FontFamily::Name(file.into()) } else { FontFamily::Proportional }
    }

    /// Info lines: version, release date and the playlists of the table
    fn detail_lines(&mut self, t: &Table) -> String {
        // A playlist: number of tables and sublists
        if t.path.as_os_str().is_empty() {
            return t.description.clone();
        }
        let settled = self.sel_since.elapsed() > Duration::from_millis(150);
        let (version, date) = match self.details.get(&t.path, settled) {
            None => ("…".into(), "…".into()),
            Some(d) => {
                let (version, released) = t.version_and_date(&d);
                let date = match (released.is_empty(), d.saved.is_empty()) {
                    (false, _) => format_date(&released),
                    // No replacement for the release date, but a hint
                    (true, false) => format!("{} {})", tr("unbekannt (gespeichert", "unknown (saved"), format_date(&d.saved)),
                    _ => tr("unbekannt", "unknown").into(),
                };
                (if version.is_empty() { tr("unbekannt", "unknown").into() } else { version }, date)
            }
        };
        let mut text = format!("**Version:** {version}\n**{}:** {date}", tr("Erschienen", "Released"));
        let n = self.place().map_or(0, |i| self.members(i).len());
        if n > 0 && self.group.is_none() {
            text += &format!("\n**{n} {}**", tr("Versionen im Ordner", "versions in the folder"));
        }
        let lists = self.playlists.containing(&t.key);
        if !lists.is_empty() {
            text += &format!("\n**Playlists:** {}", lists.join(", "));
        }
        text
    }

    /// Text of a theme. Table details stand bright on a dark panel, so that they can be read on any playfield.
    fn draw_text(&mut self, ctx: &egui::Context, p: &Painter, s: &TextSpec, t: &Table, r: Rect, screen: Rect) {
        let h = screen.height();
        let about_table = s.markdown.contains('{');
        let main_info = s.markdown.contains("{title}");
        let pad = if about_table { [0.012; 4].map(|v| v * h) } else { s.padding.map(|v| v * h) };
        if let Some(b) = s.background.filter(|_| !about_table) {
            p.rect_filled(r, 0.0, rgba(b));
        }
        let outer = r;
        let mut r = Rect::from_min_max(r.min + vec2(pad[0], pad[1]), r.max - vec2(pad[2], pad[3]));
        // For playlists, detail_lines puts in the description
        let list = t.path.as_os_str().is_empty();
        let mut md = expand(&s.markdown, &|k| if list && k == "description" { Some(String::new()) } else { placeholder(t, k) });
        let mut size = s.font.size * h;
        let mut color = rgba(s.color);
        if about_table {
            color = Color32::from_gray(240);
            if main_info {
                size = (size * 0.85).max(0.016 * h);
                // After the line with manufacturer and year, otherwise at the end
                let at = s.markdown.split('\n').position(|l| l.contains("{manufacturer}")).map(|_| expand(MAKER, &|k| placeholder(t, k)));
                let extra = self.detail_lines(t);
                let mut lines: Vec<&str> = md.split('\n').collect();
                let i = at.and_then(|m| lines.iter().position(|l| !m.is_empty() && l.trim_end().ends_with(&m))).map_or(lines.len(), |i| i + 1);
                lines.insert(i, &extra);
                md = lines.join("\n").trim_end().to_string();
            } else {
                // Single lines such as the file name: vertically not tighter than the field of the theme
                r = Rect::from_min_max(pos2(r.left(), outer.top()), pos2(r.right(), outer.bottom()));
            }
        }

        // Lay out everything first, then put a panel of the right size below it
        enum Block {
            Text(std::sync::Arc<egui::Galley>),
            Image(Tex, egui::Vec2),
            Line,
        }
        let mut blocks: Vec<(f32, Block)> = vec![];
        let (mut y, mut width) = (0.0, 0.0f32);
        for line in md.split('\n') {
            if y > r.height() {
                break;
            }
            // Picture: ![Text](table-type:Logo)
            if let Some((_, src)) = line.trim().strip_prefix("![").and_then(|l| l.strip_suffix(')')).and_then(|l| l.split_once("](")) {
                let file = match src.split_once(':') {
                    Some(("table-type", ty)) => t.media(ty).cloned(),
                    Some(("theme-file", f)) => Some(self.theme.dir.join(f)),
                    _ => None,
                };
                if let Some(tex) = file.and_then(|f| self.table_media(ctx, &f, screen)) {
                    // A logo in place of the name takes up at most half the screen
                    let s = tex.size() * (r.width().min(screen.width() / 2.0) / tex.size().x).min(1.0);
                    blocks.push((y, Block::Image(tex, s)));
                    width = width.max(s.x);
                    y += s.y + size * 0.3;
                }
                continue;
            }
            let level = line.bytes().take_while(|b| *b == b'#').count();
            let head = (1..=3).contains(&level).then(|| &s.h[level - 1]);
            let body = if head.is_some() { line[level..].trim_start() } else { line };
            if body.is_empty() {
                y += size * 0.6;
                continue;
            }
            let base = head.cloned().unwrap_or(Style { file: None, scale: 1.0, color: None, line: false });
            let mut job = LayoutJob::default();
            job.wrap.max_width = r.width();
            for (text, style) in inline(body, s) {
                let st = style.unwrap_or(&base);
                let file = st.file.as_deref().or(base.file.as_deref()).unwrap_or(&s.font.file);
                let fmt = TextFormat {
                    font_id: FontId::new(size * base.scale * style.map_or(1.0, |s| s.scale), self.family(file)),
                    color: st.color.or(base.color).map_or(if head.is_some() && about_table { Color32::WHITE } else { color }, rgba),
                    ..Default::default()
                };
                job.append(&text, 0.0, fmt);
            }
            let g = p.layout_job(job);
            width = width.max(g.size().x);
            let gh = g.size().y;
            blocks.push((y, Block::Text(g)));
            y += gh;
            if base.line {
                blocks.push((y + 2.0, Block::Line));
                y += size * 0.5;
            }
        }
        if blocks.is_empty() {
            return;
        }
        if about_table {
            let v = if main_info { pad[1] } else { 0.0 };
            let area = Rect::from_min_size(r.min, vec2(width, y)).expand2(vec2(pad[0], v));
            p.rect_filled(area.intersect(outer.expand2(vec2(0.0, pad[1]))), 0.008 * h, Color32::from_black_alpha(140));
        }
        let p = p.with_clip_rect(r.expand(1.0).intersect(p.clip_rect()));
        for (y, b) in blocks {
            let at = pos2(r.left(), r.top() + y);
            match b {
                Block::Text(g) => {
                    p.galley(at, g, color);
                }
                Block::Image(tex, s) => draw_rotated(&p, tex.full.id(), at + s / 2.0, s, 0.0, Color32::WHITE),
                Block::Line => {
                    let w = if about_table { width } else { r.width() };
                    p.line_segment([at, at + vec2(w, 0.0)], Stroke::new(1.5_f32, color.gamma_multiply(0.5)));
                }
            }
        }
    }

    /// Picture of a wheel cell and where its name stands. Only the resting selection is animated.
    pub fn wheel_tex(&mut self, ctx: &egui::Context, i: Item, animate: bool) -> (Option<Tex>, Label) {
        let own = if let Item::Table(t) = i { self.tables[t].media("wheel").cloned() } else { self.own_wheel(i) };
        if let Some(f) = own {
            let t = if animate { self.media.moving(ctx, &f, WHEEL_DIM).or_else(|| self.media.still(&f, WHEEL_DIM)) } else { self.media.still(&f, WHEEL_DIM) };
            return (t, Label::None);
        }
        if !matches!(i, Item::Table(_)) {
            let f = self.builtin_wheel(i);
            return (self.media.still(&f, WHEEL_DIM), Label::Banner);
        }
        let dirs = [Some(self.theme.dir.clone()), self.theme.dir.parent().map(PathBuf::from)];
        let empty = dirs.into_iter().flatten().map(|d| d.join("wheel-empty.webp")).find(|f| f.is_file());
        (empty.and_then(|f| self.media.still(&f, WHEEL_DIM)), Label::Center)
    }

    fn draw_wheel(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, p: &Painter, s: &WheelSpec, r: Rect, swallow: bool) {
        let n = self.view.len() as i32;
        if n == 0 {
            return;
        }
        // Few tables appear only once, many go round endlessly
        let half = s.cells as i32 / 2 + 2;
        let (lo, hi) = if n > 2 * half { (-half, half) } else { (-(n - 1) / 2, n / 2) };
        let narrow = s.band.iter().map(|b| b[2] - b[1]).fold(f32::MAX, f32::min).max(0.01);
        let spacing = 1.0 / s.cells as f32;
        let resting = self.anim == 0.0 && self.sel_since.elapsed() > Duration::from_millis(300);

        let mut order: Vec<i32> = (lo..=hi).collect();
        order.sort_by(|a, b| (*b as f32 + self.anim).abs().total_cmp(&(*a as f32 + self.anim).abs()));
        let mut cells: Vec<(i32, Rect)> = vec![];
        for k in order {
            let off = k as f32 + self.anim;
            let at = 0.5 + off * spacing;
            let (a, b) = band_at(&s.band, at);
            let grow = (b - a) / narrow;
            let mut deg = 0.0;
            let (center, max) = if s.vertical {
                let max = vec2((b - a) * r.width(), spacing * r.height() * grow);
                let cx = r.left() + (a + b) / 2.0 * r.width();
                if s.rotation != 0.0 {
                    deg = s.rotation * off;
                    let hub = pos2(r.left() + s.pivot * r.width(), r.center().y);
                    let (sin, cos) = deg.to_radians().sin_cos();
                    let radius = cx - hub.x;
                    (hub + vec2(radius * cos, radius * sin), max)
                } else {
                    (pos2(cx, r.top() + at * r.height()), max)
                }
            } else {
                let max = vec2(spacing * r.width() * grow * 0.96, (b - a) * r.height());
                (pos2(r.left() + at * r.width(), r.bottom() - (a + b) / 2.0 * r.height()), max)
            };
            if !p.clip_rect().expand2(max).contains(center) {
                continue;
            }
            let i = self.view[(self.sel as i32 + k).rem_euclid(n) as usize];
            let (tex, label) = self.wheel_tex(ctx, i, k == 0 && resting);
            let name = if label == Label::None { String::new() } else { self.item_name(i) };
            let alpha = 1.0 - (1.0 - s.alpha) * off.abs().min(1.0);
            let tint = Color32::WHITE.gamma_multiply(alpha);
            let size = tex.as_ref().map_or(vec2(max.x.min(max.y * 1.6), max.y * 0.6), |t| fit_size(t.size(), max, false));
            let several = self.members(i).len();
            Self::draw_stack(p, tex.as_ref().map(|t| t.full.id()), center, size, deg, several, alpha);
            if let Some(t) = &tex {
                draw_rotated(p, t.full.id(), center, size, deg, tint);
            }
            if several > 0 {
                Self::draw_count(p, center, size, several, alpha);
            }
            if label == Label::Banner && tex.is_some() {
                // As large as possible, but not wider than the plate
                let f = |s: f32| p.layout_no_wrap(name.clone(), FontId::new(s, self.family("builtin:bold")), tint);
                let full = (size.y * 0.115).max(8.0);
                let g = f(full * (size.x * 0.70 / f(full).size().x.max(1.0)).min(1.0));
                p.galley(center + vec2(0.0, size.y * BANNER) - g.size() / 2.0, g, tint);
            } else if label != Label::None {
                let mut job = LayoutJob::simple(name, font((size.y * 0.2).clamp(9.0, 30.0)), tint, size.x * 0.85);
                job.halign = egui::Align::Center;
                let g = p.layout_job(job);
                p.galley(center - vec2(0.0, g.size().y / 2.0), g, tint);
            }
            if matches!(i, Item::Table(t) if self.tables[t].favorite) {
                // The number of tables has the right corner
                let c = center + vec2(size.x * if several > 0 { -0.42 } else { 0.42 }, -size.y * 0.42);
                p.text(c, Align2::CENTER_CENTER, "★", font((size.y * 0.16).clamp(10.0, 32.0)), ACCENT.gamma_multiply(alpha));
            }
            cells.push((k, Rect::from_center_size(center, size)));
        }
        if self.menu.is_some() || self.extra.is_some() || self.session.is_some() {
            return;
        }
        let resp = ui.interact(r.intersect(p.clip_rect()), ui.id().with("wheel"), Sense::click_and_drag());
        if swallow {
            return;
        }
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            // Cells drawn last lie in front
            match cells.iter().rev().find(|c| c.1.contains(pos)).map(|c| c.0) {
                Some(0) if matches!(self.item(), Some(Item::Table(_))) => self.open_menu(),
                Some(0) => self.enter(),
                Some(k) => self.nav(k),
                None => {}
            }
        }
        if resp.dragged() {
            let step = if s.vertical { resp.drag_delta().y / (spacing * r.height()) } else { resp.drag_delta().x / (spacing * r.width()) };
            self.anim += step;
            while self.anim.abs() > 0.5 && n > 1 {
                let d = self.anim.signum();
                self.nav(-d as i32);
            }
        }
        let scroll = ui.input(|i| i.raw_scroll_delta.y);
        if scroll != 0.0 {
            self.nav(if scroll > 0.0 { -1 } else { 1 });
        }
    }

    fn draw_list(&mut self, ui: &mut egui::Ui, p: &Painter, f: &Font, r: Rect, screen: Rect, swallow: bool) {
        let size = f.size * screen.height();
        let row = size * 1.5;
        let rows = (r.height() / row).floor().max(1.0) as usize;
        let first = self.sel.saturating_sub(rows / 2).min(self.view.len().saturating_sub(rows));
        let p = p.with_clip_rect(r.intersect(p.clip_rect()));
        let mut click = None;
        for (line, v) in (first..self.view.len().min(first + rows)).enumerate() {
            let rr = Rect::from_min_size(pos2(r.left(), r.top() + line as f32 * row), vec2(r.width(), row));
            let on = v == self.sel;
            if on {
                p.rect_filled(rr, 4.0, ACCENT.gamma_multiply(0.35));
            }
            let c = if on { Color32::WHITE } else { Color32::from_gray(180) };
            let name = match self.view[v] {
                Item::Back => format!("‹ {}", self.item_name(Item::Back)),
                i @ Item::List(_) => format!("› {}", self.item_name(i)),
                i if !self.members(i).is_empty() => format!("{}  ({})", self.item_name(i), self.members(i).len()),
                i => self.item_name(i),
            };
            p.text(rr.left_center() + vec2(size * 0.5, 0.0), Align2::LEFT_CENTER, name, FontId::new(size, self.family(&f.file)), c);
            if self.menu.is_none() && self.extra.is_none() && ui.interact(rr, ui.id().with(("list", line)), Sense::click()).clicked() {
                click = Some(v);
            }
        }
        if let Some(v) = click.filter(|_| !swallow) {
            self.nav(v as i32 - self.sel as i32);
        }
    }

    /// Footer with playlist and keys; after a change the name of the list appears in large letters.
    fn draw_hints(&mut self, p: &Painter, screen: Rect, u: f32) {
        let bar = screen.with_min_y(screen.bottom() - 26.0 * u);
        p.rect_filled(bar, 0.0, Color32::from_black_alpha(170));
        let name = self.playlists.path_name(self.playlists.active);
        let tables = |v: &[Item]| v.iter().filter(|i| matches!(i, Item::Table(_))).count();
        let total = tables(&self.view);
        let count = match self.item() {
            _ if matches!(self.playlists.active, Active::Home | Active::Root) => String::new(),
            Some(Item::Table(_)) => format!("  {}/{total}", tables(&self.view[..=self.sel])),
            _ => format!("  {total}"),
        };
        let filter = if self.cfg.filter == crate::config::Filter::None || self.playlists.active == Active::Home { "" } else { tr(" · gefiltert", " · filtered") };
        let left = format!("♫ {name}{count}{filter}");
        let lr = p.text(bar.left_center() + vec2(12.0 * u, 0.0), Align2::LEFT_CENTER, left, font(15.0 * u), ACCENT);
        let (long, short) = if self.group.is_some() {
            (tr("Enter Spielen   ←→ Version   F10 Menü   F Favorit   Esc Zurück", "Enter Play   ←→ Version   F10 Menu   F Favorite   Esc Back"), tr("Enter Spielen   Esc Zurück", "Enter Play   Esc Back"))
        } else if matches!(self.item(), Some(Item::Table(_))) {
            (
                tr("Enter Spielen   F10 Menü   P Playlists   Bild↑↓ Liste   F Favorit   Esc Zurück", "Enter Play   F10 Menu   P Playlists   PgUp/Dn List   F Favorite   Esc Back"),
                tr("Enter Spielen   F10 Menü   Esc Zurück", "Enter Play   F10 Menu   Esc Back"),
            )
        } else if self.playlists.active == Active::Home {
            (tr("Enter Öffnen   F10 Menü   Bild↑↓ Liste   Esc Beenden", "Enter Open   F10 Menu   PgUp/Dn List   Esc Quit"), tr("Enter Öffnen   Esc Beenden", "Enter Open   Esc Quit"))
        } else {
            (tr("Enter Öffnen   F10 Menü   Bild↑↓ Liste   Esc Zurück", "Enter Open   F10 Menu   PgUp/Dn List   Esc Back"), tr("Enter Öffnen   Esc Zurück", "Enter Open   Esc Back"))
        };
        // Only where there is something to see
        let more = if self.selected().is_some_and(|t| !crate::extras::files(t).is_empty()) { tr("M Medien   ", "M Media   ") } else { "" };
        for text in [&format!("{more}{long}"), long, short] {
            let g = p.layout_no_wrap(text.into(), font(13.0 * u), Color32::from_gray(190));
            let x = bar.right() - 12.0 * u - g.size().x;
            if x > lr.right() + 12.0 * u {
                p.galley(pos2(x, bar.center().y - g.size().y / 2.0), g, Color32::WHITE);
                break;
            }
        }
        if let Some(t) = self.list_since.map(|t| t.elapsed().as_secs_f32()) {
            if t > 1.6 {
                self.list_since = None;
                return;
            }
            let a = ((1.6 - t) / 0.4).clamp(0.0, 1.0);
            let g = p.layout_no_wrap(if total > 0 { format!("{name}  ({total})") } else { name }, FontId::new(34.0 * u, self.family("builtin:bold")), Color32::WHITE.gamma_multiply(a));
            let r = Rect::from_center_size(pos2(screen.center().x, screen.top() + screen.height() * 0.45), g.size() + vec2(48.0, 24.0) * u);
            p.rect_filled(r, 12.0 * u, Color32::from_black_alpha(200).gamma_multiply(a));
            p.rect_stroke(r, 12.0 * u, Stroke::new(2.0 * u, ACCENT.gamma_multiply(a)), egui::StrokeKind::Inside);
            p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
        }
    }

    fn draw_toast(&mut self, p: &Painter, screen: Rect, u: f32) {
        let Some((text, since)) = &self.toast else { return };
        if since.elapsed() > Duration::from_secs(5) {
            self.toast = None;
            return;
        }
        let g = p.layout(text.clone(), font(17.0 * u), Color32::WHITE, screen.width() * 0.8);
        let r = Rect::from_center_size(pos2(screen.center().x, screen.top() + 30.0 * u + g.size().y / 2.0), g.size() + vec2(32.0, 18.0) * u);
        p.rect_filled(r, 8.0 * u, Color32::from_rgba_unmultiplied(20, 20, 24, 235));
        p.rect_stroke(r, 8.0 * u, Stroke::new(1.5 * u, ACCENT), egui::StrokeKind::Inside);
        p.galley(r.center() - g.size() / 2.0, g, Color32::WHITE);
    }

    /// Backglass, score view and topper in windows of their own
    fn draw_outputs(&mut self, ctx: &egui::Context) {
        for b in &self.backdrops {
            let vb = egui::ViewportBuilder::default().with_title(&b.title).with_decorations(false).with_taskbar(false).with_active(false);
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(&b.title), vb, |ctx, _| {
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |_| {});
            });
        }
        let playing = self.session.as_ref().is_some_and(|s| s.phase == Phase::Playing);
        let table = self.shown();
        let main = ctx.content_rect();
        for i in 0..self.outputs.len() {
            let (title, kind, turns) = (self.outputs[i].title.clone(), self.outputs[i].media, self.outputs[i].turns);
            let file = table.as_ref().filter(|_| !playing).and_then(|t| t.media(kind)).cloned();
            let layers = self.faded(ctx, title.clone(), file, main, false);
            let vb = egui::ViewportBuilder::default().with_title(&title).with_decorations(false).with_taskbar(false).with_active(false);
            let close = ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(&title), vb, |ctx, _| {
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
                    for (t, alpha) in &layers {
                        draw_media(ui.painter(), t, ui.max_rect(), Fit::Contain, Some(turns as f32 * 90.0), false, *alpha);
                    }
                });
                ctx.input(|i| i.viewport().close_requested())
            });
            if close {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }
}

/// Splits a line into normal, **bold** and *emphasized* parts.
fn inline<'a>(line: &str, s: &'a TextSpec) -> Vec<(String, Option<&'a Style>)> {
    let mut out = vec![];
    for (i, part) in line.split("**").enumerate() {
        if i % 2 == 1 {
            out.push((part.to_string(), Some(&s.strong)));
            continue;
        }
        let pieces: Vec<&str> = part.split('*').collect();
        // A single asterisk belongs to the text
        if pieces.len() % 2 == 0 {
            out.push((part.to_string(), None));
            continue;
        }
        out.extend(pieces.iter().enumerate().map(|(j, t)| (t.to_string(), (j % 2 == 1).then_some(&s.emphasis))));
    }
    out.retain(|p| !p.0.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values() {
        let t = Table { title: "24".into(), runtime: 638, last_played: "2026-12-13T13:04:40Z".into(), ..Default::default() };
        assert_eq!(placeholder(&t, "runtime").unwrap(), "10 min");
        assert_eq!(placeholder(&t, "last-played").unwrap(), "13.12.2026");
        assert_eq!(placeholder(&t, "year").unwrap(), "");
        assert_eq!(placeholder(&t, "no-media:Logo").unwrap(), "1");
        assert!(placeholder(&t, "foo").is_none());
        assert_eq!(runtime(3700), "1 h 1 min");
    }
}
