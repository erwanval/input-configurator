//! Key labels in the user's layout (SPEC §5.2 Keys and keyboard layout): the first layout of
//! KDE's list, or `XKB_DEFAULT_LAYOUT` outside KDE, read once when the GUI starts. Key actions
//! store physical positions (`KEY_Q`); on AZERTY `KEY_Q` is shown as "A".

use std::collections::BTreeMap;
use std::ffi::CString;
use std::sync::OnceLock;

/// The layout and variant the labels follow: KDE's first, else XKB's environment, else `us`.
pub fn current() -> (String, String) {
    read().unwrap_or_else(|| ("us".into(), String::new()))
}

/// KDE's first layout, else XKB's environment; `None` when neither says (the import's layout
/// check is then skipped, SPEC §5.1 Import).
pub fn read() -> Option<(String, String)> {
    let kde = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".config")))
        .and_then(|d| std::fs::read_to_string(d.join("kxkbrc")).ok());
    let first = |text: &str, key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.split(',').next())
            .map(|v| v.trim().to_owned())
    };
    if let Some(text) = kde
        && let Some(layout) = first(&text, "LayoutList=").filter(|l| !l.is_empty())
    {
        return Some((layout, first(&text, "VariantList=").unwrap_or_default()));
    }
    let env = |k| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.split(',').next().map(str::to_owned))
    };
    Some((
        env("XKB_DEFAULT_LAYOUT").filter(|l| !l.is_empty())?,
        env("XKB_DEFAULT_VARIANT").unwrap_or_default(),
    ))
}

/// `fr` or `fr(oss)`, as an `.icx` records it (ADR 0015).
pub fn as_icx((layout, variant): &(String, String)) -> String {
    if variant.is_empty() {
        layout.clone()
    } else {
        format!("{layout}({variant})")
    }
}

/// The other way round.
pub fn from_icx(s: &str) -> (String, String) {
    match s.split_once('(') {
        Some((l, v)) => (l.to_owned(), v.trim_end_matches(')').to_owned()),
        None => (s.to_owned(), String::new()),
    }
}

/// The character each evdev key types without modifiers in a layout, for the keys that type one.
pub fn characters(layout: &str, variant: &str) -> BTreeMap<u16, String> {
    use xkbcommon_dl::{xkb_context_flags, xkb_keymap_compile_flags, xkb_rule_names};
    let mut out = BTreeMap::new();
    let Some(x) = xkbcommon_dl::xkbcommon_option() else {
        return out;
    };
    let (Ok(layout), Ok(variant)) = (CString::new(layout), CString::new(variant)) else {
        return out;
    };
    // SAFETY: libxkbcommon's documented use: a context, a keymap from rule names whose strings
    // outlive the call, a state; every object is released before returning.
    unsafe {
        let ctx = (x.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS);
        if ctx.is_null() {
            return out;
        }
        let names = xkb_rule_names {
            rules: std::ptr::null(),
            model: std::ptr::null(),
            layout: layout.as_ptr(),
            variant: variant.as_ptr(),
            options: std::ptr::null(),
        };
        let keymap = (x.xkb_keymap_new_from_names)(
            ctx,
            &names,
            xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
        );
        if !keymap.is_null() {
            let state = (x.xkb_state_new)(keymap);
            if !state.is_null() {
                for code in 1u16..=0x7f {
                    let mut buf = [0 as std::ffi::c_char; 16];
                    let n = (x.xkb_state_key_get_utf8)(
                        state,
                        u32::from(code) + 8,
                        buf.as_mut_ptr(),
                        buf.len(),
                    );
                    if n > 0 {
                        let bytes: Vec<u8> = buf[..n as usize].iter().map(|b| *b as u8).collect();
                        if let Ok(s) = String::from_utf8(bytes)
                            && s.chars().all(|c| !c.is_control() && !c.is_whitespace())
                        {
                            out.insert(code, s.to_uppercase());
                        }
                    }
                }
                (x.xkb_state_unref)(state);
            }
            (x.xkb_keymap_unref)(keymap);
        }
        (x.xkb_context_unref)(ctx);
    }
    out
}

static LABELS: OnceLock<BTreeMap<u16, String>> = OnceLock::new();

/// Reads the layout once (when the GUI starts; switching layout later doesn't change labels).
pub fn init() {
    let (l, v) = current();
    let _ = LABELS.set(characters(&l, &v));
}

/// The label of an evdev key in the user's layout, if it types a character.
pub fn label(code: u16) -> Option<&'static str> {
    LABELS.get()?.get(&code).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn azerty_moves_letters_and_digits() {
        let fr = characters("fr", "");
        if fr.is_empty() {
            eprintln!("skipped: no libxkbcommon or XKB data");
            return; // no libxkbcommon or XKB data on this machine
        }
        // KEY_Q (16) types A, KEY_A (30) types Q, KEY_1 (2) types & on AZERTY.
        assert_eq!(fr.get(&16).map(String::as_str), Some("A"));
        assert_eq!(fr.get(&30).map(String::as_str), Some("Q"));
        assert_eq!(fr.get(&2).map(String::as_str), Some("&"));
        assert_eq!(characters("us", "").get(&16).map(String::as_str), Some("Q"));
    }
}
