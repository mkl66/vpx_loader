//! Keyboard (with separate left and right shift/ctrl keys) and gamepad as actions.

use crate::config::Ini;
use crate::win;
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Act {
    Prev,
    Next,
    GroupPrev,
    GroupNext,
    Up,
    Down,
    Left,
    Right,
    Play,
    Menu,
    Back,
    ListPrev,
    ListNext,
    Lists,
    Favorite,
    Extras,
    Tree(Tree),
}

/// Commands in the playlist tree
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tree {
    Up,
    Down,
    Out,
    In,
    New,
    Delete,
}

impl Act {
    /// In the menus, the flipper keys work like left/right and the magna keys like up/down.
    pub fn in_menu(self) -> Self {
        match self {
            Act::Prev => Act::Left,
            Act::Next => Act::Right,
            Act::GroupPrev => Act::Up,
            Act::GroupNext => Act::Down,
            a => a,
        }
    }
}

impl Act {
    fn repeats(self) -> bool {
        !matches!(self, Act::Play | Act::Menu | Act::Back | Act::Lists | Act::Favorite | Act::Extras | Act::Tree(Tree::New | Tree::Delete))
    }
}

/// SDL scancode → virtual Windows key
fn vk_from_sdl(c: u32) -> Option<i32> {
    Some(match c {
        4..=29 => 0x41 + c as i32 - 4,
        30..=38 => 0x31 + c as i32 - 30,
        39 => 0x30,
        40 | 88 => 0x0D,
        41 => 0x1B,
        42 => 0x08,
        43 => 0x09,
        44 => 0x20,
        58..=69 => 0x70 + c as i32 - 58,
        73 => 0x2D,
        74 => 0x24,
        75 => 0x21,
        76 => 0x2E,
        77 => 0x23,
        78 => 0x22,
        79 => 0x27,
        80 => 0x25,
        81 => 0x28,
        82 => 0x26,
        89..=97 => 0x61 + c as i32 - 89,
        98 => 0x60,
        224 => 0xA2,
        225 => 0xA0,
        226 => 0xA4,
        228 => 0xA3,
        229 => 0xA1,
        230 => 0xA5,
        _ => return None,
    })
}

/// Keys from an entry like "Key;225 | Key;30"
fn mapped(v: &str) -> Vec<i32> {
    v.split("Key;")
        .skip(1)
        .filter_map(|s| vk_from_sdl(s.chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()?))
        .collect()
}

struct Held {
    since: Instant,
    next: Instant,
}

pub struct Input {
    keys: Vec<(i32, Act)>,
    held: HashMap<Act, Held>,
    /// Keys already held when the focus arrives only count after their release
    blocked: Vec<i32>,
    focused: bool,
    pad: Option<gilrs::Gilrs>,
}

impl Input {
    pub fn new(ini: &Ini) -> Self {
        // Fixed keys; the mapping of VPX is added to them
        let mut keys = vec![
            (0x25, Act::Left),
            (0x27, Act::Right),
            (0x26, Act::Up),
            (0x28, Act::Down),
            (0x0D, Act::Play),
            (0x20, Act::Menu),
            (0x79, Act::Menu),
            (0x1B, Act::Back),
            (0x21, Act::ListPrev),
            (0x22, Act::ListNext),
            (0x50, Act::Lists),
            (0x46, Act::Favorite),
            (0x4D, Act::Extras),
            (0x2D, Act::Tree(Tree::New)),
            (0x2E, Act::Tree(Tree::Delete)),
        ];
        for (name, default, act) in [
            ("LeftFlipper", 0xA0, Act::Prev),
            ("RightFlipper", 0xA1, Act::Next),
            ("LeftMagna", 0xA2, Act::GroupPrev),
            ("RightMagna", 0xA3, Act::GroupNext),
            ("LaunchBall", 0x0D, Act::Play),
            ("Start", 0x31, Act::Menu),
            ("ExtraBall", 0x42, Act::Lists),
            ("ExitGame", 0x1B, Act::Back),
        ] {
            let m = mapped(ini.get("Input", &format!("Mapping.{name}")));
            for vk in if m.is_empty() { vec![default] } else { m } {
                if !keys.iter().any(|(k, _)| *k == vk) {
                    keys.push((vk, act));
                }
            }
        }
        Self { keys, held: HashMap::new(), blocked: vec![], focused: false, pad: gilrs::Gilrs::new().ok() }
    }

