//! Records the screens of a running table as media. A key opens a small window in front of VPX for the choice.

use crate::app::App;
use crate::config::tr;
use crate::input::Act;
use crate::launcher::Phase;
use crate::library::{rank, split_media};
use crate::media::{ffmpeg_command, mark_upright};
use crate::rotate;
use crate::view::{ACCENT, font};
use crate::win::{self, Win};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke, pos2, vec2};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TITLE: &str = "VPX Loader Capture";
/// The display during a recording, where it is a window of its own
const FLOAT_TITLE: &str = "VPX Loader Recording";
/// Medium and window title of VPX
const SCREENS: [(&str, &str); 4] = [
    ("Playfield", "Visual Pinball Player"),
    ("Backglass", "Visual Pinball Backglass"),
    ("ScoreView", "Visual Pinball Score View"),
    ("Topper", "Visual Pinball Topper"),
];
/// Since 22 December 2026 VPX names the playfield window after the table: "Table - Visual Pinball"
const TABLE_TITLE: &str = " - Visual Pinball";

/// Does the window with this title show the medium?
fn shows(medium: &str, expected: &str, title: &str) -> bool {
    title == expected || medium == "Playfield" && title.ends_with(TABLE_TITLE)
}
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
    /// The name in parentheses of the file
    name: String,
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
const ENCODERS: [Encoder; 5] = [
    &["h264_nvenc", "-preset", "p5", "-rc", "vbr", "-cq", "20", "-b:v", "0"],
    &["h264_amf", "-rc", "cqp", "-qp_i", "20", "-qp_p", "22"],
    // Intel: first on the circuits made for it, otherwise it shares the units that also draw the game
    &["h264_qsv", "-low_power", "1", "-global_quality", "20"],
    &["h264_qsv", "-global_quality", "20"],
    &["libx264", "-preset", "veryfast", "-crf", "18"],
];

/// How an encoder did with 120 pictures, two seconds of a recording
#[derive(Clone, Copy, PartialEq, Debug)]
enum Trial {
    Fails,
    Slow,
    Keeps,
}

/// More generous than the two seconds, because starting the encoder takes its time too
const TRIAL_TIME: Duration = Duration::from_millis(3500);

/// The first encoder that keeps up. If none does, the last one that works at all: the processor.
fn choose(trials: impl Iterator<Item = Trial>) -> Option<usize> {
    let mut slow = None;
    for (i, t) in trials.enumerate() {
        match t {
            Trial::Keeps => return Some(i),
            Trial::Slow => slow = Some(i),
            Trial::Fails => {}
        }
    }
    slow
}

/// Can this ffmpeg record, and with which encoder? Tried in the size of the window and next to the running game, which
/// may leave the graphics card too little time.
fn probe(ffmpeg: &Path, [w, h]: [i32; 2]) -> Result<Encoder, String> {
    if cfg!(windows) {
        let out = ffmpeg_command(ffmpeg).args(["-h", "filter=gfxcapture"]).output().map_err(|e| e.to_string())?;
        if !String::from_utf8_lossy(&out.stdout).contains("hwnd") {
            return Err(tr("Aufnahmen brauchen ffmpeg 8.1 oder neuer", "Recording needs ffmpeg 8.1 or newer").into());
        }
    }
    let size = format!("color=s={}x{}:r=60", w & !1, h & !1);
    let trial = |e: &Encoder| {
        let mut c = ffmpeg_command(ffmpeg);
        c.args(["-f", "lavfi", "-i", &size, "-frames:v", "120", "-pix_fmt", "yuv420p", "-c:v"]).args(*e).args(["-f", "null", "-"]);
        let Ok(mut c) = c.stdin(Stdio::null()).stdout(Stdio::null()).spawn() else { return Trial::Fails };
        let start = Instant::now();
        loop {
            match c.try_wait() {
                Ok(Some(s)) if s.success() => return Trial::Keeps,
                Ok(None) if start.elapsed() < TRIAL_TIME => std::thread::sleep(Duration::from_millis(15)),
                r => {
                    let _ = c.kill();
                    let _ = c.wait();
                    return if matches!(r, Ok(None)) { Trial::Slow } else { Trial::Fails };
                }
            }
        }
    };
    let i = choose(ENCODERS.iter().map(trial));
    i.map(|i| ENCODERS[i]).ok_or_else(|| tr("ffmpeg kann kein H.264-Video schreiben", "ffmpeg cannot write H.264 video").into())
}

