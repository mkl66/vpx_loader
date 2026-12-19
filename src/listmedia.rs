//! Media for playlists and navigation from the media folder, laid out as in PinUP Popper.

use crate::config::tr;
use crate::library::{is_video, rank};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const PREFIX: &str = "builtin:";

pub fn builtin(name: &str) -> PathBuf {
    format!("{PREFIX}{name}").into()
}

/// Picture data of a built-in wheel
pub fn embedded(p: &Path) -> Option<&'static [u8]> {
    Some(match p.to_str()?.strip_prefix(PREFIX)? {
        "back" => include_bytes!("../assets/wheels/back.png"),
        "all" => include_bytes!("../assets/wheels/all.png"),
        "favorites" => include_bytes!("../assets/wheels/favorites.png"),
        "recent" => include_bytes!("../assets/wheels/recent.png"),
        "mostplayed" => include_bytes!("../assets/wheels/mostplayed.png"),
        "folder" => include_bytes!("../assets/wheels/folder.png"),
        _ => include_bytes!("../assets/wheels/list.png"),
    })
}

/// Assignment "explicitly show nothing"
pub const NONE: &str = "-";

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Medium {
    Wheel,
    Playfield,
    Backglass,
    ScoreView,
    Topper,
    GameHelp,
    Audio,
    AudioLaunch,
    Loading,
}

pub const ALL: [Medium; 9] = [
    Medium::Wheel,
    Medium::Playfield,
    Medium::Backglass,
    Medium::ScoreView,
    Medium::Topper,
    Medium::GameHelp,
    Medium::Audio,
    Medium::AudioLaunch,
    Medium::Loading,
];

impl Medium {
    /// Subfolders, the first one is the usual one
    pub fn dirs(self) -> &'static [&'static str] {
        match self {
            Self::Wheel => &["Wheel", "System"],
            Self::Playfield => &["PlayField"],
            Self::Backglass => &["BackGlass"],
            Self::ScoreView => &["DMD", "ScoreView"],
            Self::Topper => &["Topper"],
            Self::GameHelp => &["GameHelp"],
            Self::Audio => &["Audio"],
            Self::AudioLaunch => &["AudioLaunch"],
            Self::Loading => &["Loading"],
        }
    }

    /// Name in playlists.json; in lower case also the media type of a table
    pub fn id(self) -> String {
        format!("{self:?}")
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Wheel => "Wheel",
            Self::Playfield => "Playfield",
            Self::Backglass => "Backglass",
            Self::ScoreView => "ScoreView (DMD)",
            Self::Topper => "Topper",
            Self::GameHelp => tr("Spielanleitung (GameHelp)", "Instructions (GameHelp)"),
            Self::Audio => tr("Musik", "Music"),
            Self::AudioLaunch => tr("Ton beim Öffnen", "Sound when opened"),
            Self::Loading => tr("Ladevideo der Tische", "Loading video of the tables"),
        }
    }

    pub fn is_audio(self) -> bool {
        matches!(self, Self::Audio | Self::AudioLaunch)
    }

    /// Is shown on a screen while the playlist is displayed (the wheel stands in the wheel)
    pub fn on_screen(self) -> bool {
        matches!(self, Self::Playfield | Self::Backglass | Self::ScoreView | Self::Topper | Self::GameHelp)
    }

    pub fn accepts(self, p: &Path) -> bool {
        rank(p, self.is_audio()).is_some() && (self != Self::Loading || is_video(p))
    }
}

pub type Files = HashMap<Medium, Vec<PathBuf>>;

/// The folder from the settings, otherwise "Frontend Media" next to this program or near VPX
pub fn find_dir(configured: &str, vpx_exe: &str) -> Option<PathBuf> {
    if !configured.is_empty() {
        return Some(configured.into());
    }
    let exe = std::env::current_exe().ok();
    let vpx = Path::new(vpx_exe).parent();
    let near = [exe.as_deref().and_then(Path::parent), vpx.and_then(Path::parent), vpx];
    let theme = vpx.map(|d| d.join("assets").join("frontend"));
    let places: Vec<&Path> = near.into_iter().flatten().chain(theme.as_deref()).collect();
    ["Frontend Media", "Frontend Wheels"].iter().flat_map(|n| places.iter().map(move |d| d.join(n))).find(|d| d.is_dir())
}

/// All files by kind, sorted by name within each subfolder, moving ones before still ones
pub fn scan(dir: &Path) -> Files {
    ALL.iter()
        .map(|m| {
            let mut v = vec![];
            for d in m.dirs() {
                collect(&dir.join(d), *m, 3, &mut v);
            }
            if *m == Medium::Wheel {
                // Wheels may also lie directly in the folder
                collect(dir, *m, 0, &mut v);
            }
            (*m, v)
        })
        .collect()
}

