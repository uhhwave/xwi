//! xWI Studio backend: project IO, validation, real-runtime preview, CLI bridge.
//!
//! The frontend is plain HTML/CSS/JS (no bundler). Every project edit lives in
//! memory as [`ProjectData`] until the user saves; `write_project` validates the
//! in-memory shape with the real `xwi-format` validators before touching disk,
//! then writes atomically.

use std::collections::BTreeMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{Emitter, Manager};

mod capture;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectData {
    pub path: String,
    pub manifest: Value,
    pub theme: Value,
    pub locales: BTreeMap<String, Value>,
    /// FNV-1a fingerprint of the project TOML files as last read or written.
    /// `write_project` refuses to overwrite files changed by another editor
    /// unless the caller clears this field (the Studio "Overwrite files" path).
    #[serde(default)]
    pub disk_hash: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunResult {
    pub exit_code: i32,
    pub output: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationResult {
    pub ok: bool,
    pub message: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThemeSummary {
    /// Base resolved colors (`#RRGGBB`, `#RRGGBBAA`, or `system`).
    pub colors: BTreeMap<String, String>,
    pub light: Option<BTreeMap<String, String>>,
    pub dark: Option<BTreeMap<String, String>>,
    /// Resolved values keyed by authoring path (`type.title`, `layout.window`, ...).
    pub values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SchemaInfo {
    pub required_keys: Vec<String>,
    pub scene_ids: Vec<u16>,
}

/// Window-close guard: the frontend keeps `dirty` in sync; a dirty window's
/// close is vetoed once so the webview can show Save / Discard / Cancel.
#[derive(Default)]
pub struct CloseState {
    dirty: AtomicBool,
    allow: AtomicBool,
}

fn theme_file_name(manifest: &Value) -> String {
    manifest
        .get("ui")
        .and_then(|t| t.get("theme"))
        .and_then(Value::as_str)
        .unwrap_or("theme.toml")
        .to_string()
}

fn locales_dir_name(manifest: &Value) -> String {
    manifest
        .get("ui")
        .and_then(|t| t.get("locales"))
        .and_then(Value::as_str)
        .unwrap_or("locales")
        .to_string()
}

fn canonical_dir(path: &str) -> Result<PathBuf, String> {
    let dir = fs::canonicalize(path).map_err(|e| format!("`{path}`: {e}"))?;
    if !dir.is_dir() {
        return Err(format!("`{}` is not a directory", dir.display()));
    }
    Ok(dir)
}

/// Strip the Windows verbatim prefix (`\\?\C:\...`) that `fs::canonicalize`
/// adds, so paths round-trip cleanly through TOML and the CLI.
fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy().to_string();
    text.strip_prefix(r"\\?\")
        .map(str::to_string)
        .unwrap_or(text)
}

/// True for a non-empty relative path with only normal components (no root,
/// drive prefix, or `..`). Keeps manifest-supplied names inside the project.
fn is_safe_relative(name: &str) -> bool {
    if name.trim().is_empty() || name.contains('\0') {
        return false;
    }
    let path = Path::new(name);
    if path.is_absolute() {
        return false;
    }
    let mut components = path.components();
    let mut any = false;
    for component in &mut components {
        match component {
            Component::Normal(_) => any = true,
            _ => return false,
        }
    }
    any
}

fn read_toml(path: &Path) -> Result<toml::Value, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("parsing {}: {e}", path.display()))
}

fn json_from_toml(value: &toml::Value) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn strip_nulls(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.retain(|_, v| !v.is_null());
            for v in map.values_mut() {
                strip_nulls(v);
            }
        }
        Value::Array(items) => {
            items.retain(|v| !v.is_null());
            for v in items {
                strip_nulls(v);
            }
        }
        _ => {}
    }
}

fn numeric_value(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

fn as_float(v: &mut Value) {
    if let Some(n) = numeric_value(v) {
        *v = json!(n);
    }
}

fn as_int(v: &mut Value) {
    if let Some(n) = numeric_value(v) {
        *v = json!(n.round() as i64);
    }
}

/// TOML distinguishes integers from floats; JavaScript does not, so a `26.0`
/// edited in the UI arrives as JSON integer `26`. Coerce every float-typed
/// theme field back to a float and every integer-typed field to an integer
/// before serializing, so the written TOML always deserializes cleanly.
fn normalize_theme(theme: &Value) -> Value {
    let mut theme = theme.clone();
    strip_nulls(&mut theme);
    let Some(root) = theme.as_object_mut() else {
        return theme;
    };
    let floats = |root: &mut serde_json::Map<String, Value>, section: &str, keys: &[&str]| {
        if let Some(obj) = root.get_mut(section).and_then(Value::as_object_mut) {
            for key in keys {
                if let Some(v) = obj.get_mut(*key) {
                    as_float(v);
                }
            }
        }
    };
    floats(
        root,
        "type",
        &[
            "display_scale",
            "body_scale",
            "caption_scale",
            "title",
            "heading",
            "body",
            "caption",
            "button",
            "percent",
            "logo",
        ],
    );
    if let Some(t) = root.get_mut("type").and_then(Value::as_object_mut) {
        for key in ["weight_display", "weight_body"] {
            if let Some(v) = t.get_mut(key) {
                as_int(v);
            }
        }
    }
    floats(root, "space", &["base", "scale"]);
    floats(root, "shape", &["control", "card"]);
    floats(root, "motion", &["spring_stiffness", "spring_damping"]);
    if let Some(m) = root.get_mut("motion").and_then(Value::as_object_mut) {
        for key in [
            "enter_ms",
            "exit_ms",
            "hover_ms",
            "press_ms",
            "stagger_ms",
            "progress_ms",
        ] {
            if let Some(v) = m.get_mut(key) {
                as_int(v);
            }
        }
    }
    floats(root, "branding", &["hero_opacity"]);
    floats(
        root,
        "drag",
        &[
            "follow_stiffness",
            "follow_damping",
            "lift_scale",
            "tilt_degrees",
            "magnet_radius",
            "magnet_strength",
            "pulse_amount",
            "motion_amount",
        ],
    );
    if let Some(d) = root.get_mut("drag").and_then(Value::as_object_mut) {
        if let Some(v) = d.get_mut("icon_size") {
            as_int(v);
        }
        if let Some(v) = d.get_mut("arrow_style") {
            // Accept the numeric wire values too (2 = flow, the default).
            if let Some(n) = v.as_u64() {
                let names = ["curved", "straight", "flow", "none"];
                if let Some(name) = names.get(n as usize) {
                    *v = json!(name);
                }
            }
        }
    }
    if let Some(l) = root.get_mut("layout").and_then(Value::as_object_mut) {
        if let Some(Value::Array(window)) = l.get_mut("window") {
            for v in window {
                as_int(v);
            }
        }
    }
    floats(
        root,
        "components",
        &[
            "card_border",
            "control_border",
            "ring_stroke",
            "ring_radius",
            "button_height",
        ],
    );
    theme
}

fn manifest_toml(data: &ProjectData) -> Result<String, String> {
    let mut manifest = data.manifest.clone();
    strip_nulls(&mut manifest);
    toml::to_string_pretty(&manifest).map_err(|e| format!("xwi.toml: {e}"))
}

fn theme_toml(data: &ProjectData) -> Result<String, String> {
    let theme = normalize_theme(&data.theme);
    toml::to_string_pretty(&theme).map_err(|e| format!("{}: {e}", theme_file_name(&data.manifest)))
}

fn locale_toml(id: &str, value: &Value) -> Result<String, String> {
    let mut value = value.clone();
    strip_nulls(&mut value);
    if let Some(obj) = value.as_object_mut() {
        obj.insert("locale".to_string(), Value::String(id.to_string()));
    }
    toml::to_string_pretty(&value).map_err(|e| format!("{id}.toml: {e}"))
}

#[tauri::command]
fn read_project(path: String) -> Result<ProjectData, String> {
    let dir = canonical_dir(&path)?;
    let manifest_value = read_toml(&dir.join("xwi.toml"))?;
    let manifest_json = json_from_toml(&manifest_value)?;
    let theme_file = theme_file_name(&manifest_json);
    if !is_safe_relative(&theme_file) {
        return Err(format!(
            "xwi.toml: ui.theme: `{theme_file}` must be a relative path inside the project"
        ));
    }
    let theme_json = json_from_toml(&read_toml(&dir.join(&theme_file))?)?;
    let locales_name = locales_dir_name(&manifest_json);
    if !is_safe_relative(&locales_name) {
        return Err(format!(
            "xwi.toml: ui.locales: `{locales_name}` must be a relative path inside the project"
        ));
    }
    let locales_dir = dir.join(&locales_name);
    let entries = fs::read_dir(&locales_dir)
        .map_err(|e| format!("reading {}: {e}", locales_dir.display()))?;
    let mut locales = BTreeMap::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) != Some("toml") || !p.is_file() {
            continue;
        }
        let stem = p
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("{}: invalid locale file name", p.display()))?
            .to_string();
        let value = read_toml(&p)?;
        locales.insert(stem, json_from_toml(&value)?);
    }
    let disk_hash = project_disk_hash(&dir).unwrap_or_default();
    Ok(ProjectData {
        path: display_path(&dir),
        manifest: manifest_json,
        theme: theme_json,
        locales,
        disk_hash,
    })
}

