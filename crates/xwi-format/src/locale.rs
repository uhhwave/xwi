//! Locale TOML → a [`plan::LocaleTable`] (see `specs/manifest.md`).

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{FormatError, Result};
use crate::manifest::toml_error;
use crate::plan::{LocaleTable, keys, string_id};

pub const MAX_TEXT_CHARS: usize = 4096;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LocaleFile {
    /// BCP-47-ish tag; must equal the file name without `.toml`.
    pub locale: String,
    #[serde(default)]
    pub rtl: bool,
    /// String key → text.
    pub strings: BTreeMap<String, String>,
}

/// `[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*`
pub fn is_locale_tag(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let Some(language) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|part| {
        (2..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Dotted lowercase identifier: `[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*`
pub fn is_string_key(key: &str) -> bool {
    !key.is_empty()
        && key.split('.').all(|part| {
            let mut bytes = part.bytes();
            matches!(bytes.next(), Some(b'a'..=b'z'))
                && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// Check `{0}`, `{name}`, `{{`, `}}` usage. Returns the offending construct.
fn brace_problem(text: &str) -> Option<String> {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                    continue;
                }
                let mut inner = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    if next == '{' {
                        return Some("nested `{` inside placeholder".to_string());
                    }
                    inner.push(next);
                }
                if !closed {
                    return Some("unclosed `{`".to_string());
                }
                let positional = !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit());
                if !positional && !is_string_key(&inner) {
                    return Some(format!("invalid placeholder `{{{inner}}}`"));
                }
            }
            '}' => {
                if chars.peek() == Some(&'}') {
                    chars.next();
                    continue;
                }
                return Some("single `}` (write `}}` for a literal brace)".to_string());
            }
            _ => {}
        }
    }
    None
}

impl LocaleFile {
    /// Validate and compile one locale table. `file` names the source file;
    /// `expected_locale` is the file stem, which must equal `locale`.
    pub fn resolve(&self, file: &str, expected_locale: Option<&str>) -> Result<LocaleTable> {
        let mut issues = Vec::new();
        if !is_locale_tag(&self.locale) {
            issues.push(format!(
                "{file}: locale: `{}` is not a valid locale tag",
                self.locale
            ));
        }
        if let Some(stem) = expected_locale {
            if stem != self.locale {
                issues.push(format!(
                    "{file}: locale: `{}` does not match the file name `{stem}.toml`",
                    self.locale
                ));
            }
        }
        if self.strings.is_empty() {
            issues.push(format!(
                "{file}: strings: at least one string key is required"
            ));
        }
        for (key, value) in &self.strings {
            if !is_string_key(key) {
                issues.push(format!(
                    "{file}: strings.{key}: key must be a dotted lowercase identifier"
                ));
            }
            if value.chars().count() > MAX_TEXT_CHARS {
                issues.push(format!(
                    "{file}: strings.{key}: text is longer than {MAX_TEXT_CHARS} characters"
                ));
            }
            if let Some(problem) = brace_problem(value) {
                issues.push(format!("{file}: strings.{key}: {problem}"));
            }
            if value
                .chars()
                .any(|c| (c as u32) < 0x20 && c != '\n' && c != '\t')
            {
                issues.push(format!(
                    "{file}: strings.{key}: text contains a control character"
                ));
            }
        }
        for required in keys::REQUIRED {
            if !self.strings.contains_key(*required) {
                issues.push(format!(
                    "{file}: strings.{required}: required key is missing"
                ));
            }
        }
        // Every key must derive a distinct ID.
        let mut by_id: BTreeMap<u32, &str> = BTreeMap::new();
        for key in self.strings.keys() {
            let id = string_id(key);
            if let Some(previous) = by_id.insert(id, key) {
                issues.push(format!(
                    "{file}: strings.{key}: string_id {id} collides with key `{previous}`"
                ));
            }
        }
        if !issues.is_empty() {
            return Err(FormatError::Manifest(issues.join("\n")));
        }
        let pairs: Vec<(&str, &str)> = self
            .strings
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        LocaleTable::from_keys(&self.locale, self.rtl, &pairs)
    }
}

