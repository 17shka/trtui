//! YAML writer for translation files.
//!
//! Writes YAML 1.2-compatible output where `on`, `yes` or `no` are plain strings.
//! Many tools (PyYAML, Ruby, js-yaml 3) still read YAML 1.1, where these words
//! are booleans, `<<` is a merge key and `1_000` is a number. Every string that
//! YAML 1.1 would read as something else is written in double quotes; the rest
//! stays plain.

use std::collections::BTreeMap;

use hashlink::linked_hash_map::LinkedHashMap;
use yaml_rust2::Yaml;

/// Characters that cannot start a plain scalar.
const INDICATORS: &[char] = &[
    '-', '?', ':', ',', '[', ']', '{', '}', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`',
];

/// Writes a translation tree: nested mappings in block style, scalars plain
/// where that is unambiguous, sequences in flow style.
///
/// An empty catalog is written as an empty file, not as `{}`.
pub fn to_string(value: &Yaml) -> Result<String, String> {
    to_string_commented(value, None, &BTreeMap::new())
}

/// Writes a translation tree with a file header and comments for dot paths.
pub fn to_string_commented(
    value: &Yaml,
    header: Option<&str>,
    comments: &BTreeMap<String, String>,
) -> Result<String, String> {
    let mut out = String::new();
    if let Some(header) = header {
        push_comment(&mut out, header, 0);
        out.push('\n');
    }
    match value {
        Yaml::Hash(map) if !map.is_empty() => write_mapping(&mut out, map, 0, "", comments)?,
        Yaml::Hash(_) => {}
        other => {
            out.push_str(&inline(other)?);
            out.push('\n');
        }
    }
    Ok(out)
}

/// Writes one language section of a combined document.
pub fn to_string_section(
    code: &str,
    value: &Yaml,
    header: Option<&str>,
    comments: &BTreeMap<String, String>,
) -> Result<String, String> {
    let mut out = String::new();
    if let Some(header) = header {
        push_comment(&mut out, header, 0);
    }
    out.push_str(&inline(&Yaml::String(code.to_string()))?);
    out.push(':');
    match value {
        Yaml::Hash(map) if !map.is_empty() => {
            out.push('\n');
            write_mapping(&mut out, map, 2, "", comments)?;
        }
        Yaml::Hash(_) => out.push_str(" {}\n"),
        other => {
            out.push(' ');
            out.push_str(&inline(other)?);
            out.push('\n');
        }
    }
    Ok(out)
}

fn write_mapping(
    out: &mut String,
    map: &LinkedHashMap<Yaml, Yaml>,
    indent: usize,
    prefix: &str,
    comments: &BTreeMap<String, String>,
) -> Result<(), String> {
    for (key, value) in map {
        let path = key.as_str().map(|name| {
            if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}.{name}")
            }
        });
        if let Some(comment) = path.as_deref().and_then(|path| comments.get(path)) {
            push_comment(out, comment, indent);
        }
        out.push_str(&" ".repeat(indent));
        out.push_str(&inline(key)?);
        out.push(':');
        match value {
            Yaml::Hash(inner) if !inner.is_empty() => {
                out.push('\n');
                let child_prefix = path.as_deref().unwrap_or(prefix);
                write_mapping(out, inner, indent + 2, child_prefix, comments)?;
            }
            other => {
                out.push(' ');
                out.push_str(&inline(other)?);
                out.push('\n');
            }
        }
    }
    Ok(())
}

/// Writes comment lines with the given indentation.
fn push_comment(out: &mut String, comment: &str, indent: usize) {
    let pad = " ".repeat(indent);
    for line in comment.lines() {
        out.push_str(&pad);
        if line.trim().is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str("# ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
}

/// Converts a Yaml value to a serde_json::Value for JSON serialization of arrays/mappings.
fn yaml_to_json(value: &Yaml) -> serde_json::Value {
    match value {
        Yaml::Null => serde_json::Value::Null,
        Yaml::Boolean(b) => serde_json::Value::Bool(*b),
        Yaml::String(s) => serde_json::Value::String(s.clone()),
        Yaml::Integer(i) => serde_json::Value::Number((*i).into()),
        Yaml::Real(s) => serde_json::Value::Number(
            serde_json::Number::from_f64(s.parse::<f64>().unwrap_or(0.0))
                .unwrap_or(serde_json::Number::from(0)),
        ),
        Yaml::Array(items) => serde_json::Value::Array(items.iter().map(yaml_to_json).collect()),
        Yaml::Hash(map) => serde_json::Value::Object(
            map.iter()
                .filter_map(|(k, v)| {
                    let key = k.as_str()?;
                    Some((key.to_string(), yaml_to_json(v)))
                })
                .collect(),
        ),
        Yaml::Alias(_) | Yaml::BadValue => serde_json::Value::Null,
    }
}

/// One-line form of a value.
fn inline(value: &Yaml) -> Result<String, String> {
    match value {
        Yaml::String(text) if needs_quotes(text) => Ok(quoted(text)),
        Yaml::String(text) => Ok(text.clone()),
        Yaml::Null => Ok("null".to_string()),
        Yaml::Boolean(b) => Ok(b.to_string()),
        Yaml::Integer(i) => Ok(i.to_string()),
        Yaml::Real(s) => Ok(s.clone()),
        Yaml::Alias(_) | Yaml::BadValue => Ok(String::new()),
        Yaml::Array(_) | Yaml::Hash(_) => {
            serde_json::to_string(&yaml_to_json(value)).map_err(|e| e.to_string())
        }
    }
}

/// A JSON string is also a valid YAML double-quoted scalar.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a string always serializes to JSON")
}

/// Would a plain scalar be read as something other than this string.
fn needs_quotes(text: &str) -> bool {
    text.is_empty()
        || text.trim() != text
        || text.starts_with(INDICATORS)
        || text.contains(": ")
        || text.contains(" #")
        || text.ends_with(':')
        || text.chars().any(char::is_control)
        || is_yaml11_special(text)
}

/// Words and number forms that YAML 1.1 reads as bool, null, merge or value
/// key, number or timestamp. Quoting a few harmless strings is acceptable.
fn is_yaml11_special(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "y", "yes", "n", "no", "true", "false", "on", "off", "null", "~", "<<", "=",
    ];
    let lower = text.to_ascii_lowercase();
    if WORDS.contains(&lower.as_str()) {
        return true;
    }

    let unsigned = text.trim_start_matches(['+', '-']);
    if matches!(unsigned.to_ascii_lowercase().as_str(), ".inf" | ".nan") {
        return true;
    }

    // Decimal, hex (0x), octal (0o), binary (0b), sexagesimal (1:20),
    // underscores (1_000) and dates (2024-01-01).
    let starts_numeric =
        unsigned.starts_with(|c: char| c.is_ascii_digit()) || unsigned.starts_with('.');
    starts_numeric
        && text
            .chars()
            .all(|c| c.is_ascii_hexdigit() || " xXoObB_.:+-tT".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> Yaml {
        let mut mapping = LinkedHashMap::new();
        for (k, v) in pairs {
            mapping.insert(Yaml::String(k.to_string()), Yaml::String(v.to_string()));
        }
        Yaml::Hash(mapping)
    }

    #[test]
    fn yaml11_booleans_are_quoted_as_keys_and_values() {
        let text = to_string(&map(&[("on", "off"), ("Yes", "NO"), ("y", "n")])).unwrap();
        assert_eq!(text, "\"on\": \"off\"\n\"Yes\": \"NO\"\n\"y\": \"n\"\n");
    }

    #[test]
    fn null_merge_and_value_keys_are_quoted() {
        let text = to_string(&map(&[("null", "~"), ("<<", "="), ("NULL", "x")])).unwrap();
        assert_eq!(text, "\"null\": \"~\"\n\"<<\": \"=\"\n\"NULL\": x\n");
    }

    #[test]
    fn numbers_and_dates_are_quoted() {
        for word in [
            "1.0",
            "0x1F",
            "1_000",
            "1:20",
            "2024-01-01",
            ".inf",
            "-.nan",
            "42",
        ] {
            assert!(needs_quotes(word), "{word} must be quoted");
        }
    }

    #[test]
    fn ordinary_text_stays_plain() {
        for word in [
            "hello",
            "Settings",
            "Ctrl+D",
            "Hello world",
            "ключ",
            "Save as…",
        ] {
            assert!(!needs_quotes(word), "{word} must stay plain");
        }
    }

    #[test]
    fn indicators_and_separators_are_quoted() {
        for word in [
            "-item",
            "a: b",
            "tail:",
            "x #note",
            " padded ",
            "",
            "multi\nline",
        ] {
            assert!(needs_quotes(word), "{word:?} must be quoted");
        }
    }

    #[test]
    fn output_reads_back_as_the_same_strings() {
        let mut inner = LinkedHashMap::new();
        inner.insert(
            Yaml::String("yes".to_string()),
            Yaml::String("on: ok".to_string()),
        );
        inner.insert(
            Yaml::String("empty".to_string()),
            Yaml::String("".to_string()),
        );
        inner.insert(
            Yaml::String("list".to_string()),
            Yaml::Array(vec![
                Yaml::String("no".to_string()),
                Yaml::String("a".to_string()),
            ]),
        );
        inner.insert(
            Yaml::String("nothing".to_string()),
            Yaml::Hash(LinkedHashMap::new()),
        );
        let mut root = LinkedHashMap::new();
        root.insert(Yaml::String("settings".to_string()), Yaml::Hash(inner));
        root.insert(
            Yaml::String("multi".to_string()),
            Yaml::String("line one\nline two".to_string()),
        );
        root.insert(Yaml::String("version".to_string()), Yaml::Integer(2));
        let original = Yaml::Hash(root);

        let text = to_string(&original).unwrap();
        let parsed = yaml_rust2::YamlLoader::load_from_str(&text)
            .unwrap()
            .remove(0);
        assert_eq!(parsed, original, "written as:\n{text}");
    }

    #[test]
    fn empty_mapping_is_written_as_empty_file() {
        assert_eq!(to_string(&Yaml::Hash(LinkedHashMap::new())).unwrap(), "");
    }

    #[test]
    fn empty_nested_mapping_stays_flow() {
        let mut map_inner = LinkedHashMap::new();
        map_inner.insert(
            Yaml::String("group".to_string()),
            Yaml::Hash(LinkedHashMap::new()),
        );
        assert_eq!(to_string(&Yaml::Hash(map_inner)).unwrap(), "group: {}\n");
    }
}