/// FNV-1a 64 over the bytes of every TOML file Studio reads or writes: the
/// manifest, the manifest's theme file, and `*.toml` in the locales dir.
/// Missing files simply contribute nothing; any external edit, addition or
/// deletion changes the fingerprint.
fn project_disk_hash(dir: &Path) -> Result<String, String> {
    let manifest_bytes = fs::read(dir.join("xwi.toml"))
        .map_err(|e| format!("reading {}: {e}", dir.join("xwi.toml").display()))?;
    let mut files: Vec<(String, Vec<u8>)> = vec![("xwi.toml".to_string(), manifest_bytes.clone())];
    if let Ok(parsed) = toml::from_str::<toml::Value>(&String::from_utf8_lossy(&manifest_bytes)) {
        if let Ok(json) = json_from_toml(&parsed) {
            let theme_file = theme_file_name(&json);
            if is_safe_relative(&theme_file) {
                let path = dir.join(&theme_file);
                if path.is_file() {
                    if let Ok(bytes) = fs::read(&path) {
                        files.push((theme_file.replace('\\', "/").to_lowercase(), bytes));
                    }
                }
            }
            let locales_name = locales_dir_name(&json);
            if is_safe_relative(&locales_name) {
                if let Ok(entries) = fs::read_dir(dir.join(&locales_name)) {
                    let mut names: Vec<String> = entries
                        .flatten()
                        .filter_map(|e| e.file_name().into_string().ok())
                        .filter(|n| n.to_ascii_lowercase().ends_with(".toml"))
                        .collect();
                    names.sort();
                    for name in names {
                        let path = dir.join(&locales_name).join(&name);
                        if let Ok(bytes) = fs::read(&path) {
                            files.push((format!("{locales_name}/{name}").to_lowercase(), bytes));
                        }
                    }
                }
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (name, bytes) in &files {
        mix(name.to_ascii_lowercase().as_bytes());
        mix(&[0]);
        mix(&(bytes.len() as u64).to_le_bytes());
        mix(bytes);
    }
    Ok(format!("{hash:016x}"))
}

fn last_write_map() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Serialize the project into TOML texts keyed by path, after running the real
/// `xwi-format` validators over them (the same ones `xwi build` uses). Returns
/// every issue joined with newlines; never writes anything.
fn serialize_and_validate(
    data: &ProjectData,
    dir: &Path,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut issues: Vec<String> = Vec::new();
    let mut files: Vec<(PathBuf, String)> = Vec::new();

    let label_dir = PathBuf::from(display_path(dir));
    let manifest_file = label_dir.join("xwi.toml").display().to_string();
    let manifest_text = manifest_toml(data)?;
    match xwi_format::manifest::parse_manifest(&manifest_text, &manifest_file) {
        Ok(manifest) => {
            if let Err(e) = manifest.validate(&manifest_file, dir) {
                issues.push(e.to_string());
            }
        }
        Err(e) => issues.push(e.to_string()),
    }
    files.push((dir.join("xwi.toml"), manifest_text));

    let theme_file = theme_file_name(&data.manifest);
    let theme_label = label_dir.join(&theme_file).display().to_string();
    if !is_safe_relative(&theme_file) {
        issues.push(format!(
            "{manifest_file}: ui.theme: `{theme_file}` must be a relative path inside the project"
        ));
    } else {
        let theme_text = theme_toml(data)?;
        let theme_base = dir.join(&theme_file);
        let theme_base = theme_base.parent().map(Path::to_path_buf);
        let resolved = xwi_format::theme::parse_theme(&theme_text, &theme_label)
            .and_then(|t| t.resolve_in(&theme_label, theme_base.as_deref()));
        if let Err(e) = resolved {
            issues.push(e.to_string());
        }
        files.push((dir.join(&theme_file), theme_text));
    }

    let locales_name = locales_dir_name(&data.manifest);
    if !is_safe_relative(&locales_name) {
        issues.push(format!(
            "{manifest_file}: ui.locales: `{locales_name}` must be a relative path inside the project"
        ));
    } else {
        let locales_dir = dir.join(&locales_name);
        let mut tables = Vec::new();
        let mut all_locales_ok = true;
        for (id, value) in &data.locales {
            if !xwi_format::locale::is_locale_tag(id) {
                issues.push(format!(
                    "{manifest_file}: locales: `{id}` is not a valid locale tag"
                ));
                all_locales_ok = false;
                continue;
            }
            let file = locales_dir.join(format!("{id}.toml"));
            let label = label_dir
                .join(&locales_name)
                .join(format!("{id}.toml"))
                .display()
                .to_string();
            let text = locale_toml(id, value)?;
            match xwi_format::locale::parse_locale(&text, &label)
                .and_then(|l| l.resolve(&label, Some(id)))
            {
                Ok(table) => tables.push(table),
                Err(e) => {
                    issues.push(e.to_string());
                    all_locales_ok = false;
                }
            }
            files.push((file, text));
        }
        if let Some(default_id) = data
            .manifest
            .get("ui")
            .and_then(|u| u.get("default_locale"))
            .and_then(Value::as_str)
        {
            match tables.iter().find(|t| t.locale_id == default_id) {
                Some(default_table) if all_locales_ok => {
                    let others: Vec<_> = tables
                        .iter()
                        .filter(|t| t.locale_id != default_id)
                        .cloned()
                        .collect();
                    if let Err(e) = xwi_format::locale::check_same_key_sets(default_table, &others)
                    {
                        issues.push(e.to_string());
                    }
                }
                Some(_) => {}
                None => issues.push(format!(
                    "{manifest_file}: ui.default_locale: `{default_id}` has no locale file"
                )),
            }
        }
    }

    if !issues.is_empty() {
        return Err(issues.join("\n"));
    }
    Ok(files)
}

#[tauri::command]
fn validate_project(data: ProjectData) -> ValidationResult {
    match canonical_dir(&data.path).and_then(|dir| serialize_and_validate(&data, &dir)) {
        Ok(_) => ValidationResult {
            ok: true,
            message: String::new(),
            lines: Vec::new(),
        },
        Err(message) => ValidationResult {
            ok: false,
            lines: message.lines().map(str::to_string).collect(),
            message,
        },
    }
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, text).map_err(|e| format!("writing {}: {e}", path.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("replacing {}: {e}", path.display()))
}

#[tauri::command]
fn write_project(mut data: ProjectData) -> Result<String, String> {
    let dir = canonical_dir(&data.path)?;
    data.path = display_path(&dir);
    // Validate everything before writing any file: a bad edit never leaves a
    // half-written project on disk.
    let files = serialize_and_validate(&data, &dir)?;
    // Save-conflict detection: refuse to overwrite TOML files edited outside
    // Studio since they were read (or since our own last write in this
    // process), so two editors or two Studio windows cannot silently clobber
    // each other. Clearing `disk_hash` explicitly forces an overwrite.
    if !data.disk_hash.is_empty() {
        let current = project_disk_hash(&dir)?;
        let key = display_path(&dir).to_lowercase();
        let last = last_write_map()
            .lock()
            .ok()
            .and_then(|map| map.get(&key).cloned());
        if current != data.disk_hash && last.as_deref() != Some(current.as_str()) {
            return Err(format!(
                "save conflict: project files in {} changed on disk since Studio opened them. Reload the project to pick up the other edits, or overwrite the files with your Studio version.",
                display_path(&dir)
            ));
        }
    }
    for (path, text) in &files {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("creating {}: {e}", parent.display()))?;
        }
        write_atomic(path, text)?;
    }
    // A deleted locale leaves its old file behind otherwise, and the next load
    // would resurrect it. Prune `<locale>.toml` files not in the model.
    let locales_dir = dir.join(locales_dir_name(&data.manifest));
    if let Ok(entries) = fs::read_dir(&locales_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") || !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if !data.locales.contains_key(stem) {
                let _ = fs::remove_file(&path);
            }
        }
    }
    if let Ok(new_hash) = project_disk_hash(&dir) {
        if let Ok(mut map) = last_write_map().lock() {
            map.insert(display_path(&dir).to_lowercase(), new_hash);
        }
    }
    Ok(format!(
        "Validated and saved {} file(s) in {}",
        files.len(),
        display_path(&dir)
    ))
}

#[tauri::command]
fn project_hash(path: String) -> Result<String, String> {
    let dir = canonical_dir(&path)?;
    project_disk_hash(&dir)
}

// ---------- New project scaffold ("New installer" setup wizard) ----------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewProjectRequest {
    pub parent: String,
    #[serde(default)]
    pub folder: String,
    pub app_name: String,
    #[serde(default)]
    pub app_id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub install_dir: String,
    #[serde(default)]
    pub payload_source: String,
    #[serde(default)]
    pub launch: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub recipe: String,
    #[serde(default = "default_true")]
    pub start_menu_shortcut: bool,
    #[serde(default)]
    pub desktop_shortcut: bool,
    /// Installer presentation style: windows (default), pkg or drag.
    #[serde(default)]
    pub ui_style: String,
    /// Optional `[drag]` theme overrides from the wizard (drag style).
    #[serde(default)]
    pub drag: Option<Value>,
}

/// One-click setup recipes shown in the wizard. The frontend applies these
/// to its plain fields, then `create_project` validates the recipe id.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WizardRecipeInfo {
    pub id: String,
    pub title: String,
    pub hint: String,
    pub scope: String,
    pub preset: String,
    pub start_menu_shortcut: bool,
    pub desktop_shortcut: bool,
}

const WIZARD_RECIPES: &[(&str, &str, &str, &str, &str, bool, bool)] = &[
    (
        "standard",
        "Standard app",
        "A classic per-user install with a Start menu shortcut.",
        "per-user",
        "neutral",
        true,
        false,
    ),
    (
        "game",
        "Game launcher",
        "Bold dark style with a desktop shortcut ready to play.",
        "per-user",
        "aurora",
        false,
        true,
    ),
    (
        "utility",
        "No-admin utility",
        "Small per-user tool with no admin prompt and a crisp dark style.",
        "per-user",
        "graphite",
        true,
        false,
    ),
    (
        "system-aware",
        "System-aware app",
        "Follows Windows light or dark mode with a calm ocean palette.",
        "per-user",
        "ocean",
        true,
        false,
    ),
];

pub fn is_known_recipe(id: &str) -> bool {
    WIZARD_RECIPES.iter().any(|r| r.0 == id)
}

#[tauri::command]
fn wizard_recipes() -> Vec<WizardRecipeInfo> {
    WIZARD_RECIPES
        .iter()
        .map(|(id, title, hint, scope, preset, start, desktop)| WizardRecipeInfo {
            id: (*id).to_string(),
            title: (*title).to_string(),
            hint: (*hint).to_string(),
            scope: (*scope).to_string(),
            preset: (*preset).to_string(),
            start_menu_shortcut: *start,
            desktop_shortcut: *desktop,
        })
        .collect()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedProject {
    pub path: String,
    pub copied_files: usize,
    pub copied_bytes: u64,
    pub launch: String,
    pub shortcuts: usize,
}

const STARTER_WORKFLOW: &str = r#"name: build-installer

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

/// Every string a fresh `en-US` locale starts with (the required keys plus
/// the optional runtime strings that have English fallbacks). Kept in step
/// with `crates/xwi/src/newcmd.rs`.
fn starter_strings() -> Vec<(&'static str, &'static str)> {
    use xwi_format::plan::keys;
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
        (keys::FINISH_BODY, "The installation completed successfully."),
        (keys::FINISH_LAUNCH, "Launch {name}"),
        (keys::FINISH_CLOSE, "Finish"),
        (keys::FAILURE_TITLE, "Installation failed"),
        (
            keys::FAILURE_BODY,
            "Nothing was changed, or changes were rolled back.",
        ),
        (keys::FAILURE_RETRY, "Try again"),
        (keys::FAILURE_CLOSE, "Close"),
        (keys::SCOPE_PER_USER, "Just me \u{2014} no admin needed"),
        (keys::SCOPE_MACHINE, "Everyone on this PC \u{2014} admin needed"),
        (keys::COMMON_VERSION, "Version {0}"),
        (keys::PROGRESS_CANCEL_HINT, "You can cancel at any time"),
        (keys::WELCOME_CONTINUE, "Continue"),
        (keys::WELCOME_STEP, "STEP 1 OF 2 \u{2014} REVIEW"),
        (keys::OPTIONS_STEP, "STEP 2 OF 2 \u{2014} OPTIONS"),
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
        ("progress.cancel", "Cancel"),
        (
            "progress.cancelling",
            "Cancelling and undoing changes\u{2026}",
        ),
        ("uninstall.cancel_hint", "This can take a moment."),
        ("finish.open_folder", "Open folder"),
        ("failure.copy_details", "Copy error details"),
        ("failure.copied", "Error details copied"),
        ("failure.open_log", "Open log"),
    ]
}

fn valid_hex_accent(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

fn slug_app_id(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    let trimmed = if trimmed.is_empty() { "app" } else { trimmed };
    format!("com.example.{trimmed}")
}

/// Folder/label-safe version of the app name (no separators or reserved
/// characters), used for the default project folder and install directory.
fn wizard_dir_segment(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if (c as u32) < 0x20
                || c == '\u{7f}'
                || matches!(
                    c,
                    ':' | '*' | '?' | '"' | '<' | '>' | '|' | '{' | '}' | '/' | '\\'
                )
            {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_end_matches(['.', ' ']);
    let leaf: String = trimmed.chars().take(64).collect();
    let leaf = leaf.trim().trim_end_matches(['.', ' ']);
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        "App".to_string()
    } else {
        leaf.to_string()
    }
}

fn wizard_output_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    out = out.trim_matches('.').to_string();
    if out.is_empty() {
        "App".to_string()
    } else {
        out.chars().take(48).collect()
    }
}

fn validate_new_folder_name(folder: &str) -> Result<(), String> {
    if folder.is_empty() || folder.chars().count() > 80 {
        return Err("Folder name must be 1 to 80 characters.".into());
    }
    if folder
        .chars()
        .any(|c| (c as u32) < 0x20 || c == '\u{7f}')
    {
        return Err("Folder name must not contain control characters.".into());
    }
    if folder.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*', '{', '}']) {
        return Err(
            "Folder name cannot contain < > : \" / \\ | ? * { or }. Pick a plain name such as MyApp."
                .into(),
        );
    }
    if folder.starts_with(' ') || folder.ends_with(' ') || folder.ends_with('.') {
        return Err("Folder name must not start with a space or end with a space or dot.".into());
    }
    if folder == "." || folder == ".." {
        return Err("Folder name cannot be `.` or `..`.".into());
    }
    let stem = folder.split('.').next().unwrap_or(folder).trim().to_ascii_uppercase();
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
        "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved.contains(&stem.as_str()) {
        return Err(format!(
            "`{folder}` is a reserved Windows name. Pick a different folder name."
        ));
    }
    Ok(())
}

/// Pick a launch target from a payload source folder: the exe matching the
/// derived output name if present, otherwise the only exe at the top level.
fn detect_launch(source: Option<&Path>, output_name: &str) -> Option<String> {
    let source = source?;
    let mut exes: Vec<String> = Vec::new();
    for entry in fs::read_dir(source).ok()?.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                exes.push(name.to_string());
            }
        }
    }
    exes.sort();
    if exes.is_empty() {
        return None;
    }
    let wanted = format!("{output_name}.exe").to_lowercase();
    if let Some(hit) = exes.iter().find(|n| n.to_lowercase() == wanted) {
        return Some(hit.clone());
    }
    if exes.len() == 1 {
        return Some(exes.remove(0));
    }
    None
}