/// Parse locale TOML text. `file` is used in error messages.
/// CRLF and a UTF-8 BOM are normalized so Windows-authored or
/// `core.autocrlf`-checked-out files parse identically to LF files.
pub fn parse_locale(text: &str, file: &str) -> Result<LocaleFile> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n");
        normalized.as_str()
    } else {
        text
    };
    toml::from_str::<LocaleFile>(text).map_err(|e| toml_error(file, &e))
}

/// Read, parse, and resolve one `<locale>.toml` file; the file stem must equal
/// the `locale` field.
pub fn load_locale(path: &Path) -> Result<LocaleTable> {
    let file = path.display().to_string();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| FormatError::Manifest(format!("{file}: file name is not valid UTF-8")))?;
    let text = std::fs::read_to_string(path).map_err(|e| FormatError::Io {
        path: file.clone(),
        message: e.to_string(),
    })?;
    parse_locale(&text, &file)?.resolve(&file, Some(stem))
}

/// Check that every locale defines the same set of strings as the default
/// locale (required by the builder; `specs/plan-format.md`). Returns the first
/// mismatch naming the locale and the derived string ID.
pub fn check_same_key_sets(default: &LocaleTable, others: &[LocaleTable]) -> Result<()> {
    let default_ids: Vec<u32> = default.strings.iter().map(|(id, _)| *id).collect();
    for table in others {
        let ids: Vec<u32> = table.strings.iter().map(|(id, _)| *id).collect();
        if ids == default_ids {
            continue;
        }
        let missing: Vec<String> = default_ids
            .iter()
            .filter(|id| ids.binary_search(id).is_err())
            .map(|id| id.to_string())
            .collect();
        let extra: Vec<String> = ids
            .iter()
            .filter(|id| default_ids.binary_search(id).is_err())
            .map(|id| id.to_string())
            .collect();
        return Err(FormatError::Manifest(format!(
            "locale `{}`: string set differs from default locale `{}` (missing ids: [{}], extra ids: [{}])",
            table.locale_id,
            default.locale_id,
            missing.join(", "),
            extra.join(", ")
        )));
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::plan::keys;

    pub(crate) fn en_pairs() -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = keys::REQUIRED
            .iter()
            .map(|k| ((*k).to_string(), format!("text for {k}")))
            .collect();
        for (key, value) in pairs.iter_mut() {
            if key == keys::WELCOME_TITLE {
                *value = "Welcome to {name}".to_string();
            }
            if key == keys::PROGRESS_PERCENT {
                *value = "{0}%".to_string();
            }
        }
        pairs
    }

    fn locale_toml(locale: &str, rtl: bool, pairs: &[(String, String)]) -> String {
        let mut out = format!("locale = \"{locale}\"\nrtl = {rtl}\n\n[strings]\n");
        for (key, value) in pairs {
            out.push_str(&format!(
                "\"{key}\" = \"{}\"\n",
                value.replace('\\', "\\\\").replace('"', "\\\"")
            ));
        }
        out
    }

    #[test]
    fn tag_and_key_rules() {
        for ok in ["en", "en-US", "pt-BR", "zh-Hans", "de-CH-1996"] {
            assert!(is_locale_tag(ok), "{ok}");
        }
        for bad in [
            "",
            "e",
            "engg",
            "en_US",
            "en-",
            "en-a",
            "en-toolongsubtag",
            "1n-US",
            "en-é",
        ] {
            assert!(!is_locale_tag(bad), "{bad}");
        }
        for ok in [
            "a",
            "welcome.title",
            "progress.stage.rolling_back",
            "x1.y2_z",
        ] {
            assert!(is_string_key(ok), "{ok}");
        }
        for bad in [
            "",
            "Welcome",
            "welcome..title",
            "welcome.TITLE",
            "1abc",
            ".a",
            "a.",
            "a-b",
        ] {
            assert!(!is_string_key(bad), "{bad}");
        }
    }

    #[test]
    fn brace_rules() {
        assert_eq!(brace_problem("plain"), None);
        assert_eq!(brace_problem("{0}% and {name}"), None);
        assert_eq!(brace_problem("literal {{ and }}"), None);
        assert_eq!(brace_problem("{0}}}"), None);
        assert!(brace_problem("{").is_some());
        assert!(brace_problem("}").is_some());
        assert!(brace_problem("{0").is_some());
        assert!(brace_problem("{}").is_some());
        assert!(brace_problem("{a b}").is_some());
        assert!(brace_problem("{Name}").is_some());
        assert_eq!(brace_problem("{{0}}"), None);
        assert_eq!(brace_problem("{{{0}}}"), None);
    }

    #[test]
    fn locale_resolves_and_round_trips_through_plan() {
        let pairs = en_pairs();
        let text = locale_toml("en-US", false, &pairs);
        let parsed = parse_locale(&text, "locales/en-US.toml").unwrap();
        let table = parsed.resolve("locales/en-US.toml", Some("en-US")).unwrap();
        assert_eq!(table.locale_id, "en-US");
        assert!(!table.rtl);
        assert_eq!(
            table.get_key(keys::WELCOME_TITLE),
            Some("Welcome to {name}")
        );
        assert_eq!(table.get_key(keys::PROGRESS_PERCENT), Some("{0}%"));
        assert_eq!(table.strings.len(), keys::REQUIRED.len());
        assert_eq!(table.get_key("options.dir"), Some("text for options.dir"));
    }

    #[test]
    fn rejects_missing_required_key_and_file_mismatch() {
        let mut pairs = en_pairs();
        pairs.retain(|(k, _)| k != keys::FINISH_CLOSE);
        let text = locale_toml("en-US", false, &pairs);
        let parsed = parse_locale(&text, "locales/en-US.toml").unwrap();
        let err = parsed
            .resolve("locales/en-US.toml", Some("en-US"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("strings.finish.close"), "{err}");
        assert!(err.contains("required key is missing"), "{err}");

        let pairs = en_pairs();
        let text = locale_toml("en-US", false, &pairs);
        let parsed = parse_locale(&text, "locales/de-DE.toml").unwrap();
        let err = parsed
            .resolve("locales/de-DE.toml", Some("de-DE"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not match the file name"), "{err}");
    }

    #[test]
    fn rejects_unknown_top_level_key() {
        let pairs = en_pairs();
        let mut text = locale_toml("en-US", false, &pairs);
        text.push_str("extra = 1\n");
        let err = parse_locale(&text, "locales/en-US.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("locales/en-US.toml"), "{err}");
        assert!(err.contains("extra"), "{err}");
    }

    #[test]
    fn rejects_bad_keys_values_and_braces() {
        let mut pairs = en_pairs();
        pairs.push(("Bad Key".into(), "x".into()));
        for (key, value) in pairs.iter_mut() {
            if key == "welcome.body" {
                *value = "{oops".into();
            }
        }
        let text = locale_toml("en-US", false, &pairs);
        let parsed = parse_locale(&text, "en-US.toml").unwrap();
        let err = parsed
            .resolve("en-US.toml", Some("en-US"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("strings.Bad Key"), "{err}");
        assert!(err.contains("strings.welcome.body"), "{err}");
        assert!(err.contains("unclosed"), "{err}");
    }

    #[test]
    fn key_sets_must_match_between_locales() {
        let pairs = en_pairs();
        let mut p: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let default = LocaleTable::from_keys("en-US", false, &p).unwrap();
        let de = LocaleTable::from_keys("de-DE", false, &p).unwrap();
        check_same_key_sets(&default, &[de.clone()]).unwrap();

        p.pop();
        let de_short = LocaleTable::from_keys("de-DE", false, &p).unwrap();
        let err = check_same_key_sets(&default, &[de_short])
            .unwrap_err()
            .to_string();
        assert!(err.contains("de-DE"), "{err}");
        assert!(err.contains("missing ids"), "{err}");
    }
}
