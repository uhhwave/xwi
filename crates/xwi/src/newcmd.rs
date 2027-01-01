//! `xwi new` — create a starter project (`specs/cli.md`).

use std::path::{Path, PathBuf};

use xwi_format::plan::keys;

const THEME: &str = r##"# Theme v2 — every key is optional.
# Presets: "neutral" (default), "quiet-dark", "vivid".
preset = "neutral"

# Override only what you want to change. A few examples:
#
# [palette]
# brand = "#5B4BD6"
#
# [color]
# accent = "{palette.brand}"
#
# [type]
# family = "Segoe UI Variable Display"
# body = 15.0
#
# [layout]
# density = "compact"
# progress = "ring"
#
# [dark]
# surface = "#101820"
"##;

const WORKFLOW: &str = r#"name: build-installer

on:
  push:
  pull_request:

jobs:
  installer:
    runs-on: windows-latest
    steps:
      - uses: actions/checkout@v4
      # Put `xwi` and `stubs/` on PATH (see xWI releases), then build.
      - name: Build installer
        run: xwi build
"#;

fn escape_toml(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn locale_strings() -> Vec<(&'static str, &'static str)> {
    vec![
        (keys::WELCOME_TITLE, "Welcome to {name}"),
        (
            keys::WELCOME_BODY,
            "This wizard will install {name} {version} on your computer.",
        ),
        (keys::WELCOME_CANCEL, "Cancel"),
        (keys::OPTIONS_TITLE, "Choose install options"),
        (keys::OPTIONS_BODY, "Review where {name} will be installed."),
        (keys::OPTIONS_DIR, "Install location"),
        (keys::OPTIONS_LAUNCH, "Launch {name} after installation"),
        (keys::OPTIONS_BROWSE, "Browse\u{2026}"),
        (keys::OPTIONS_BROWSE_TITLE, "Select install location"),
        (keys::OPTIONS_BACK, "Back"),
        (keys::OPTIONS_CANCEL, "Cancel"),
        (keys::OPTIONS_INSTALL, "Install now"),
        (keys::PROGRESS_TITLE, "Installing {name}"),
        (keys::PROGRESS_STAGE_PREPARING, "Preparing"),
        (keys::PROGRESS_STAGE_EXTRACTING, "Extracting files"),
        (keys::PROGRESS_STAGE_FINISHING, "Finishing up"),
        (keys::PROGRESS_STAGE_ROLLING_BACK, "Rolling back"),
        (keys::PROGRESS_PERCENT, "{0}%"),
        (keys::FINISH_TITLE, "{name} is installed"),
        (
            keys::FINISH_BODY,
            "The installation completed successfully.",
        ),
        (keys::FINISH_LAUNCH, "Launch {name}"),
        (keys::FINISH_CLOSE, "Finish"),
        (keys::FAILURE_TITLE, "Installation failed"),
        (
            keys::FAILURE_BODY,
            "Nothing was changed, or changes were rolled back.",
        ),
        (keys::FAILURE_RETRY, "Try again"),
        (keys::FAILURE_CLOSE, "Close"),
        (keys::SCOPE_PER_USER, "Just me · no admin needed"),
        (keys::SCOPE_MACHINE, "Everyone on this PC · admin needed"),
        (keys::COMMON_VERSION, "Version {0}"),
        (keys::PROGRESS_CANCEL_HINT, "You can cancel at any time"),
        (keys::WELCOME_CONTINUE, "Continue"),
        (keys::WELCOME_STEP, "STEP 1 OF 2 · REVIEW"),
        (keys::OPTIONS_STEP, "STEP 2 OF 2 · OPTIONS"),
        (
            keys::WELCOME_DETAILS,
            "Installs {name} into the folder you choose\nAdds a Start menu shortcut\nRegisters {name} so you can uninstall it later",
        ),
        (
            keys::OPTIONS_BEFORE_INSTALL,
            "Nothing changes until you select Install now.",
        ),
        (keys::PKG_INTRODUCTION, "Introduction"),
        (keys::PKG_LICENSE, "License"),
        (keys::PKG_DESTINATION, "Destination"),
        (keys::PKG_INSTALL_TYPE, "Installation Type"),
        (keys::PKG_INSTALL, "Install"),
        (keys::PKG_SUMMARY, "Summary"),
        (keys::PKG_DESTINATION_TITLE, "Select a destination"),
        (
            keys::PKG_DESTINATION_BODY,
            "Choose where {name} installs. You can change the folder.",
        ),
        (keys::PKG_CUSTOMIZE_TITLE, "Customize installation"),
        (
            keys::PKG_CUSTOMIZE_BODY,
            "Choose which parts of {name} to install.",
        ),
        (keys::DRAG_TITLE, "Install {name}"),
        (
            keys::DRAG_BODY,
            "Drag the {name} icon onto the folder to install it.",
        ),
        (keys::DRAG_HINT, "Drag here to install"),
        (keys::DRAG_INSTALL, "Install"),
        // Optional runtime strings (English fallbacks exist in the engine, so
        // older or minimal locales stay valid). Listed here so new projects
        // can localize the built-in progress/uninstall/finish/failure copy.
        ("progress.cancel", "Cancel"),
        ("progress.cancelling", "Cancelling and undoing changes\u{2026}"),
        ("uninstall.cancel_hint", "This can take a moment."),
        ("finish.open_folder", "Open folder"),
        ("failure.copy_details", "Copy error details"),
        ("failure.copied", "Error details copied"),
        ("failure.open_log", "Open log"),
    ]
}

fn locale_file() -> String {
    let mut out = String::from("locale = \"en-US\"\nrtl = false\n\n[strings]\n");
    for (key, value) in locale_strings() {
        out.push_str(&format!("\"{key}\" = \"{}\"\n", escape_toml(value)));
    }
    out
}

fn sanitize_id(label: &str) -> String {
    let mut out = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "app".to_string()
    } else {
        trimmed
    }
}

