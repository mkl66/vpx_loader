//! Menu, operated with keyboard, gamepad and mouse.

use crate::app::App;
use crate::config::{self, Filter, Fit, Sort, TableType, tr};
use crate::details::{format_date, iso_date};
use crate::input::{Act, Tree};
use crate::capture::{KEYS, key_name};
use crate::library::{self, loading_video};
use crate::listmedia::{self, Medium};
use crate::playlists::{FIXED, Active, Item};
use crate::media::{draw_rotated, fit_size};
use crate::view::{ACCENT, font};
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Sense, Stroke, pos2, vec2};
use serde_json::json;
use std::env::consts::EXE_SUFFIX;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Table,
    Playlists,
    Navigation,
    Loading,
    Settings,
    Quit,
    // Subpages
    AddTo,
    EditList(u32),
    /// Automatic lists and back, to assign their media
    NavMedia,
    /// All media of a playlist
    ItemMedia(Item),
    PickMedia(Item, Medium),
    Info,
    Media,
}

const TABS: [Page; 6] = [Page::Table, Page::Playlists, Page::Navigation, Page::Loading, Page::Settings, Page::Quit];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Opt {
    Filter,
    FilterValue,
    Sort,
    Ascending,
    Articles,
    Theme,
    PlayfieldFit,
    LoadOn,
    LoadSound,
    LoadVolume,
    LoadFit,
    LoadProgress,
    LoadMin,
    JukeDelay,
    JukePeriod,
    JukeHide,
    Audio,
    AudioVolume,
    LaunchAudio,
    Language,
    CaptureKey,
    Rating,
    Group,
    MainTable,
    ListSorted(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Folder {
    Tables,
    Loading,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    None,
    Play,
    Favorite,
    Edit,
    Rescan,
    Quit,
    Open(Page),
    Set(Opt),
    Show(Active),
    NewList { add_table: bool, parent: Option<u32> },
    ToggleIn(u32),
    Rename(u32),
    DeleteList(u32),
    /// Empty text: automatically by name
    SetMedia(Item, Medium, String),
    BrowseMedia(Item, Medium),
    PickMediaFolder,
    DefaultMediaFolder,
    /// Table of a playlist: left/right moves it, Enter removes it
    Entry(u32, String),
    EditInfo(&'static str, &'static str),
    DeleteMedia(PathBuf),
    Extras,
    PickVpx,
    PickIni,
    DefaultIni,
    PickFfmpeg,
    PickFallback,
    ClearFallback,
    AddFolder(Folder),
    RemoveFolder(Folder, usize),
}

pub struct Row {
    label: String,
    value: String,
    cmd: Cmd,
    /// Has to be confirmed twice
    danger: bool,
}

fn row(label: impl Into<String>, value: impl Into<String>, cmd: Cmd) -> Row {
    Row { label: label.into(), value: value.into(), cmd, danger: false }
}

impl Row {
    fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    fn adjustable(&self) -> bool {
        matches!(self.cmd, Cmd::Set(_) | Cmd::Entry(..))
    }
}

pub enum Target {
    NewList { add: Option<String>, parent: Option<u32> },
    Rename(u32),
    Info(&'static str, &'static str),
}

pub struct Prompt {
    title: String,
    text: String,
    target: Target,
    /// Only true once the key that opened the input has been released.
    /// Otherwise it would confirm at once or overwrite the suggestion.
    armed: bool,
}

pub struct Menu {
    stack: Vec<(Page, usize)>,
    /// Row waiting for the second confirmation
    armed: Option<usize>,
    pub prompt: Option<Prompt>,
    /// Last movement of the marker
    pub moved: Instant,
    /// First visible row after a click. Without it, the list would scroll away under the mouse when marking,
    /// and the second click of a double click would hit another row.
    hold: Option<usize>,
    /// The tab bar is marked instead of a row
    on_tabs: bool,
}

impl Menu {
    fn at(page: Page, sel: usize) -> Self {
        Self { stack: vec![(page, sel)], armed: None, prompt: None, moved: Instant::now(), hold: None, on_tabs: false }
    }
    pub fn table() -> Self {
        Self::at(Page::Table, 0)
    }
    /// Opens the playlist selection at the given list.
    pub fn playlists(app: &App, at: Active) -> Self {
        let i = app.playlists.all().iter().position(|a| *a == at).unwrap_or(0);
        Self::at(Page::Playlists, i)
    }
    pub fn edit_list(app: &App, id: u32) -> Self {
        let mut m = Self::playlists(app, Active::User(id));
        m.stack.push((Page::EditList(id), 0));
        m
    }
    pub fn media(i: Item) -> Self {
        Self::below(Page::ItemMedia(i))
    }
    /// A subpage of the playlists
    fn below(p: Page) -> Self {
        let mut m = Self::at(Page::Playlists, 0);
        m.stack.push((p, 0));
        m
    }
    fn page(&self) -> Page {
        self.stack.last().map_or(Page::Table, |p| p.0)
    }
}

fn on_off(b: bool) -> &'static str {
    if b { tr("an", "on") } else { tr("aus", "off") }
}

fn page_name(p: Page) -> &'static str {
    match p {
        Page::Table => tr("Tisch", "Table"),
        Page::Playlists => "Playlists",
        Page::Navigation => tr("Ansicht", "View"),
        Page::Loading => tr("Ladevideo", "Loading"),
        Page::Settings => tr("Optionen", "Options"),
        Page::Quit => tr("Ende", "Quit"),
        Page::AddTo => tr("Zu Playlist hinzufügen", "Add to playlist"),
        Page::EditList(_) => tr("Medien und Tische", "Media and tables"),
        Page::NavMedia => tr("Medien der Navigation", "Navigation media"),
        Page::ItemMedia(_) => tr("Medien", "Media"),
        Page::PickMedia(_, m) => m.label(),
        Page::Info => tr("Tabellen-Info", "Table info"),
        Page::Media => tr("Medien verwalten", "Manage media"),
    }
}

fn sort_name(s: Sort) -> &'static str {
    match s {
        Sort::Title => tr("Titel", "Title"),
        Sort::Year => tr("Jahr", "Year"),
        Sort::Manufacturer => tr("Hersteller", "Manufacturer"),
        Sort::LastPlayed => tr("Zuletzt gespielt", "Last played"),
        Sort::PlayCount => tr("Anzahl Spiele", "Play count"),
    }
}

fn indent(depth: usize) -> String {
    "      ".repeat(depth)
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into()
}

fn fit_name(f: Fit) -> &'static str {
    match f {
        Fit::Contain => tr("ganz sichtbar", "fit"),
        Fit::Cover => tr("füllend", "fill"),
        Fit::Stretch => tr("gestreckt", "stretch"),
    }
}

/// Next entry of a choice, in a circle
fn cycle<T: PartialEq + Clone>(all: &[T], now: &T, d: i32) -> Option<T> {
    let i = all.iter().position(|x| x == now).map_or(0, |i| (i as i32 + d).rem_euclid(all.len() as i32) as usize);
    all.get(i).cloned()
}

fn step(v: u32, d: i32, by: u32, min: u32, max: u32) -> u32 {
    (v as i32 + d * by as i32).clamp(min as i32, max as i32) as u32
}

/// Shows only programs in the file dialog. On Linux they have no extension.
fn programs(d: rfd::FileDialog, name: &str) -> rfd::FileDialog {
    if cfg!(windows) { d.add_filter(name, &["exe"]) } else { d }
}

/// Drops as many folders at the front as needed until the rest fits
fn shorten_path(s: String, fits: impl Fn(&str) -> bool) -> String {
    if fits(&s) {
        return s;
    }
    let cut = s.match_indices(['\\', '/']).map(|(i, _)| format!("…{}", &s[i..])).filter(|c| c.len() > 4);
    let mut last = None;
    for c in cut {
        if fits(&c) {
            return c;
        }
        last = Some(c);
    }
    last.unwrap_or(s)
}

