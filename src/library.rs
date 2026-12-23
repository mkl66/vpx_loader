//! Table library: scans folders and assigns .info and medias by the rules of VPX 10.9.

use crate::config::{Filter, Sort, TableType, write_atomic};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub path: PathBuf,
    /// Path relative to the tables folder, the key used by playlists
    pub key: String,
    pub stem: String,
    pub folder: String,
    pub info: Option<PathBuf>,
    pub title: String,
    pub manufacturer: String,
    pub year: i32,
    pub kind: Option<TableType>,
    pub description: String,
    pub authors: Vec<String>,
    pub rating: i64,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub play_count: i64,
    pub last_played: String,
    pub runtime: i64,
    /// Version according to the .info, replacement for the one in the table file
    pub version: String,
    /// Version and release date entered in the loader. They come before the values of the table file.
    pub own_version: String,
    pub own_released: String,
    /// Media type in lower case → file
    pub media: BTreeMap<String, PathBuf>,
}

pub const VIDEO: &[&str] = &["mp4", "mkv", "webm", "avi", "mov", "mpg", "mpeg", "m4v", "f4v", "wmv", "flv"];
const STILL: &[&str] = &["png", "jpg", "jpeg", "webp"];
/// All picture and video formats, for file dialogs
pub const PICTURES: &[&str] = &["png", "apng", "jpg", "jpeg", "webp", "mp4", "mkv", "webm", "avi", "mov", "mpg", "mpeg", "m4v", "f4v", "wmv", "flv"];
pub const AUDIO: &[&str] = &["mp3", "ogg", "opus", "wav", "flac"];
/// Companion folders that are not searched for tables
const COMPANION: &[&str] =
    &["medias", "cache", "autosave", "altsound", "music", "pinmame", "pupvideos", "scripts", "serum", "user", "vni"];

fn ext(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase()
}

pub fn is_video(p: &Path) -> bool {
    VIDEO.contains(&ext(p).as_str())
}

pub fn is_audio(p: &Path) -> bool {
    AUDIO.contains(&ext(p).as_str())
}

/// Priority of a format: video before APNG before still. None: does not fit the media type.
pub fn rank(p: &Path, audio_type: bool) -> Option<u8> {
    let e = ext(p);
    if audio_type {
        return is_audio(p).then_some(0);
    }
    if matches!(e.as_str(), "f4v" | "flv") {
        // Old Flash videos often still lie next to the better mp4
        Some(3)
    } else if is_video(p) {
        Some(4)
    } else if e == "apng" {
        Some(2)
    } else {
        STILL.contains(&e.as_str()).then_some(1)
    }
}

/// "(Wheel) Name.png" → ("wheel", "name")
pub fn split_media(p: &Path) -> Option<(String, String)> {
    let (ty, name) = p.file_stem()?.to_str()?.strip_prefix('(')?.split_once(')')?;
    let ty = ty.trim().to_lowercase();
    (!ty.is_empty()).then(|| (ty, name.trim().to_lowercase()))
}

fn find_media(files: &[PathBuf], stem: &str, folder: &str) -> BTreeMap<String, PathBuf> {
    let (stem, folder) = (stem.to_lowercase(), folder.to_lowercase());
    let mut best: BTreeMap<String, ((bool, u8), PathBuf)> = BTreeMap::new();
    for f in files {
        let Some((ty, name)) = split_media(f) else { continue };
        let Some(r) = rank(f, ty.starts_with("audio")) else { continue };
        if name != stem && name != folder {
            continue;
        }
        let score = (name == stem, r);
        if best.get(&ty).is_none_or(|(s, _)| score > *s) {
            best.insert(ty, (score, f.clone()));
        }
    }
    best.into_iter().map(|(k, (_, p))| (k, p)).collect()
}

/// "Name (Manufacturer 1990)" → (Name, Manufacturer, 1990)
fn parse_name(stem: &str) -> (String, String, i32) {
    if let Some((name, rest)) = stem.rsplit_once('(')
        && let Some((inner, _)) = rest.split_once(')')
        && let Some((maker, year)) = inner.rsplit_once(' ')
        && let Ok(y) = year.parse::<i32>()
        && (1900..2200).contains(&y)
    {
        return (name.trim().to_string(), maker.trim().to_string(), y);
    }
    (stem.to_string(), String::new(), 0)
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn int(v: &Value) -> i64 {
    v.as_i64()
        .or_else(|| v.as_f64().map(|f| f as i64))
        .or_else(|| v.as_bool().map(i64::from))
        .or_else(|| v.as_str()?.trim().parse().ok())
        .unwrap_or(0)
}

fn list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().map(text).filter(|s| !s.is_empty()).collect(),
        Value::String(s) => s.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        _ => vec![],
    }
}

