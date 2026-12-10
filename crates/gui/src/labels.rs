//! What the GUI calls things (SPEC §7 Plain language). All texts here, so translations can come
//! later without code changes (SPEC §7.11).

use ic_codes::{Code, EventType};
use ic_model::mapping::{
    Action, Behaviour, DpiAction, Mapping, PresetAction, PresetTarget, ProfileAction,
    WheelDirection,
};

/// A key or button code in plain words; a key that types a character shows it in the user's
/// layout (SPEC §5.2 Keys and keyboard layout).
pub fn code_label(code: Code) -> String {
    let name = code.name();
    // Keypad keys keep their plain name: "Keypad *", not the "*" of the main keys.
    if let Some(l) = name
        .filter(|n| n.starts_with("KEY_KP"))
        .and_then(crate::keylist::plain)
    {
        return l.to_owned();
    }
    if code.ty == EventType::Key
        && let Some(l) = crate::layout::label(code.code)
    {
        return l.to_owned();
    }
    let Some(name) = name else {
        return format!("{code}");
    };
    if let Some(l) = crate::keylist::plain(name) {
        return l.to_owned();
    }
    let plain = match name {
        "BTN_LEFT" => "Left click",
        "BTN_RIGHT" => "Right click",
        "BTN_MIDDLE" => "Middle click",
        "BTN_SIDE" => "Mouse button 4 (Back)",
        "BTN_EXTRA" => "Mouse button 5 (Forward)",
        "BTN_SOUTH" => "A",
        "BTN_EAST" => "B",
        "BTN_NORTH" => "X",
        "BTN_WEST" => "Y",
        "BTN_TL" => "LB",
        "BTN_TR" => "RB",
        "BTN_SELECT" => "View",
        "BTN_START" => "Menu",
        "BTN_MODE" => "Xbox",
        "BTN_THUMBL" => "L3",
        "BTN_THUMBR" => "R3",
        "ABS_Z" => "LT",
        "ABS_RZ" => "RT",
        _ => "",
    };
    if !plain.is_empty() {
        return plain.to_owned();
    }
    if code.ty == EventType::Key
        && let Some(k) = name.strip_prefix("KEY_")
    {
        let mut s = k.to_ascii_lowercase();
        if let Some(f) = s.get_mut(0..1) {
            f.make_ascii_uppercase();
        }
        return if k.len() <= 3 { k.to_owned() } else { s };
    }
    name.to_owned()
}

/// A pad direction or button of a [`ic_model::mapping::PadButton`] with a sign.
fn pad_label(text: &str) -> String {
    match text {
        "ABS_HAT0Y-" => "D-pad up".into(),
        "ABS_HAT0Y+" => "D-pad down".into(),
        "ABS_HAT0X-" => "D-pad left".into(),
        "ABS_HAT0X+" => "D-pad right".into(),
        other => Code::from_name(other)
            .map(code_label)
            .unwrap_or_else(|| other.to_owned()),
    }
}

/// What an action does, short (callouts, the Changed buttons list, toasts). `default` is what
/// the input does natively; `name_of` gives profile, preset and macro names.
pub fn action_label(
    action: &Action,
    default: &str,
    name_of: &dyn Fn(&str, &str) -> String,
) -> String {
    match action {
        Action::Default => default.to_owned(),
        Action::Disabled => "Disabled".into(),
        Action::Key(codes) => codes
            .iter()
            .map(|c| code_label(*c))
            .collect::<Vec<_>>()
            .join("+"),
        Action::MouseButton(c) => code_label(*c),
        Action::Wheel(WheelDirection::Up) => "Wheel up".into(),
        Action::Wheel(WheelDirection::Down) => "Wheel down".into(),
        Action::Controller(b) => format!("Pad {}", pad_label(&b.to_string())),
        Action::Macro(id) => format!("▶ {}", name_of("macro", id)),
        Action::Dpi(DpiAction::Next) => "Next DPI stage".into(),
        Action::Dpi(DpiAction::Previous) => "Previous DPI stage".into(),
        Action::Dpi(DpiAction::Set(n)) => format!("DPI stage {n}"),
        Action::Dpi(DpiAction::Hold(n)) => format!("Hold for DPI stage {n}"),
        Action::Profile(ProfileAction::Next) => "Next profile".into(),
        Action::Profile(ProfileAction::Previous) => "Previous profile".into(),
        Action::Profile(ProfileAction::Fixed(id)) => format!("Profile: {}", name_of("profile", id)),
        Action::Profile(ProfileAction::Cycle(l)) => format!("Cycle profiles ({})", l.len()),
        Action::Preset(PresetAction::Fixed(t)) => format!("Preset: {}", target_name(t, name_of)),
        Action::Preset(PresetAction::Cycle(l)) => format!("Cycle presets ({})", l.len()),
    }
}

fn target_name(t: &PresetTarget, name_of: &dyn Fn(&str, &str) -> String) -> String {
    match t {
        PresetTarget::NoPreset => "No preset".into(),
        PresetTarget::NoPresetExceptGlobal => "No preset (except Global buttons)".into(),
        PresetTarget::Preset(id) => name_of("preset", id),
    }
}

/// The small badge after a value: the behaviour and its interval.
pub fn behaviour_badge(m: &Mapping) -> String {
    let iv = m.interval();
    match m.behaviour {
        Behaviour::Normal => String::new(),
        Behaviour::Toggle => "Toggle".into(),
        Behaviour::Turbo => format!("↻ {iv}"),
        Behaviour::ToggleTurbo => format!("⟳ {iv}"),
    }
}
