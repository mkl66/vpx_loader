//! Own settings (config.json) and read access to VPinballX.ini.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static GERMAN: AtomicBool = AtomicBool::new(true);

pub fn set_german(on: bool) {
    GERMAN.store(on, Ordering::Relaxed);
}

/// Picks the text of the selected language.
pub fn tr<'a>(de: &'a str, en: &'a str) -> &'a str {
    if GERMAN.load(Ordering::Relaxed) { de } else { en }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Sort {
    Title,
    Year,
    Manufacturer,
    LastPlayed,
    PlayCount,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Filter {
    None,
    Favorites,
    Tag(String),
    Manufacturer(String),
    Decade(i32),
    Type(TableType),
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum TableType {
    SolidState,
    Electromechanical,
    Original,
}

impl TableType {
    pub const ALL: [Self; 3] = [Self::SolidState, Self::Electromechanical, Self::Original];

    pub fn name(self) -> &'static str {
        match self {
            Self::SolidState => "Solid State",
            Self::Electromechanical => tr("Elektromechanisch", "Electromechanical"),
            Self::Original => "Original",
        }
    }

    /// From the entry "Type" of the .info (SS, EM, PM, Original). Original creations are often listed there as SS, so the
    /// manufacturer "Original" comes first. Without an entry the year decides: from 1977 on, games were built electronically.
    pub fn of(entry: &str, manufacturer: &str, year: i32) -> Option<Self> {
        let e = entry.trim().to_lowercase();
        if manufacturer.trim().to_lowercase().starts_with("original") || e.starts_with("orig") {
            return Some(Self::Original);
        }
        match e.as_str() {
            "ss" | "solid state" => Some(Self::SolidState),
            "em" | "pm" | "electromechanical" | "electro-mechanical" | "electromechanic" => Some(Self::Electromechanical),
            _ if year >= 1977 => Some(Self::SolidState),
            _ if year > 0 => Some(Self::Electromechanical),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Fit {
    Contain,
    Cover,
    Stretch,
}

/// The names in parentheses before the names of the media files, per media type. The first one comes first.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(from = "serde_json::Value")]
pub struct MediaNames(Vec<(&'static str, Vec<String>)>);

const MEDIA_NAMES: [(&str, &[&str]); 12] = [
    ("wheel", &["Wheel"]),
    ("playfield", &["Playfield"]),
    ("backglass", &["Backglass"]),
    ("scoreview", &["ScoreView"]),
    ("topper", &["Topper"]),
    ("loading", &["Loading"]),
    ("audio", &["Audio"]),
    ("audiolaunch", &["AudioLaunch"]),
    ("logo", &["Logo"]),
    ("flyer", &["Flyer"]),
    ("gamehelp", &["GameHelp", "Help"]),
    ("gameinfo", &["GameInfo", "Info"]),
];

impl Default for MediaNames {
    fn default() -> Self {
        Self(MEDIA_NAMES.iter().map(|(ty, n)| (*ty, n.iter().map(|s| s.to_string()).collect())).collect())
    }
}

/// Written by hand: a single name also counts without a list, and a type with an unusable entry keeps its usual names,
/// because an error here would throw away all settings.
impl From<serde_json::Value> for MediaNames {
    fn from(v: serde_json::Value) -> Self {
        let clean = |s: &str| {
            let s = s.trim().trim_start_matches('(').trim_end_matches(')').trim();
            (!s.is_empty() && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', ')'])).then(|| s.to_string())
        };
        let mut names = Self::default();
        for (key, v) in v.as_object().into_iter().flatten() {
            let list = match v {
                serde_json::Value::String(s) => vec![s.as_str()],
                serde_json::Value::Array(a) => a.iter().filter_map(|s| s.as_str()).collect(),
                _ => continue,
            };
            if let Some(e) = names.0.iter_mut().find(|e| e.0.eq_ignore_ascii_case(key)) {
                e.1 = list.into_iter().filter_map(clean).collect();
            }
        }
        names
    }
}

impl Serialize for MediaNames {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(ty, n)| (ty, n)))
    }
}

impl MediaNames {
    /// All types with their names
    pub fn all(&self) -> impl Iterator<Item = (&'static str, &[String])> {
        self.0.iter().map(|(ty, n)| (*ty, n.as_slice()))
    }

    pub fn of(&self, ty: &str) -> &[String] {
        self.0.iter().find(|e| e.0.eq_ignore_ascii_case(ty)).map_or(&[], |e| &e.1)
    }

    /// The name for new files
    pub fn first<'a>(&'a self, ty: &'a str) -> &'a str {
        self.of(ty).first().map_or(ty, |s| s)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub german: bool,
    pub vpx_exe: String,
    /// Custom settings file for VPX; empty: the VPinballX.ini of the settings folder
    pub vpx_ini: String,
    pub ffmpeg: String,
    pub table_folders: Vec<String>,
    pub theme: String,
    pub last_table: String,
    pub last_playlist: String,
    /// Media for playlists; empty: "Frontend Media" next to the program or near VPX
    #[serde(alias = "wheel_folder")]
    pub media_folder: String,
    pub media_names: MediaNames,
    pub sort: Sort,
    pub sort_ascending: bool,
    pub ignore_articles: bool,
    pub filter: Filter,
    /// Several tables in one folder take one place in "All tables"
    pub group_tables: bool,
    /// Keys of the main tables that are not named like their folder
    pub main_tables: Vec<String>,
    /// How the playfield medium fills its area; None: as the theme wants it
    pub playfield_fit: Option<Fit>,
    pub jukebox_delay: u32,
    pub jukebox_period: u32,
    pub jukebox_hide_overlays: bool,
    pub table_audio: bool,
    pub table_audio_volume: u32,
    pub launch_audio: bool,
    pub loading_video: bool,
    pub loading_sound: bool,
    pub loading_volume: u32,
    pub loading_fit: Fit,
    pub loading_progress: bool,
    /// Minimum display time in seconds, even if the table is ready earlier
    pub loading_min_secs: u32,
    /// Fallback video for tables without a loading video of their own
    pub loading_fallback: String,
    /// More folders with loading videos, for example from PinUP Popper
    pub loading_folders: Vec<String>,
    /// Key that opens the capture window during the game; 0: none
    pub capture_key: i32,
    pub capture_screens: Vec<String>,
    /// false: still image
    pub capture_video: bool,
    /// 0: until the key is pressed
    pub capture_secs: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            german: crate::win::ui_is_german(),
            vpx_exe: String::new(),
            vpx_ini: String::new(),
            ffmpeg: String::new(),
            table_folders: vec![],
            theme: String::new(),
            last_table: String::new(),
            last_playlist: String::new(),
            media_folder: String::new(),
            media_names: MediaNames::default(),
            sort: Sort::Title,
            sort_ascending: true,
            ignore_articles: false,
            filter: Filter::None,
            group_tables: true,
            main_tables: vec![],
            playfield_fit: None,
            jukebox_delay: 120,
            jukebox_period: 10,
            jukebox_hide_overlays: true,
            table_audio: true,
            table_audio_volume: 100,
            launch_audio: true,
            loading_video: true,
            loading_sound: true,
            loading_volume: 100,
            loading_fit: Fit::Contain,
            loading_progress: true,
            loading_min_secs: 0,
            loading_fallback: String::new(),
            loading_folders: vec![],
            capture_key: 0x79,
            capture_screens: vec!["Playfield".into()],
            capture_video: true,
            capture_secs: 20,
        }
    }
}

impl Config {
    /// Loads config.json. The first start takes over the frontend settings
    /// of VPX. An unreadable file is backed up, not overwritten.
    pub fn load(dir: &Path, ini: &Ini) -> Self {
        let file = dir.join("config.json");
        let mut cfg = match std::fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str(s.trim_start_matches('\u{feff}')).unwrap_or_else(|_| {
                let _ = std::fs::rename(&file, dir.join("config.defekt.json"));
                Self::from_ini(ini)
            }),
            Err(_) => Self::from_ini(ini),
        };
        if cfg.vpx_exe.is_empty() {
            cfg.vpx_exe = crate::win::registered_vpx().unwrap_or_default();
        }
        cfg
    }

    fn from_ini(ini: &Ini) -> Self {
        let f = |k: &str| ini.get("Frontend", k);
        let n = |k: &str, d: f64| ini.num("Frontend", k, d);
        let v = f("NavFilterValue").to_string();
        Self {
            table_folders: split_list(f("TableFolders")),
            theme: f("Theme").to_string(),
            last_table: f("LastTable").to_string(),
            jukebox_delay: n("JukeboxIdleDelay", 120.0) as u32,
            jukebox_period: (n("JukeboxTablePeriod", 10.0) as u32).max(1),
            jukebox_hide_overlays: n("JukeboxHideOverlays", 1.0) != 0.0,
            table_audio: n("TableAudio", 1.0) != 0.0,
            table_audio_volume: n("TableAudioVolume", 100.0) as u32,
            launch_audio: n("LaunchAudio", 1.0) != 0.0,
            sort_ascending: n("NavSortAscending", 1.0) != 0.0,
            ignore_articles: n("NavSortIgnoreArticles", 0.0) != 0.0,
            sort: match n("NavSort", 0.0) as i32 {
                1 => Sort::Year,
                2 => Sort::Manufacturer,
                3 => Sort::LastPlayed,
                4 => Sort::PlayCount,
                _ => Sort::Title,
            },
            filter: match n("NavFilter", 0.0) as i32 {
                1 => Filter::Favorites,
                2 => Filter::Tag(v),
                3 => Filter::Manufacturer(v),
                4 => v.parse().map(Filter::Decade).unwrap_or(Filter::None),
                _ => Filter::None,
            },
            ..Default::default()
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&dir.join("config.json"), &serde_json::to_string_pretty(self)?)
    }
}

pub fn split_list(s: &str) -> Vec<String> {
    s.split(';').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

/// Writes through a neighbouring file, so that an abort never leaves half a file behind.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// VPinballX.ini, read only. Keys are not case-sensitive.
#[derive(Default)]
pub struct Ini {
    map: HashMap<(String, String), String>,
}

impl Ini {
    pub fn load(path: &Path) -> Self {
        let bytes = std::fs::read(path).unwrap_or_default();
        Self::parse(&String::from_utf8_lossy(&bytes))
    }

    pub fn parse(text: &str) -> Self {
        let mut map = HashMap::new();
        let mut section = String::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if let Some(s) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = s.to_lowercase();
            } else if let Some((k, v)) = line.split_once('=') {
                map.insert((section.clone(), k.trim().to_lowercase()), v.trim().to_string());
            }
        }
        Self { map }
    }

    pub fn get(&self, section: &str, key: &str) -> &str {
        self.map.get(&(section.to_lowercase(), key.to_lowercase())).map_or("", String::as_str)
    }

    pub fn num(&self, section: &str, key: &str, default: f64) -> f64 {
        self.get(section, key).parse().unwrap_or(default)
    }

    /// Window position (x, y, w, h) of an output in desktop pixels.
    pub fn window(&self, section: &str, name: &str) -> Option<[i32; 4]> {
        // "XG27AQDMG [0, 0]" carries the position of the screen in its name
        let display = self.get(section, &format!("{name}Display"));
        let origin = display
            .rsplit_once('[')
            .and_then(|(_, p)| p.strip_suffix(']')?.split_once(','))
            .and_then(|(x, y)| Some((x.trim().parse::<i32>().ok()?, y.trim().parse::<i32>().ok()?)))
            .unwrap_or((0, 0));
        if self.num(section, &format!("{name}FullScreen"), 0.0) != 0.0 {
            let (w, h) = crate::win::monitor_size(origin.0, origin.1);
            return Some([origin.0, origin.1, w, h]);
        }
        let n = |k: &str| self.get(section, &format!("{name}{k}")).parse::<f64>().ok().map(|v| v as i32);
        let (w, h) = (n("Width")?, n("Height")?);
        if w < 16 || h < 16 {
            return None;
        }
        Some([origin.0 + n("WndX").unwrap_or(0), origin.1 + n("WndY").unwrap_or(0), w, h])
    }
}

/// Folder of the VPX settings: the highest existing version folder from 10.9 on.
pub fn default_prefs() -> PathBuf {
    let base = crate::win::vpx_prefs_base().join("VPinballX");
    std::fs::read_dir(&base)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let (a, b) = name.split_once('.')?;
            let v: (u32, u32) = (a.parse().ok()?, b.parse().ok()?);
            (v >= (10, 9) && e.path().join("VPinballX.ini").is_file()).then_some((v, e.path()))
        })
        .max()
        .map_or(base, |(_, p)| p)
}

