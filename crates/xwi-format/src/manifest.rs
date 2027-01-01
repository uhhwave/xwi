//! `xwi.toml` — the single authoring input (see `specs/manifest.md`).
//!
//! Serde handles shape (unknown keys, wrong types, missing keys); [`Manifest::validate`]
//! handles the field rules and reports every problem together, each naming the
//! file and TOML key path.

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{FormatError, Result};
use crate::locale::is_locale_tag;
use crate::paths::validate_index_path;

pub const MANIFEST_VERSION: u32 = 1;
pub const MAX_ICON_BYTES: u64 = 1024 * 1024;
/// UTF-8 byte limit for the license document embedded in plan meta tag 14.
pub const MAX_LICENSE_BYTES: usize = 64 * 1024;
pub const MAX_SHORTCUTS: usize = 16;
pub const MAX_PREREQUISITES: usize = 16;
pub const MAX_ASSOCIATIONS: usize = 32;
pub const MAX_ENVIRONMENT: usize = 16;
pub const MAX_COMPONENTS: usize = 16;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;
pub const MIN_SLICE_SIZE: u64 = 64 * MIB;
pub const MAX_SLICE_SIZE: u64 = 8 * GIB;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Must be `1`.
    pub manifest_version: u32,
    pub app: AppSection,
    pub install: InstallSection,
    pub ui: UiSection,
    #[serde(default)]
    pub archive: ArchiveSection,
    #[serde(default)]
    pub signing: SigningSection,
    #[serde(default)]
    pub shortcuts: Vec<ShortcutSection>,
    /// Optional file groups shown as toggles on the pkg Customize scene.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<ComponentSection>,
    /// Optional Windows build floor checked before anything is installed.
    #[serde(default, skip_serializing_if = "PreflightSection::is_empty")]
    pub preflight: PreflightSection,
    /// Commands that must succeed before files are installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prerequisites: Vec<PrerequisiteSection>,
    /// File type registrations (op 7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub associations: Vec<AssociationSection>,
    /// Optional command run after installation finishes (op 10).
    #[serde(default, skip_serializing_if = "RunAfterSection::is_empty")]
    pub run_after: RunAfterSection,
    /// User/machine environment variables (op 8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub environment: Vec<EnvironmentSection>,
    /// Optional license agreement shown on scene 2 before Options.
    #[serde(default, skip_serializing_if = "LicenseSection::is_empty")]
    pub license: LicenseSection,
    /// Optional scene overrides, keyed by numeric built-in scene id.
    #[serde(default)]
    pub scenes: BTreeMap<String, SceneOverride>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LicenseSection {
    /// Project-relative UTF-8 text file (e.g. `LICENSE.txt`). Mutually
    /// exclusive with `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Inline license text. Mutually exclusive with `file`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl LicenseSection {
    pub fn is_empty(&self) -> bool {
        self.file.is_none() && self.text.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreflightSection {
    /// Minimum Windows build number, e.g. `19045` for Windows 10 22H2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_windows_build: Option<u32>,
}

impl PreflightSection {
    pub fn is_empty(&self) -> bool {
        self.min_windows_build.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrerequisiteSection {
    /// Full command line to run before installation. `${INSTALLDIR}` expands to
    /// the resolved install directory.
    pub command: String,
    /// Exit codes that count as success (default `[0]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub success_codes: Vec<u32>,
    /// Exit code that means a reboot is needed (default `0` = none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reboot_code: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssociationSection {
    /// Extension without the leading dot, e.g. `npad`.
    pub extension: String,
    /// ProgID to register, e.g. `Acme.Npad`.
    pub prog_id: String,
    /// Shell verbs mapped to their command lines (`verb = command`).
    #[serde(default)]
    pub verbs: BTreeMap<String, String>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_true(value: &bool) -> bool {
    *value
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunAfterSection {
    /// Command to run after a successful install. `${INSTALLDIR}` expands to
    /// the resolved install directory.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    /// Arguments for `command`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    /// Ask for confirmation before running the command.
    #[serde(default, skip_serializing_if = "is_false")]
    pub prompt: bool,
}

impl RunAfterSection {
    pub fn is_empty(&self) -> bool {
        self.command.is_empty() && self.args.is_empty() && !self.prompt
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentSection {
    /// Environment variable name, e.g. `PATH` or `ACME_HOME`.
    pub name: String,
    /// Value; `${INSTALLDIR}` expands to the resolved install directory.
    pub value: String,
    /// `user` (default) or `machine`.
    #[serde(default)]
    pub scope: EnvScopeName,
    /// Append to an existing `PATH` instead of replacing it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub append_path: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EnvScopeName {
    #[default]
    User,
    Machine,
}

/// A scene override. Only the fields present here change from the built-in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SceneOverride {
    #[serde(default)]
    pub layout: Option<String>,
    #[serde(default)]
    pub elements: Vec<ElementOverride>,
}

/// One element of an overridden scene, in display order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ElementOverride {
    /// `text`, `button`, `checkbox`, `progress`, `image`, `link`, `card`, `spacer`.
    pub kind: String,
    /// Locale key for elements that display text.
    #[serde(default)]
    pub key: Option<String>,
    /// Runtime binding: `none`, `progress`, `stage`, `percent`, `failure`, `install_dir`, `license`.
    #[serde(default)]
    pub bind: Option<String>,
    /// Button action: `next`, `back`, `install`, `cancel`, `close`, `retry`, `browse`.
    #[serde(default)]
    pub action: Option<String>,
    /// Text style: `default`, `eyebrow` (step label) or `detail` (supporting list).
    #[serde(default)]
    pub style: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AppSection {
    /// Reverse-DNS id, e.g. `com.acme.studio`.
    pub id: String,
    /// Display name, 1..=64 characters.
    pub name: String,
    /// 1..=4 dot-separated numeric components, e.g. `1.4.0`.
    pub version: String,
    /// Publisher, up to 128 characters; `""` is allowed but the key is required.
    pub publisher: String,
    /// Optional update manifest URL (reserved; not used in v1).
    #[serde(default)]
    pub update_manifest: String,
    /// Optional product URL, written to Apps & Features as `URLInfoAbout`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// Optional support URL, written to Apps & Features as `HelpLink`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help_url: String,
    /// Show the unsigned-build warning (meta flags bit 0).
    #[serde(default)]
    pub unsigned_warning: bool,
    /// Do not register in Apps & Features (meta flags bit 1).
    #[serde(default)]
    pub no_arp: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ScopeName {
    PerUser,
    Machine,
    Auto,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ArchiveModeName {
    #[default]
    Auto,
    Single,
    Sliced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LocationName {
    StartMenu,
    Desktop,
    Startup,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InstallSection {
    /// `"per-user"`, `"machine"` or `"auto"`.
    pub scope: ScopeName,
    /// Destination, starting with an allowed environment variable.
    pub dir: String,
    /// Payload directory to install (required).
    pub payload: String,
    /// Relative path of the executable to launch after install; `""` = none.
    #[serde(default)]
    pub launch: String,
    /// Optional `.ico` file (at most 1 MB) used to patch stub resources.
    #[serde(default)]
    pub icon: Option<String>,
    /// Icon resource id used when patching the stub.
    #[serde(default = "default_icon_resource_id")]
    pub icon_resource_id: u16,
    /// Output base name (`[A-Za-z0-9._-]+`); defaults to the app name without spaces.
    #[serde(default)]
    pub output_name: Option<String>,
}

fn default_icon_resource_id() -> u16 {
    1
}

/// Installer presentation style (`[ui] style`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum UiStyleName {
    /// Classic two-step wizard (default).
    #[default]
    Windows,
    /// macOS Installer.app feel: step rail, destination, customize.
    Pkg,
    /// macOS drag-to-install feel: drag the app icon onto the folder.
    Drag,
}

fn is_windows_style(style: &UiStyleName) -> bool {
    *style == UiStyleName::Windows
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UiSection {
    /// Theme TOML file, relative to the manifest.
    pub theme: String,
    /// Presentation style: `windows` (default), `pkg` or `drag`.
    #[serde(default, skip_serializing_if = "is_windows_style")]
    pub style: UiStyleName,
    /// Drag style only: `[width, height]` DIP window size overriding the
    /// emitted theme layout (default: 640x480 unless the theme sets
    /// `[layout] window`). Validated 640x480..=4096x4096.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drag_window: Vec<u16>,
    /// Locale id that must exist among the locale files.
    pub default_locale: String,
    /// Directory containing `<locale>.toml` files.
    #[serde(default = "default_locales_dir")]
    pub locales: String,
}

fn default_locales_dir() -> String {
    "locales".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArchiveSection {
    /// `"auto"`, `"single"` or `"sliced"`.
    #[serde(default)]
    pub mode: ArchiveModeName,
    /// Integer plus `M` or `G`, 64M..=8G.
    #[serde(default = "default_slice_size")]
    pub slice_size: String,
}

impl Default for ArchiveSection {
    fn default() -> Self {
        Self {
            mode: ArchiveModeName::Auto,
            slice_size: default_slice_size(),
        }
    }
}

fn default_slice_size() -> String {
    "2G".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SigningSection {
    /// Default signing profile name from `sign.toml`.
    #[serde(default)]
    pub profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShortcutSection {
    /// `"start-menu"`, `"desktop"` or `"startup"`.
    pub location: LocationName,
    /// Shortcut name without `.lnk`, 1..=64 characters, no path separators.
    pub name: String,
    /// Target relative to the install directory.
    pub target: String,
    #[serde(default)]
    pub args: String,
    /// Icon reference (for example `App.exe,0`).
    #[serde(default)]
    pub icon: String,
    /// AppUserModelID, 1..=128 characters if set.
    #[serde(default)]
    pub app_user_model_id: String,
    /// Show a toggle on the Options scene so the user can skip this shortcut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub optional: bool,
    /// Initial state of an optional shortcut toggle (default `true`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub default_on: bool,
}

/// One optional file group (`[[components]]`). Its files install only when
/// the component toggle is on (pkg Customize scene; `default_on` in silent
/// and drag installs).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentSection {
    /// Stable component id, 1..=64 chars of `[a-zA-Z0-9._-]`.
    pub id: String,
    /// Toggle label shown to the user, 1..=64 printable characters.
    pub name: String,
    /// Payload-relative file paths belonging to this component.
    pub files: Vec<String>,
    /// Initial state of the toggle (default `true`).
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub default_on: bool,
}

/// Format a TOML parse error so it names the file.
pub(crate) fn toml_error(file: &str, err: &toml::de::Error) -> FormatError {
    FormatError::Manifest(format!("{file}: {err}"))
}

/// Parse manifest TOML text (shape only; call [`Manifest::validate`] next).
pub fn parse_manifest(text: &str, file: &str) -> Result<Manifest> {
    toml::from_str::<Manifest>(text).map_err(|e| toml_error(file, &e))
}

pub fn default_output_name(app_name: &str) -> String {
    app_name.chars().filter(|c| *c != ' ').collect()
}

/// `integer` + `M` (MiB) or `G` (GiB). Returns `None` for anything else.
pub fn parse_slice_size(text: &str) -> Option<u64> {
    let (digits, unit) = text.split_at(text.len().checked_sub(1)?);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u64 = digits.parse().ok()?;
    let multiplier = match unit {
        "M" => MIB,
        "G" => GIB,
        _ => return None,
    };
    value.checked_mul(multiplier)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarClass {
    User,
    Machine,
}

/// Variables allowed as the leading component of `install.dir`.
pub const ALLOWED_VARS: &[(&str, VarClass)] = &[
    ("LOCALAPPDATA", VarClass::User),
    ("APPDATA", VarClass::User),
    ("USERPROFILE", VarClass::User),
    ("PROGRAMFILES", VarClass::Machine),
    ("PROGRAMFILES(X86)", VarClass::Machine),
    ("PROGRAMDATA", VarClass::Machine),
    ("SYSTEMDRIVE", VarClass::Machine),
];

pub fn lookup_var(name: &str) -> Option<VarClass> {
    ALLOWED_VARS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, class)| *class)
}

fn has_bad_dir_char(s: &str) -> bool {
    s.chars().any(|c| {
        (c as u32) < 0x20 || c == '\u{7F}' || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')
    })
}

fn validate_install_dir(dir: &str, scope: ScopeName) -> std::result::Result<(), String> {
    let Some(rest) = dir.strip_prefix("${") else {
        return Err("must start with an allowed variable such as `${LOCALAPPDATA}`".into());
    };
    let Some(close) = rest.find('}') else {
        return Err("unterminated `${...}` variable".into());
    };
    let var = &rest[..close];
    let Some(class) = lookup_var(var) else {
        return Err(format!(
            "variable `${{{var}}}` is not allowed (allowed: {})",
            ALLOWED_VARS
                .iter()
                .map(|(n, _)| format!("${{{n}}}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    };
    let tail = &rest[close + 1..];
    if tail.contains("${") || tail.contains('$') {
        return Err("may contain only one environment variable".into());
    }
    match (scope, class) {
        (ScopeName::PerUser, VarClass::Machine) => {
            return Err(format!(
                "scope \"per-user\" requires a user variable, but `${{{var}}}` is a machine variable"
            ));
        }
        (ScopeName::Machine, VarClass::User) => {
            return Err(format!(
                "scope \"machine\" requires a machine variable, but `${{{var}}}` is a user variable"
            ));
        }
        _ => {}
    }
    let Some(sub) = tail.strip_prefix(['\\', '/']) else {
        return Err("must continue with a subdirectory after the variable (e.g. `\\Programs\\App`), with no trailing separator".into());
    };
    if sub.is_empty() {
        return Err("must not end with a path separator".into());
    }
    if has_bad_dir_char(sub) || sub.contains(['{', '}']) {
        return Err("contains a character that is not allowed in a Windows path (`: * ? \" < > | { }` or control)".into());
    }
    for component in sub.split(['\\', '/']) {
        if component.is_empty() {
            return Err("empty path component (consecutive or trailing separator)".into());
        }
        if component == "." || component == ".." {
            return Err("must not contain `.` or `..` components".into());
        }
    }
    Ok(())
}

/// Normalize a manifest-relative path (either separator) to an index path
/// (`/` separators) and validate it. Returns `None` if it is not a safe
/// relative path.
pub fn normalize_relative(value: &str) -> Option<String> {
    let normalized = value.replace('\\', "/");
    validate_index_path(&normalized).ok()?;
    Some(normalized)
}

fn validate_app_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    let labels: Vec<&str> = id.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    })
}

fn validate_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
            && part.parse::<u32>().is_ok_and(|n| n <= 65_535)
    })
}

fn printable(text: &str) -> bool {
    !text.chars().any(|c| (c as u32) < 0x20 || c == '\u{7F}')
}

/// License documents allow line breaks and tabs, but no other control chars.
pub fn printable_license(text: &str) -> bool {
    !text.chars().any(|c| {
        let cp = c as u32;
        (cp < 0x20 && c != '\n' && c != '\r' && c != '\t') || cp == 0x7F
    })
}

fn validate_output_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Manifest {
    /// Check every field rule. `base_dir` is the directory containing the
    /// manifest, used for file existence checks.
    pub fn validate(&self, file: &str, base_dir: &Path) -> Result<()> {
        let mut issues: Vec<String> = Vec::new();
        let mut push = |key: &str, msg: String| {
            issues.push(format!("{file}: {key}: {msg}"));
        };

        if self.manifest_version != MANIFEST_VERSION {
            push(
                "manifest_version",
                format!(
                    "unsupported version {} (this xwi understands version {MANIFEST_VERSION})",
                    self.manifest_version
                ),
            );
        }

        // [app]
        if !validate_app_id(&self.app.id) {
            push(
                "app.id",
                format!(
                    "`{}` is not a reverse-DNS id: two or more dot-separated labels of `[a-z0-9-]`, at most 128 characters, no leading or trailing `-`",
                    self.app.id
                ),
            );
        }
        let name_len = self.app.name.chars().count();
        if name_len == 0 || name_len > 64 {
            push("app.name", "must be 1..=64 characters".into());
        }
        if !printable(&self.app.name) {
            push("app.name", "must not contain control characters".into());
        }
        if !validate_version(&self.app.version) {
            push(
                "app.version",
                format!(
                    "`{}` is not 1..=4 dot-separated numeric components in 0..=65535 without leading zeros",
                    self.app.version
                ),
            );
        }
        if self.app.publisher.chars().count() > 128 {
            push("app.publisher", "must be at most 128 characters".into());
        }
        if !printable(&self.app.publisher) {
            push(
                "app.publisher",
                "must not contain control characters".into(),
            );
        }
        if self.app.update_manifest.chars().count() > 1024 || !printable(&self.app.update_manifest)
        {
            push(
                "app.update_manifest",
                "must be at most 1024 printable characters".into(),
            );
        }
        for (key, value) in [("app.url", &self.app.url), ("app.help_url", &self.app.help_url)] {
            if value.is_empty() {
                continue;
            }
            if value.chars().count() > 2048 || !printable(value) {
                push(key, "must be at most 2048 printable characters".into());
            } else {
                let rest = value
                    .strip_prefix("https://")
                    .or_else(|| value.strip_prefix("http://"));
                let host_ok = rest
                    .and_then(|r| r.chars().next())
                    .is_some_and(|c| !c.is_whitespace() && c != '/');
                if !host_ok {
                    push(key, "must be an `http://` or `https://` URL".into());
                }
            }
        }

        // [install]
        if let Err(msg) = validate_install_dir(&self.install.dir, self.install.scope) {
            push("install.dir", format!("`{}`: {msg}", self.install.dir));
        }
        if self.install.payload.trim().is_empty() {
            push("install.payload", "must name a payload directory".into());
        }
        if !self.install.launch.is_empty() && normalize_relative(&self.install.launch).is_none() {
            push(
                "install.launch",
                format!(
                    "`{}` must be a relative path inside the install directory (no `..`, no drive, no forbidden characters)",
                    self.install.launch
                ),
            );
        }
        if let Some(icon) = &self.install.icon {
            let lower = icon.to_ascii_lowercase();
            if !lower.ends_with(".ico") {
                push("install.icon", format!("`{icon}` must be a `.ico` file"));
            } else {
                let path = base_dir.join(icon);
                match std::fs::metadata(&path) {
                    Ok(meta) if meta.is_file() => {
                        if meta.len() > MAX_ICON_BYTES {
                            push(
                                "install.icon",
                                format!(
                                    "`{icon}` is {} bytes; the limit is {MAX_ICON_BYTES} bytes (1 MB)",
                                    meta.len()
                                ),
                            );
                        } else {
                            match std::fs::read(&path) {
                                Ok(bytes)
                                    if bytes.len() >= 6
                                        && bytes[0..4] == [0, 0, 1, 0]
                                        && bytes[4..6] != [0, 0] => {}
                                Ok(_) => push(
                                    "install.icon",
                                    format!("`{icon}` is not a valid `.ico` file (bad header)"),
                                ),
                                Err(e) => push("install.icon", format!("`{icon}`: {e}")),
                            }
                        }
                    }
                    Ok(_) => push("install.icon", format!("`{icon}` is not a file")),
                    Err(e) => push("install.icon", format!("`{icon}`: {e}")),
                }
            }
        }
        if let Some(output_name) = &self.install.output_name {
            if !validate_output_name(output_name) {
                push(
                    "install.output_name",
                    format!("`{output_name}` must match `[A-Za-z0-9._-]+`"),
                );
            }
        } else {
            let derived = default_output_name(&self.app.name);
            if !derived.is_empty() && !validate_output_name(&derived) {
                push(
                    "install.output_name",
                    format!(
                        "cannot derive an output name from app.name (`{derived}`); set install.output_name explicitly"
                    ),
                );
            }
        }

        // [ui]
        if self.ui.theme.trim().is_empty() {
            push("ui.theme", "must name a theme file".into());
        }
        if !is_locale_tag(&self.ui.default_locale) {
            push(
                "ui.default_locale",
                format!("`{}` is not a valid locale tag", self.ui.default_locale),
            );
        }
        if self.ui.locales.trim().is_empty() {
            push("ui.locales", "must name a locales directory".into());
        }
        if !self.ui.drag_window.is_empty() {
            if self.ui.style != UiStyleName::Drag {
                push(
                    "ui.drag_window",
                    "`drag_window` is only valid with `ui.style = \"drag\"`".into(),
                );
            } else if !(self.ui.drag_window.len() == 2
                && (640..=4096).contains(&self.ui.drag_window[0])
                && (480..=4096).contains(&self.ui.drag_window[1]))
            {
                push(
                    "ui.drag_window",
                    "`drag_window` must be `[width, height]` with width 640..=4096 and height 480..=4096 DIP".into(),
                );
            }
        }

        // [archive]
        match parse_slice_size(&self.archive.slice_size) {
            Some(size) if (MIN_SLICE_SIZE..=MAX_SLICE_SIZE).contains(&size) => {}
            _ => push(
                "archive.slice_size",
                format!(
                    "`{}` must be an integer followed by `M` or `G`, between 64M and 8G",
                    self.archive.slice_size
                ),
            ),
        }

        // [signing]
        if let Some(profile) = &self.signing.profile {
            if profile.trim().is_empty() {
                push(
                    "signing.profile",
                    "must not be empty (omit the key instead)".into(),
                );
            }
        }

        // [[components]]
        if self.components.len() > MAX_COMPONENTS {
            push(
                "components",
                format!(
                    "{} components given; at most {MAX_COMPONENTS} are allowed",
                    self.components.len()
                ),
            );
        }
        {
            let mut ids: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut owners: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            for (index, comp) in self.components.iter().enumerate() {
                let key = |field: &str| format!("components[{index}].{field}");
                let id_ok = !comp.id.is_empty()
                    && comp.id.chars().count() <= 64
                    && comp
                        .id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
                if !id_ok {
                    push(
                        &key("id"),
                        "`id` must be 1..=64 characters of `[a-zA-Z0-9._-]`".into(),
                    );
                } else if !ids.insert(comp.id.to_ascii_lowercase()) {
                    push(&key("id"), format!("duplicate component id `{}`", comp.id));
                }
                let name_len = comp.name.chars().count();
                if name_len == 0 || name_len > 64 || !printable(&comp.name) {
                    push(
                        &key("name"),
                        "`name` must be 1..=64 printable characters".into(),
                    );
                }
                if comp.files.is_empty() || comp.files.len() > 4096 {
                    push(&key("files"), "must list 1..=4096 payload files".into());
                }
                for f in &comp.files {
                    match normalize_relative(f) {
                        None => push(
                            &key("files"),
                            format!("`{f}` must be a relative path inside the payload"),
                        ),
                        Some(norm) => {
                            // Match paths.rs collision_key: Windows names are
                            // case-insensitive over Unicode, not just ASCII.
                            let k = crate::paths::collision_key(&norm);
                            if let Some(prev) = owners.insert(k, comp.id.clone()) {
                                push(
                                    &key("files"),
                                    format!("`{norm}` is already listed in component `{prev}`"),
                                );
                            }
                        }
                    }
                }
            }
        }

        // [[shortcuts]]
        if self.shortcuts.len() > MAX_SHORTCUTS {
            push(
                "shortcuts",
                format!(
                    "{} shortcuts given; at most {MAX_SHORTCUTS} are allowed",
                    self.shortcuts.len()
                ),
            );
        }
        for (index, shortcut) in self.shortcuts.iter().enumerate() {
            let key = |field: &str| format!("shortcuts[{index}].{field}");
            let len = shortcut.name.chars().count();
            if len == 0 || len > 64 {
                push(&key("name"), "must be 1..=64 characters".into());
            }
            if shortcut.name.contains(['/', '\\']) || !printable(&shortcut.name) {
                push(
                    &key("name"),
                    "must not contain path separators or control characters".into(),
                );
            }
            if normalize_relative(&shortcut.target).is_none() {
                push(
                    &key("target"),
                    format!(
                        "`{}` must be a relative path inside the install directory",
                        shortcut.target
                    ),
                );
            }
            if !printable(&shortcut.args) || shortcut.args.chars().count() > 1024 {
                push(
                    &key("args"),
                    "must be at most 1024 printable characters".into(),
                );
            }
            if !printable(&shortcut.icon) || shortcut.icon.chars().count() > 260 {
                push(
                    &key("icon"),
                    "must be at most 260 printable characters".into(),
                );
            }
            let aumid_len = shortcut.app_user_model_id.chars().count();
            if aumid_len > 0 && (aumid_len > 128 || !printable(&shortcut.app_user_model_id)) {
                push(
                    &key("app_user_model_id"),
                    "must be 1..=128 printable characters when set".into(),
                );
            }
        }

        // [preflight]
        if let Some(build) = self.preflight.min_windows_build {
            if !(10240..=1_000_000).contains(&build) {
                push(
                    "preflight.min_windows_build",
                    format!("`{build}` must be a Windows build number between 10240 and 1000000"),
                );
            }
        }

        // [[prerequisite]]
        if self.prerequisites.len() > MAX_PREREQUISITES {
            push(
                "prerequisites",
                format!(
                    "{} prerequisites given; at most {MAX_PREREQUISITES} are allowed",
                    self.prerequisites.len()
                ),
            );
        }
        for (index, prereq) in self.prerequisites.iter().enumerate() {
            let key = |field: &str| format!("prerequisites[{index}].{field}");
            if prereq.command.trim().is_empty()
                || !printable(&prereq.command)
                || prereq.command.chars().count() > 1024
            {
                push(
                    &key("command"),
                    "must be 1..=1024 printable characters".into(),
                );
            }
            if prereq.success_codes.len() > 16 {
                push(&key("success_codes"), "at most 16 exit codes are allowed".into());
            }
            if let Some(code) = prereq.reboot_code {
                if code == 0 {
                    push(&key("reboot_code"), "omit the key instead of setting 0".into());
                }
            }
        }

        // [[association]]
        if self.associations.len() > MAX_ASSOCIATIONS {
            push(
                "associations",
                format!(
                    "{} associations given; at most {MAX_ASSOCIATIONS} are allowed",
                    self.associations.len()
                ),
            );
        }
        for (index, assoc) in self.associations.iter().enumerate() {
            let key = |field: &str| format!("associations[{index}].{field}");
            let ext = &assoc.extension;
            if ext.is_empty()
                || ext.chars().count() > 32
                || !ext
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            {
                push(
                    &key("extension"),
                    format!(
                        "`{ext}` must be 1..=32 letters, digits, `_` or `-` without the leading dot"
                    ),
                );
            }
            let prog = &assoc.prog_id;
            if prog.is_empty()
                || prog.chars().count() > 128
                || !prog
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                push(
                    &key("prog_id"),
                    format!("`{prog}` must be 1..=128 letters, digits, `.`, `_` or `-`"),
                );
            }
            if assoc.verbs.len() > 16 {
                push(&key("verbs"), "at most 16 verbs are allowed".into());
            }
            for (verb, command) in &assoc.verbs {
                let vkey = format!("associations[{index}].verbs.{verb}");
                if verb.is_empty()
                    || verb.chars().count() > 32
                    || !verb
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                {
                    push(&vkey, "verb must be 1..=32 letters, digits, `_` or `-`".into());
                }
                if command.trim().is_empty() || !printable(command) || command.chars().count() > 1024 {
                    push(&vkey, "command must be 1..=1024 printable characters".into());
                }
            }
        }

        // [run_after]
        let run_after = &self.run_after;
        if run_after.command.is_empty() {
            if !run_after.args.is_empty() || run_after.prompt {
                push("run_after.command", "must be set when args or prompt is used".into());
            }
        } else {
            if !printable(&run_after.command) || run_after.command.chars().count() > 1024 {
                push("run_after.command", "must be at most 1024 printable characters".into());
            }
            if !printable(&run_after.args) || run_after.args.chars().count() > 2048 {
                push("run_after.args", "must be at most 2048 printable characters".into());
            }
        }

        // [[environment]] — op 8 (journaled registry env values).
        if self.environment.len() > MAX_ENVIRONMENT {
            push(
                "environment",
                format!("at most {MAX_ENVIRONMENT} entries are allowed"),
            );
        }
        for (i, env) in self.environment.iter().enumerate() {
            let ek = format!("environment[{i}]");
            if env.name.is_empty()
                || env.name.len() > 128
                || !env.name.bytes().all(|b| {
                    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-'
                })
                || env.name.as_bytes()[0].is_ascii_digit()
            {
                push(
                    &format!("{ek}.name"),
                    "must be 1..=128 name characters starting with a letter or `_`".into(),
                );
            }
            if env.value.is_empty() || !printable(&env.value) || env.value.chars().count() > 2048 {
                push(
                    &format!("{ek}.value"),
                    "must be 1..=2048 printable characters".into(),
                );
            }
            if env.append_path && !env.name.eq_ignore_ascii_case("PATH") {
                push(
                    &format!("{ek}.append_path"),
                    "only applies when name is `PATH`".into(),
                );
            }
        }

        // [license] — plain UTF-8 text, from a project-relative file or inline.
        let license = &self.license;
        if license.file.is_some() && license.text.is_some() {
            push("license", "file and text are mutually exclusive".into());
        }
        if let Some(file) = &license.file {
            if normalize_relative(file).is_none() {
                push(
                    "license.file",
                    format!("`{file}` must be a safe relative path inside the project"),
                );
            } else {
                match std::fs::read(base_dir.join(file)) {
                    Ok(bytes) if bytes.len() > MAX_LICENSE_BYTES => push(
                        "license.file",
                        format!(
                            "`{file}` is {} bytes; the limit is {MAX_LICENSE_BYTES} bytes",
                            bytes.len()
                        ),
                    ),
                    Ok(bytes) => match std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes)) {
                        Ok(text) if !text.trim().is_empty() && printable_license(text) => {}
                        Ok(_) => push(
                            "license.file",
                            format!("`{file}` must be non-empty UTF-8 text without control characters"),
                        ),
                        Err(e) => push("license.file", format!("`{file}` is not valid UTF-8: {e}")),
                    },
                    Err(e) => push("license.file", format!("`{file}`: {e}")),
                }
            }
        }
        if let Some(text) = &license.text {
            if text.trim().is_empty() {
                push("license.text", "must not be empty".into());
            } else if text.len() > MAX_LICENSE_BYTES {
                push(
                    "license.text",
                    format!("text is longer than {MAX_LICENSE_BYTES} bytes"),
                );
            } else if !printable_license(text) {
                push("license.text", "text contains a control character".into());
            }
        }

        // [scenes] — validated here so bad overrides fail as validation (exit 2)
        // before the builder runs, and report the exact TOML key path.
        for (id_text, scene) in &self.scenes {
            let key = format!("scenes.{id_text}");
            match id_text.parse::<u16>() {
                Ok(id) if id_text.as_str() == id.to_string() => {
                    let known = matches!(id, 4 | 5 | 8)
                        || (matches!(id, 1 | 3) && self.ui.style != UiStyleName::Drag)
                        || (id == 2 && !license.is_empty())
                        || (id == 10 && self.ui.style == UiStyleName::Pkg)
                        || (id == 11 && self.ui.style == UiStyleName::Drag);
                    if !known {
                        push(
                            &key,
                            if id == 2 {
                                "scene 2 requires [license]".into()
                            } else if id == 10 {
                                "scene 10 (customize) requires `[ui] style = \"pkg\"`".into()
                            } else if id == 11 {
                                "scene 11 (drag) requires `[ui] style = \"drag\"`".into()
                            } else if matches!(id, 1 | 3) {
                                "scenes 1 and 3 do not exist in drag style".into()
                            } else {
                                "unknown scene id; built-in ids are 1, 3, 4, 5 and 8 (2 with [license], 10 with pkg style, 11 with drag style)".into()
                            },
                        );
                    }
                }
                _ => push(
                    &key,
                    "scene id must be a plain decimal number (built-in ids are 1, 3, 4, 5 and 8; 2 with [license], 10 with pkg style, 11 with drag style)"
                        .into(),
                ),
            }
            if let Some(layout) = &scene.layout {
                if !matches!(
                    layout.as_str(),
                    "centered" | "hero-left" | "split" | "compact" | "rail"
                ) {
                    push(
                        &format!("{key}.layout"),
                        format!("`{layout}` is not `centered`, `hero-left`, `split`, `compact` or `rail`"),
                    );
                }
            }
            for (index, el) in scene.elements.iter().enumerate() {
                let ek = format!("{key}.elements[{index}]");
                if !matches!(
                    el.kind.as_str(),
                    "text"
                        | "button"
                        | "checkbox"
                        | "progress"
                        | "image"
                        | "link"
                        | "card"
                        | "spacer"
                ) {
                    push(
                        &format!("{ek}.kind"),
                        format!("`{}` is not a known element kind", el.kind),
                    );
                }
                match &el.key {
                    Some(locale_key) => {
                        if !crate::plan::keys::REQUIRED.contains(&locale_key.as_str()) {
                            push(
                                &format!("{ek}.key"),
                                format!("`{locale_key}` is not a required locale key"),
                            );
                        }
                    }
                    None => {
                        if matches!(el.kind.as_str(), "button" | "checkbox" | "link") {
                            push(
                                &format!("{ek}.key"),
                                format!("a `{}` element requires a locale key", el.kind),
                            );
                        } else if el.kind == "text"
                            && !matches!(el.bind.as_deref(), Some(b) if b != "none")
                        {
                            push(
                                &format!("{ek}.key"),
                                "a `text` element requires a locale key or a binding".into(),
                            );
                        }
                    }
                }
                if el.kind == "progress"
                    && !matches!(el.bind.as_deref(), Some(b) if b != "none")
                {
                    push(
                        &format!("{ek}.bind"),
                        "a `progress` element requires a binding".into(),
                    );
                }
                if let Some(bind) = &el.bind {
                    if !matches!(
                        bind.as_str(),
                        "none"
                            | "progress"
                            | "stage"
                            | "percent"
                            | "failure"
                            | "install_dir"
                            | "license"
                    ) {
                        push(
                            &format!("{ek}.bind"),
                            format!("`{bind}` is not a known binding"),
                        );
                    } else if bind.as_str() != "none"
                        && !matches!(el.kind.as_str(), "text" | "progress")
                    {
                        push(
                            &format!("{ek}.bind"),
                            format!(
                                "`{bind}` binding is only valid on `text` or `progress` elements"
                            ),
                        );
                    }
                }
                if let Some(action) = &el.action {
                    if !matches!(
                        action.as_str(),
                        "next" | "back" | "install" | "cancel" | "close" | "retry" | "browse"
                    ) {
                        push(
                            &format!("{ek}.action"),
                            format!("`{action}` is not a known action"),
                        );
                    } else if el.kind != "button" {
                        push(
                            &format!("{ek}.action"),
                            "`action` is only valid on a `button` element".into(),
                        );
                    }
                }
                if let Some(style) = &el.style {
                    if !matches!(style.as_str(), "default" | "eyebrow" | "detail") {
                        push(
                            &format!("{ek}.style"),
                            format!("`{style}` is not `default`, `eyebrow` or `detail`"),
                        );
                    } else if el.kind != "text" {
                        push(
                            &format!("{ek}.style"),
                            "`style` is only valid on a `text` element".into(),
                        );
                    }
                }
            }
        }

        if !issues.is_empty() {
            return Err(FormatError::Manifest(issues.join("\n")));
        }
        Ok(())
    }

    /// Output base name (`install.output_name`, or the app name without spaces).
    pub fn output_name(&self) -> String {
        match &self.install.output_name {
            Some(name) => name.clone(),
            None => default_output_name(&self.app.name),
        }
    }

    /// Installer file name: `<output_name>-<version>.exe`.
    pub fn setup_file_name(&self) -> String {
        format!("{}-{}.exe", self.output_name(), self.app.version)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const SAMPLE_TOML: &str = r#"
manifest_version = 1

[app]
id = "com.acme.studio"
name = "Acme Studio"
version = "1.4.0"
publisher = "Acme, Inc."

[install]
scope = "per-user"
dir = "${LOCALAPPDATA}\\Programs\\Acme Studio"
launch = "AcmeStudio.exe"
payload = "payload"

[ui]
theme = "theme.toml"
default_locale = "en-US"

[[shortcuts]]
location = "start-menu"
name = "Acme Studio"
target = "AcmeStudio.exe"
"#;

    #[test]
    fn sample_parses_and_validates() {
        let m = parse_manifest(SAMPLE_TOML, "xwi.toml").unwrap();
        m.validate("xwi.toml", Path::new(".")).unwrap();
        assert_eq!(m.manifest_version, 1);
        assert_eq!(m.install.icon_resource_id, 1);
        assert_eq!(m.ui.locales, "locales");
        assert_eq!(m.archive.mode, ArchiveModeName::Auto);
        assert_eq!(m.archive.slice_size, "2G");
        assert_eq!(m.output_name(), "AcmeStudio");
        assert_eq!(m.setup_file_name(), "AcmeStudio-1.4.0.exe");
        assert_eq!(m.shortcuts.len(), 1);
        assert_eq!(m.shortcuts[0].location, LocationName::StartMenu);
        assert!(m.signing.profile.is_none());
        assert!(!m.app.unsigned_warning);
        assert!(!m.app.no_arp);
    }

    #[test]
    fn unknown_key_is_an_error_that_names_the_file() {
        let text = SAMPLE_TOML.replace(
            "publisher = \"Acme, Inc.\"",
            "publisher = \"Acme, Inc.\"\npubisher = \"typo\"",
        );
        let err = parse_manifest(&text, "xwi.toml").unwrap_err().to_string();
        assert!(err.contains("xwi.toml"), "{err}");
        assert!(err.contains("pubisher"), "{err}");
    }

    #[test]
    fn missing_publisher_key_is_an_error_but_empty_is_allowed() {
        let text = SAMPLE_TOML.replace("publisher = \"Acme, Inc.\"\n", "");
        assert!(parse_manifest(&text, "xwi.toml").is_err());

        let text = SAMPLE_TOML.replace("publisher = \"Acme, Inc.\"", "publisher = \"\"");
        let m = parse_manifest(&text, "xwi.toml").unwrap();
        m.validate("xwi.toml", Path::new(".")).unwrap();
    }

    #[test]
    fn wrong_manifest_version_is_rejected() {
        let text = SAMPLE_TOML.replace("manifest_version = 1", "manifest_version = 2");
        let m = parse_manifest(&text, "xwi.toml").unwrap();
        let err = m
            .validate("xwi.toml", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(err.contains("xwi.toml: manifest_version"), "{err}");
    }

    #[test]
    fn app_id_rules() {
        assert!(validate_app_id("com.acme.studio"));
        assert!(validate_app_id("io.x-y.app2"));
        assert!(validate_app_id("a.b"));
        for bad in [
            "", "single", ".a.b", "a..b", "a.b.", "Com.Acme", "a.-b", "a.b-", "a.b_c", "a.b/c",
        ] {
            assert!(!validate_app_id(bad), "{bad}");
        }
        assert!(!validate_app_id(&format!("a.{}", "b".repeat(127))));
    }

    #[test]
    fn version_rules() {
        for ok in ["0", "1", "1.2", "1.2.3", "1.2.3.4", "65535.0.1", "10.20.30"] {
            assert!(validate_version(ok), "{ok}");
        }
        for bad in [
            "",
            "1.",
            ".1",
            "1..2",
            "01",
            "1.02",
            "65536",
            "1.2.3.4.5",
            "1.0-beta",
            "v1",
            "1.-2",
            " 1",
        ] {
            assert!(!validate_version(bad), "{bad}");
        }
    }

    #[test]
    fn install_dir_rules() {
        let ok = [
            ("${LOCALAPPDATA}\\Programs\\Acme Studio", ScopeName::PerUser),
            ("${APPDATA}\\Acme", ScopeName::PerUser),
            ("${USERPROFILE}\\Apps\\Acme", ScopeName::Auto),
            ("${PROGRAMFILES}\\Acme Studio", ScopeName::Machine),
            ("${PROGRAMFILES(X86)}\\Acme", ScopeName::Machine),
            ("${PROGRAMDATA}\\Acme", ScopeName::Auto),
            ("${SYSTEMDRIVE}\\Apps/Acme", ScopeName::Auto),
        ];
        for (dir, scope) in ok {
            assert!(
                validate_install_dir(dir, scope).is_ok(),
                "{dir} ({scope:?})"
            );
        }
        let bad = [
            ("C:\\Program Files\\Acme", ScopeName::Auto),
            ("${LOCALAPPDATA}", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\", ScopeName::PerUser),
            ("${LOCALAPPDATA}Acme", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme\\", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme\\\\Studio", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme\\..\\Evil", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme\\\\.\\x", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\${APPDATA}\\Acme", ScopeName::PerUser),
            ("${WINDIR}\\Acme", ScopeName::Auto),
            ("${PROGRAMFILES}\\Acme", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme", ScopeName::Machine),
            ("${LOCALAPPDATA}\\Ac:me", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Ac*me", ScopeName::PerUser),
            ("${LOCALAPPDATA}\\Acme\0", ScopeName::PerUser),
            ("${LOCALAPPDATA}${LOCALAPPDATA}\\Acme", ScopeName::PerUser),
            ("${LOCALAPPDATA", ScopeName::PerUser),
            ("$LOCALAPPDATA\\Acme", ScopeName::PerUser),
        ];
        for (dir, scope) in bad {
            assert!(
                validate_install_dir(dir, scope).is_err(),
                "{dir} ({scope:?})"
            );
        }
    }

    #[test]
    fn slice_size_parsing() {
        assert_eq!(parse_slice_size("2G"), Some(2 * GIB));
        assert_eq!(parse_slice_size("64M"), Some(64 * MIB));
        assert_eq!(parse_slice_size("8G"), Some(8 * GIB));
        assert_eq!(parse_slice_size("g"), None);
        assert_eq!(parse_slice_size(""), None);
        assert_eq!(parse_slice_size("G"), None);
        assert_eq!(parse_slice_size("2g"), None);
        assert_eq!(parse_slice_size("2.5G"), None);
        assert_eq!(parse_slice_size("2T"), None);
        assert_eq!(parse_slice_size("-2G"), None);
    }

    #[test]
    fn validate_reports_every_problem_with_key_paths() {
        let text = SAMPLE_TOML
            .replace("id = \"com.acme.studio\"", "id = \"Bad\"")
            .replace("version = \"1.4.0\"", "version = \"1.02\"")
            .replace(
                "dir = \"${LOCALAPPDATA}\\\\Programs\\\\Acme Studio\"",
                "dir = \"C:\\\\Acme\"",
            )
            .replace("default_locale = \"en-US\"", "default_locale = \"english\"")
            .replace(
                "name = \"Acme Studio\"\ntarget",
                "name = \"Acme/Studio\"\ntarget",
            );
        let m = parse_manifest(&text, "xwi.toml").unwrap();
        let err = m
            .validate("xwi.toml", Path::new("."))
            .unwrap_err()
            .to_string();
        for needle in [
            "xwi.toml: app.id",
            "xwi.toml: app.version",
            "xwi.toml: install.dir",
            "xwi.toml: ui.default_locale",
            "xwi.toml: shortcuts[0].name",
        ] {
            assert!(err.contains(needle), "missing `{needle}` in:\n{err}");
        }
    }

    #[test]
    fn output_name_and_setup_name() {
        let mut m = parse_manifest(SAMPLE_TOML, "xwi.toml").unwrap();
        assert_eq!(m.setup_file_name(), "AcmeStudio-1.4.0.exe");
        m.install.output_name = Some("AcmeStudio-Setup".into());
        assert_eq!(m.setup_file_name(), "AcmeStudio-Setup-1.4.0.exe");
        assert!(validate_output_name("Acme_Setup-1.0.exe"));
        assert!(!validate_output_name("Acme Setup"));
        assert!(!validate_output_name(""));
        assert!(!validate_output_name("Acme/Setup"));
    }

    #[test]
    fn normalize_relative_replaces_backslashes() {
        assert_eq!(
            normalize_relative("bin\\Acme.exe").as_deref(),
            Some("bin/Acme.exe")
        );
        assert_eq!(normalize_relative("Acme.exe").as_deref(), Some("Acme.exe"));
        assert_eq!(normalize_relative("..\\evil.exe"), None);
        assert_eq!(normalize_relative("C:\\Acme.exe"), None);
        assert_eq!(normalize_relative("sub/../x"), None);
        assert_eq!(normalize_relative(""), None);
    }

    #[test]
    fn icon_is_validated_when_present() {
        let dir = tempfile::tempdir().unwrap();
        let mut m = parse_manifest(SAMPLE_TOML, "xwi.toml").unwrap();
        m.install.icon = Some("assets/app.ico".into());
        let err = m.validate("xwi.toml", dir.path()).unwrap_err().to_string();
        assert!(err.contains("install.icon"), "{err}");

        std::fs::create_dir_all(dir.path().join("assets")).unwrap();
        std::fs::write(
            dir.path().join("assets/app.ico"),
            [0u8, 0, 1, 0, 1, 0, 16, 0],
        )
        .unwrap();
        m.validate("xwi.toml", dir.path()).unwrap();

        m.install.icon = Some("assets/app.png".into());
        std::fs::write(dir.path().join("assets/app.png"), [0u8; 8]).unwrap();
        let err = m.validate("xwi.toml", dir.path()).unwrap_err().to_string();
        assert!(err.contains("must be a `.ico` file"), "{err}");

        m.install.icon = Some("assets/app.ico".into());
        std::fs::write(
            dir.path().join("assets/app.ico"),
            vec![0u8; (MAX_ICON_BYTES + 1) as usize],
        )
        .unwrap();
        let err = m.validate("xwi.toml", dir.path()).unwrap_err().to_string();
        assert!(err.contains("limit"), "{err}");

        std::fs::write(dir.path().join("assets/app.ico"), [1u8, 2, 3, 4, 1, 0]).unwrap();
        let err = m.validate("xwi.toml", dir.path()).unwrap_err().to_string();
        assert!(err.contains("bad header"), "{err}");
    }

    #[test]
    fn arp_urls_are_optional_and_validated() {
        let mut m = parse_manifest(SAMPLE_TOML, "xwi.toml").unwrap();
        m.validate("xwi.toml", Path::new(".")).unwrap();
        m.app.url = "https://acme.example/studio".into();
        m.app.help_url = "http://help.acme.example/".into();
        m.validate("xwi.toml", Path::new(".")).unwrap();

        for bad in ["ftp://acme.example", "acme.example", "https://", "https://a\nb"] {
            m.app.url = bad.into();
            let err = m
                .validate("xwi.toml", Path::new("."))
                .unwrap_err()
                .to_string();
            assert!(err.contains("app.url"), "{bad}: {err}");
        }
        m.app.url = format!("https://acme.example/{}", "a".repeat(2048));
        let err = m
            .validate("xwi.toml", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(err.contains("app.url"), "{err}");
        assert!(err.contains("2048"), "{err}");

        m.app.url = "https://acme.example/".into();
        m.app.help_url = "https://help.example/".into();
        let encoded = toml::to_string(&m).unwrap();
        let reparsed = parse_manifest(&encoded, "xwi.toml").unwrap();
        assert_eq!(reparsed.app.url, "https://acme.example/");
        assert_eq!(reparsed.app.help_url, "https://help.example/");
    }

    #[test]
    fn more_than_sixteen_shortcuts_is_rejected() {
        let mut m = parse_manifest(SAMPLE_TOML, "xwi.toml").unwrap();
        let one = m.shortcuts[0].clone();
        m.shortcuts = vec![one; MAX_SHORTCUTS + 1];
        let err = m
            .validate("xwi.toml", Path::new("."))
            .unwrap_err()
            .to_string();
        assert!(err.contains("shortcuts"), "{err}");
        assert!(err.contains("at most 16"), "{err}");
    }
}
