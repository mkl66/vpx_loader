//! Table library: scans folders and assigns .info and medias by the rules of VPX 10.9.

use crate::config::{Filter, MediaNames, Sort, TableType, write_atomic};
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
    /// The .info to read
    pub info: Option<PathBuf>,
    /// Several tables lie in the folder, and this one has no .info of its own. VPX then uses the one of the folder.
    pub borrows: bool,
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

/// Types with several pages such as "(Flyer 2)". They also show the files of all their names, not only of the first one.
pub const PAGES: [&str; 4] = ["logo", "flyer", "gamehelp", "gameinfo"];

/// The keys under which a file with this name in parentheses counts, with the place of the name in the list
fn keys(raw: &str, names: &MediaNames) -> Vec<(String, usize)> {
    let hits = |f: &dyn Fn(&str, &str) -> bool| -> Vec<(&'static str, usize)> {
        names.all().filter_map(|(ty, n)| Some((ty, n.iter().position(|n| f(ty, &n.to_lowercase()))?))).collect()
    };
    let mut found = hits(&|_, n| n == raw);
    if found.is_empty() {
        found = hits(&|ty, n| PAGES.contains(&ty) && raw.starts_with(n));
    }
    let mut v: Vec<(String, usize)> = found
        .into_iter()
        .map(|(ty, i)| {
            let first = names.of(ty)[0].to_lowercase();
            match raw.strip_prefix(&first) {
                _ if !PAGES.contains(&ty) => (ty.to_string(), i),
                Some(page) if i == 0 => (format!("{ty}{page}"), i),
                _ => (format!("{ty} {raw}"), i),
            }
        })
        .collect();
    // Themes can ask for any other type by its own name. The names of the known types only count if they are in the list.
    if !names.all().any(|(ty, _)| raw == ty || PAGES.contains(&ty) && raw.starts_with(ty)) {
        v.push((raw.to_string(), 0));
    }
    v
}

