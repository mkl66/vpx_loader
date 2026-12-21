//! Records the screens of a running table as media. A key opens a small window in front of VPX for the choice.

use crate::app::App;
use crate::config::tr;
use crate::input::Act;
use crate::launcher::Phase;
use crate::library::{rank, split_media};
use crate::media::ffmpeg_command;
use crate::rotate;
use crate::view::{ACCENT, font};
use crate::win::{self, Win};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke, pos2, vec2};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TITLE: &str = "VPX Loader Capture";
/// Medium and window title of VPX
const SCREENS: [(&str, &str); 4] = [
    ("Playfield", "Visual Pinball Player"),
    ("Backglass", "Visual Pinball Backglass"),
    ("ScoreView", "Visual Pinball Score View"),
    ("Topper", "Visual Pinball Topper"),
];
/// Keys to choose from (F4 to F10); VPX uses F1, F3, F11 and F12 itself
pub const KEYS: [i32; 8] = [0, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79];
/// Seconds to choose from; 0: until the key is pressed
const LENGTHS: [u32; 10] = [0, 5, 10, 15, 20, 30, 45, 60, 90, 120];
const LONGEST: u32 = 600;
/// Until then the selection has disappeared from the screen
const LEAD: Duration = Duration::from_millis(400);

pub fn key_name(vk: i32) -> String {
    if vk == 0 { tr("aus", "off").into() } else { format!("F{}", vk - 0x6F) }
}

#[derive(Default)]
pub enum Capture {
    #[default]
    Off,
    Popup(Popup),
    Recording(Recording),
    Done(String, Instant),
}

struct Screen {
    medium: &'static str,
    win: Win,
    on: bool,
}

pub struct Popup {
    table: PathBuf,
    name: String,
    /// The files in the media folder of the table
    files: Vec<PathBuf>,
    screens: Vec<Screen>,
    sel: usize,
    /// Start has been pressed once and would replace files
    armed: bool,
    probe: Receiver<Result<Encoder, String>>,
    encoder: Option<Result<Encoder, String>>,
    /// Closing, with or without a recording. Waits until the keys are released, otherwise they would reach the game.
    leave: Option<bool>,
    placed: bool,
}

pub struct Recording {
    table: PathBuf,
    start: Instant,
    secs: u32,
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<PathBuf, String>>,
    threads: Vec<JoinHandle<()>>,
    saved: usize,
    errors: Vec<String>,
    placed: bool,
}