/// ffmpeg: the setting, then next to the program, then in the PATH.
pub fn find_ffmpeg(configured: &str) -> Option<PathBuf> {
    let name = format!("ffmpeg{}", std::env::consts::EXE_SUFFIX);
    let mut candidates = vec![PathBuf::from(configured)];
    if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        candidates.push(d.join(&name));
    }
    if let Some(p) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&p).map(|d| d.join(&name)));
    }
    candidates.into_iter().find(|p| crate::win::is_program(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_names_forgive_mistakes() {
        let c: Config = serde_json::from_str(
            r#"{"media_names":{"ScoreView":["(FullDMD)"," ScoreView "],"wheel":"Rad","topper":5,"flyer":[],"logo":["a/b"],"neu":["x"]},"jukebox_delay":7}"#,
        )
        .unwrap();
        let n = &c.media_names;
        assert_eq!((n.of("scoreview"), n.first("ScoreView"), n.first("wheel")), (&["FullDMD".to_string(), "ScoreView".into()][..], "FullDMD", "Rad"));
        assert_eq!((n.first("topper"), n.of("flyer").len(), n.of("logo").len(), c.jukebox_delay), ("Topper", 0, 0, 7));
        // An older file without the entry, and the way there and back
        assert_eq!(serde_json::from_str::<Config>("{}").unwrap().media_names, MediaNames::default());
        assert_eq!(serde_json::from_str::<Config>(&serde_json::to_string(&c).unwrap()).unwrap().media_names, *n);
    }

    #[test]
    fn ini_window_uses_display_origin() {
        let i = Ini::parse(
            "\u{feff}[Player]\nPlayfieldDisplay = TV X [2560, -10]\nPlayfieldFullScreen = 0\nPlayfieldWndX = 100\nPlayfieldWndY = 5\nPlayfieldWidth = 1064\nPlayfieldHeight = 1440\n; Kommentar = 1\n[Topper]\nTopperWidth=\n",
        );
        assert_eq!(i.window("Player", "Playfield"), Some([2660, -5, 1064, 1440]));
        assert_eq!(i.window("Topper", "Topper"), None);
        assert_eq!(i.get("player", "kommentar"), "");
    }

    #[test]
    fn first_start_imports_vpx_settings() {
        use TableType::*;
        for (e, m, y, want) in [
            ("SS", "Stern", 2009, Some(SolidState)), ("EM", "Bally", 1976, Some(Electromechanical)), ("Original", "Spooky Pinball", 2014, Some(Original)),
            ("SS", "Original", 2026, Some(Original)), ("", "Gottlieb", 1957, Some(Electromechanical)), ("", "Gottlieb", 1979, Some(SolidState)), ("", "", 0, None),
        ] {
            assert_eq!(TableType::of(e, m, y), want, "{e} {m} {y}");
        }
        let i = Ini::parse("[Frontend]\nTableFolders = D:\\a; D:\\b\nNavSort = 3\nNavFilter = 4\nNavFilterValue = 1990\nJukeboxIdleDelay =\n");
        let c = Config::from_ini(&i);
        assert_eq!(c.table_folders, ["D:\\a", "D:\\b"]);
        assert_eq!((c.sort, c.filter, c.jukebox_delay), (Sort::LastPlayed, Filter::Decade(1990), 120));
    }
}
