//! Playlists as a tree: automatic lists and any number of own ones with sublists.

use crate::config::{Config, Sort, tr, write_atomic};
use crate::library::{Table, compare, matches};
use crate::listmedia::Medium;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

type Assigned = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Playlist {
    /// Fixed number; 0 (older files) is replaced when loading
    #[serde(default)]
    pub id: u32,
    pub name: String,
    /// Number of the parent list
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// Assigned media (kind → file relative to the media folder or full path). Without an entry the name counts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub media: Assigned,
    /// Only for reading older files
    #[serde(default, skip_serializing)]
    wheel: String,
    /// Keys of the tables (path relative to the tables folder) in their own order
    pub tables: Vec<String>,
    /// true: by the general sorting instead of the own order
    #[serde(default)]
    pub sorted: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Active {
    /// Top level: all tables, playlists, favorites
    Home,
    /// The level "Playlists" with the own lists
    Root,
    All,
    Favorites,
    Recent,
    MostPlayed,
    User(u32),
}

/// A place in the wheel
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Item {
    Back,
    List(Active),
    Table(usize),
}

/// The fixed places in the tree
pub const FIXED: [Active; 5] = [Active::All, Active::Root, Active::Favorites, Active::Recent, Active::MostPlayed];
const TOP: [Active; 3] = [Active::All, Active::Root, Active::Favorites];
/// Stand under "Playlists" after the own lists
const PLAYED: [Active; 2] = [Active::Recent, Active::MostPlayed];

pub struct Playlists {
    pub lists: Vec<Playlist>,
    /// Media of the automatic lists and of the back place
    navigation: BTreeMap<String, Assigned>,
    pub active: Active,
    file: PathBuf,
}

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    playlists: Vec<Playlist>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    navigation: BTreeMap<String, Assigned>,
    /// Only for reading older files
    #[serde(default, skip_serializing)]
    wheels: Assigned,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Playlists {
    pub fn load(dir: &Path, last: &str) -> Self {
        let file = dir.join("playlists.json");
        let stored = match std::fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str::<Stored>(s.trim_start_matches('\u{feff}')).unwrap_or_else(|_| {
                let _ = std::fs::rename(&file, dir.join("playlists.defekt.json"));
                Stored::default()
            }),
            Err(_) => Stored::default(),
        };
        let mut p = Self { lists: stored.playlists, navigation: stored.navigation, active: Active::All, file };
        let wheel = || Medium::Wheel.id();
        for l in p.lists.iter_mut().filter(|l| !l.wheel.is_empty()) {
            let old = std::mem::take(&mut l.wheel);
            l.media.entry(wheel()).or_insert(old);
        }
        for (k, f) in stored.wheels {
            p.navigation.entry(k).or_default().entry(wheel()).or_insert(f);
        }
        p.repair();
        let by_name = |a: &Active| matches!(a, Active::User(_)) && last.strip_prefix("user:").is_some_and(|n| n == p.name(*a));
        p.active = p.all().into_iter().chain([Active::Home]).find(|a| p.id(*a) == last || by_name(a)).unwrap_or(Active::All);
        p
    }

    /// Assigns missing numbers and resolves invalid or circular parents.
    fn repair(&mut self) {
        let mut used = HashSet::new();
        for l in &mut self.lists {
            if !used.insert(l.id) {
                l.id = 0;
            }
        }
        for i in 0..self.lists.len() {
            if self.lists[i].id == 0 {
                self.lists[i].id = self.next_id();
            }
        }
        for i in 0..self.lists.len() {
            let (id, parent) = (self.lists[i].id, self.lists[i].parent);
            if parent.is_some_and(|p| self.get(p).is_none() || self.inside(p, id)) {
                self.lists[i].parent = None;
            }
        }
    }

    fn next_id(&self) -> u32 {
        self.lists.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }

    pub fn save(&self) -> std::io::Result<()> {
        let s = Stored { playlists: self.lists.clone(), navigation: self.navigation.clone(), wheels: Assigned::new() };
        write_atomic(&self.file, &serde_json::to_string_pretty(&s)?)
    }

    // ---- Tree ----

    pub fn get(&self, id: u32) -> Option<&Playlist> {
        self.lists.iter().find(|l| l.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Playlist> {
        self.lists.iter_mut().find(|l| l.id == id)
    }

    pub fn children(&self, parent: Option<u32>) -> Vec<u32> {
        self.lists.iter().filter(|l| l.parent == parent).map(|l| l.id).collect()
    }

    /// All own lists with their depth, sublists directly below their list
    pub fn tree(&self) -> Vec<(u32, usize)> {
        fn walk(p: &Playlists, parent: Option<u32>, depth: usize, out: &mut Vec<(u32, usize)>) {
            for id in p.children(parent) {
                out.push((id, depth));
                walk(p, Some(id), depth + 1, out);
            }
        }
        let mut out = vec![];
        walk(self, None, 0, &mut out);
        out
    }

    /// Is `id` equal to `of` or somewhere below it?
    pub fn inside(&self, id: u32, of: u32) -> bool {
        let mut at = Some(id);
        // The number of steps is limited in case a file refers in a circle
        for _ in 0..=self.lists.len() {
            match at {
                Some(i) if i == of => return true,
                Some(i) => at = self.get(i).and_then(|l| l.parent),
                None => return false,
            }
        }
        false
    }

    /// The level above
    pub fn up(&self, a: Active) -> Active {
        match a {
            Active::User(id) => self.get(id).and_then(|l| l.parent).map_or(Active::Root, Active::User),
            Active::Recent | Active::MostPlayed => Active::Root,
            _ => Active::Home,
        }
    }

    /// All lists in the order of the tree, without the top level itself
    pub fn all(&self) -> Vec<Active> {
        let own = self.tree().into_iter().map(|(id, _)| Active::User(id));
        [Active::All, Active::Root].into_iter().chain(own).chain(PLAYED).chain([Active::Favorites]).collect()
    }

    /// Identifier for config.json, independent of the language
    pub fn id(&self, a: Active) -> String {
        match a {
            Active::User(id) => format!("list:{id}"),
            _ => format!("{a:?}"),
        }
    }

    pub fn name(&self, a: Active) -> String {
        match a {
            Active::Home => tr("Hauptebene", "Main level").into(),
            Active::Root => "Playlists".into(),
            Active::All => tr("Alle Tische", "All tables").into(),
            Active::Favorites => tr("Favoriten", "Favorites").into(),
            Active::Recent => tr("Zuletzt gespielt", "Recently played").into(),
            Active::MostPlayed => tr("Meistgespielt", "Most played").into(),
            Active::User(id) => self.get(id).map(|l| l.name.clone()).unwrap_or_default(),
        }
    }

    /// "Solid State › Williams"
    pub fn path_name(&self, a: Active) -> String {
        match self.up(a) {
            Active::User(p) => format!("{} › {}", self.path_name(Active::User(p)), self.name(a)),
            _ => self.name(a),
        }
    }

    pub fn step(&mut self, dir: i32) {
        let all = self.all();
        let i = all.iter().position(|a| *a == self.active).map_or(if dir > 0 { -1 } else { 0 }, |i| i as i32);
        self.active = all[(i + dir).rem_euclid(all.len() as i32) as usize];
    }

    /// Creates a playlist. Empty names and duplicates on the same level are refused.
    pub fn create(&mut self, name: &str, parent: Option<u32>) -> Result<u32, String> {
        let name = self.check(name, parent, None)?;
        let id = self.next_id();
        self.lists.push(Playlist { id, name, parent, ..Default::default() });
        Ok(id)
    }

    pub fn rename(&mut self, id: u32, name: &str) -> Result<(), String> {
        let name = self.check(name, self.get(id).and_then(|l| l.parent), Some(id))?;
        if let Some(l) = self.get_mut(id) {
            l.name = name;
        }
        Ok(())
    }

    fn check(&self, name: &str, parent: Option<u32>, except: Option<u32>) -> Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(tr("Der Name darf nicht leer sein", "The name must not be empty").into());
        }
        if self.lists.iter().any(|l| Some(l.id) != except && l.parent == parent && same(&l.name, name)) {
            return Err(tr("In dieser Ebene gibt es die Playlist schon", "This playlist already exists on this level").into());
        }
        Ok(name.to_string())
    }

    /// Moves a list with its sublists to another parent.
    pub fn move_to(&mut self, id: u32, parent: Option<u32>) -> Result<(), String> {
        if parent.is_some_and(|p| self.inside(p, id)) {
            return Err(tr("Eine Liste kann nicht in sich selbst liegen", "A list cannot be inside itself").into());
        }
        self.check(&self.name(Active::User(id)), parent, Some(id))?;
        if let Some(l) = self.get_mut(id) {
            l.parent = parent;
        }
        Ok(())
    }

    /// Swaps the list with its neighbour on the same level.
    pub fn move_sibling(&mut self, id: u32, dir: i32) -> bool {
        let s = self.children(self.get(id).and_then(|l| l.parent));
        let at = |id: u32| self.lists.iter().position(|l| l.id == id);
        let Some(i) = s.iter().position(|x| *x == id) else { return false };
        let Some(other) = usize::try_from(i as i32 + dir).ok().and_then(|j| s.get(j)) else { return false };
        let (Some(a), Some(b)) = (at(id), at(*other)) else { return false };
        self.lists.swap(a, b);
        true
    }

    /// One level up, right after its former parent list. false: already at the top
    pub fn move_out(&mut self, id: u32) -> Result<bool, String> {
        let Some(old) = self.get(id).and_then(|l| l.parent) else { return Ok(false) };
        self.move_to(id, self.get(old).and_then(|l| l.parent))?;
        if let Some(i) = self.lists.iter().position(|l| l.id == id) {
            let l = self.lists.remove(i);
            let at = self.lists.iter().position(|l| l.id == old).map_or(self.lists.len(), |i| i + 1);
            self.lists.insert(at, l);
        }
        Ok(true)
    }

    /// One level down, as the last sublist of the list before it. false: there is none before it
    pub fn move_in(&mut self, id: u32) -> Result<bool, String> {
        let around = self.children(self.get(id).and_then(|l| l.parent));
        let before = around.iter().position(|x| *x == id).and_then(|i| around.get(i.checked_sub(1)?));
        let Some(before) = before else { return Ok(false) };
        self.move_to(id, Some(*before))?;
        if let Some(i) = self.lists.iter().position(|l| l.id == id) {
            let l = self.lists.remove(i);
            self.lists.push(l);
        }
        Ok(true)
    }

    /// Deletes the list. Its sublists move up one level.
    pub fn delete(&mut self, id: u32) {
        if self.active == Active::User(id) {
            self.active = self.up(self.active);
        }
        let parent = self.get(id).and_then(|l| l.parent);
        self.lists.retain(|l| l.id != id);
        for c in self.children(Some(id)) {
            let name = self.name(Active::User(c));
            // Lists with the same name on the upper level stay distinguishable
            let free = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} ({n})") }).find(|n| self.check(n, parent, Some(c)).is_ok());
            if let Some(l) = self.get_mut(c) {
                l.parent = parent;
                l.name = free.unwrap_or(name);
            }
        }
    }

    pub fn free_name(&self) -> String {
        (1..).map(|n| format!("Playlist {n}")).find(|n| !self.lists.iter().any(|l| same(&l.name, n))).unwrap_or_default()
    }

    // ---- Media ----

    fn media_key(&self, i: Item) -> String {
        match i {
            Item::List(a) => self.id(a),
            _ => "Back".into(),
        }
    }

    /// The explicitly assigned file, empty for the automatic choice
    pub fn media(&self, i: Item, m: Medium) -> &str {
        let map = match i {
            Item::List(Active::User(id)) => self.get(id).map(|l| &l.media),
            _ => self.navigation.get(&self.media_key(i)),
        };
        map.and_then(|x| x.get(&m.id())).map_or("", |s| s)
    }

    pub fn set_media(&mut self, i: Item, m: Medium, file: String) {
        let key = self.media_key(i);
        let map = match i {
            Item::List(Active::User(id)) => match self.get_mut(id) {
                Some(l) => &mut l.media,
                None => return,
            },
            _ => self.navigation.entry(key.clone()).or_default(),
        };
        if file.is_empty() {
            map.remove(&m.id());
        } else {
            map.insert(m.id(), file);
        }
        self.navigation.retain(|_, v| !v.is_empty());
    }

    /// File names that match without an assignment, the most exact first
    pub fn media_names(&self, i: Item) -> Vec<String> {
        let fixed: &[&str] = match i {
            Item::List(Active::User(_)) => &[],
            Item::List(Active::All) => &["All", "Alle Tische", "All tables"],
            Item::List(Active::Root) => &["Playlists", "Playlist"],
            Item::List(Active::Favorites) => &["Favorites", "Favoriten", "pl_favs"],
            Item::List(Active::Recent) => &["Recent", "Zuletzt gespielt", "Recently played", "pl_mostrecent"],
            Item::List(Active::MostPlayed) => &["MostPlayed", "Meistgespielt", "pl_mostplayed"],
            _ => &["Back", "Zurück", "Zurueck", "goback"],
        };
        match i {
            Item::List(a @ Active::User(_)) => vec![self.path_name(a), self.name(a)],
            _ => fixed.iter().map(|s| s.to_string()).collect(),
        }
    }

    // ---- Tables ----

    pub fn contains(&self, id: u32, key: &str) -> bool {
        self.get(id).is_some_and(|l| l.tables.iter().any(|k| same(k, key)))
    }

    /// Names of the own lists that contain the table, in the order of the tree. Equal names only once.
    pub fn containing(&self, key: &str) -> Vec<String> {
        let mut v = vec![];
        for (id, _) in self.tree().into_iter().filter(|(id, _)| self.contains(*id, key)) {
            let n = self.name(Active::User(id));
            if !v.contains(&n) {
                v.push(n);
            }
        }
        v
    }

    /// Adds the table or removes it. Returns true if it is now included.
    pub fn toggle(&mut self, id: u32, key: &str) -> bool {
        let had = self.contains(id, key);
        let Some(l) = self.get_mut(id) else { return false };
        if had {
            l.tables.retain(|k| !same(k, key));
        } else {
            l.tables.push(key.into());
        }
        !had
    }

    /// Moves a table by one visible place. `present` tells which keys exist,
    /// so that missing tables are skipped when moving.
    pub fn shift(&mut self, id: u32, key: &str, dir: i32, present: impl Fn(&str) -> bool) -> bool {
        let Some(l) = self.get_mut(id).map(|l| &mut l.tables) else { return false };
        let Some(p) = l.iter().position(|k| same(k, key)) else { return false };
        let mut q = p as i32 + dir;
        while q >= 0 && (q as usize) < l.len() && !present(&l[q as usize]) {
            q += dir;
        }
        if q < 0 || q as usize >= l.len() {
            return false;
        }
        let k = l.remove(p);
        l.insert(q as usize, k);
        true
    }

    /// All places in the wheel: back, sublists, tables. The top level only shows the three fixed places.
    pub fn items(&self, a: Active, tables: &[Table], cfg: &Config) -> Vec<Item> {
        let kids = |p| self.children(p).into_iter().map(|id| Item::List(Active::User(id)));
        match a {
            Active::Home => TOP.map(Item::List).into(),
            Active::Root => [Item::Back].into_iter().chain(kids(None)).chain(PLAYED.map(Item::List)).collect(),
            _ => {
                let mut v = vec![Item::Back];
                if let Active::User(id) = a {
                    v.extend(kids(Some(id)));
                }
                v.extend(self.view(a, tables, cfg).into_iter().map(Item::Table));
                v
            }
        }
    }

    /// The tables including sublists, each only once
    pub fn deep(&self, a: Active, tables: &[Table], cfg: &Config) -> Vec<usize> {
        let mut v = self.view(a, tables, cfg);
        let inside = match a {
            Active::User(id) => self.children(Some(id)),
            Active::Root => self.children(None),
            _ => vec![],
        };
        for c in inside {
            for t in self.deep(Active::User(c), tables, cfg) {
                if !v.contains(&t) {
                    v.push(t);
                }
            }
        }
        v
    }

    /// The tables of the list itself as indices, filtered and sorted.
    pub fn view(&self, a: Active, tables: &[Table], cfg: &Config) -> Vec<usize> {
        let order = |x: &usize, y: &usize, s: Sort, asc: bool| compare(&tables[*x], &tables[*y], s, asc, cfg.ignore_articles);
        let pick = |f: &dyn Fn(&Table) -> bool| -> Vec<usize> {
            (0..tables.len()).filter(|i| f(&tables[*i]) && matches(&tables[*i], &cfg.filter)).collect()
        };
        match a {
            Active::Home | Active::Root => vec![],
            Active::All | Active::Favorites => {
                let mut v = pick(&|t| a == Active::All || t.favorite);
                if a == Active::All {
                    // Of a group only the main table, as soon as one of its tables passes the filter
                    for g in crate::groups::groups(tables, cfg) {
                        let n = v.len();
                        v.retain(|i| !g.contains(i));
                        if v.len() < n {
                            v.push(g[0]);
                        }
                    }
                }
                v.sort_by(|x, y| order(x, y, cfg.sort, cfg.sort_ascending));
                v
            }
            Active::Recent => {
                let mut v = pick(&|t| !t.last_played.is_empty());
                v.sort_by(|x, y| order(x, y, Sort::LastPlayed, false));
                v
            }
            Active::MostPlayed => {
                let mut v = pick(&|t| t.play_count > 0);
                v.sort_by(|x, y| order(x, y, Sort::PlayCount, false));
                v
            }
            Active::User(id) => {
                let Some(l) = self.get(id) else { return vec![] };
                let by_key: HashMap<String, usize> = tables.iter().enumerate().map(|(i, t)| (t.key.to_lowercase(), i)).collect();
                let mut v: Vec<usize> = l.tables.iter().filter_map(|k| by_key.get(&k.to_lowercase()).copied()).collect();
                v.retain(|i| matches(&tables[*i], &cfg.filter));
                if l.sorted {
                    v.sort_by(|x, y| order(x, y, cfg.sort, cfg.sort_ascending));
                }
                v
            }
        }
    }

    /// Sorting by which the magna keys jump
    pub fn jump_sort(&self, cfg: &Config) -> Sort {
        match self.active {
            Active::Recent => Sort::LastPlayed,
            Active::MostPlayed => Sort::PlayCount,
            _ => cfg.sort,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(key: &str, fav: bool, count: i64) -> Table {
        Table { key: key.into(), path: key.into(), title: key.into(), favorite: fav, play_count: count, ..Default::default() }
    }

    fn fresh() -> Playlists {
        Playlists { lists: vec![], navigation: BTreeMap::new(), active: Active::All, file: PathBuf::new() }
    }

    #[test]
    fn create_toggle_shift_view() {
        let t = [table("a", true, 0), table("b", false, 5), table("c", false, 9)];
        let cfg = Config::default();
        let mut p = fresh();
        let i = p.create(" Abend ", None).unwrap();
        assert!(p.create("abend", None).is_err() && p.create("  ", None).is_err());
        assert!(p.toggle(i, "c") && p.toggle(i, "fehlt") && p.toggle(i, "A"));
        assert_eq!(p.view(Active::User(i), &t, &cfg), [2, 0]);
        // Moving skips the missing table but keeps it
        assert!(p.shift(i, "a", -1, |k| k != "fehlt"));
        assert_eq!(p.view(Active::User(i), &t, &cfg), [0, 2]);
        assert_eq!(p.get(i).unwrap().tables.len(), 3);
        assert!(!p.shift(i, "A", -1, |_| true));
        assert!(!p.toggle(i, "a"));
        assert_eq!(p.view(Active::MostPlayed, &t, &cfg), [2, 1]);
        assert_eq!(p.view(Active::Favorites, &t, &cfg), [0]);
    }

    #[test]
    fn tree_navigation() {
        let t = [table("a", false, 0), table("b", false, 0)];
        let cfg = Config::default();
        let mut p = fresh();
        let ss = p.create("SS", None).unwrap();
        let em = p.create("EM", None).unwrap();
        // The same name on different levels is allowed
        let w1 = p.create("Williams", Some(ss)).unwrap();
        let w2 = p.create("Williams", Some(em)).unwrap();
        p.toggle(ss, "a");
        p.toggle(w1, "a");
        p.toggle(w1, "b");
        assert_eq!(p.tree(), [(ss, 0), (w1, 1), (em, 0), (w2, 1)]);
        assert_eq!(p.items(Active::User(ss), &t, &cfg), [Item::Back, Item::List(Active::User(w1)), Item::Table(0)]);
        assert_eq!(p.items(Active::Home, &t, &cfg), TOP.map(Item::List));
        assert_eq!(p.items(Active::Root, &t, &cfg).len(), 5);
        assert_eq!(p.deep(Active::Root, &t, &cfg), [0, 1]);
        let filtered = Config { filter: crate::config::Filter::Decade(1950), ..Default::default() };
        assert_eq!((p.deep(Active::All, &t, &filtered).len(), p.deep(Active::Root, &t, &filtered).len()), (0, 0));
        p.toggle(w2, "a");
        assert_eq!(p.containing("A"), ["SS", "Williams"]);
        p.toggle(w2, "a");
        assert!(p.containing("c").is_empty());
        assert_eq!(p.deep(Active::User(ss), &t, &cfg), [0, 1]);
        assert_eq!(p.path_name(Active::User(w1)), "SS › Williams");
        assert_eq!((p.up(Active::User(w1)), p.up(Active::User(ss)), p.up(Active::All), p.up(Active::Recent), p.up(Active::Root)), (Active::User(ss), Active::Root, Active::Home, Active::Root, Active::Home));
        // Moving: not into itself, not next to a list with the same name
        assert!(p.move_to(ss, Some(w1)).is_err() && p.move_to(ss, Some(ss)).is_err());
        assert!(p.move_to(w2, Some(ss)).is_err());
        assert!(p.move_to(em, Some(w1)).is_ok());
        assert_eq!(p.tree(), [(ss, 0), (w1, 1), (em, 2), (w2, 3)]);
    }

    #[test]
    fn siblings_swap() {
        let mut p = fresh();
        let a = p.create("a", None).unwrap();
        let x = p.create("x", Some(a)).unwrap();
        let b = p.create("b", None).unwrap();
        assert!(!p.move_sibling(a, -1) && !p.move_sibling(x, 1));
        assert!(p.move_sibling(a, 1));
        assert_eq!(p.tree(), [(b, 0), (a, 0), (x, 1)]);
    }

    #[test]
    fn delete_lifts_children() {
        let mut p = fresh();
        let x = p.create("x", None).unwrap();
        let y = p.create("y", Some(x)).unwrap();
        let z = p.create("z", Some(y)).unwrap();
        let z2 = p.create("z", Some(x)).unwrap();
        p.active = Active::User(y);
        p.delete(y);
        assert_eq!(p.active, Active::User(x));
        assert_eq!(p.children(Some(x)), [z, z2]);
        assert_eq!(p.name(Active::User(z)), "z (2)");
        p.active = Active::Home;
        p.step(-1);
        assert_eq!(p.active, Active::Favorites);
        p.step(1);
        assert_eq!(p.active, Active::All);
        p.step(1);
        assert_eq!(p.active, Active::Root);
        p.step(1);
        assert_eq!(p.active, Active::User(x));
        p.delete(x);
        assert_eq!(p.active, Active::Root);
        assert_eq!(p.children(None), [z, z2]);
    }

    #[test]
    fn persists() {
        let d = std::env::temp_dir().join(format!("vpx_loader_pl_{}", std::process::id()));
        let mut p = Playlists::load(&d, "");
        let i = p.create("Ünser Abend", None).unwrap();
        let k = p.create("Kind", Some(i)).unwrap();
        p.toggle(i, "k");
        p.set_media(Item::List(Active::User(k)), Medium::Audio, "kind.mp3".into());
        p.set_media(Item::Back, Medium::Wheel, "b.png".into());
        p.set_media(Item::Back, Medium::Topper, "t.png".into());
        p.set_media(Item::Back, Medium::Topper, "".into());
        p.save().unwrap();
        let q = Playlists::load(&d, &format!("list:{k}"));
        assert_eq!(q.active, Active::User(k));
        assert_eq!(q.get(i).unwrap().tables, ["k"]);
        assert_eq!((q.media(Item::List(q.active), Medium::Audio), q.media(Item::Back, Medium::Wheel), q.media(Item::Back, Medium::Topper)), ("kind.mp3", "b.png", ""));
        assert_eq!(q.get(k).unwrap().parent, Some(i));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn reads_old_and_broken_files() {
        let d = std::env::temp_dir().join(format!("vpx_loader_alt_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // File of the first version, without numbers
        std::fs::write(d.join("playlists.json"), r#"{"playlists":[{"name":"A","wheel":"a.png","tables":["x"],"sorted":false},{"name":"B","tables":[]}],"wheels":{"Back":"z.png"}}"#).unwrap();
        let p = Playlists::load(&d, "user:B");
        assert_eq!(p.name(p.active), "B");
        assert_eq!((p.media(Item::List(Active::User(1)), Medium::Wheel), p.media(Item::Back, Medium::Wheel)), ("a.png", "z.png"));
        assert_eq!(p.lists.iter().map(|l| l.id).collect::<Vec<_>>(), [1, 2]);
        // Duplicate number, unknown parent, circle
        std::fs::write(
            d.join("playlists.json"),
            r#"{"playlists":[{"id":1,"name":"A","parent":2,"tables":[]},{"id":2,"name":"B","parent":1,"tables":[]},{"id":2,"name":"C","parent":9,"tables":[]}]}"#,
        )
        .unwrap();
        let p = Playlists::load(&d, "");
        assert_eq!(p.tree().len(), 3);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn levels() {
        let mut p = fresh();
        let a = p.create("A", None).unwrap();
        let a1 = p.create("A1", Some(a)).unwrap();
        let b = p.create("B", None).unwrap();
        let c = p.create("C", None).unwrap();
        // A is the first, there is nothing before it
        assert_eq!((p.move_in(a), p.move_out(a)), (Ok(false), Ok(false)));
        // B goes below A after A1 and back again between A and C
        assert_eq!(p.move_in(b), Ok(true));
        assert_eq!(p.tree(), [(a, 0), (a1, 1), (b, 1), (c, 0)]);
        assert_eq!(p.move_in(b), Ok(true));
        assert_eq!(p.tree(), [(a, 0), (a1, 1), (b, 2), (c, 0)]);
        assert_eq!(p.move_out(b), Ok(true));
        assert_eq!(p.move_out(b), Ok(true));
        assert_eq!(p.tree(), [(a, 0), (a1, 1), (b, 0), (c, 0)]);
        // Sublists move along; equal names on one level are not possible
        assert_eq!(p.move_sibling(a, 1), true);
        assert_eq!(p.tree(), [(b, 0), (a, 0), (a1, 1), (c, 0)]);
        p.create("B", Some(a)).unwrap();
        assert_eq!(p.move_sibling(a, -1), true);
        assert!(p.move_in(b).is_err());
        assert_eq!(p.tree().len(), 5);
    }
}
