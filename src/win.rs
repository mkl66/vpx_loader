//! Windows functions: find windows, arrange them and bring them to the front.

use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, Win32WindowHandle, WindowHandle};
use std::path::{Path, PathBuf};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::Graphics::Dwm::DwmFlush;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{AttachThreadInput, BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, GetCurrentThreadId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub type Win = HWND;
/// Window class of the Windows dialogs
pub const DIALOG: &str = "#32770";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn ui_is_german() -> bool {
    unsafe { GetUserDefaultUILanguage() & 0x3ff == 0x07 }
}

pub fn key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) as u16 & 0x8000 != 0 }
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

/// Does a window of this program have the focus?
pub fn we_are_foreground() -> bool {
    is_foreground(std::process::id())
}

/// Has this window the keyboard?
pub fn is_front(h: HWND) -> bool {
    unsafe { GetForegroundWindow() == h }
}

pub fn is_foreground(pid: u32) -> bool {
    unsafe { pid_of(GetForegroundWindow()) == pid }
}

/// Visible main windows of a process with their window class.
pub fn windows_of(pid: u32) -> Vec<(HWND, String)> {
    struct Ctx(u32, Vec<(HWND, String)>);
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> i32 {
        let ctx = unsafe { &mut *(l as *mut Ctx) };
        if pid_of(h) == ctx.0 && unsafe { IsWindowVisible(h) } != 0 {
            let mut buf = [0u16; 128];
            let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), 128) }.max(0) as usize;
            ctx.1.push((h, String::from_utf16_lossy(&buf[..n])));
        }
        1
    }
    let mut ctx = Ctx(pid, vec![]);
    unsafe { EnumWindows(Some(cb), &mut ctx as *mut Ctx as LPARAM) };
    ctx.1
}

pub fn title(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 512) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// Waits for the next refresh of the monitor. false: Windows gives no beat at the moment
pub fn wait_for_refresh() -> bool {
    unsafe { DwmFlush() >= 0 }
}

/// Own window by its title.
pub fn own_window(title: &str) -> Option<HWND> {
    let h = unsafe { FindWindowW(std::ptr::null(), wide(title).as_ptr()) };
    (!h.is_null() && pid_of(h) == std::process::id()).then_some(h)
}

/// A window that covers a monitor exactly grows by one row of pixels onto a side without a neighbouring monitor.
/// Otherwise the graphics driver takes it for exclusive full screen as soon as it lies in front, and every
/// change in and out of that turns the monitor black for a moment.
fn beyond_monitor(r: [i32; 4]) -> [i32; 4] {
    let [x, y, w, hh] = r;
    let free = unsafe {
        let m = MonitorFromPoint(POINT { x: x + w / 2, y: y + hh / 2 }, MONITOR_DEFAULTTONULL);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if m.is_null() || GetMonitorInfoW(m, &mut mi) == 0 {
            return r;
        }
        let b = mi.rcMonitor;
        if [b.left, b.top, b.right - b.left, b.bottom - b.top] != r {
            return r;
        }
        let none = |px: i32, py: i32| MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONULL).is_null();
        // Below, above, right, left: the whole edge must be free
        let edge = |f: &dyn Fn(i32) -> (i32, i32), len: i32| (0..=8).all(|i| {
            let (px, py) = f(i * (len - 1) / 8);
            none(px, py)
        });
        [
            edge(&|i| (x + i, y + hh), w),
            edge(&|i| (x + i, y - 1), w),
            edge(&|i| (x + w, y + i), hh),
            edge(&|i| (x - 1, y + i), hh),
        ]
    };
    grow(r, free)
}

/// One row more towards the first free side (below, above, right, left)
fn grow([x, y, w, h]: [i32; 4], free: [bool; 4]) -> [i32; 4] {
    match free.iter().position(|f| *f) {
        Some(0) => [x, y, w, h + 1],
        Some(1) => [x, y - 1, w, h + 1],
        Some(2) => [x, y, w + 1, h],
        Some(3) => [x - 1, y, w + 1, h],
        _ => [x, y, w, h],
    }
}