fn output_name_for(dir: &Path) -> String {
    let raw = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "app".to_string());
    let mut out: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    out = out.trim_matches('.').to_string();
    if out.is_empty() {
        "app".to_string()
    } else {
        out
    }
}

fn display_name(dir: &Path) -> String {
    let raw = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "My App".to_string());
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if (c as u32) < 0x20 || c == '\u{7f}' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    let name: String = if trimmed.is_empty() {
        "My App".to_string()
    } else {
        trimmed.chars().take(64).collect()
    };
    name
}

fn dir_segment(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| {
            let c = *c;
            (c as u32) >= 0x20
                && c != '\u{7f}'
                && !matches!(
                    c,
                    ':' | '*' | '?' | '"' | '<' | '>' | '|' | '{' | '}' | '/' | '\\'
                )
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "App".to_string()
    } else {
        trimmed.to_string()
    }
}

fn detect_payload(root: &Path) -> Option<String> {
    for candidate in ["src-tauri/target/release", "dist", "target/release"] {
        if root.join(candidate).is_dir() {
            return Some(candidate.to_string());
        }
    }
    let release = root.join("bin").join("Release");
    let mut matches: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&release) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.to_ascii_lowercase().starts_with("net") {
                matches.push(format!("bin/Release/{name}"));
            }
        }
    }
    matches.sort();
    matches.into_iter().next()
}

fn manifest_text(id: &str, name: &str, output_name: &str, payload: &str) -> String {
    format!(
        r#"manifest_version = 1

[app]
id = "{id}"
name = "{name}"
version = "0.1.0"
publisher = ""

[install]
scope = "per-user"
dir = "${{LOCALAPPDATA}}\\Programs\\{dir}"
payload = "{payload}"
launch = ""
output_name = "{output_name}"

[ui]
theme = "assets/theme.toml"
default_locale = "en-US"
locales = "locales"

[archive]
mode = "auto"
slice_size = "2G"
"#,
        id = escape_toml(id),
        name = escape_toml(name),
        dir = escape_toml(&dir_segment(name)),
        payload = escape_toml(payload),
        output_name = escape_toml(output_name),
    )
}

fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)
}

pub fn run(dir: &Path, template: &str, detect: bool) -> Result<(), String> {
    if template != "app" {
        return Err(format!(
            "unknown template `{template}` (available templates: app)"
        ));
    }
    if dir.join("xwi.toml").exists() {
        return Err(format!(
            "`{}` already exists; refusing to overwrite an existing project",
            dir.join("xwi.toml").display()
        ));
    }
    let abs = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("current directory: {e}"))?
            .join(dir)
    };
    let name = display_name(&abs);
    let id = format!(
        "com.example.{}",
        sanitize_id(
            &abs.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        )
    );
    let output_name = output_name_for(&abs);
    let payload = if detect {
        detect_payload(&abs).unwrap_or_else(|| "payload".to_string())
    } else {
        "payload".to_string()
    };

    std::fs::create_dir_all(&abs).map_err(|e| format!("creating `{}`: {e}", abs.display()))?;
    let files: Vec<(PathBuf, Vec<u8>)> = vec![
        (
            abs.join("xwi.toml"),
            manifest_text(&id, &name, &output_name, &payload).into_bytes(),
        ),
        (
            abs.join("assets").join("theme.toml"),
            THEME.as_bytes().to_vec(),
        ),
        (
            abs.join("locales").join("en-US.toml"),
            locale_file().into_bytes(),
        ),
        (
            abs.join(".github").join("workflows").join("build.yml"),
            WORKFLOW.as_bytes().to_vec(),
        ),
    ];
    for (path, bytes) in &files {
        write_new(path, bytes).map_err(|e| format!("writing `{}`: {e}", path.display()))?;
    }
    // Keep the assets directory present even when there is no icon or logo yet.
    std::fs::create_dir_all(abs.join("assets"))
        .map_err(|e| format!("creating `{}`: {e}", abs.join("assets").display()))?;

    println!("Created {} project in `{}`", template, abs.display());
    println!("  xwi.toml");
    println!("  assets/theme.toml");
    println!("  locales/en-US.toml");
    println!("  .github/workflows/build.yml");
    if detect && payload != "payload" {
        println!("  detected payload directory: {payload}");
    } else {
        println!("  put your application files in `payload/` (or edit install.payload)");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_project_that_validates() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("My Cool App");
        run(&dir, "app", false).unwrap();
        let manifest = dir.join("xwi.toml");
        assert!(manifest.is_file());
        assert!(dir.join("assets/theme.toml").is_file());
        assert!(dir.join("locales/en-US.toml").is_file());
        assert!(dir.join(".github/workflows/build.yml").is_file());

        // Manifest parses and validates (payload does not have to exist yet,
        // icon is absent, locale/theme load).
        let project = xwi_format::compile::load_project(&manifest).unwrap();
        assert_eq!(project.manifest.app.name, "My Cool App");
        assert_eq!(project.manifest.app.id, "com.example.my-cool-app");
        assert_eq!(
            project.manifest.install.output_name.as_deref(),
            Some("MyCoolApp")
        );
        assert_eq!(project.manifest.install.payload, "payload");
        assert_eq!(project.locales.len(), 1);
    }

    #[test]
    fn refuses_to_overwrite() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("app");
        run(&dir, "app", false).unwrap();
        let err = run(&dir, "app", false).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert!(run(&dir, "game", false).is_err());
    }

    #[test]
    fn detect_prefills_payload() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("App");
        std::fs::create_dir_all(dir.join("src-tauri/target/release")).unwrap();
        run(&dir, "app", true).unwrap();
        let project = xwi_format::compile::load_project(&dir.join("xwi.toml")).unwrap();
        assert_eq!(project.manifest.install.payload, "src-tauri/target/release");

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("App");
        std::fs::create_dir_all(dir.join("bin/Release/net8.0-windows")).unwrap();
        run(&dir, "app", true).unwrap();
        let project = xwi_format::compile::load_project(&dir.join("xwi.toml")).unwrap();
        assert_eq!(
            project.manifest.install.payload,
            "bin/Release/net8.0-windows"
        );
    }
}