fn copy_payload_tree(
    src: &Path,
    dst: &Path,
    files: &mut usize,
    bytes: &mut u64,
) -> Result<(), String> {
    let entries = fs::read_dir(src).map_err(|e| format!("reading `{}`: {e}", src.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("reading `{}`: {e}", src.display()))?;
        let path = entry.path();
        let kind = entry
            .file_type()
            .map_err(|e| format!("reading `{}`: {e}", path.display()))?;
        if kind.is_symlink() {
            continue;
        }
        let out = dst.join(entry.file_name());
        if kind.is_dir() {
            fs::create_dir_all(&out)
                .map_err(|e| format!("creating `{}`: {e}", out.display()))?;
            copy_payload_tree(&path, &out, files, bytes)?;
        } else if kind.is_file() {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            fs::copy(&path, &out).map_err(|e| {
                format!("copying `{}` to `{}`: {e}", path.display(), out.display())
            })?;
            *files += 1;
            *bytes += len;
        }
    }
    Ok(())
}

/// Create a brand-new, immediately valid xWI project from the setup wizard.
/// Everything is validated in memory with the same `xwi-format` validators as
/// `xwi build` before a single file is written; any later failure removes the
/// folder we just created.
struct PreparedProject {
    data: ProjectData,
    target: PathBuf,
    target_display: String,
    launch: String,
    shortcuts: usize,
    payload_source: Option<PathBuf>,
}

/// Validate a wizard request and build the in-memory project, without touching
/// the disk. Shared by `create_project` (which then writes and copies payload)
/// and `preview_wizard` (which renders the draft through the real stub).
fn prepare_project(
    req: &NewProjectRequest,
    allow_existing_target: bool,
) -> Result<PreparedProject, String> {
    let name = req.app_name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err("App name must be 1 to 64 characters.".into());
    }
    if name
        .chars()
        .any(|c| (c as u32) < 0x20 || c == '\u{7f}')
    {
        return Err("App name must not contain control characters.".into());
    }
    let version = if req.version.trim().is_empty() {
        "1.0.0"
    } else {
        req.version.trim()
    };
    let publisher = req.publisher.trim();
    if publisher.chars().count() > 128 {
        return Err("Publisher must be at most 128 characters.".into());
    }
    let scope = match req.scope.trim() {
        "" | "per-user" => "per-user",
        "machine" => "machine",
        "auto" => "auto",
        other => {
            return Err(format!(
                "Unknown install scope `{other}` (use per-user, machine or auto)."
            ));
        }
    };
    let preset = match req.preset.trim() {
        "" => "neutral",
        value => {
            if let Some(known) = xwi_format::theme::PRESET_NAMES
                .iter()
                .find(|name| **name == value)
            {
                *known
            } else {
                return Err(format!(
                    "Unknown theme preset `{value}` (use one of: {}).",
                    xwi_format::theme::PRESET_NAMES.join(", ")
                ));
            }
        }
    };
    let recipe = match req.recipe.trim() {
        "" | "standard" => "standard",
        value if is_known_recipe(value) => value,
        other => {
            return Err(format!(
                "Unknown recipe `{other}` (use standard, game, utility or system-aware)."
            ));
        }
    };
    let _ = recipe;
    let ui_style = match req.ui_style.trim() {
        "" | "windows" => "windows",
        "pkg" => "pkg",
        "drag" => "drag",
        other => {
            return Err(format!(
                "Unknown installer style `{other}` (use windows, pkg or drag)."
            ));
        }
    };
    let accent = req.accent.trim();
    if !accent.is_empty() && !valid_hex_accent(accent) {
        return Err(format!(
            "Accent color `{accent}` must look like #RRGGBB."
        ));
    }
    let folder = if req.folder.trim().is_empty() {
        wizard_dir_segment(name)
    } else {
        req.folder.trim().to_string()
    };
    validate_new_folder_name(&folder)?;
    if req.parent.trim().is_empty() {
        return Err("Choose where the new project folder should be created.".into());
    }
    let parent = canonical_dir(req.parent.trim())?;
    let target = parent.join(&folder);
    if !allow_existing_target && target.exists() {
        return Err(format!(
            "`{}` already exists. Pick a different folder name or location.",
            display_path(&target)
        ));
    }
    let target_display = display_path(&target);
    let app_id = if req.app_id.trim().is_empty() {
        slug_app_id(name)
    } else {
        req.app_id.trim().to_string()
    };
    let install_dir = if req.install_dir.trim().is_empty() {
        let leaf = wizard_dir_segment(name);
        if scope == "machine" {
            format!("${{PROGRAMFILES}}\\{leaf}")
        } else {
            format!("${{LOCALAPPDATA}}\\Programs\\{leaf}")
        }
    } else {
        req.install_dir.trim().to_string()
    };
    let output_name = wizard_output_name(name);

    let payload_source = if req.payload_source.trim().is_empty() {
        None
    } else {
        Some(canonical_dir(req.payload_source.trim())?)
    };
    if let Some(src) = &payload_source {
        let src_low = display_path(src)
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        let target_low = target_display.trim_end_matches(['\\', '/']).to_lowercase();
        if target_low == src_low || target_low.starts_with(&format!("{src_low}\\")) {
            return Err(format!(
                "The app files folder `{}` contains the new project folder. Choose another app files folder, project location or folder name.",
                display_path(src)
            ));
        }
    }
    let mut launch = req.launch.trim().replace('\\', "/");
    if launch.is_empty() {
        launch = detect_launch(payload_source.as_deref(), &output_name).unwrap_or_default();
    }
    let mut shortcuts: Vec<Value> = Vec::new();
    if !launch.is_empty() {
        if req.start_menu_shortcut {
            shortcuts.push(json!({
                "location": "start-menu",
                "name": name,
                "target": launch,
            }));
        }
        if req.desktop_shortcut {
            shortcuts.push(json!({
                "location": "desktop",
                "name": name,
                "target": launch,
            }));
        }
    }

    let mut install = serde_json::Map::new();
    install.insert("scope".into(), json!(scope));
    install.insert("dir".into(), json!(install_dir));
    install.insert("payload".into(), json!("payload"));
    if !launch.is_empty() {
        install.insert("launch".into(), json!(launch));
    }
    install.insert("output_name".into(), json!(output_name));
    let mut manifest = json!({
        "manifest_version": 1,
        "app": {
            "id": app_id,
            "name": name,
            "version": version,
            "publisher": publisher,
        },
        "install": Value::Object(install),
        "ui": {
            "theme": "assets/theme.toml",
            "default_locale": "en-US",
            "locales": "locales",
        },
        "archive": { "mode": "auto", "slice_size": "2G" },
    });
    if !shortcuts.is_empty() {
        manifest["shortcuts"] = json!(shortcuts);
    }
    if ui_style != "windows" {
        manifest["ui"]["style"] = json!(ui_style);
    }
    let mut theme = json!({ "preset": preset });
    if !accent.is_empty() {
        theme["color"] = json!({ "accent": accent });
    }
    // Optional drag-feel overrides from the wizard (drag style only): the
    // frontend sends a `drag` object; unknown keys are dropped here and the
    // writer validates ranges when the scaffold is checked.
    if ui_style == "drag" {
        if let Some(drag) = req.drag.as_ref().and_then(Value::as_object) {
            let mut clean = serde_json::Map::new();
            for key in [
                "icon_size",
                "follow_stiffness",
                "follow_damping",
                "lift_scale",
                "tilt_degrees",
                "magnet_radius",
                "magnet_strength",
                "pulse_amount",
                "motion_amount",
                "arrow_style",
                "show_title",
            ] {
                if let Some(v) = drag.get(key) {
                    clean.insert(key.to_string(), v.clone());
                }
            }
            if !clean.is_empty() {
                theme["drag"] = Value::Object(clean);
            }
        }
    }
    let mut strings = serde_json::Map::new();
    for (key, value) in starter_strings() {
        strings.insert(key.to_string(), Value::String(value.to_string()));
    }
    let locale = json!({
        "locale": "en-US",
        "rtl": false,
        "strings": Value::Object(strings),
    });
    let locales = BTreeMap::from([("en-US".to_string(), locale)]);
    let data = ProjectData {
        path: target_display.clone(),
        manifest,
        theme,
        locales,
        disk_hash: String::new(),
    };
    Ok(PreparedProject {
        data,
        target,
        target_display,
        launch,
        shortcuts: shortcuts.len(),
        payload_source,
    })
}

