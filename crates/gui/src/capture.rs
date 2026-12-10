//! Key capture in the button editor (`SPEC.md` §5.2 Keys and keyboard layout): the service
//! grabs the keyboards and sends their keys; this turns them into a key or shortcut.

use ic_codes::{Code, EventType};

/// A key field listening for one button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    /// The slot (`<type-id>/<n>`) and the input whose key is being captured.
    pub slot: String,
    pub input: String,
    /// Modifiers held, in the order they were pressed.
    held: Vec<Code>,
}

impl Capture {
    pub fn new(slot: &str, input: &str) -> Capture {
        Capture {
            slot: slot.to_owned(),
            input: input.to_owned(),
            held: Vec::new(),
        }
    }

    /// The modifiers held now, for the field to show.
    pub fn held(&self) -> &[Code] {
        &self.held
    }

    /// One captured event (`input` as the stream names it: `<role>/KEY_…`, value 1 pressed,
    /// 0 released, 2 repeat). Returns the key or shortcut once capture completes: the first
    /// press of a key that isn't a modifier, with the modifiers held then; or a modifier's
    /// release with no other key pressed, with the modifiers held until then.
    pub fn feed(&mut self, input: &str, value: i32) -> Option<Vec<Code>> {
        let name = input.rsplit_once('/').map_or(input, |(_, c)| c);
        let code = Code::from_name(name)?;
        if code.ty != EventType::Key || !code.is_keyboard_key() {
            return None;
        }
        match (code.is_modifier(), value) {
            (true, 1) => {
                if !self.held.contains(&code) {
                    self.held.push(code);
                }
                None
            }
            (true, 0) if self.held.contains(&code) => Some(std::mem::take(&mut self.held)),
            (false, 1) => {
                let mut keys = std::mem::take(&mut self.held);
                keys.push(code);
                Some(keys)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(codes: &[Code]) -> Vec<&'static str> {
        codes.iter().map(|c| c.name().unwrap()).collect()
    }

    #[test]
    fn a_key_completes_at_once_with_the_modifiers_held() {
        let mut c = Capture::new("razer-naga-trinity/1", "main/BTN_SIDE");
        assert_eq!(c.feed("kbd/KEY_LEFTCTRL", 1), None);
        assert_eq!(c.feed("kbd/KEY_LEFTSHIFT", 1), None);
        assert_eq!(c.feed("kbd/KEY_LEFTSHIFT", 2), None);
        assert_eq!(names(c.held()), ["KEY_LEFTCTRL", "KEY_LEFTSHIFT"]);
        let got = c.feed("kbd/KEY_S", 1).unwrap();
        assert_eq!(names(&got), ["KEY_LEFTCTRL", "KEY_LEFTSHIFT", "KEY_S"]);
    }

    #[test]
    fn a_lone_modifier_completes_on_its_release() {
        let mut c = Capture::new("s", "i");
        assert_eq!(c.feed("kbd/KEY_LEFTMETA", 1), None);
        let got = c.feed("kbd/KEY_LEFTMETA", 0).unwrap();
        assert_eq!(names(&got), ["KEY_LEFTMETA"]);
    }

    #[test]
    fn mouse_buttons_unknown_codes_and_stray_releases_are_ignored() {
        let mut c = Capture::new("s", "i");
        assert_eq!(c.feed("main/BTN_LEFT", 1), None);
        assert_eq!(c.feed("main/REL_WHEEL+", 1), None);
        assert_eq!(c.feed("kbd/NOT_A_CODE", 1), None);
        // A release of a key pressed before capture started.
        assert_eq!(c.feed("kbd/KEY_A", 0), None);
        assert_eq!(c.feed("kbd/KEY_RIGHTALT", 0), None);
        assert!(c.held().is_empty());
        // Keys of the Naga's side panel are keyboard keys too.
        assert_eq!(names(&c.feed("side12/KEY_1", 1).unwrap()), ["KEY_1"]);
    }
}
