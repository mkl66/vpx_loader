//! State and flow of the frontend: selection, launch, loading video, jukebox.

use crate::Args;
use crate::audio::{Audio, Sound};
use crate::capture::Capture;
use crate::groups::Group;
use crate::config::{self, Config, Ini, tr};
use crate::details::DetailCache;
use crate::input::{Act, Input};
use crate::launcher::{Phase, Session};
use crate::library::{self, Table};
use crate::media::{Media, Video};
use crate::menu::Menu;
use crate::playlists::{Active, Item, Playlists};
use crate::theme::{self, Kind, Source, Theme, Trigger};
use crate::listmedia::{self, Medium};
use crate::win;
use eframe::egui::{self, Color32, FontData, FontDefinitions, FontFamily};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub const TITLE: &str = "VPX Loader";

/// Extra window for backglass, score view and topper
pub struct Output {
    pub title: String,
    pub media: &'static str,
    pub rect: [i32; 4],
    pub placed: bool,
    /// Clockwise quarter turns of the content
    pub turns: u8,
}

/// Rest of the wheel before the music of the table starts. ffmpeg then takes about 0.1 s more, half a second in all.
const MUSIC_DELAY: Duration = Duration::from_millis(400);

type Scan = (Vec<Table>, HashMap<String, PathBuf>, listmedia::Files);

/// The selection that should survive a rebuild of the list
enum Keep {
    Place(Item),
    Table(PathBuf),
}

pub struct App {
    pub cfg: Config,
    pub dir: PathBuf,
    prefs: PathBuf,
    custom_prefs: bool,
    ini: Ini,
    fixed_window: Option<[i32; 4]>,

    pub tables: Vec<Table>,
    /// Places in the wheel: back, playlists and tables (index into `tables`)
    pub view: Vec<Item>,
    pub sel: usize,
    /// Tables that share a folder, the main table first
    pub groups: Vec<Vec<usize>>,
    /// The open wheel of such a group
    pub group: Option<Group>,
    /// Rest of the wheel movement in cells, runs towards 0
    pub anim: f32,
    pub playlists: Playlists,
    pub loading_index: HashMap<String, PathBuf>,
    /// Remembered position that is not in config.json yet
    unsaved: Option<Instant>,
    /// Media for playlists
    pub media_dir: Option<PathBuf>,
    pub media_files: listmedia::Files,
    wheel_cache: HashMap<String, Option<PathBuf>>,
    /// Stand-in for the display while a playlist is selected in the wheel
    preview: Option<(Item, Table)>,

    pub themes: Vec<(String, PathBuf)>,
    pub theme: Theme,
    theme_aspect: f32,
    pub families: HashSet<String>,
    /// New fonts only apply from the next pass on
    pub fonts_from: u64,

    pub media: Media,
    /// Crossfades per picture area
    pub fades: HashMap<String, crate::view::Fade>,
    pub details: DetailCache,
    /// Logo, flyer and help are shown in full size: number of the picture
    pub extra: Option<usize>,
    audio: Audio,
    input: Input,
    pub session: Option<Session>,
    pub capture: Capture,
    /// The capture key is down, and it has been pressed since the last look
    pub capture_key: (bool, bool),
    /// Result of a recording, shown again after the game
    pub capture_note: Option<String>,
    /// The display during a recording lies in front of the game
    pub capture_float: bool,
    scan_rx: Option<Receiver<Scan>>,
    watch_rx: Option<Receiver<()>>,
    _watcher: Option<notify::RecommendedWatcher>,
    changed: Option<Instant>,

    table_sound: Option<(PathBuf, Option<Sound>)>,
    oneshots: Vec<Sound>,
    last_input: Instant,
    pub sel_since: Instant,
    pub list_since: Option<Instant>,
    pub jukebox: bool,
    jukebox_order: Vec<PathBuf>,
    jukebox_next: Instant,
    last_frame: Instant,

    pub menu: Option<Menu>,
    pub toast: Option<(String, Instant)>,
    pub main_rect: [i32; 4],
    main_placed: bool,
    pub outputs: Vec<Output>,
    /// Black areas behind our windows; see `backdrops_for`
    pub backdrops: Vec<Backdrop>,
    backdrops_checked: Instant,
}