fn read_info(path: &Path) -> Result<Value, String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let s = s.trim_start_matches('\u{feff}');
    if s.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(s).map_err(|e| e.to_string())
}

impl Table {
    pub fn load(path: &Path, root: &Path) -> Self {
        let dir = path.parent().unwrap_or(root);
        Self::build(path, root, &list_files(&dir.join("medias")))
    }

    /// Version and release date: own entry, then the table file, then what else the .info says
    pub fn version_and_date(&self, d: &crate::details::Details) -> (String, String) {
        let first = |v: [&String; 3]| v.into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();
        (first([&self.own_version, &d.version, &self.version]), first([&self.own_released, &d.released, &String::new()]))
    }

    /// The root folder this table comes from
    pub fn root(&self) -> PathBuf {
        let depth = self.key.split('\\').count();
        self.path.ancestors().nth(depth).unwrap_or(&self.path).to_path_buf()
    }

    fn build(path: &Path, root: &Path, media: &[PathBuf]) -> Self {
        let dir = path.parent().unwrap_or(root);
        let s = |o: Option<&std::ffi::OsStr>| o.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (stem, folder) = (s(path.file_stem()), s(dir.file_name()));
        let (title, manufacturer, year) = parse_name(&stem);
        let mut t = Self {
            path: path.to_path_buf(),
            key: path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('/', "\\"),
            info: [&stem, &folder].iter().map(|n| dir.join(format!("{n}.info"))).find(|p| p.is_file()),
            media: find_media(media, &stem, &folder),
            title,
            manufacturer,
            year,
            stem,
            folder,
            ..Default::default()
        };
        let mut kind = String::new();
        if let Some(v) = t.info.as_deref().and_then(|p| read_info(p).ok()) {
            let (i, u, x) = (&v["Info"], &v["User"], &v["VPX"]);
            let set = |dst: &mut String, v: &Value| {
                let s = text(v);
                if !s.is_empty() {
                    *dst = s;
                }
            };
            set(&mut t.title, &i["Title"]);
            set(&mut t.manufacturer, &i["Manufacturer"]);
            set(&mut t.description, &i["Description"]);
            if int(&i["Year"]) > 0 {
                t.year = int(&i["Year"]) as i32;
            }
            kind = [&i["Type"], &v["PinUP"]["Type"]].into_iter().map(text).find(|s| !s.is_empty()).unwrap_or_default();
            t.authors = list(&i["Authors"]);
            t.own_version = text(&i["Version"]);
            t.own_released = text(&i["ReleaseDate"]);
            t.rating = int(&u["Rating"]).clamp(0, 10);
            t.favorite = int(&u["Favorite"]) != 0;
            t.tags = list(&u["Tags"]);
            t.play_count = int(&x["RunCount"]).max(int(&u["StartCount"]));
            t.runtime = int(&x["RunTime"]).max(int(&u["RunTime"]));
            t.version = [&x["Version"], &v["PinUP"]["Version"]].into_iter().map(text).find(|s| !s.is_empty()).unwrap_or_default();
            t.last_played = text(&x["LastRun"]).max(text(&u["LastRun"]));
        }
        // "Name (Original 2026)" also counts if the .info names the manufacturer of the machine it is based on
        let original = TableType::of("", &parse_name(&t.stem).1, 0);
        t.kind = original.or_else(|| TableType::of(&kind, &t.manufacturer, t.year));
        t
    }

    pub fn media(&self, ty: &str) -> Option<&PathBuf> {
        self.media.get(&ty.to_lowercase())
    }

    /// Changes one field of the .info. Everything else in the file is kept;
    /// an unreadable file is not touched.
    pub fn write_field(&mut self, section: &str, key: &str, value: Value) -> Result<(), String> {
        let path = self.info.clone().unwrap_or_else(|| self.path.with_file_name(format!("{}.info", self.stem)));
        let mut v = if path.exists() { read_info(&path)? } else { json!({}) };
        let root = v.as_object_mut().ok_or("not a JSON object")?;
        let sec = root.entry(section).or_insert_with(|| Value::Object(Map::new()));
        sec.as_object_mut().ok_or("section is not an object")?.insert(key.into(), value);
        let mut out = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        serde::Serialize::serialize(&v, &mut serde_json::Serializer::with_formatter(&mut out, fmt)).map_err(|e| e.to_string())?;
        write_atomic(&path, &String::from_utf8_lossy(&out)).map_err(|e| e.to_string())?;
        self.info = Some(path);
        Ok(())
    }
}

