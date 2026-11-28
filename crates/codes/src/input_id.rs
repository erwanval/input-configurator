//! Input ids: `<role>/<code>`, with `+` or `-` for one direction of an axis (`SPEC.md` §6.5).
//!
//! Examples: `side12/KEY_1`, `main/BTN_SIDE`, `main/REL_WHEEL+`, `pad/ABS_HAT0Y-`, `pad/ABS_Z`,
//! `hidpp/G1` (a vendor input, not an evdev code), `if2/KEY_1` (a generic device's USB interface).

use std::fmt;

use crate::{Code, EventType};

/// One direction of an axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sign {
    Plus,
    Minus,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InputId {
    role: String,
    code: String,
    sign: Option<Sign>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputIdError {
    /// No `/`, or more than one.
    Shape,
    /// The role isn't lowercase letters then digits-or-letters (`main`, `side12`, `if2`).
    Role,
    /// The code isn't an uppercase name (`KEY_1`, `G1`).
    Code,
    /// A sign on something that isn't a relative or absolute axis.
    Sign,
}

impl fmt::Display for InputIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InputIdError::Shape => "an input id is <role>/<code>",
            InputIdError::Role => "a role is lowercase letters and digits, starting with a letter",
            InputIdError::Code => {
                "a code is uppercase letters, digits and `_`, starting with a letter"
            }
            InputIdError::Sign => "only an axis can have a `+` or `-` direction",
        })
    }
}

impl std::error::Error for InputIdError {}

const MAX_PART: usize = 64;

impl InputId {
    pub fn parse(s: &str) -> Result<InputId, InputIdError> {
        let (role, rest) = s.split_once('/').ok_or(InputIdError::Shape)?;
        if rest.contains('/') {
            return Err(InputIdError::Shape);
        }
        let (code, sign) = match rest.as_bytes().last() {
            Some(b'+') => (&rest[..rest.len() - 1], Some(Sign::Plus)),
            Some(b'-') => (&rest[..rest.len() - 1], Some(Sign::Minus)),
            _ => (rest, None),
        };
        if !valid_role(role) {
            return Err(InputIdError::Role);
        }
        if !valid_code(code) {
            return Err(InputIdError::Code);
        }
        if sign.is_some() {
            let axis = Code::from_name(code)
                .is_some_and(|c| matches!(c.ty, EventType::Rel | EventType::Abs));
            if !axis {
                return Err(InputIdError::Sign);
            }
        }
        Ok(InputId {
            role: role.to_owned(),
            code: code.to_owned(),
            sign,
        })
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    /// The code part as written, without the sign: an evdev name or a vendor input name.
    pub fn code_name(&self) -> &str {
        &self.code
    }

    pub fn sign(&self) -> Option<Sign> {
        self.sign
    }

    /// The evdev code, when the code part is one (not for vendor inputs such as `hidpp/G1`).
    pub fn evdev_code(&self) -> Option<Code> {
        Code::from_name(&self.code)
    }
}

impl std::str::FromStr for InputId {
    type Err = InputIdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        InputId::parse(s)
    }
}

impl fmt::Display for InputId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.role, self.code)?;
        match self.sign {
            Some(Sign::Plus) => f.write_str("+"),
            Some(Sign::Minus) => f.write_str("-"),
            None => Ok(()),
        }
    }
}

fn valid_role(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= MAX_PART
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn valid_code(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= MAX_PART
        && chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        for s in [
            "side12/KEY_1",
            "main/BTN_SIDE",
            "main/REL_WHEEL+",
            "pad/ABS_HAT0Y-",
            "pad/ABS_Z",
            "hidpp/G1",
            "hidpp/MR",
            "if2/KEY_1",
            "kbd2/KEY_A",
        ] {
            assert_eq!(InputId::parse(s).unwrap().to_string(), s);
        }
    }

    #[test]
    fn parts() {
        let id = InputId::parse("main/REL_WHEEL+").unwrap();
        assert_eq!(id.role(), "main");
        assert_eq!(id.code_name(), "REL_WHEEL");
        assert_eq!(id.sign(), Some(Sign::Plus));
        assert_eq!(id.evdev_code(), Code::from_name("REL_WHEEL"));
        assert_eq!(InputId::parse("hidpp/G1").unwrap().evdev_code(), None);
    }

    #[test]
    fn rejects() {
        use InputIdError::*;
        for (s, e) in [
            ("KEY_1", Shape),
            ("a/b/KEY_1", Shape),
            ("/KEY_1", Role),
            ("Side/KEY_1", Role),
            ("1side/KEY_1", Role),
            ("side-12/KEY_1", Role),
            ("side/", Code),
            ("side/key_1", Code),
            ("side/1KEY", Code),
            ("side/KEY_1+", Sign),
            ("hidpp/G1-", Sign),
            ("main/REL_WHEEL+-", Code),
        ] {
            assert_eq!(InputId::parse(s), Err(e), "{s}");
        }
    }
}
