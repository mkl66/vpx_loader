#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod capture;
mod config;
mod details;
mod extras;
mod groups;
mod input;
mod launcher;
mod library;
mod listmedia;
mod media;
mod menu;
mod playlists;
mod rotate;
mod theme;
mod view;
#[cfg(windows)]
mod win;
#[cfg(not(windows))]
#[path = "win_x11.rs"]
mod win;

use eframe::egui;
use std::path::PathBuf;

const HELP: &str = "VPX Loader\n
--config-dir FOLDER   Folder for config.json and playlists.json (default: %APPDATA%\\vpx_loader, on Linux ~/.config/vpx_loader)
--prefs FOLDER        Settings folder of VPX, passed on as -PrefPath
--window X,Y,W,H      Window position in pixels instead of the values from VPinballX.ini";

pub struct Args {
    pub config_dir: PathBuf,
    pub prefs: Option<PathBuf>,
    pub window: Option<[i32; 4]>,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args { config_dir: win::config_base().join("vpx_loader"), prefs: None, window: None };
    let mut args = args;
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a}: value missing"));
        match a.as_str() {
            "--config-dir" => out.config_dir = value()?.into(),
            // VPX starts in its own folder, where a relative path would mean another place
            "--prefs" => out.prefs = Some(std::path::absolute(value()?).map_err(|e| e.to_string())?),
            "--window" => {
                let v: Vec<i32> = value()?.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                out.window = Some(v.try_into().map_err(|_| "--window needs X,Y,W,H")?);
            }
            _ => return Err(HELP.into()),
        }
    }
    Ok(out)
}

fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            rfd::MessageDialog::new().set_title(app::TITLE).set_description(e).show();
            return;
        }
    };
    if win::bring_running_to_front(app::TITLE) {
        return;
    }
    let logo = image::load_from_memory(include_bytes!("../assets/logo.png")).map(|i| i.to_rgba8()).unwrap_or_default();
    let icon = egui::IconData { width: logo.width(), height: logo.height(), rgba: logo.into_raw() };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title(app::TITLE).with_icon(icon).with_decorations(false).with_inner_size([800.0, 600.0]),
        // Several windows would otherwise wait for the screen refresh one after another
        vsync: false,
        ..Default::default()
    };
    let r = eframe::run_native(app::TITLE, options, Box::new(|cc| Ok(Box::new(app::App::new(&cc.egui_ctx, args)))));
    if let Err(e) = r {
        rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(app::TITLE).set_description(e.to_string()).show();
    }
}
