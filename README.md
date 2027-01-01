<img src="assets/logo.svg" width="128" align="right" alt="">

# VPX Loader

[Deutsch](README_de.md)

Frontend for Visual Pinball X 10.9, built like the embedded frontend, plus **playlists** and **loading videos**.

![Table selection, the versions of a table and the menu](assets/screenshots/loader_en.jpg)

## Getting started

Download the package for Windows or Linux from the [release page](https://github.com/mkl66/vpx_loader/releases), unpack it
into a folder of its own and start `vpx_loader`. At the first start, the program takes over the tables folders, theme,
sorting, jukebox and sound settings from `VPinballX.ini`. It reads the window positions and the key mapping from there at
every start. VPX Loader itself never changes that file. In cabinet mode, the screens of its windows are black around them,
so that no desktop shows through, for example below the backglass.

The menu is available in English and German (*Menu › Options › Language*). The first start uses the language of the system.

All paths are in *Menu › Options*, and Enter opens the file dialog for each: `VPinballX.exe`, `VPinballX.ini`, `ffmpeg.exe`,
*Media folder for playlists* and *Add tables folder*. If you choose another INI file, its windows, keys and sound device
apply at once, and VPX starts with `-Ini <file>`. *Use default* switches back. Themes come from `assets\frontend` next to VPX.

The main page shows **Version** and **Released** for each table. Both come from the table file (table info in VPX). If the
author has not entered a release date, it says "unknown" together with the date the table was saved. Below that are your own
**playlists** that contain the table.

Both can be changed in *Menu › Table › Table info*. The loader writes them to the `.info` file of the table (`Version` and
`ReleaseDate` in the section `Info`), and there they come before the table file, which itself stays unchanged. An empty entry
shows the values of the table file again.

If several tables lie in one folder, each has its own `<table file>.info`, and changes only apply to that table. If the file is
missing, the loader creates it at the first change or launch. Otherwise VPX would use `<folder>.info` and count the games there.

If a playfield video does not match the screen because it was recorded for another resolution, use *Menu › View › Playfield
scaling*: *stretch* shows the whole picture but distorts it, *fit* keeps the proportions and fills the border with a blurred
copy, and *fill* cuts off what does not fit. *as theme* leaves it to the theme.

Videos run at up to 60 fps, on Windows in step with the monitor. If there are several files of one kind, videos come before
pictures and `mp4` before `f4v`/`flv`.

Videos and sound need [**ffmpeg**](https://ffmpeg.org/download.html) 4.4 or newer (in the PATH, next to the program or
selected in *Options*). Recording during the game needs version 8.1 on Windows.

Your own data is in `%APPDATA%\vpx_loader`, on Linux in `~/.config/vpx_loader`: `config.json` and `playlists.json`.

### Linux

- The program runs on X11, and on XWayland under Wayland. Only there can it arrange its own windows and tell the left shift
  key from the right one.
- It needs `ffmpeg` as well as ALSA and udev (`libasound2`, `libudev1`), which are already present almost everywhere.
- It looks for the VPX settings in `~/.local/share/VPinballX/10.9` and for `VPinballX_BGFX` in the PATH. Both can be changed
  in *Menu › Options*.
- VPX is started on X11 as well (`SDL_VIDEO_DRIVER=x11,wayland`), because under Wayland no other program sees its windows and
  keys: F10 and recordings would not work. VPX has no HDR then. If you set `SDL_VIDEO_DRIVER` yourself, for example to
  `wayland`, your value counts.

## Keys

Your own key mapping in VPX is added to the fixed keys.

| Key | Effect |
|---|---|
| Left/right Shift (flippers), arrows | browse; gets faster while held |
| Left/right Ctrl (magna) | to the next letter, year, manufacturer … depending on the sorting |
| Enter | start the table, open the playlist or go back |
| **F10**, Space, 1 (start) | menu |
| **P**, B (extra ball) | **choose a playlist** |
| **Page up/down**, arrows across the wheel | **to the previous/next playlist** |
| F | favorite on/off |
| **M** | **show logo, flyer and help** of the table, also in *Menu › Table* |
| Esc | one level back, quits on the top level |
| **F10** during the game | **capture media**, stops a running capture |

Mouse, touch and gamepad work too.

The menu and the window for capturing media are operated with the mouse or these keys, plus Enter, Space and Esc:

| Key in the menu | Effect |
|---|---|
| Left Shift, arrow left | decrease the value; on the tab bar, to the tab on the left |
| Right Shift, arrow right | increase the value; on the tab bar, to the tab on the right |
| Left Ctrl, arrow up | one row up |
| Right Ctrl, arrow down | one row down |

The tab bar lies above the first row.

### Logo, flyer and help

M shows the additional pictures of a table in full size. They lie in its `medias` folder like all other media, with the type in
front of the name of the table file: `(Logo)`, `(Flyer)`, `(GameHelp)` or `(Help)`, `(GameInfo)` or `(Info)`, for example
`(Flyer) <table file>.png`. More pages follow the type: `(Flyer 2)`. Left/right browses, Esc closes.

### Your own names for the media

`media_names` in `config.json` says which name in parentheses belongs to which media type. That way you can use existing
collections without renaming the files:

```json
"media_names": {
  "wheel": ["Wheel"],
  "scoreview": ["FullDMD", "ScoreView"]
}
```

Of several names, the first one with a file counts. A file with the name of the table always comes before one with the name of
the folder, though. Logo, flyer, help and info show the files of all their names. The types are `wheel`, `playfield`,
`backglass`, `scoreview`, `topper`, `loading`, `audio`, `audiolaunch`, `logo`, `flyer`, `gamehelp` and `gameinfo`. If a type is
missing, the usual names apply, and an empty list turns it off. Upper and lower case do not matter. Recordings get the first
name.

Only edit the file while the loader is closed, because the loader writes it itself. If it cannot read the file, for example
because a comma is missing, it starts with new settings and keeps the old file as `config.defekt.json`.

## Several tables in one folder

If several versions of a table lie in one folder, *All tables* only shows the **main table**, as a stack with the number of
versions. Enter opens a second wheel with all of them. The main table is selected, so a second Enter launches it. Browsing
selects another version, and Esc leads back.

The main table is the one named like its folder. *Menu › Table › Main table of the folder* chooses another one. Without a main
table, the folder counts as a collection of different tables, and all of them are listed. In the favorites, your own playlists,
*Recently played* and *Most played*, every version stands for itself. A filter shows the group as soon as one version matches.
*Menu › View › Group tables of a folder* turns all of this off.

## Playlists

- The top level has three places: *All tables*, *Playlists* and *Favorites*. *Playlists* contains your own lists, followed by
  *Recently played* and *Most played*.
- *All tables* always contains every existing table and cannot be changed.
- At the start, the program continues at the table and in the list where you left it.
- Your own lists form a tree: every playlist can contain tables and sublists.
- The wheel shows *Back* first, then the sublists, then the tables.
- *Menu › Table › Add to playlist* creates lists and adds or removes the selected table.
- *Menu › Playlists* shows the tree and changes it directly:

  | Operation | Effect on the marked playlist |
  |---|---|
  | Double click | change the name |
  | Page up/down | position on its level |
  | Left Shift, arrow left | one level up, after its former parent list |
  | Right Shift, arrow right | one level down, into the list above it |
  | Ins | new sublist; on a fixed list, a new playlist directly under *Playlists* |
  | Del | delete, press twice. Sublists move up one level |
  | Enter | open the playlist |
  | Space, right click | assign media, order (page up/down) and remove tables |
- The filter in *View* applies everywhere, also to *All tables*. You can filter by favorites, type (Solid State,
  Electromechanical, Original), tag, manufacturer and decade. The type comes from the `.info` (*Type*). If "Original" is the
  manufacturer in the `.info` or in the file name, the table counts as Original. Without an entry, tables from 1977 on count
  as Solid State and older ones as Electromechanical.
- The list remembers the path relative to the tables folder. Missing tables stay in the list.

### Media for playlists and navigation

They are in the folder `Frontend Media`, laid out as in PinUP Popper. The program looks for it next to itself, then near VPX
(`D:\VPin\Frontend Media` for a VPX in `D:\VPin\bin`); otherwise the folder from *Menu › Options* applies.

| Subfolder | Used while the list is selected in the wheel |
|---|---|
| `Wheel`, then `System` | picture in the wheel |
| `PlayField`, `GameHelp` | background and instructions in the theme |
| `BackGlass`, `DMD`, `Topper` | backglass, score view and topper windows |
| `Audio` | music |
| `AudioLaunch` | sound when the list is opened |
| `Loading` | loading video for tables started from this list that have none of their own |

- A file with the name of the playlist is used automatically, with or without `pl_`, for example `pl_Williams.png`. An `s` at
  the end does not matter if nothing else fits. If the list exists several times, the full path helps:
  `Solid State - Williams.png`.
- Navigation: `goback`, `All`, `playlist`, `pl_favs`, `pl_mostrecent`, `pl_mostplayed`.
- To change an assignment, press Space on the list and choose *Media*; for the fixed entries there is also *Menu › Playlists ›
  Navigation media*. Each kind offers *Automatic by name*, *None*, the files of the subfolder with a preview, and the file
  dialog.
- Without a file of its own, a list shows the media of its first table and a built-in wheel with its name.

## Loading videos

The video runs in the playfield window until VPX reports `Startup done` in its log, and repeats if necessary. Landscape videos
are rotated in a portrait window. The program looks for the video in this order:

1. `medias\(Loading) <table file>.mp4`, then `medias\(Loading) <folder>.mp4`
2. the loading video of the open playlist, otherwise that of the list above it
3. more folders from *Menu › Loading*, also with file names without `(Loading)` as in PinUP Popper
4. the fallback video from *Menu › Loading*

Without a video, the loading screen of VPX appears. Esc cancels the launch. With *Minimum time*, the video runs longer than VPX
needs for loading; the finished table can then already be heard, and Enter skips the rest.

## Capturing media

F10 opens a small window in front of the running table. It offers the screens that VPX shows in windows of their own (playfield,
backglass, score view, topper), a video or a still image, and the length. The game keeps running meanwhile.

- The files go into the `medias` folder of the table, for example `(Playfield) <table file>.mp4`, in the size of the window and
  with 60 fps, without sound.
- Existing files are only replaced after a second Enter and go to the recycle bin.
- F10 stops early. If the table is closed, the recording up to then is kept.
- A small display in front of the table shows how long the recording has been running and then whether it was saved. It is not
  in the recording. On Linux it needs Wayland or a compositor.
- If the table runs in the desktop view, its recording is not turned into the portrait playfield of the theme. Recordings made
  before version 1.3.4 have to be made again for this.
- On a screen with HDR, the recording is converted so that the SDR white of Windows becomes white, as on a screen without HDR.
  It is then at most as large as 1920 × 1080 (a 4K playfield is recorded at 1920 × 1080), otherwise 60 fps would not keep up.
- VPX also reacts to F10 itself: it switches the 3D mode and briefly redraws the table. *Menu › Options* offers F4 to F9 instead.

## Not included

VR, VPX's own media capture in attract mode, engine and plugin settings are only available in VPX itself.

## Building

```
cargo build --release
cargo test
```

On Linux this needs the packages `libasound2-dev`, `libudev-dev` and `pkg-config`. GitHub builds both versions only
for a version tag such as `v1.0.0` and publishes them as a release.

`vpx_loader --config-dir FOLDER --prefs FOLDER --window X,Y,W,H` helps with testing with separate settings.

## License

[GPL-3.0](LICENSE)
