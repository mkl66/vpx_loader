//! Darstellung: Theme-Elemente, Tabellenrad, Loading-Video und Zusatzfenster.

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
/// Mitte des Schilds auf den eingebauten Wheels, gemessen ab der Bildmitte
const BANNER: f32 = 0.2617;
/// Hersteller und Jahr, wie alle mitgelieferten Themes sie schreiben
const MAKER: &str = "{manufacturer}{#year}{#manufacturer} {/manufacturer}({year}){/year}";

/// Beschriftung einer Radzelle
#[derive(PartialEq)]
enum Label {
    None,
    /// in der Mitte eines leeren Wheels
    Center,
    /// auf dem Schild der eingebauten Wheels
    Banner,
}

/// Dauer der Überblendung zwischen zwei Tischen
const FADE: f32 = 0.22;
/// So lange bleibt das alte Bild stehen, wenn das neue noch lädt
const PATIENCE: Duration = Duration::from_millis(1200);

/// Was eine Bildfläche zeigt und woraus sie gerade überblendet
#[derive(Default)]
pub struct Fade {
    now: Option<(PathBuf, Tex)>,
    old: Option<Tex>,
    since: Option<Instant>,
    waiting: Option<Instant>,
}

impl Fade {
    /// Nimmt das gewünschte Bild entgegen; `tex` fehlt, solange es lädt.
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

    /// Die Bilder von unten nach oben mit ihrer Deckkraft
    fn layers(&mut self) -> Vec<(Tex, f32)> {
        let x = self.since.map_or(1.0, |s| (s.elapsed().as_secs_f32() / FADE).min(1.0));
        let a = x * x * (3.0 - 2.0 * x);
        if a >= 1.0 {
            self.old = None;
        }
        // Gleich große Bilder decken sich; das untere bleibt dann voll stehen, sonst würde es dazwischen dunkel
        let same = |o: &Tex| self.now.as_ref().is_some_and(|n| ((n.1.size().x / n.1.size().y) / (o.size().x / o.size().y) - 1.0).abs() < 0.03);
        let old = self.old.clone().map(|o| (o.clone(), if same(&o) { 1.0 } else { 1.0 - a }));
        old.into_iter().chain(self.now.clone().map(|n| (n.1, a))).collect()
    }
}

fn rgba(c: [f32; 4]) -> Color32 {
    let b = c.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8);
    Color32::from_rgba_unmultiplied(b[0], b[1], b[2], b[3])
}

/// Zeichnet ein Bild in ein Rechteck. rotation None: quer aufgenommene Bilder in Hochkant-Flächen drehen.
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