/// Position and size of the screen at a point, or of the nearest one
pub fn monitor_rect(x: i32, y: i32) -> [i32; 4] {
    unsafe {
        let m = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(m, &mut i);
        let r = i.rcMonitor;
        [r.left, r.top, r.right - r.left, r.bottom - r.top]
    }
}

/// The given windows from front to back
pub fn z_order(ws: &[HWND]) -> Vec<HWND> {
    let mut out = vec![];
    let mut h = unsafe { GetTopWindow(std::ptr::null_mut()) };
    while !h.is_null() && out.len() < ws.len() {
        if ws.contains(&h) {
            out.push(h);
        }
        h = unsafe { GetWindow(h, GW_HWNDNEXT) };
    }
    out
}

pub fn is_topmost(h: HWND) -> bool {
    unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
}

/// A click does not bring the window to the front
pub fn no_activate(h: HWND) {
    unsafe {
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
    }
}

/// Size of the inner area in pixels
pub fn client_size(h: HWND) -> Option<[i32; 2]> {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    (unsafe { GetClientRect(h, &mut r) } != 0 && r.right > 0 && r.bottom > 0).then_some([r.right, r.bottom])
}

/// The SDR white of the monitor the window is on, if it shows HDR; 1000 stands for 80 nits, the white of an 8-bit capture.
pub fn hdr_white(h: HWND) -> Option<u32> {
    fn header(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, size: usize, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
        DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size as u32, adapterId: adapter, id }
    }
    unsafe {
        let mut mi: MONITORINFOEXW = std::mem::zeroed();
        mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) == 0 {
            return None;
        }
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 {
            return None;
        }
        let mut paths = vec![std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>(); np as usize];
        let mut modes = vec![std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return None;
        }
        for p in &paths[..np as usize] {
            let mut name: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            name.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, size_of_val(&name), p.sourceInfo.adapterId, p.sourceInfo.id);
            if DisplayConfigGetDeviceInfo(&mut name.header) != 0 || name.viewGdiDeviceName != mi.szDevice {
                continue;
            }
            let (adapter, id) = (p.targetInfo.adapterId, p.targetInfo.id);
            let mut color: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = std::mem::zeroed();
            color.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, size_of_val(&color), adapter, id);
            // Bit 1: advanced colour (HDR) is switched on
            if DisplayConfigGetDeviceInfo(&mut color.header) != 0 || color.Anonymous.value & 2 == 0 {
                return None;
            }
            let mut white: DISPLAYCONFIG_SDR_WHITE_LEVEL = std::mem::zeroed();
            white.header = header(DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, size_of_val(&white), adapter, id);
            return (DisplayConfigGetDeviceInfo(&mut white.header) == 0 && white.SDRWhiteLevel >= 1000).then_some(white.SDRWhiteLevel);
        }
        None
    }
}

/// A pipe with a large buffer (reading end, writing end): raw pictures need a lot of throughput
pub fn big_pipe() -> Option<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w) = (std::ptr::null_mut(), std::ptr::null_mut());
    if unsafe { CreatePipe(&mut r, &mut w, std::ptr::null(), 64 << 20) } == 0 {
        return None;
    }
    unsafe { Some((OwnedHandle::from_raw_handle(r), OwnedHandle::from_raw_handle(w))) }
}

/// Same as `place` on Windows
pub fn place_plain(h: HWND, r: [i32; 4]) -> bool {
    place(h, r)
}

