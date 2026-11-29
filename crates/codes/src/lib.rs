//! evdev code names and numbers, generated from the kernel's `input-event-codes.h`
//! (`cargo xtask gen-codes`), and the input-id syntax (`SPEC.md` §6.5).
//!
//! No dependencies and no I/O (ADR 0013).

mod bits;
mod generated;
mod input_id;

pub use bits::Bits;
pub use input_id::{InputId, InputIdError, Sign};

/// An evdev event type (`EV_*`). The discriminant is the kernel's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u16)]
pub enum EventType {
    Syn = 0x00,
    Key = 0x01,
    Rel = 0x02,
    Abs = 0x03,
    Msc = 0x04,
    Sw = 0x05,
    Led = 0x11,
    Snd = 0x12,
    Rep = 0x14,
}

impl EventType {
    pub const ALL: [EventType; 9] = [
        EventType::Syn,
        EventType::Key,
        EventType::Rel,
        EventType::Abs,
        EventType::Msc,
        EventType::Sw,
        EventType::Led,
        EventType::Snd,
        EventType::Rep,
    ];

    pub fn from_raw(raw: u16) -> Option<EventType> {
        Self::ALL.into_iter().find(|t| *t as u16 == raw)
    }

    /// The kernel's name, e.g. `EV_KEY`.
    pub fn name(self) -> &'static str {
        lookup(generated::EV, self as u16).expect("every EventType is in the EV table")
    }

    fn table(self) -> &'static [(u16, &'static str)] {
        match self {
            EventType::Syn => generated::SYN,
            EventType::Key => generated::KEY,
            EventType::Rel => generated::REL,
            EventType::Abs => generated::ABS,
            EventType::Msc => generated::MSC,
            EventType::Sw => generated::SW,
            EventType::Led => generated::LED,
            EventType::Snd => generated::SND,
            EventType::Rep => generated::REP,
        }
    }
}

/// One evdev code of one event type, e.g. `KEY_Q` = (`Key`, 16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Code {
    pub ty: EventType,
    pub code: u16,
}

impl Code {
    pub const fn new(ty: EventType, code: u16) -> Code {
        Code { ty, code }
    }

    /// Finds a code by any of its kernel names, aliases included (`BTN_A` = `BTN_SOUTH`).
    pub fn from_name(name: &str) -> Option<Code> {
        generated::BY_NAME
            .binary_search_by(|(n, _, _)| (*n).cmp(name))
            .ok()
            .map(|i| {
                let (_, ty, code) = generated::BY_NAME[i];
                Code { ty, code }
            })
    }

    /// The canonical kernel name (`BTN_SOUTH`, not `BTN_A` or `BTN_GAMEPAD`), if the code has one.
    pub fn name(self) -> Option<&'static str> {
        lookup(self.ty.table(), self.code)
    }

    /// Every named code of one type, by code.
    pub fn all(ty: EventType) -> impl Iterator<Item = (Code, &'static str)> {
        ty.table()
            .iter()
            .map(move |&(code, name)| (Code { ty, code }, name))
    }

    /// A keyboard key a *Key* action can send: a named `KEY_*` code (not `KEY_RESERVED`).
    pub fn is_keyboard_key(self) -> bool {
        self.ty == EventType::Key
            && self.code != 0
            && self.name().is_some_and(|n| n.starts_with("KEY_"))
    }

    /// A mouse button: `BTN_LEFT`…`BTN_TASK`.
    pub fn is_mouse_button(self) -> bool {
        self.ty == EventType::Key && (0x110..=0x117).contains(&self.code)
    }

    /// A Linux standard gamepad button: `BTN_SOUTH`…`BTN_THUMBR` (`SPEC.md` §5.2 Controllers).
    pub fn is_gamepad_button(self) -> bool {
        self.ty == EventType::Key && (0x130..=0x13e).contains(&self.code) && self.name().is_some()
    }

    /// One of the four modifiers a shortcut presses first: Ctrl, Shift, Alt, Meta, left or right.
    pub fn is_modifier(self) -> bool {
        // KEY_LEFTCTRL 29, KEY_LEFTSHIFT 42, KEY_RIGHTSHIFT 54, KEY_LEFTALT 56, KEY_RIGHTCTRL 97,
        // KEY_RIGHTALT 100, KEY_LEFTMETA 125, KEY_RIGHTMETA 126.
        self.ty == EventType::Key && matches!(self.code, 29 | 42 | 54 | 56 | 97 | 100 | 125 | 126)
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.name() {
            Some(name) => f.write_str(name),
            None => write!(f, "{}:{:#x}", self.ty.name(), self.code),
        }
    }
}