fn list_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect()
}

/// Searches all root folders recursively for .vpx, .vpz and VPZ folders.
pub fn scan(roots: &[String]) -> Vec<Table> {
    let mut out: Vec<Table> = vec![];
    for root in roots.iter().map(PathBuf::from) {
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut tables = vec![];
            for e in rd.flatten() {
                let (p, Ok(ft)) = (e.path(), e.file_type()) else { continue };
                let x = ext(&p);
                if ft.is_dir() {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    if x == "vpz" {
                        tables.push(p);
                    } else if !COMPANION.contains(&n.as_str()) {
                        stack.push(p);
                    }
                } else if x == "vpx" || x == "vpz" {
                    tables.push(p);
                }
            }
            if !tables.is_empty() {
                let media = list_files(&dir.join("medias"));
                out.extend(tables.iter().map(|p| Table::build(p, &root, &media)));
            }
        }
    }
    // Overlapping root folders must not yield a table twice
    let mut seen = std::collections::HashSet::new();
    out.retain(|t| seen.insert(t.path.clone()));
    out
}

pub fn sort_title(t: &Table, ignore_articles: bool) -> String {
    let s = t.title.to_lowercase();
    if ignore_articles {
        for a in ["the ", "a ", "an "] {
            if let Some(r) = s.strip_prefix(a) {
                return r.to_string();
            }
        }
    }
    s
}

pub fn matches(t: &Table, f: &Filter) -> bool {
    match f {
        Filter::None => true,
        Filter::Favorites => t.favorite,
        Filter::Tag(x) => t.tags.iter().any(|g| g.to_lowercase() == x.to_lowercase()),
        Filter::Manufacturer(x) => t.manufacturer.to_lowercase() == x.to_lowercase(),
        Filter::Type(k) => t.kind == Some(*k),
        Filter::Decade(d) => t.year > 0 && t.year / 10 * 10 == *d,
    }
}

pub fn compare(a: &Table, b: &Table, sort: Sort, asc: bool, articles: bool) -> Ordering {
    let o = match sort {
        Sort::Title => sort_title(a, articles).cmp(&sort_title(b, articles)),
        Sort::Year => a.year.cmp(&b.year),
        Sort::Manufacturer => a.manufacturer.to_lowercase().cmp(&b.manufacturer.to_lowercase()),
        Sort::LastPlayed => a.last_played.cmp(&b.last_played),
        Sort::PlayCount => a.play_count.cmp(&b.play_count),
    };
    let o = if asc { o } else { o.reverse() };
    o.then_with(|| sort_title(a, articles).cmp(&sort_title(b, articles))).then_with(|| a.path.cmp(&b.path))
}

/// Group for jumping with the magna keys.
pub fn group(t: &Table, sort: Sort, articles: bool) -> String {
    match sort {
        Sort::Title => match sort_title(t, articles).chars().next() {
            Some(c) if c.is_alphabetic() => c.to_string(),
            _ => "#".into(),
        },
        Sort::Year => t.year.to_string(),
        Sort::Manufacturer => t.manufacturer.to_lowercase(),
        Sort::LastPlayed => t.last_played.chars().take(10).collect(),
        Sort::PlayCount => t.play_count.to_string(),
    }
}

/// Loading video: own medias, then extra folders, then the fallback video.
pub fn loading_video(t: &Table, extra: &HashMap<String, PathBuf>, fallback: &str) -> Option<PathBuf> {
    if let Some(p) = t.media("loading").filter(|p| p.is_file()) {
        return Some(p.clone());
    }
    let hit = [&t.stem, &t.folder].iter().find_map(|n| extra.get(&n.to_lowercase())).filter(|p| p.is_file());
    hit.cloned().or_else(|| Some(PathBuf::from(fallback)).filter(|p| p.is_file()))
}

