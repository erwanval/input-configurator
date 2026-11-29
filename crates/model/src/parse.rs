//! The schema pass shared by every kind of file: the format version first, then strict
//! deserialisation, whose errors name the key and line (ADR 0015).

use serde::de::DeserializeOwned;
use toml_edit::DocumentMut;

use crate::{LoadError, VERSION};

/// Checks `version` before anything else, so a newer file with keys this version doesn't know
/// reads as "made by a newer version", not as broken.
pub(crate) fn parse<T: DeserializeOwned>(text: &str) -> Result<T, LoadError> {
    let doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| LoadError::Broken(one_line(&e.to_string())))?;
    match doc.get("version") {
        None => return Err(LoadError::Broken("`version` is missing".into())),
        Some(v) => match v.as_integer() {
            Some(v) if v == i64::from(VERSION) => {}
            Some(v) if v > i64::from(VERSION) => {
                return Err(LoadError::Newer(u32::try_from(v).unwrap_or(u32::MAX)));
            }
            _ => {
                return Err(LoadError::Broken(format!(
                    "`version` must be {VERSION}, found {}",
                    v.to_string().trim()
                )));
            }
        },
    }
    toml_edit::de::from_str(text).map_err(|e| LoadError::Broken(one_line(&e.to_string())))
}

/// `toml_edit` prints the line, the source text, a caret and the message on several lines; keep
/// it as one readable message that names the key through the source text:
/// "line 4, column 15 (`interval-ms = -5`): invalid value…".
pub(crate) fn one_line(e: &str) -> String {
    let mut lines = e.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else {
        return String::new();
    };
    let Some(at) = first.strip_prefix("TOML parse error at ") else {
        return e.trim().replace('\n', " ");
    };
    let mut source = None;
    let mut message = Vec::new();
    for l in lines {
        if l.starts_with('|') {
            continue;
        }
        match l.split_once(" | ") {
            Some((n, text)) if n.trim().parse::<u32>().is_ok() => source = Some(text.trim()),
            _ => message.push(l),
        }
    }
    match source {
        Some(s) if !s.is_empty() => {
            let s: String = if s.chars().count() > 60 {
                s.chars().take(59).chain(['…']).collect()
            } else {
                s.to_owned()
            };
            format!("{at} (`{s}`): {}", message.join(" "))
        }
        _ => format!("{at}: {}", message.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct T {
        version: u32,
        name: String,
    }

    #[test]
    fn version_first() {
        assert!(parse::<T>("version = 1\nname = \"a\"\n").is_ok());
        assert_eq!(
            parse::<T>("version = 7\nname = \"a\"\nfuture-key = 1\n").unwrap_err(),
            LoadError::Newer(7)
        );
        for text in [
            "name = \"a\"\n",
            "version = 0\nname = \"a\"\n",
            "version = \"1\"\n",
        ] {
            assert!(
                matches!(parse::<T>(text), Err(LoadError::Broken(_))),
                "{text}"
            );
        }
    }

    #[test]
    fn errors_name_the_line() {
        let LoadError::Broken(e) = parse::<T>("version = 1\nname = \"a\"\ntypo = 1\n").unwrap_err()
        else {
            panic!()
        };
        assert!(e.starts_with("line 3"), "{e}");
        assert!(e.contains("unknown field `typo`"), "{e}");
        assert!(!e.contains('\n'), "{e}");
        let LoadError::Broken(e) = parse::<T>("version = 1\n").unwrap_err() else {
            panic!()
        };
        assert!(e.contains("missing field `name`"), "{e}");
    }
}