fn collect(dir: &Path, m: Medium, depth: u32, out: &mut Vec<PathBuf>) {
    let (mut files, mut dirs) = (vec![], vec![]);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (p, n) = (e.path(), e.file_name().to_string_lossy().to_lowercase());
        if p.is_dir() {
            // pthumbs and vsthumbs are preview pictures of Popper
            if depth > 0 && !n.ends_with("thumbs") {
                dirs.push(p);
            }
        } else if m.accepts(&p) && !n.starts_with('_') && !n.starts_with("pup_") && !n.starts_with("default.") {
            files.push(p);
        }
    }
    files.sort_by_key(|p| (p.with_extension("").to_string_lossy().to_lowercase(), std::cmp::Reverse(rank(p, m.is_audio()))));
    out.extend(files);
    dirs.sort();
    for d in dirs {
        collect(&d, m, depth - 1, out);
    }
}

/// Form of a name for comparing: without "(Wheel)", "pl_", spaces and special characters
fn plain(s: &str) -> String {
    let s = s.trim().to_lowercase();
    let s = s.strip_prefix('(').and_then(|r| r.split_once(')')).map_or(s.as_str(), |r| r.1).trim();
    s.strip_prefix("pl_").unwrap_or(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The assigned file, otherwise the first with a matching name. Plural and singular count as equal if nothing else fits.
pub fn resolve(assigned: &str, names: &[String], dir: Option<&Path>, files: &[PathBuf]) -> Option<PathBuf> {
    if assigned == NONE {
        return None;
    }
    if !assigned.is_empty() {
        let p = dir.map_or_else(|| PathBuf::from(assigned), |d| d.join(assigned));
        if p.is_file() {
            return Some(p);
        }
    }
    let by = |f: &dyn Fn(&str) -> String| {
        names.iter().map(|n| f(n)).filter(|n| !n.is_empty()).find_map(|n| files.iter().find(|p| p.file_stem().is_some_and(|s| f(&s.to_string_lossy()) == n)).cloned())
    };
    by(&plain).or_else(|| by(&|s| plain(s).trim_end_matches('s').to_string()))
}

/// Files in the media folder are stored relative to it, so that it can be moved
pub fn stored(file: &Path, dir: Option<&Path>) -> String {
    dir.and_then(|d| file.strip_prefix(d).ok()).unwrap_or(file).to_string_lossy().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_name_or_assignment() {
        let d = std::env::temp_dir().join(format!("vpx_loader_media_{}", std::process::id()));
        for s in ["Wheel/pthumbs", "System", "Audio", "Loading", "DMD"] {
            std::fs::create_dir_all(d.join(s)).unwrap();
        }
        for f in [
            "Wheel/pl_Williams.png", "Wheel/pl_Williams.apng", "Wheel/SS - Williams.png", "Wheel/pl_Solid State.png", "Wheel/pthumbs/pl_Bally.png",
            "System/pl_favs.png", "System/goback.png", "System/pup_default.mp4", "Frei.png", "Audio/pl_Williams.mp3", "Audio/_popperblank.mp3",
            "Loading/pl_Williams.mp4", "Loading/bild.png", "DMD/default.png", "DMD/pl_Horror.mp4",
        ] {
            std::fs::write(d.join(f), "").unwrap();
        }
        let all = scan(&d);
        let count = |m| all[&m].len();
        assert_eq!((count(Medium::Wheel), count(Medium::Audio), count(Medium::Loading), count(Medium::ScoreView), count(Medium::Backglass)), (7, 1, 1, 1, 0));
        let get = |m: Medium, a: &str, n: &[&str]| {
            resolve(a, &n.iter().map(|s| s.to_string()).collect::<Vec<_>>(), Some(&d), &all[&m]).map(|p| stored(&p, Some(&d)).replace('\\', "/")).unwrap_or_default()
        };
        // The full path in the tree comes first, moving pictures come before still ones
        assert_eq!(get(Medium::Wheel, "", &["SS › Williams", "Williams"]), "Wheel/SS - Williams.png");
        assert_eq!(get(Medium::Wheel, "", &["EM › Williams", "Williams"]), "Wheel/pl_Williams.apng");
        assert_eq!(get(Medium::Wheel, "", &["Solid States"]), "Wheel/pl_Solid State.png");
        assert_eq!(get(Medium::Wheel, "", &["Back", "goback"]), "System/goback.png");
        assert_eq!(get(Medium::Wheel, "", &["Frei"]), "Frei.png");
        assert_eq!(get(Medium::Audio, "", &["williams"]), "Audio/pl_Williams.mp3");
        // The assignment comes first; if the file is missing, the name counts again; "-" means: nothing
        assert_eq!(get(Medium::Wheel, "Frei.png", &["Williams"]), "Frei.png");
        assert_eq!(get(Medium::Wheel, "weg.png", &["Williams"]), "Wheel/pl_Williams.apng");
        assert_eq!(get(Medium::Wheel, NONE, &["Williams"]), "");
        assert_eq!(get(Medium::Wheel, "", &["Bally", "★"]), "");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn embedded_images_decode() {
        for n in ["back", "all", "favorites", "recent", "mostplayed", "folder", "list"] {
            let i = image::load_from_memory(embedded(&builtin(n)).unwrap()).unwrap();
            assert_eq!((i.width(), i.height()), (512, 512), "{n}");
        }
        assert!(embedded(Path::new("C:/x.png")).is_none());
    }
}
