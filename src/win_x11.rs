//! The counterpart of win.rs for Linux. Runs on X11 (XWayland under Wayland), because only there can a program
//! arrange its own windows and tell the left shift key from the right one.

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle, XlibDisplayHandle, XlibWindowHandle};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

pub type Win = u32;
/// `windows_of` reports a dialog window like this
pub const DIALOG: &str = "dialog";
/// A window in front of a full-screen game has to be one that the window manager does not know, see `float`
pub const FLOATS: bool = true;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_RESTACK_WINDOW,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
    }
}

struct X {
    c: RustConnection,
    root: Window,
    atoms: Atoms,
    keys: Mutex<Keys>,
    /// Since when we have been trying to put a window in its place
    placing: Mutex<HashMap<Window, Instant>>,
}

struct Keys {
    /// Key codes per virtual Windows key
    codes: HashMap<i32, Vec<u8>>,
    down: [u8; 32],
    read: Option<Instant>,
}

/// None: no X server can be reached
fn x() -> Option<&'static X> {
    static CELL: OnceLock<Option<X>> = OnceLock::new();
    CELL.get_or_init(|| {
        let (c, screen) = x11rb::connect(None).ok()?;
        let root = c.setup().roots[screen].root;
        let atoms = Atoms::new(&c).ok()?.reply().ok()?;
        let codes = key_codes(&c).unwrap_or_default();
        Some(X { c, root, atoms, keys: Mutex::new(Keys { codes, down: [0; 32], read: None }), placing: Mutex::default() })
    })
    .as_ref()
}

/// Virtual Windows key → key symbols of X11
fn keysyms(vk: i32) -> Vec<u32> {
    let v = vk as u32;
    match vk {
        0x08 => vec![0xff08],
        0x09 => vec![0xff09],
        0x0D => vec![0xff0d, 0xff8d],
        0x1B => vec![0xff1b],
        0x20 => vec![0x20],
        0x21 => vec![0xff55],
        0x22 => vec![0xff56],
        0x23 => vec![0xff57],
        0x24 => vec![0xff50],
        0x25 => vec![0xff51],
        0x26 => vec![0xff52],
        0x27 => vec![0xff53],
        0x28 => vec![0xff54],
        0x2D => vec![0xff63],
        0x2E => vec![0xffff],
        0x30..=0x39 => vec![v],
        0x41..=0x5A => vec![v + 0x20],
        0x60..=0x69 => vec![v - 0x60 + 0xffb0],
        0x6B => vec![0xffab],
        0x70..=0x7B => vec![v - 0x70 + 0xffbe],
        0xA0 => vec![0xffe1],
        0xA1 => vec![0xffe2],
        0xA2 => vec![0xffe3],
        0xA3 => vec![0xffe4],
        0xA4 => vec![0xffe9],
        // Right Alt key or AltGr
        0xA5 => vec![0xffea, 0xfe03],
        0xBB => vec![0x2b],
        _ => vec![],
    }
}

fn key_codes(c: &RustConnection) -> Option<HashMap<i32, Vec<u8>>> {
    let (min, max) = (c.setup().min_keycode, c.setup().max_keycode);
    let m = c.get_keyboard_mapping(min, max - min + 1).ok()?.reply().ok()?;
    let per = (m.keysyms_per_keycode as usize).max(1);
    Some(
        (0..256)
            .map(|vk| {
                let want = keysyms(vk);
                // Without and with shift; further levels belong to other layouts
                let hit = |s: &[u32]| s.iter().take(2).any(|k| want.contains(k));
                (vk, m.keysyms.chunks(per).enumerate().filter(|(_, s)| hit(s)).map(|(i, _)| min + i as u8).collect::<Vec<_>>())
            })
            .filter(|(_, codes)| !codes.is_empty())
            .collect(),
    )
}

impl X {
    fn values(&self, w: Window, name: Atom, ty: AtomEnum) -> Vec<u32> {
        let r = self.c.get_property(false, w, name, ty, 0, 4096).ok().and_then(|c| c.reply().ok());
        r.and_then(|r| r.value32().map(Iterator::collect)).unwrap_or_default()
    }