/// Sets position and size in pixels. Returns true if the window is already in place.
pub fn place(h: HWND, r: [i32; 4]) -> bool {
    let [x, y, w, hh] = beyond_monitor(r);
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        if (r.left, r.top, r.right - r.left, r.bottom - r.top) == (x, y, w, hh) {
            return true;
        }
        SetWindowPos(h, std::ptr::null_mut(), x, y, w, hh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    false
}

/// Only changes the stacking order: behind `after` or to one of the HWND_* positions.
fn restack(h: HWND, after: HWND) {
    unsafe { SetWindowPos(h, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

pub fn set_topmost(h: HWND, on: bool) {
    restack(h, if on { HWND_TOPMOST } else { HWND_NOTOPMOST });
}

/// Topmost windows stay in front here, even if another program takes the focus
pub fn keep_in_front(_: Win) {}

/// Windows keeps what lies in front of a window out of its recording.
pub fn front_stays_out() -> bool {
    true
}

/// Only needed on Linux: here "always on top" is enough
pub const FLOATS: bool = false;

pub fn float(_: &str, _: [i32; 4]) -> bool {
    false
}

pub fn place_behind(h: HWND, front: HWND) {
    restack(h, front);
}

pub fn raise(h: HWND) {
    restack(h, HWND_TOP);
}

/// Brings a window to the front and gives it the keyboard.
pub fn focus(h: HWND) {
    unsafe {
        let me = GetCurrentThreadId();
        let other = GetWindowThreadProcessId(GetForegroundWindow(), std::ptr::null_mut());
        let attach = other != 0 && other != me && AttachThreadInput(me, other, 1) != 0;
        BringWindowToTop(h);
        SetForegroundWindow(h);
        if attach {
            AttachThreadInput(me, other, 0);
        }
    }
}

pub fn monitor_size(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let m = MonitorFromPoint(POINT { x: x + 1, y: y + 1 }, MONITOR_DEFAULTTOPRIMARY);
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(m, &mut i);
        (i.rcMonitor.right - i.rcMonitor.left, i.rcMonitor.bottom - i.rcMonitor.top)
    }
}

/// The EXE registered in Windows for .vpx files.
pub fn registered_vpx() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let key = wide(r"VPinballX.Table\shell\open\command");
    let err = unsafe {
        RegGetValueW(HKEY_CLASSES_ROOT, key.as_ptr(), std::ptr::null(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len)
    };
    if err != 0 {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..len as usize / 2]);
    let exe = s.trim_start().strip_prefix('"')?.split('"').next()?.to_string();
    Path::new(&exe).is_file().then_some(exe)
}

pub fn ui_font(bold: bool) -> PathBuf {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into())).join("Fonts");
    dir.join(if bold { "segoeuib.ttf" } else { "segoeui.ttf" })
}

/// The folder with our own settings lies here
pub fn config_base() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
}

/// VPX creates its folder "VPinballX" here
pub fn vpx_prefs_base() -> PathBuf {
    config_base()
}

/// Starts a program without a console window
pub fn hide_console(c: &mut std::process::Command, low_priority: bool) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(CREATE_NO_WINDOW | if low_priority { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
}

pub fn is_program(p: &Path) -> bool {
    p.is_file()
}

/// Share of a window in percent that lies within `area`
pub fn overlap_percent(h: HWND, [x, y, w, hh]: [i32; 4]) -> i64 {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    let a = (r.right.min(x + w) - r.left.max(x)).max(0) as i64 * (r.bottom.min(y + hh) - r.top.max(y)).max(0) as i64;
    let own = (r.right - r.left) as i64 * (r.bottom - r.top) as i64;
    if own > 0 { a * 100 / own } else { 0 }
}

/// If the program is already running, its window comes to the front.
pub fn bring_running_to_front(title: &str) -> bool {
    let h = unsafe { FindWindowW(std::ptr::null(), wide(title).as_ptr()) };
    if h.is_null() {
        return false;
    }
    focus(h);
    true
}

/// Our window as the owner of a file dialog, so that the dialog is sure to lie in front of it
pub struct DialogOwner(std::num::NonZeroIsize);

pub fn dialog_owner(title: &str) -> Option<DialogOwner> {
    std::num::NonZeroIsize::new(own_window(title)? as isize).map(DialogOwner)
}

impl HasWindowHandle for DialogOwner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // The window exists as long as the program runs
        Ok(unsafe { WindowHandle::borrow_raw(Win32WindowHandle::new(self.0).into()) })
    }
}

impl HasDisplayHandle for DialogOwner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

#[cfg(test)]
mod tests {
    use super::grow;

    #[test]
    fn grows_onto_a_free_side() {
        let r = [0, 0, 3840, 2160];
        assert_eq!(grow(r, [true, true, true, true]), [0, 0, 3840, 2161]);
        assert_eq!(grow(r, [false, true, false, false]), [0, -1, 3840, 2161]);
        assert_eq!(grow(r, [false, false, true, true]), [0, 0, 3841, 2160]);
        assert_eq!(grow(r, [false, false, false, true]), [-1, 0, 3841, 2160]);
        assert_eq!(grow(r, [false; 4]), r);
    }
}
