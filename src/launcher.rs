//! Startet VPX und erkennt am Log, wann der Tisch geladen ist.

use crate::audio::Sound;
use crate::media::Video;
use crate::win;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

/// Liest neue Zeilen aus vpinball.log.
pub struct LogWatch {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    /// Ladefortschritt 0 bis 1 und die Meldung dazu
    pub progress: f32,
    pub message: String,
    pub ready: bool,
    /// VPX hat seit dem Start etwas geschrieben
    pub alive: bool,
}

impl LogWatch {
    pub fn new(path: PathBuf) -> Self {
        let offset = std::fs::metadata(&path).map_or(0, |m| m.len());
        Self { path, offset, partial: vec![], progress: 0.0, message: String::new(), ready: false, alive: false }
    }

    pub fn poll(&mut self) {
        let Ok(mut f) = std::fs::File::open(&self.path) else { return };
        let len = f.metadata().map_or(0, |m| m.len());
        if len < self.offset {
            // VPX hat ein neues Log begonnen
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset || f.seek(SeekFrom::Start(self.offset)).is_err() {
            return;
        }
        let n = f.read_to_end(&mut self.partial).unwrap_or(0);
        self.offset += n as u64;
        self.alive |= n > 0;
        while let Some(i) = self.partial.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=i).collect();
            self.line(&String::from_utf8_lossy(&line));
        }
    }

    fn line(&mut self, l: &str) {
        let l = l.trim_end();
        if l.contains("[Player::Player@") && l.ends_with("Startup done") {
            self.ready = true;
        } else if let Some((_, rest)) = l.split_once("[LoadProgress::SetProgress@")
            && let Some((_, msg)) = rest.split_once("] ")
            && let Some((text, pct)) = msg.trim_end_matches('%').rsplit_once(' ')
            && let Ok(p) = pct.parse::<f32>()
        {
            self.progress = (p / 100.0).clamp(0.0, 1.0);
            self.message = text.trim_end_matches('.').to_string();
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
pub enum Phase {
    Loading,
    Playing,
}

pub struct Session {
    pub child: Child,
    /// Pfad des gestarteten Tisches; None, wenn VPX selbst geöffnet wurde
    pub table: Option<PathBuf>,
    pub phase: Phase,
    pub started: Instant,
    pub log: LogWatch,
    pub video: Option<Video>,
    pub video_path: Option<PathBuf>,
    pub sound: Option<Sound>,
    pub sound_decided: bool,
    pub aborted: bool,
    /// Die Taste, die den Start ausgelöst hat, ist wieder losgelassen
    pub keys_released: bool,
    checked: Instant,
}

/// Ohne lesbares Log gilt der Tisch nach dieser Zeit als geladen, sobald ein Fenster da ist.
const NO_LOG_TIMEOUT: Duration = Duration::from_secs(20);

impl Session {
    /// `command` ist z. B. "-Play". `prefs` und `ini` werden nur übergeben, wenn sie vom Standard abweichen.
    pub fn start(exe: &Path, command: Option<&str>, table: Option<&Path>, prefs: &Path, custom_prefs: bool, ini: Option<&Path>) -> Result<Self, String> {
        let log = LogWatch::new(prefs.join("vpinball.log"));
        let mut c = Command::new(exe);
        if custom_prefs {
            c.arg("-PrefPath").arg(prefs);
        }
        if let Some(i) = ini {
            c.arg("-Ini").arg(i);
        }
        c.args(command).args(table);
        if let Some(d) = exe.parent() {
            c.current_dir(d);
        }
        let child = c.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
        let now = Instant::now();
        Ok(Self {
            child,
            table: table.map(Path::to_path_buf),
            phase: Phase::Loading,
            started: now,
            log,
            video: None,
            video_path: None,
            sound: None,
            sound_decided: false,
            aborted: false,
            keys_released: false,
            checked: now,
        })
    }

    /// Ist der Tisch spielbereit, oder wartet VPX mit einem Dialog auf eine Antwort?
    pub fn loaded(&mut self, min: Duration) -> bool {
        self.log.poll();
        if self.log.ready {
            return self.started.elapsed() >= min;
        }
        if self.checked.elapsed() > Duration::from_millis(250) {
            self.checked = Instant::now();
            let w = win::windows_of(self.child.id());
            let dialog = w.iter().any(|(_, class)| class == win::DIALOG);
            return dialog || (!self.log.alive && !w.is_empty() && self.started.elapsed() > NO_LOG_TIMEOUT);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_log() {
        let p = std::env::temp_dir().join(format!("vpx_loader_{}.log", std::process::id()));
        std::fs::write(&p, format!("{}\n2026 INFO  [Main] [Player::Player@470] Startup done\n", "x".repeat(200))).unwrap();
        let mut w = LogWatch::new(p.clone());
        w.poll();
        assert!(!w.ready && !w.alive, "alte Einträge zählen nicht");
        // Neues, kürzeres Log mit angefangener Zeile
        let part = "x [LoadProgress::SetProgress@18] Init R... 5%\nab";
        std::fs::write(&p, part).unwrap();
        w.poll();
        assert_eq!((w.progress, w.message.as_str()), (0.05, "Init R"));
        std::fs::write(&p, format!("{part} [Player::Player@470] Startup done\r\n")).unwrap();
        w.poll();
        assert!(w.ready);
        std::fs::remove_file(p).unwrap();
    }
}