/// Largest area of a recording from an HDR screen: its raw pictures are four times the size, and above this
/// the pipe between the two ffmpeg no longer keeps up with 60 pictures a second. A 4K screen gives 1920 × 1080.
#[cfg_attr(not(windows), allow(dead_code))]
const HDR_AREA: i64 = 1920 * 1080;

/// How a screen is recorded: one ffmpeg, or on a monitor with HDR a source and an encoder
struct Plan {
    source: Command,
    encode: Option<Command>,
}

/// On a monitor with HDR, Windows puts the white of SDR content and VPX its paper white at the SDR white level,
/// often 200 nits or more. An 8-bit capture cuts off everything above 80 nits, which makes the picture far too bright.
/// The 16-bit capture keeps those values, but ffmpeg cuts them off as soon as it converts the format. So the source
/// passes the raw half floats on, the encoder reads them as 16-bit integers and maps each bit pattern through a table:
/// divided by the SDR white, then encoded as sRGB. Without HDR, or if that cannot be set up, one ffmpeg does it all.
fn plan(ffmpeg: &Path, w: Win, video: bool, secs: u32, enc: Encoder, out: &Path) -> Plan {
    #[cfg(windows)]
    if let Some(white) = win::hdr_white(w)
        && let Some(size) = win::client_size(w)
        && let Ok(lut) = hdr_table(white)
    {
        return hdr_plan(ffmpeg, w, video, secs, enc, out, size, &lut);
    }
    Plan { source: command(ffmpeg, w, video, secs, enc, out), encode: None }
}

/// Size of the recording: the window, made smaller if needed, with even sides
#[cfg_attr(not(windows), allow(dead_code))]
fn hdr_size([w, h]: [i32; 2]) -> [i32; 2] {
    let area = w as i64 * h as i64;
    let f = if area > HDR_AREA { (HDR_AREA as f64 / area as f64).sqrt() } else { 1.0 };
    let even = |v: i32| (((v as f64 * f) as i32) & !1).max(2);
    [even(w), even(h)]
}