    /// All actions triggered in this frame.
    pub fn poll(&mut self) -> Vec<Act> {
        while self.pad.as_mut().and_then(|p| p.next_event()).is_some() {}
        if !win::we_are_foreground() {
            self.reset();
            return vec![];
        }
        if !self.focused {
            self.focused = true;
            self.blocked = self.keys.iter().map(|k| k.0).filter(|k| win::key_down(*k)).collect();
        }
        self.blocked.retain(|k| win::key_down(*k));
        let pressed = |k: &i32| !self.blocked.contains(k) && win::key_down(*k);
        let mut down: Vec<Act> = self.keys.iter().filter(|(k, _)| pressed(k)).map(|k| k.1).collect();
        if let Some(pad) = &self.pad {
            use gilrs::Button::*;
            const BUTTONS: [(gilrs::Button, Act); 13] = [
                (LeftTrigger, Act::Prev),
                (RightTrigger, Act::Next),
                (LeftTrigger2, Act::GroupPrev),
                (RightTrigger2, Act::GroupNext),
                (DPadLeft, Act::Left),
                (DPadRight, Act::Right),
                (DPadUp, Act::Up),
                (DPadDown, Act::Down),
                (South, Act::Play),
                (Start, Act::Menu),
                (East, Act::Back),
                (North, Act::Lists),
                (West, Act::Favorite),
            ];
            for (_, g) in pad.gamepads() {
                down.extend(BUTTONS.iter().filter(|(b, _)| g.is_pressed(*b)).map(|b| b.1));
            }
        }
        self.step(&down, Instant::now())
    }

    fn step(&mut self, down: &[Act], now: Instant) -> Vec<Act> {
        self.held.retain(|a, _| down.contains(a));
        let mut out = vec![];
        for &a in down {
            match self.held.get_mut(&a) {
                None => {
                    self.held.insert(a, Held { since: now, next: now + Duration::from_millis(400) });
                    out.push(a);
                }
                Some(h) if a.repeats() && now >= h.next => {
                    // Holding keeps browsing and gets faster
                    let t = (now - h.since).as_secs_f32();
                    h.next = now + Duration::from_secs_f32((0.16 - t * 0.03).max(0.04));
                    out.push(a);
                }
                _ => {}
            }
        }
        out
    }

    /// Is any of the mapped keys down?
    pub fn any_down(&self) -> bool {
        self.keys.iter().any(|k| win::key_down(k.0))
    }

    /// Drops pressed keys, for example after a text input.
    pub fn reset(&mut self) {
        self.focused = false;
        self.held.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapping() {
        assert_eq!(mapped("Key;225 | Key;30"), [0xA0, 0x31]);
        assert!(mapped("SDLJoy_1;3").is_empty());
    }

    #[test]
    fn f10_opens_the_menu() {
        let i = Input::new(&Ini::default());
        let act = |k| i.keys.iter().find(|(v, _)| *v == k).map(|k| k.1);
        assert_eq!((act(0x79), act(0x7B)), (Some(Act::Menu), None));
        assert_eq!([0xA0, 0xA1, 0xA2, 0xA3].map(|k| act(k).unwrap().in_menu()), [Act::Left, Act::Right, Act::Up, Act::Down]);
    }

    #[test]
    fn repeat_accelerates() {
        let mut i = Input { keys: vec![], held: HashMap::new(), blocked: vec![], focused: true, pad: None };
        let t = Instant::now();
        let ms = |m| t + Duration::from_millis(m);
        assert_eq!(i.step(&[Act::Next, Act::Play], ms(0)), [Act::Next, Act::Play]);
        assert!(i.step(&[Act::Next, Act::Play], ms(200)).is_empty());
        assert_eq!(i.step(&[Act::Next, Act::Play], ms(410)), [Act::Next]);
        let n = (420..5000).step_by(10).filter(|m| !i.step(&[Act::Next, Act::Play], ms(*m)).is_empty()).count();
        assert!(n > 50, "{n}");
    }
}