    fn title(&self, w: Window) -> String {
        let read = |name: Atom| {
            let r = self.c.get_property(false, w, name, AtomEnum::ANY, 0, 1024).ok().and_then(|c| c.reply().ok())?;
            (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).into_owned())
        };
        // Some programs only set the older title
        read(self.atoms._NET_WM_NAME).or_else(|| read(AtomEnum::WM_NAME.into())).unwrap_or_default()
    }

    /// All program windows, the lowest first
    fn clients(&self) -> Vec<Window> {
        for list in [self.atoms._NET_CLIENT_LIST_STACKING, self.atoms._NET_CLIENT_LIST] {
            let v = self.values(self.root, list, AtomEnum::WINDOW);
            if !v.is_empty() {
                return v;
            }
        }
        // Without a window manager the windows lie directly on the screen
        self.c.query_tree(self.root).ok().and_then(|c| c.reply().ok()).map(|t| t.children).unwrap_or_default()
    }

    fn pid(&self, w: Window) -> u32 {
        self.values(w, self.atoms._NET_WM_PID, AtomEnum::CARDINAL).first().copied().unwrap_or(0)
    }

    fn find(&self, title: &str, own: bool) -> Option<Window> {
        let me = std::process::id();
        self.clients().into_iter().find(|w| self.title(*w) == title && (self.pid(*w) == me) == own)
    }

    fn rect(&self, w: Window) -> Option<[i32; 4]> {
        let g = self.c.get_geometry(w).ok()?.reply().ok()?;
        let p = self.c.translate_coordinates(w, self.root, 0, 0).ok()?.reply().ok()?;
        Some([p.dst_x as i32, p.dst_y as i32, g.width as i32, g.height as i32])
    }

    /// Asks the window manager for something
    fn ask(&self, w: Window, kind: Atom, data: [u32; 5]) {
        let e = ClientMessageEvent::new(32, w, kind, data);
        if let Ok(c) = self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e) {
            c.ignore_error();
        }
        let _ = self.c.flush();
    }

    fn configure(&self, w: Window, a: &ConfigureWindowAux) {
        if let Ok(c) = self.c.configure_window(w, a) {
            c.ignore_error();
        }
        let _ = self.c.flush();
    }

    fn active(&self) -> Window {
        let a = self.values(self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW).first().copied().unwrap_or(0);
        if a != 0 {
            return a;
        }
        self.c.get_input_focus().ok().and_then(|c| c.reply().ok()).map_or(0, |r| r.focus)
    }

    fn monitors(&self) -> Vec<(bool, [i32; 4])> {
        let r = self.c.randr_get_monitors(self.root, true).ok().and_then(|c| c.reply().ok());
        let v: Vec<_> =
            r.map(|r| r.monitors.iter().map(|m| (m.primary, [m.x as i32, m.y as i32, m.width as i32, m.height as i32])).collect()).unwrap_or_default();
        if !v.is_empty() {
            return v;
        }
        self.rect(self.root).map(|r| (true, r)).into_iter().collect()
    }
}

pub fn ui_is_german() -> bool {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).is_some_and(|v| v.starts_with("de"))
}

pub fn key_down(vk: i32) -> bool {
    let Some(x) = x() else { return false };
    let mut k = x.keys.lock().unwrap();
    // One state is enough for all queries of a frame
    if k.read.is_none_or(|t| t.elapsed() > Duration::from_millis(2)) {
        while let Ok(Some(e)) = x.c.poll_for_event() {
            if matches!(e, Event::MappingNotify(_))
                && let Some(codes) = key_codes(&x.c)
            {
                k.codes = codes;
            }
        }
        k.down = x.c.query_keymap().ok().and_then(|c| c.reply().ok()).map_or([0; 32], |r| r.keys);
        k.read = Some(Instant::now());
    }
    k.codes.get(&vk).is_some_and(|c| c.iter().any(|c| k.down[*c as usize / 8] >> (c % 8) & 1 != 0))
}

/// Does a window of this program have the focus?
pub fn we_are_foreground() -> bool {
    is_foreground(std::process::id())
}

/// Has this window the keyboard?
pub fn is_front(w: Win) -> bool {
    x().is_some_and(|x| x.active() == w)
}

pub fn is_foreground(pid: u32) -> bool {
    x().is_some_and(|x| match x.active() {
        0 | 1 => false,
        w => x.pid(w) == pid,
    })
}

/// Visible main windows of a process, the front one first
pub fn windows_of(pid: u32) -> Vec<(Win, String)> {
    let Some(x) = x() else { return vec![] };
    let kind = |w| if x.values(w, x.atoms._NET_WM_WINDOW_TYPE, AtomEnum::ATOM).contains(&x.atoms._NET_WM_WINDOW_TYPE_DIALOG) { DIALOG } else { "" };
    x.clients().into_iter().rev().filter(|w| x.pid(*w) == pid).map(|w| (w, kind(w).to_string())).collect()
}

pub fn client_size(w: Win) -> Option<[i32; 2]> {
    x()?.rect(w).map(|r| [r[2], r[3]])
}

pub fn title(w: Win) -> String {
    x().map(|x| x.title(w)).unwrap_or_default()
}

/// X11 gives no common beat; the pause in app.rs then slows things down
pub fn wait_for_refresh() -> bool {
    false
}

