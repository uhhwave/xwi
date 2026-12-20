//! Payload path validation (see `specs/archive.md`, "Path validation").

use crate::error::{FormatError, Result};

pub const MAX_PATH_UTF16: usize = 32_767;
pub const MAX_COMPONENT_UTF16: usize = 255;

pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

fn is_reserved_device(base: &str) -> bool {
    let upper = base.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    for prefix in ["COM", "LPT"] {
        if let Some(rest) = upper.strip_prefix(prefix) {
            // Windows reserves digits 1-9 and their superscript forms.
            if matches!(
                rest,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{00B9}"
                    | "\u{00B2}"
                    | "\u{00B3}"
            ) {
                return true;
            }
        }
    }
    false
}

/// Validate one archive/index path. Relative, `/`-separated, no traversal, no
/// device names, no characters Windows refuses in file names.
pub fn validate_index_path(path: &str) -> Result<()> {
    let err = |reason: &'static str| -> Result<()> {
        Err(FormatError::InvalidPath {
            path: path.to_string(),
            reason,
        })
    };

    if path.is_empty() {
        return err("empty path");
    }
    if utf16_len(path) > MAX_PATH_UTF16 {
        return err("longer than 32767 UTF-16 units");
    }
    if path.starts_with('/') {
        return err("absolute path");
    }
    if path.contains('\\') {
        return err("backslash separator");
    }
    for ch in path.chars() {
        if (ch as u32) < 0x20 || ch == '\u{7F}' {
            return err("control character");
        }
        if matches!(ch, ':' | '<' | '>' | '"' | '|' | '?' | '*') {
            return err("character not allowed in Windows paths");
        }
    }
    for component in path.split('/') {
        if component.is_empty() {
            return err("empty path component");
        }
        if component == "." || component == ".." {
            return err("relative path component");
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return err("component ends with a dot or space");
        }
        if utf16_len(component) > MAX_COMPONENT_UTF16 {
            return err("component longer than 255 UTF-16 units");
        }
        let base = component
            .split('.')
            .next()
            .unwrap_or(component)
            .trim_end_matches([' ', '.']);
        if is_reserved_device(base) {
            return err("reserved device name");
        }
    }
    Ok(())
}

/// Case-insensitive collision key. Windows compares names case-insensitively,
/// so `Foo/Bar.txt` and `foo/bar.txt` cannot coexist in one archive.
pub fn collision_key(path: &str) -> String {
    path.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_relative_paths() {
        for ok in [
            "app.exe",
            "bin/tool.exe",
            "assets/images/logo@2x.png",
            "locales/de-DE.pak",
            "a.b.c/file name with spaces.txt",
            "CONtract.txt",
            "com10.txt",
            "lpt.txt",
            "unicode/Ünïcödé.txt",
        ] {
            assert!(validate_index_path(ok).is_ok(), "should accept {ok}");
        }
    }

    #[test]
    fn rejects_unsafe_paths() {
        for bad in [
            "",
            "/abs/path",
            "\\abs\\path",
            "C:/drive/path",
            "C:relative",
            "a\\b",
            "a//b",
            "a/./b",
            "a/../b",
            "..",
            "../x",
            "trailing/",
            "trailing.",
            "trailing ",
            "a/b./c",
            "a/b /c",
            "ads:stream",
            "question?.txt",
            "star*.txt",
            "pipe|.txt",
            "quote\".txt",
            "angle<.txt",
            "control\u{0007}.txt",
            "con",
            "CON.txt",
            "con.tar.gz",
            "PRN",
            "aux.log",
            "nul",
            "COM1",
            "com9.dll",
            "LPT1.txt",
            "CON .txt",
            "com\u{00B9}",
        ] {
            assert!(validate_index_path(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn enforces_length_limits() {
        let long_component = "a".repeat(256);
        assert!(validate_index_path(&long_component).is_err());
        assert!(validate_index_path(&"a".repeat(255)).is_ok());

        let deep = vec!["dir"; 8_200].join("/");
        assert!(deep.len() > MAX_PATH_UTF16);
        assert!(validate_index_path(&deep).is_err());
    }
}