fn create_project_impl(req: &NewProjectRequest) -> Result<CreatedProject, String> {
    let prepared = prepare_project(req, false)?;
    let target = &prepared.target;
    let target_display = &prepared.target_display;
    // Validates with xwi-format before anything touches the disk.
    let files = serialize_and_validate(&prepared.data, target)?;

    let result = (|| -> Result<CreatedProject, String> {
        fs::create_dir_all(target)
            .map_err(|e| format!("creating `{target_display}`: {e}"))?;
        let payload_dir = target.join("payload");
        fs::create_dir_all(&payload_dir)
            .map_err(|e| format!("creating `{}`: {e}", payload_dir.display()))?;
        let mut copied_files = 0usize;
        let mut copied_bytes = 0u64;
        if let Some(src) = &prepared.payload_source {
            copy_payload_tree(src, &payload_dir, &mut copied_files, &mut copied_bytes)?;
        }
        for (path, text) in &files {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)
                    .map_err(|e| format!("creating `{}`: {e}", dir.display()))?;
            }
            fs::write(path, text).map_err(|e| format!("writing `{}`: {e}", path.display()))?;
        }
        let workflow = target.join(".github").join("workflows").join("build.yml");
        if let Some(dir) = workflow.parent() {
            fs::create_dir_all(dir).map_err(|e| format!("creating `{}`: {e}", dir.display()))?;
        }
        fs::write(&workflow, STARTER_WORKFLOW)
            .map_err(|e| format!("writing `{}`: {e}", workflow.display()))?;
        // Re-read the finished tree through the real project loader.
        xwi_format::compile::load_project(&target.join("xwi.toml"))
            .map_err(|e| format!("the new project did not pass validation: {e}"))?;
        Ok(CreatedProject {
            path: target_display.clone(),
            copied_files,
            copied_bytes,
            launch: prepared.launch.clone(),
            shortcuts: prepared.shortcuts,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(target);
    }
    result
}

#[tauri::command]
async fn create_project(request: NewProjectRequest) -> Result<CreatedProject, String> {
    tauri::async_runtime::spawn_blocking(move || create_project_impl(&request))
        .await
        .map_err(|e| format!("creating the project: {e}"))?
}

/// Render the wizard's in-progress draft through the real installer stub,
/// without writing anything into the user's chosen project location.
#[tauri::command]
async fn preview_wizard(
    request: NewProjectRequest,
    screen: u16,
    dpi: Option<u32>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<String, String> {
        let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut req = request;
        req.parent = display_path(temp.path());
        req.folder = "draft-project".to_string();
        let prepared = prepare_project(&req, true)?;
        fs::create_dir_all(prepared.target.join("payload"))
            .map_err(|e| format!("preparing draft payload: {e}"))?;
        capture::capture_preview(&prepared.data, screen, dpi)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn rgba_text(c: xwi_format::plan::Rgba) -> String {
    if c.is_system_accent() {
        return "system".to_string();
    }
    let [r, g, b, a] = c.0;
    if a == 0xFF {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

fn colors_map(c: &xwi_format::plan::Colors) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    map.insert("bg".into(), rgba_text(c.bg));
    map.insert("surface".into(), rgba_text(c.surface));
    map.insert("surface_alt".into(), rgba_text(c.surface_alt));
    map.insert("text".into(), rgba_text(c.text));
    map.insert("muted".into(), rgba_text(c.muted));
    map.insert("accent".into(), rgba_text(c.accent));
    map.insert("border".into(), rgba_text(c.border));
    map.insert("success".into(), rgba_text(c.success));
    map.insert("danger".into(), rgba_text(c.danger));
    map.insert("on_accent".into(), rgba_text(c.on_accent));
    map
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetColors {
    pub bg: String,
    pub surface: String,
    pub surface_alt: String,
    pub text: String,
    pub muted: String,
    pub accent: String,
    pub on_accent: String,
    pub border: String,
    pub success: String,
    pub danger: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePresetInfo {
    pub id: String,
    pub title: String,
    pub hint: String,
    /// `light` or `dark`: the brightness of the preset's base palette.
    pub brightness: String,
    pub collection: String,
    pub composition: String,
    pub material: String,
    pub type_voice: String,
    pub colors: PresetColors,
}

/// Curated design direction metadata (title, hint, collection).
fn curated_meta(id: &str) -> (&'static str, &'static str, &'static str) {
    match id {
        "win11" => ("Windows 11", "Native Mica and clean blue, familiar Windows feel.", "Native"),
        "quartz" => ("Quartz Light", "Floating card over cool frosted glass.", "Native"),
        "obsidian" => ("Obsidian", "Dark floating card with an acrylic sheen.", "Native"),
        "high-ink" => ("High Contrast Ink", "Square black-and-white with a yellow signal accent.", "Native"),
        "broadsheet" => ("Broadsheet", "Warm newsprint, serif display, editorial hairlines.", "Print"),
        "linen" => ("Linen", "Soft paper card and botanical green serif.", "Print"),
        "colophon" => ("Colophon", "Bookish ink rules and deep navy serif.", "Print"),
        "folio" => ("Folio", "Full-width tinted band, warm paper, amber serif.", "Print"),
        "cream-ink" => ("Cream & Ink", "Editorial cream with a navy accent and soft card.", "Print"),
        "fjord" => ("Fjord", "Cool band composition over frosted acrylic.", "Nordic"),
        "birch" => ("Birch", "Pale warm card with a soft contact shadow.", "Nordic"),
        "mist" => ("Mist", "Airy editorial layout with Mica translucency.", "Nordic"),
        "sage" => ("Sage", "Quiet green paper card and generous spacing.", "Nordic"),
        "slate" => ("Slate", "Calm blue-grey editorial with acrylic finish.", "Nordic"),
        "noir" => ("Noir", "Square monochrome dark with gold editorial hairlines.", "Studio dark"),
        "charcoal-gold" => ("Charcoal Gold", "Charcoal floating card with warm gold accents.", "Studio dark"),
        "midnight-cobalt" => ("Midnight Cobalt", "Deep navy band with bright cobalt glow.", "Studio dark"),
        "velvet" => ("Velvet", "Plum-dark soft card with serif display.", "Studio dark"),
        "deep-teal" => ("Deep Teal", "Square ink frame with mint signal accents.", "Studio dark"),
        "terminal" => ("Terminal", "Monospace green-on-black, square hairlines.", "Character"),
        "retro-tile" => ("Retro Tile", "Bold terracotta block and compact condensed type.", "Character"),
        "signal" => ("Signal", "Warm orange band with condensed display type.", "Character"),
        "plum" => ("Plum", "Soft lavender card with serif personality.", "Character"),
        "blueprint" => ("Blueprint", "Monospace technical drawing in cobalt ink.", "Character"),
        "aqua" => ("Aqua", "Sampled Safari 3.2.3 chrome, pinstripes and clear/blue push buttons.", "Y2K"),
        "luna" => ("Luna", "Windows XP cobalt task pane and glossy pill buttons.", "Y2K"),
        "bondi" => ("Bondi Blue", "iMac G3 translucent candy shell and chunky corners.", "Y2K"),
        "chrome-y2k" => ("Chrome Metal", "Brushed-metal band, bevels and condensed type.", "Y2K"),
        "cyber-y2k" => ("Cyber LCD", "Wireframe grid, scanlines and acid-lime mono readout.", "Y2K"),
        "millennium" => ("Millennium", "Holographic sticker card with hot-pink gel and bold type.", "Y2K"),
        _ => ("Custom style", "A custom style stored in your project.", "Custom"),
    }
}

/// Gallery metadata, in the same order as `xwi_format::theme::PRESET_NAMES`.
/// Palette colors come from resolving the real built-in preset, so the cards
/// can never drift from what the runtime renders.
fn preset_meta(id: &str) -> (&'static str, &'static str) {
    match id {
        "neutral" => (
            "Clean & light",
            "Calm, system-native palette that follows Windows light or dark mode.",
        ),
        "quiet-dark" => (
            "Quiet dark",
            "Low-glare dark colors, comfortable for evening use.",
        ),
        "vivid" => (
            "Bold & bright",
            "Higher-contrast accents that stand out.",
        ),
        "paper" => (
            "Paper",
            "Warm cream and amber, like a well-loved notebook.",
        ),
        "mint" => (
            "Mint",
            "Fresh green-teal with soft rounded corners.",
        ),
        "ocean" => (
            "Ocean",
            "Cool blues and crisp white, calm and professional.",
        ),
        "blossom" => (
            "Blossom",
            "Soft rose and berry pink with rounder corners.",
        ),
        "sunset" => (
            "Sunset",
            "Warm orange glow with rounded cards.",
        ),
        "midnight" => (
            "Midnight",
            "Deep indigo with a vivid periwinkle accent.",
        ),
        "forest" => (
            "Forest",
            "Deep pine greens with glowing mint accents.",
        ),
        "ember" => (
            "Ember",
            "Dark espresso brown with a warm golden accent.",
        ),
        "graphite" => (
            "Graphite",
            "Monochrome dark slate with crisp white accents.",
        ),
        "aurora" => (
            "Aurora",
            "Violet night sky with a dreamy purple accent.",
        ),
        _ => (
            "Custom style",
            "A custom style stored in your project.",
        ),
    }
}

fn custom_presets_dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("HOME"))
        .ok_or("cannot find the user config directory")?;
    Ok(PathBuf::from(base).join("xwi").join("presets"))
}

fn safe_preset_slug(name: &str) -> Option<String> {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if matches!(ch, ' ' | '-' | '_') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    (!out.is_empty() && out.len() <= 48).then_some(out)
}

fn preset_info_from_text(id: &str, text: &str, title: &str, hint: &str, collection: &str)
    -> Result<ThemePresetInfo, String> {
    let theme = xwi_format::theme::parse_theme(text, "theme.toml")
        .and_then(|t| t.resolve("theme.toml"))
        .map_err(|e| format!("preset `{id}`: {e}"))?;
    let c = &theme.colors;
    let system_accent = c.accent.is_system_accent();
    let accent = if system_accent { "#0078D4".to_string() } else { rgba_text(c.accent) };
    let on_accent = if system_accent { "#FFFFFF".to_string() } else { rgba_text(c.on_accent) };
    let axis_name = |v: u16, names: &[&str]| names.get(v as usize).copied().unwrap_or("auto").to_string();
    Ok(ThemePresetInfo {
        id: id.to_string(),
        title: title.to_string(),
        hint: hint.to_string(),
        brightness: if dark_color(c.bg) { "dark" } else { "light" }.to_string(),
        collection: collection.to_string(),
        composition: axis_name(theme.design.composition, xwi_format::theme::DesignFile::COMPOSITIONS),
        material: axis_name(theme.design.material, xwi_format::theme::DesignFile::MATERIALS),
        type_voice: axis_name(theme.design.type_voice, xwi_format::theme::DesignFile::TYPE_VOICES),
        colors: PresetColors {
            bg: rgba_text(c.bg),
            surface: rgba_text(c.surface),
            surface_alt: rgba_text(c.surface_alt),
            text: rgba_text(c.text),
            muted: rgba_text(c.muted),
            accent,
            on_accent,
            border: rgba_text(c.border),
            success: rgba_text(c.success),
            danger: rgba_text(c.danger),
        },
    })
}

/// Saved custom design directions in `%APPDATA%\xwi\presets\`.
#[tauri::command]
fn custom_presets() -> Result<Vec<ThemePresetInfo>, String> {
    let dir = custom_presets_dir()?;
    if !dir.is_dir() { return Ok(Vec::new()); }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir).map_err(|e| format!("reading custom presets: {e}"))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") || !path.is_file() { continue; }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if safe_preset_slug(stem).as_deref() != Some(stem) { continue; }
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let title = stem.split('-').map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        }).collect::<Vec<_>>().join(" ");
        out.push(preset_info_from_text(stem, &text, &title, "Your saved design direction.", "Mine")?);
    }
    out.sort_by(|a, b| a.title.cmp(&b.title));
    Ok(out)
}

/// Save the project's current theme as a reusable custom preset.
#[tauri::command]
fn save_custom_preset(data: ProjectData, name: String) -> Result<String, String> {
    validate_in_memory(&data)?;
    let id = safe_preset_slug(&name)
        .ok_or("preset name must use letters or digits (1..=48 characters)")?;
    let text = theme_toml(&data)?;
    // Ensure the written TOML resolves and passes contrast before saving.
    preset_info_from_text(&id, &text, &name, "Your saved design direction.", "Mine")?;
    let dir = custom_presets_dir()?;
    fs::create_dir_all(&dir).map_err(|e| format!("creating custom presets folder: {e}"))?;
    fs::write(dir.join(format!("{id}.toml")), text).map_err(|e| e.to_string())?;
    Ok(id)
}

#[tauri::command]
fn delete_custom_preset(id: String) -> Result<(), String> {
    if safe_preset_slug(&id).as_deref() != Some(id.as_str()) {
        return Err("invalid preset id".into());
    }
    let path = custom_presets_dir()?.join(format!("{id}.toml"));
    if path.is_file() { fs::remove_file(path).map_err(|e| e.to_string())?; }
    Ok(())
}

fn dark_color(c: xwi_format::plan::Rgba) -> bool {
    if c.is_system_accent() {
        return false;
    }
    let lin = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let [r, g, b, _] = c.0;
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b) < 0.35
}

/// Resolve every built-in theme preset for the Studio gallery.
#[tauri::command]
fn theme_presets() -> Result<Vec<ThemePresetInfo>, String> {
    let mut out = Vec::new();
    for id in xwi_format::theme::PRESET_NAMES {
        let text = format!("preset = \"{id}\"\n");
        let theme = xwi_format::theme::parse_theme(&text, "theme.toml")
            .and_then(|t| t.resolve("theme.toml"))
            .map_err(|e| format!("built-in preset `{id}`: {e}"))?;
        let c = &theme.colors;
        // System accent is resolved by the OS at runtime; the gallery shows
        // the runtime's documented fallback pair instead of a raw token.
        let system_accent = c.accent.is_system_accent();
        let accent = if system_accent {
            "#0078D4".to_string()
        } else {
            rgba_text(c.accent)
        };
        let on_accent = if system_accent {
            "#FFFFFF".to_string()
        } else {
            rgba_text(c.on_accent)
        };
        let (title, hint) = preset_meta(id);
        let curated = curated_meta(id);
        let collection = if curated.2 == "Custom" { "Classic" } else { curated.2 };
        let axis_name = |v: u16, names: &[&str]| names.get(v as usize).copied().unwrap_or("auto").to_string();
        out.push(ThemePresetInfo {
            id: (*id).to_string(),
            title: title.to_string(),
            hint: hint.to_string(),
            brightness: if dark_color(c.bg) { "dark" } else { "light" }.to_string(),
            collection: collection.to_string(),
            composition: axis_name(theme.design.composition, xwi_format::theme::DesignFile::COMPOSITIONS),
            material: axis_name(theme.design.material, xwi_format::theme::DesignFile::MATERIALS),
            type_voice: axis_name(theme.design.type_voice, xwi_format::theme::DesignFile::TYPE_VOICES),
            colors: PresetColors {
                bg: rgba_text(c.bg),
                surface: rgba_text(c.surface),
                surface_alt: rgba_text(c.surface_alt),
                text: rgba_text(c.text),
                muted: rgba_text(c.muted),
                accent,
                on_accent,
                border: rgba_text(c.border),
                success: rgba_text(c.success),
                danger: rgba_text(c.danger),
            },
        });
    }
    Ok(out)
}

