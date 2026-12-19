//! Sound output. ffmpeg decodes every format, rodio mixes and plays.

use crate::media::{Proc, ffmpeg_command};
use rodio::cpal::traits::{DeviceTrait, HostTrait};
use std::io::Read;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::time::Duration;

pub struct Audio {
    stream: Option<rodio::OutputStream>,
}

pub struct Sound {
    sink: rodio::Sink,
    /// Ends ffmpeg as soon as the sound is no longer needed
    _proc: Proc,
}

impl Sound {
    pub fn finished(&self) -> bool {
        self.sink.empty()
    }
}

impl Audio {
    /// Opens the device that VPX uses for the backglass sound, otherwise the default device.
    pub fn new(device: &str) -> Self {
        let named = rodio::cpal::default_host()
            .output_devices()
            .ok()
            .and_then(|mut d| d.find(|d| !device.is_empty() && d.name().is_ok_and(|n| n == device)));
        let mut stream = named
            .and_then(|d| rodio::OutputStreamBuilder::from_device(d).ok()?.open_stream().ok())
            .or_else(|| rodio::OutputStreamBuilder::open_default_stream().ok());
        if let Some(s) = &mut stream {
            s.log_on_drop(false);
        }
        Self { stream }
    }

    pub fn play(&self, ffmpeg: Option<&Path>, path: &Path, looped: bool, volume: f32) -> Option<Sound> {
        let stream = self.stream.as_ref()?;
        let mut c = ffmpeg_command(ffmpeg?);
        c.args(["-loglevel", "quiet"]);
        if looped {
            c.args(["-stream_loop", "-1"]);
        }
        c.arg("-i").arg(path).args(["-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"]);
        let (tx, rx) = sync_channel(8);
        let proc = Proc::start(c, move |pipes| {
            let Some((mut out, _)) = pipes else { return };
            loop {
                // Always whole blocks, so that the left and right channel never shift
                let mut buf = vec![0u8; 16384];
                let mut n = 0;
                while n < buf.len() {
                    match out.read(&mut buf[n..]) {
                        Ok(0) | Err(_) => break,
                        Ok(k) => n += k,
                    }
                }
                buf.truncate(n & !3);
                if buf.is_empty() || tx.send(buf).is_err() || n < 16384 {
                    break;
                }
            }
        });
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.set_volume(volume);
        sink.append(Pipe { rx, buf: vec![], pos: 0, left: false });
        Some(Sound { sink, _proc: proc })
    }
}

struct Pipe {
    rx: Receiver<Vec<u8>>,
    buf: Vec<u8>,
    pos: usize,
    /// A silent value on the left must be followed by silence on the right
    left: bool,
}

impl Iterator for Pipe {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.left {
            self.left = false;
            return Some(0.0);
        }
        if self.pos >= self.buf.len() {
            match self.rx.try_recv() {
                Ok(b) => {
                    self.buf = b;
                    self.pos = 0;
                }
                Err(TryRecvError::Empty) => {
                    self.left = true;
                    return Some(0.0);
                }
                Err(TryRecvError::Disconnected) => return None,
            }
        }
        let v = i16::from_le_bytes([self.buf[self.pos], self.buf[self.pos + 1]]);
        self.pos += 2;
        Some(v as f32 / 32768.0)
    }
}

impl rodio::Source for Pipe {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        48000
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