impl App {
    fn rows(&self, page: Page) -> Vec<Row> {
        let c = &self.cfg;
        let t = self.selected();
        let mut v = vec![];
        match page {
            Page::Table => {
                let Some(t) = t else {
                    return vec![
                        row(tr("Kein Tisch ausgewählt", "No table selected"), "", Cmd::None),
                        row(tr("Tische neu suchen", "Rescan tables"), "", Cmd::Rescan),
                    ];
                };
                v.push(row(tr("Spielen", "Play"), &t.title, Cmd::Play));
                v.push(row(tr("Favorit", "Favorite"), if t.favorite { "★" } else { "☆" }, Cmd::Favorite));
                let n = self.playlists.lists.iter().filter(|l| self.playlists.contains(l.id, &t.key)).count();
                v.push(row(tr("Zu Playlist hinzufügen", "Add to playlist"), format!("{n} ›"), Cmd::Open(Page::AddTo)));
                v.push(row(page_name(Page::Info), "›", Cmd::Open(Page::Info)));
                v.push(row(page_name(Page::Media), format!("{} ›", t.media.len()), Cmd::Open(Page::Media)));
                let extras = crate::extras::files(t);
                let names = extras.iter().map(|e| e.0).collect::<Vec<_>>().join(", ");
                v.push(row(tr("Logo, Flyer, Hilfe anzeigen", "Show logo, flyer, help"), if extras.is_empty() { "–".into() } else { format!("{names} ›") }, Cmd::Extras));
                if let Some(main) = self.main_table_row() {
                    v.push(row(tr("Haupttisch des Ordners", "Main table of the folder"), main, Cmd::Set(Opt::MainTable)));
                }
                v.push(row(tr("Im Live-Editor öffnen", "Edit in live editor"), "", Cmd::Edit));
                v.push(row(tr("Tische neu suchen", "Rescan tables"), self.tables.len().to_string(), Cmd::Rescan));
            }
            Page::Playlists => {
                for a in self.playlists.all() {
                    let n = self.playlists.deep(a, &self.tables, c).len();
                    let mark = if a == self.playlists.active { "● " } else { "    " };
                    let depth = self.depth(a);
                    v.push(row(format!("{mark}{}{}", indent(depth), self.playlists.name(a)), n.to_string(), Cmd::Show(a)));
                }
                v.push(row(page_name(Page::NavMedia), "›", Cmd::Open(Page::NavMedia)));
            }
            Page::NavMedia => {
                for i in [Item::Back].into_iter().chain(FIXED.map(Item::List)) {
                    v.push(row(self.item_name(i), format!("{} ›", self.media_count(i)), Cmd::Open(Page::ItemMedia(i))));
                }
            }
            Page::ItemMedia(i) => {
                for m in listmedia::ALL {
                    v.push(row(m.label(), format!("{} ›", self.media_name(i, m)), Cmd::Open(Page::PickMedia(i, m))));
                }
                let dir = self.media_dir.as_ref().map_or(tr("nicht gefunden", "not found").into(), |d| d.to_string_lossy().into_owned());
                v.push(row(tr("Media-Ordner", "Media folder"), dir, Cmd::None));
            }
            Page::PickMedia(i, m) => {
                let now = self.playlists.media(i, m);
                let mark = |on: bool| if on { "● " } else { "    " };
                let auto = self.find_media(i, m, "").map_or(self.media_default(i, m), |p| file_name(&p));
                v.push(row(format!("{}{}", mark(now.is_empty()), tr("Automatisch nach dem Namen", "Automatic by name")), auto, Cmd::SetMedia(i, m, String::new())));
                v.push(row(format!("{}{}", mark(now == listmedia::NONE), tr("Keins", "None")), "", Cmd::SetMedia(i, m, listmedia::NONE.into())));
                v.push(row(tr("    Datei auswählen …", "    Browse …"), "", Cmd::BrowseMedia(i, m)));
                let files = self.media_files.get(&m).map_or(&[][..], |v| v);
                let list: Vec<String> = files.iter().map(|f| listmedia::stored(f, self.media_dir.as_deref())).collect();
                // A file from elsewhere is not in the list
                if !now.is_empty() && now != listmedia::NONE && !list.iter().any(|f| f == now) {
                    v.push(row(format!("● {now}"), "", Cmd::SetMedia(i, m, now.into())));
                }
                v.extend(list.into_iter().map(|f| row(format!("{}{f}", mark(f == now)), "", Cmd::SetMedia(i, m, f))));
            }
            Page::AddTo => {
                let key = t.map(|t| t.key.as_str()).unwrap_or("");
                for (i, depth) in self.playlists.tree() {
                    v.push(row(format!("{}{}", indent(depth), self.playlists.name(Active::User(i))), if self.playlists.contains(i, key) { "✔" } else { "–" }, Cmd::ToggleIn(i)));
                }
                v.push(row(tr("+ Neue Playlist mit diesem Tisch …", "+ New playlist with this table …"), "", Cmd::NewList { add_table: true, parent: None }));
            }
            Page::EditList(i) => {
                let Some(l) = self.playlists.get(i) else { return v };
                v.push(row(tr("Anzeigen", "Show"), &l.name, Cmd::Show(Active::User(i))));
                let item = Item::List(Active::User(i));
                v.push(row(tr("Medien (Wheel, Backglass, Musik …)", "Media (wheel, backglass, music …)"), format!("{} ›", self.media_count(item)), Cmd::Open(Page::ItemMedia(item))));
                v.push(row(tr("Reihenfolge der Tische", "Table order"), if l.sorted { tr("wie Ansicht", "as view") } else { tr("eigene", "custom") }, Cmd::Set(Opt::ListSorted(i))));
                v.push(row(tr("Umbenennen …", "Rename …"), "", Cmd::Rename(i)));
                let note = if self.playlists.children(Some(i)).is_empty() { "" } else { tr("Unterlisten bleiben", "keeps sublists") };
                v.push(row(tr("Playlist löschen", "Delete playlist"), note, Cmd::DeleteList(i)).danger());
                let titles: HashMap<String, &str> = self.tables.iter().map(|t| (t.key.to_lowercase(), t.title.as_str())).collect();
                for (n, k) in l.tables.iter().enumerate() {
                    let (name, note) = match titles.get(&k.to_lowercase()) {
                        Some(t) => (t.to_string(), ""),
                        None => (k.rsplit('\\').next().unwrap_or(k).to_string(), tr("fehlt", "missing")),
                    };
                    v.push(row(format!("{}. {name}", n + 1), note, Cmd::Entry(i, k.clone())).danger());
                }
            }
            Page::Info => {
                let Some(t) = t else { return v };
                let year = if t.year > 0 { t.year.to_string() } else { String::new() };
                v.push(row(tr("Titel", "Title"), &t.title, Cmd::EditInfo("Info", "Title")));
                v.push(row(tr("Hersteller", "Manufacturer"), &t.manufacturer, Cmd::EditInfo("Info", "Manufacturer")));
                v.push(row(tr("Jahr", "Year"), year, Cmd::EditInfo("Info", "Year")));
                let (version, date) = match self.details.known(&t.path) {
                    Some(d) => t.version_and_date(d),
                    None => t.version_and_date(&Default::default()),
                };
                v.push(row("Version", version, Cmd::EditInfo("Info", "Version")));
                v.push(row(tr("Erschienen", "Released"), format_date(&date), Cmd::EditInfo("Info", "ReleaseDate")));
                v.push(row(tr("Autoren", "Authors"), t.authors.join(", "), Cmd::EditInfo("Info", "Authors")));
                v.push(row(tr("Beschreibung", "Description"), &t.description, Cmd::EditInfo("Info", "Description")));
                v.push(row(tr("Bewertung", "Rating"), format!("{}/10", t.rating), Cmd::Set(Opt::Rating)));
                v.push(row(tr("Favorit", "Favorite"), if t.favorite { "★" } else { "☆" }, Cmd::Favorite));
                v.push(row("Tags", t.tags.join(", "), Cmd::EditInfo("User", "Tags")));
            }
            Page::Media => {
                let Some(t) = t else { return v };
                for (ty, p) in &t.media {
                    let shared = self.tables.iter().filter(|o| o.media.values().any(|m| m == p)).count() > 1;
                    let name = p.file_name().unwrap_or_default().to_string_lossy();
                    let note = if shared { tr(" (geteilt)", " (shared)") } else { "" };
                    v.push(row(format!("{ty}{note}"), name, Cmd::DeleteMedia(p.clone())).danger());
                }
                if v.is_empty() {
                    v.push(row(tr("Keine Medien vorhanden", "No media found"), "", Cmd::None));
                }
            }
            Page::Navigation => {
                let (kind, value) = match &c.filter {
                    Filter::None => (tr("kein Filter", "no filter"), None),
                    Filter::Favorites => (tr("nur Favoriten", "favorites only"), None),
                    Filter::Type(k) => (tr("Typ", "Type"), Some(k.name().to_string())),
                    Filter::Tag(s) => ("Tag", Some(s.clone())),
                    Filter::Manufacturer(s) => (tr("Hersteller", "Manufacturer"), Some(s.clone())),
                    Filter::Decade(d) => (tr("Jahrzehnt", "Decade"), Some(d.to_string())),
                };
                v.push(row("Filter", kind, Cmd::Set(Opt::Filter)));
                if let Some(s) = value {
                    v.push(row(tr("Filterwert", "Filter value"), s, Cmd::Set(Opt::FilterValue)));
                }
                v.push(row(tr("Sortierung", "Sort by"), sort_name(c.sort), Cmd::Set(Opt::Sort)));
                v.push(row(tr("Richtung", "Direction"), if c.sort_ascending { tr("aufsteigend", "ascending") } else { tr("absteigend", "descending") }, Cmd::Set(Opt::Ascending)));
                v.push(row(tr("The/A/An ignorieren", "Ignore The/A/An"), on_off(c.ignore_articles), Cmd::Set(Opt::Articles)));
                v.push(row(tr("Tische eines Ordners gruppieren", "Group tables of a folder"), on_off(c.group_tables), Cmd::Set(Opt::Group)));
                let theme = if c.theme.is_empty() { "base" } else { &c.theme };
                v.push(row("Theme", theme, Cmd::Set(Opt::Theme)));
                let fit = c.playfield_fit.map_or(tr("wie Theme", "as theme"), fit_name);
                v.push(row(tr("Playfield-Darstellung", "Playfield scaling"), fit, Cmd::Set(Opt::PlayfieldFit)));
                let delay = if c.jukebox_delay == 0 { tr("aus", "off").to_string() } else { format!("{} s", c.jukebox_delay) };
                v.push(row(tr("Jukebox startet nach", "Jukebox starts after"), delay, Cmd::Set(Opt::JukeDelay)));
                v.push(row(tr("Jukebox: Zeit je Tisch", "Jukebox: time per table"), format!("{} s", c.jukebox_period), Cmd::Set(Opt::JukePeriod)));
                v.push(row(tr("Jukebox ohne Overlays", "Jukebox hides overlays"), on_off(c.jukebox_hide_overlays), Cmd::Set(Opt::JukeHide)));
            }
            Page::Loading => {
                v.push(row(tr("Loading-Video zeigen", "Show loading video"), on_off(c.loading_video), Cmd::Set(Opt::LoadOn)));
                v.push(row(tr("Ton des Videos", "Video sound"), on_off(c.loading_sound), Cmd::Set(Opt::LoadSound)));
                v.push(row(tr("Lautstärke", "Volume"), format!("{} %", c.loading_volume), Cmd::Set(Opt::LoadVolume)));
                v.push(row(tr("Darstellung", "Scaling"), fit_name(c.loading_fit), Cmd::Set(Opt::LoadFit)));
                v.push(row(tr("Ladefortschritt anzeigen", "Show loading progress"), on_off(c.loading_progress), Cmd::Set(Opt::LoadProgress)));
                v.push(row(tr("Mindestdauer", "Minimum time"), format!("{} s", c.loading_min_secs), Cmd::Set(Opt::LoadMin)));
                let fb = PathBuf::from(&c.loading_fallback);
                let fb_name = fb.file_name().map_or("–".into(), |n| n.to_string_lossy().into_owned());
                v.push(row(tr("Ersatzvideo", "Fallback video"), fb_name, Cmd::PickFallback));
                if !c.loading_fallback.is_empty() {
                    v.push(row(tr("Ersatzvideo entfernen", "Remove fallback video"), "", Cmd::ClearFallback));
                }
                v.push(row(tr("Ordner mit Loading-Videos hinzufügen", "Add loading video folder"), "", Cmd::AddFolder(Folder::Loading)));
                for (i, f) in c.loading_folders.iter().enumerate() {
                    v.push(row(tr("Ordner mit Loading-Videos entfernen", "Remove loading video folder"), f, Cmd::RemoveFolder(Folder::Loading, i)).danger());
                }
                let with = self.tables.iter().filter(|t| loading_video(t, &self.loading_index, &c.loading_fallback).is_some()).count();
                v.push(row(tr("Tische mit Loading-Video", "Tables with a loading video"), format!("{with}/{}", self.tables.len()), Cmd::None));
            }
            Page::Settings => {
                v.push(row(tr("Musik des Tisches", "Table audio"), on_off(c.table_audio), Cmd::Set(Opt::Audio)));
                v.push(row(tr("Lautstärke", "Volume"), format!("{} %", c.table_audio_volume), Cmd::Set(Opt::AudioVolume)));
                v.push(row(tr("Startton des Tisches", "Launch audio"), on_off(c.launch_audio), Cmd::Set(Opt::LaunchAudio)));
                v.push(row(tr("Sprache", "Language"), if c.german { "Deutsch" } else { "English" }, Cmd::Set(Opt::Language)));
                v.push(row(tr("Taste für Aufnahmen im Spiel", "Key for recordings during the game"), key_name(c.capture_key), Cmd::Set(Opt::CaptureKey)));
                // Paths: the value shows the target, Enter opens the selection
                let missing = || tr("nicht gefunden", "not found").to_string();
                let path = |p: &Option<PathBuf>| p.as_ref().map_or_else(missing, |p| p.to_string_lossy().into_owned());
                v.push(row(format!("VPinballX{EXE_SUFFIX}"), &c.vpx_exe, Cmd::PickVpx));
                v.push(row("VPinballX.ini", self.ini_path().to_string_lossy(), Cmd::PickIni));
                if !c.vpx_ini.is_empty() {
                    v.push(row(tr("VPinballX.ini: Standard verwenden", "VPinballX.ini: use default"), "", Cmd::DefaultIni));
                }
                v.push(row(format!("ffmpeg{EXE_SUFFIX}"), path(&self.media.ffmpeg), Cmd::PickFfmpeg));
                v.push(row(tr("Media-Ordner für Playlists", "Media folder for playlists"), path(&self.media_dir), Cmd::PickMediaFolder));
                if !c.media_folder.is_empty() {
                    v.push(row(tr("Media-Ordner: Standard verwenden", "Media folder: use default"), "", Cmd::DefaultMediaFolder));
                }
                for (i, f) in c.table_folders.iter().enumerate() {
                    v.push(row(tr("Tabellenordner entfernen", "Remove tables folder"), f, Cmd::RemoveFolder(Folder::Tables, i)).danger());
                }
                v.push(row(tr("Tabellenordner hinzufügen", "Add tables folder"), "", Cmd::AddFolder(Folder::Tables)));
            }
            Page::Quit => v.push(row(tr("VPX Loader beenden", "Quit VPX Loader"), "", Cmd::Quit)),
        }
        v
    }

