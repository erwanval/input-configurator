//! Name rules (`SPEC.md` §5.1 Profiles, Names are unique; §6.5): trimmed, not empty, at most 64
//! characters, unique ignoring case, and generated names numbered ("X (copy 2)", "New profile 2").
//!
//! Changes made in the app follow them; a hand-edited name that breaks them still loads, with a
//! warning marker.

use crate::Warning;

pub const MAX_NAME: usize = 64;
/// The built-in presets' names, which no preset may take.
pub const RESERVED_PRESET_NAMES: [&str; 2] = ["No preset", "No preset (except Global buttons)"];

/// What kind of item a name belongs to, for messages and "Unnamed <kind>".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameKind {
    Profile,
    Preset,
    Macro,
}

impl NameKind {
    fn word(self) -> &'static str {
        match self {
            NameKind::Profile => "profile",
            NameKind::Preset => "preset",
            NameKind::Macro => "macro",
        }
    }
}

/// Names compare trimmed and ignoring case: "FPS" and "fps " clash.
pub fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// What the GUI shows: the trimmed name, or "Unnamed <kind>" for an empty one.
pub fn display_name(name: &str, kind: NameKind) -> String {
    match name.trim() {
        "" => format!("Unnamed {}", kind.word()),
        n => n.to_owned(),
    }
}

/// The rule a name breaks on its own (uniqueness needs the other items: [`clashes`]).
pub fn name_issue(name: &str, kind: NameKind) -> Option<String> {
    let n = name.trim();
    if n.is_empty() {
        Some("the name is empty".into())
    } else if n.chars().count() > MAX_NAME {
        Some(format!("the name is longer than {MAX_NAME} characters"))
    } else if kind == NameKind::Preset && RESERVED_PRESET_NAMES.iter().any(|r| same_name(r, n)) {
        Some(format!("“{n}” is the name of a built-in preset"))
    } else {
        None
    }
}

pub(crate) fn check_name(name: &str, kind: NameKind, warnings: &mut Vec<Warning>) {
    if let Some(issue) = name_issue(name, kind) {
        warnings.push(Warning::new("name", issue));
    }
}

/// Indices of the names that clash with another one in `names`.
pub fn clashes<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let keys: Vec<String> = names.into_iter().map(|n| n.trim().to_lowercase()).collect();
    (0..keys.len())
        .filter(|&i| {
            keys.iter()
                .enumerate()
                .any(|(j, k)| j != i && *k == keys[i])
        })
        .collect()
}

/// A generated name that isn't `taken`: `base` (or `base (suffix)`), then numbered from 2. When
/// the name ends with a parenthesis the number goes inside it ("Turbo A (Guest pad 2)"),
/// otherwise at the end ("New profile 2"). If it would pass 64 characters, `base` is shortened
/// to fit.
pub fn generate(base: &str, suffix: Option<&str>, taken: impl Fn(&str) -> bool) -> String {
    let base = base.trim();
    for n in 1u32.. {
        let tail = match (suffix, n) {
            (Some(s), 1) => format!(" ({s})"),
            (Some(s), n) => format!(" ({s} {n})"),
            (None, 1) => String::new(),
            (None, n) => format!(" {n}"),
        };
        let room = MAX_NAME.saturating_sub(tail.chars().count());
        let head: String = base.chars().take(room).collect();
        let name = format!("{}{tail}", head.trim_end());
        let name: String = name.trim().chars().take(MAX_NAME).collect();
        if !taken(&name) {
            return name;
        }
    }
    unreachable!("some number is free")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        assert!(same_name("FPS", " fps"));
        assert!(!same_name("FPS", "FPS 2"));
        assert_eq!(display_name("  ", NameKind::Macro), "Unnamed macro");
        assert_eq!(display_name(" Dash ", NameKind::Macro), "Dash");
        assert_eq!(name_issue("ok", NameKind::Preset), None);
        assert!(name_issue("", NameKind::Profile).is_some());
        assert!(name_issue(&"é".repeat(65), NameKind::Profile).is_some());
        assert_eq!(name_issue(&"é".repeat(64), NameKind::Profile), None);
        assert!(name_issue("no preset", NameKind::Preset).is_some());
        assert_eq!(name_issue("No preset", NameKind::Profile), None);
        assert_eq!(clashes(["A", "b", "a ", "c"]), [0, 2]);
    }

    #[test]
    fn generated() {
        let taken =
            |list: &'static [&'static str]| move |n: &str| list.iter().any(|t| same_name(t, n));
        assert_eq!(generate("New profile", None, taken(&[])), "New profile");
        assert_eq!(
            generate("New profile", None, taken(&["new profile"])),
            "New profile 2"
        );
        assert_eq!(
            generate(
                "New profile",
                None,
                taken(&["New profile", "New profile 2"])
            ),
            "New profile 3"
        );
        assert_eq!(generate("X", Some("copy"), taken(&[])), "X (copy)");
        assert_eq!(
            generate("X", Some("copy"), taken(&["X (copy)"])),
            "X (copy 2)"
        );
        assert_eq!(
            generate(
                "Turbo A",
                Some("Guest pad"),
                taken(&["Turbo A (Guest pad)"])
            ),
            "Turbo A (Guest pad 2)"
        );
        let long = "a".repeat(64);
        let name = generate(&long, Some("copy"), |_| false);
        assert_eq!(name.chars().count(), 64);
        assert!(name.ends_with("a (copy)"));
        let name = generate(&long, None, |n| n == long);
        assert_eq!(name, format!("{} 2", "a".repeat(62)));
    }
}