#[tauri::command]
fn theme_summary(data: ProjectData) -> Result<ThemeSummary, String> {
    use xwi_format::plan::{Backdrop, Corner, Curve};
    let label = theme_file_name(&data.manifest);
    let project = canonical_dir(&data.path)?;
    let theme_file = project.join(&label);
    let base = theme_file.parent().map(Path::to_path_buf);
    let theme = xwi_format::theme::parse_theme(&theme_toml(&data)?, &label)
        .and_then(|t| t.resolve_in(&label, base.as_deref()))
        .map_err(|e| e.to_string())?;
    let branding_raw = data.theme.get("branding").cloned().unwrap_or(Value::Null);
    let logo_path = branding_raw
        .get("logo")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let hero_path = branding_raw
        .get("hero")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let curve_name = |c: Curve| match c {
        Curve::EaseOut => "ease-out",
        Curve::Spring => "spring",
        Curve::EaseIn => "ease-in",
        Curve::EaseInOut => "ease-in-out",
        Curve::Linear => "linear",
    };
    let mut values = BTreeMap::new();
    let mut set = |key: &str, value: Value| {
        values.insert(key.to_string(), value);
    };
    set("type.family", json!(theme.typography.family));
    set("type.display_scale", json!(theme.typography.display_scale));
    set("type.body_scale", json!(theme.typography.body_scale));
    set("type.caption_scale", json!(theme.typography.caption_scale));
    set(
        "type.weight_display",
        json!(theme.typography.weight_display),
    );
    set("type.weight_body", json!(theme.typography.weight_body));
    set("type.title", json!(theme.type_sizes.title));
    set("type.heading", json!(theme.type_sizes.heading));
    set("type.body", json!(theme.type_sizes.body));
    set("type.caption", json!(theme.type_sizes.caption));
    set("type.button", json!(theme.type_sizes.button));
    set("type.percent", json!(theme.type_sizes.percent));
    set("type.logo", json!(theme.type_sizes.logo));
    set("space.base", json!(theme.spacing.base));
    set("space.scale", json!(theme.spacing.scale));
    set("shape.control", json!(theme.radii.control));
    set("shape.card", json!(theme.radii.card));
    set("motion.enter_ms", json!(theme.motion.enter_ms));
    set("motion.exit_ms", json!(theme.motion.exit_ms));
    set("motion.curve", json!(curve_name(theme.motion.curve)));
    set(
        "motion.spring_stiffness",
        json!(theme.motion.spring_stiffness),
    );
    set("motion.spring_damping", json!(theme.motion.spring_damping));
    set("motion.hover_ms", json!(theme.motion.hover_ms));
    set("motion.press_ms", json!(theme.motion.press_ms));
    set("motion.stagger_ms", json!(theme.motion.stagger_ms));
    set("motion.progress_ms", json!(theme.motion.progress_ms));
    set(
        "motion.progress_curve",
        json!(curve_name(theme.motion.progress_curve)),
    );
    set("branding.logo", json!(logo_path));
    set("branding.hero", json!(hero_path));
    set("branding.hero_opacity", json!(theme.branding.hero_opacity));
    set("branding.logo_bytes", json!(theme.branding.logo.len()));
    set("branding.hero_bytes", json!(theme.branding.hero.len()));
    set(
        "chrome.backdrop",
        json!(match theme.chrome.backdrop {
            Backdrop::Solid => "solid",
            Backdrop::Gradient => "gradient",
            Backdrop::Mica => "mica",
            Backdrop::Acrylic => "acrylic",
        }),
    );
    set(
        "chrome.corner",
        json!(match theme.chrome.corner {
            Corner::Square => "square",
            Corner::Round => "round",
        }),
    );
    set(
        "layout.density",
        json!(match theme.layout.density {
            0 => "compact",
            2 => "relaxed",
            _ => "cozy",
        }),
    );
    set(
        "layout.progress",
        json!(if theme.layout.progress_style == 0 {
            "ring"
        } else {
            "bar"
        }),
    );
    set("layout.show_brand", json!(theme.layout.show_brand));
    set("layout.show_medallion", json!(theme.layout.show_medallion));
    set("layout.show_scope", json!(theme.layout.show_scope));
    set("layout.show_publisher", json!(theme.layout.show_publisher));
    set(
        "layout.button_align",
        json!(if theme.layout.button_align == 1 {
            "center"
        } else {
            "trailing"
        }),
    );
    set(
        "layout.window",
        json!([theme.layout.window_width, theme.layout.window_height]),
    );
    set(
        "components.card_border",
        json!(theme.components.card_border),
    );
    set(
        "components.control_border",
        json!(theme.components.control_border),
    );
    set(
        "components.ring_stroke",
        json!(theme.components.ring_stroke),
    );
    set(
        "components.ring_radius",
        json!(theme.components.ring_radius),
    );
    set(
        "components.button_height",
        json!(theme.components.button_height),
    );
    set("drag.icon_size", json!(theme.drag.icon_size));
    set("drag.follow_stiffness", json!(theme.drag.follow_stiffness));
    set("drag.follow_damping", json!(theme.drag.follow_damping));
    set("drag.lift_scale", json!(theme.drag.lift_scale));
    set("drag.tilt_degrees", json!(theme.drag.tilt_degrees));
    set("drag.magnet_radius", json!(theme.drag.magnet_radius));
    set("drag.magnet_strength", json!(theme.drag.magnet_strength));
    set("drag.pulse_amount", json!(theme.drag.pulse_amount));
    set("drag.motion_amount", json!(theme.drag.motion_amount));
    set(
        "drag.arrow_style",
        json!(match theme.drag.arrow_style {
            0 => "curved",
            1 => "straight",
            3 => "none",
            _ => "flow",
        }),
    );
    set("drag.show_title", json!(theme.drag.show_title));
    Ok(ThemeSummary {
        colors: colors_map(&theme.colors),
        light: theme.light.as_ref().map(colors_map),
        dark: theme.dark.as_ref().map(colors_map),
        values,
    })
}

fn find_xwi() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("XWI_EXE") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir = exe.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            for rel in ["xwi.exe", "target/release/xwi.exe", "target/debug/xwi.exe"] {
                let candidate = d.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            dir = d.parent().map(Path::to_path_buf);
        }
    }
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|d| d.join("xwi.exe"))
        .find(|p| p.is_file())
}

fn run_xwi_blocking(path: String, args: Vec<String>) -> RunResult {
    let dir = match canonical_dir(&path) {
        Ok(d) => d,
        Err(e) => {
            return RunResult {
                exit_code: -1,
                output: format!("Cannot open project: {e}"),
            };
        }
    };
    let Some(exe) = find_xwi() else {
        return RunResult {
            exit_code: -1,
            output: "Could not find xwi.exe (set XWI_EXE or build the workspace)".to_string(),
        };
    };
    match Command::new(&exe)
        .args(&args)
        .current_dir(&dir)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW: never flash a console
        .output()
    {
        Ok(o) => {
            let mut output = format!("$ xwi {}\n", args.join(" "));
            output.push_str(&String::from_utf8_lossy(&o.stdout));
            let stderr = String::from_utf8_lossy(&o.stderr);
            if !stderr.is_empty() {
                output.push_str(&stderr);
                if !output.ends_with('\n') {
                    output.push('\n');
                }
            }
            let code = o.status.code().unwrap_or(-1);
            output.push_str(&format!("exit code: {code}"));
            RunResult {
                exit_code: code,
                output,
            }
        }
        Err(e) => RunResult {
            exit_code: -1,
            output: format!("Could not run {}: {e}", exe.display()),
        },
    }
}

#[tauri::command]
async fn run_xwi(path: String, args: Vec<String>) -> RunResult {
    tauri::async_runtime::spawn_blocking(move || run_xwi_blocking(path, args))
        .await
        .unwrap_or_else(|e| RunResult {
            exit_code: -1,
            output: format!("command task failed: {e}"),
        })
}

#[tauri::command]
async fn preview(data: ProjectData, screen: u16, dpi: Option<u32>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || capture::capture_preview(&data, screen, dpi))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn contact_sheet(data: ProjectData, dpi: Option<u32>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use base64::Engine;
        capture::capture_contact_sheet(&data, dpi)
            .map(|png| base64::engine::general_purpose::STANDARD.encode(png))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_contact_sheet(data: ProjectData, dpi: Option<u32>) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || capture::save_contact_sheet(&data, dpi))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn initial_project() -> Option<String> {
    if let Ok(path) = std::env::var("XWI_STUDIO_PROJECT") {
        if !path.trim().is_empty() {
            return Some(path);
        }
    }
    let cwd = std::env::current_dir().ok()?;
    if cwd.join("xwi.toml").is_file() {
        return Some(display_path(&cwd));
    }
    None
}

#[tauri::command]
fn studio_schema() -> SchemaInfo {
    SchemaInfo {
        required_keys: xwi_format::plan::keys::REQUIRED
            .iter()
            .map(|k| (*k).to_string())
            .collect(),
        scene_ids: vec![1, 2, 3, 4, 5, 8, 10, 11],
    }
}

/// Built-in scene definitions in the same shape as `[scenes.<id>]` overrides,
/// so Studio can "Customize" a scene by copying what the compiler already uses.
#[tauri::command]
fn scene_defaults() -> Value {
    fn el(
        kind: &str,
        key: Option<&str>,
        bind: Option<&str>,
        action: Option<&str>,
        style: Option<&str>,
    ) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("kind".into(), json!(kind));
        if let Some(key) = key {
            map.insert("key".into(), json!(key));
        }
        if let Some(bind) = bind {
            map.insert("bind".into(), json!(bind));
        }
        if let Some(action) = action {
            map.insert("action".into(), json!(action));
        }
        if let Some(style) = style {
            map.insert("style".into(), json!(style));
        }
        Value::Object(map)
    }
    json!({
        "1": {
            "layout": "split",
            "elements": [
                el("text", Some("welcome.step"), None, None, Some("eyebrow")),
                el("text", Some("welcome.title"), None, None, None),
                el("text", Some("welcome.body"), None, None, None),
                el("text", Some("welcome.details"), None, None, Some("detail")),
                el("button", Some("welcome.continue"), None, Some("next"), None),
                el("button", Some("welcome.cancel"), None, Some("cancel"), None),
            ]
        },
        "2": {
            "layout": "split",
            "elements": [
                el("text", Some("license.step"), None, None, Some("eyebrow")),
                el("text", Some("license.title"), None, None, None),
                el("text", Some("license.body"), None, None, None),
                el("text", None, Some("license"), None, None),
                el("checkbox", Some("license.accept"), None, None, None),
                el("button", Some("options.back"), None, Some("back"), None),
                el("button", Some("options.cancel"), None, Some("cancel"), None),
                el("button", Some("license.continue"), None, Some("next"), None),
            ]
        },
        "3": {
            "layout": "split",
            "elements": [
                el("text", Some("options.step"), None, None, Some("eyebrow")),
                el("text", Some("options.title"), None, None, None),
                el("text", Some("options.body"), None, None, None),
                el("text", Some("options.dir"), Some("install_dir"), None, None),
                el("button", Some("options.browse"), None, Some("browse"), None),
                el("checkbox", Some("options.launch"), None, None, None),
                el("text", Some("options.before_install"), None, None, Some("detail")),
                el("button", Some("options.back"), None, Some("back"), None),
                el("button", Some("options.cancel"), None, Some("cancel"), None),
                el("button", Some("options.install"), None, Some("install"), None),
            ]
        },
        "4": {
            "layout": "split",
            "elements": [
                el("text", Some("progress.title"), None, None, None),
                el("progress", None, Some("progress"), None, None),
                el("text", None, Some("stage"), None, None),
                el("text", None, Some("percent"), None, None),
            ]
        },
        "5": {
            "layout": "centered",
            "elements": [
                el("text", Some("finish.title"), None, None, None),
                el("text", Some("finish.body"), None, None, None),
                el("checkbox", Some("finish.launch"), None, None, None),
                el("button", Some("finish.close"), None, Some("close"), None),
            ]
        },
        "8": {
            "layout": "centered",
            "elements": [
                el("text", Some("failure.title"), None, None, None),
                el("text", None, Some("failure"), None, None),
                el("text", Some("failure.body"), None, None, None),
                el("button", Some("failure.retry"), None, Some("retry"), None),
                el("button", Some("failure.close"), None, Some("close"), None),
            ]
        },
        "10": {
            "layout": "rail",
            "elements": [
                el("text", Some("pkg.install_type"), None, None, Some("eyebrow")),
                el("text", Some("pkg.customize.title"), None, None, None),
                el("text", Some("pkg.customize.body"), None, None, None),
                el("button", Some("options.back"), None, Some("back"), None),
                el("button", Some("options.cancel"), None, Some("cancel"), None),
                el("button", Some("options.install"), None, Some("install"), None),
            ]
        },
        "11": {
            "layout": "centered",
            "elements": [
                el("text", Some("drag.title"), None, None, None),
                el("text", Some("drag.body"), None, None, None),
                el("text", Some("options.dir"), Some("install_dir"), None, None),
                el("button", Some("drag.install"), None, Some("install"), None),
                el("button", Some("options.cancel"), None, Some("cancel"), None),
            ]
        }
    })
}