    fn depth(&self, a: Active) -> usize {
        match self.playlists.up(a) {
            Active::Home => 0,
            up => 1 + self.depth(up),
        }
    }

    /// What appears without a file of its own
    fn media_default(&self, i: Item, m: Medium) -> String {
        match m {
            Medium::Wheel => tr("eingebaut", "built-in"),
            m if m.on_screen() => tr("vom ersten Tisch", "from first table"),
            Medium::Loading if i == Item::Back => tr("ohne Wirkung", "not used"),
            _ => "–",
        }
        .into()
    }

    /// Short name of the medium in use
    fn media_name(&self, i: Item, m: Medium) -> String {
        let set = self.playlists.media(i, m);
        match self.find_media(i, m, set) {
            Some(p) => file_name(&p),
            None if set == listmedia::NONE => tr("keins", "none").into(),
            None => self.media_default(i, m),
        }
    }

    /// Number of own media
    fn media_count(&self, i: Item) -> usize {
        listmedia::ALL.iter().filter(|m| self.find_media(i, **m, self.playlists.media(i, **m)).is_some()).count()
    }

    /// The marked piece in the selection of music and sounds
    pub fn menu_audio(&self) -> Option<PathBuf> {
        let (Page::PickMedia(i, m), sel) = *self.menu.as_ref()?.stack.last()? else { return None };
        let rows = if m.is_audio() { self.rows(Page::PickMedia(i, m)) } else { return None };
        match &rows.get(sel)?.cmd {
            Cmd::SetMedia(_, _, f) => self.find_media(i, m, f),
            _ => None,
        }
    }