type Encoder = &'static [&'static str];
/// The graphics card first, so that the game does not stutter
const ENCODERS: [Encoder; 4] = [
    &["h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "20", "-b:v", "0"],
    &["h264_amf", "-rc", "cqp", "-qp_i", "20", "-qp_p", "22"],
    &["h264_qsv", "-global_quality", "20"],
    &["libx264", "-preset", "veryfast", "-crf", "18"],
];

/// Can this ffmpeg record, and with which encoder?
fn probe(ffmpeg: &Path) -> Result<Encoder, String> {
    if cfg!(windows) {
        let out = ffmpeg_command(ffmpeg).args(["-h", "filter=gfxcapture"]).output().map_err(|e| e.to_string())?;
        if !String::from_utf8_lossy(&out.stdout).contains("hwnd") {
            return Err(tr("Aufnahmen brauchen ffmpeg 8.1 oder neuer", "Recording needs ffmpeg 8.1 or newer").into());
        }
    }
    let works = |e: &Encoder| {
        let mut c = ffmpeg_command(ffmpeg);
        c.args(["-f", "lavfi", "-i", "color=s=640x480:r=60", "-frames:v", "3", "-pix_fmt", "yuv420p", "-c:v"]).args(*e).args(["-f", "null", "-"]);
        c.stdout(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    ENCODERS.into_iter().find(works).ok_or_else(|| tr("ffmpeg kann kein H.264-Video schreiben", "ffmpeg cannot write H.264 video").into())
}

/// Reads the window itself, so that nothing in front of it gets into the picture.
/// 8 bits also suit an HDR playfield: the result is as bright as the usual media.
fn command(ffmpeg: &Path, w: Win, video: bool, secs: u32, enc: Encoder, out: &Path) -> Command {
    let mut c = ffmpeg_command(ffmpeg);
    c.args(["-v", "error", "-y"]);
    #[cfg(windows)]
    let download = {
        c.args(["-f", "lavfi", "-i"]).arg(format!("gfxcapture=hwnd={}:capture_cursor=0:max_framerate=60", w as usize));
        "hwdownload,format=bgra,"
    };
    #[cfg(not(windows))]
    let download = {
        c.args(["-f", "x11grab", "-framerate", "60", "-draw_mouse", "0", "-window_id"]).arg(w.to_string());
        c.arg("-i").arg(std::env::var_os("DISPLAY").unwrap_or_else(|| ":0".into()));
        ""
    };
    if video {
        let vf = format!("{download}crop=trunc(iw/2)*2:trunc(ih/2)*2,fps=60,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p");
        c.args(["-vf", &vf, "-t", &secs.to_string(), "-c:v"]).args(enc);
        c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        c.args(["-movflags", "+faststart", "-f", "mp4"]);
    } else {
        c.args(["-vf", &format!("{download}format=rgb24"), "-frames:v", "1", "-update", "1", "-c:v", "png", "-f", "image2"]);
    }
    c.arg(out).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    c
}

/// Files of the same name that would be shown instead of the new one
fn replaced<'a>(files: &'a [PathBuf], medium: &str, stem: &str, video: bool) -> Vec<&'a PathBuf> {
    let min = rank(Path::new(if video { "x.mp4" } else { "x.png" }), false);
    let same = |f: &Path| split_media(f).is_some_and(|(m, n)| m == medium.to_lowercase() && n == stem.to_lowercase());
    files.iter().filter(|f| same(f) && rank(f, false) >= min).collect()
}

fn list(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn stem(table: &Path) -> String {
    table.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

struct Job {
    cmd: Command,
    medium: &'static str,
    stem: String,
    dir: PathBuf,
    part: PathBuf,
    video: bool,
    secs: u32,
}

impl Job {
    fn run(mut self, stop: &AtomicBool) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        std::thread::sleep(LEAD);
        let r = self.record(stop).and_then(|()| self.keep());
        if r.is_err() {
            let _ = std::fs::remove_file(&self.part);
        }
        r.map_err(|e| format!("{}: {e}", self.medium))
    }

    fn record(&mut self, stop: &AtomicBool) -> Result<(), String> {
        let mut child = self.cmd.spawn().map_err(|e| e.to_string())?;
        let mut err = child.stderr.take();
        let log = std::thread::spawn(move || {
            let mut b = vec![];
            let _ = err.as_mut().map(|e| e.read_to_end(&mut b));
            String::from_utf8_lossy(&b).trim().lines().last().unwrap_or_default().to_string()
        });
        let mut input = child.stdin.take();
        let mut end = Instant::now() + Duration::from_secs(self.secs as u64 + 4);
        let status = loop {
            if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
                break Some(s);
            }
            let late = Instant::now() > end;
            if late && input.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            if (late || stop.load(Ordering::Relaxed))
                && let Some(mut i) = input.take()
            {
                // This is how ffmpeg completes the file
                let _ = i.write_all(b"q\n");
                end = Instant::now() + Duration::from_secs(6);
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        let log = log.join().unwrap_or_default();
        let size = std::fs::metadata(&self.part).map_or(0, |m| m.len());
        // A video without a single picture is only a few hundred bytes long
        if status.is_some_and(|s| s.success()) && size > if self.video { 1500 } else { 60 } {
            return Ok(());
        }
        Err(if log.is_empty() { tr("keine Bilder erhalten", "no pictures received").into() } else { log })
    }

    /// Puts the recording in its place; what was there goes to the recycle bin
    fn keep(&self) -> Result<PathBuf, String> {
        for f in replaced(&list(&self.dir), self.medium, &self.stem, self.video) {
            trash::delete(f).map_err(|e| e.to_string())?;
        }
        let to = self.dir.join(format!("({}) {}.{}", self.medium, self.stem, if self.video { "mp4" } else { "png" }));
        std::fs::rename(&self.part, &to).map_err(|e| e.to_string())?;
        Ok(to)
    }
}

impl Popup {
    /// Rows: the screens, then kind, length and start
    fn rows(&self) -> usize {
        self.screens.len() + 3
    }

    /// Screens whose files would be replaced
    fn replaces(&self, video: bool) -> usize {
        let stem = stem(&self.table);
        self.screens.iter().filter(|s| s.on && !replaced(&self.files, s.medium, &stem, video).is_empty()).count()
    }
}

impl App {
    /// Notices the key even between two frames, because hardly anything is drawn during the game. true: pressed just now
    pub fn watch_capture_key(&mut self) -> bool {
        let pid = self.session.as_ref().filter(|s| s.phase == Phase::Playing && s.table.is_some()).map(|s| s.child.id());
        let key = self.cfg.capture_key;
        let down = key != 0 && pid.is_some_and(|p| win::is_foreground(p) || win::we_are_foreground()) && win::key_down(key);
        let hit = down && !self.capture_key.0;
        self.capture_key = (down, self.capture_key.1 || hit);
        hit
    }

    /// Is the capture window open for a choice?
    pub fn capture_popup(&self) -> bool {
        matches!(self.capture, Capture::Popup(_))
    }

    fn open_capture(&mut self) -> Capture {
        let Some((table, pid)) = self.session.as_ref().and_then(|s| Some((s.table.clone()?, s.child.id()))) else { return Capture::Off };
        let Some(ff) = self.media.ffmpeg.clone() else {
            return Capture::Done(tr("ffmpeg nicht gefunden", "ffmpeg not found").into(), Instant::now());
        };
        let windows = win::windows_of(pid);
        let screens: Vec<Screen> = SCREENS
            .iter()
            .filter_map(|(medium, title)| {
                let win = windows.iter().find(|w| win::title(w.0) == *title)?.0;
                Some(Screen { medium, win, on: self.cfg.capture_screens.iter().any(|c| c == medium) })
            })
            .collect();
        if screens.is_empty() {
            let text = tr("Kein Fenster von VPX zum Aufnehmen gefunden", "Found no window of VPX to record").to_string();
            self.capture_note = Some(text.clone());
            return Capture::Done(text, Instant::now());
        }
        let (tx, probe_rx) = channel();
        std::thread::spawn(move || tx.send(probe(&ff)));
        let name = self.tables.iter().find(|t| t.path == table).map_or_else(|| stem(&table), |t| t.title.clone());
        let files = list(&table.with_file_name("medias"));
        let sel = screens.len() + 2;
        Capture::Popup(Popup { table, name, files, screens, sel, armed: false, probe: probe_rx, encoder: None, leave: None, placed: false })
    }

    pub fn tick_capture(&mut self, acts: &[Act]) {
        let hit = std::mem::take(&mut self.capture_key.1);
        self.capture = match std::mem::take(&mut self.capture) {
            Capture::Off | Capture::Done(..) if hit => self.open_capture(),
            Capture::Done(_, t) if t.elapsed() > Duration::from_secs(4) || self.session.is_none() => Capture::Off,
            Capture::Popup(_) if self.session.is_none() => Capture::Off,
            Capture::Popup(p) => self.tick_popup(p, acts, hit),
            Capture::Recording(mut r) => {
                if hit || self.session.is_none() {
                    r.stop.store(true, Ordering::Relaxed);
                }
                let done = loop {
                    match r.rx.try_recv() {
                        Ok(Ok(_)) => r.saved += 1,
                        Ok(Err(e)) => r.errors.push(e),
                        Err(TryRecvError::Empty) => break false,
                        Err(TryRecvError::Disconnected) => break true,
                    }
                };
                if done { self.capture_done(r) } else { Capture::Recording(r) }
            }
            c => c,
        };
    }

    fn tick_popup(&mut self, mut p: Popup, acts: &[Act], hit: bool) -> Capture {
        if let Ok(r) = p.probe.try_recv() {
            p.encoder = Some(r);
        }
        if let Some(start) = p.leave {
            if self.any_key_down() {
                return Capture::Popup(p);
            }
            win::focus(p.screens[0].win);
            return if start { self.record(p) } else { Capture::Off };
        }
        if hit {
            p.leave = Some(false);
        }
        let n = p.rows();
        for a in acts {
            match a {
                Act::Up | Act::Prev => (p.sel, p.armed) = ((p.sel + n - 1) % n, false),
                Act::Down | Act::Next => (p.sel, p.armed) = ((p.sel + 1) % n, false),
                Act::Left => self.change_capture(&mut p, -1),
                Act::Right => self.change_capture(&mut p, 1),
                Act::Play | Act::Menu => self.change_capture(&mut p, 0),
                Act::Back => p.leave = Some(false),
                _ => {}
            }
        }
        Capture::Popup(p)
    }

    fn capture_done(&mut self, r: Recording) -> Capture {
        let mut text = match r.saved {
            0 => tr("Nichts aufgenommen", "Nothing recorded").to_string(),
            1 => tr("1 Aufnahme gespeichert", "1 recording saved").to_string(),
            n => format!("{n} {}", tr("Aufnahmen gespeichert", "recordings saved")),
        };
        for e in &r.errors {
            text = format!("{text}\n{e}");
        }
        // The old contents of the files may still be in memory
        self.media.forget();
        self.reload_table(&r.table);
        if self.session.is_none() {
            self.toast(text);
            return Capture::Off;
        }
        self.capture_note = Some(text.clone());
        Capture::Done(text, Instant::now())
    }

    /// Changes the marked row; `d` is 0 for Enter or a click
    fn change_capture(&mut self, p: &mut Popup, d: i32) {
        let (n, c) = (p.screens.len(), &mut self.cfg);
        if p.sel < n {
            p.screens[p.sel].on ^= true;
            // Screens that this table does not have keep their setting
            c.capture_screens.retain(|m| !p.screens.iter().any(|s| s.medium == m));
            c.capture_screens.extend(p.screens.iter().filter(|s| s.on).map(|s| s.medium.to_string()));
        } else if p.sel == n {
            c.capture_video ^= true;
        } else if p.sel == n + 1 {
            let i = LENGTHS.iter().position(|l| *l >= c.capture_secs).unwrap_or(0) as i32;
            c.capture_secs = LENGTHS[(i + if d == 0 { 1 } else { d }).rem_euclid(LENGTHS.len() as i32) as usize];
        } else {
            if d == 0 && matches!(p.encoder, Some(Ok(_))) && p.screens.iter().any(|s| s.on) {
                if p.armed || p.replaces(c.capture_video) == 0 {
                    p.leave = Some(true);
                }
                p.armed = true;
            }
            return;
        }
        p.armed = false;
    }

    fn record(&mut self, p: Popup) -> Capture {
        let (Some(ff), Some(Ok(enc))) = (self.media.ffmpeg.clone(), p.encoder) else { return Capture::Off };
        self.save_config();
        let video = self.cfg.capture_video;
        let secs = if self.cfg.capture_secs == 0 { LONGEST } else { self.cfg.capture_secs };
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stem = stem(&p.table);
        let dir = p.table.with_file_name("medias");
        let mut threads = vec![];
        for s in p.screens.iter().filter(|s| s.on) {
            // Without "(…)" in front, the file does not count as a medium until it is finished
            let part = dir.join(format!("{} {stem}.capture", s.medium));
            let cmd = command(&ff, s.win, video, secs, enc, &part);
            let job = Job { cmd, medium: s.medium, stem: stem.clone(), dir: dir.clone(), part, video, secs: if video { secs } else { 0 } };
            let (tx, stop) = (tx.clone(), stop.clone());
            threads.push(std::thread::spawn(move || {
                let _ = tx.send(job.run(&stop));
            }));
        }
        let start = Instant::now() + LEAD;
        Capture::Recording(Recording { table: p.table, start, secs: self.cfg.capture_secs, stop, rx, threads, saved: 0, errors: vec![], placed: false })
    }

    /// Completes a recording before the program ends
    pub fn finish_capture(&mut self) {
        if let Capture::Recording(r) = std::mem::take(&mut self.capture) {
            r.stop.store(true, Ordering::Relaxed);
            for t in r.threads {
                let _ = t.join();
            }
        }
    }

    pub fn draw_capture(&mut self, ctx: &egui::Context) {
        const COLS: f32 = 520.0;
        // Only Windows keeps a window in front of the game out of the recording
        let (lines, active) = match &self.capture {
            Capture::Popup(p) => (118.0 + p.rows() as f32 * 38.0, true),
            Capture::Recording(_) if cfg!(windows) => (40.0, false),
            Capture::Done(t, _) if cfg!(windows) => (20.0 + 20.0 * t.lines().count() as f32, false),
            _ => return,
        };
        let mut capture = std::mem::take(&mut self.capture);
        // Laid out on the turned playfield screen like everything else, then turned onto it
        let turns = self.turns();
        let [x, y, w, h] = self.main_rect;
        let l = rotate::logical(vec2(w as f32, h as f32), turns);
        let px = (l.x * if active { 0.7 } else { 0.42 }).clamp(300.0, 1000.0).min(l.x);
        let hh = px / COLS * lines;
        let top = if active { (l.y - hh) / 2.0 } else { l.y / 60.0 };
        let r = rotate::rect_to_screen(Rect::from_min_size(pos2((l.x - px) / 2.0, top), vec2(px, hh)), vec2(w as f32, h as f32), turns);
        let rect = [x + r.min.x as i32, y + r.min.y as i32, r.width() as i32, r.height() as i32];
        let vb = egui::ViewportBuilder::default().with_title(TITLE).with_decorations(false).with_taskbar(false).with_always_on_top().with_active(active);
        let (mut clicked, mut close) = (None, false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(TITLE), vb, |ctx, _| {
            close = ctx.input(|i| i.viewport().close_requested());
            let screen = ctx.content_rect();
            let r = Rect::from_min_size(screen.min, rotate::logical(screen.size(), turns));
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                ui.set_clip_rect(r);
                let u = r.width() / COLS;
                let paint = ui.painter().clone();
                paint.rect_filled(r, 0.0, Color32::from_rgb(18, 18, 22));
                paint.rect_stroke(r, 0.0, Stroke::new(2.0 * u, ACCENT), egui::StrokeKind::Inside);
                match &capture {
                    Capture::Popup(p) => clicked = self.draw_popup(ui, p, r, u),
                    Capture::Recording(rec) => {
                        let t = rec.start.elapsed().as_secs() as u32;
                        let time = match rec.secs {
                            _ if !self.cfg.capture_video => String::new(),
                            0 => format!("{t} s   "),
                            s => format!("{} / {s} s   ", t.min(s)),
                        };
                        let text = format!("{time}{} {}", key_name(self.cfg.capture_key), tr("beendet", "stops"));
                        paint.circle_filled(pos2(r.left() + 24.0 * u, r.center().y), 8.0 * u, Color32::from_rgb(230, 40, 40));
                        paint.text(pos2(r.left() + 46.0 * u, r.center().y), Align2::LEFT_CENTER, text, font(19.0 * u), Color32::WHITE);
                    }
                    Capture::Done(t, _) => {
                        paint.text(r.center(), Align2::CENTER_CENTER, t, font(15.0 * u), Color32::WHITE);
                    }
                    Capture::Off => {}
                }
            });
            rotate::shapes(ctx, r, turns);
        });
        let own = win::own_window(TITLE);
        match &mut capture {
            Capture::Popup(p) => {
                if let Some(h) = own.filter(|_| !p.placed) {
                    win::set_topmost(h, true);
                    p.placed = win::place(h, rect);
                    if p.placed {
                        win::focus(h);
                    }
                }
                if close {
                    p.leave = Some(false);
                }
                // The mouse only fits an unturned window
                if let Some(i) = clicked.filter(|_| p.leave.is_none() && turns == 0) {
                    p.armed &= p.sel == i;
                    p.sel = i;
                    self.change_capture(p, 0);
                }
            }
            Capture::Recording(r) if !r.placed => r.placed = own.is_some_and(|h| win::place(h, rect)),
            Capture::Done(..) => {
                if let Some(h) = own {
                    win::place(h, rect);
                }
            }
            _ => {}
        }
        self.capture = capture;
    }

    /// Returns the clicked row
    fn draw_popup(&self, ui: &mut egui::Ui, p: &Popup, r: Rect, u: f32) -> Option<usize> {
        let (dim, c) = (Color32::from_gray(160), &self.cfg);
        let bold = FontId::new(20.0 * u, FontFamily::Name("builtin:bold".into()));
        let paint = ui.painter().clone();
        paint.text(r.min + vec2(20.0, 14.0) * u, Align2::LEFT_TOP, tr("Medien aufnehmen", "Capture media"), bold, ACCENT);
        let mut job = egui::text::LayoutJob::simple_singleline(p.name.clone(), font(15.0 * u), dim);
        job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 40.0 * u);
        paint.galley(r.min + vec2(20.0, 42.0) * u, paint.layout_job(job), dim);
        let (n, mut clicked) = (p.screens.len(), None);
        for i in 0..p.rows() {
            let row = Rect::from_min_size(r.min + vec2(12.0, 70.0 + i as f32 * 38.0) * u, vec2(r.width() - 24.0 * u, 36.0 * u));
            if ui.interact(row, ui.id().with(i), Sense::click()).clicked() {
                clicked = Some(i);
            }
            let on = i == p.sel;
            if on {
                paint.rect_filled(row, 6.0 * u, if p.armed { Color32::from_rgb(150, 30, 30) } else { ACCENT.gamma_multiply(0.3) });
            }
            let mut left = row.left() + 12.0 * u;
            let (label, value) = if i < n {
                let s = &p.screens[i];
                let b = Rect::from_center_size(pos2(left + 9.0 * u, row.center().y), vec2(18.0, 18.0) * u);
                paint.rect_stroke(b, 3.0 * u, Stroke::new(2.0 * u, Color32::from_gray(200)), egui::StrokeKind::Inside);
                if s.on {
                    paint.rect_filled(b.shrink(4.5 * u), 1.0, ACCENT);
                }
                left += 30.0 * u;
                let there = !replaced(&p.files, s.medium, &stem(&p.table), c.capture_video).is_empty();
                (s.medium.to_string(), if there { tr("vorhanden", "exists") } else { "" }.to_string())
            } else if i == n {
                (tr("Art", "Type").into(), if c.capture_video { "Video" } else { tr("Standbild", "Still image") }.into())
            } else if i == n + 1 {
                let v = match c.capture_secs {
                    _ if !c.capture_video => "–".into(),
                    0 => format!("{} {}", tr("bis", "until"), key_name(c.capture_key)),
                    s => format!("{s} s"),
                };
                (tr("Länge", "Length").into(), v)
            } else {
                match &p.encoder {
                    None => (tr("Einen Moment …", "One moment …").into(), String::new()),
                    Some(Err(e)) => (e.clone(), String::new()),
                    Some(Ok(_)) if !p.screens.iter().any(|s| s.on) => (tr("Kein Screen ausgewählt", "No screen selected").into(), String::new()),
                    Some(Ok(_)) if p.armed && p.replaces(c.capture_video) > 0 => {
                        (tr("Vorhandene ersetzen?", "Replace existing files?").into(), tr("Enter bestätigt", "Enter confirms").into())
                    }
                    Some(Ok(_)) => (tr("Aufnahme starten", "Start recording").into(), String::new()),
                }
            };
            let color = if on { Color32::WHITE } else { Color32::from_gray(205) };
            paint.text(pos2(left, row.center().y), Align2::LEFT_CENTER, label, font(18.0 * u), color);
            let value = if on && (i == n || i == n + 1) { format!("‹ {value} ›") } else { value };
            paint.text(pos2(row.right() - 12.0 * u, row.center().y), Align2::RIGHT_CENTER, value, font(16.0 * u), if on { color } else { dim });
        }
        let hint = tr("↑↓ wählen   ←→ ändern   Enter bestätigen   Esc schließen", "↑↓ select   ←→ change   Enter confirm   Esc close");
        paint.text(pos2(r.center().x, r.bottom() - 22.0 * u), Align2::CENTER_CENTER, hint, font(13.0 * u), dim);
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_only_what_would_win() {
        let f: Vec<PathBuf> =
            ["(Playfield) A.mp4", "(Playfield) A.f4v", "(Playfield) A.png", "(Playfield) B.mp4", "(Backglass) A.mp4", "Playfield A.capture"].map(PathBuf::from).into();
        let names = |m, v| replaced(&f, m, "a", v).iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!(names("Playfield", true), ["(Playfield) A.mp4"]);
        assert_eq!(names("Playfield", false), ["(Playfield) A.mp4", "(Playfield) A.f4v", "(Playfield) A.png"]);
        assert!(names("Topper", false).is_empty());
    }

    #[test]
    fn defaults_can_be_chosen() {
        let c = crate::config::Config::default();
        assert_eq!(key_name(c.capture_key), "F10");
        assert!(KEYS.contains(&c.capture_key) && LENGTHS.contains(&c.capture_secs));
        assert!(c.capture_screens.iter().all(|m| SCREENS.iter().any(|s| s.0 == m)));
    }
}