/// Own window by its title.
pub fn own_window(title: &str) -> Option<Win> {
    x()?.find(title, true)
}

/// Sets position and size in pixels. Returns true if the window is in place or the window manager does not play along.
pub fn place(w: Win, r: [i32; 4]) -> bool {
    place_as(w, r, true)
}

/// Like `place`, but never as a full-screen window: those lie above all normal windows, a backdrop must not
pub fn place_plain(w: Win, r: [i32; 4]) -> bool {
    place_as(w, r, false)
}

fn place_as(w: Win, r: [i32; 4], full: bool) -> bool {
    let Some(x) = x() else { return true };
    if x.rect(w) == Some(r) {
        return true;
    }
    if x.placing.lock().unwrap().entry(w).or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
        return true;
    }
    x.configure(w, &ConfigureWindowAux::new().x(r[0]).y(r[1]).width(r[2].max(1) as u32).height(r[3].max(1) as u32));
    if full && x.monitors().iter().any(|m| m.1 == r) {
        // Above panels and docks
        x.ask(w, x.atoms._NET_WM_STATE, [1, x.atoms._NET_WM_STATE_FULLSCREEN, 0, 1, 0]);
    }
    false
}

pub fn set_topmost(w: Win, on: bool) {
    if let Some(x) = x() {
        x.ask(w, x.atoms._NET_WM_STATE, [on as u32, x.atoms._NET_WM_STATE_ABOVE, 0, 1, 0]);
    }
}

/// A full-screen window with the focus lies above all others, even above those marked as topmost. So take the focus back.
pub fn keep_in_front(w: Win) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if last.is_none_or(|t| t.elapsed() > Duration::from_millis(150)) {
        *last = Some(Instant::now());
        focus(w);
    }
}

/// Does what lies in front of a window stay out of its recording? Only where each window has a picture of its own:
/// always under XWayland, otherwise with a compositor.
pub fn front_stays_out() -> bool {
    static CELL: OnceLock<bool> = OnceLock::new();
    *CELL.get_or_init(|| {
        let Some(x) = x() else { return false };
        let wayland = x.c.query_extension(b"XWAYLAND").ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.present);
        let composited = || {
            let screen = x.c.setup().roots.iter().position(|s| s.root == x.root).unwrap_or(0);
            let a = x.c.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()).ok()?.reply().ok()?.atom;
            Some(x.c.get_selection_owner(a).ok()?.reply().ok()?.owner != 0)
        };
        wayland || composited().unwrap_or(false)
    })
}

/// Takes our window with this title from the window manager and puts it in front of everything. It has to be hidden when this
/// happens for the first time. Never gets the keyboard. true: done, it may be shown
pub fn float(title: &str, r: [i32; 4]) -> bool {
    let Some(x) = x() else { return false };
    let me = std::process::id();
    let all = x.c.query_tree(x.root).ok().and_then(|c| c.reply().ok()).map(|t| t.children).unwrap_or_default();
    // The latest ones come last
    let Some(w) = all.into_iter().rev().find(|w| x.title(*w) == title && x.pid(*w) == me) else { return false };
    let a = ChangeWindowAttributesAux::new().override_redirect(1);
    // Wait for the answer: the window is shown through another connection
    let done = x.c.change_window_attributes(w, &a).is_ok_and(|c| c.check().is_ok());
    let c = ConfigureWindowAux::new().x(r[0]).y(r[1]).width(r[2].max(1) as u32).height(r[3].max(1) as u32);
    x.configure(w, &c.stack_mode(StackMode::ABOVE));
    done
}

pub fn place_behind(w: Win, front: Win) {
    if let Some(x) = x() {
        x.ask(w, x.atoms._NET_RESTACK_WINDOW, [2, front, u32::from(StackMode::BELOW), 0, 0]);
    }
}