    /// File dialog in the folder of the current file
    fn browse(&self, at: &std::path::Path) -> rfd::FileDialog {
        let d = rfd::FileDialog::new();
        match at.ancestors().find(|p| p.is_dir()) {
            Some(p) => d.set_directory(p),
            None => d,
        }
    }

    /// Goes back one page in the menu.
    fn page_back(&mut self) {
        if let Some(m) = &mut self.menu
            && m.stack.len() > 1
        {
            m.stack.pop();
        }
    }

    pub fn menu_input(&mut self, ctx: &egui::Context, a: Act) {
        let Some(m) = &mut self.menu else { return };
        let page = m.page();
        let a = match a.in_menu() {
            Act::Left if page == Page::Playlists && !m.on_tabs => Act::Tree(Tree::Out),
            Act::Right if page == Page::Playlists && !m.on_tabs => Act::Tree(Tree::In),
            Act::ListPrev => Act::Tree(Tree::Up),
            Act::ListNext => Act::Tree(Tree::Down),
            a => a,
        };
        if a == Act::Back {
            m.armed = None;
            m.stack.pop();
            if m.stack.is_empty() {
                self.menu = None;
            }
            return;
        }
        let rows = self.rows(page);
        let Some(m) = &mut self.menu else { return };
        m.moved = Instant::now();
        m.hold = None;
        let sure = m.armed;
        // The tab bar lies above the first row; it is the way to the tabs without a mouse
        let root = m.stack.len() == 1;
        if m.on_tabs {
            match a {
                Act::Left | Act::Right => {
                    self.switch_tab(if a == Act::Left { -1 } else { 1 });
                    if let Some(m) = &mut self.menu {
                        m.on_tabs = true;
                    }
                }
                Act::Down | Act::Play | Act::Menu => {
                    m.on_tabs = false;
                    m.stack[0].1 = 0;
                }
                Act::Up => {
                    m.on_tabs = false;
                    m.stack[0].1 = rows.len().saturating_sub(1);
                }
                _ => {}
            }
            return;
        }
        let Some((_, sel)) = m.stack.last_mut() else { return };
        *sel = (*sel).min(rows.len().saturating_sub(1));
        let n = rows.len().max(1);
        match a {
            Act::Up if root && *sel == 0 => {
                m.on_tabs = true;
                m.armed = None;
            }
            Act::Up => {
                *sel = (*sel + n - 1) % n;
                m.armed = None;
            }
            Act::Down if root && *sel + 1 == n => {
                m.on_tabs = true;
                m.armed = None;
            }
            Act::Down => {
                *sel = (*sel + 1) % n;
                m.armed = None;
            }
            Act::Left | Act::Right => {
                let d = if a == Act::Left { -1 } else { 1 };
                m.armed = None;
                // Rows without a value do nothing; the tabs only change on their bar
                if let Some(r) = rows.get(*sel).filter(|r| r.adjustable()) {
                    let cmd = r.cmd.clone();
                    self.run(ctx, cmd, d);
                }
            }
            Act::Play | Act::Menu => {
                let i = *sel;
                match rows.get(i).map(|r| &r.cmd) {
                    // Deleting in the tree has already been announced
                    Some(Cmd::Show(Active::User(id))) if page == Page::Playlists && a == Act::Play && sure == Some(i) => self.delete_in_tree(*id, i),
                    Some(Cmd::Show(l)) if page == Page::Playlists && a == Act::Menu => self.open_details(*l),
                    _ => self.activate(ctx, &rows, i),
                }
            }
            // Within a playlist, the same keys move the marked table
            Act::Tree(t @ (Tree::Up | Tree::Down)) if matches!(rows.get(*sel), Some(r) if matches!(r.cmd, Cmd::Entry(..))) => {
                let cmd = rows[*sel].cmd.clone();
                m.armed = None;
                self.run(ctx, cmd, if t == Tree::Up { -1 } else { 1 });
            }
            Act::Tree(t) => {
                let i = *sel;
                let list = match rows.get(i).map(|r| &r.cmd) {
                    Some(Cmd::Show(Active::User(id))) => Some(*id),
                    _ => None,
                };
                if page == Page::Playlists {
                    self.edit_tree(ctx, t, list, i, sure);
                }
            }
            _ => {}
        }
    }

    /// Media, tables and order of a list; for the fixed lists only the media
    fn open_details(&mut self, a: Active) {
        if let Some(m) = &mut self.menu {
            m.armed = None;
            m.stack.push(match a {
                Active::User(id) => (Page::EditList(id), 0),
                a => (Page::ItemMedia(Item::List(a)), 0),
            });
        }
    }

    /// Commands on the marked row `i` of the tree. Fixed lists cannot be changed.
    fn edit_tree(&mut self, ctx: &egui::Context, t: Tree, list: Option<u32>, i: usize, sure: Option<usize>) {
        if let Some(m) = &mut self.menu {
            m.armed = None;
        }
        if t == Tree::New {
            return self.run(ctx, Cmd::NewList { add_table: false, parent: list }, 0);
        }
        let Some(id) = list else { return };
        let moved = match t {
            Tree::Up => Ok(self.playlists.move_sibling(id, -1)),
            Tree::Down => Ok(self.playlists.move_sibling(id, 1)),
            Tree::Out => self.playlists.move_out(id),
            Tree::In => self.playlists.move_in(id),
            Tree::Delete if sure == Some(i) => return self.delete_in_tree(id, i),
            _ => {
                if let Some(m) = &mut self.menu {
                    m.armed = Some(i);
                }
                return;
            }
        };
        match moved {
            Ok(true) => {
                self.save_playlists();
                self.refresh_view();
                self.mark_in_tree(id);
            }
            Ok(false) => {}
            Err(e) => self.toast(e),
        }
    }