#[tauri::command]
fn set_dirty(state: tauri::State<'_, CloseState>, dirty: bool) {
    state.dirty.store(dirty, Ordering::SeqCst);
}

#[tauri::command]
fn confirm_close(app: tauri::AppHandle, state: tauri::State<'_, CloseState>) -> Result<(), String> {
    state.allow.store(true, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window("main") {
        window.close().map_err(|e| e.to_string())?;
    } else {
        app.exit(0);
    }
    Ok(())
}

fn dialog_start(start: Option<String>) -> Option<PathBuf> {
    let path = PathBuf::from(start?);
    if path.is_dir() {
        Some(path)
    } else {
        path.parent().filter(|p| p.is_dir()).map(Path::to_path_buf)
    }
}

#[tauri::command(async)]
fn pick_folder(title: Option<String>, start: Option<String>) -> Option<String> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    if let Some(dir) = dialog_start(start) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder().map(|p| display_path(&p))
}

/// Sensible starting home for a new project: the user's Documents folder,
/// falling back to their profile folder. The setup wizard prefills this.
#[tauri::command(async)]
fn default_parent_dir(app: tauri::AppHandle) -> Option<String> {
    let paths = app.path();
    paths
        .document_dir()
        .or_else(|_| paths.home_dir())
        .ok()
        .filter(|p| p.is_dir())
        .map(|p| display_path(&p))
}

#[tauri::command(async)]
fn pick_file(
    title: Option<String>,
    start: Option<String>,
    extensions: Vec<String>,
) -> Option<String> {
    let mut dialog = rfd::FileDialog::new();
    if let Some(title) = title {
        dialog = dialog.set_title(title);
    }
    if let Some(dir) = dialog_start(start) {
        dialog = dialog.set_directory(dir);
    }
    if !extensions.is_empty() {
        let refs: Vec<&str> = extensions.iter().map(String::as_str).collect();
        dialog = dialog.add_filter("Supported files", &refs);
    }
    dialog.pick_file().map(|p| display_path(&p))
}

/// Reveal a file or folder in Explorer.
#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !p.exists() {
        return Err(format!("`{path}` does not exist"));
    }
    let mut cmd = Command::new("explorer.exe");
    if p.is_file() {
        cmd.arg(format!("/select,{}", p.display()));
    } else {
        cmd.arg(&p);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("opening `{path}`: {e}"))
}

/// Write the in-memory project into a fresh staging directory (used by the
/// preview capture). The manifest's `install.payload` / `install.icon` are
/// made absolute against the real project directory so the staged copy builds
/// against the real payload without copying it.
pub(crate) fn project_files_for_staging(
    data: &ProjectData,
    dir: &Path,
) -> Result<Vec<(PathBuf, String)>, String> {
    let mut data = data.clone();
    let project = canonical_dir(&data.path)?;
    if let Some(install) = data
        .manifest
        .get_mut("install")
        .and_then(Value::as_object_mut)
    {
        if let Some(payload) = install.get("payload").and_then(Value::as_str) {
            let p = Path::new(payload);
            if !p.is_absolute() {
                install.insert(
                    "payload".to_string(),
                    Value::String(display_path(&project.join(p))),
                );
            }
        }
        if let Some(icon) = install.get("icon").and_then(Value::as_str) {
            let p = Path::new(icon);
            if !p.is_absolute() {
                install.insert(
                    "icon".to_string(),
                    Value::String(display_path(&project.join(p))),
                );
            }
        }
    }
    let mut files = Vec::new();
    files.push((dir.join("xwi.toml"), manifest_toml(&data)?));
    let theme_file = theme_file_name(&data.manifest);
    if !is_safe_relative(&theme_file) {
        return Err(format!(
            "ui.theme: `{theme_file}` must stay inside the project"
        ));
    }
    files.push((dir.join(&theme_file), theme_toml(&data)?));
    let locales_dir = dir.join(locales_dir_name(&data.manifest));
    for (id, value) in &data.locales {
        if !xwi_format::locale::is_locale_tag(id) {
            return Err(format!("`{id}` is not a valid locale tag"));
        }
        files.push((
            locales_dir.join(format!("{id}.toml")),
            locale_toml(id, value)?,
        ));
    }
    Ok(files)
}

/// Paths of custom branding images referenced by the in-memory theme that
/// must be copied from the real project into a preview staging directory.
pub(crate) fn theme_asset_copies(
    data: &ProjectData,
    staged: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let project = canonical_dir(&data.path)?;
    let theme_file = theme_file_name(&data.manifest);
    if !is_safe_relative(&theme_file) {
        return Err(format!(
            "ui.theme: `{theme_file}` must stay inside the project"
        ));
    }
    let theme_rel_dir = Path::new(&theme_file)
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let source_dir = project.join(theme_rel_dir);
    let dest_dir = staged.join(theme_rel_dir);
    let mut pairs = Vec::new();
    let Some(branding) = data.theme.get("branding").and_then(Value::as_object) else {
        return Ok(pairs);
    };
    for key in ["logo", "hero"] {
        let Some(rel) = branding
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !is_safe_relative(rel) {
            return Err(format!(
                "theme.branding.{key}: `{rel}` must be a relative path inside the project"
            ));
        }
        let rel_path = Path::new(rel);
        pairs.push((source_dir.join(rel_path), dest_dir.join(rel_path)));
    }
    Ok(pairs)
}

/// Project-relative license file that must be copied into preview staging so
/// the real stub compiles the in-memory `[license]` edit.
pub(crate) fn license_asset_copies(
    data: &ProjectData,
    staged: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let project = canonical_dir(&data.path)?;
    let Some(rel) = data
        .manifest
        .get("license")
        .and_then(Value::as_object)
        .and_then(|m| m.get("file"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return Ok(Vec::new());
    };
    if !is_safe_relative(rel) {
        return Err(format!(
            "license.file: `{rel}` must be a relative path inside the project"
        ));
    }
    let rel_path = Path::new(rel);
    Ok(vec![(project.join(rel_path), staged.join(rel_path))])
}

/// Copy a picked image into the project's theme assets directory after
/// validating its size and magic bytes. Returns the path relative to the
/// theme file for `theme.branding.logo` / `theme.branding.hero`.
#[tauri::command]
fn import_branding_image(
    data: ProjectData,
    kind: String,
    source: String,
) -> Result<String, String> {
    use xwi_format::plan::{Branding, image_magic_ok};
    if kind != "logo" && kind != "hero" {
        return Err(format!("unknown branding image kind `{kind}`"));
    }
    let project = canonical_dir(&data.path)?;
    let theme_file = theme_file_name(&data.manifest);
    if !is_safe_relative(&theme_file) {
        return Err(format!(
            "ui.theme: `{theme_file}` must stay inside the project"
        ));
    }
    let theme_dir = project
        .join(&theme_file)
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "ui.theme has no parent directory".to_string())?;
    let src = PathBuf::from(&source);
    if !src.is_file() {
        return Err(format!("`{source}` is not a file"));
    }
    let bytes = fs::read(&src).map_err(|e| format!("reading `{source}`: {e}"))?;
    let max = if kind == "logo" {
        Branding::MAX_LOGO_BYTES
    } else {
        Branding::MAX_HERO_BYTES
    };
    if bytes.is_empty() || bytes.len() > max {
        return Err(format!(
            "`{source}` is {} bytes; the maximum for a branding {kind} is {max} bytes",
            bytes.len()
        ));
    }
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "jpg"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "gif"
    } else {
        return Err(format!(
            "`{source}` is not a supported image (use PNG, JPEG, BMP or GIF)"
        ));
    };
    if !image_magic_ok(&bytes) {
        return Err(format!("`{source}` is not a supported image"));
    }
    let kind_ref = kind.as_str();
    let raw_stem = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(kind_ref)
        .to_ascii_lowercase();
    let stem: String = raw_stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() {
        kind_ref.to_string()
    } else {
        stem.to_string()
    };
    let assets_dir = theme_dir.join("assets");
    fs::create_dir_all(&assets_dir)
        .map_err(|e| format!("creating {}: {e}", assets_dir.display()))?;
    let mut name = format!("{kind}-{stem}.{ext}");
    if assets_dir.join(&name).exists() {
        name = format!("{kind}-{stem}-{}.{ext}", std::process::id());
    }
    let target = assets_dir.join(&name);
    fs::write(&target, &bytes).map_err(|e| format!("writing {}: {e}", target.display()))?;
    Ok(format!("assets/{name}"))
}

/// Return a data: URL for the project's current logo or hero so the frontend
/// can sample it on a canvas (used for one-click logo accent matching).
#[tauri::command]
fn branding_image_data_url(data: ProjectData, kind: String) -> Result<Option<String>, String> {
    use base64::Engine as _;
    if kind != "logo" && kind != "hero" {
        return Err(format!("unknown branding image kind `{kind}`"));
    }
    let rel = data
        .theme
        .get("branding")
        .and_then(|b| b.get(&kind))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let Some(rel) = rel else {
        return Ok(None);
    };
    let project = canonical_dir(&data.path)?;
    let theme_file = theme_file_name(&data.manifest);
    if !is_safe_relative(&theme_file) || !is_safe_relative(&rel) {
        return Ok(None);
    }
    let Some(theme_dir) = project.join(&theme_file).parent().map(Path::to_path_buf) else {
        return Ok(None);
    };
    let full = theme_dir.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let max = if kind == "logo" {
        xwi_format::plan::Branding::MAX_LOGO_BYTES
    } else {
        xwi_format::plan::Branding::MAX_HERO_BYTES
    };
    let Ok(bytes) = fs::read(&full) else {
        return Ok(None);
    };
    if bytes.is_empty() || bytes.len() > max {
        return Ok(None);
    }
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else {
        return Ok(None);
    };
    Ok(Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&bytes)
    )))
}

/// Validate the in-memory project without writing (used before preview staging).
pub(crate) fn validate_in_memory(data: &ProjectData) -> Result<(), String> {
    let dir = canonical_dir(&data.path)?;
    serialize_and_validate(data, &dir).map(|_| ())
}

