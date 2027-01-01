//! Pictures and videos as textures. ffmpeg decodes the videos and delivers finished frames through a pipe.

use crate::library::is_video;
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions, Vec2, vec2};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel, sync_channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};


pub fn ffmpeg_command(ffmpeg: &Path) -> Command {
    let mut c = Command::new(ffmpeg);
    crate::win::hide_console(&mut c, false);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    c.args(["-hide_banner", "-nostats"]);
    c
}

enum Slot {
    Starting,
    Running(Child),
    Closed,
}

/// An ffmpeg that starts and ends in the background. Both take up to 50 ms and would otherwise stall the display.
pub struct Proc(Arc<Mutex<Slot>>);

impl Proc {
    /// `f` runs in a thread of its own with the output and, if redirected, the messages of the program.
    pub fn start(mut c: Command, f: impl FnOnce(Option<(ChildStdout, Option<ChildStderr>)>) + Send + 'static) -> Self {
        let slot = Arc::new(Mutex::new(Slot::Starting));
        let s2 = slot.clone();
        std::thread::spawn(move || {
            let pipes = c.spawn().ok().and_then(|mut child| {
                let pipes = child.stdout.take().map(|o| (o, child.stderr.take()));
                let mut s = s2.lock().unwrap();
                if matches!(*s, Slot::Closed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                *s = Slot::Running(child);
                pipes
            });
            f(pipes);
        });
        Self(slot)
    }

    fn close(&self) -> Option<Child> {
        match std::mem::replace(&mut *self.0.lock().unwrap(), Slot::Closed) {
            Slot::Running(c) => Some(c),
            _ => None,
        }
    }

    /// Ends the program and waits until it has released its file.
    fn stop(&self) {
        if let Some(mut c) = self.close() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Some(mut c) = self.close() {
            std::thread::spawn(move || {
                let _ = c.kill();
                let _ = c.wait();
            });
        }
    }
}

pub struct Frame {
    img: ColorImage,
    /// heavily reduced and smoothed, for blurred backgrounds
    tiny: ColorImage,
    upright: bool,
}

#[derive(Clone)]
pub struct Tex {
    pub full: TextureHandle,
    pub tiny: TextureHandle,
    /// Must not be turned into a portrait area
    pub upright: bool,
}

impl Tex {
    fn new(ctx: &egui::Context, f: Frame) -> Self {
        Self {
            full: ctx.load_texture("media", f.img, TextureOptions::LINEAR),
            tiny: ctx.load_texture("blur", f.tiny, TextureOptions::LINEAR),
            upright: f.upright,
        }
    }
    fn set(&mut self, f: Frame) {
        self.full.set(f.img, TextureOptions::LINEAR);
        self.tiny.set(f.tiny, TextureOptions::LINEAR);
    }
    pub fn size(&self) -> Vec2 {
        self.full.size_vec2()
    }
}

fn make_frame(w: usize, h: usize, rgba: &[u8], alpha: bool) -> Frame {
    let img = if alpha {
        ColorImage::from_rgba_unmultiplied([w, h], rgba)
    } else {
        ColorImage::new([w, h], rgba.chunks_exact(4).map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect())
    };
    let tiny = blur(&img);
    Frame { img, tiny, upright: false }
}

/// Themes take a playfield in landscape for one lying on its side, as a cabinet records it, and turn it into their portrait area.
/// Our recordings of a table in the desktop view stand upright and say so at the end of the file, where players ignore it.
const UPRIGHT: &[u8] = b"vpx_loader:upright";

pub fn mark_upright(p: &Path) -> std::io::Result<()> {
    // As an empty box of an MP4 file; in a PNG file everything after its end counts for nothing
    let mut b = (UPRIGHT.len() as u32 + 8).to_be_bytes().to_vec();
    b.extend(b"free");
    b.extend(UPRIGHT);
    std::fs::OpenOptions::new().append(true).open(p)?.write_all(&b)
}

fn is_upright(p: &Path) -> bool {
    let mut end = vec![];
    let read = std::fs::File::open(p).and_then(|mut f| {
        f.seek(SeekFrom::End(-(UPRIGHT.len() as i64)))?;
        f.read_to_end(&mut end)
    });
    read.is_ok() && end == UPRIGHT
}

/// Clockwise turn that brings a playfield into its area
pub fn auto_turn(img: Vec2, area: Vec2, upright: bool) -> f32 {
    if !upright && img.x > img.y && area.y > area.x { 90.0 } else { 0.0 }
}

fn blur(src: &ColorImage) -> ColorImage {
    let [w, h] = src.size;
    let tw = 80.min(w).max(1);
    let th = (tw * h / w.max(1)).clamp(1, 160);
    // Average of 4x4 samples per target pixel
    let mut px: Vec<[f32; 3]> = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            let mut s = [0f32; 3];
            for j in 0..4 {
                for i in 0..4 {
                    let c = src.pixels[((y * 4 + j) * h / (th * 4)) * w + (x * 4 + i) * w / (tw * 4)];
                    s[0] += c.r() as f32;
                    s[1] += c.g() as f32;
                    s[2] += c.b() as f32;
                }
            }
            px.push(s.map(|v| v / 16.0));
        }
    }
    const R: i32 = 3;
    for pass in 0..4 {
        let (dx, dy) = if pass % 2 == 0 { (1, 0) } else { (0, 1) };
        let old = px.clone();
        for y in 0..th as i32 {
            for x in 0..tw as i32 {
                let mut s = [0f32; 3];
                for k in -R..=R {
                    let xx = (x + k * dx).clamp(0, tw as i32 - 1) as usize;
                    let yy = (y + k * dy).clamp(0, th as i32 - 1) as usize;
                    for (a, b) in s.iter_mut().zip(old[yy * tw + xx]) {
                        *a += b;
                    }
                }
                px[y as usize * tw + x as usize] = s.map(|v| v / (2 * R + 1) as f32);
            }
        }
    }
    ColorImage::new([tw, th], px.iter().map(|p| Color32::from_rgb(p[0] as u8, p[1] as u8, p[2] as u8)).collect())
}