    fn delete_in_tree(&mut self, id: u32, i: usize) {
        self.playlists.delete(id);
        self.save_playlists();
        self.refresh_view();
        self.save_config();
        // The marker stays at its height, but within the tree
        self.menu = Some(Menu::at(Page::Playlists, i.min(self.playlists.all().len() - 1)));
    }

    fn mark_in_tree(&mut self, id: u32) {
        let at = self.playlists.all().iter().position(|a| *a == Active::User(id));
        if let (Some(at), Some(m)) = (at, &mut self.menu)
            && let Some((Page::Playlists, sel)) = m.stack.last_mut()
        {
            *sel = at;
        }
    }

    fn switch_tab(&mut self, d: i32) {
        if let Some(m) = &mut self.menu
            && let Some(p) = cycle(&TABS, &m.stack[0].0, d)
        {
            *m = Menu::at(p, 0);
        }
    }

    fn activate(&mut self, ctx: &egui::Context, rows: &[Row], i: usize) {
        let (Some(r), Some(m)) = (rows.get(i), &mut self.menu) else { return };
        if r.danger && m.armed != Some(i) {
            m.armed = Some(i);
            return;
        }
        m.armed = None;
        self.run(ctx, r.cmd.clone(), 0);
    }

    /// Runs a row. d = 0: confirmed, otherwise adjusted to the left (-1) or right (+1).
    fn run(&mut self, ctx: &egui::Context, cmd: Cmd, d: i32) {
        match cmd {
            Cmd::None => {}
            Cmd::Play => self.enter(),
            Cmd::Favorite => self.toggle_favorite(),
            Cmd::Edit => {
                let t = self.selected().map(|t| t.path.clone());
                self.open_vpx(Some("-LiveEdit"), t);
            }
            Cmd::Rescan => {
                self.menu = None;
                self.rescan(ctx);
            }
            Cmd::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Cmd::Open(p) => {
                if let Some(m) = &mut self.menu {
                    m.stack.push((p, 0));
                }
            }
            Cmd::Set(o) => self.adjust(ctx, o, if d == 0 { 1 } else { d }),
            Cmd::Show(a) => {
                self.menu = None;
                self.set_list(a);
            }
            Cmd::SetMedia(i, m, file) => {
                self.playlists.set_media(i, m, file);
                self.save_playlists();
                self.page_back();
            }
            Cmd::BrowseMedia(i, m) => {
                let dir = self.media_dir.clone().unwrap_or_default();
                let at = self.find_media(i, m, self.playlists.media(i, m)).unwrap_or_else(|| dir.join(m.dirs()[0]));
                let (name, ext): (_, &[&str]) = if m.is_audio() { ("Audio", library::AUDIO) } else { (tr("Bilder und Videos", "Images and videos"), &library::PICTURES) };
                if let Some(p) = self.pick(self.browse(&at).add_filter(name, ext)).map(PathBuf::from) {
                    if m.accepts(&p) {
                        let s = listmedia::stored(&p, self.media_dir.as_deref());
                        self.run(ctx, Cmd::SetMedia(i, m, s), 0);
                    } else {
                        self.toast(tr("Hier geht nur ein Video", "Only a video works here"));
                    }
                }
            }
            Cmd::PickMediaFolder => {
                let d = self.browse(&self.media_dir.clone().unwrap_or_default());
                if let Some(p) = self.pick_folder(d) {
                    self.cfg.media_folder = p;
                    self.save_config();
                    self.rescan(ctx);
                }
            }
            Cmd::DefaultMediaFolder => {
                self.cfg.media_folder.clear();
                self.save_config();
                self.rescan(ctx);
            }
            Cmd::NewList { add_table, parent } => {
                let add = if add_table { self.selected().map(|t| t.key.clone()) } else { None };
                let name = self.playlists.free_name();
                self.ask(tr("Name der neuen Playlist", "Name of the new playlist"), name, Target::NewList { add, parent });
            }
            Cmd::ToggleIn(i) => {
                if let Some(k) = self.selected().map(|t| t.key.clone()) {
                    self.playlists.toggle(i, &k);
                    self.save_playlists();
                    self.refresh_view();
                }
            }
            Cmd::Rename(i) => {
                let name = self.playlists.name(Active::User(i));
                self.ask(tr("Neuer Name", "New name"), name, Target::Rename(i));
            }
            Cmd::DeleteList(i) => {
                self.playlists.delete(i);
                self.save_playlists();
                self.refresh_view();
                self.save_config();
                self.menu = Some(Menu::playlists(self, self.playlists.active));
            }
            Cmd::Entry(i, k) if d == 0 => {
                self.playlists.toggle(i, &k);
                self.save_playlists();
                self.refresh_view();
            }
            Cmd::Entry(i, k) => {
                let known: Vec<String> = self.tables.iter().map(|t| t.key.to_lowercase()).collect();
                let place = |p: &crate::playlists::Playlists| p.get(i).and_then(|l| l.tables.iter().position(|x| *x == k));
                let before = place(&self.playlists);
                if self.playlists.shift(i, &k, d, |x| known.contains(&x.to_lowercase())) {
                    let after = place(&self.playlists);
                    // The marker moves along with the table
                    if let (Some(m), Some(a), Some(b)) = (&mut self.menu, before, after)
                        && let Some((_, sel)) = m.stack.last_mut()
                    {
                        *sel = (*sel + b).saturating_sub(a);
                    }
                    self.save_playlists();
                    self.refresh_view();
                }
            }
            Cmd::EditInfo(section, key) => {
                let Some(t) = self.selected() else { return };
                let text = match key {
                    "Title" => t.title.clone(),
                    "Manufacturer" => t.manufacturer.clone(),
                    "Year" => t.year.to_string(),
                    "Version" | "ReleaseDate" => {
                        let (version, date) = t.version_and_date(&self.details.known(&t.path).cloned().unwrap_or_default());
                        if key == "Version" { version } else { format_date(&date) }
                    }
                    "Authors" => t.authors.join(", "),
                    "Tags" => t.tags.join(", "),
                    _ => t.description.clone(),
                };
                let hint = match key {
                    "Authors" | "Tags" => tr(" (durch Komma getrennt)", " (separated by commas)"),
                    "Version" | "ReleaseDate" => tr(" (leer: aus der Tischdatei)", " (empty: from the table file)"),
                    _ => "",
                };
                let name = if key == "ReleaseDate" { tr("Erschienen", "Released") } else { key };
                self.ask(format!("{name}{hint}"), text, Target::Info(section, key));
            }
            Cmd::Extras => self.open_extras(),
            Cmd::DeleteMedia(p) => {
                self.media.restart(&p);
                match trash::delete(&p) {
                    Ok(()) => self.toast(tr("In den Papierkorb verschoben", "Moved to the recycle bin")),
                    Err(e) => self.toast(e.to_string()),
                }
                for t in self.tables.iter().filter(|t| t.media.values().any(|m| *m == p)).map(|t| t.path.clone()).collect::<Vec<_>>() {
                    self.reload_table(&t);
                }
            }
            Cmd::PickVpx => {
                if let Some(p) = self.pick(programs(self.browse(&PathBuf::from(&self.cfg.vpx_exe)), "VPinballX")) {
                    self.cfg.vpx_exe = p;
                    self.save_config();
                    self.reload_theme(ctx);
                }
            }
            Cmd::PickIni => {
                let d = self.browse(&self.ini_path()).add_filter("INI", &["ini"]);
                if let Some(p) = self.pick(d)
                    && let Err(e) = self.set_ini(&p)
                {
                    self.toast(e);
                }
            }
            Cmd::DefaultIni => {
                if let Err(e) = self.set_ini("") {
                    self.toast(e);
                }
            }
            Cmd::PickFfmpeg => {
                if let Some(p) = self.pick(programs(self.browse(&self.media.ffmpeg.clone().unwrap_or_default()), "ffmpeg")) {
                    self.cfg.ffmpeg = p;
                    self.media.ffmpeg = config::find_ffmpeg(&self.cfg.ffmpeg);
                    self.save_config();
                }
            }
            Cmd::PickFallback => {
                if let Some(p) = self.pick(self.browse(&PathBuf::from(&self.cfg.loading_fallback)).add_filter("Video", library::VIDEO)) {
                    self.cfg.loading_fallback = p;
                    self.save_config();
                }
            }
            Cmd::ClearFallback => {
                self.cfg.loading_fallback.clear();
                self.save_config();
            }
            Cmd::AddFolder(f) => {
                let at = PathBuf::from(self.folders(f).last().cloned().unwrap_or_default());
                if let Some(p) = self.pick_folder(self.browse(&at))
                    && !self.folders(f).contains(&p)
                {
                    self.folders(f).push(p);
                    self.folders_changed(ctx);
                }
            }
            Cmd::RemoveFolder(f, i) => {
                self.folders(f).remove(i);
                self.folders_changed(ctx);
            }
        }
    }