/// Files with the name of the table come before those with the name of the folder, then the order of the names counts, then the format
fn find_media(files: &[PathBuf], stem: &str, folder: &str, names: &MediaNames) -> BTreeMap<String, PathBuf> {
    let (stem, folder) = (stem.to_lowercase(), folder.to_lowercase());
    type Score = (bool, std::cmp::Reverse<usize>, u8);
    let mut best: BTreeMap<String, (Score, PathBuf)> = BTreeMap::new();
    for f in files {
        let Some((ty, name)) = split_media(f) else { continue };
        if name != stem && name != folder {
            continue;
        }
        for (key, i) in keys(&ty, names) {
            let Some(r) = rank(f, key.starts_with("audio")) else { continue };
            let score = (name == stem, std::cmp::Reverse(i), r);
            if best.get(&key).is_none_or(|(s, _)| score > *s) {
                best.insert(key, (score, f.clone()));
            }
        }
    }
    // Without a file of the first name, the next one takes its place
    for ty in PAGES.into_iter().filter(|ty| !names.of(ty).is_empty()) {
        if !best.contains_key(ty) {
            let next = names.of(ty)[1..].iter().find_map(|n| best.remove(&format!("{ty} {}", n.to_lowercase())));
            best.extend(next.map(|n| (ty.to_string(), n)));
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

/// The .info of a table: "<table>.info", otherwise "<folder>.info". The latter does not belong to the table alone if several
/// tables (`stems`) lie in the folder. If it carries the name of another table, it is not even read.
fn find_info(dir: &Path, stem: &str, folder: &str, stems: &[String]) -> (Option<PathBuf>, bool) {
    let own = dir.join(format!("{stem}.info"));
    if own.is_file() {
        return (Some(own), false);
    }
    let shared = dir.join(format!("{folder}.info"));
    if !shared.is_file() {
        return (None, false);
    }
    let foreign = stems.iter().any(|s| s.to_lowercase() == folder.to_lowercase());
    ((!foreign).then_some(shared), stems.len() > 1)
}

fn is_table(p: &Path) -> bool {
    matches!(ext(p).as_str(), "vpx" | "vpz")
}

fn stems(tables: &[PathBuf]) -> Vec<String> {
    tables.iter().filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect()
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
    pub fn load(path: &Path, root: &Path, names: &MediaNames) -> Self {
        let dir = path.parent().unwrap_or(root);
        let tables: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| is_table(p)).collect();
        Self::build(path, root, &list_files(&dir.join("medias")), &stems(&tables), names)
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

    fn build(path: &Path, root: &Path, media: &[PathBuf], stems: &[String], names: &MediaNames) -> Self {
        let dir = path.parent().unwrap_or(root);
        let s = |o: Option<&std::ffi::OsStr>| o.map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let (stem, folder) = (s(path.file_stem()), s(dir.file_name()));
        let (title, manufacturer, year) = parse_name(&stem);
        let (info, borrows) = find_info(dir, &stem, &folder, stems);
        let mut t = Self {
            path: path.to_path_buf(),
            key: path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('/', "\\"),
            info,
            borrows,
            media: find_media(media, &stem, &folder, names),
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

    /// Path of the .info that belongs to this table alone, and its contents. A new one starts with what was shown so far.
    fn own_info(&self) -> Result<(PathBuf, Value), String> {
        let own = self.path.with_file_name(format!("{}.info", self.stem));
        let path = match &self.info {
            Some(p) if !self.borrows => p.clone(),
            _ => own,
        };
        let from = if path.exists() { Some(&path) } else { self.info.as_ref().filter(|p| p.exists()) };
        let v = from.map_or(Ok(json!({})), |p| read_info(p))?;
        Ok((path, v))
    }

    /// Before the launch: gives the table its own .info, otherwise VPX would count its games in the one of another table.
    pub fn claim_info(&mut self) -> Result<(), String> {
        if !self.borrows {
            return Ok(());
        }
        let (path, v) = self.own_info()?;
        if path.exists() { Ok(()) } else { self.save_info(path, &v) }
    }

    /// Changes one field of the .info. Everything else in the file is kept;
    /// an unreadable file is not touched.
    pub fn write_field(&mut self, section: &str, key: &str, value: Value) -> Result<(), String> {
        let (path, mut v) = self.own_info()?;
        let root = v.as_object_mut().ok_or("not a JSON object")?;
        let sec = root.entry(section).or_insert_with(|| Value::Object(Map::new()));
        sec.as_object_mut().ok_or("section is not an object")?.insert(key.into(), value);
        self.save_info(path, &v)
    }

    fn save_info(&mut self, path: PathBuf, v: &Value) -> Result<(), String> {
        let mut out = Vec::new();
        let fmt = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        serde::Serialize::serialize(v, &mut serde_json::Serializer::with_formatter(&mut out, fmt)).map_err(|e| e.to_string())?;
        write_atomic(&path, &String::from_utf8_lossy(&out)).map_err(|e| e.to_string())?;
        self.info = Some(path);
        self.borrows = false;
        Ok(())
    }
}

fn list_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect()
}

/// Searches all root folders recursively for .vpx, .vpz and VPZ folders.
pub fn scan(roots: &[String], names: &MediaNames) -> Vec<Table> {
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
                } else if is_table(&p) {
                    tables.push(p);
                }
            }
            if !tables.is_empty() {
                let media = list_files(&dir.join("medias"));
                let stems = stems(&tables);
                out.extend(tables.iter().map(|p| Table::build(p, &root, &media, &stems, names)));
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
pub fn index_loading(folders: &[String], names: &MediaNames) -> HashMap<String, PathBuf> {
    let mut map = HashMap::new();
    for f in folders.iter().flat_map(|d| list_files(Path::new(d))).filter(|p| is_video(p)) {
        let name = match split_media(&f) {
            Some((ty, n)) if names.of("loading").iter().any(|l| l.to_lowercase() == ty) => n,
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
        let m = find_media(&f, "Tab", "Dir", &MediaNames::default());
        assert_eq!(m["wheel"], PathBuf::from("(Wheel) Tab.apng"));
        assert_eq!(m["loading"], PathBuf::from("(Loading) Dir.mp4"));
        assert!(!m.contains_key("audio"));
    }

    #[test]
    fn media_with_own_names() {
        let find = |json: &str, files: &[&str]| {
            let f: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            let m = find_media(&f, "Tab", "Dir", &serde_json::from_str(json).unwrap());
            m.into_iter().map(|(k, p)| format!("{k}={}", p.to_string_lossy())).collect::<Vec<_>>().join("; ")
        };
        let dmd = r#"{"scoreview":["FullDMD","ScoreView"]}"#;
        // The first name comes first even with the lower format, the others are the replacement
        assert_eq!(find(dmd, &["(ScoreView) Tab.mp4", "(FullDMD) Tab.f4v"]), "fulldmd=(FullDMD) Tab.f4v; scoreview=(FullDMD) Tab.f4v");
        assert_eq!(find(dmd, &["(scoreview) Tab.mp4"]), "scoreview=(scoreview) Tab.mp4");
        // The own file comes before the one of the folder
        assert_eq!(find(dmd, &["(ScoreView) Tab.mp4", "(FullDMD) Dir.f4v"]), "fulldmd=(FullDMD) Dir.f4v; scoreview=(ScoreView) Tab.mp4");
        // A name that is not in the list does not count any more
        assert_eq!(find(r#"{"wheel":["Rad"],"flyer":[]}"#, &["(Wheel) Tab.png", "(Flyer 2) Tab.png"]), "");
        // Sounds stay sounds, whatever they are called
        assert_eq!(find(r#"{"audiolaunch":["Start"],"start":[]}"#, &["(Start) Tab.mp3"]), "audiolaunch=(Start) Tab.mp3");
        // Pages, and the usual names
        assert_eq!(find(r#"{"flyer":["Prospekt"]}"#, &["(Prospekt) Tab.png", "(Prospekt 2) Tab.png"]).matches("flyer").count(), 2);
        assert_eq!(find("{}", &["(Help) Tab.png"]), "gamehelp=(Help) Tab.png; help=(Help) Tab.png");
        assert_eq!(find("{}", &["(Help) Tab.png", "(GameHelp) Tab.png"]), "gamehelp=(GameHelp) Tab.png; gamehelp help=(Help) Tab.png; help=(Help) Tab.png");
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
        let mut v = scan(&[d.to_string_lossy().into(), t.to_string_lossy().into()], &MediaNames::default());
        assert_eq!(v.len(), 1);
        assert_eq!((v[0].year, v[0].play_count, v[0].key.as_str()), (1981, 3, r"Tab (Bally 1980)\Tab (Bally 1980).vpx"));
        assert_eq!(v[0].root(), d);
        v[0].write_field("User", "Favorite", json!(1)).unwrap();
        let raw = std::fs::read_to_string(&info).unwrap();
        assert!(raw.contains("GameID") && raw.contains("RunCount"));
        assert!(Table::load(&v[0].path, &d, &MediaNames::default()).favorite);
        v[0].write_field("Info", "Version", json!("2.1")).unwrap();
        v[0].write_field("Info", "ReleaseDate", json!("2026-10-31")).unwrap();
        let t = Table::load(&v[0].path, &d, &MediaNames::default());
        assert_eq!((t.own_version.as_str(), t.own_released.as_str(), t.year), ("2.1", "2026-10-31", 1981));
        // A broken file stays unchanged
        std::fs::write(&info, "{kaputt").unwrap();
        assert!(v[0].write_field("User", "Favorite", json!(0)).is_err());
        assert_eq!(std::fs::read_to_string(&info).unwrap(), "{kaputt");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn every_table_has_its_own_info() {
        let d = tmp("own");
        // The .info carries the name of the first table
        let a = d.join("Eins (Bally 1980)");
        // The .info carries only the name of the folder
        let b = d.join("Sammlung");
        for (dir, names) in [(&a, ["Eins (Bally 1980)", "Zwei (Stern 1990)"]), (&b, ["Drei (Bally 1981)", "Vier (Stern 1991)"])] {
            std::fs::create_dir_all(dir).unwrap();
            for n in names {
                std::fs::write(dir.join(format!("{n}.vpx")), "").unwrap();
            }
            let folder = dir.file_name().unwrap().to_string_lossy();
            std::fs::write(dir.join(format!("{folder}.info")), r#"{"Info":{"Title":"Aus der Datei"},"VPX":{"RunCount":7}}"#).unwrap();
        }
        // A single table keeps using the .info of its folder
        let c = d.join("Allein");
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(c.join("Fuenf.vpx"), "").unwrap();
        std::fs::write(c.join("Allein.info"), "{}").unwrap();

        let find = |n: &str| scan(&[d.to_string_lossy().into()], &MediaNames::default()).into_iter().find(|t| t.stem.starts_with(n)).unwrap();
        let before = |p: &Path| std::fs::read_to_string(p).unwrap();
        let (fa, fb) = (a.join("Eins (Bally 1980).info"), b.join("Sammlung.info"));
        let (ta, tb) = (before(&fa), before(&fb));

        let mut zwei = find("Zwei");
        assert_eq!((zwei.title.as_str(), zwei.play_count), ("Zwei", 0));
        zwei.write_field("Info", "Version", json!("2")).unwrap();
        assert_eq!(before(&fa), ta);
        assert_eq!((find("Zwei").own_version, find("Eins").own_version), ("2".into(), String::new()));

        // Shared by several tables: what it says stays, the change does not reach the others
        let mut drei = find("Drei");
        assert_eq!((drei.title.as_str(), drei.play_count), ("Aus der Datei", 7));
        drei.write_field("User", "Favorite", json!(1)).unwrap();
        assert_eq!(before(&fb), tb);
        let (drei, mut vier) = (Table::load(&drei.path, &d, &MediaNames::default()), find("Vier"));
        assert_eq!((drei.favorite, drei.play_count, vier.favorite), (true, 7, false));
        vier.claim_info().unwrap();
        assert!(b.join("Vier (Stern 1991).info").is_file());

        let mut fuenf = find("Fuenf");
        fuenf.claim_info().unwrap();
        fuenf.write_field("User", "Favorite", json!(1)).unwrap();
        assert!(!c.join("Fuenf.info").exists() && find("Fuenf").favorite);
        // The first table owns its file
        find("Eins").claim_info().unwrap();
        assert_eq!(before(&fa), ta);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn loading_lookup_order() {
        let d = tmp("load");
        for n in ["Tab.mp4", "(Loading) Zwei.mp4", "ersatz.mp4", "own.mp4"] {
            std::fs::write(d.join(n), "").unwrap();
        }
        let extra = index_loading(&[d.to_string_lossy().into()], &MediaNames::default());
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