/// Index of the extra folders: name in lower case → file.
/// The file name without "(Loading)" also counts, as in PinUP Popper.
pub fn index_loading(folders: &[String]) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for f in folders.iter().flat_map(|d| list_files(Path::new(d))).filter(|p| is_video(p)) {
        let name = match split_media(&f) {
            Some((ty, n)) if ty == "loading" => n,
            _ => f.file_stem().unwrap_or_default().to_string_lossy().to_lowercase(),
        };
        map.entry(name).or_insert(f);
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("vpx_loader_test_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn media_prefers_table_name_then_animation() {
        let f: Vec<PathBuf> =
            ["(Wheel) Dir.mp4", "(wheel) Tab.png", "(Wheel) Tab.apng", "(Loading) Dir.mp4", "(Audio) Tab.mp4", "(Wheel) Other.mp4"]
                .iter()
                .map(PathBuf::from)
                .collect();
        let m = find_media(&f, "Tab", "Dir");
        assert_eq!(m["wheel"], PathBuf::from("(Wheel) Tab.apng"));
        assert_eq!(m["loading"], PathBuf::from("(Loading) Dir.mp4"));
        assert!(!m.contains_key("audio"));
    }

    #[test]
    fn names() {
        assert_eq!(parse_name("24 (Stern 2009)"), ("24".into(), "Stern".into(), 2009));
        assert_eq!(parse_name("Arizona [JP](LTD do Brasil 1977)").1, "LTD do Brasil");
        assert_eq!(parse_name("Foo (old)").0, "Foo (old)");
    }

    #[test]
    fn scan_and_info_roundtrip() {
        let d = tmp("scan");
        let t = d.join("Tab (Bally 1980)");
        std::fs::create_dir_all(t.join("medias")).unwrap();
        std::fs::create_dir_all(t.join("autosave")).unwrap();
        std::fs::write(t.join("Tab (Bally 1980).vpx"), "").unwrap();
        std::fs::write(t.join("autosave/x.vpx"), "").unwrap();
        let info = t.join("Tab (Bally 1980).info");
        std::fs::write(&info, "\u{feff}{\"PinUP\":{\"GameID\":7},\"Info\":{\"Year\":\"1981\"},\"VPX\":{\"RunCount\":3}}").unwrap();
        let mut v = scan(&[d.to_string_lossy().into(), t.to_string_lossy().into()]);
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].year, v[0].play_count, v[0].key.as_str()), (1981, 3, r"Tab (Bally 1980)\Tab (Bally 1980).vpx"));
        assert_eq!(v[0].root(), d);
        v[0].write_field("User", "Favorite", json!(1)).unwrap();
        let raw = std::fs::read_to_string(&info).unwrap();
        assert!(raw.contains("GameID") && raw.contains("RunCount"));
        assert!(Table::load(&v[0].path, &d).favorite);
        v[0].write_field("Info", "Version", json!("2.1")).unwrap();
        v[0].write_field("Info", "ReleaseDate", json!("2026-10-31")).unwrap();
        let t = Table::load(&v[0].path, &d);
        assert_eq!((t.own_version.as_str(), t.own_released.as_str(), t.year), ("2.1", "2026-10-31", 1981));
        // A broken file stays unchanged
        std::fs::write(&info, "{kaputt").unwrap();
        assert!(v[0].write_field("User", "Favorite", json!(0)).is_err());
        assert_eq!(std::fs::read_to_string(&info).unwrap(), "{kaputt");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn loading_lookup_order() {
        let d = tmp("load");
        for n in ["Tab.mp4", "(Loading) Zwei.mp4", "ersatz.mp4", "own.mp4"] {
            std::fs::write(d.join(n), "").unwrap();
        }
        let extra = index_loading(&[d.to_string_lossy().into()]);
        let fb = d.join("ersatz.mp4").to_string_lossy().into_owned();
        let mut t = Table { stem: "tab".into(), ..Default::default() };
        assert_eq!(loading_video(&t, &extra, &fb), Some(d.join("Tab.mp4")));
        t.stem = "ZWEI".into();
        assert_eq!(loading_video(&t, &extra, &fb), Some(d.join("(Loading) Zwei.mp4")));
        t.stem = "nix".into();
        assert_eq!(loading_video(&t, &extra, &fb), Some(d.join("ersatz.mp4")));
        assert_eq!(loading_video(&t, &extra, ""), None);
        t.media.insert("loading".into(), d.join("own.mp4"));
        assert_eq!(loading_video(&t, &extra, &fb), Some(d.join("own.mp4")));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn flash_videos_come_second() {
        let r = |f: &str| rank(Path::new(f), false);
        assert!(r("a.mp4") > r("a.f4v") && r("a.f4v") > r("a.apng") && r("a.apng") > r("a.png"));
    }
}