pub fn run() {
    tauri::Builder::default()
        .manage(CloseState::default())
        .invoke_handler(tauri::generate_handler![
            read_project,
            create_project,
            preview_wizard,
            wizard_recipes,
            write_project,
            validate_project,
            import_branding_image,
            branding_image_data_url,
            theme_presets,
            custom_presets,
            save_custom_preset,
            delete_custom_preset,
            theme_summary,
            run_xwi,
            preview,
            contact_sheet,
            save_contact_sheet,
            project_hash,
            initial_project,
            studio_schema,
            scene_defaults,
            pick_folder,
            default_parent_dir,
            pick_file,
            open_path,
            set_dirty,
            confirm_close
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<CloseState>();
                if state.dirty.load(Ordering::SeqCst) && !state.allow.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("xwi://close-requested", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running xWI Studio");
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUIRED_LOCALE: &str = r#"locale = "en-US"

[strings]
"welcome.title" = "Welcome to {name}"
"welcome.body" = "Install {name} {version}."
"welcome.cancel" = "Cancel"
"welcome.continue" = "Continue"
"welcome.step" = "Welcome"
"welcome.details" = "Details"
"options.title" = "Options"
"options.body" = "Body"
"options.dir" = "Folder"
"options.launch" = "Launch"
"options.browse" = "Browse"
"options.browse_title" = "Choose folder"
"options.back" = "Back"
"options.cancel" = "Cancel"
"options.install" = "Install"
"options.step" = "Options"
"options.before_install" = "Before"
"progress.title" = "Installing"
"progress.stage.preparing" = "Preparing"
"progress.stage.extracting" = "Extracting"
"progress.stage.finishing" = "Finishing"
"progress.stage.rolling_back" = "Rolling back"
"progress.percent" = "{0}%"
"progress.cancel_hint" = "Please wait"
"finish.title" = "Done"
"finish.body" = "Installed"
"finish.launch" = "Launch"
"finish.close" = "Close"
"failure.title" = "Failed"
"failure.body" = "Something failed"
"failure.retry" = "Retry"
"failure.close" = "Close"
"scope.per_user" = "This user"
"scope.machine" = "All users"
"common.version" = "Version {version}"
"pkg.introduction" = "Introduction"
"pkg.license" = "License"
"pkg.destination" = "Destination"
"pkg.install_type" = "Installation Type"
"pkg.install" = "Install"
"pkg.summary" = "Summary"
"pkg.destination.title" = "Select a destination"
"pkg.destination.body" = "Choose where {name} installs."
"pkg.customize.title" = "Customize installation"
"pkg.customize.body" = "Choose which parts of {name} to install."
"drag.title" = "Install {name}"
"drag.body" = "Drag the {name} icon onto the folder to install it."
"drag.hint" = "Drag here to install"
"drag.install" = "Install"
"#;

    const MANIFEST: &str = r#"manifest_version = 1

[app]
id = "com.acme.studio"
name = "Acme Studio"
version = "1.4.0"
publisher = "Acme, Inc."

[install]
scope = "per-user"
dir = '${LOCALAPPDATA}\Programs\Acme Studio'
payload = "payload"
launch = "AcmeStudio.exe"

[ui]
theme = "theme.toml"
default_locale = "en-US"
locales = "locales"

[[shortcuts]]
location = "start-menu"
name = "Acme Studio"
target = "AcmeStudio.exe"
"#;

    fn sample_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("xwi.toml"), MANIFEST).unwrap();
        fs::write(
            dir.path().join("theme.toml"),
            "preset = \"neutral\"\n\n[chrome]\nbackdrop = \"mica\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("locales")).unwrap();
        fs::write(dir.path().join("locales/en-US.toml"), REQUIRED_LOCALE).unwrap();
        fs::create_dir_all(dir.path().join("payload")).unwrap();
        dir
    }

    #[test]
    fn round_trip_preserves_dotted_locale_keys_and_theme_types() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path.clone()).unwrap();
        assert_eq!(
            data.locales["en-US"]["strings"]["welcome.title"],
            json!("Welcome to {name}")
        );

        // Edit a dotted key, add a float-typed theme key with an integer JSON
        // number (as JavaScript would send), and add a second locale.
        data.locales
            .get_mut("en-US")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .get_mut("strings")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .insert("welcome.title".into(), json!("Hello {name}"));
        data.theme
            .as_object_mut()
            .unwrap()
            .insert("space".into(), json!({"base": 12}));
        data.locales.insert(
            "de-DE".into(),
            read_locale_as_json(REQUIRED_LOCALE, "de-DE"),
        );

        let message = write_project(data.clone()).unwrap();
        assert!(message.contains("saved"), "{message}");
        let text = fs::read_to_string(dir.path().join("locales/en-US.toml")).unwrap();
        assert!(
            text.contains("\"welcome.title\" = \"Hello {name}\""),
            "{text}"
        );
        assert!(!text.contains("[strings.welcome]"), "{text}");
        let theme_text = fs::read_to_string(dir.path().join("theme.toml")).unwrap();
        assert!(theme_text.contains("base = 12.0"), "{theme_text}");

        let reloaded = read_project(path).unwrap();
        assert_eq!(
            reloaded.locales["en-US"]["strings"]["welcome.title"],
            json!("Hello {name}")
        );
        assert!(reloaded.locales.contains_key("de-DE"));
        validate_project(reloaded.clone());
        let check = validate_project(reloaded);
        assert!(check.ok, "{}", check.message);
    }

    fn read_locale_as_json(text: &str, locale: &str) -> Value {
        let mut value = json_from_toml(&toml::from_str::<toml::Value>(text).unwrap()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .insert("locale".into(), json!(locale));
        value
    }

    #[test]
    fn invalid_edit_is_rejected_without_touching_disk() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path).unwrap();
        data.theme
            .as_object_mut()
            .unwrap()
            .insert("color".into(), json!({"bg": "#FFFFFF", "text": "#FFFFFF"}));
        let before = fs::read_to_string(dir.path().join("theme.toml")).unwrap();
        let err = write_project(data).unwrap_err();
        assert!(err.contains("contrast"), "{err}");
        assert_eq!(
            fs::read_to_string(dir.path().join("theme.toml")).unwrap(),
            before
        );
        // A new locale that fails validation must not create a file.
        let mut data = read_project(display_path(&fs::canonicalize(dir.path()).unwrap())).unwrap();
        data.locales.insert(
            "fr-FR".into(),
            json!({"locale": "fr-FR", "strings": {"welcome.title": "x"}}),
        );
        let err = write_project(data).unwrap_err();
        assert!(err.contains("required key is missing"), "{err}");
        assert!(!dir.path().join("locales/fr-FR.toml").exists());
    }

    #[test]
    fn deleting_a_locale_prunes_its_file() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path.clone()).unwrap();
        data.locales.insert(
            "de-DE".into(),
            read_locale_as_json(REQUIRED_LOCALE, "de-DE"),
        );
        write_project(data.clone()).unwrap();
        assert!(dir.path().join("locales/de-DE.toml").is_file());
        data.locales.remove("de-DE");
        write_project(data).unwrap();
        assert!(!dir.path().join("locales/de-DE.toml").exists());
        let reloaded = read_project(path).unwrap();
        assert!(!reloaded.locales.contains_key("de-DE"));
    }

    #[test]
    fn external_edits_trigger_save_conflict_until_forced() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path.clone()).unwrap();
        assert!(!data.disk_hash.is_empty());
        assert_eq!(data.disk_hash, project_hash(path.clone()).unwrap());

        // Another editor changes a project file behind Studio's back.
        let theme_path = dir.path().join("theme.toml");
        let original = fs::read_to_string(&theme_path).unwrap();
        fs::write(&theme_path, format!("{original}\n# edited outside Studio\n")).unwrap();
        data.theme
            .as_object_mut()
            .unwrap()
            .insert("color".into(), json!({"bg": "#FAFAFA"}));
        let err = write_project(data.clone()).unwrap_err();
        assert!(err.starts_with("save conflict:"), "{err}");
        assert!(fs::read_to_string(&theme_path)
            .unwrap()
            .contains("edited outside Studio"));

        // Forcing the write (the frontend clears disk_hash) wins.
        let mut forced = data.clone();
        forced.disk_hash.clear();
        write_project(forced).unwrap();
        let reloaded = read_project(path).unwrap();
        assert_eq!(reloaded.theme["color"]["bg"], json!("#FAFAFA"));

        // Saving the same in-memory snapshot twice still works on this process.
        let mut data = read_project(display_path(&fs::canonicalize(dir.path()).unwrap())).unwrap();
        data.theme
            .as_object_mut()
            .unwrap()
            .insert("color".into(), json!({"bg": "#F5F5F5"}));
        write_project(data.clone()).unwrap();
        write_project(data).unwrap();
    }

    #[test]
    fn unsafe_theme_and_locale_names_are_rejected() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path).unwrap();
        data.manifest["ui"]["theme"] = json!("../outside.toml");
        let err = write_project(data).unwrap_err();
        assert!(err.contains("relative path"), "{err}");

        let mut data = read_project(display_path(&fs::canonicalize(dir.path()).unwrap())).unwrap();
        data.locales
            .insert("../evil".into(), json!({"strings": {}}));
        let err = write_project(data).unwrap_err();
        assert!(err.contains("not a valid locale tag"), "{err}");
    }

    #[test]
    fn theme_summary_resolves_preset_defaults_and_overrides() {
        let dir = sample_project();
        let path = display_path(&fs::canonicalize(dir.path()).unwrap());
        let mut data = read_project(path).unwrap();
        let summary = theme_summary(data.clone()).unwrap();
        assert_eq!(summary.colors["bg"], "#FFFFFF");
        assert_eq!(summary.colors["accent"], "system");
        assert_eq!(summary.values["chrome.backdrop"], json!("mica"));
        assert_eq!(summary.values["type.title"], json!(26.0));
        assert_eq!(summary.values["layout.window"], json!([900, 560]));
        assert!(summary.dark.is_some());

        data.theme
            .as_object_mut()
            .unwrap()
            .insert("color".into(), json!({"bg": "#101010"}));
        // Partial [color] keeps the other preset colors.
        let summary = theme_summary(data).unwrap();
        assert_eq!(summary.colors["bg"], "#101010");
        assert_eq!(summary.colors["text"], "#111827");
    }

    #[test]
    fn branding_and_motion_extras_round_trip_and_stage_for_preview() {
        let dir = sample_project();
        let project = dir.path();
        fs::create_dir_all(project.join("assets")).unwrap();
        let png = b"\x89PNG\r\n\x1a\nfake-logo-payload".to_vec();
        let jpg = b"\xff\xd8\xff\xe0fake-hero-payload".to_vec();
        fs::write(project.join("assets/logo.png"), &png).unwrap();
        fs::write(project.join("assets/hero.jpg"), &jpg).unwrap();

        let path = display_path(&fs::canonicalize(project).unwrap());
        let mut data = read_project(path.clone()).unwrap();
        {
            let theme = data.theme.as_object_mut().unwrap();
            theme.insert(
                "motion".into(),
                json!({
                    "hover_ms": 180,
                    "press_ms": 60,
                    "stagger_ms": 30,
                    "progress_ms": 480,
                    "progress_curve": "ease-in-out"
                }),
            );
            theme.insert(
                "branding".into(),
                json!({
                    "logo": "assets/logo.png",
                    "hero": "assets/hero.jpg",
                    "hero_opacity": 0.5
                }),
            );
        }
        write_project(data).unwrap();

        let reloaded = read_project(path).unwrap();
        let summary = theme_summary(reloaded.clone()).unwrap();
        assert_eq!(summary.values["motion.hover_ms"], json!(180));
        assert_eq!(summary.values["motion.press_ms"], json!(60));
        assert_eq!(summary.values["motion.stagger_ms"], json!(30));
        assert_eq!(summary.values["motion.progress_ms"], json!(480));
        assert_eq!(
            summary.values["motion.progress_curve"],
            json!("ease-in-out")
        );
        assert_eq!(summary.values["branding.logo"], json!("assets/logo.png"));
        assert_eq!(summary.values["branding.hero"], json!("assets/hero.jpg"));
        assert_eq!(summary.values["branding.hero_opacity"], json!(0.5));
        assert_eq!(summary.values["branding.logo_bytes"], json!(png.len()));
        assert_eq!(summary.values["branding.hero_bytes"], json!(jpg.len()));

        // The frontend samples the logo on a canvas through this data URL.
        let data_url = branding_image_data_url(reloaded.clone(), "logo".into())
            .unwrap()
            .unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"), "{data_url}");
        assert!(branding_image_data_url(reloaded.clone(), "hero".into())
            .unwrap()
            .unwrap()
            .starts_with("data:image/jpeg;base64,"));
        assert!(branding_image_data_url(reloaded.clone(), "banner".into()).is_err());

        let staged = tempfile::tempdir().unwrap();
        let copies = theme_asset_copies(&reloaded, staged.path()).unwrap();
        assert_eq!(copies.len(), 2);
        assert!(copies[0].0.ends_with("assets/logo.png"), "{:?}", copies[0]);
        assert_eq!(copies[0].1, staged.path().join("assets/logo.png"));
        assert!(copies[1].0.ends_with("assets/hero.jpg"), "{:?}", copies[1]);
        assert_eq!(copies[1].1, staged.path().join("assets/hero.jpg"));
        for (src, dst) in &copies {
            fs::create_dir_all(dst.parent().unwrap()).unwrap();
            fs::copy(src, dst).unwrap();
        }
        assert_eq!(
            fs::read(staged.path().join("assets/logo.png")).unwrap(),
            png
        );
        assert_eq!(
            fs::read(staged.path().join("assets/hero.jpg")).unwrap(),
            jpg
        );

        let mut unsafe_theme = reloaded.clone();
        unsafe_theme
            .theme
            .as_object_mut()
            .unwrap()
            .insert("branding".into(), json!({"logo": "../outside.png"}));
        assert!(theme_asset_copies(&unsafe_theme, staged.path()).is_err());

        // Importing a picked image copies it into <theme dir>/assets with a
        // sanitized name and validates magic bytes and size first.
        let picked_dir = tempfile::tempdir().unwrap();
        let picked = picked_dir.path().join("My Logo (Final).PNG");
        fs::write(&picked, &png).unwrap();
        let first =
            import_branding_image(reloaded.clone(), "logo".into(), display_path(&picked)).unwrap();
        assert_eq!(first, "assets/logo-my-logo--final.png");
        assert_eq!(fs::read(project.join(&first)).unwrap(), png);
        let second =
            import_branding_image(reloaded.clone(), "logo".into(), display_path(&picked)).unwrap();
        assert_ne!(second, first);
        assert!(
            second.starts_with("assets/logo-my-logo--final-"),
            "{second}"
        );
        assert!(project.join(&second).is_file());
        let bad = picked_dir.path().join("notes.txt");
        fs::write(&bad, b"plain text").unwrap();
        assert!(import_branding_image(reloaded, "logo".into(), display_path(&bad)).is_err());
    }

    #[test]
    fn schema_lists_required_keys_without_welcome_install() {
        let schema = studio_schema();
        assert!(schema.required_keys.iter().any(|k| k == "welcome.continue"));
        assert!(!schema.required_keys.iter().any(|k| k == "welcome.install"));
        assert_eq!(schema.scene_ids, vec![1, 2, 3, 4, 5, 8, 10, 11]);
    }

    fn new_project_request(parent: &Path, app_name: &str) -> NewProjectRequest {
        NewProjectRequest {
            parent: display_path(parent),
            folder: String::new(),
            app_name: app_name.to_string(),
            app_id: String::new(),
            version: "2.3.0".to_string(),
            publisher: "Acme Labs".to_string(),
            scope: "per-user".to_string(),
            install_dir: String::new(),
            payload_source: String::new(),
            launch: String::new(),
            preset: "vivid".to_string(),
            accent: "#5B4BD6".to_string(),
            recipe: "standard".to_string(),
            start_menu_shortcut: true,
            desktop_shortcut: true,
            ui_style: String::new(),
            drag: None,
        }
    }

    #[test]
    fn normalize_drag_tokens_and_scene_defaults_cover_mac_styles() {
        let mut theme = json!({
            "preset": "neutral",
            "drag": {
                "icon_size": "140",
                "motion_amount": "1.5",
                "arrow_style": 3
            }
        });
        let theme = normalize_theme(&theme);
        assert_eq!(theme["drag"]["icon_size"], json!(140));
        assert_eq!(theme["drag"]["motion_amount"], json!(1.5));
        assert_eq!(theme["drag"]["arrow_style"], json!("none"));

        let defaults = scene_defaults();
        assert_eq!(defaults["10"]["layout"], json!("rail"));
        assert_eq!(defaults["11"]["layout"], json!("centered"));
        assert!(defaults["10"]["elements"].as_array().unwrap().len() >= 6);
        assert!(defaults["11"]["elements"].as_array().unwrap().len() >= 5);
    }

    #[test]
    fn starter_strings_cover_every_required_key() {
        let keys: Vec<&str> = starter_strings().into_iter().map(|(k, _)| k).collect();
        for required in xwi_format::plan::keys::REQUIRED {
            assert!(keys.contains(required), "missing starter key {required}");
        }
        let mut strings = serde_json::Map::new();
        for (key, value) in starter_strings() {
            strings.insert(key.to_string(), Value::String(value.to_string()));
        }
        let locale = json!({
            "locale": "en-US",
            "rtl": false,
            "strings": Value::Object(strings),
        });
        let text = locale_toml("en-US", &locale).unwrap();
        let parsed = xwi_format::locale::parse_locale(&text, "en-US.toml")
            .and_then(|l| l.resolve("en-US.toml", Some("en-US")))
            .unwrap();
        assert_eq!(parsed.locale_id, "en-US");
    }

    #[test]
    fn wizard_creates_a_valid_project_and_copies_payload() {
        let work = tempfile::tempdir().unwrap();
        let parent = work.path().join("projects");
        let source = work.path().join("My App Build");
        fs::create_dir_all(&parent).unwrap();
        fs::create_dir_all(source.join("data")).unwrap();
        fs::write(source.join("MyApp.exe"), b"exe-bytes").unwrap();
        fs::write(source.join("data/notes.txt"), b"hello").unwrap();
        fs::write(source.join("other.exe"), b"other").unwrap();

        let mut req = new_project_request(&parent, "My App");
        req.payload_source = display_path(&source);
        let created = create_project_impl(&req).unwrap();
        assert_eq!(created.launch, "MyApp.exe");
        assert_eq!(created.shortcuts, 2);
        assert_eq!(created.copied_files, 3);
        assert_eq!(created.copied_bytes, 9 + 5 + 5);
        let dir = PathBuf::from(&created.path);
        assert!(dir.join("xwi.toml").is_file());
        assert!(dir.join("assets/theme.toml").is_file());
        assert!(dir.join("locales/en-US.toml").is_file());
        assert!(dir.join(".github/workflows/build.yml").is_file());
        assert_eq!(fs::read(dir.join("payload/MyApp.exe")).unwrap(), b"exe-bytes");
        assert_eq!(fs::read(dir.join("payload/data/notes.txt")).unwrap(), b"hello");

        let project = xwi_format::compile::load_project(&dir.join("xwi.toml")).unwrap();
        assert_eq!(project.manifest.app.id, "com.example.my-app");
        assert_eq!(project.manifest.app.version, "2.3.0");
        assert_eq!(project.manifest.app.publisher, "Acme Labs");
        assert_eq!(project.manifest.install.scope, xwi_format::manifest::ScopeName::PerUser);
        assert_eq!(project.manifest.install.dir, "${LOCALAPPDATA}\\Programs\\My App");
        assert_eq!(project.manifest.install.launch, "MyApp.exe");
        assert_eq!(project.manifest.install.output_name.as_deref(), Some("MyApp"));
        assert_eq!(project.manifest.shortcuts.len(), 2);
        assert_eq!(
            project.manifest.shortcuts[0].location,
            xwi_format::manifest::LocationName::StartMenu
        );
        assert_eq!(
            project.manifest.shortcuts[1].location,
            xwi_format::manifest::LocationName::Desktop
        );
        assert_eq!(project.locales.len(), 1);

        // Round-trips through Studio's own loader with the themed accent.
        let data = read_project(display_path(&fs::canonicalize(&dir).unwrap())).unwrap();
        let summary = theme_summary(data).unwrap();
        assert_eq!(summary.colors["accent"], "#5B4BD6");
    }

    #[test]
    fn wizard_rejects_existing_unsafe_and_recursive_targets() {
        let work = tempfile::tempdir().unwrap();
        let parent = work.path().join("projects");
        fs::create_dir_all(&parent).unwrap();

        // Existing target is never overwritten.
        fs::create_dir_all(parent.join("Taken")).unwrap();
        let mut req = new_project_request(&parent, "Taken");
        let err = create_project_impl(&req).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        assert!(!parent.join("Taken/xwi.toml").exists());

        // Unsafe / reserved folder names.
        req = new_project_request(&parent, "Fine App");
        for bad in ["../evil", "bad:name", "CON", "trailing.", "a/b"] {
            req.folder = bad.to_string();
            assert!(create_project_impl(&req).is_err(), "{bad} should fail");
        }

        // Payload source containing the new project folder would recurse.
        let mut req = new_project_request(&parent, "Inner");
        req.payload_source = display_path(&parent);
        let err = create_project_impl(&req).unwrap_err();
        assert!(err.contains("contains the new project folder"), "{err}");
        assert!(!parent.join("Inner").exists());

        // Bad version / accent / preset never write anything.
        let mut req = new_project_request(&parent, "Bad Fields");
        req.version = "1.x".into();
        assert!(create_project_impl(&req).is_err());
        assert!(!parent.join("Bad Fields").exists());
        let mut req = new_project_request(&parent, "Bad Accent");
        req.accent = "blue".into();
        assert!(create_project_impl(&req).is_err());
        let mut req = new_project_request(&parent, "Bad Preset");
        req.preset = "neon".into();
        assert!(create_project_impl(&req).is_err());
    }

    #[test]
    fn wizard_machine_scope_and_empty_payload_need_no_files() {
        let work = tempfile::tempdir().unwrap();
        let parent = work.path().join("projects");
        fs::create_dir_all(&parent).unwrap();
        let mut req = new_project_request(&parent, "Server Tool");
        req.scope = "machine".to_string();
        req.preset = "quiet-dark".to_string();
        req.accent.clear();
        req.start_menu_shortcut = false;
        req.desktop_shortcut = false;
        let created = create_project_impl(&req).unwrap();
        assert_eq!(created.launch, "");
        assert_eq!(created.shortcuts, 0);
        assert_eq!(created.copied_files, 0);
        let dir = PathBuf::from(&created.path);
        assert!(dir.join("payload").is_dir());
        let project = xwi_format::compile::load_project(&dir.join("xwi.toml")).unwrap();
        assert_eq!(project.manifest.install.scope, xwi_format::manifest::ScopeName::Machine);
        assert_eq!(project.manifest.install.dir, "${PROGRAMFILES}\\Server Tool");
        assert!(project.manifest.shortcuts.is_empty());
        assert!(project.manifest.install.launch.is_empty());
        let theme_text = fs::read_to_string(dir.join("assets/theme.toml")).unwrap();
        assert!(theme_text.contains("preset = \"quiet-dark\""), "{theme_text}");
        assert!(!theme_text.contains("[color]"), "{theme_text}");
    }

    #[test]
    fn theme_presets_gallery_resolves_every_shipped_preset() {
        let list = theme_presets().unwrap();
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, xwi_format::theme::PRESET_NAMES);
        assert!(list.len() >= 13);
        assert!(list.iter().any(|p| p.brightness == "dark"));
        assert!(list.iter().any(|p| p.brightness == "light"));
        for p in &list {
            assert!(p.colors.bg.starts_with('#'), "{} bg", p.id);
            assert!(p.colors.surface.starts_with('#'), "{} surface", p.id);
            assert!(p.colors.accent.starts_with('#'), "{} accent", p.id);
            assert!(p.colors.on_accent.starts_with('#'), "{} on_accent", p.id);
            assert!(p.colors.accent.len() == 7, "{} accent {}", p.id, p.colors.accent);
            assert!(!p.title.is_empty() && !p.hint.is_empty(), "{}", p.id);
            assert!(p.brightness == "light" || p.brightness == "dark", "{}", p.id);
        }
        let neutral = list.iter().find(|p| p.id == "neutral").unwrap();
        assert_eq!(neutral.colors.accent, "#0078D4");
        assert_eq!(neutral.colors.on_accent, "#FFFFFF");
        let quiet = list.iter().find(|p| p.id == "quiet-dark").unwrap();
        assert_eq!(quiet.colors.accent, "#0078D4");
        assert_eq!(quiet.colors.on_accent, "#FFFFFF");
        assert_eq!(quiet.brightness, "dark");
        let paper = list.iter().find(|p| p.id == "paper").unwrap();
        assert_eq!(paper.title, "Paper");
        assert_eq!(paper.brightness, "light");
        assert_eq!(paper.colors.bg, "#FAF5EC");
        let aurora = list.iter().find(|p| p.id == "aurora").unwrap();
        assert_eq!(aurora.brightness, "dark");
    }

    #[test]
    fn wizard_recipes_are_known_and_use_real_presets() {
        let recipes = wizard_recipes();
        let ids: Vec<&str> = recipes.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["standard", "game", "utility", "system-aware"]);
        for r in &recipes {
            assert!(is_known_recipe(&r.id));
            assert!(
                xwi_format::theme::PRESET_NAMES.contains(&r.preset.as_str()),
                "{} uses unknown preset {}",
                r.id,
                r.preset
            );
            assert!(r.scope == "per-user" || r.scope == "machine");
        }

        let work = tempfile::tempdir().unwrap();
        let parent = work.path().join("projects");
        fs::create_dir_all(&parent).unwrap();
        let mut req = new_project_request(&parent, "Recipe Bad");
        req.recipe = "enterprise-magic".into();
        let err = create_project_impl(&req).unwrap_err();
        assert!(err.contains("Unknown recipe"), "{err}");
        assert!(!parent.join("Recipe Bad").exists());

        let mut req = new_project_request(&parent, "Recipe Game");
        req.recipe = "game".into();
        req.preset = "aurora".into();
        req.accent.clear();
        let created = create_project_impl(&req).unwrap();
        assert!(PathBuf::from(&created.path).join("xwi.toml").is_file());
        let theme_text =
            fs::read_to_string(PathBuf::from(&created.path).join("assets/theme.toml")).unwrap();
        assert!(theme_text.contains("preset = \"aurora\""), "{theme_text}");
        assert!(!theme_text.contains("[color]"), "{theme_text}");
    }
}
