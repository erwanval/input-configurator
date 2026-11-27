//! Keyboard navigation prototype. iced 0.14 gives focus only to text inputs and text editors
//! (`Focusable`), with no Tab handling of its own; buttons have no focused state. So the app keeps
//! its own focus: an ordered list of targets per screen, Tab / Shift+Tab to move, arrows inside a
//! group, Enter / Space to activate, Esc to leave, and the styles draw an accent ring.

use iced::keyboard::{self, Key, key::Named};
use iced::widget::button;
use iced::{Border, Theme};
use t0_core::{ActionKind, Behaviour, Palette};

use crate::style::c;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    Device(usize),
    Tile(ActionKind),
    Beh(Behaviour),
    Profile(u32),
}

impl Focus {
    fn group(self) -> u8 {
        match self {
            Focus::Device(_) => 0,
            Focus::Tile(_) => 1,
            Focus::Beh(_) => 2,
            Focus::Profile(_) => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Next,
    Prev,
    Activate,
    Up,
    Down,
    Left,
    Right,
    Escape,
}

/// Keys that navigate. Only keys no widget took reach here (a focused text input keeps its own).
pub fn nav_of(ev: keyboard::Event) -> Option<Nav> {
    let keyboard::Event::KeyPressed { key: Key::Named(n), modifiers, .. } = ev else { return None };
    if modifiers.control() || modifiers.alt() {
        return None;
    }
    Some(match n {
        Named::Tab if modifiers.shift() => Nav::Prev,
        Named::Tab => Nav::Next,
        Named::Enter | Named::Space => Nav::Activate,
        Named::ArrowUp => Nav::Up,
        Named::ArrowDown => Nav::Down,
        Named::ArrowLeft => Nav::Left,
        Named::ArrowRight => Nav::Right,
        Named::Escape => Nav::Escape,
        _ => return None,
    })
}

/// Test hook (T0_NAV=next,next,activate,…): agents can't press keys.
pub fn parse_nav(s: &str) -> Option<Nav> {
    Some(match s.trim() {
        "next" | "tab" => Nav::Next,
        "prev" => Nav::Prev,
        "activate" | "space" | "enter" => Nav::Activate,
        "up" => Nav::Up,
        "down" => Nav::Down,
        "left" => Nav::Left,
        "right" => Nav::Right,
        "esc" => Nav::Escape,
        _ => return None,
    })
}

/// The next focus for a key, given the focus order of the current screen. `cols` is the tile grid's width.
pub fn step(order: &[Focus], cur: Option<Focus>, nav: Nav, cols: usize) -> Option<Focus> {
    let i = cur.and_then(|f| order.iter().position(|x| *x == f));
    let n = order.len();
    if n == 0 {
        return None;
    }
    let within = |d: isize| {
        let i = i?;
        let g = order[i].group();
        let idx: Vec<usize> = (0..n).filter(|&j| order[j].group() == g).collect();
        let k = idx.iter().position(|&j| j == i)? as isize + d;
        (k >= 0 && (k as usize) < idx.len()).then(|| order[idx[k as usize]]).or(Some(order[i]))
    };
    match nav {
        Nav::Next => Some(order[i.map_or(0, |i| (i + 1) % n)]),
        Nav::Prev => Some(order[i.map_or(n - 1, |i| (i + n - 1) % n)]),
        Nav::Escape => None,
        Nav::Activate => cur,
        Nav::Left => within(-1),
        Nav::Right => within(1),
        Nav::Up | Nav::Down => {
            let tiles = cur.is_some_and(|f| f.group() == 1);
            let d = if tiles { cols as isize } else { 1 };
            within(if nav == Nav::Up { -d } else { d })
        }
    }
}

/// Adds the focus ring to a button style.
pub fn ring<'a>(
    p: Palette,
    on: bool,
    f: impl Fn(&Theme, button::Status) -> button::Style + 'a,
) -> impl Fn(&Theme, button::Status) -> button::Style + 'a {
    move |t, st| {
        let mut s = f(t, st);
        if on {
            s.border = Border { color: c(p.accent), width: 2.0, radius: s.border.radius };
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_arrows_and_grid() {
        let order = [
            Focus::Device(0),
            Focus::Device(1),
            Focus::Tile(ActionKind::Default),
            Focus::Tile(ActionKind::Key),
            Focus::Tile(ActionKind::Mouse),
            Focus::Tile(ActionKind::Controller),
            Focus::Tile(ActionKind::Macro),
            Focus::Beh(Behaviour::Normal),
        ];
        assert_eq!(step(&order, None, Nav::Next, 4), Some(Focus::Device(0)));
        assert_eq!(step(&order, Some(Focus::Device(1)), Nav::Next, 4), Some(Focus::Tile(ActionKind::Default)));
        assert_eq!(step(&order, Some(Focus::Device(0)), Nav::Prev, 4), Some(Focus::Beh(Behaviour::Normal)));
        assert_eq!(step(&order, Some(Focus::Tile(ActionKind::Default)), Nav::Down, 4), Some(Focus::Tile(ActionKind::Macro)));
        assert_eq!(step(&order, Some(Focus::Tile(ActionKind::Key)), Nav::Down, 4), Some(Focus::Tile(ActionKind::Key)));
        assert_eq!(step(&order, Some(Focus::Tile(ActionKind::Macro)), Nav::Up, 4), Some(Focus::Tile(ActionKind::Default)));
        assert_eq!(step(&order, Some(Focus::Tile(ActionKind::Controller)), Nav::Right, 4), Some(Focus::Tile(ActionKind::Macro)));
        // Arrows stay inside their group.
        assert_eq!(step(&order, Some(Focus::Device(1)), Nav::Down, 4), Some(Focus::Device(1)));
        assert_eq!(nav_of(keyboard::Event::ModifiersChanged(keyboard::Modifiers::empty())), None);
    }
}