/// A black window over a whole screen, always right behind the windows of the loader
pub struct Backdrop {
    pub title: String,
    pub rect: [i32; 4],
    pub placed: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, args: Args) -> Self {
        let custom_prefs = args.prefs.is_some();
        let prefs = args.prefs.unwrap_or_else(config::default_prefs);
        let mut ini = Ini::load(&prefs.join("VPinballX.ini"));
        let cfg = Config::load(&args.config_dir, &ini);
        let ini_missing = !cfg.vpx_ini.is_empty() && !Path::new(&cfg.vpx_ini).is_file();
        if !cfg.vpx_ini.is_empty() && !ini_missing {
            ini = Ini::load(Path::new(&cfg.vpx_ini));
        }
        config::set_german(cfg.german);
        let playlists = Playlists::load(&args.config_dir, &cfg.last_playlist);

        // Ctrl is a key of the loader and must not zoom the display together with plus
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (main_rect, outputs, backdrops) = windows_from(&ini, args.window);
        let now = Instant::now();
        let themes = theme::discover(&cfg.vpx_exe);
        let (theme, _) = Theme::load(&[], "", 1.0);
        let ffmpeg = config::find_ffmpeg(&cfg.ffmpeg);
        let mut app = Self {
            media: Media::new(ctx, ffmpeg),
            fades: HashMap::new(),
            details: DetailCache::new(),
            extra: None,
            fixed_window: args.window,
            audio: Audio::new(ini.get("Player", "SoundDeviceBG")),
            input: Input::new(&ini),
            dir: args.config_dir,
            prefs,
            custom_prefs,
            ini,
            tables: vec![],
            view: vec![],
            sel: 0,
            groups: vec![],
            group: None,
            anim: 0.0,
            playlists,
            loading_index: HashMap::new(),
            unsaved: None,
            media_dir: None,
            media_files: HashMap::new(),
            wheel_cache: HashMap::new(),
            preview: None,
            themes,
            theme,
            theme_aspect: 0.0,
            families: HashSet::new(),
            fonts_from: 0,
            session: None,
            capture: Capture::Off,
            capture_key: (false, false),
            capture_note: None,
            capture_float: false,
            scan_rx: None,
            watch_rx: None,
            _watcher: None,
            changed: None,
            table_sound: None,
            oneshots: vec![],
            last_input: now,
            sel_since: now,
            list_since: None,
            jukebox: false,
            jukebox_order: vec![],
            jukebox_next: now,
            last_frame: now,
            menu: None,
            toast: None,
            main_rect,
            main_placed: false,
            outputs,
            backdrops,
            backdrops_checked: now,
            cfg,
        };
        app.install_fonts(ctx);
        app.rescan(ctx);
        if ini_missing {
            app.toast(format!("{}: {}", tr("INI-Datei nicht gefunden, es gilt die Standarddatei", "INI file not found, using the default file"), app.cfg.vpx_ini));
        }
        if app.media.ffmpeg.is_none() {
            app.toast(tr(
                "ffmpeg nicht gefunden: keine Videos und kein Ton. Bitte in den Einstellungen auswählen.",
                "ffmpeg not found: no videos or sound. Please select it in the settings.",
            ));
        }
        app
    }

    pub fn default_ini(&self) -> PathBuf {
        self.prefs.join("VPinballX.ini")
    }

    /// The custom INI file, if it exists
    fn custom_ini(&self) -> Option<PathBuf> {
        Some(PathBuf::from(&self.cfg.vpx_ini)).filter(|p| p.is_file())
    }

    /// The INI file in use
    pub fn ini_path(&self) -> PathBuf {
        self.custom_ini().unwrap_or_else(|| self.default_ini())
    }

    /// Switches to another INI file. Empty text: back to the default file.
    pub fn set_ini(&mut self, path: &str) -> Result<(), String> {
        let path = path.trim().trim_matches('"').trim();
        let default = self.default_ini();
        if path.is_empty() || Path::new(path) == default {
            self.cfg.vpx_ini.clear();
        } else {
            let p = std::path::absolute(path).map_err(|e| e.to_string())?;
            if !p.is_file() {
                return Err(format!("{}: {}", tr("Datei nicht gefunden", "File not found"), p.display()));
            }
            self.cfg.vpx_ini = p.to_string_lossy().into();
        }
        self.save_config();
        // Windows, keys and sound device apply at once
        self.ini = Ini::load(&self.ini_path());
        (self.main_rect, self.outputs, self.backdrops) = windows_from(&self.ini, self.fixed_window);
        self.main_placed = false;
        self.input = Input::new(&self.ini);
        self.table_sound = None;
        self.oneshots.clear();
        self.audio = Audio::new(self.ini.get("Player", "SoundDeviceBG"));
        self.toast(tr("INI-Datei übernommen", "INI file applied"));
        Ok(())
    }

    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    /// Remembers the selected table and its list. While the wheel stands on a list, the last table stays remembered,
    /// because Esc first leads upwards before it quits.
    fn remember(&mut self) {
        let Some(Item::Table(i)) = self.place() else { return };
        let Some(t) = self.tables.get(i) else { return };
        let (table, list) = (t.path.to_string_lossy().into_owned(), self.playlists.id(self.playlists.active));
        if self.cfg.last_table != table || self.cfg.last_playlist != list {
            (self.cfg.last_table, self.cfg.last_playlist) = (table, list);
            self.unsaved = Some(Instant::now());
        }
    }

    pub fn save_config(&mut self) {
        self.remember();
        self.unsaved = None;
        if let Err(e) = self.cfg.save(&self.dir) {
            self.toast(format!("config.json: {e}"));
        }
    }

    pub fn save_playlists(&mut self) {
        self.wheel_cache.clear();
        self.preview = None;
        if let Err(e) = self.playlists.save() {
            self.toast(format!("playlists.json: {e}"));
        }
    }

    // ---- Fonts and theme ----

    fn install_fonts(&mut self, ctx: &egui::Context) {
        let mut d = FontDefinitions::default();
        let fallback = fallback_fonts(&d);
        let mut add = |name: &str, path: &Path| {
            let mut list = fallback.clone();
            if let Ok(b) = std::fs::read(path) {
                d.font_data.insert(name.into(), Arc::new(FontData::from_owned(b)));
                list.insert(0, name.into());
            }
            d.families.insert(FontFamily::Name(name.into()), list);
        };
        add("builtin:regular", &win::ui_font(false));
        add("builtin:bold", &win::ui_font(true));
        let mut names: HashSet<String> = ["builtin:regular", "builtin:bold"].map(String::from).into();
        for e in &self.theme.elements {
            let files: Vec<String> = match &e.kind {
                Kind::Text(t) => {
                    let styles = t.h.iter().chain([&t.strong, &t.emphasis]).filter_map(|s| s.file.clone());
                    styles.chain([t.font.file.clone()]).collect()
                }
                Kind::List(f) => vec![f.file.clone()],
                _ => vec![],
            };
            for f in files {
                let path = self.theme.dir.join(&f);
                if !f.is_empty() && !names.contains(&f) && path.is_file() {
                    add(&f, &path);
                    names.insert(f);
                }
            }
        }
        let regular = d.families[&FontFamily::Name("builtin:regular".into())].clone();
        d.families.insert(FontFamily::Proportional, regular);
        self.families = names;
        ctx.set_fonts(d);
        self.fonts_from = ctx.cumulative_pass_nr() + 1;
    }

    pub fn reload_theme(&mut self, ctx: &egui::Context) {
        self.themes = theme::discover(&self.cfg.vpx_exe);
        let (t, err) = Theme::load(&self.themes, &self.cfg.theme, self.theme_aspect.max(0.1));
        self.theme = t;
        if let Some(e) = err {
            self.toast(e);
        }
        self.install_fonts(ctx);
        self.fire(Trigger::Show);
    }

    /// Applies an event to all elements of the theme.
    fn fire(&mut self, t: Trigger) {
        let mut sounds = vec![];
        for e in &mut self.theme.elements {
            if e.stop.contains(&t) {
                e.visible = false;
            }
            if e.start.contains(&t) {
                e.visible = true;
                if let Kind::Media { source: Source::File(p), .. } = &e.kind {
                    if library::is_audio(p) {
                        sounds.push(p.clone());
                    } else {
                        self.media.restart(p);
                    }
                }
            }
        }
        let v = self.volume() * self.cfg.table_audio_volume as f32 / 100.0;
        for p in sounds {
            self.oneshots.extend(self.audio.play(self.media.ffmpeg.as_deref(), &p, false, v));
        }
    }

    /// Volume of the backglass sound of VPX
    fn volume(&self) -> f32 {
        self.ini.num("Player", "MusicVolume", 100.0) as f32 / 100.0
    }

    // ---- Tables ----

    pub fn rescan(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        self.media_dir = listmedia::find_dir(&self.cfg.media_folder, &self.cfg.vpx_exe);
        let (roots, loading, media_dir, ctx) = (self.cfg.table_folders.clone(), self.cfg.loading_folders.clone(), self.media_dir.clone(), ctx.clone());
        let names = self.cfg.media_names.clone();
        std::thread::spawn(move || {
            let _ = tx.send((library::scan(&roots, &names), library::index_loading(&loading, &names), media_dir.map(|d| listmedia::scan(&d)).unwrap_or_default()));
            ctx.request_repaint();
        });
        self.scan_rx = Some(rx);
        self.changed = None;
        self.watch();
    }

    pub fn scanning(&self) -> bool {
        self.scan_rx.is_some()
    }

    fn watch(&mut self) {
        use notify::{RecursiveMode, Watcher};
        let (tx, rx) = channel();
        let handler = move |e: notify::Result<notify::Event>| {
            // VPX keeps writing to cache folders while playing
            if let Ok(e) = e
                && !e.kind.is_access()
                && e.paths.iter().any(|p| !p.components().any(|c| c.as_os_str().eq_ignore_ascii_case("cache")))
            {
                let _ = tx.send(());
            }
        };
        let Ok(mut w) = notify::recommended_watcher(handler) else { return };
        for f in &self.cfg.table_folders {
            let _ = w.watch(Path::new(f), RecursiveMode::Recursive);
        }
        if let Some(d) = &self.media_dir {
            let _ = w.watch(d, RecursiveMode::Recursive);
        }
        self._watcher = Some(w);
        self.watch_rx = Some(rx);
    }

    pub fn selected(&self) -> Option<&Table> {
        match self.item()? {
            Item::Table(i) => self.tables.get(i),
            _ => None,
        }
    }

    /// What is selected: the place in the wheel or the table in the open group
    pub fn item(&self) -> Option<Item> {
        self.in_group().or_else(|| self.place())
    }

    /// The selected place in the main wheel
    pub fn place(&self) -> Option<Item> {
        self.view.get(self.sel).copied()
    }

    pub fn item_name(&self, i: Item) -> String {
        match i {
            Item::Back => tr("Zurück", "Back").into(),
            Item::List(a) => self.playlists.name(a),
            Item::Table(t) => self.tables[t].title.clone(),
        }
    }

    /// What the theme and the extra windows show: the table, or for a playlist its name and its media.
    /// Whatever it lacks comes from the first table
    pub fn shown(&mut self) -> Option<Table> {
        let i = self.item()?;
        if let Item::Table(t) = i {
            return self.tables.get(t).cloned();
        }
        if self.preview.as_ref().is_none_or(|p| p.0 != i) {
            let list = if let Item::List(a) = i { a } else { self.playlists.active };
            let tables = self.playlists.deep(list, &self.tables, &self.cfg);
            let mut t = Table { title: self.item_name(i), ..Default::default() };
            t.description = match i {
                Item::Back => format!("**{}:** {}", tr("Zu", "To"), self.playlists.name(self.playlists.up(self.playlists.active))),
                _ => {
                    let lists = match list {
                        Active::User(id) => self.playlists.children(Some(id)).len(),
                        Active::Root => self.playlists.children(None).len(),
                        _ => 0,
                    };
                    let n = format!("**{}:** {}", tr("Tische", "Tables"), tables.len());
                    if lists > 0 { format!("{n}\n**{}:** {lists}", tr("Unterlisten", "Sublists")) } else { n }
                }
            };
            if let Some(first) = tables.iter().map(|i| &self.tables[*i]).find(|t| t.media("playfield").or(t.media("backglass")).is_some()) {
                t.media = first.media.clone();
                t.media.retain(|k, _| !matches!(k.as_str(), "wheel" | "logo" | "loading") && !k.starts_with("audio"));
            }
            for m in listmedia::ALL.into_iter().filter(|m| m.on_screen() || *m == Medium::Audio) {
                let set = self.playlists.media(i, m);
                if let Some(p) = self.find_media(i, m, set) {
                    t.media.insert(m.id().to_lowercase(), p);
                } else if set == listmedia::NONE {
                    t.media.remove(&m.id().to_lowercase());
                }
            }
            self.preview = Some((i, t));
        }
        self.preview.as_ref().map(|p| p.1.clone())
    }

    /// Own wheel of a playlist or of the back place
    pub fn own_wheel(&mut self, i: Item) -> Option<PathBuf> {
        let key = if let Item::List(a) = i { self.playlists.id(a) } else { "Back".into() };
        if let Some(p) = self.wheel_cache.get(&key) {
            return p.clone();
        }
        let p = self.find_media(i, Medium::Wheel, self.playlists.media(i, Medium::Wheel));
        self.wheel_cache.insert(key, p.clone());
        p
    }

    /// Looks for a medium with the given assignment; empty: by name
    pub fn find_media(&self, i: Item, m: Medium, assigned: &str) -> Option<PathBuf> {
        let files = self.media_files.get(&m).map_or(&[][..], |v| v);
        listmedia::resolve(assigned, &self.playlists.media_names(i), self.media_dir.as_deref(), files)
    }

    pub fn builtin_wheel(&self, i: Item) -> PathBuf {
        listmedia::builtin(match i {
            Item::List(Active::All) => "all",
            Item::List(Active::Root) => "folder",
            Item::List(Active::Favorites) => "favorites",
            Item::List(Active::Recent) => "recent",
            Item::List(Active::MostPlayed) => "mostplayed",
            Item::List(Active::User(id)) if !self.playlists.children(Some(id)).is_empty() => "folder",
            Item::List(_) => "list",
            _ => "back",
        })
    }

    fn keep(&self) -> Keep {
        match self.place() {
            // Before the first scan there is only the table of the last session
            Some(i) if !self.tables.is_empty() => match i {
                Item::Table(t) => Keep::Table(self.tables[t].path.clone()),
                i => Keep::Place(i),
            },
            _ => Keep::Table(PathBuf::from(&self.cfg.last_table)),
        }
    }

    /// Rebuilds the shown list and keeps the selected table if it is still there.
    pub fn refresh_view(&mut self) {
        let keep = self.keep();
        self.refresh_to(&keep);
    }

    fn refresh_to(&mut self, keep: &Keep) {
        self.view = self.playlists.items(self.playlists.active, &self.tables, &self.cfg);
        self.groups = crate::groups::groups(&self.tables, &self.cfg);
        self.preview = None;
        let pos = self.view.iter().position(|i| match (keep, i) {
            (Keep::Table(p), Item::Table(t)) => self.tables[*t].path == *p,
            (Keep::Place(k), i) => k == i,
            _ => false,
        });
        // A table that is not in the list itself may belong to a group
        let pos = pos.or_else(|| {
            let Keep::Table(p) = keep else { return None };
            self.view.iter().position(|i| self.members(*i).iter().any(|t| self.tables[*t].path == *p))
        });
        if pos.is_none() || pos != Some(self.sel) {
            self.sel_since = Instant::now();
        }
        // Without a match, rather go to the first content than to "Back"
        let first = (self.view.first() == Some(&Item::Back)) as usize;
        self.sel = pos.unwrap_or(self.sel.max(first).min(self.view.len().saturating_sub(1)));
        self.refresh_group();
    }

    /// After files have changed: drops outdated pictures, also those still shown
    pub fn forget_media(&mut self) {
        if self.media.forget() {
            self.fades.clear();
        }
    }

    /// Reads a table again, for example after playing or after a change of the .info.
    pub fn reload_table(&mut self, path: &Path) {
        let keep = self.keep();
        if let Some(t) = self.tables.iter_mut().find(|t| t.path == path) {
            *t = Table::load(path, &t.root(), &self.cfg.media_names);
        }
        self.refresh_to(&keep);
    }

    pub fn set_list(&mut self, a: Active) {
        // If the previous table is missing in the new list, the list starts from the beginning
        let keep = self.keep();
        self.show_list(a, &keep);
    }

    /// Enters a playlist from the wheel. "All tables" starts at the table selected last.
    fn open_list(&mut self, a: Active) {
        let last = if a == Active::All { PathBuf::from(&self.cfg.last_table) } else { PathBuf::new() };
        self.show_list(a, &Keep::Table(last));
        let i = Item::List(a);
        if let Some(p) = self.find_media(i, Medium::AudioLaunch, self.playlists.media(i, Medium::AudioLaunch)).filter(|_| self.cfg.launch_audio) {
            let v = self.volume() * self.cfg.table_audio_volume as f32 / 100.0;
            self.oneshots.extend(self.audio.play(self.media.ffmpeg.as_deref(), &p, false, v));
        }
    }

    /// One level up; the list just left is then selected.
    pub fn go_up(&mut self) {
        let from = self.playlists.active;
        self.show_list(self.playlists.up(from), &Keep::Place(Item::List(from)));
    }

    /// Enter in the wheel: start the table, open its group, enter the playlist or go back
    pub fn enter(&mut self) {
        match self.item() {
            Some(Item::Table(_)) if self.open_group() => {}
            Some(Item::Back) => self.go_up(),
            Some(Item::List(a)) => self.open_list(a),
            _ => self.play(),
        }
    }

    pub fn open_menu(&mut self) {
        self.menu = Some(match self.item() {
            Some(Item::List(Active::User(id))) => Menu::edit_list(self, id),
            Some(i @ (Item::List(_) | Item::Back)) => Menu::media(i),
            _ => Menu::table(),
        });
    }

    fn show_list(&mut self, a: Active, keep: &Keep) {
        self.playlists.active = a;
        self.group = None;
        self.sel = 0;
        self.refresh_to(keep);
        self.anim = 0.0;
        self.list_since = Some(Instant::now());
        self.save_config();
    }

    pub fn step_list(&mut self, dir: i32) {
        self.playlists.step(dir);
        let a = self.playlists.active;
        self.set_list(a);
    }

    pub fn nav(&mut self, d: i32) {
        // An open group moves instead of the main wheel
        let (sel, n) = match &mut self.group {
            Some(g) => (&mut g.sel, g.paths.len()),
            None => (&mut self.sel, self.view.len()),
        };
        if n < 2 {
            return;
        }
        *sel = (*sel as i32 + d).rem_euclid(n as i32) as usize;
        self.anim = (self.anim + d as f32).clamp(-6.0, 6.0);
        self.sel_since = Instant::now();
        self.fire(if d < 0 { Trigger::NavLeft } else { Trigger::NavRight });
    }

    /// Jumps to the next group (letter, year, manufacturer …); backwards to its beginning.
    fn nav_group(&mut self, d: i32) {
        let n = self.view.len() as i32;
        if n < 2 {
            return;
        }
        let sort = self.playlists.jump_sort(&self.cfg);
        // Back and sublists form one group together
        let g = |i: i32| match self.view[i.rem_euclid(n) as usize] {
            Item::Table(t) => Some(library::group(&self.tables[t], sort, self.cfg.ignore_articles)),
            _ => None,
        };
        let mut i = self.sel as i32;
        let here = g(i);
        let mut left = n;
        while left > 0 && g(i) == here {
            i += d;
            left -= 1;
        }
        if d < 0 {
            let target = g(i);
            while left > 0 && g(i - 1) == target {
                i -= 1;
                left -= 1;
            }
        }
        self.sel = i.rem_euclid(n) as usize;
        self.anim = d as f32 * 3.0;
        self.sel_since = Instant::now();
        self.fire(if d < 0 { Trigger::CatLeft } else { Trigger::CatRight });
    }

    pub fn toggle_favorite(&mut self) {
        let Some(Item::Table(i)) = self.item() else { return };
        let t = &mut self.tables[i];
        let on = !t.favorite;
        let r = t.write_field("User", "Favorite", serde_json::json!(on as i32));
        let (path, title) = (t.path.clone(), t.title.clone());
        match r {
            Ok(()) => self.toast(format!("{title}: {}", if on { tr("Favorit", "favorite") } else { tr("kein Favorit mehr", "no longer a favorite") })),
            Err(e) => self.toast(format!(".info: {e}")),
        }
        self.reload_table(&path);
    }

    // ---- Launching VPX ----

    fn own_windows(&self) -> Vec<win::Win> {
        self.outputs.iter().map(|o| o.title.as_str()).chain([TITLE]).filter_map(win::own_window).collect()
    }

    fn start(&mut self, command: Option<&str>, table: Option<PathBuf>) -> bool {
        let exe = PathBuf::from(&self.cfg.vpx_exe);
        if !exe.is_file() {
            self.toast(tr("VPinballX nicht gefunden. Bitte in den Einstellungen auswählen.", "VPinballX not found. Please select it in the settings."));
            return false;
        }
        if let Some(t) = &table
            && !t.exists()
        {
            self.toast(format!("{}: {}", tr("Tisch nicht gefunden", "Table not found"), t.display()));
            return false;
        }
        if let Some(p) = &table
            && let Some(t) = self.tables.iter_mut().find(|t| t.path == *p)
            && let Err(e) = t.claim_info()
        {
            self.toast(format!(".info: {e}"));
        }
        self.menu = None;
        self.jukebox = false;
        self.table_sound = None;
        self.oneshots.clear();
        self.save_config();
        match Session::start(&exe, command, table.as_deref(), &self.prefs, self.custom_prefs, self.custom_ini().as_deref()) {
            Ok(s) => {
                self.session = Some(s);
                true
            }
            Err(e) => {
                self.toast(e);
                false
            }
        }
    }

    /// Loading video: the one of the table, then of the playlist or one above it, then extra folders and the fallback video
    fn loading_video(&self, t: &Table) -> Option<PathBuf> {
        if t.media("loading").is_none_or(|p| !p.is_file()) {
            let mut a = self.playlists.active;
            while a != Active::Home {
                let set = self.playlists.media(Item::List(a), Medium::Loading);
                if let Some(p) = self.find_media(Item::List(a), Medium::Loading, set) {
                    return Some(p);
                }
                a = self.playlists.up(a);
            }
        }
        library::loading_video(t, &self.loading_index, &self.cfg.loading_fallback)
    }

    pub fn play(&mut self) {
        let Some(t) = self.selected().cloned() else { return };
        // Open the video before VPX so that it appears without delay
        let path = if self.cfg.loading_video { self.loading_video(&t) } else { None };
        let dim = self.main_rect[2].max(self.main_rect[3]) as u32;
        let video = path.as_deref().zip(self.media.ffmpeg.as_deref()).map(|(p, ff)| Video::open(ff, p, dim, 60, true));
        if !self.start(Some("-Play"), Some(t.path.clone())) {
            return;
        }
        if video.is_some() {
            for h in self.own_windows() {
                win::set_topmost(h, true);
            }
        }
        if let Some(s) = &mut self.session {
            s.video = video;
            s.video_path = path;
        }
    }

    /// Opens VPX without a table (its own frontend with all settings) or a table in the editor.
    pub fn open_vpx(&mut self, command: Option<&str>, table: Option<PathBuf>) {
        if self.start(command, table)
            && let Some(s) = &mut self.session
        {
            s.phase = Phase::Playing;
        }
    }

    fn launch_sound(&mut self, path: &Path) {
        if !self.cfg.launch_audio {
            return;
        }
        let p = self.tables.iter().find(|t| t.path == path).and_then(|t| t.media("audiolaunch").cloned());
        if let Some(p) = p {
            let v = self.volume() * self.cfg.table_audio_volume as f32 / 100.0;
            self.oneshots.extend(self.audio.play(self.media.ffmpeg.as_deref(), &p, false, v));
        }
    }

    fn tick_session(&mut self, acts: &[Act]) {
        let Some(mut s) = self.session.take() else { return };
        match s.child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => return self.session_ended(s, status.code()),
            Err(_) => return self.session_ended(s, None),
        }
        if s.handed_over.is_some_and(|t| t.elapsed() > Duration::from_millis(1500)) {
            s.video = None;
            s.handed_over = None;
        }
        if s.phase == Phase::Loading {
            // VPX often grabs the keyboard while loading, but the video still lies in front of it
            let vpx_front = win::is_foreground(s.child.id());
            if vpx_front
                && s.video.is_some()
                && let Some(h) = win::own_window(TITLE)
            {
                win::keep_in_front(h);
            }
            let down = |k: &[i32]| (vpx_front || win::we_are_foreground()) && k.iter().any(|k| win::key_down(*k));
            let skip = [0x0D, 0x20, 0x31];
            let skipped = s.keys_released && s.log.ready && (down(&skip) || acts.iter().any(|a| matches!(a, Act::Play | Act::Menu)));
            s.keys_released |= !down(&skip) && !down(&[0x1B]);
            // A table that has finished loading handles Esc itself
            if acts.contains(&Act::Back) || (vpx_front && !s.log.ready && s.keys_released && down(&[0x1B])) {
                s.aborted = true;
                let _ = s.child.kill();
            }
            if !s.sound_decided {
                let info = s.video.as_ref().map(Video::info);
                match info {
                    // Not known yet whether the video has sound
                    Some(None) => {}
                    Some(Some(i)) if i.has_audio && self.cfg.loading_sound => {
                        s.sound_decided = true;
                        let v = self.volume() * self.cfg.loading_volume as f32 / 100.0;
                        s.sound = s.video_path.as_deref().and_then(|p| self.audio.play(self.media.ffmpeg.as_deref(), p, true, v));
                    }
                    _ => {
                        s.sound_decided = true;
                        if let Some(p) = s.table.clone() {
                            self.launch_sound(&p);
                        }
                    }
                }
            }
            let min = if s.video.is_some() && !skipped { self.cfg.loading_min_secs } else { 0 };
            if !s.aborted && s.loaded(Duration::from_secs(min as u64)) {
                s.phase = Phase::Playing;
                // Should VPX take a moment to show itself, the loading video is seen behind it rather than black
                s.handed_over = Some(Instant::now());
                s.sound = None;
                self.hand_over(s.child.id());
            }
        }
        self.session = Some(s);
    }

    /// The loading video is over: VPX to the front, our own windows behind it.
    fn hand_over(&mut self, pid: u32) {
        let vpx = win::windows_of(pid);
        for h in self.own_windows() {
            win::set_topmost(h, false);
            if let Some((v, _)) = vpx.last() {
                win::place_behind(h, *v);
            }
        }
        for (h, _) in vpx.iter().rev() {
            win::raise(*h);
        }
        let main = self.main_rect;
        let target = vpx.iter().find(|w| w.1 == win::DIALOG).or_else(|| vpx.iter().max_by_key(|w| win::overlap_percent(w.0, main)));
        if let Some((h, _)) = target {
            win::focus(*h);
        }
        self.media.stop_videos();
    }

    fn session_ended(&mut self, s: Session, code: Option<i32>) {
        let own = self.own_windows();
        for h in &own {
            win::set_topmost(*h, false);
            win::raise(*h);
        }
        if let Some(h) = win::own_window(TITLE) {
            win::focus(h);
        }
        if s.aborted {
            self.toast(tr("Start abgebrochen", "Launch cancelled"));
        } else if s.phase == Phase::Loading {
            let c = code.map_or("?".into(), |c| c.to_string());
            self.toast(format!("{} ({c})", tr("VPX wurde beendet, bevor der Tisch geladen war", "VPX quit before the table was loaded")));
        }
        if let Some(n) = self.capture_note.take() {
            self.toast(n);
        }
        self.oneshots.clear();
        self.last_input = Instant::now();
        self.sel_since = Instant::now();
        self.close_group();
        if let Some(p) = s.table {
            self.reload_table(&p);
        }
        self.changed = Some(Instant::now());
    }

    // ---- Input ----

    fn handle(&mut self, ctx: &egui::Context, a: Act) {
        if self.extra.is_some() {
            return self.extra_input(a);
        }
        if self.menu.is_some() {
            return self.menu_input(ctx, a);
        }
        if self.group_input(a) {
            return;
        }
        let vertical = self.theme.elements.iter().any(|e| matches!(&e.kind, Kind::Wheel(w) if w.vertical) || matches!(e.kind, Kind::List(_)));
        match a {
            Act::Prev => self.nav(-1),
            Act::Next => self.nav(1),
            // Across the direction of the wheel, the arrow keys change the playlist
            Act::Left if vertical => self.step_list(-1),
            Act::Right if vertical => self.step_list(1),
            Act::Left => self.nav(-1),
            Act::Right => self.nav(1),
            Act::Up if vertical => self.nav(-1),
            Act::Down if vertical => self.nav(1),
            Act::Up | Act::ListPrev => self.step_list(-1),
            Act::Down | Act::ListNext => self.step_list(1),
            Act::GroupPrev => self.nav_group(-1),
            Act::GroupNext => self.nav_group(1),
            Act::Play => self.enter(),
            Act::Menu => self.open_menu(),
            Act::Lists => self.menu = Some(Menu::playlists(self, self.playlists.active)),
            Act::Favorite => self.toggle_favorite(),
            Act::Extras => self.open_extras(),
            Act::Back if self.playlists.active != Active::Home => self.go_up(),
            Act::Back => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            // Only in the menu
            Act::Tree(_) => {}
        }
    }

    fn tick_jukebox(&mut self, active_input: bool) {
        if active_input {
            self.last_input = Instant::now();
            if self.jukebox {
                self.jukebox = false;
                self.save_config();
            }
            return;
        }
        if self.session.is_some() || self.menu.is_some() || self.extra.is_some() || self.cfg.jukebox_delay == 0 {
            self.last_input = Instant::now();
            return;
        }
        let due = if self.jukebox {
            self.jukebox_next <= Instant::now()
        } else {
            self.last_input.elapsed() >= Duration::from_secs(self.cfg.jukebox_delay as u64)
        };
        if !due {
            return;
        }
        let with_media = |t: &Table| ["playfield", "backglass", "gamehelp"].iter().any(|m| t.media.contains_key(*m));
        let shown: Vec<PathBuf> =
            self.view.iter().filter_map(|i| if let Item::Table(t) = i { Some(&self.tables[*t]) } else { None }).filter(|t| with_media(t)).map(|t| t.path.clone()).collect();
        self.close_group();
        if shown.len() < 2 {
            self.jukebox = false;
            self.last_input = Instant::now();
            return;
        }
        let current: HashSet<PathBuf> = shown.iter().cloned().collect();
        if self.jukebox_order.len() != current.len() || self.jukebox_order.iter().any(|p| !current.contains(p)) {
            self.jukebox_order = shown;
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
            shuffle(&mut self.jukebox_order, seed);
        }
        let now_at = self.selected().map(|t| t.path.clone()).unwrap_or_default();
        let i = self.jukebox_order.iter().position(|p| *p == now_at).map_or(0, |i| (i + 1) % self.jukebox_order.len());
        if let Some(s) = self.view.iter().position(|t| matches!(t, Item::Table(t) if self.tables[*t].path == self.jukebox_order[i])) {
            self.sel = s;
            self.anim = 0.0;
            self.sel_since = Instant::now();
        }
        self.jukebox = true;
        self.jukebox_next = Instant::now() + Duration::from_secs(self.cfg.jukebox_period.max(1) as u64);
    }

    fn tick_table_audio(&mut self) {
        let quiet = self.menu.is_some() || self.session.is_some() || !self.cfg.table_audio;
        // In the media selection, the marked music can be heard
        let want = match self.menu_audio() {
            Some(p) => Some(p),
            None if quiet => None,
            None => self.shown().and_then(|t| t.media("audio").cloned()),
        };
        if self.table_sound.as_ref().map(|s| &s.0) != want.as_ref() {
            self.table_sound = None;
            if let Some(p) = want.filter(|_| self.sel_since.elapsed().min(self.menu.as_ref().map_or(Duration::MAX, |m| m.moved.elapsed())) > MUSIC_DELAY) {
                let v = self.volume() * self.cfg.table_audio_volume as f32 / 100.0;
                let s = self.audio.play(self.media.ffmpeg.as_deref(), &p, true, v);
                self.table_sound = Some((p, s));
            }
        }
        self.oneshots.retain(|s| !s.finished());
    }

    fn place_windows(&mut self) {
        if !self.main_placed
            && let Some(h) = win::own_window(TITLE)
        {
            self.main_placed = win::place(h, self.main_rect);
            if self.main_placed {
                win::focus(h);
            }
        }
        for o in self.outputs.iter_mut().filter(|o| !o.placed) {
            if let Some(h) = win::own_window(&o.title) {
                o.placed = win::place(h, o.rect);
                if o.placed {
                    win::raise(h);
                }
            }
        }
        // A new window lies in front of all others: put a backdrop back at once
        let mut new = false;
        for b in self.backdrops.iter_mut().filter(|b| !b.placed) {
            if let Some(h) = win::own_window(&b.title) {
                win::no_activate(h);
                b.placed = win::place_plain(h, b.rect);
                new = true;
            }
        }
        if new || self.backdrops_checked.elapsed() > Duration::from_millis(250) {
            self.backdrops_checked = Instant::now();
            self.sink_backdrops();
        }
    }

    /// Puts the backdrops behind our lowest window if one of them has come in front of it (a click, a newly opened window).
    /// Not while our windows lie in front of all others for the loading video: the backdrop would cover VPX afterwards.
    fn sink_backdrops(&self) {
        let own = self.own_windows();
        let Some(&lowest) = win::z_order(&own).last() else { return };
        if win::is_topmost(lowest) {
            return;
        }
        for b in &self.backdrops {
            let Some(h) = win::own_window(&b.title) else { continue };
            if win::z_order(&[own.as_slice(), &[h]].concat()).last() != Some(&h) {
                win::place_behind(h, lowest);
            }
            // A click on the black area gives it the keyboard; it belongs to the main window
            if win::is_front(h)
                && let Some(m) = win::own_window(TITLE)
            {
                win::focus(m);
            }
        }
    }

    /// Clockwise quarter turns of the playfield screen, as VPX shows its own interface there
    pub fn turns(&self) -> u8 {
        crate::rotate::playfield_turns(&self.ini, [self.main_rect[2], self.main_rect[3]])
    }

    pub fn any_key_down(&self) -> bool {
        self.input.any_down() || win::key_down(self.cfg.capture_key)
    }

    pub fn discard_input(&mut self) {
        self.input.reset();
    }
}