/// Value of a half float
#[cfg_attr(not(windows), allow(dead_code))]
fn half(b: u16) -> f32 {
    let (e, m) = ((b >> 10) & 0x1f, (b & 0x3ff) as f32);
    let v = match e {
        0 => m * (2f32).powi(-24),
        31 => if m == 0.0 { f32::INFINITY } else { f32::NAN },
        _ => (1.0 + m / 1024.0) * (2f32).powi(e as i32 - 15),
    };
    if b & 0x8000 != 0 { -v } else { v }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Picture value for each bit pattern of a half float, as a table for ffmpeg ("lut1d"). Written once per SDR white.
#[cfg_attr(not(windows), allow(dead_code))]
fn hdr_table(white: u32) -> std::io::Result<PathBuf> {
    let path = std::env::temp_dir().join(format!("vpx_loader_hdr_{white}.cube"));
    if path.is_file() {
        return Ok(path);
    }
    let w = white as f32 / 1000.0;
    let mut s = String::with_capacity(1 << 21);
    s.push_str("LUT_1D_SIZE 65536\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n");
    for b in 0..=u16::MAX {
        let x = half(b);
        let y = if x.is_nan() || x <= 0.0 { 0.0 } else { srgb((x / w).min(1.0)) };
        s.push_str(&format!("{y:.6} {y:.6} {y:.6}\n"));
    }
    let part = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, s)?;
    std::fs::rename(&part, &path)?;
    Ok(path)
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn hdr_plan(ffmpeg: &Path, w: Win, video: bool, secs: u32, enc: Encoder, out: &Path, size: [i32; 2], lut: &Path) -> Plan {
    let [cw, ch] = hdr_size(size);
    let mut s = ffmpeg_command(ffmpeg);
    s.args(["-v", "error", "-f", "lavfi", "-i"]);
    s.arg(format!("gfxcapture=hwnd={}:capture_cursor=0:max_framerate=60:output_fmt=16bit:width={cw}:height={ch}:resize_mode=scale", w as usize));
    if video {
        // Even pictures at a steady rate: the encoder only counts them
        s.args(["-vf", "hwdownload,format=rgbaf16le,fps=60", "-t", &secs.to_string()]);
    } else {
        s.args(["-vf", "hwdownload,format=rgbaf16le", "-frames:v", "1"]);
    }
    s.args(["-f", "rawvideo", "pipe:1"]).stdin(Stdio::piped()).stderr(Stdio::piped());
    let mut e = ffmpeg_command(ffmpeg);
    e.args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba64le", "-s", &format!("{cw}x{ch}"), "-r", "60", "-i", "pipe:0"]);
    // The table is given by its name only, the folder is the working folder: ":" and "\" would need escaping
    let table = format!("lut1d=file={}:interp=nearest", lut.file_name().unwrap_or_default().to_string_lossy());
    if let Some(d) = lut.parent() {
        e.current_dir(d);
    }
    if video {
        e.args(["-vf", &format!("{table},scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"), "-c:v"]).args(enc);
        e.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        e.args(["-movflags", "+faststart", "-f", "mp4"]);
    } else {
        e.args(["-vf", &format!("{table},format=rgb24"), "-frames:v", "1", "-update", "1", "-c:v", "png", "-f", "image2"]);
    }
    e.arg(out).stdout(Stdio::null()).stderr(Stdio::piped());
    Plan { source: s, encode: Some(e) }
}

/// Starts source and encoder, joined by a pipe
#[cfg(windows)]
fn spawn_pair(source: &mut Command, mut encode: Command) -> Result<(Child, Child), String> {
    let (r, w) = win::big_pipe().ok_or("pipe")?;
    source.stdout(Stdio::from(w));
    let src = source.spawn().map_err(|e| e.to_string());
    // The command still holds the writing end; the encoder only sees the end of the pictures once that is closed too
    source.stdout(Stdio::null());
    let mut src = src?;
    encode.stdin(Stdio::from(r));
    match encode.spawn() {
        Ok(enc) => Ok((src, enc)),
        Err(e) => {
            let _ = src.kill();
            let _ = src.wait();
            Err(e.to_string())
        }
    }
}

#[cfg(not(windows))]
fn spawn_pair(_: &mut Command, _: Command) -> Result<(Child, Child), String> {
    Err("pipe".into())
}

/// Reads the window itself, so that nothing in front of it gets into the picture.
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
    plan: Plan,
    medium: &'static str,
    name: String,
    stem: String,
    dir: PathBuf,
    part: PathBuf,
    video: bool,
    secs: u32,
    /// The table stands upright in a playfield that may be in landscape: the desktop view
    upright: bool,
    encoder: &'static str,
}

