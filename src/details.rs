//! Version and date from the table file. Opening it takes up to 0.3 s, hence a thread of its own.

use crate::config::tr;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub version: String,
    pub released: String,
    pub saved: String,
}

pub struct DetailCache {
    jobs: Sender<PathBuf>,
    done: Receiver<(PathBuf, Details)>,
    known: HashMap<PathBuf, Details>,
    asked: HashSet<PathBuf>,
}

impl DetailCache {
    pub fn new() -> Self {
        let (jobs, jrx) = channel::<PathBuf>();
        let (dtx, done) = channel();
        std::thread::spawn(move || {
            for p in jrx {
                let d = read(&p);
                if dtx.send((p, d)).is_err() {
                    break;
                }
            }
        });
        Self { jobs, done, known: HashMap::new(), asked: HashSet::new() }
    }

    /// Known details. With `load`, missing ones are read in the background.
    pub fn get(&mut self, p: &Path, load: bool) -> Option<Details> {
        self.known.extend(self.done.try_iter());
        if load && !self.asked.contains(p) {
            self.asked.insert(p.to_path_buf());
            let _ = self.jobs.send(p.to_path_buf());
        }
        self.known.get(p).cloned()
    }

    /// Details already read
    pub fn known(&self, p: &Path) -> Option<&Details> {
        self.known.get(p)
    }

    /// Reads everything again when needed; until then the old details stay visible.
    pub fn refresh(&mut self) {
        self.asked.clear();
    }
}

fn read(p: &Path) -> Details {
    let Ok(mut c) = cfb::open(p) else { return Details::default() };
    let mut get = |name: &str| {
        let mut b = vec![];
        if let Ok(s) = c.open_stream(format!("/TableInfo/{name}")) {
            let _ = s.take(4096).read_to_end(&mut b);
        }
        let u: Vec<u16> = b.chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect();
        // Put details with several lines on one line
        String::from_utf16_lossy(&u).trim_matches('\0').split_whitespace().collect::<Vec<_>>().join(" ")
    };
    Details { version: get("TableVersion"), released: get("ReleaseDate"), saved: get("TableSaveDate") }
}

fn month(s: &str) -> Option<u32> {
    const M: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    s.parse().ok().or_else(|| {
        let s = s.to_lowercase();
        M.iter().position(|m| s.starts_with(m)).map(|i| i as u32 + 1)
    })
}

/// Year, month and day in the usual spellings ("31.Oct.2026", "4.12.2026", "Sun Nov 1 11:50:10 2026", "2026-10-31")
fn parse_date(s: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = s.split([' ', '.', ',', '-', '/']).filter(|p| !p.is_empty()).collect();
    let (y, m, d) = match parts[..] {
        [_, m, d, time, y] if time.contains(':') => (y, m, d),
        [y, m, d] if y.len() == 4 => (y, m, d),
        [d, m, y] if y.len() == 4 => (y, m, d),
        _ => return None,
    };
    let (y, m, d) = (y.parse().ok()?, month(m)?, d.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// Brings a date into one form for display. Everything else stays as the author wrote it.
pub fn format_date(s: &str) -> String {
    parse_date(s).map_or(s.to_string(), |(y, m, d)| tr(&format!("{d:02}.{m:02}.{y}"), &format!("{y}-{m:02}-{d:02}")).to_string())
}

/// The form for the .info, independent of the language
pub fn iso_date(s: &str) -> String {
    parse_date(s).map_or(s.to_string(), |(y, m, d)| format!("{y}-{m:02}-{d:02}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn dates() {
        for (a, b) in [
            ("31.Oct.2026", "31.10.2026"),
            ("4.12.2026", "04.12.2026"),
            ("11,12.2024", "11.12.2024"),
            ("Sun Nov  1 11:50:10 2026", "01.11.2026"),
            ("2026-10-31", "31.10.2026"),
            ("2026", "2026"),
            ("12.31.2024", "12.31.2024"),
            ("Sommer 2020", "Sommer 2020"),
            ("", ""),
        ] {
            assert_eq!(format_date(a), b);
        }
        assert_eq!(["4.12.2026", "2026-12-04", "2020", ""].map(iso_date), ["2026-12-04", "2026-12-04", "2020", ""]);
    }

    #[test]
    fn reads_table_info() {
        let p = std::env::temp_dir().join(format!("vpx_loader_det_{}.vpx", std::process::id()));
        let mut c = cfb::create(&p).unwrap();
        c.create_storage("/TableInfo").unwrap();
        let b: Vec<u8> = "1.2\r\nbeta".encode_utf16().flat_map(u16::to_le_bytes).collect();
        c.create_stream("/TableInfo/TableVersion").unwrap().write_all(&b).unwrap();
        c.flush().unwrap();
        drop(c);
        assert_eq!(read(&p), Details { version: "1.2 beta".into(), ..Default::default() });
        std::fs::remove_file(&p).unwrap();
        assert_eq!(read(&p), Details::default());
    }
}