fn lookup(table: &'static [(u16, &'static str)], code: u16) -> Option<&'static str> {
    table
        .binary_search_by_key(&code, |&(c, _)| c)
        .ok()
        .map(|i| table[i].1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_types_match_the_kernel() {
        for ty in EventType::ALL {
            assert_eq!(lookup(generated::EV, ty as u16), Some(ty.name()));
            assert_eq!(ty.name(), format!("EV_{:?}", ty).to_uppercase());
        }
    }

    #[test]
    fn known_codes() {
        let key = |c| Code::new(EventType::Key, c);
        assert_eq!(Code::from_name("KEY_Q"), Some(key(16)));
        assert_eq!(Code::from_name("KEY_BACKSPACE"), Some(key(14)));
        assert_eq!(Code::from_name("BTN_SIDE"), Some(key(0x113)));
        assert_eq!(
            Code::from_name("REL_WHEEL_HI_RES"),
            Some(Code::new(EventType::Rel, 0x0b))
        );
        assert_eq!(
            Code::from_name("ABS_HAT0Y"),
            Some(Code::new(EventType::Abs, 0x11))
        );
        assert_eq!(
            Code::from_name("LED_CAPSL"),
            Some(Code::new(EventType::Led, 0x01))
        );
        assert_eq!(
            Code::from_name("SYN_DROPPED"),
            Some(Code::new(EventType::Syn, 3))
        );
        assert_eq!(key(16).to_string(), "KEY_Q");
    }

    #[test]
    fn canonical_names_and_aliases() {
        // xpad reports X as BTN_X, an alias of BTN_NORTH (ADR 0018).
        let north = Code::from_name("BTN_X").unwrap();
        assert_eq!(north.name(), Some("BTN_NORTH"));
        assert_eq!(Code::from_name("BTN_A").unwrap().name(), Some("BTN_SOUTH"));
        // Range markers share a value with a real code, which wins.
        assert_eq!(
            Code::from_name("BTN_MOUSE").unwrap().name(),
            Some("BTN_LEFT")
        );
        assert_eq!(
            Code::from_name("BTN_GAMEPAD").unwrap().name(),
            Some("BTN_SOUTH")
        );
        assert_eq!(Code::from_name("BTN_MISC").unwrap().name(), Some("BTN_0"));
        assert_eq!(
            Code::from_name("KEY_ZOOM").unwrap().name(),
            Some("KEY_FULL_SCREEN")
        );
    }

    #[test]
    fn bounds_are_not_codes() {
        for name in [
            "KEY_MAX",
            "KEY_CNT",
            "REL_MAX",
            "ABS_CNT",
            "KEY_MIN_INTERESTING",
            "EV_KEY",
        ] {
            assert_eq!(Code::from_name(name), None, "{name}");
        }
    }

    #[test]
    fn tables_are_sorted() {
        for ty in EventType::ALL {
            assert!(ty.table().windows(2).all(|w| w[0].0 < w[1].0), "{ty:?}");
        }
        assert!(generated::BY_NAME.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn code_kinds() {
        let c = |n| Code::from_name(n).unwrap();
        for k in ["KEY_ESC", "KEY_Q", "KEY_F24", "KEY_MACRO1", "KEY_OK"] {
            assert!(c(k).is_keyboard_key(), "{k}");
        }
        for k in [
            "KEY_RESERVED",
            "BTN_LEFT",
            "BTN_SOUTH",
            "BTN_TRIGGER_HAPPY1",
        ] {
            assert!(!c(k).is_keyboard_key(), "{k}");
        }
        assert!(c("BTN_LEFT").is_mouse_button() && c("BTN_TASK").is_mouse_button());
        assert!(!c("BTN_0").is_mouse_button() && !c("KEY_A").is_mouse_button());
        assert!(c("BTN_SOUTH").is_gamepad_button() && c("BTN_THUMBR").is_gamepad_button());
        assert!(c("BTN_X").is_gamepad_button(), "an alias of BTN_NORTH");
        assert!(!c("BTN_TRIGGER").is_gamepad_button() && !c("BTN_DPAD_UP").is_gamepad_button());
        let modifiers = [
            "KEY_LEFTCTRL",
            "KEY_RIGHTCTRL",
            "KEY_LEFTSHIFT",
            "KEY_RIGHTSHIFT",
            "KEY_LEFTALT",
            "KEY_RIGHTALT",
            "KEY_LEFTMETA",
            "KEY_RIGHTMETA",
        ];
        for k in modifiers {
            assert!(c(k).is_modifier(), "{k}");
        }
        assert!(!c("KEY_CAPSLOCK").is_modifier() && !c("KEY_C").is_modifier());
    }

    #[test]
    fn unnamed_code_displays_as_number() {
        assert_eq!(Code::new(EventType::Key, 0x2fe).to_string(), "EV_KEY:0x2fe");
    }
}
