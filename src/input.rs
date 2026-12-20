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
    Tree(Tree),
}

/// Ctrl commands in the playlist tree
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tree {
    Up,
    Down,
    Out,
    In,
    New,
    Delete,
}

/// Keys together with Ctrl; "+" also exists on the number pad
const CHORDS: [(i32, Act); 7] = [
    (0x26, Act::Tree(Tree::Up)),
    (0x28, Act::Tree(Tree::Down)),
    (0x25, Act::Tree(Tree::Out)),
    (0x27, Act::Tree(Tree::In)),
    (0xBB, Act::Tree(Tree::New)),
    (0x6B, Act::Tree(Tree::New)),
    (0x2E, Act::Tree(Tree::Delete)),
];

impl Act {
    fn repeats(self) -> bool {
        !matches!(self, Act::Play | Act::Menu | Act::Back | Act::Lists | Act::Favorite | Act::Tree(Tree::New | Tree::Delete))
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
    /// Ctrl is being held in the playlist tree
    ctrl: bool,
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
            (0x7B, Act::Menu),
            (0x1B, Act::Back),
            (0x21, Act::ListPrev),
            (0x22, Act::ListNext),
            (0x50, Act::Lists),
            (0x46, Act::Favorite),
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
            ("InGameUI", 0x7B, Act::Menu),
        ] {
            let m = mapped(ini.get("Input", &format!("Mapping.{name}")));
            for vk in if m.is_empty() { vec![default] } else { m } {
                if !keys.iter().any(|(k, _)| *k == vk) {
                    keys.push((vk, act));
                }
            }
        }
        Self { keys, held: HashMap::new(), blocked: vec![], focused: false, ctrl: false, pad: gilrs::Gilrs::new().ok() }
    }

    /// While Ctrl is held, returns the commands of the playlist tree instead of the usual mapping.
    fn chord(&mut self, tree: bool, down: &dyn Fn(i32) -> bool) -> Option<Vec<Act>> {
        // AltGr also reports itself as Ctrl
        let alt = down(0xA4) || down(0xA5);
        if tree && !alt && (down(0xA2) || down(0xA3)) {
            self.ctrl = true;
            return Some(CHORDS.iter().filter(|(k, _)| down(*k) && !self.blocked.contains(k)).map(|c| c.1).collect());
        }
        if std::mem::take(&mut self.ctrl) {
            // Arrows still held must not move the marker now
            self.blocked.extend(self.keys.iter().chain(&CHORDS).map(|k| k.0).filter(|k| down(*k)));
        }
        None
    }

    /// All actions triggered in this frame. `tree`: the playlist tree is open.
    pub fn poll(&mut self, tree: bool) -> Vec<Act> {
        while self.pad.as_mut().and_then(|p| p.next_event()).is_some() {}
        if !win::we_are_foreground() {
            self.reset();
            return vec![];
        }
        if !self.focused {
            self.focused = true;
            self.blocked = self.keys.iter().chain(&CHORDS).map(|k| k.0).filter(|k| win::key_down(*k)).collect();
        }
        self.blocked.retain(|k| win::key_down(*k));
        if let Some(acts) = self.chord(tree, &win::key_down) {
            return self.step(&acts, Instant::now());
        }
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
        self.ctrl = false;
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
    fn ctrl_in_the_tree() {
        let mut i = Input { keys: vec![(0x26, Act::Up), (0xA2, Act::GroupPrev)], held: HashMap::new(), blocked: vec![], focused: true, ctrl: false, pad: None };
        // Outside the tree everything stays as mapped
        assert_eq!(i.chord(false, &|k| k == 0xA2), None);
        // Ctrl+arrow; arrows still held afterwards are blocked
        assert_eq!(i.chord(true, &|k| k == 0xA2), Some(vec![]));
        assert_eq!(i.chord(true, &|k| k == 0xA2 || k == 0x26), Some(vec![Act::Tree(Tree::Up)]));
        assert_eq!(i.chord(true, &|k| k == 0x26), None);
        assert!(i.blocked.contains(&0x26));
        i.blocked.clear();
        assert_eq!(i.chord(true, &|k| k == 0x26), None);
        assert!(i.blocked.is_empty());
        assert_eq!(i.chord(true, &|k| k == 0xA3 || k == 0x6B), Some(vec![Act::Tree(Tree::New)]));
        // AltGr is not Ctrl
        assert_eq!(i.chord(true, &|k| k == 0xA2 || k == 0xA5 || k == 0xBB), None);
    }

    #[test]
    fn repeat_accelerates() {
        let mut i = Input { keys: vec![], held: HashMap::new(), blocked: vec![], focused: true, ctrl: false, pad: None };
        let t = Instant::now();
        let ms = |m| t + Duration::from_millis(m);
        assert_eq!(i.step(&[Act::Next, Act::Play], ms(0)), [Act::Next, Act::Play]);
        assert!(i.step(&[Act::Next, Act::Play], ms(200)).is_empty());
        assert_eq!(i.step(&[Act::Next, Act::Play], ms(410)), [Act::Next]);
        let n = (420..5000).step_by(10).filter(|m| !i.step(&[Act::Next, Act::Play], ms(*m)).is_empty()).count();
        assert!(n > 50, "{n}");
    }
}
