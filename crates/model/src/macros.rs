//! A macro (`macros/<id>.toml`, ADR 0015; `SPEC.md` §5.1 Macros). Steps are an array of inline
//! tables, one step per line. M1 reads and checks them; ROADMAP M3 runs them.

use ic_codes::Code;
use serde::{Deserialize, Serialize};

use crate::mapping::{PadButton, WheelDirection, keyboard_key, mouse_button, pad_button};
use crate::millis::Millis;
use crate::names::{NameKind, check_name};
use crate::{LoadError, Parsed, VERSION, Warning, parse, rewrite};

/// A tap or a click is held 30 ms unless recorded or set otherwise (`SPEC.md` §5.2 Behaviours).
pub const DEFAULT_HOLD_MS: u32 = 30;
const HOLD_RANGE: (u32, u32) = (1, 10_000);
/// A step's delay, and the pause between loops, is at most 60 s (`SPEC.md` §5.2 Macros).
pub const MAX_DELAY_MS: u32 = 60_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DelayMode {
    #[default]
    PerStep,
    SameForAll,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepAction {
    KeyDown(Code),
    KeyUp(Code),
    KeyTap {
        key: Code,
        hold_ms: u32,
    },
    MouseDown(Code),
    MouseUp(Code),
    Click {
        button: Code,
        hold_ms: u32,
        position: Option<(i32, i32)>,
    },
    ControllerDown(PadButton),
    ControllerUp(PadButton),
    ControllerPress {
        button: PadButton,
        hold_ms: u32,
    },
    Wheel {
        direction: WheelDirection,
        notches: u32,
    },
    /// Relative units, not pixels (pointer acceleration applies).
    Move {
        dx: i32,
        dy: i32,
    },
    /// KDE logical pixels.
    MoveTo {
        x: i32,
        y: i32,
    },
    Delay,
}

/// One step and the delay after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawStep", into = "RawStep")]
pub struct Step {
    pub action: StepAction,
    pub delay: Millis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// The layout a macro with absolute positions was recorded or created on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenLayout {
    pub width: u32,
    pub height: u32,
    pub screens: Vec<Screen>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct Macro {
    pub version: u32,
    pub name: String,
    #[serde(default)]
    pub allow_unsafe: bool,
    #[serde(default)]
    pub delay_mode: DelayMode,
    /// The delay after every step with `same-for-all`; per-step delays are kept for switching back.
    #[serde(
        default,
        rename = "same-delay-ms",
        skip_serializing_if = "Option::is_none"
    )]
    pub same_delay: Option<Millis>,
    #[serde(default, deserialize_with = "numbered_steps")]
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_layout: Option<ScreenLayout>,
}

impl Macro {
    pub fn new(name: impl Into<String>) -> Macro {
        Macro {
            version: VERSION,
            name: name.into(),
            allow_unsafe: false,
            delay_mode: DelayMode::PerStep,
            same_delay: None,
            steps: Vec::new(),
            screen_layout: None,
        }
    }

    pub fn parse(text: &str) -> Result<Parsed<Macro>, LoadError> {
        let mut item: Macro = parse::parse(text)?;
        let mut warnings = Vec::new();
        check_name(&item.name, NameKind::Macro, &mut warnings);
        let delay = |ms: &mut Millis, key: String, warnings: &mut Vec<Warning>| {
            if let Some(new) = ms.clamped(0, MAX_DELAY_MS) {
                warnings.push(Warning::new(
                    key,
                    format!("{ms} is over {MAX_DELAY_MS} ms; {new} is used"),
                ));
                *ms = new;
            }
        };
        if let Some(ms) = &mut item.same_delay {
            delay(ms, "same-delay-ms".into(), &mut warnings);
        }
        for (i, step) in item.steps.iter_mut().enumerate() {
            let at = format!("steps[{i}]");
            delay(&mut step.delay, format!("{at}.delay-ms"), &mut warnings);
            match &mut step.action {
                StepAction::KeyTap { hold_ms, .. }
                | StepAction::Click { hold_ms, .. }
                | StepAction::ControllerPress { hold_ms, .. } => {
                    let (lo, hi) = HOLD_RANGE;
                    if !(lo..=hi).contains(hold_ms) {
                        let new = (*hold_ms).clamp(lo, hi);
                        warnings.push(Warning::new(
                            format!("{at}.hold-ms"),
                            format!("{hold_ms} ms is outside {lo}–{hi} ms; {new} ms is used"),
                        ));
                        *hold_ms = new;
                    }
                }
                StepAction::Wheel { notches, .. } if *notches == 0 => {
                    warnings.push(Warning::new(
                        format!("{at}.notches"),
                        "0 notches; 1 is used",
                    ));
                    *notches = 1;
                }
                _ => {}
            }
        }
        Ok(Parsed { item, warnings })
    }