    fn pick(&mut self, d: rfd::FileDialog) -> Option<String> {
        let p = match crate::win::dialog_owner(crate::app::TITLE) {
            Some(o) => d.set_parent(&o).pick_file(),
            None => d.pick_file(),
        };
        self.discard_input();
        p.map(|p| p.to_string_lossy().into_owned())
    }

    fn pick_folder(&mut self, d: rfd::FileDialog) -> Option<String> {
        let p = match crate::win::dialog_owner(crate::app::TITLE) {
            Some(o) => d.set_parent(&o).pick_folder(),
            None => d.pick_folder(),
        };
        self.discard_input();
        p.map(|p| p.to_string_lossy().into_owned())
    }

    fn folders(&mut self, f: Folder) -> &mut Vec<String> {
        match f {
            Folder::Tables => &mut self.cfg.table_folders,
            Folder::Loading => &mut self.cfg.loading_folders,
        }
    }

    fn folders_changed(&mut self, ctx: &egui::Context) {
        self.save_config();
        self.rescan(ctx);
    }

    /// Existing values for the filter, without duplicates
    fn filter_values(&self, kind: &Filter) -> Vec<Filter> {
        let mut v: Vec<String> = match kind {
            Filter::Type(_) => {
                return TableType::ALL.into_iter().filter(|k| self.tables.iter().any(|t| t.kind == Some(*k))).map(Filter::Type).collect();
            }
            Filter::Tag(_) => self.tables.iter().flat_map(|t| t.tags.clone()).collect(),
            Filter::Manufacturer(_) => self.tables.iter().map(|t| t.manufacturer.clone()).collect(),
            Filter::Decade(_) => self.tables.iter().filter(|t| t.year > 0).map(|t| (t.year / 10 * 10).to_string()).collect(),
            _ => return vec![],
        };
        v.retain(|s| !s.is_empty());
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup_by_key(|s| s.to_lowercase());
        v.into_iter()
            .map(|s| match kind {
                Filter::Tag(_) => Filter::Tag(s),
                Filter::Decade(_) => Filter::Decade(s.parse().unwrap_or(0)),
                _ => Filter::Manufacturer(s),
            })
            .collect()
    }

    fn adjust(&mut self, ctx: &egui::Context, o: Opt, d: i32) {
        match o {
            Opt::Filter => {
                let kinds = [Filter::None, Filter::Favorites, Filter::Type(TableType::SolidState), Filter::Tag("".into()), Filter::Manufacturer("".into()), Filter::Decade(0)];
                let same = |a: &Filter| std::mem::discriminant(a) == std::mem::discriminant(&self.cfg.filter);
                let mut i = kinds.iter().position(same).unwrap_or(0) as i32;
                // Skip kinds without existing values (tags for example)
                let next = loop {
                    i = (i + d).rem_euclid(kinds.len() as i32);
                    if i < 2 {
                        break kinds[i as usize].clone();
                    }
                    if let Some(f) = self.filter_values(&kinds[i as usize]).into_iter().next() {
                        break f;
                    }
                };
                self.cfg.filter = next;
            }
            Opt::FilterValue => {
                if let Some(f) = cycle(&self.filter_values(&self.cfg.filter), &self.cfg.filter, d) {
                    self.cfg.filter = f;
                }
            }
            Opt::Sort => {
                let all = [Sort::Title, Sort::Year, Sort::Manufacturer, Sort::LastPlayed, Sort::PlayCount];
                self.cfg.sort = cycle(&all, &self.cfg.sort, d).unwrap_or(Sort::Title);
            }
            Opt::Ascending => self.cfg.sort_ascending ^= true,
            Opt::Articles => self.cfg.ignore_articles ^= true,
            Opt::Group => self.cfg.group_tables ^= true,
            Opt::MainTable => self.change_main_table(d),
            Opt::Theme => {
                let names: Vec<String> = self.themes.iter().map(|t| t.0.clone()).collect();
                let now = if self.cfg.theme.is_empty() { "base".to_string() } else { self.cfg.theme.clone() };
                if let Some(n) = cycle(&names, &now, d) {
                    self.cfg.theme = n;
                    self.reload_theme(ctx);
                }
            }
            Opt::PlayfieldFit => {
                let all = [None, Some(Fit::Stretch), Some(Fit::Contain), Some(Fit::Cover)];
                self.cfg.playfield_fit = cycle(&all, &self.cfg.playfield_fit, d).unwrap_or(None);
            }
            Opt::LoadOn => self.cfg.loading_video ^= true,
            Opt::LoadSound => self.cfg.loading_sound ^= true,
            Opt::LoadVolume => self.cfg.loading_volume = step(self.cfg.loading_volume, d, 5, 0, 100),
            Opt::LoadFit => self.cfg.loading_fit = cycle(&[Fit::Contain, Fit::Cover, Fit::Stretch], &self.cfg.loading_fit, d).unwrap_or(Fit::Contain),
            Opt::LoadProgress => self.cfg.loading_progress ^= true,
            Opt::LoadMin => self.cfg.loading_min_secs = step(self.cfg.loading_min_secs, d, 1, 0, 120),
            Opt::JukeDelay => self.cfg.jukebox_delay = step(self.cfg.jukebox_delay, d, 10, 0, 3600),
            Opt::JukePeriod => self.cfg.jukebox_period = step(self.cfg.jukebox_period, d, 1, 1, 600),
            Opt::JukeHide => self.cfg.jukebox_hide_overlays ^= true,
            Opt::Audio => self.cfg.table_audio ^= true,
            Opt::AudioVolume => self.cfg.table_audio_volume = step(self.cfg.table_audio_volume, d, 5, 0, 100),
            Opt::LaunchAudio => self.cfg.launch_audio ^= true,
            Opt::CaptureKey => self.cfg.capture_key = cycle(&KEYS, &self.cfg.capture_key, d).unwrap_or(0),
            Opt::Language => {
                self.cfg.german ^= true;
                config::set_german(self.cfg.german);
            }
            Opt::Rating => {
                let r = self.selected().map_or(0, |t| t.rating);
                return self.write_info("User", "Rating", json!((r + d as i64).clamp(0, 10)));
            }
            Opt::ListSorted(i) => {
                if let Some(l) = self.playlists.get_mut(i) {
                    l.sorted ^= true;
                }
                self.save_playlists();
            }
        }
        self.refresh_view();
        self.save_config();
    }

    fn write_info(&mut self, section: &str, key: &str, value: serde_json::Value) {
        let Some(Item::Table(i)) = self.item() else { return };
        let r = self.tables[i].write_field(section, key, value);
        let path = self.tables[i].path.clone();
        if let Err(e) = r {
            self.toast(format!(".info: {e}"));
        }
        self.reload_table(&path);
    }