/// Position of the main window, the extra windows and the backdrops according to the INI
fn windows_from(ini: &Ini, fixed: Option<[i32; 4]>) -> ([i32; 4], Vec<Output>, Vec<Backdrop>) {
    let (mw, mh) = win::monitor_size(0, 0);
    let main = fixed.or_else(|| ini.window("Player", "Playfield")).unwrap_or([0, 0, mw, mh]);
    let mut outputs = vec![];
    // Only in cabinet mode do windows of their own show the media of the other screens
    if ini.num("Player", "BGSet", 0.0) == 1.0 && fixed.is_none() {
        for name in ["Backglass", "ScoreView", "Topper"] {
            if ini.num(name, &format!("{name}Output"), 0.0) == 1.0
                && let Some(rect) = ini.window(name, name)
            {
                outputs.push(Output { title: format!("{TITLE} {name}"), media: name, rect, placed: false, turns: crate::rotate::output_turns(ini, name) });
            }
        }
    }
    let backdrops = if ini.num("Player", "BGSet", 0.0) == 1.0 && fixed.is_none() { backdrops_for(main, &outputs) } else { vec![] };
    (main, outputs, backdrops)
}

/// On a cabinet, the screens of our windows are black around them instead of showing the desktop.
/// One backdrop per screen that holds one of our windows, unless that window fills the screen anyway.
fn backdrops_for(main: [i32; 4], outputs: &[Output]) -> Vec<Backdrop> {
    let windows: Vec<[i32; 4]> = std::iter::once(main).chain(outputs.iter().map(|o| o.rect)).collect();
    let mut screens: Vec<[i32; 4]> = vec![];
    for [x, y, w, h] in &windows {
        let m = win::monitor_rect(x + w / 2, y + h / 2);
        if !screens.contains(&m) && !windows.contains(&m) {
            screens.push(m);
        }
    }
    screens.into_iter().enumerate().map(|(i, rect)| Backdrop { title: format!("{TITLE} Background {}", i + 1), rect, placed: false }).collect()
}