/// Reads a PAM picture (P7, RGBA). None at the end of the stream.
fn read_pam(r: &mut impl BufRead, alpha: bool) -> Option<Frame> {
    let (mut w, mut h) = (0usize, 0usize);
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim().split_once(' ') {
            Some(("WIDTH", v)) => w = v.parse().ok()?,
            Some(("HEIGHT", v)) => h = v.parse().ok()?,
            Some(("DEPTH", v)) if v != "4" => return None,
            None if line.trim() == "ENDHDR" => break,
            _ => {}
        }
    }
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let mut buf = vec![0; w * h * 4];
    r.read_exact(&mut buf).ok()?;
    Some(make_frame(w, h, &buf, alpha))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VideoInfo {
    pub fps: f32,
    pub has_audio: bool,
}

/// Reads frame rate and sound track from the messages of ffmpeg. true: the input is fully described.
fn parse_info(line: &str, info: &mut VideoInfo) -> bool {
    let l = line.trim();
    if l.starts_with("Stream #") && l.contains("Video:") && info.fps == 0.0 {
        let before = |unit: &str| l.split(", ").find_map(|p| p.trim().strip_suffix(unit)?.trim().parse::<f32>().ok());
        info.fps = before("fps").or_else(|| before("tbr")).unwrap_or(0.0);
    }
    info.has_audio |= l.starts_with("Stream #") && l.contains("Audio:");
    l.starts_with("Stream mapping") || l.starts_with("Output #")
}

/// Reduces the longer side to at most `max_dim`
fn scale(max_dim: u32) -> String {
    format!("scale=w='if(gte(iw,ih),min(iw,{max_dim}),-2)':h='if(gte(iw,ih),-2,min(ih,{max_dim}))'")
}