pub fn raise(w: Win) {
    if let Some(x) = x() {
        x.configure(w, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    }
}

/// Brings a window to the front and gives it the keyboard.
pub fn focus(w: Win) {
    let Some(x) = x() else { return };
    x.ask(w, x.atoms._NET_ACTIVE_WINDOW, [2, 0, 0, 0, 0]);
    if x.values(x.root, x.atoms._NET_CLIENT_LIST, AtomEnum::WINDOW).is_empty() {
        // Without a window manager
        if let Ok(c) = x.c.set_input_focus(InputFocus::POINTER_ROOT, w, 0u32) {
            c.ignore_error();
        }
        let _ = x.c.flush();
    }
}

/// Position and size of the screen at a point, or of the primary one
pub fn monitor_rect(px: i32, py: i32) -> [i32; 4] {
    let all = x().map(X::monitors).unwrap_or_default();
    let hit = all.iter().find(|(_, [x, y, w, h])| (*x..x + w).contains(&px) && (*y..y + h).contains(&py));
    hit.or_else(|| all.iter().find(|m| m.0)).or(all.first()).map_or([0, 0, 1920, 1080], |m| m.1)
}

/// The given windows from front to back, as far as the window manager reports the order
pub fn z_order(ws: &[Win]) -> Vec<Win> {
    let Some(x) = x() else { return vec![] };
    let mut v: Vec<Win> = x.values(x.root, x.atoms._NET_CLIENT_LIST_STACKING, AtomEnum::WINDOW).into_iter().filter(|w| ws.contains(w)).collect();
    v.reverse();
    v
}

pub fn is_topmost(w: Win) -> bool {
    x().is_some_and(|x| x.values(w, x.atoms._NET_WM_STATE, AtomEnum::ATOM).contains(&x.atoms._NET_WM_STATE_ABOVE))
}

pub fn no_activate(_: Win) {}

pub fn monitor_size(px: i32, py: i32) -> (i32, i32) {
    let all = x().map(X::monitors).unwrap_or_default();
    let hit = all.iter().find(|(_, [x, y, w, h])| (*x..x + w).contains(&px) && (*y..y + h).contains(&py));
    hit.or_else(|| all.iter().find(|m| m.0)).or(all.first()).map_or((1920, 1080), |m| (m.1[2], m.1[3]))
}

/// VPX from the PATH
pub fn registered_vpx() -> Option<String> {
    let path = std::env::var_os("PATH")?;
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    ["VPinballX_BGFX", "VPinballX_GL", "VPinballX"]
        .iter()
        .flat_map(|n| dirs.iter().map(move |d| d.join(n)))
        .find(|p| p.is_file())
        // Themes lie next to the program, not next to a link to it
        .map(|p| p.canonicalize().unwrap_or(p).to_string_lossy().into_owned())
}

/// The system font according to fontconfig
pub fn ui_font(bold: bool) -> PathBuf {
    let what = if bold { "sans:bold" } else { "sans" };
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}", what]).output();
    let p = out.map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim())).unwrap_or_default();
    // egui cannot read font collections
    let usable = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"));
    if usable { p } else { PathBuf::new() }
}

fn base_dir(var: &str, fallback: &str) -> PathBuf {
    let set = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
    set.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(fallback))
}

/// The folder with our own settings lies here
pub fn config_base() -> PathBuf {
    base_dir("XDG_CONFIG_HOME", ".config")
}

/// VPX creates its folder "VPinballX" here
pub fn vpx_prefs_base() -> PathBuf {
    base_dir("XDG_DATA_HOME", ".local/share")
}

/// Share of a window in percent that lies within `area`
pub fn overlap_percent(win: Win, [x1, y1, w1, h1]: [i32; 4]) -> i64 {
    let Some([x2, y2, w2, h2]) = x().and_then(|x| x.rect(win)) else { return 0 };
    let a = ((x1 + w1).min(x2 + w2) - x1.max(x2)).max(0) as i64 * ((y1 + h1).min(y2 + h2) - y1.max(y2)).max(0) as i64;
    let own = w2 as i64 * h2 as i64;
    if own > 0 { a * 100 / own } else { 0 }
}

/// If the program is already running, its window comes to the front.
pub fn bring_running_to_front(title: &str) -> bool {
    let Some(w) = x().and_then(|x| x.find(title, false)) else { return false };
    focus(w);
    true
}

/// Programs started this way do not open a window on Linux anyway
pub fn hide_console(_: &mut std::process::Command, _low_priority: bool) {}

pub fn is_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Our window as the owner of a file dialog, so that the dialog is sure to lie in front of it
pub struct DialogOwner(Win);

pub fn dialog_owner(title: &str) -> Option<DialogOwner> {
    own_window(title).map(DialogOwner)
}

impl HasWindowHandle for DialogOwner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // The window exists as long as the program runs
        Ok(unsafe { WindowHandle::borrow_raw(XlibWindowHandle::new(self.0.into()).into()) })
    }
}

impl HasDisplayHandle for DialogOwner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(unsafe { DisplayHandle::borrow_raw(XlibDisplayHandle::new(None, 0).into()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_symbols() {
        // All keys of the fixed mapping and the defaults of VPX
        for vk in [0x0D, 0x1B, 0x20, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28, 0x2D, 0x2E, 0x31, 0x42, 0x46, 0x4D, 0x50, 0x79, 0xA0, 0xA1, 0xA2, 0xA3] {
            assert!(!keysyms(vk).is_empty(), "{vk:#x}");
        }
        assert_eq!((keysyms(0x50), keysyms(0x7B), keysyms(0x61)), (vec![0x70], vec![0xffc9], vec![0xffb1]));
    }
}