/// Maßstab der Bedienelemente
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
                Some((Phase::Playing, _)) => return,
                Some((Phase::Loading, true)) => return self.draw_loading(ctx, ui.painter(), screen),
                _ => {}
            }
            self.draw_theme(ctx, ui, screen, swallow_mouse);
            let u = unit(screen);
            if self.session.is_some() {
                self.draw_progress(ui.painter(), screen, u);
            } else if self.menu.is_some() {
                self.draw_menu(ctx, ui, screen, u);
            } else if !(self.jukebox && self.cfg.jukebox_hide_overlays) {
                self.draw_hints(ui.painter(), screen, u);
            }
            self.draw_toast(ui.painter(), screen, u);
        });
        self.draw_outputs(ctx);
    }

    /// Das Loading-Video füllt das Playfield; den Rand füllt eine unscharfe Kopie.
    fn draw_loading(&mut self, ctx: &egui::Context, p: &Painter, screen: Rect) {
        let fit = self.cfg.loading_fit;
        let ready = match self.session.as_mut().and_then(|s| s.video.as_mut()).and_then(|v| v.poll(ctx)) {
            Some(t) => {
                draw_media(p, t, screen, Fit::Cover, None, true, 1.0);
                draw_media(p, t, screen, fit, None, false, 1.0);
                true
            }
            None => false,
        };
        if self.cfg.loading_progress || !ready {
            self.draw_progress(p, screen, unit(screen));
        }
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
        let mut elements = std::mem::take(&mut self.theme.elements);
        for e in elements.iter_mut().filter(|e| e.visible) {
            if self.jukebox && !e.attract {
                continue;
            }
            if self.jukebox && self.cfg.jukebox_hide_overlays && matches!(&e.kind, Kind::Media { source: Source::File(f), .. } if f.extension().is_some_and(|x| x == "webm")) {
                continue;
            }
            let [x, y, rw, rh] = e.rect;
            let mut r = Rect::from_min_size(pos2(x0 + x * w, screen.top() + y * screen.height()), vec2(rw * w, rh * screen.height()));
            // Ist das Fenster breiter als das Theme, reichen Hintergründe trotzdem bis zum Rand
            if x <= 0.0 && x + rw >= 1.0 && w < screen.width() && matches!(e.kind, Kind::Media { .. }) && rh >= 1.0 {
                r = screen;
            }
            self.draw_element(ctx, ui, &p, e, r, screen, table.as_ref(), swallow_mouse);
        }
        self.theme.elements = elements;
        self.preload(ctx, screen);
        if self.tables.is_empty() {
            let u = unit(screen);
            let msg = if self.scanning() {
                tr("Tische werden gesucht …", "Scanning tables …").to_string()
            } else if self.cfg.table_folders.is_empty() {
                tr("Kein Tabellenordner eingestellt. Leertaste öffnet das Menü.", "No tables folder set. Space opens the menu.").to_string()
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
                        self.faded(ctx, format!("{ty}{blur}"), file, screen)
                    }
                };
                for (t, alpha) in layers {
                    draw_media(p, &t, r, if *cover { Fit::Cover } else { Fit::Contain }, *rotation, *blur, alpha);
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

    /// Das Medium einer Fläche samt dem, aus dem es gerade überblendet
    fn faded(&mut self, ctx: &egui::Context, place: String, file: Option<PathBuf>, screen: Rect) -> Vec<(Tex, f32)> {
        let tex = file.as_ref().and_then(|f| self.table_media(ctx, f, screen));
        let fade = self.fades.entry(place).or_default();
        fade.set(file.as_ref(), tex);
        fade.layers()
    }

    /// Lädt die Bilder der Nachbarn im Rad, damit sie beim Blättern sofort da sind.
    fn preload(&mut self, ctx: &egui::Context, screen: Rect) {
        let n = self.view.len() as i32;
        if self.sel_since.elapsed() < Duration::from_millis(350) || n < 2 {
            return;
        }
        let dim = (screen.width().max(screen.height()) * ctx.pixels_per_point()) as u32;
        for d in [1, -1, 2, -2, 3, -3] {
            let Item::Table(t) = self.view[(self.sel as i32 + d).rem_euclid(n) as usize] else { continue };
            for ty in ["playfield", "backglass"].into_iter().chain(self.outputs.iter().map(|o| o.media)) {
                if let Some(f) = self.tables[t].media(ty) {
                    self.media.preload(f, dim);
                }
            }
        }
    }

    /// Medium des gewählten Tisches. Videos starten erst, wenn das Rad kurz stillsteht, bis dahin steht ihr erstes Bild.
    fn table_media(&mut self, ctx: &egui::Context, f: &PathBuf, screen: Rect) -> Option<Tex> {
        let dim = (screen.width().max(screen.height()) * ctx.pixels_per_point()) as u32;
        if self.sel_since.elapsed() > Duration::from_millis(250) {
            self.media.moving(ctx, f, dim)
        } else if self.sel_since.elapsed() < Duration::from_millis(60) {
            // Beim schnellen Blättern nur zeigen, was schon da ist
            self.media.cached(f, dim)
        } else {
            self.media.still(f, dim)
        }
    }

    fn family(&self, file: &str) -> FontFamily {
        if self.families.contains(file) { FontFamily::Name(file.into()) } else { FontFamily::Proportional }
    }

    /// Infozeilen: Version, Erscheinungsdatum und die Playlists des Tisches
    fn detail_lines(&mut self, t: &Table) -> String {
        // Eine Playlist: Anzahl der Tische und Unterlisten
        if t.path.as_os_str().is_empty() {
            return t.description.clone();
        }
        let settled = self.sel_since.elapsed() > Duration::from_millis(150);
        let (version, date) = match self.details.get(&t.path, settled) {
            None => ("…".into(), "…".into()),
            Some(d) => {
                let version = if d.version.is_empty() { t.version.clone() } else { d.version };
                let date = match (d.released.is_empty(), d.saved.is_empty()) {
                    (false, _) => format_date(&d.released),
                    // Kein Ersatz für das Erscheinungsdatum, aber ein Anhaltspunkt
                    (true, false) => format!("{} {})", tr("unbekannt (gespeichert", "unknown (saved"), format_date(&d.saved)),
                    _ => tr("unbekannt", "unknown").into(),
                };
                (if version.is_empty() { tr("unbekannt", "unknown").into() } else { version }, date)
            }
        };
        let mut text = format!("**Version:** {version}\n**{}:** {date}", tr("Erschienen", "Released"));
        let lists = self.playlists.containing(&t.key);
        if !lists.is_empty() {
            text += &format!("\n**Playlists:** {}", lists.join(", "));
        }
        text
    }

    /// Text eines Themes. Tischinfos stehen hell auf einer dunklen Fläche, damit sie über jedem Playfield lesbar sind.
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
        // Bei Playlists setzt detail_lines die Beschreibung ein
        let list = t.path.as_os_str().is_empty();
        let mut md = expand(&s.markdown, &|k| if list && k == "description" { Some(String::new()) } else { placeholder(t, k) });
        let mut size = s.font.size * h;
        let mut color = rgba(s.color);
        if about_table {
            color = Color32::from_gray(240);
            if main_info {
                size = size.max(0.019 * h);
                // Hinter die Zeile mit Hersteller und Jahr, sonst ans Ende
                let at = s.markdown.split('\n').position(|l| l.contains("{manufacturer}")).map(|_| expand(MAKER, &|k| placeholder(t, k)));
                let extra = self.detail_lines(t);
                let mut lines: Vec<&str> = md.split('\n').collect();
                let i = at.and_then(|m| lines.iter().position(|l| !m.is_empty() && l.trim_end().ends_with(&m))).map_or(lines.len(), |i| i + 1);
                lines.insert(i, &extra);
                md = lines.join("\n").trim_end().to_string();
            } else {
                // Einzeiler wie der Dateiname: senkrecht nicht enger als das Feld des Themes
                r = Rect::from_min_max(pos2(r.left(), outer.top()), pos2(r.right(), outer.bottom()));
            }
        }

        // Erst alles anordnen, dann die Fläche in passender Größe darunterlegen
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
            // Bild: ![Text](table-type:Logo)
            if let Some((_, src)) = line.trim().strip_prefix("![").and_then(|l| l.strip_suffix(')')).and_then(|l| l.split_once("](")) {
                let file = match src.split_once(':') {
                    Some(("table-type", ty)) => t.media(ty).cloned(),
                    Some(("theme-file", f)) => Some(self.theme.dir.join(f)),
                    _ => None,
                };
                if let Some(tex) = file.and_then(|f| self.table_media(ctx, &f, screen)) {
                    let s = tex.size() * (r.width() / tex.size().x).min(1.0);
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
            p.rect_filled(area.intersect(outer.expand2(vec2(0.0, pad[1]))), 0.008 * h, Color32::from_black_alpha(205));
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

    /// Bild einer Radzelle und wo ihr Name steht. Nur die stehende Auswahl ist animiert.
    fn wheel_tex(&mut self, ctx: &egui::Context, i: Item, animate: bool) -> (Option<Tex>, Label) {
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
        // Wenige Tische erscheinen nur einmal, viele laufen endlos um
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
            if let Some(t) = &tex {
                draw_rotated(p, t.full.id(), center, size, deg, tint);
            }
            if label == Label::Banner && tex.is_some() {
                // So groß wie möglich, aber nicht breiter als das Schild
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
                let c = center + vec2(size.x * 0.42, -size.y * 0.42);
                p.text(c, Align2::CENTER_CENTER, "★", font((size.y * 0.16).clamp(10.0, 32.0)), ACCENT.gamma_multiply(alpha));
            }
            cells.push((k, Rect::from_center_size(center, size)));
        }
        if self.menu.is_some() || self.session.is_some() {
            return;
        }
        let resp = ui.interact(r.intersect(p.clip_rect()), ui.id().with("wheel"), Sense::click_and_drag());
        if swallow {
            return;
        }
        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            // Zuletzt gezeichnete Zellen liegen vorn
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
                i => self.item_name(i),
            };
            p.text(rr.left_center() + vec2(size * 0.5, 0.0), Align2::LEFT_CENTER, name, FontId::new(size, self.family(&f.file)), c);
            if self.menu.is_none() && ui.interact(rr, ui.id().with(("list", line)), Sense::click()).clicked() {
                click = Some(v);
            }
        }
        if let Some(v) = click.filter(|_| !swallow) {
            self.nav(v as i32 - self.sel as i32);
        }
    }

    /// Fußzeile mit Playlist und Tasten; beim Wechsel erscheint der Name der Liste groß.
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
        let (long, short) = if matches!(self.item(), Some(Item::Table(_))) {
            (
                tr("Enter Spielen   Leertaste Menü   P Playlists   Bild↑↓ Liste   F Favorit   Esc Zurück", "Enter Play   Space Menu   P Playlists   PgUp/Dn List   F Favorite   Esc Back"),
                tr("Enter Spielen   Leertaste Menü   Esc Zurück", "Enter Play   Space Menu   Esc Back"),
            )
        } else if self.playlists.active == Active::Home {
            (tr("Enter Öffnen   Leertaste Menü   Bild↑↓ Liste   Esc Beenden", "Enter Open   Space Menu   PgUp/Dn List   Esc Quit"), tr("Enter Öffnen   Esc Beenden", "Enter Open   Esc Quit"))
        } else {
            (tr("Enter Öffnen   Leertaste Menü   Bild↑↓ Liste   Esc Zurück", "Enter Open   Space Menu   PgUp/Dn List   Esc Back"), tr("Enter Öffnen   Esc Zurück", "Enter Open   Esc Back"))
        };
        for text in [long, short] {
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

    /// Backglass, ScoreView und Topper in eigenen Fenstern
    fn draw_outputs(&mut self, ctx: &egui::Context) {
        let playing = self.session.as_ref().is_some_and(|s| s.phase == Phase::Playing);
        let table = self.shown();
        let main = ctx.content_rect();
        for i in 0..self.outputs.len() {
            let (title, kind) = (self.outputs[i].title.clone(), self.outputs[i].media);
            let file = table.as_ref().filter(|_| !playing).and_then(|t| t.media(kind)).cloned();
            let layers = self.faded(ctx, title.clone(), file, main);
            let vb = egui::ViewportBuilder::default().with_title(&title).with_decorations(false).with_taskbar(false).with_active(false);
            let close = ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(&title), vb, |ctx, _| {
                egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::BLACK)).show(ctx, |ui| {
                    for (t, alpha) in &layers {
                        draw_media(ui.painter(), t, ui.max_rect(), Fit::Contain, Some(0.0), false, *alpha);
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

/// Zerlegt eine Zeile in normale, **fette** und *betonte* Abschnitte.
fn inline<'a>(line: &str, s: &'a TextSpec) -> Vec<(String, Option<&'a Style>)> {
    let mut out = vec![];
    for (i, part) in line.split("**").enumerate() {
        if i % 2 == 1 {
            out.push((part.to_string(), Some(&s.strong)));
            continue;
        }
        let pieces: Vec<&str> = part.split('*').collect();
        // Ein einzelner Stern gehört zum Text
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