/// How many frames after the first are due now. The extra time puts the change between two beats of the monitor,
/// otherwise the smallest jitter would show a frame one beat early at times and late at others.
fn frames_due(elapsed: Duration, fps: f32) -> u64 {
    ((elapsed.as_secs_f64() + 0.004) * fps as f64) as u64
}

pub struct Video {
    rx: Receiver<Frame>,
    proc: Proc,
    info: Arc<OnceLock<VideoInfo>>,
    max_fps: f32,
    tex: Option<Tex>,
    start: Instant,
    shown: u64,
    last_used: Instant,
}

impl Video {
    pub fn open(ffmpeg: &Path, path: &Path, max_dim: u32, max_fps: u32, looped: bool) -> Self {
        let webm = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("webm"));
        let mut c = ffmpeg_command(ffmpeg);
        c.args(["-loglevel", "info"]).stderr(Stdio::piped());
        if looped {
            c.args(["-stream_loop", "-1"]);
        }
        if webm {
            // Only this decoder delivers the alpha channel of the theme videos
            c.args(["-c:v", "libvpx-vp9"]);
        }
        c.arg("-i").arg(path);
        c.args(["-an", "-sn", "-map", "0:v:0", "-vf"]);
        // The limit as an option instead of in the filter "fps", for which ffmpeg 4.4 does not accept an expression
        c.arg(scale(max_dim)).arg("-fpsmax").arg(max_fps.to_string());
        c.args(["-pix_fmt", "rgba", "-c:v", "pam", "-f", "image2pipe", "pipe:1"]);
        let info = Arc::new(OnceLock::new());
        let i2 = info.clone();
        let (tx, rx) = sync_channel(6);
        let alpha = webm || !is_video(path);
        let upright = is_upright(path);
        let proc = Proc::start(c, move |pipes| {
            let Some((out, err)) = pipes else {
                let _ = i2.set(VideoInfo::default());
                return;
            };
            std::thread::spawn(move || {
                let mut i = VideoInfo::default();
                let Some(err) = err else { return };
                let mut r = BufReader::new(err);
                let mut buf = vec![];
                while r.read_until(b'\n', &mut buf).is_ok_and(|n| n > 0) {
                    if i2.get().is_none() && parse_info(&String::from_utf8_lossy(&buf), &mut i) {
                        let _ = i2.set(i);
                    }
                    buf.clear();
                }
                let _ = i2.set(i);
            });
            let mut r = BufReader::with_capacity(1 << 20, out);
            while let Some(mut f) = read_pam(&mut r, alpha) {
                f.upright = upright;
                if tx.send(f).is_err() {
                    break;
                }
            }
        });
        let now = Instant::now();
        Self { rx, proc, info, max_fps: max_fps as f32, tex: None, start: now, shown: 0, last_used: now }
    }

    pub fn info(&self) -> Option<VideoInfo> {
        self.info.get().copied()
    }

    /// The current frame. Late frames are skipped, pauses shift the clock.
    pub fn poll(&mut self, ctx: &egui::Context) -> Option<&Tex> {
        self.last_used = Instant::now();
        if self.tex.is_none() {
            let f = self.rx.try_recv().ok()?;
            self.tex = Some(Tex::new(ctx, f));
            self.start = Instant::now();
            return self.tex.as_ref();
        }
        let fps = self.info().map(|i| i.fps).filter(|f| *f > 0.5).unwrap_or(30.0).min(self.max_fps);
        let due = frames_due(self.start.elapsed(), fps);
        let mut newest = None;
        while self.shown < due {
            match self.rx.try_recv() {
                Ok(f) => {
                    newest = Some(f);
                    self.shown += 1;
                }
                Err(TryRecvError::Empty) => {
                    self.start = Instant::now() - Duration::from_secs_f32(self.shown as f32 / fps);
                    break;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if let (Some(f), Some(t)) = (newest, &mut self.tex) {
            t.set(f);
        }
        self.tex.as_ref()
    }
}

type Key = (PathBuf, u32);

/// Waiting stills. The one requested last comes first, those loaded ahead come last.
#[derive(Default)]
struct Jobs {
    list: Mutex<Vec<(Key, Option<PathBuf>)>>,
    ready: Condvar,
}

/// Change time and size of a file. A recording may replace a file under the same name.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

struct Still {
    tex: Option<Tex>,
    /// State of the file when the picture was requested
    stamp: Stamp,
    used: Instant,
    /// Only ordered ahead
    ahead: bool,
}

/// Cache of all pictures and running videos.
pub struct Media {
    pub ffmpeg: Option<PathBuf>,
    jobs: Arc<Jobs>,
    done: Receiver<(Key, Option<Frame>)>,
    stills: HashMap<Key, Still>,
    videos: HashMap<Key, Video>,
    animated: HashMap<PathBuf, bool>,
}

/// This much graphics memory may be used by stills that nobody needs at the moment
const MAX_BYTES: usize = 400 << 20;
const MAX_JOBS: usize = 60;

impl Media {
    pub fn new(ctx: &egui::Context, ffmpeg: Option<PathBuf>) -> Self {
        let jobs = Arc::new(Jobs::default());
        let (dtx, done) = channel();
        for _ in 0..4 {
            let (jobs, dtx, ctx) = (jobs.clone(), dtx.clone(), ctx.clone());
            std::thread::spawn(move || {
                loop {
                    let mut list = jobs.list.lock().unwrap();
                    let (key, ff) = loop {
                        match list.pop() {
                            Some(j) => break j,
                            None => list = jobs.ready.wait(list).unwrap(),
                        }
                    };
                    drop(list);
                    let f = load_still(&key.0, key.1, ff.as_deref()).map(|f| Frame { upright: is_upright(&key.0), ..f });
                    if dtx.send((key, f)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        Self { ffmpeg, jobs, done, stills: HashMap::new(), videos: HashMap::new(), animated: HashMap::new() }
    }

    pub fn is_animated(&mut self, p: &Path) -> bool {
        if is_video(p) {
            return true;
        }
        *self.animated.entry(p.to_path_buf()).or_insert_with(|| {
            let png = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png") || e.eq_ignore_ascii_case("apng"));
            let mut head = vec![];
            png && std::fs::File::open(p).and_then(|f| f.take(65536).read_to_end(&mut head)).is_ok()
                && head.windows(4).any(|w| w == b"acTL")
        })
    }

    /// Still picture (the first frame of videos)
    pub fn still(&mut self, p: &Path, max_dim: u32) -> Option<Tex> {
        self.want(p, max_dim, true)
    }

    /// Loads a still ahead as soon as nothing else is waiting.
    pub fn preload(&mut self, p: &Path, max_dim: u32) {
        self.want(p, max_dim, false);
    }

    /// The still if it is already loaded
    pub fn cached(&mut self, p: &Path, max_dim: u32) -> Option<Tex> {
        let s = self.stills.get_mut(&(p.to_path_buf(), max_dim))?;
        s.used = Instant::now();
        s.tex.clone()
    }

    fn want(&mut self, p: &Path, max_dim: u32, now: bool) -> Option<Tex> {
        let key = (p.to_path_buf(), max_dim);
        if let Some(s) = self.stills.get_mut(&key) {
            s.used = Instant::now();
            if s.tex.is_none() && now && s.ahead {
                // Loaded ahead and needed now: move it to the front
                s.ahead = false;
                let mut list = self.jobs.list.lock().unwrap();
                if let Some(i) = list.iter().position(|j| j.0 == key) {
                    let j = list.remove(i);
                    list.push(j);
                }
            }
            return s.tex.clone();
        }
        self.stills.insert(key.clone(), Still { tex: None, stamp: stamp(p), used: Instant::now(), ahead: !now });
        let mut list = self.jobs.list.lock().unwrap();
        let job = (key, self.ffmpeg.clone());
        if now { list.push(job) } else { list.insert(0, job) }
        // While browsing quickly, the oldest requests go stale
        while list.len() > MAX_JOBS {
            self.stills.remove(&list.remove(0).0);
        }
        self.jobs.ready.notify_one();
        None
    }

    /// Moving picture, or the still as long as there is none.
    pub fn moving(&mut self, ctx: &egui::Context, p: &Path, max_dim: u32) -> Option<Tex> {
        if !self.is_animated(p) {
            return self.still(p, max_dim);
        }
        let key = (p.to_path_buf(), max_dim);
        if let Some(ff) = &self.ffmpeg
            && !self.videos.contains_key(&key)
        {
            self.videos.insert(key.clone(), Video::open(ff, p, max_dim, 60, true));
        }
        if let Some(t) = self.videos.get_mut(&key).and_then(|v| v.poll(ctx)) {
            return Some(t.clone());
        }
        self.still(p, max_dim)
    }

    pub fn restart(&mut self, p: &Path) {
        self.videos.retain(|k, v| {
            if k.0 == p {
                v.proc.stop();
            }
            k.0 != p
        });
    }

    pub fn stop_videos(&mut self) {
        self.videos.clear();
    }

    /// Forgets failed pictures and those whose file has changed. true: a picture that was loaded is out of date
    pub fn forget(&mut self) -> bool {
        let mut old = vec![];
        self.stills.retain(|k, s| {
            let same = s.stamp == stamp(&k.0);
            if !same {
                old.push(k.0.clone());
            }
            same && s.tex.is_some()
        });
        self.videos.retain(|k, _| !old.contains(&k.0));
        self.animated.clear();
        !old.is_empty()
    }

    pub fn end_frame(&mut self, ctx: &egui::Context) {
        while let Ok((key, f)) = self.done.try_recv() {
            if let Some(s) = self.stills.get_mut(&key) {
                s.tex = f.map(|f| Tex::new(ctx, f));
            }
        }
        self.videos.retain(|_, v| v.last_used.elapsed() < Duration::from_millis(400));
        let bytes = |s: &Still| s.tex.as_ref().map_or(0, |t| (t.size().x * t.size().y) as usize * 4);
        if self.stills.values().map(bytes).sum::<usize>() > MAX_BYTES {
            let mut ages: Vec<(Instant, usize)> = self.stills.values().map(|s| (s.used, bytes(s))).collect();
            ages.sort_by_key(|a| std::cmp::Reverse(a.0));
            let mut sum = 0;
            let cut = ages.iter().find(|a| {
                sum += a.1;
                sum > MAX_BYTES * 3 / 4
            });
            if let Some((cut, _)) = cut.copied() {
                self.stills.retain(|_, s| s.tex.is_none() || s.used > cut || s.used.elapsed() < Duration::from_secs(1));
            }
        }
    }
}

fn load_still(p: &Path, max_dim: u32, ffmpeg: Option<&Path>) -> Option<Frame> {
    if is_video(p) {
        let mut c = ffmpeg_command(ffmpeg?);
        // With low priority, so that running videos do not stutter
        crate::win::hide_console(&mut c, true);
        c.args(["-loglevel", "quiet", "-threads", "4", "-i"]).arg(p);
        c.args(["-frames:v", "1", "-vf", &scale(max_dim)]);
        c.args(["-pix_fmt", "rgba", "-c:v", "pam", "-f", "image2pipe", "pipe:1"]);
        let out = c.output().ok()?.stdout;
        return read_pam(&mut &out[..], false);
    }
    let img = match crate::listmedia::embedded(p) {
        Some(b) => image::load_from_memory(b).ok()?,
        None => image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.decode().ok()?,
    };
    let img = if img.width().max(img.height()) > max_dim {
        img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let img = img.to_rgba8();
    Some(make_frame(img.width() as usize, img.height() as usize, &img, true))
}

/// Draws a texture rotated around its centre (degrees clockwise).
pub fn draw_rotated(p: &egui::Painter, tex: egui::TextureId, center: egui::Pos2, size: Vec2, deg: f32, tint: Color32) {
    let (s, c) = deg.to_radians().sin_cos();
    let mut mesh = egui::Mesh::with_texture(tex);
    for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let d = vec2((x - 0.5) * size.x, (y - 0.5) * size.y);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + vec2(d.x * c - d.y * s, d.x * s + d.y * c),
            uv: egui::pos2(x, y),
            color: tint,
        });
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    p.add(mesh);
}

/// Size of a picture in the target: fully visible (contain) or filling (cover).
pub fn fit_size(img: Vec2, target: Vec2, cover: bool) -> Vec2 {
    let (a, b) = (target.x / img.x.max(1.0), target.y / img.y.max(1.0));
    img * if cover { a.max(b) } else { a.min(b) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_messages() {
        let mut i = VideoInfo::default();
        let v = "  Stream #0:0[0x1](und): Video: h264 (High), yuv420p, 1920x1080 [SAR 1:1], 25467 kb/s, 29.97 fps, 29.97 tbr, 30k tbn (default)";
        assert!(!parse_info(v, &mut i));
        assert!(!parse_info("  Stream #0:1[0x2](und): Audio: aac (LC), 48000 Hz", &mut i));
        assert!(parse_info("Stream mapping:", &mut i));
        assert_eq!(i, VideoInfo { fps: 29.97, has_audio: true });
    }

    #[test]
    fn steady_cadence() {
        // 60 fps on 120 Hz: every frame stays exactly two beats, even if the beat varies by 1 ms
        let at = |tick: u32, jitter: f64| frames_due(Duration::from_secs_f64(tick as f64 / 120.0 + jitter), 60.0);
        for t in 0..600 {
            for j in [0.0, 0.001, if t > 0 { -0.001 } else { 0.0 }] {
                assert_eq!(at(t, j), t as u64 / 2, "{t} {j}");
            }
        }
    }

    #[test]
    fn upright_recordings_stay_upright() {
        let (wide, tall) = (vec2(1920.0, 1080.0), vec2(450.0, 1080.0));
        assert_eq!(auto_turn(wide, tall, false), 90.0);
        assert_eq!(auto_turn(wide, tall, true), 0.0);
        assert_eq!((auto_turn(wide, wide, false), auto_turn(tall, tall, false)), (0.0, 0.0));

        let p = std::env::temp_dir().join(format!("vpx_loader_upright_{}.png", std::process::id()));
        image::RgbaImage::new(4, 2).save(&p).unwrap();
        assert!(!is_upright(&p));
        mark_upright(&p).unwrap();
        assert!(is_upright(&p));
        assert!(load_still(&p, 100, None).is_some(), "the picture can still be read");
        std::fs::write(&p, "x").unwrap();
        assert!(!is_upright(&p));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn pam_frames() {
        let mut d = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n".to_vec();
        d.extend([255, 0, 0, 255, 0, 0, 255, 0]);
        let two = [d.clone(), d].concat();
        let mut r = &two[..];
        let f = read_pam(&mut r, true).unwrap();
        assert_eq!(f.img.pixels, [Color32::from_rgb(255, 0, 0), Color32::TRANSPARENT]);
        assert!(read_pam(&mut r, true).is_some());
        assert!(read_pam(&mut r, true).is_none());
    }

    #[test]
    fn fitting() {
        assert_eq!(fit_size(vec2(100.0, 50.0), vec2(100.0, 100.0), false), vec2(100.0, 50.0));
        assert_eq!(fit_size(vec2(100.0, 50.0), vec2(100.0, 100.0), true), vec2(200.0, 100.0));
    }
}
