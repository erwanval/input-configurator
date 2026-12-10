//! The searchable key list next to the key field (`SPEC.md` §5.2 Keys and keyboard layout):
//! every key the app can send, by its label in the user's layout, plain names and aliases.

use ic_codes::{Code, EventType};

use crate::labels::code_label;

/// One key of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub label: String,
    /// Other names it is found by (shown faint next to the label).
    pub alias: String,
    pub code: Code,
}

/// The groups, in order, with their keys: `(code, plain label, aliases)`. An empty label takes
/// the key's character in the user's layout. Keys of no group go to "More keys".
/// A listed key: its evdev name, plain label, aliases.
type Listed = (&'static str, &'static str, &'static str);

const GROUPS: &[(&str, &[Listed])] = &[
    ("Letters", &[]),
    (
        "Digits and symbols",
        &[
            ("KEY_1", "", "1"),
            ("KEY_2", "", "2"),
            ("KEY_3", "", "3"),
            ("KEY_4", "", "4"),
            ("KEY_5", "", "5"),
            ("KEY_6", "", "6"),
            ("KEY_7", "", "7"),
            ("KEY_8", "", "8"),
            ("KEY_9", "", "9"),
            ("KEY_0", "", "0"),
            ("KEY_MINUS", "", ""),
            ("KEY_EQUAL", "", ""),
            ("KEY_GRAVE", "", ""),
            ("KEY_LEFTBRACE", "", ""),
            ("KEY_RIGHTBRACE", "", ""),
            ("KEY_SEMICOLON", "", ""),
            ("KEY_APOSTROPHE", "", ""),
            ("KEY_BACKSLASH", "", ""),
            ("KEY_102ND", "", ""),
            ("KEY_COMMA", "", ""),
            ("KEY_DOT", "", ""),
            ("KEY_SLASH", "", ""),
        ],
    ),
    (
        "Editing",
        &[
            ("KEY_SPACE", "Space", "Spacebar"),
            ("KEY_ENTER", "Enter", "Return"),
            ("KEY_ESC", "Esc", "Escape"),
            ("KEY_TAB", "Tab", ""),
            ("KEY_BACKSPACE", "Backspace", ""),
            ("KEY_DELETE", "Delete", "Del"),
            ("KEY_INSERT", "Insert", "Ins"),
            ("KEY_CAPSLOCK", "Caps Lock", ""),
        ],
    ),
    (
        "Navigation",
        &[
            ("KEY_UP", "Up arrow", "Arrow up"),
            ("KEY_DOWN", "Down arrow", "Arrow down"),
            ("KEY_LEFT", "Left arrow", "Arrow left"),
            ("KEY_RIGHT", "Right arrow", "Arrow right"),
            ("KEY_HOME", "Home", ""),
            ("KEY_END", "End", ""),
            ("KEY_PAGEUP", "Page up", "PgUp"),
            ("KEY_PAGEDOWN", "Page down", "PgDn"),
        ],
    ),
    ("Function keys", &[]),
    (
        "Media",
        &[
            ("KEY_VOLUMEUP", "Volume up", "Louder"),
            ("KEY_VOLUMEDOWN", "Volume down", "Quieter"),
            ("KEY_MUTE", "Mute", "Sound off"),
            ("KEY_MICMUTE", "Microphone mute", "Mic"),
            ("KEY_PLAYPAUSE", "Play / pause", "Play, Pause"),
            ("KEY_NEXTSONG", "Next track", "Skip"),
            ("KEY_PREVIOUSSONG", "Previous track", ""),
            ("KEY_STOPCD", "Stop", ""),
            ("KEY_CALC", "Calculator", ""),
            ("KEY_WWW", "Web browser", "Internet"),
            ("KEY_MAIL", "Mail", "Email"),
            ("KEY_BRIGHTNESSUP", "Brightness up", ""),
            ("KEY_BRIGHTNESSDOWN", "Brightness down", ""),
        ],
    ),
    (
        "Modifiers",
        &[
            ("KEY_LEFTCTRL", "Ctrl", "Control, Left Ctrl"),
            ("KEY_RIGHTCTRL", "Right Ctrl", "Control"),
            ("KEY_LEFTSHIFT", "Shift", "Left Shift"),
            ("KEY_RIGHTSHIFT", "Right Shift", ""),
            ("KEY_LEFTALT", "Alt", "Left Alt"),
            ("KEY_RIGHTALT", "AltGr", "Right Alt, Alt Gr"),
            ("KEY_LEFTMETA", "Super", "Meta, Windows, Win"),
            ("KEY_RIGHTMETA", "Right Super", "Meta, Windows, Win"),
        ],
    ),
    (
        "Other",
        &[
            ("KEY_SYSRQ", "Print Screen", "PrtSc, Print, Screenshot"),
            ("KEY_SCROLLLOCK", "Scroll Lock", ""),
            ("KEY_PAUSE", "Pause", "Break"),
            ("KEY_COMPOSE", "Menu", "Context menu, Application"),
            ("KEY_NUMLOCK", "Num Lock", ""),
        ],
    ),
    (
        "Keypad",
        &[
            ("KEY_KP0", "Keypad 0", "Numpad"),
            ("KEY_KP1", "Keypad 1", "Numpad"),
            ("KEY_KP2", "Keypad 2", "Numpad"),
            ("KEY_KP3", "Keypad 3", "Numpad"),
            ("KEY_KP4", "Keypad 4", "Numpad"),
            ("KEY_KP5", "Keypad 5", "Numpad"),
            ("KEY_KP6", "Keypad 6", "Numpad"),
            ("KEY_KP7", "Keypad 7", "Numpad"),
            ("KEY_KP8", "Keypad 8", "Numpad"),
            ("KEY_KP9", "Keypad 9", "Numpad"),
            ("KEY_KPPLUS", "Keypad +", "Numpad plus"),
            ("KEY_KPMINUS", "Keypad −", "Numpad minus"),
            ("KEY_KPASTERISK", "Keypad *", "Numpad multiply"),
            ("KEY_KPSLASH", "Keypad /", "Numpad divide"),
            ("KEY_KPDOT", "Keypad .", "Numpad decimal"),
            ("KEY_KPENTER", "Keypad Enter", "Numpad Enter"),
        ],
    ),
];

/// The plain label of a key that types no character, if the list names it.
pub fn plain(name: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .flat_map(|(_, keys)| keys.iter())
        .find(|(c, l, _)| *c == name && !l.is_empty())
        .map(|(_, l, _)| *l)
}

/// Every group with its keys.
pub fn all() -> Vec<(&'static str, Vec<Key>)> {
    let key = |name: &str, alias: &str| {
        let code = Code::from_name(name)?;
        Some(Key {
            label: code_label(code),
            alias: alias.to_owned(),
            code,
        })
    };
    let mut listed = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (group, keys) in GROUPS {
        let mut items: Vec<Key> = match *group {
            "Letters" => {
                let mut v: Vec<Key> = (b'A'..=b'Z')
                    .filter_map(|c| key(&format!("KEY_{}", c as char), ""))
                    .collect();
                v.sort_by(|a, b| a.label.cmp(&b.label));
                v
            }
            "Function keys" => (1..=24)
                .filter_map(|i| key(&format!("KEY_F{i}"), ""))
                .collect(),
            _ => keys.iter().filter_map(|(c, _, a)| key(c, a)).collect(),
        };
        items.retain(|k| listed.insert(k.code));
        out.push((*group, items));
    }
    let more: Vec<Key> = Code::all(EventType::Key)
        .filter(|(c, _)| c.is_keyboard_key() && !listed.contains(c))
        .map(|(code, _)| Key {
            label: code_label(code),
            alias: String::new(),
            code,
        })
        .collect();
    out.push(("More keys", more));
    out
}

/// The groups whose keys match `query` by label or alias (not by evdev name), without the
/// empty ones.
pub fn search(query: &str) -> Vec<(&'static str, Vec<Key>)> {
    let q = query.trim().to_lowercase();
    all()
        .into_iter()
        .map(|(g, keys)| {
            let keys = keys
                .into_iter()
                .filter(|k| {
                    q.is_empty()
                        || k.label.to_lowercase().contains(&q)
                        || k.alias.to_lowercase().contains(&q)
                })
                .collect::<Vec<_>>();
            (g, keys)
        })
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(q: &str) -> Vec<&'static str> {
        search(q)
            .into_iter()
            .flat_map(|(_, k)| k)
            .map(|k| k.code.name().unwrap())
            .collect()
    }

    #[test]
    fn plain_names_and_aliases_find_keys_but_evdev_names_dont() {
        assert!(found("Esc").contains(&"KEY_ESC"));
        assert!(found("escape").contains(&"KEY_ESC"));
        assert!(found("Volume up").contains(&"KEY_VOLUMEUP"));
        assert!(found("F13").contains(&"KEY_F13"));
        assert!(found("return").contains(&"KEY_ENTER"));
        assert!(found("KEY_ESC").is_empty());
        assert!(found("zzzz").is_empty());
    }

    #[test]
    fn every_key_the_app_can_send_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for (_, keys) in all() {
            for k in keys {
                assert!(seen.insert(k.code), "{:?} twice", k.code.name());
                assert!(k.code.is_keyboard_key());
                assert!(!k.label.is_empty());
            }
        }
        let sendable = Code::all(EventType::Key)
            .filter(|(c, _)| c.is_keyboard_key())
            .count();
        assert_eq!(seen.len(), sendable);
    }

    #[test]
    fn every_listed_name_is_a_keyboard_key() {
        for (_, keys) in GROUPS {
            for (c, _, _) in *keys {
                assert!(Code::from_name(c).is_some_and(Code::is_keyboard_key), "{c}");
            }
        }
    }
}
