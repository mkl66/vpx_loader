//! Turns the whole display by quarter turns, like VPX does on a cabinet whose playfield screen lies in landscape for Windows.
//! The interface is laid out in the turned area; at the end of the frame its shapes are turned onto the screen.

use crate::config::Ini;
use eframe::egui::{self, Event, LayerId, Pos2, Rect, Shape, Vec2, pos2, vec2};
use eframe::epaint::{Primitive, TessellationOptions, Tessellator};

/// Clockwise quarter turns of the playfield content, as in VPX (ViewSetup::GetRotation)
pub fn playfield_turns(ini: &Ini, size: [i32; 2]) -> u8 {
    let (view, default_mode, follows_display) = match ini.num("Player", "BGSet", 0.0) as i32 {
        1 => ("Cab", 2.0, true),
        2 => ("FSS", 1.0, false),
        _ => ("DT", 1.0, false),
    };
    let rotation = ini.num("TableOverride", &format!("View{view}Rotation"), 0.0);
    let turns = if rotation.is_finite() { ((rotation / 90.0).round() as i64).rem_euclid(4) } else { 0 };
    // The "Window" view mode turns with the screen; the others only on a cabinet, and only without a rotation of their own
    let window_mode = ini.num("TableOverride", &format!("View{view}Mode"), default_mode) as i32 == 2;
    let landscape = size[0] >= size[1];
    if window_mode || (follows_display && turns == 0) { ((turns + if landscape { 3 } else { 0 }) % 4) as u8 } else { turns as u8 }
}

/// Clockwise quarter turns of a backglass, score view or topper ("0", "90", "180", "270" or their index)
pub fn output_turns(ini: &Ini, name: &str) -> u8 {
    let v = ini.num(name, &format!("{name}Rotation"), 0.0) as i64;
    (if v >= 90 { v / 90 } else { v }).rem_euclid(4) as u8
}

/// Size of the turned area
pub fn logical(size: Vec2, turns: u8) -> Vec2 {
    if turns % 2 == 1 { vec2(size.y, size.x) } else { size }
}

/// Point of the turned area → point of the screen with the given size
pub fn to_screen(p: Pos2, screen: Vec2, turns: u8) -> Pos2 {
    match turns % 4 {
        1 => pos2(screen.x - p.y, p.x),
        2 => pos2(screen.x - p.x, screen.y - p.y),
        3 => pos2(p.y, screen.y - p.x),
        _ => p,
    }
}

fn from_screen(p: Pos2, screen: Vec2, turns: u8) -> Pos2 {
    match turns % 4 {
        1 => pos2(p.y, screen.x - p.x),
        2 => pos2(screen.x - p.x, screen.y - p.y),
        3 => pos2(screen.y - p.y, p.x),
        _ => p,
    }
}

fn turn_vec(v: Vec2, turns: u8) -> Vec2 {
    (0..turns % 4).fold(v, |v, _| vec2(v.y, -v.x))
}

pub fn rect_to_screen(r: Rect, screen: Vec2, turns: u8) -> Rect {
    Rect::from_two_pos(to_screen(r.min, screen, turns), to_screen(r.max, screen, turns))
}

/// Mouse and touch of the screen into the turned area
pub fn input(raw: &mut egui::RawInput, turns: u8) {
    let Some(screen) = raw.screen_rect.filter(|_| turns % 4 != 0) else { return };
    let size = screen.size();
    raw.screen_rect = Some(Rect::from_min_size(screen.min, logical(size, turns)));
    let p = |q: Pos2| screen.min + from_screen(q - screen.min.to_vec2(), size, turns).to_vec2();
    for e in &mut raw.events {
        match e {
            Event::PointerMoved(q) | Event::PointerButton { pos: q, .. } | Event::Touch { pos: q, .. } => *q = p(*q),
            Event::MouseMoved(d) | Event::MouseWheel { delta: d, .. } => *d = turn_vec(*d, turns),
            _ => {}
        }
    }
}

/// Turns everything drawn in this frame of the current window onto the screen. `area` is the turned area.
pub fn shapes(ctx: &egui::Context, area: Rect, turns: u8) {
    if turns % 4 == 0 {
        return;
    }
    let screen = logical(area.size(), turns);
    // Without the order of the areas, egui sorts by kind of layer: panels, then windows in front of them, then tooltips.
    // Each kind has only one layer here.
    let to_global = ctx.memory(|m| m.to_global.clone());
    let shapes = ctx.graphics_mut(|g| g.drain(&[], &to_global));
    let font_size = ctx.fonts(|f| f.font_image_size());
    let mut t = Tessellator::new(ctx.pixels_per_point(), TessellationOptions::default(), font_size, vec![]);
    let place = |q: Pos2| area.min + to_screen(q - area.min.to_vec2(), screen, turns).to_vec2();
    let primitives = t.tessellate_shapes(shapes);
    ctx.graphics_mut(|g| {
        let list = g.entry(LayerId::background());
        for p in primitives {
            if let Primitive::Mesh(mut m) = p.primitive {
                for v in &mut m.vertices {
                    v.pos = place(v.pos);
                }
                let clip = Rect::from_two_pos(place(p.clip_rect.min), place(p.clip_rect.max));
                list.add(clip, Shape::mesh(m));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_vpx() {
        let ini = |s: &str| Ini::parse(s);
        // A cabinet screen in landscape turns by 270°, as the frontend of VPX does
        assert_eq!(playfield_turns(&ini("[Player]\nBGSet = 1\n"), [1920, 1080]), 3);
        assert_eq!(playfield_turns(&ini("[Player]\nBGSet = 1\n"), [1080, 1920]), 0);
        assert_eq!(playfield_turns(&ini("[Player]\nBGSet = 1\n[TableOverride]\nViewCabRotation = 180\n"), [1920, 1080]), 1);
        assert_eq!(playfield_turns(&ini("[Player]\nBGSet = 1\n[TableOverride]\nViewCabMode = 1\nViewCabRotation = 90\n"), [1920, 1080]), 1);
        assert_eq!(playfield_turns(&ini("[Player]\nBGSet = 0\n"), [1920, 1080]), 0);
        assert_eq!(output_turns(&ini("[Backglass]\nBackglassRotation = 2\n"), "Backglass"), 2);
        assert_eq!(output_turns(&ini("[Topper]\nTopperRotation = \n"), "Topper"), 0);
    }

    #[test]
    fn there_and_back() {
        let s = vec2(1920.0, 1080.0);
        for k in 0..4 {
            let p = pos2(100.0, 30.0);
            let l = logical(s, k);
            assert_eq!(from_screen(to_screen(p, s, k), s, k), p, "{k}");
            // The corners of the turned area land on corners of the screen
            assert!(rect_to_screen(Rect::from_min_size(Pos2::ZERO, l), s, k).size() == s);
        }
        // 270°: the top of the interface lies on the left side
        assert_eq!(to_screen(pos2(0.0, 0.0), s, 3), pos2(0.0, 1080.0));
    }
}