    fn ask(&mut self, title: impl Into<String>, text: String, target: Target) {
        if let Some(m) = &mut self.menu {
            m.prompt = Some(Prompt { title: title.into(), text, target, armed: false });
        }
    }

    fn answer(&mut self, text: String, target: Target) -> Result<(), String> {
        let list = |s: &str| json!(s.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>());
        match target {
            Target::NewList { add, parent } => {
                let i = self.playlists.create(&text, parent)?;
                let added = add.is_some();
                if let Some(k) = add {
                    self.playlists.toggle(i, &k);
                }
                self.save_playlists();
                self.refresh_view();
                self.mark_in_tree(i);
                let name = self.playlists.path_name(Active::User(i));
                if !added {
                    let hint = tr("angelegt. Tische kommen über Tisch › Zu Playlist hinzufügen hinein.", "created. Add tables via Table › Add to playlist.");
                    self.toast(format!("{name} {hint}"));
                }
            }
            Target::Rename(i) => {
                self.playlists.rename(i, &text)?;
                self.save_playlists();
                self.refresh_view();
                self.save_config();
            }
            Target::Info(s, k) => {
                let v = match k {
                    "Year" => json!(text.trim().parse::<i32>().map_err(|_| tr("Bitte eine Jahreszahl eingeben", "Please enter a year").to_string())?),
                    "Authors" | "Tags" => list(&text),
                    "ReleaseDate" => json!(iso_date(text.trim())),
                    _ => json!(text.trim()),
                };
                self.write_info(s, k, v);
            }
        }
        Ok(())
    }