/// Fonts for characters that the system or theme font lacks
fn fallback_fonts(d: &FontDefinitions) -> Vec<String> {
    let mut v = d.families[&FontFamily::Proportional].clone();
    // The monospace fonts that come with egui also contain arrows
    v.extend(d.families[&FontFamily::Monospace].iter().filter(|f| !d.families[&FontFamily::Proportional].contains(f)).cloned());
    v
}

/// Fisher-Yates with xorshift
fn shuffle<T>(v: &mut [T], seed: u64) {
    let mut s = seed | 1;
    for i in (1..v.len()).rev() {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        v.swap(i, (s % (i as u64 + 1)) as usize);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.place_windows();
        if let Some((t, l, w)) = self.scan_rx.as_ref().and_then(|r| r.try_recv().ok()) {
            self.scan_rx = None;
            let keep = self.keep();
            let start = self.tables.is_empty();
            self.tables = t;
            self.media_files = w;
            self.wheel_cache.clear();
            self.loading_index = l;
            self.forget_media();
            self.details.refresh();
            self.refresh_to(&keep);
            // If the last table is no longer in its list, continue at it in "All tables"
            if start
                && let Keep::Table(p) = &keep
                && self.selected().is_none_or(|t| t.path != *p)
                && self.playlists.view(Active::All, &self.tables, &self.cfg).iter().any(|i| self.tables[*i].path == *p)
            {
                self.playlists.active = Active::All;
                self.refresh_to(&keep);
            }
        }
        self.remember();
        // The position should be right even without a clean exit
        if !self.jukebox && self.unsaved.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) {
            self.save_config();
        }
        if self.watch_rx.as_ref().is_some_and(|r| r.try_iter().count() > 0) {
            self.changed = Some(Instant::now());
        }
        if self.session.is_none() && self.scan_rx.is_none() && self.changed.is_some_and(|c| c.elapsed() > Duration::from_secs(2)) {
            self.rescan(ctx);
        }

        let typing = self.menu.as_ref().is_some_and(|m| m.prompt.is_some());
        let acts = if typing { vec![] } else { self.input.poll() };
        let mouse = ctx.input(|i| i.pointer.any_down() || i.raw_scroll_delta.y != 0.0);
        let was_jukebox = self.jukebox;
        self.tick_jukebox(!acts.is_empty() || mouse || typing);
        self.tick_session(&acts);
        self.watch_capture_key();
        self.tick_capture(&acts);
        if self.session.is_none() && !was_jukebox {
            for a in acts {
                self.handle(ctx, a);
            }
        }

        let dt = self.last_frame.elapsed().as_secs_f32().min(0.1);
        self.last_frame = Instant::now();
        self.anim *= (-dt * 11.0).exp();
        if self.anim.abs() < 0.002 {
            self.anim = 0.0;
        }
        self.tick_table_audio();

        let size = ctx.content_rect().size();
        let aspect = size.x / size.y.max(1.0);
        if self.main_placed && (aspect / self.theme_aspect.max(0.001)).ln().abs() > 0.01 {
            self.theme_aspect = aspect;
            self.reload_theme(ctx);
        }
        self.draw(ctx, was_jukebox || !self.main_placed);
        crate::rotate::shapes(ctx, ctx.content_rect(), self.turns());
        self.media.end_frame(ctx);

        let playing = self.session.as_ref().is_some_and(|s| s.phase == Phase::Playing) && !self.capture_popup();
        // The frontend should cost nothing during the game
        // Otherwise draw in step with the monitor, so that every video frame stays equally long. Without that beat (screen off)
        // the pause slows things down, because several windows trigger each other into drawing without limit.
        if playing || !win::wait_for_refresh() || self.last_frame.elapsed() < Duration::from_millis(2) {
            let pause = Duration::from_millis(if playing { 150 } else { 8 });
            while self.last_frame.elapsed() < pause && !self.watch_capture_key() {
                std::thread::sleep(pause.saturating_sub(self.last_frame.elapsed()).min(Duration::from_millis(10)));
            }
        }
        ctx.request_repaint();
    }

    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        // Only the playfield window lies on the turned screen; the other windows turn their pictures themselves
        if raw.viewport_id == egui::ViewportId::ROOT {
            crate::rotate::input(raw, self.turns());
        }
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        Color32::BLACK.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.finish_capture();
        self.save_config();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn symbols_without_system_font() {
        use super::*;
        // Many Linux fonts lack the arrows, so the fallback fonts alone have to cover every symbol of the interface
        let mut d = FontDefinitions::default();
        let list = fallback_fonts(&d);
        d.families.insert(FontFamily::Proportional, list);
        let ctx = egui::Context::default();
        ctx.set_fonts(d);
        let _ = ctx.run(Default::default(), |_| {});
        let missing: String = "←→↑↓★☆●✔♫…–‹›·äöüß".chars().filter(|c| !ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(16.0), *c))).collect();
        assert_eq!(missing, "");
    }

    #[test]
    fn shuffle_keeps_everything() {
        let mut v: Vec<u32> = (0..50).collect();
        super::shuffle(&mut v, 12345);
        assert_ne!(v, (0..50).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..50).collect::<Vec<_>>());
    }
}