    /// Whether a step uses an absolute position (KDE only, `SPEC.md` §5.1 Macros).
    pub fn has_absolute_positions(&self) -> bool {
        self.steps.iter().any(|s| {
            matches!(
                s.action,
                StepAction::MoveTo { .. }
                    | StepAction::Click {
                        position: Some(_),
                        ..
                    }
            )
        })
    }

    pub fn to_toml(&self, existing: Option<&str>) -> String {
        rewrite::write(self, existing)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case",
    deny_unknown_fields
)]
enum RawStep {
    KeyDown {
        key: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    KeyUp {
        key: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    KeyTap {
        key: String,
        #[serde(default = "hold")]
        hold_ms: u32,
        #[serde(default)]
        delay_ms: Millis,
    },
    MouseDown {
        button: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    MouseUp {
        button: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    Click {
        button: String,
        #[serde(default = "hold")]
        hold_ms: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<[i32; 2]>,
        #[serde(default)]
        delay_ms: Millis,
    },
    ControllerDown {
        button: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    ControllerUp {
        button: String,
        #[serde(default)]
        delay_ms: Millis,
    },
    ControllerPress {
        button: String,
        #[serde(default = "hold")]
        hold_ms: u32,
        #[serde(default)]
        delay_ms: Millis,
    },
    Wheel {
        direction: WheelDirection,
        #[serde(default = "one")]
        notches: u32,
        #[serde(default)]
        delay_ms: Millis,
    },
    Move {
        dx: i32,
        dy: i32,
        #[serde(default)]
        delay_ms: Millis,
    },
    MoveTo {
        x: i32,
        y: i32,
        #[serde(default)]
        delay_ms: Millis,
    },
    Delay {
        #[serde(default)]
        delay_ms: Millis,
    },
}

/// Errors in a step name it ("step 3: …"): the line `toml_edit` reports is the array's.
fn numbered_steps<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Step>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Vec<Step>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of steps")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Vec<Step>, A::Error> {
            let mut steps = Vec::new();
            loop {
                match seq.next_element::<Step>() {
                    Ok(Some(s)) => steps.push(s),
                    Ok(None) => return Ok(steps),
                    Err(e) => {
                        return Err(serde::de::Error::custom(format!(
                            "step {}: {e}",
                            steps.len() + 1
                        )));
                    }
                }
            }
        }
    }
    d.deserialize_seq(V)
}

fn hold() -> u32 {
    DEFAULT_HOLD_MS
}
fn one() -> u32 {
    1
}

impl TryFrom<RawStep> for Step {
    type Error = String;

    fn try_from(r: RawStep) -> Result<Step, String> {
        use StepAction as A;
        let (action, delay) = match r {
            RawStep::KeyDown { key, delay_ms } => (A::KeyDown(keyboard_key(&key)?), delay_ms),
            RawStep::KeyUp { key, delay_ms } => (A::KeyUp(keyboard_key(&key)?), delay_ms),
            RawStep::KeyTap {
                key,
                hold_ms,
                delay_ms,
            } => (
                A::KeyTap {
                    key: keyboard_key(&key)?,
                    hold_ms,
                },
                delay_ms,
            ),
            RawStep::MouseDown { button, delay_ms } => {
                (A::MouseDown(mouse_button(&button)?), delay_ms)
            }
            RawStep::MouseUp { button, delay_ms } => (A::MouseUp(mouse_button(&button)?), delay_ms),
            RawStep::Click {
                button,
                hold_ms,
                position,
                delay_ms,
            } => (
                A::Click {
                    button: mouse_button(&button)?,
                    hold_ms,
                    position: position.map(|[x, y]| (x, y)),
                },
                delay_ms,
            ),
            RawStep::ControllerDown { button, delay_ms } => {
                (A::ControllerDown(pad_button(&button)?), delay_ms)
            }
            RawStep::ControllerUp { button, delay_ms } => {
                (A::ControllerUp(pad_button(&button)?), delay_ms)
            }
            RawStep::ControllerPress {
                button,
                hold_ms,
                delay_ms,
            } => (
                A::ControllerPress {
                    button: pad_button(&button)?,
                    hold_ms,
                },
                delay_ms,
            ),
            RawStep::Wheel {
                direction,
                notches,
                delay_ms,
            } => (A::Wheel { direction, notches }, delay_ms),
            RawStep::Move { dx, dy, delay_ms } => (A::Move { dx, dy }, delay_ms),
            RawStep::MoveTo { x, y, delay_ms } => (A::MoveTo { x, y }, delay_ms),
            RawStep::Delay { delay_ms } => (A::Delay, delay_ms),
        };
        Ok(Step { action, delay })
    }
}

impl From<Step> for RawStep {
    fn from(s: Step) -> RawStep {
        use StepAction as A;
        let delay_ms = s.delay;
        let n = |c: Code| c.to_string();
        match s.action {
            A::KeyDown(k) => RawStep::KeyDown {
                key: n(k),
                delay_ms,
            },
            A::KeyUp(k) => RawStep::KeyUp {
                key: n(k),
                delay_ms,
            },
            A::KeyTap { key, hold_ms } => RawStep::KeyTap {
                key: n(key),
                hold_ms,
                delay_ms,
            },
            A::MouseDown(b) => RawStep::MouseDown {
                button: n(b),
                delay_ms,
            },
            A::MouseUp(b) => RawStep::MouseUp {
                button: n(b),
                delay_ms,
            },
            A::Click {
                button,
                hold_ms,
                position,
            } => RawStep::Click {
                button: n(button),
                hold_ms,
                position: position.map(|(x, y)| [x, y]),
                delay_ms,
            },
            A::ControllerDown(b) => RawStep::ControllerDown {
                button: b.to_string(),
                delay_ms,
            },
            A::ControllerUp(b) => RawStep::ControllerUp {
                button: b.to_string(),
                delay_ms,
            },
            A::ControllerPress { button, hold_ms } => RawStep::ControllerPress {
                button: button.to_string(),
                hold_ms,
                delay_ms,
            },
            A::Wheel { direction, notches } => RawStep::Wheel {
                direction,
                notches,
                delay_ms,
            },
            A::Move { dx, dy } => RawStep::Move { dx, dy, delay_ms },
            A::MoveTo { x, y } => RawStep::MoveTo { x, y, delay_ms },
            A::Delay => RawStep::Delay { delay_ms },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DASH: &str = include_str!(
        "../../../docs/examples/config/macros/b9a2c4d6-e8f0-4a1b-8c3d-5e7f9a1b3c5d.toml"
    );

    #[test]
    fn example() {
        let m = Macro::parse(DASH).unwrap();
        assert_eq!(m.warnings, []);
        let m = m.item;
        assert_eq!(m.steps.len(), 8);
        assert_eq!(m.steps[1].delay, Millis::Range(40, 60));
        assert!(matches!(
            m.steps[1].action,
            StepAction::KeyTap { hold_ms: 80, .. }
        ));
        assert!(m.has_absolute_positions());
        assert_eq!(m.screen_layout.as_ref().unwrap().screens.len(), 2);
    }

    #[test]
    fn steps() {
        let parse = |steps: &str| {
            Macro::parse(&format!(
                "version = 1\nname = \"M\"\nsteps = [\n{steps}\n]\n"
            ))
        };
        let m = parse(
            "{ type = \"key-tap\", key = \"KEY_A\" },\n{ type = \"wheel\", direction = \"up\" }",
        )
        .unwrap();
        assert_eq!(
            m.item.steps[0].action,
            StepAction::KeyTap {
                key: Code::from_name("KEY_A").unwrap(),
                hold_ms: 30
            }
        );
        assert_eq!(
            m.item.steps[1].action,
            StepAction::Wheel {
                direction: WheelDirection::Up,
                notches: 1
            }
        );
        for bad in [
            "{ type = \"key-tap\", key = \"BTN_LEFT\" }",
            "{ type = \"click\", button = \"KEY_A\" }",
            "{ type = \"key-up\", key = \"KEY_A\", hold-ms = 5 }",
            "{ type = \"jump\" }",
            "{ key = \"KEY_A\" }",
        ] {
            let Err(LoadError::Broken(e)) = parse(bad) else {
                panic!("{bad}")
            };
            assert!(
                e.starts_with("line 3") && e.contains("step 1: "),
                "{bad}: {e}"
            );
        }
        let m = parse("{ type = \"key-tap\", key = \"KEY_A\", hold-ms = 0, delay-ms = 70000 },\n{ type = \"wheel\", direction = \"up\", notches = 0 }")
            .unwrap();
        assert_eq!(m.warnings.len(), 3);
    }

    #[test]
    fn written_one_step_per_line() {
        let mut m = Macro::parse(DASH).unwrap().item;
        m.steps.truncate(2);
        m.screen_layout = None;
        let text = m.to_toml(None);
        assert!(
            text.contains(
                "steps = [\n  { type = \"key-down\", key = \"KEY_LEFTSHIFT\", delay-ms = 10 },\n  { type = \"key-tap\", key = \"KEY_D\", hold-ms = 80, delay-ms = [40, 60] },\n]\n"
            ),
            "{text}"
        );
        assert_eq!(Macro::parse(&text).unwrap().item, m);
    }
}