    pub fn draw_menu(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, screen: Rect, u: f32) {
        let Some(m) = &self.menu else { return };
        let (page, sel) = *m.stack.last().unwrap_or(&(Page::Table, 0));
        let (root, armed, sub) = (m.stack[0].0, m.armed, m.stack.len() > 1);
        let typing = m.prompt.is_some();
        let on_tabs = m.on_tabs;
        if page == Page::Info
            && let Some(t) = self.selected().map(|t| t.path.clone())
        {
            // The theme may show no details and so not have asked for them
            self.details.get(&t, true);
        }
        let rows = self.rows(page);
        let sel = sel.min(rows.len().saturating_sub(1));
        let bold = FontFamily::Name("builtin:bold".into());
        let dim = Color32::from_gray(150);

        let size = vec2((720.0 * u).min(screen.width() * 0.96), (640.0 * u).min(screen.height() * 0.8));
        let panel = Rect::from_center_size(screen.center(), size);
        // Darkens the background and catches clicks beside the menu
        let outside = ui.interact(screen, ui.id().with("menu-bg"), Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(screen, 0.0, Color32::from_black_alpha(120));
        p.rect_filled(panel, 14.0 * u, Color32::from_rgba_unmultiplied(18, 18, 22, 245));
        p.rect_stroke(panel, 14.0 * u, Stroke::new(1.5 * u, Color32::from_gray(70)), egui::StrokeKind::Inside);
        let outside_click = outside.clicked() && outside.interact_pointer_pos().is_some_and(|q| !panel.contains(q));

        let tab_w = panel.width() / TABS.len() as f32;
        let mut go_tab = None;
        for (i, t) in TABS.iter().enumerate() {
            let r = Rect::from_min_size(panel.min + vec2(i as f32 * tab_w, 0.0), vec2(tab_w, 44.0 * u));
            let on = *t == root;
            if on && on_tabs {
                p.rect_filled(r.shrink(4.0 * u), 6.0 * u, ACCENT.gamma_multiply(0.3));
            }
            p.text(r.center(), Align2::CENTER_CENTER, page_name(*t), FontId::new(16.0 * u, bold.clone()), if on { ACCENT } else { dim });
            if on {
                p.rect_filled(Rect::from_min_max(pos2(r.left() + 8.0 * u, r.bottom() - 3.0 * u), pos2(r.right() - 8.0 * u, r.bottom())), 1.0, ACCENT);
            }
            if ui.interact(r, ui.id().with(("tab", i)), Sense::click()).clicked() {
                go_tab = Some(*t);
            }
        }
        let mut top = panel.top() + 54.0 * u;
        if sub {
            let mut title = page_name(page).to_string();
            if let Page::EditList(i) = page
                && self.playlists.get(i).is_some()
            {
                title = format!("{title}: {}", self.playlists.path_name(Active::User(i)));
            } else if let Page::ItemMedia(i) | Page::PickMedia(i, _) = page {
                title = format!("{title}: {}", self.item_name(i));
            } else if page == Page::NavMedia {
            } else if let Some(t) = self.selected() {
                title = format!("{title}: {}", t.title);
            }
            p.text(pos2(panel.left() + 20.0 * u, top), Align2::LEFT_TOP, title, FontId::new(17.0 * u, bold.clone()), Color32::WHITE);
            top += 30.0 * u;
        }

        let rh = 34.0 * u;
        let tree = page == Page::Playlists;
        let foot = panel.bottom() - if tree { 52.0 } else { 34.0 } * u;
        let visible = ((foot - top) / rh).floor().max(1.0) as usize;
        let hold = self.menu.as_ref().and_then(|m| m.hold).filter(|f| (*f..f + visible).contains(&sel));
        let first = hold.unwrap_or(sel.saturating_sub(visible / 2)).min(rows.len().saturating_sub(visible));
        let mut clicked = None;
        let (mut double, mut right) = (false, false);
        for (line, i) in (first..rows.len().min(first + visible)).enumerate() {
            let r = Rect::from_min_size(pos2(panel.left() + 10.0 * u, top + line as f32 * rh), vec2(panel.width() - 20.0 * u, rh));
            let resp = ui.interact(r, ui.id().with(("row", line)), Sense::click());
            let on = i == sel && !on_tabs;
            let hot = armed == Some(i);
            if on {
                p.rect_filled(r.shrink(1.0), 6.0 * u, if hot { Color32::from_rgb(150, 30, 30) } else { ACCENT.gamma_multiply(0.3) });
            } else if resp.hovered() {
                p.rect_filled(r.shrink(1.0), 6.0 * u, Color32::from_white_alpha(10));
            }
            let lr = p.text(r.left_center() + vec2(12.0 * u, 0.0), Align2::LEFT_CENTER, &rows[i].label, font(17.0 * u), if on { Color32::WHITE } else { Color32::from_gray(205) });
            let value = if hot {
                tr("wirklich? Enter bestätigt", "sure? Enter confirms").to_string()
            } else if on && rows[i].adjustable() && !rows[i].value.is_empty() {
                format!("‹ {} ›", rows[i].value)
            } else {
                rows[i].value.clone()
            };
            // Shorten long paths at the front, because the file name matters; other values end with …
            let room = (r.right() - lr.right() - 32.0 * u).max(20.0);
            let value = if value.contains(['\\', '/']) { shorten_path(value, |s| p.layout_no_wrap(s.to_string(), font(16.0 * u), dim).size().x <= room) } else { value };
            let mut job = egui::text::LayoutJob::simple_singleline(value, font(16.0 * u), if on { Color32::WHITE } else { dim });
            job.wrap = egui::text::TextWrapping::truncate_at_width(room);
            let g = p.layout_job(job);
            p.galley(pos2(r.right() - 12.0 * u - g.size().x, r.center().y - g.size().y / 2.0), g, Color32::WHITE);
            if resp.clicked() {
                clicked = Some(i);
                double = resp.double_clicked();
            } else if resp.secondary_clicked() {
                clicked = Some(i);
                right = true;
            }
        }
        // Preview of the marked medium
        let marked = match (page, rows.get(sel).map(|r| &r.cmd)) {
            (Page::PickMedia(i, m), Some(Cmd::SetMedia(_, _, s))) if !m.is_audio() => {
                self.find_media(i, m, s).or_else(|| (m == Medium::Wheel).then(|| self.builtin_wheel(i)))
            }
            _ => None,
        };
        if let Some(f) = marked {
            let settled = self.menu.as_ref().is_some_and(|m| m.moved.elapsed() > Duration::from_millis(350));
            let area = Rect::from_min_max(pos2(panel.right() - 236.0 * u, foot - 226.0 * u), pos2(panel.right() - 16.0 * u, foot - 6.0 * u));
            p.rect_filled(area, 10.0 * u, Color32::from_rgb(34, 34, 40));
            if let Some(t) = if settled { self.media.moving(ctx, &f, 512) } else { self.media.still(&f, 512) } {
                draw_rotated(&p, t.full.id(), area.center(), fit_size(t.size(), area.size() * 0.94, false), 0.0, Color32::WHITE);
            }
        }
        if rows.len() > visible {
            let track = Rect::from_min_max(pos2(panel.right() - 7.0 * u, top), pos2(panel.right() - 4.0 * u, foot));
            let h = track.height() / rows.len() as f32;
            let thumb = Rect::from_min_size(pos2(track.left(), track.top() + first as f32 * h), vec2(track.width(), visible as f32 * h));
            p.rect_filled(thumb, 2.0, Color32::from_gray(110));
        }
        let hint = if matches!(rows.get(sel).map(|r| &r.cmd), Some(Cmd::Entry(..))) {
            tr("Bild↑↓ verschieben   Enter entfernen   Esc zurück", "PgUp/Dn move   Enter remove   Esc back")
        } else {
            tr("↑↓ wählen   ←→ ändern   Enter bestätigen   Esc zurück   Register: über die erste Zeile hinaus", "↑↓ select   ←→ change   Enter confirm   Esc back   Tabs: move up past the first row")
        };
        let hint = if tree {
            tr("Enter öffnen   Leertaste/Rechtsklick Medien und Tische   Doppelklick umbenennen   Esc zurück", "Enter open   Space/right-click media and tables   Double-click rename   Esc back")
        } else {
            hint
        };
        // At the right end of the last line of hints: which version is running. The hints give way if needed.
        let version = p.layout_no_wrap(format!("VPX Loader {}", env!("CARGO_PKG_VERSION")), font(11.5 * u), Color32::from_gray(120));
        let last_y = foot + if tree { 35.0 } else { 16.0 } * u;
        let room = panel.right() - 16.0 * u - version.size().x - 14.0 * u;
        let hint_x = |text: &str| {
            let half = p.layout_no_wrap(text.to_string(), font(12.5 * u), dim).size().x / 2.0;
            panel.center().x.min(room - half).max(panel.left() + 12.0 * u + half)
        };
        let x = if tree { panel.center().x } else { hint_x(hint) };
        p.text(pos2(x, foot + 16.0 * u), Align2::CENTER_CENTER, hint, font(12.5 * u), dim);
        if tree {
            let keys = tr("←→ Ebene   Bild↑↓ verschieben   Einfg neue Unterliste   Entf löschen", "←→ level   PgUp/Dn move   Ins new sublist   Del delete");
            p.text(pos2(hint_x(keys), last_y), Align2::CENTER_CENTER, keys, font(12.5 * u), dim);
        }
        p.galley(pos2(panel.right() - 16.0 * u - version.size().x, last_y - version.size().y / 2.0), version, Color32::WHITE);

        if typing {
            return self.draw_prompt(ctx, screen, u);
        }
        if let Some(t) = go_tab {
            self.menu = Some(Menu::at(t, 0));
        } else if let Some(i) = clicked {
            if let Some(m) = &mut self.menu
                && let Some((_, s)) = m.stack.last_mut()
            {
                *s = i;
                m.hold = Some(first);
                m.on_tabs = false;
            }
            match (&rows[i].cmd, tree) {
                // In the tree a click only marks, the double click changes the name
                (Cmd::Show(a), true) if right => self.open_details(*a),
                (Cmd::Show(Active::User(id)), true) if double => self.run(ctx, Cmd::Rename(*id), 0),
                (Cmd::Show(_), true) if !double => {
                    if let Some(m) = &mut self.menu {
                        m.armed = None;
                    }
                }
                _ if right => {}
                _ => self.activate(ctx, &rows, i),
            }
        } else if outside_click {
            self.menu = None;
        }
    }

    fn draw_prompt(&mut self, ctx: &egui::Context, screen: Rect, u: f32) {
        let Some(mut pr) = self.menu.as_mut().and_then(|m| m.prompt.take()) else { return };
        let (mut ok, mut cancel) = (false, false);
        let was_armed = pr.armed;
        if !pr.armed {
            let held = [0x0D, 0x20, 0x31].iter().any(|k| crate::win::key_down(*k));
            pr.armed = !held && ctx.input(|i| i.keys_down.is_empty() && i.events.is_empty());
        }
        let w = 460.0 * u;
        egui::Area::new(egui::Id::new("prompt")).order(egui::Order::Foreground).fixed_pos(pos2(screen.center().x - w / 2.0, screen.center().y - 70.0 * u)).show(ctx, |ui| {
            let frame = egui::Frame::NONE.fill(Color32::from_rgb(34, 34, 40)).stroke(Stroke::new(2.0 * u, ACCENT)).corner_radius(10.0 * u).inner_margin(18.0 * u);
            frame.show(ui, |ui| {
                ui.set_width(w - 36.0 * u);
                ui.label(egui::RichText::new(&pr.title).font(font(17.0 * u)).color(Color32::WHITE));
                ui.add_space(8.0 * u);
                let r = ui.add(egui::TextEdit::singleline(&mut pr.text).font(font(19.0 * u)).desired_width(f32::INFINITY));
                if pr.armed && !was_armed {
                    // Select the suggestion, so that typing replaces it
                    let end = egui::text::CCursor::new(pr.text.chars().count());
                    let start = egui::text::CCursor::new(0);
                    let mut st = egui::TextEdit::load_state(ctx, r.id).unwrap_or_default();
                    let all = egui::text::CCursorRange::two(start, end);
                    st.cursor.set_char_range(Some(all));
                    st.store(ctx, r.id);
                    r.request_focus();
                }
                ui.add_space(10.0 * u);
                ui.horizontal(|ui| {
                    let b = |s: &str| egui::Button::new(egui::RichText::new(s).font(font(15.0 * u)));
                    ok |= ui.add(b("OK")).clicked();
                    cancel |= ui.add(b(tr("Abbrechen", "Cancel"))).clicked();
                });
                ok |= was_armed && ui.input(|i| i.key_pressed(egui::Key::Enter));
                cancel |= was_armed && ui.input(|i| i.key_pressed(egui::Key::Escape));
            });
        });
        if cancel {
            self.discard_input();
            return;
        }
        if ok {
            self.discard_input();
            let text = pr.text.clone();
            let again = match &pr.target {
                Target::NewList { add, parent } => Target::NewList { add: add.clone(), parent: *parent },
                Target::Rename(i) => Target::Rename(*i),
                Target::Info(a, b) => Target::Info(a, b),
            };
            // After an error the input stays open
            match self.answer(text, pr.target) {
                Ok(()) => return,
                Err(e) => {
                    self.toast(e);
                    pr.target = again;
                    // Enter takes the focus from the field; after the release it gets it back
                    pr.armed = false;
                }
            }
        }
        if let Some(m) = &mut self.menu {
            m.prompt = Some(pr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_paths_in_front() {
        let f = |max: usize| shorten_path("C:\\Ordner\\prefs\\Zweite.ini".into(), |s| s.chars().count() <= max);
        assert_eq!(f(50), "C:\\Ordner\\prefs\\Zweite.ini");
        assert_eq!(f(20), "…\\prefs\\Zweite.ini");
        assert_eq!(f(5), "…\\Zweite.ini");
    }
}