/// An encoder that has written nothing for this long is stuck
const STALLED: Duration = Duration::from_secs(6);
/// How long a slow encoder may go on after the end of the recording
const PATIENCE: Duration = Duration::from_secs(90);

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
        // `child` gets the request to stop; the recording is done when `last` has ended
        let (mut child, mut encoder) = match self.plan.encode.take() {
            None => (self.plan.source.spawn().map_err(|e| e.to_string())?, None),
            Some(e) => {
                let (s, e) = spawn_pair(&mut self.plan.source, e)?;
                (s, Some(e))
            }
        };
        let last_line = |err: Option<std::process::ChildStderr>| {
            std::thread::spawn(move || {
                let mut b = vec![];
                let _ = err.map(|mut e| e.read_to_end(&mut b));
                String::from_utf8_lossy(&b).trim().lines().last().unwrap_or_default().to_string()
            })
        };
        let logs = [Some(last_line(child.stderr.take())), encoder.as_mut().map(|e| last_line(e.stderr.take()))];
        let mut input = child.stdin.take();
        let mut end = Instant::now() + Duration::from_secs(self.secs as u64 + 4);
        // An encoder that does not keep up with the game still has pictures to write after the end
        let last_chance = end + PATIENCE;
        let (mut written, mut progress) = (0, Instant::now());
        let mut asked = false;
        let status = loop {
            let last = encoder.as_mut().unwrap_or(&mut child);
            if let Some(s) = last.try_wait().map_err(|e| e.to_string())? {
                break Some(s);
            }
            let size = std::fs::metadata(&self.part).map_or(0, |m| m.len());
            if size != written {
                (written, progress) = (size, Instant::now());
            }
            let now = Instant::now();
            let late = now > end && (progress.elapsed() > STALLED || now > last_chance);
            if late && input.is_none() {
                for c in [Some(&mut child), encoder.as_mut()].into_iter().flatten() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                break None;
            }
            if (late || stop.load(Ordering::Relaxed))
                && let Some(mut i) = input.take()
            {
                asked = late;
                // This is how ffmpeg completes the file
                let _ = i.write_all(b"q\n");
                end = Instant::now() + Duration::from_secs(6);
            }
            std::thread::sleep(Duration::from_millis(40));
        };
        if encoder.is_some() {
            let _ = child.kill();
            let _ = child.wait();
        }
        // The encoder knows best what went wrong; if it says nothing, the source may
        let log = logs.into_iter().rev().flatten().map(|l| l.join().unwrap_or_default()).find(|l| !l.is_empty()).unwrap_or_default();
        let size = std::fs::metadata(&self.part).map_or(0, |m| m.len());
        // A video without a single picture is only a few hundred bytes long
        if status.is_some_and(|s| s.success()) && size > if self.video { 1500 } else { 60 } {
            return Ok(());
        }
        Err(match log.is_empty() {
            false => log,
            _ if asked || status.is_none() => format!("{} ({})", tr("ffmpeg wurde nicht fertig", "ffmpeg did not finish"), self.encoder),
            _ => tr("keine Bilder erhalten", "no pictures received").into(),
        })
    }

    /// Puts the recording in its place; what was there goes to the recycle bin
    fn keep(&self) -> Result<PathBuf, String> {
        for f in replaced(&list(&self.dir), &self.name, &self.stem, self.video) {
            trash::delete(f).map_err(|e| e.to_string())?;
        }
        if self.upright {
            mark_upright(&self.part).map_err(|e| e.to_string())?;
        }
        let to = self.dir.join(format!("({}) {}.{}", self.name, self.stem, if self.video { "mp4" } else { "png" }));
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
        self.screens.iter().filter(|s| s.on && !replaced(&self.files, &s.name, &stem, video).is_empty()).count()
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
                let win = windows.iter().find(|w| shows(medium, title, &win::title(w.0)))?.0;
                Some(Screen { medium, name: self.cfg.media_names.first(medium).into(), win, on: self.cfg.capture_screens.iter().any(|c| c == medium) })
            })
            .collect();
        if screens.is_empty() {
            let text = tr("Kein Fenster von VPX zum Aufnehmen gefunden", "Found no window of VPX to record").to_string();
            self.capture_note = Some(text.clone());
            return Capture::Done(text, Instant::now());
        }
        let (tx, probe_rx) = channel();
        let size = screens.iter().filter_map(|s| win::client_size(s.win)).max_by_key(|s| s[0] as i64 * s[1] as i64);
        std::thread::spawn(move || tx.send(probe(&ff, size.unwrap_or([1920, 1080]))));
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
        // The key may also be the one for the menu, which would confirm the marked row
        if hit {
            p.leave = Some(false);
            return Capture::Popup(p);
        }
        let n = p.rows();
        for a in acts {
            match a.in_menu() {
                Act::Up => (p.sel, p.armed) = ((p.sel + n - 1) % n, false),
                Act::Down => (p.sel, p.armed) = ((p.sel + 1) % n, false),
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
        self.forget_media();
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
            let plan = plan(&ff, s.win, video, secs, enc, &part);
            let upright = s.medium == "Playfield" && self.turns() == 0;
            let secs = if video { secs } else { 0 };
            let job = Job { plan, medium: s.medium, name: s.name.clone(), stem: stem.clone(), dir: dir.clone(), part, video, secs, upright, encoder: enc[0] };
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
        let front = win::front_stays_out();
        let (lines, active) = match &self.capture {
            Capture::Popup(p) => (118.0 + p.rows() as f32 * 38.0, true),
            Capture::Recording(_) if front => (40.0, false),
            Capture::Done(t, _) if front => (20.0 + 20.0 * t.lines().count() as f32, false),
            _ => {
                self.capture_float = false;
                return;
            }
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
        // On Linux nothing but a window that the window manager does not know lies above a full-screen game. It becomes one
        // before it is shown, so it stays hidden for its first frame.
        let float = win::FLOATS && !active;
        self.capture_float &= float;
        let title = if float { FLOAT_TITLE } else { TITLE };
        let vb = egui::ViewportBuilder::default().with_title(title).with_decorations(false).with_taskbar(false).with_active(active);
        let vb = if float { vb.with_visible(self.capture_float) } else { vb.with_always_on_top() };
        let (mut clicked, mut close) = (None, false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(title), vb, |ctx, _| {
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
                        let text = if rec.stop.load(Ordering::Relaxed) || self.cfg.capture_video && rec.secs > 0 && t > rec.secs {
                            tr("Wird gespeichert …", "Saving …").to_string()
                        } else {
                            format!("{time}{} {}", key_name(self.cfg.capture_key), tr("beendet", "stops"))
                        };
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
        if float {
            self.capture_float = win::float(title, rect);
        }
        let own = win::own_window(TITLE).filter(|_| !float);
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
                let there = !replaced(&p.files, &s.name, &stem(&p.table), c.capture_video).is_empty();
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
    fn takes_an_encoder_that_keeps_up() {
        use Trial::*;
        let c = |t: &[Trial]| choose(t.iter().copied());
        assert_eq!(c(&[Fails, Fails, Keeps, Keeps]), Some(2));
        // A chip that is busy with the game comes after the processor
        assert_eq!(c(&[Fails, Slow, Slow, Keeps]), Some(3));
        assert_eq!(c(&[Fails, Slow, Slow]), Some(2));
        assert_eq!(c(&[Fails, Fails]), None);
    }

    #[test]
    fn reads_half_floats() {
        assert_eq!(half(0x3c00), 1.0);
        assert_eq!(half(0x4200), 3.0);
        assert_eq!(half(0x3800), 0.5);
        assert_eq!(half(0xbc00), -1.0);
        assert_eq!(half(0x0001), 2f32.powi(-24));
        assert!(half(0x7c00).is_infinite() && half(0x7e00).is_nan());
        // Positive half floats grow with their bit pattern: that is what the table relies on
        assert!((0..0x7c00u16).all(|b| half(b) < half(b + 1)));
    }

    #[test]
    fn hdr_recordings_stay_small_enough() {
        assert_eq!(hdr_size([1064, 1440]), [1064, 1440]);
        assert_eq!(hdr_size([1497, 1122]), [1496, 1122]);
        assert_eq!(hdr_size([3840, 2160]), [1920, 1080]);
        assert_eq!(hdr_size([2160, 3840]), [1080, 1920]);
        let [w, h] = hdr_size([3840, 2161]);
        assert!((w as i64 * h as i64) <= HDR_AREA && w % 2 == 0 && h % 2 == 0);
        // The SDR white becomes white, mid grey stays where an SDR window has it
        assert!((srgb((3.0f32 / 3.0).min(1.0)) - 1.0).abs() < 1e-6);
        assert!((srgb(0.6475 / 3.0) * 255.0 - 128.0).abs() < 0.6);
    }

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
    fn finds_the_windows_of_old_and_new_vpx() {
        let find = |t: &str| SCREENS.iter().filter(|s| shows(s.0, s.1, t)).map(|s| s.0).collect::<Vec<_>>();
        assert_eq!(find("Visual Pinball Player"), ["Playfield"]);
        assert_eq!(find("Attack from Mars (Bally 1995) - Visual Pinball"), ["Playfield"]);
        assert_eq!(find("Attack from Mars (Bally 1995)* - Visual Pinball"), ["Playfield"]);
        assert_eq!(find("Visual Pinball Backglass"), ["Backglass"]);
        assert_eq!(find("Visual Pinball Score View"), ["ScoreView"]);
        assert!(find("Visual Pinball").is_empty() && find("").is_empty());
    }

    #[test]
    fn defaults_can_be_chosen() {
        let c = crate::config::Config::default();
        assert_eq!(key_name(c.capture_key), "F10");
        assert!(KEYS.contains(&c.capture_key) && LENGTHS.contains(&c.capture_secs));
        assert!(c.capture_screens.iter().all(|m| SCREENS.iter().any(|s| s.0 == m)));
    }
}
