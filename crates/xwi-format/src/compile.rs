//! Turns `xwi.toml` + theme + locales + a payload directory into a [`Plan`].
//!
//! File ids are positions in the archive index, which is the sorted path list
//! ([`Compiled::files`]). Compression, hashes, and block offsets are the
//! archive builder's job; the plan never stores them.

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::{FormatError, Result};
use crate::index::{ATTR_HIDDEN, ATTR_READONLY, ATTR_SYSTEM};
use crate::locale::{check_same_key_sets, load_locale};
use crate::manifest::{
    ArchiveModeName, ElementOverride, EnvScopeName, LocationName, Manifest, ScopeName,
    UiStyleName, normalize_relative, parse_manifest, parse_slice_size,
};
use crate::paths::{collision_key, validate_index_path};
use crate::plan::{
    Element, EnvScope, Meta, Op, OpKind, Plan, Scene, Scope, ShortcutLocation, SliceInfo, action, bind,
    element_kind, keys, layout, op_flags, scene_id, string_id, style, ui_style,
};

/// Name of the signed uninstaller inside the payload archive and the install
/// directory (`specs/build-and-sign.md`).
pub const UNINSTALLER_NAME: &str = "unins000.exe";

/// Everything loaded from `xwi.toml` and the files it references.
#[derive(Debug, Clone)]
pub struct LoadedProject {
    pub manifest_file: String,
    pub base_dir: PathBuf,
    pub manifest: Manifest,
    pub theme: crate::plan::Theme,
    /// Default locale first, remaining locales sorted by locale id.
    pub locales: Vec<crate::plan::LocaleTable>,
    pub slice_size: u64,
    /// Resolved UTF-8 license document (empty when `[license]` is not set).
    pub license_text: String,
    /// True when the theme file explicitly sets `[layout] window` (the drag
    /// style's 640x480 default only replaces the preset 900x560 default).
    pub theme_window_explicit: bool,
}

impl LoadedProject {
    pub fn default_locale(&self) -> &crate::plan::LocaleTable {
        &self.locales[0]
    }

    pub fn archive_mode(&self) -> ArchiveModeName {
        self.manifest.archive.mode
    }

    /// Path of the payload directory, resolved against the manifest directory.
    pub fn payload_dir(&self) -> PathBuf {
        self.base_dir.join(&self.manifest.install.payload)
    }

    /// Path of the icon file, if configured.
    pub fn icon_path(&self) -> Option<PathBuf> {
        self.manifest
            .install
            .icon
            .as_ref()
            .map(|icon| self.base_dir.join(icon))
    }
}

/// One planned file in `file_id` order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedEntry {
    pub path: String,
    pub file_id: u32,
    pub source: EntrySource,
    pub attrs: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntrySource {
    /// A file under the payload directory.
    Payload {
        abs_path: PathBuf,
        size: u64,
        hash: [u8; 32],
    },
    /// The separately signed uninstaller the builder supplies.
    Uninstaller,
}

/// Result of compiling: the plan plus the ordered file list its ops refer to.
#[derive(Debug, Clone)]
pub struct Compiled {
    pub plan: Plan,
    pub files: Vec<PlannedEntry>,
}

impl Compiled {
    /// Index entries in `file_id` order without block placement. The archive
    /// builder fills offsets and compressed sizes; hashes and sizes for
    /// payload files are already known.
    pub fn index_entries(&self) -> Vec<crate::index::IndexEntry> {
        self.files
            .iter()
            .map(|file| {
                let (size, hash) = match &file.source {
                    EntrySource::Payload { size, hash, .. } => (*size, *hash),
                    EntrySource::Uninstaller => (0, [0u8; 32]),
                };
                crate::index::IndexEntry {
                    path: file.path.clone(),
                    file_id: file.file_id,
                    size,
                    hash,
                    codec: crate::index::CODEC_ZSTD,
                    block_offset: 0,
                    compressed_size: 0,
                    attrs: file.attrs,
                }
            })
            .collect()
    }
}

fn manifest_io(path: &Path, error: std::io::Error) -> FormatError {
    FormatError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

/// Read, parse, and validate `xwi.toml` plus its theme and locale files.
/// All failures here are validation failures (exit code 2).
pub fn load_project(manifest_path: &Path) -> Result<LoadedProject> {
    let manifest_file = manifest_path.display().to_string();
    let text = std::fs::read_to_string(manifest_path).map_err(|e| {
        FormatError::Manifest(format!("{manifest_file}: cannot read manifest: {e}"))
    })?;
    let base_dir = manifest_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let manifest = parse_manifest(&text, &manifest_file)?;
    manifest.validate(&manifest_file, &base_dir)?;

    // Theme: parse once, remembering whether the author explicitly set
    // [layout] window (the drag 640x480 default must not override it).
    let theme_path = base_dir.join(&manifest.ui.theme);
    let theme_file = crate::theme::parse_theme(
        &std::fs::read_to_string(&theme_path).map_err(|e| FormatError::Io {
            path: theme_path.display().to_string(),
            message: e.to_string(),
        })?,
        &theme_path.display().to_string(),
    )?;
    let theme_window_explicit = theme_file
        .layout
        .as_ref()
        .and_then(|l| l.window.as_ref())
        .is_some();
    let theme = theme_file.resolve_in(
        &theme_path.display().to_string(),
        theme_path.parent().filter(|p| !p.as_os_str().is_empty()),
    )?;

    // Locales
    let locales_dir = base_dir.join(&manifest.ui.locales);
    let entries = std::fs::read_dir(&locales_dir).map_err(|e| {
        FormatError::Manifest(format!(
            "{}: ui.locales: cannot read `{}`: {e}",
            manifest_file,
            locales_dir.display()
        ))
    })?;
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| manifest_io(&locales_dir, e))?;
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            && path.is_file()
        {
            files.push(path);
        }
    }
    files.sort();
    if files.is_empty() {
        return Err(FormatError::Manifest(format!(
            "{}: ui.locales: no `*.toml` locale files in `{}`",
            manifest_file,
            locales_dir.display()
        )));
    }
    let mut tables = Vec::with_capacity(files.len());
    for path in &files {
        tables.push(load_locale(path)?);
    }
    let position = tables
        .iter()
        .position(|t| t.locale_id == manifest.ui.default_locale)
        .ok_or_else(|| {
            FormatError::Manifest(format!(
                "{manifest_file}: ui.default_locale: `{}` has no `{}.toml` in `{}` (found: {})",
                manifest.ui.default_locale,
                manifest.ui.default_locale,
                locales_dir.display(),
                tables
                    .iter()
                    .map(|t| t.locale_id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        })?;
    let default = tables.remove(position);
    tables.sort_by(|a, b| a.locale_id.as_bytes().cmp(b.locale_id.as_bytes()));
    check_same_key_sets(&default, &tables)?;
    let mut locales = Vec::with_capacity(tables.len() + 1);
    locales.push(default);
    locales.extend(tables);

    let slice_size = parse_slice_size(&manifest.archive.slice_size).expect("validated above");
    let license_text = resolve_license(&manifest_file, &base_dir, &manifest)?;

    Ok(LoadedProject {
        manifest_file,
        base_dir,
        manifest,
        theme,
        locales,
        slice_size,
        license_text,
        theme_window_explicit,
    })
}

/// Read the configured license document and normalize it to UTF-8 with `\n`
/// line endings. Validation already checked path safety, size and text shape.
fn resolve_license(
    manifest_file: &str,
    base_dir: &Path,
    manifest: &Manifest,
) -> Result<String> {
    let raw = if let Some(text) = &manifest.license.text {
        text.clone()
    } else if let Some(file) = &manifest.license.file {
        let bytes = std::fs::read(base_dir.join(file))
            .map_err(|e| manifest_io(&base_dir.join(file), e))?;
        String::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes).to_vec())
            .map_err(|e| {
                FormatError::Manifest(format!(
                    "{manifest_file}: license.file: `{}` is not valid UTF-8: {e}",
                    file
                ))
            })?
    } else {
        return Ok(String::new());
    };
    Ok(raw.replace("\r\n", "\n").replace('\r', "\n"))
}

/// A payload file found by [`scan_payload`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadFile {
    /// Index path (`/` separators), relative to the payload directory.
    pub path: String,
    pub abs_path: PathBuf,
    pub size: u64,
    pub hash: [u8; 32],
    pub attrs: u32,
}

/// Deterministic listing of a payload directory.
#[derive(Debug, Clone, Default)]
pub struct PayloadScan {
    /// Relative directories sorted by path bytes (parents sort before children).
    pub dirs: Vec<String>,
    /// Files sorted by path bytes; see [`sort_files`].
    pub files: Vec<PayloadFile>,
}

fn scan_io(path: &Path, error: std::io::Error) -> FormatError {
    FormatError::Io {
        path: path.display().to_string(),
        message: error.to_string(),
    }
}

fn hash_file(path: &Path) -> Result<(u64, [u8; 32])> {
    let mut file = File::open(path).map_err(|e| scan_io(path, e))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buf).map_err(|e| scan_io(path, e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
        size += read as u64;
    }
    Ok((size, *hasher.finalize().as_bytes()))
}

fn attrs_from_metadata(meta: &std::fs::Metadata) -> u32 {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let raw = meta.file_attributes();
        let mut attrs = 0;
        if raw & 0x2 != 0 {
            attrs |= ATTR_HIDDEN;
        }
        if raw & 0x4 != 0 {
            attrs |= ATTR_SYSTEM;
        }
        if raw & 0x1 != 0 {
            attrs |= ATTR_READONLY;
        }
        attrs
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        0
    }
}

/// Walk `dir` and list every file and subdirectory. Rejects unsafe names,
/// symbolic links / junctions, and case-insensitive collisions.
pub fn scan_payload(dir: &Path) -> Result<PayloadScan> {
    let root_meta = std::fs::symlink_metadata(dir)
        .map_err(|e| FormatError::Build(format!("payload directory `{}`: {e}", dir.display())))?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(FormatError::Build(format!(
            "payload `{}` is not a directory",
            dir.display()
        )));
    }

    let mut scan = PayloadScan::default();
    let mut stack: Vec<(PathBuf, String)> = vec![(dir.to_path_buf(), String::new())];
    while let Some((abs_dir, rel_dir)) = stack.pop() {
        let mut children: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&abs_dir).map_err(|e| scan_io(&abs_dir, e))? {
            let entry = entry.map_err(|e| scan_io(&abs_dir, e))?;
            children.push(entry.path());
        }
        children.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
        for child in children {
            let name = child
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| {
                    FormatError::Build(format!(
                        "payload entry `{}` has a name that is not valid Unicode",
                        child.display()
                    ))
                })?
                .to_string();
            let rel = if rel_dir.is_empty() {
                name
            } else {
                format!("{rel_dir}/{name}")
            };
            let meta = std::fs::symlink_metadata(&child).map_err(|e| scan_io(&child, e))?;
            if meta.file_type().is_symlink() {
                return Err(FormatError::Build(format!(
                    "payload contains a symbolic link or junction: `{rel}` (links are not followed or packaged)"
                )));
            }
            if meta.is_dir() {
                validate_index_path(&rel)?;
                scan.dirs.push(rel.clone());
                stack.push((child, rel));
            } else if meta.is_file() {
                validate_index_path(&rel)?;
                let (size, hash) = hash_file(&child)?;
                scan.files.push(PayloadFile {
                    path: rel,
                    abs_path: child,
                    size,
                    hash,
                    attrs: attrs_from_metadata(&meta),
                });
            } else {
                return Err(FormatError::Build(format!(
                    "payload contains an unsupported filesystem object: `{rel}`"
                )));
            }
        }
    }

    sort_files(&mut scan.files);
    scan.dirs.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    check_collisions(&scan)?;
    Ok(scan)
}

/// Sort payload files by path bytes (the archive index order).
pub fn sort_files(files: &mut [PayloadFile]) {
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
}

fn check_collisions(scan: &PayloadScan) -> Result<()> {
    let mut keys: HashSet<String> = HashSet::new();
    for file in &scan.files {
        if !keys.insert(collision_key(&file.path)) {
            return Err(FormatError::Build(format!(
                "payload has a case-insensitive path collision at `{}`",
                file.path
            )));
        }
    }
    for dir in &scan.dirs {
        let key = collision_key(dir);
        if !keys.insert(key) {
            return Err(FormatError::Build(format!(
                "payload path `{dir}` collides with another file or directory (case-insensitive)"
            )));
        }
    }
    Ok(())
}

fn element_from_override(spec: &ElementOverride, where_: &str) -> Result<Element> {
    let kind = match spec.kind.as_str() {
        "text" => element_kind::TEXT,
        "button" => element_kind::BUTTON,
        "checkbox" => element_kind::CHECKBOX,
        "progress" => element_kind::PROGRESS,
        "image" => element_kind::IMAGE,
        "link" => element_kind::LINK,
        "card" => element_kind::CARD,
        "spacer" => element_kind::SPACER,
        other => {
            return Err(FormatError::Build(format!(
                "{where_}: unknown element kind `{other}`"
            )));
        }
    };
    // Placement rules, mirrored from manifest validation for callers that
    // build a `LoadedProject` without going through `Manifest::validate`
    // (which rejects the same shapes at exit 2).
    let has_bind = matches!(spec.bind.as_deref(), Some(b) if b != "none");
    match kind {
        element_kind::BUTTON | element_kind::CHECKBOX | element_kind::LINK => {
            if spec.key.is_none() {
                return Err(FormatError::Build(format!(
                    "{where_}: a `{}` element requires a locale key",
                    spec.kind
                )));
            }
        }
        element_kind::TEXT => {
            if spec.key.is_none() && !has_bind {
                return Err(FormatError::Build(format!(
                    "{where_}: a `text` element requires a locale key or a binding"
                )));
            }
        }
        element_kind::PROGRESS => {
            if !has_bind {
                return Err(FormatError::Build(format!(
                    "{where_}: a `progress` element requires a binding"
                )));
            }
        }
        _ => {}
    }
    if has_bind && kind != element_kind::TEXT && kind != element_kind::PROGRESS {
        return Err(FormatError::Build(format!(
            "{where_}: a binding is only valid on `text` or `progress` elements"
        )));
    }
    if spec.action.is_some() && kind != element_kind::BUTTON {
        return Err(FormatError::Build(format!(
            "{where_}: `action` is only valid on a `button` element"
        )));
    }
    if spec.style.is_some() && kind != element_kind::TEXT {
        return Err(FormatError::Build(format!(
            "{where_}: `style` is only valid on a `text` element"
        )));
    }
    let mut element = Element::new(kind);
    if let Some(key) = &spec.key {
        if !keys::REQUIRED.contains(&key.as_str()) {
            return Err(FormatError::Build(format!(
                "{where_}: unknown locale key `{key}`"
            )));
        }
        element = element.with_text_id(string_id(key));
    }
    if let Some(bind_name) = &spec.bind {
        let bind_value = match bind_name.as_str() {
            "none" => bind::NONE,
            "progress" => bind::PROGRESS,
            "stage" => bind::STAGE,
            "percent" => bind::PERCENT,
            "failure" => bind::FAILURE,
            "install_dir" => bind::INSTALL_DIR,
            "license" => bind::LICENSE,
            other => {
                return Err(FormatError::Build(format!(
                    "{where_}: unknown bind `{other}`"
                )));
            }
        };
        element = element.with_bind(bind_value);
    }
    if let Some(style_name) = &spec.style {
        let style_value = match style_name.as_str() {
            "default" => style::DEFAULT,
            "eyebrow" => style::EYEBROW,
            "detail" => style::DETAIL,
            other => {
                return Err(FormatError::Build(format!(
                    "{where_}: unknown style `{other}`"
                )));
            }
        };
        element = element.with_style(style_value);
    }
    if let Some(action_name) = &spec.action {
        let action_value = match action_name.as_str() {
            "next" => action::NEXT,
            "back" => action::BACK,
            "install" => action::INSTALL,
            "cancel" => action::CANCEL,
            "close" => action::CLOSE,
            "retry" => action::RETRY,
            "browse" => action::BROWSE,
            other => {
                return Err(FormatError::Build(format!(
                    "{where_}: unknown action `{other}`"
                )));
            }
        };
        element = element.with_action(action_value);
    }
    Ok(element)
}

fn build_scenes(project: &LoadedProject) -> Result<Vec<Scene>> {
    let text = |key: &str| Element::text(key);
    let styled = |key: &str, value: u16| Element::text(key).with_style(value);
    let bound = |kind: u16, bind_value: u32| Element::new(kind).with_bind(bind_value);
    let button = |key: &str, act: u16| {
        Element::new(element_kind::BUTTON)
            .with_text_id(string_id(key))
            .with_action(act)
    };
    let checkbox = |key: &str| Element::new(element_kind::CHECKBOX).with_text_id(string_id(key));

    let mut defaults = vec![
        Scene {
            id: scene_id::WELCOME,
            layout: layout::SPLIT,
            elements: vec![
                styled(keys::WELCOME_STEP, style::EYEBROW),
                text(keys::WELCOME_TITLE),
                text(keys::WELCOME_BODY),
                styled(keys::WELCOME_DETAILS, style::DETAIL),
                button(keys::WELCOME_CONTINUE, action::NEXT),
                button(keys::WELCOME_CANCEL, action::CANCEL),
            ],
        },
        Scene {
            id: scene_id::OPTIONS,
            layout: layout::SPLIT,
            elements: vec![
                styled(keys::OPTIONS_STEP, style::EYEBROW),
                text(keys::OPTIONS_TITLE),
                text(keys::OPTIONS_BODY),
                bound(element_kind::TEXT, bind::INSTALL_DIR)
                    .with_text_id(string_id(keys::OPTIONS_DIR)),
                button(keys::OPTIONS_BROWSE, action::BROWSE),
                checkbox(keys::OPTIONS_LAUNCH),
                styled(keys::OPTIONS_BEFORE_INSTALL, style::DETAIL),
                button(keys::OPTIONS_BACK, action::BACK),
                button(keys::OPTIONS_CANCEL, action::CANCEL),
                button(keys::OPTIONS_INSTALL, action::INSTALL),
            ],
        },
        Scene {
            id: scene_id::PROGRESS,
            layout: layout::SPLIT,
            elements: vec![
                text(keys::PROGRESS_TITLE),
                bound(element_kind::PROGRESS, bind::PROGRESS),
                bound(element_kind::TEXT, bind::STAGE),
                bound(element_kind::TEXT, bind::PERCENT),
            ],
        },
        Scene {
            id: scene_id::FINISH,
            layout: layout::CENTERED,
            elements: vec![
                text(keys::FINISH_TITLE),
                text(keys::FINISH_BODY),
                checkbox(keys::FINISH_LAUNCH),
                button(keys::FINISH_CLOSE, action::CLOSE),
            ],
        },
        Scene {
            id: scene_id::FAILURE,
            layout: layout::CENTERED,
            elements: vec![
                text(keys::FAILURE_TITLE),
                bound(element_kind::TEXT, bind::FAILURE),
                text(keys::FAILURE_BODY),
                button(keys::FAILURE_RETRY, action::RETRY),
                button(keys::FAILURE_CLOSE, action::CLOSE),
            ],
        },
    ];

    // Scene 2 only exists when a license document is configured, so projects
    // without one keep the exact v2 plan layout and never show an empty page.
    if !project.license_text.is_empty() {
        defaults.insert(
            1,
            Scene {
                id: scene_id::LICENSE,
                layout: layout::SPLIT,
                elements: vec![
                    styled(keys::LICENSE_STEP, style::EYEBROW),
                    text(keys::LICENSE_TITLE),
                    text(keys::LICENSE_BODY),
                    bound(element_kind::TEXT, bind::LICENSE),
                    checkbox(keys::LICENSE_ACCEPT),
                    button(keys::OPTIONS_BACK, action::BACK),
                    button(keys::OPTIONS_CANCEL, action::CANCEL),
                    button(keys::LICENSE_CONTINUE, action::NEXT),
                ],
            },
        );
    }

    // Presentation style transforms the built-in scene set. Scene order in
    // the plan is the runtime's navigation order (`next_scene()`), so the
    // pkg flow is Welcome -> License -> Destination -> Customize -> Progress
    // and the drag flow is Drag -> License -> Progress.
    match project.manifest.ui.style {
        UiStyleName::Windows => {}
        UiStyleName::Pkg => {
            for scene in &mut defaults {
                if matches!(scene.id, scene_id::WELCOME | scene_id::LICENSE | scene_id::OPTIONS | scene_id::PROGRESS) {
                    scene.layout = layout::RAIL;
                }
                if scene.id == scene_id::OPTIONS {
                    // Destination page: pkg copy, and Continue (not Install)
                    // because Customize comes next.
                    // The "Nothing changes until you select Install now"
                    // detail belongs to the classic Options page; in pkg
                    // style the commit button is on Customize, not here.
                    scene.elements.retain(|el| {
                        el.props.text_id != Some(string_id(keys::OPTIONS_BEFORE_INSTALL))
                    });
                    for el in &mut scene.elements {
                        if el.props.text_id == Some(string_id(keys::OPTIONS_STEP)) {
                            el.props.text_id = Some(string_id(keys::PKG_DESTINATION));
                        } else if el.props.text_id == Some(string_id(keys::OPTIONS_TITLE)) {
                            el.props.text_id = Some(string_id(keys::PKG_DESTINATION_TITLE));
                        } else if el.props.text_id == Some(string_id(keys::OPTIONS_BODY)) {
                            el.props.text_id = Some(string_id(keys::PKG_DESTINATION_BODY));
                        }
                        if el.props.action == Some(action::INSTALL) {
                            el.props.action = Some(action::NEXT);
                            el.props.text_id = Some(string_id(keys::WELCOME_CONTINUE));
                        }
                    }
                }
            }
            let customize = Scene {
                id: scene_id::CUSTOMIZE,
                layout: layout::RAIL,
                elements: vec![
                    styled(keys::PKG_INSTALL_TYPE, style::EYEBROW),
                    text(keys::PKG_CUSTOMIZE_TITLE),
                    text(keys::PKG_CUSTOMIZE_BODY),
                    button(keys::OPTIONS_BACK, action::BACK),
                    button(keys::OPTIONS_CANCEL, action::CANCEL),
                    button(keys::OPTIONS_INSTALL, action::INSTALL),
                ],
            };
            let pos = defaults
                .iter()
                .position(|s| s.id == scene_id::OPTIONS)
                .unwrap_or(defaults.len());
            defaults.insert(pos + 1, customize);
        }
        UiStyleName::Drag => {
            let drag = Scene {
                id: scene_id::DRAG,
                layout: layout::CENTERED,
                elements: vec![
                    text(keys::DRAG_TITLE),
                    text(keys::DRAG_BODY),
                    bound(element_kind::TEXT, bind::INSTALL_DIR)
                        .with_text_id(string_id(keys::OPTIONS_DIR)),
                    button(keys::DRAG_INSTALL, action::INSTALL),
                    button(keys::OPTIONS_CANCEL, action::CANCEL),
                ],
            };
            defaults.retain(|s| s.id != scene_id::WELCOME && s.id != scene_id::OPTIONS);
            defaults.insert(0, drag);
        }
    }

    let mut seen_scenes: std::collections::HashMap<u16, &str> =
        std::collections::HashMap::new();
    for (id_text, override_) in &project.manifest.scenes {
        let where_ = format!("xwi.toml: scenes.{id_text}");
        let id: u16 = id_text
            .parse()
            .map_err(|_| FormatError::Build(format!("{where_}: scene id must be a number")))?;
        if let Some(previous) = seen_scenes.insert(id, id_text.as_str()) {
            return Err(FormatError::Build(format!(
                "{where_}: duplicate scene id {id} (already defined as scenes.{previous})"
            )));
        }
        let scene = defaults.iter_mut().find(|s| s.id == id).ok_or_else(|| {
            FormatError::Build(format!(
                "{where_}: unknown scene id for this ui style; built-in ids are 1, 3, 4, 5 and 8 (2 with [license], 10 in pkg style, 11 in drag style)"
            ))
        })?;
        if let Some(layout_name) = &override_.layout {
            scene.layout = match layout_name.as_str() {
                "centered" => layout::CENTERED,
                "hero-left" => layout::HERO_LEFT,
                "split" => layout::SPLIT,
                "compact" => layout::COMPACT,
                "rail" => layout::RAIL,
                other => {
                    return Err(FormatError::Build(format!(
                        "{where_}: unknown layout `{other}`"
                    )));
                }
            };
        }
        if !override_.elements.is_empty() {
            scene.elements = override_
                .elements
                .iter()
                .map(|e| element_from_override(e, &where_))
                .collect::<Result<Vec<_>>>()?;
        }
    }
    Ok(defaults)
}

/// Compile the plan from a loaded project and a scanned payload.
///
/// `include_uninstaller` adds the synthetic `unins000.exe` entry (real
/// builds always set it; `xwi dev` previews without it). `slices` is empty for
/// single mode.
/// Split a command line into program and arguments, unless explicit args were
/// supplied. Quoted executable paths are respected.
fn split_command(command_line: &str, explicit_args: &str) -> (String, String) {
    if !explicit_args.is_empty() {
        return (command_line.trim().to_string(), explicit_args.to_string());
    }
    let text = command_line.trim_start();
    if let Some(rest) = text.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return (rest[..end].to_string(), rest[end + 1..].trim().to_string());
        }
    }
    match text.find(char::is_whitespace) {
        Some(pos) => (text[..pos].to_string(), text[pos..].trim().to_string()),
        None => (text.to_string(), String::new()),
    }
}

pub fn compile(
    project: &LoadedProject,
    payload: &PayloadScan,
    include_uninstaller: bool,
    slices: Vec<SliceInfo>,
) -> Result<Compiled> {
    let manifest = &project.manifest;

    // The synthetic uninstaller path must not collide with the payload.
    for file in &payload.files {
        if collision_key(&file.path) == collision_key(UNINSTALLER_NAME) {
            return Err(FormatError::Build(format!(
                "payload contains `{}`, which is reserved for the uninstaller",
                file.path
            )));
        }
    }
    for dir in &payload.dirs {
        if collision_key(dir) == collision_key(UNINSTALLER_NAME) {
            return Err(FormatError::Build(format!(
                "payload directory `{dir}` collides with the reserved uninstaller name `{UNINSTALLER_NAME}`"
            )));
        }
    }

    // Ordered file list = archive index order.
    let mut files: Vec<PlannedEntry> = payload
        .files
        .iter()
        .map(|file| PlannedEntry {
            path: file.path.clone(),
            file_id: 0,
            source: EntrySource::Payload {
                abs_path: file.abs_path.clone(),
                size: file.size,
                hash: file.hash,
            },
            attrs: file.attrs,
        })
        .collect();
    if include_uninstaller {
        files.push(PlannedEntry {
            path: UNINSTALLER_NAME.to_string(),
            file_id: 0,
            source: EntrySource::Uninstaller,
            attrs: 0,
        });
    }
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    for (position, entry) in files.iter_mut().enumerate() {
        entry.file_id = u32::try_from(position)
            .map_err(|_| FormatError::Build("payload has too many files".into()))?;
    }

    // Ops: prereqs first, then dirs, files, shortcuts, associations and the
    // run-after-finish command. Prereqs run before any machine change.
    let mut ops: Vec<Op> = Vec::new();
    for prereq in &manifest.prerequisites {
        ops.push(Op::new(OpKind::Prereq {
            command_line: prereq.command.clone(),
            success_codes: if prereq.success_codes.is_empty() {
                vec![0]
            } else {
                prereq.success_codes.clone()
            },
            reboot_code: prereq.reboot_code.unwrap_or(0),
        }));
    }
    for dir in &payload.dirs {
        ops.push(Op::new(OpKind::CreateDir {
            path: dir.clone(),
            attrs: 0,
        }));
    }
    // [[components]]: map normalized payload paths to (option_id, default_on, label).
    // Every listed file must exist in the payload (the synthetic uninstaller
    // entry is not authorable as a component).
    let mut component_of: std::collections::HashMap<String, (u32, bool, String)> =
        std::collections::HashMap::new();
    // Components are interactive only in pkg style (the Customize scene is
    // the sole toggle UI). In windows/drag style default_off components can
    // never be opted into, so reject them at compile time instead of silently
    // dropping their files.
    let components_interactive = manifest.ui.style == UiStyleName::Pkg;
    let mut used_option_ids: std::collections::HashMap<u32, String> =
        std::collections::HashMap::new();
    for comp in &manifest.components {
        if !components_interactive && !comp.default_on {
            return Err(FormatError::Build(format!(
                "components[{}]: `default_on = false` requires `[ui] style = \"pkg\"` (no toggle UI exists in other styles)",
                comp.id
            )));
        }
        let option_id = string_id(&format!("component.option.{}", comp.id));
        if option_id == 0 {
            return Err(FormatError::Build(format!(
                "components[{}]: reserved option id 0; rename the component",
                comp.id
            )));
        }
        if let Some(prev) = used_option_ids.insert(option_id, comp.id.clone()) {
            return Err(FormatError::Build(format!(
                "components[{}]: option id collides with component `{}`; rename one of them",
                comp.id, prev
            )));
        }
        for f in &comp.files {
            let norm = normalize_relative(f).ok_or_else(|| {
                FormatError::Manifest(format!(
                    "components[{0}].files: `{f}` is not a safe relative path",
                    comp.id
                ))
            })?;
            if !payload
                .files
                .iter()
                .any(|p| crate::paths::collision_key(&p.path) == crate::paths::collision_key(&norm))
            {
                return Err(FormatError::Build(format!(
                    "components[{}].files: `{norm}` is not in the payload",
                    comp.id
                )));
            }
            component_of.insert(
                crate::paths::collision_key(&norm),
                (option_id, comp.default_on, comp.name.clone()),
            );
        }
    }
    for file in &files {
        let (option_id, option_label, mut flags) =
            match component_of.get(&crate::paths::collision_key(&file.path)) {
                Some((id, on, label)) => {
                    let mut f = op_flags::OVERWRITE;
                    if *on {
                        f |= op_flags::WRITEFILE_DEFAULT_ON;
                    }
                    (*id, label.clone(), f)
                }
                None => (0, String::new(), op_flags::OVERWRITE),
            };
        if option_id == 0 {
            flags = op_flags::OVERWRITE;
        }
        ops.push(Op::with_flags(
            flags,
            OpKind::WriteFile {
                file_id: file.file_id,
                path: file.path.clone(),
                attrs: file.attrs,
                option_id,
                option_label,
            },
        ));
    }
    for shortcut in &manifest.shortcuts {
        let location = match shortcut.location {
            LocationName::StartMenu => ShortcutLocation::StartMenu,
            LocationName::Desktop => ShortcutLocation::Desktop,
            LocationName::Startup => ShortcutLocation::Startup,
        };
        let target = normalize_relative(&shortcut.target).ok_or_else(|| {
            FormatError::Manifest("shortcuts[].target: invalid relative path".into())
        })?;
        let option_id = if shortcut.optional {
            string_id(&format!("shortcut.option.{location:?}.{}", shortcut.name))
        } else {
            0
        };
        let flags = if shortcut.optional && shortcut.default_on {
            op_flags::SHORTCUT_DEFAULT_ON
        } else {
            0
        };
        ops.push(Op::with_flags(
            flags,
            OpKind::Shortcut {
                location,
                name: shortcut.name.clone(),
                target,
                args: shortcut.args.clone(),
                aumid: shortcut.app_user_model_id.clone(),
                icon: shortcut.icon.clone(),
                option_id,
            },
        ));
    }

    for assoc in &manifest.associations {
        ops.push(Op::new(OpKind::Assoc {
            extension: assoc.extension.clone(),
            prog_id: assoc.prog_id.clone(),
            verbs: assoc
                .verbs
                .iter()
                .map(|(verb, command)| (verb.clone(), command.clone()))
                .collect(),
        }));
    }
    // Environment variables after files/shortcuts/associations so `${INSTALLDIR}`
    // points at an installed tree, and before `[run_after]`.
    for env in &manifest.environment {
        let scope = match env.scope {
            EnvScopeName::User => EnvScope::User,
            EnvScopeName::Machine => EnvScope::Machine,
        };
        let flags = if env.append_path {
            op_flags::APPEND_PATH
        } else {
            0
        };
        ops.push(Op::with_flags(
            flags,
            OpKind::EnvSet {
                scope,
                name: env.name.clone(),
                value: env.value.clone(),
            },
        ));
    }
    if !manifest.run_after.command.is_empty() {
        let (command, args) = split_command(&manifest.run_after.command, &manifest.run_after.args);
        let flags = if manifest.run_after.prompt {
            op_flags::PROMPT
        } else {
            0
        };
        ops.push(Op::with_flags(
            flags,
            OpKind::RunOnFinish { command, args },
        ));
    }

    let scope = match manifest.install.scope {
        ScopeName::PerUser => Scope::PerUser,
        ScopeName::Machine => Scope::Machine,
        ScopeName::Auto => Scope::Auto,
    };
    let mut flags = 0u32;
    if manifest.app.unsigned_warning {
        flags |= crate::plan::META_FLAG_UNSIGNED_WARNING;
    }
    if manifest.app.no_arp {
        flags |= crate::plan::META_FLAG_NO_ARP;
    }

    let launch = if manifest.install.launch.is_empty() {
        String::new()
    } else {
        normalize_relative(&manifest.install.launch)
            .ok_or_else(|| FormatError::Manifest("install.launch: invalid relative path".into()))?
    };

    // Drag style windows are DMG-sized: an explicit `[ui] drag_window` wins,
    // otherwise the preset-default 900x560 becomes the 640x480 runtime
    // minimum — unless the author set `[layout] window` in the theme.
    let mut theme = project.theme.clone();
    if manifest.ui.style == UiStyleName::Drag {
        if manifest.ui.drag_window.len() == 2 {
            theme.layout.window_width = manifest.ui.drag_window[0];
            theme.layout.window_height = manifest.ui.drag_window[1];
        } else if !project.theme_window_explicit
            && theme.layout.window_width == 900
            && theme.layout.window_height == 560
        {
            theme.layout.window_width = 640;
            theme.layout.window_height = 480;
        }
    }

    let plan = Plan {
        flags: 0,
        meta: Meta {
            app_id: manifest.app.id.clone(),
            name: manifest.app.name.clone(),
            version: manifest.app.version.clone(),
            publisher: manifest.app.publisher.clone(),
            scope,
            install_dir: manifest.install.dir.clone(),
            launch,
            icon_resource_id: manifest.install.icon_resource_id,
            flags,
            update_manifest: manifest.app.update_manifest.clone(),
            url: manifest.app.url.clone(),
            help_url: manifest.app.help_url.clone(),
            min_windows_build: manifest.preflight.min_windows_build.unwrap_or(0),
            license_text: project.license_text.clone(),
            ui_style: match manifest.ui.style {
                UiStyleName::Windows => ui_style::WINDOWS,
                UiStyleName::Pkg => ui_style::PKG,
                UiStyleName::Drag => ui_style::DRAG,
            },
            install_size: files.iter().try_fold(0u64, |acc, f| {
                let size = match &f.source {
                    EntrySource::Payload { size, .. } => *size,
                    EntrySource::Uninstaller => 0,
                };
                acc.checked_add(size).ok_or_else(|| {
                    FormatError::Build("install_size: payload total overflows u64".into())
                })
            })?,
        },
        ops,
        scenes: build_scenes(project)?,
        theme,
        locales: project.locales.clone(),
        slices,
    };

    plan.validate()?;
    // The plan's file references must line up with the ordered file list.
    let index_entries = Compiled {
        plan: plan.clone(),
        files: files.clone(),
    }
    .index_entries();
    plan.validate_with_index(&index_entries)?;

    Ok(Compiled { plan, files })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::manifest::ArchiveModeName;

    fn write(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }

    fn make_project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(
            &root.join("theme.toml"),
            crate::theme::AURORA_TOML.as_bytes(),
        );
        let pairs = crate::locale::tests::en_pairs();
        let mut en = String::from("locale = \"en-US\"\n\n[strings]\n");
        for (key, value) in &pairs {
            en.push_str(&format!("\"{key}\" = \"{value}\"\n"));
        }
        write(&root.join("locales/en-US.toml"), en.as_bytes());

        // A second locale with German-ish values for the same keys.
        let mut de = String::from("locale = \"de-DE\"\n\n[strings]\n");
        for (key, value) in &pairs {
            de.push_str(&format!("\"{key}\" = \"DE {value}\"\n"));
        }
        write(&root.join("locales/de-DE.toml"), de.as_bytes());

        // Payload: nested files, an empty directory, a unicode name.
        write(&root.join("payload/AcmeStudio.exe"), b"exe-bytes");
        write(&root.join("payload/docs/readme.txt"), b"read me");
        write(&root.join("payload/docs/deep/notes.txt"), b"notes");
        std::fs::create_dir_all(root.join("payload/empty")).unwrap();
        write(&root.join("payload/bin/tool.dll"), b"dll");

        write(
            &root.join("xwi.toml"),
            crate::manifest::tests::SAMPLE_TOML
                .replace(
                    "target = \"AcmeStudio.exe\"",
                    "target = \"AcmeStudio.exe\"\nargs = \"--open\"",
                )
                .as_bytes(),
        );
        dir
    }

    pub(crate) fn test_project_and_payload() -> (tempfile::TempDir, LoadedProject, PayloadScan) {
        let dir = make_project();
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        (dir, project, payload)
    }

    #[test]
    fn loads_project_with_default_locale_first() {
        let dir = make_project();
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        assert_eq!(project.locales.len(), 2);
        assert_eq!(project.locales[0].locale_id, "en-US");
        assert_eq!(project.locales[1].locale_id, "de-DE");
        assert_eq!(project.manifest.app.name, "Acme Studio");
        assert_eq!(project.archive_mode(), ArchiveModeName::Auto);
        assert_eq!(project.slice_size, 2 * 1024 * 1024 * 1024);
        assert_eq!(
            project.default_locale().get_key("welcome.title"),
            Some("Welcome to {name}")
        );
    }

    #[test]
    fn scene_overrides_replace_layout_and_elements() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            "\n[scenes.\"1\"]\nlayout = \"centered\"\nelements = [\n  { kind = \"text\", key = \"welcome.title\" },\n  { kind = \"button\", key = \"welcome.cancel\", action = \"cancel\" },\n]\n",
        );
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let welcome = compiled
            .plan
            .scenes
            .iter()
            .find(|s| s.id == scene_id::WELCOME)
            .unwrap();
        assert_eq!(welcome.layout, layout::CENTERED);
        assert_eq!(welcome.elements.len(), 2);
        assert_eq!(welcome.elements[1].props.action, Some(action::CANCEL));
    }

    fn styled_project(style: &str, extra: &str) -> (tempfile::TempDir, LoadedProject, PayloadScan) {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text = text.replace("[ui]", &format!("[ui]\nstyle = \"{style}\""));
        text.push_str(extra);
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        (dir, project, payload)
    }

    #[test]
    fn pkg_style_builds_rail_flow_with_customize_and_component_ops() {
        let (_dir, project, payload) = styled_project(
            "pkg",
            "\n[[components]]\nid = \"extras\"\nname = \"Extras\"\nfiles = [\"docs/readme.txt\", \"docs/deep/notes.txt\"]\ndefault_on = false\n",
        );
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        assert_eq!(compiled.plan.meta.ui_style, ui_style::PKG);
        let ids: Vec<u16> = compiled.plan.scenes.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![1, 3, 10, 4, 5, 8]);
        let welcome = compiled.plan.scenes.iter().find(|s| s.id == 1).unwrap();
        assert_eq!(welcome.layout, layout::RAIL);
        let destination = compiled.plan.scenes.iter().find(|s| s.id == 3).unwrap();
        assert_eq!(destination.layout, layout::RAIL);
        assert!(destination
            .elements
            .iter()
            .any(|e| e.props.text_id == Some(string_id(keys::PKG_DESTINATION_TITLE))));
        assert!(!destination
            .elements
            .iter()
            .any(|e| e.props.action == Some(action::INSTALL)));
        // Component files carry the toggle id/label and, with
        // default_on = false, no WRITEFILE_DEFAULT_ON flag.
        let mut gated = 0;
        for op in &compiled.plan.ops {
            if let OpKind::WriteFile {
                path,
                option_id,
                option_label,
                ..
            } = &op.kind
            {
                if *option_id != 0 {
                    gated += 1;
                    assert_eq!(option_label, "Extras");
                    assert_eq!(op.flags & op_flags::WRITEFILE_DEFAULT_ON, 0);
                    assert_ne!(op.flags & op_flags::OVERWRITE, 0);
                } else {
                    assert!(option_label.is_empty(), "{path}");
                }
            }
        }
        assert_eq!(gated, 2);
    }

    #[test]
    fn drag_style_builds_drag_scene_first() {
        let (_dir, project, payload) = styled_project("drag", "");
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        assert_eq!(compiled.plan.meta.ui_style, ui_style::DRAG);
        let ids: Vec<u16> = compiled.plan.scenes.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![11, 4, 5, 8]);
        let drag = &compiled.plan.scenes[0];
        assert!(drag
            .elements
            .iter()
            .any(|e| e.props.action == Some(action::INSTALL)));
    }

    #[test]
    fn drag_style_defaults_to_dmg_window_unless_theme_sets_one() {
        // Preset default 900x560 -> 640x480 for drag.
        let (_dir, project, payload) = styled_project("drag", "");
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        assert_eq!(compiled.plan.theme.layout.window_width, 640);
        assert_eq!(compiled.plan.theme.layout.window_height, 480);

        // Explicit [ui] drag_window wins over the default.
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(
            &manifest,
            text.replace(
                "[ui]",
                "[ui]\nstyle = \"drag\"\ndrag_window = [800, 600]",
            ),
        )
        .unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        assert_eq!(compiled.plan.theme.layout.window_width, 800);
        assert_eq!(compiled.plan.theme.layout.window_height, 600);

        // An explicit theme [layout] window is preserved.
        let dir = make_project();
        std::fs::write(
            dir.path().join("theme.toml"),
            "preset = \"neutral\"\n[layout]\nwindow = [900, 560]\n",
        )
        .unwrap();
        let manifest = dir.path().join("xwi.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, text.replace("[ui]", "[ui]\nstyle = \"drag\"")).unwrap();
        let project = load_project(&manifest).unwrap();
        assert!(project.theme_window_explicit);
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        assert_eq!(compiled.plan.theme.layout.window_width, 900);
        assert_eq!(compiled.plan.theme.layout.window_height, 560);
    }

    #[test]
    fn style_scoped_validation_rejects_invalid_drag_and_component_combos() {
        // drag_window is drag-style only.
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, text.replace("[ui]", "[ui]\ndrag_window = [700, 500]")).unwrap();
        let err = load_project(&manifest).unwrap_err();
        assert!(err.to_string().contains("drag_window"), "{err}");

        // Scene 1/3 overrides are rejected up front in drag style.
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(
            &manifest,
            text.replace("[ui]", "[ui]\nstyle = \"drag\"")
                + "\n[scenes.\"1\"]\nlayout = \"centered\"\n",
        )
        .unwrap();
        let err = load_project(&manifest).unwrap_err();
        assert!(err.to_string().contains("drag style"), "{err}");

        // default_on = false components are unrecoverable outside pkg style.
        let (_dir, project, payload) = styled_project(
            "drag",
            "\n[[components]]\nid = \"extras\"\nname = \"Extras\"\nfiles = [\"docs/readme.txt\"]\ndefault_on = false\n",
        );
        let err = compile(&project, &payload, true, Vec::new()).unwrap_err();
        assert!(err.to_string().contains("pkg"), "{err}");
    }

    #[test]
    fn pkg_destination_omits_install_now_detail() {
        let (_dir, project, payload) = styled_project("pkg", "");
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let destination = compiled.plan.scenes.iter().find(|s| s.id == 3).unwrap();
        assert!(!destination.elements.iter().any(|e| {
            e.props.text_id == Some(string_id(keys::OPTIONS_BEFORE_INSTALL))
        }));
    }

    #[test]
    fn component_file_missing_from_payload_is_a_build_error() {
        let (_dir, project, payload) = styled_project(
            "pkg",
            "\n[[components]]\nid = \"extras\"\nname = \"Extras\"\nfiles = [\"nope.txt\"]\n",
        );
        let err = compile(&project, &payload, true, Vec::new()).unwrap_err();
        assert!(err.to_string().contains("not in the payload"), "{err}");
    }

    #[test]
    fn scene_overrides_reject_unknown_kinds_and_keys() {
        for (snippet, needle) in [
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"widget\" }]\n",
                "scenes.1.elements[0].kind",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"text\", key = \"nope.key\" }]\n",
                "not a required locale key",
            ),
            (
                "\n[scenes.\"01\"]\nelements = [{ kind = \"text\", key = \"welcome.title\" }]\n",
                "plain decimal number",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"button\", action = \"cancel\" }]\n",
                "requires a locale key",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"button\", key = \"welcome.cancel\", action = \"explode\" }]\n",
                "not a known action",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"text\", key = \"welcome.title\", bind = \"warp\" }]\n",
                "not a known binding",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"text\", key = \"welcome.title\", style = \"fancy\" }]\n",
                "is not `default`, `eyebrow` or `detail`",
            ),
            (
                "\n[scenes.\"1\"]\nlayout = \"diagonal\"\n",
                "is not `centered`",
            ),
            ("\n[scenes.\"9\"]\nlayout = \"split\"\n", "unknown scene id"),
            ("\n[scenes.\"2\"]\nlayout = \"split\"\n", "scene 2 requires [license]"),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"text\" }]\n",
                "requires a locale key or a binding",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"link\" }]\n",
                "a `link` element requires a locale key",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"progress\" }]\n",
                "a `progress` element requires a binding",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"button\", key = \"welcome.cancel\", bind = \"stage\" }]\n",
                "binding is only valid on `text` or `progress`",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"text\", key = \"welcome.title\", action = \"cancel\" }]\n",
                "`action` is only valid on a `button` element",
            ),
            (
                "\n[scenes.\"1\"]\nelements = [{ kind = \"button\", key = \"welcome.cancel\", style = \"eyebrow\" }]\n",
                "`style` is only valid on a `text` element",
            ),
        ] {
            let dir = make_project();
            let manifest = dir.path().join("xwi.toml");
            let mut text = std::fs::read_to_string(&manifest).unwrap();
            text.push_str(snippet);
            std::fs::write(&manifest, text).unwrap();
            // Validation (exit 2), not the builder (exit 3), rejects it.
            let err = load_project(&manifest).unwrap_err();
            assert!(
                matches!(err, crate::FormatError::Manifest(_)),
                "{snippet}: {err}"
            );
            let text = err.to_string();
            assert!(text.contains(needle), "{snippet}: {text}");
        }
    }

    #[test]
    fn scene_override_accepts_license_binding_on_text() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            "\n[scenes.\"1\"]\nelements = [{ kind = \"text\", bind = \"license\" }]\n",
        );
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let welcome = compiled
            .plan
            .scenes
            .iter()
            .find(|s| s.id == scene_id::WELCOME)
            .unwrap();
        assert_eq!(welcome.elements[0].props.bind, Some(bind::LICENSE));
    }

    #[test]
    fn scan_lists_dirs_parents_first_and_files_sorted() {
        let dir = make_project();
        let scan = scan_payload(&dir.path().join("payload")).unwrap();
        assert_eq!(scan.dirs, vec!["bin", "docs", "docs/deep", "empty"]);
        let paths: Vec<&str> = scan.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "AcmeStudio.exe",
                "bin/tool.dll",
                "docs/deep/notes.txt",
                "docs/readme.txt"
            ]
        );
        let exe = &scan.files[0];
        assert_eq!(exe.size, 9);
        assert_eq!(exe.hash, *blake3::hash(b"exe-bytes").as_bytes());
    }

    #[test]
    fn compiles_plan_with_expected_ops_and_file_ids() {
        let dir = make_project();
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let plan = &compiled.plan;

        // File ids: sorted paths with unins000.exe inserted at its sorted place.
        let paths: Vec<&str> = compiled.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "AcmeStudio.exe",
                "bin/tool.dll",
                "docs/deep/notes.txt",
                "docs/readme.txt",
                "unins000.exe"
            ]
        );
        for (position, file) in compiled.files.iter().enumerate() {
            assert_eq!(file.file_id as usize, position);
        }
        assert_eq!(compiled.files[4].source, EntrySource::Uninstaller);

        // Ops: 4 dirs, 5 files, 1 shortcut.
        assert_eq!(plan.ops.len(), 10);
        let dirs: Vec<&str> = plan
            .ops
            .iter()
            .filter_map(|op| match &op.kind {
                OpKind::CreateDir { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(dirs, vec!["bin", "docs", "docs/deep", "empty"]);
        let writes: Vec<(u32, &str, u16)> = plan
            .ops
            .iter()
            .filter_map(|op| match &op.kind {
                OpKind::WriteFile { file_id, path, .. } => {
                    Some((*file_id, path.as_str(), op.flags))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            writes,
            vec![
                (0, "AcmeStudio.exe", op_flags::OVERWRITE),
                (1, "bin/tool.dll", op_flags::OVERWRITE),
                (2, "docs/deep/notes.txt", op_flags::OVERWRITE),
                (3, "docs/readme.txt", op_flags::OVERWRITE),
                (4, "unins000.exe", op_flags::OVERWRITE),
            ]
        );
        let shortcut = plan.ops.last().unwrap();
        assert_eq!(
            shortcut.kind,
            OpKind::Shortcut {
                location: ShortcutLocation::StartMenu,
                name: "Acme Studio".into(),
                target: "AcmeStudio.exe".into(),
                args: "--open".into(),
                aumid: String::new(),
                icon: String::new(),
                option_id: 0,
            }
        );

        // Meta
        assert_eq!(plan.meta.app_id, "com.acme.studio");
        assert_eq!(plan.meta.version, "1.4.0");
        assert_eq!(plan.meta.scope, Scope::PerUser);
        assert_eq!(
            plan.meta.install_dir,
            "${LOCALAPPDATA}\\Programs\\Acme Studio"
        );
        assert_eq!(plan.meta.launch, "AcmeStudio.exe");
        assert_eq!(plan.meta.icon_resource_id, 1);
        assert_eq!(plan.meta.flags, 0);

        // Scenes: 1, 3, 4, 5, 8 in order, with the documented elements.
        let scene_ids: Vec<u16> = plan.scenes.iter().map(|s| s.id).collect();
        assert_eq!(scene_ids, vec![1, 3, 4, 5, 8]);
        assert_eq!(plan.scenes[0].elements.len(), 6);
        // welcome opens with a step eyebrow and never commits to an install.
        assert_eq!(
            plan.scenes[0].elements[0].props.style_id,
            Some(style::EYEBROW)
        );
        assert_eq!(plan.scenes[0].elements[4].props.action, Some(action::NEXT));
        assert_eq!(plan.scenes[1].elements.len(), 10);
        // options: browse sits right after the location field; cancel is a
        // footer button next to back and install.
        assert_eq!(
            plan.scenes[1].elements[4].props.action,
            Some(action::BROWSE)
        );
        assert_eq!(
            plan.scenes[1].elements[4].props.text_id,
            Some(string_id(keys::OPTIONS_BROWSE))
        );
        assert_eq!(
            plan.scenes[1].elements[6].props.style_id,
            Some(style::DETAIL)
        );
        assert_eq!(plan.scenes[1].elements[7].props.action, Some(action::BACK));
        assert_eq!(
            plan.scenes[1].elements[8].props.action,
            Some(action::CANCEL)
        );
        assert_eq!(
            plan.scenes[1].elements[9].props.action,
            Some(action::INSTALL)
        );
        assert_eq!(plan.scenes[2].elements.len(), 4);
        assert_eq!(plan.scenes[3].elements.len(), 4);
        assert_eq!(plan.scenes[4].elements.len(), 5);
        // options.dir is bound to the install dir.
        assert_eq!(
            plan.scenes[1].elements[3].props.bind,
            Some(bind::INSTALL_DIR)
        );
        assert_eq!(
            plan.scenes[1].elements[3].props.text_id,
            Some(string_id(keys::OPTIONS_DIR))
        );
        // progress percent text has a bind and no text.
        assert_eq!(plan.scenes[2].elements[3].props.bind, Some(bind::PERCENT));
        assert_eq!(plan.scenes[2].elements[3].props.text_id, None);

        // Round-trips through the binary encoding, and the index lines up.
        let bytes = plan.encode();
        let decoded = Plan::decode(&bytes).unwrap();
        assert!(decoded.warnings.is_empty());
        assert_eq!(&decoded.plan, plan);
        let entries = compiled.index_entries();
        decoded.plan.validate_with_index(&entries).unwrap();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0].hash, *blake3::hash(b"exe-bytes").as_bytes());
        assert_eq!(entries[0].size, 9);
    }

    #[test]
    fn dev_compile_without_uninstaller_renumbers() {
        let dir = make_project();
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, false, Vec::new()).unwrap();
        let paths: Vec<&str> = compiled.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "AcmeStudio.exe",
                "bin/tool.dll",
                "docs/deep/notes.txt",
                "docs/readme.txt"
            ]
        );
        assert_eq!(compiled.plan.ops.len(), 9);
    }

    #[test]
    fn payload_uninstaller_name_is_reserved() {
        let dir = make_project();
        write(&dir.path().join("payload/UNINS000.EXE"), b"evil");
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let err = compile(&project, &payload, true, Vec::new()).unwrap_err();
        assert!(
            err.to_string().contains("reserved for the uninstaller"),
            "{err}"
        );
    }

    #[test]
    fn scan_rejects_missing_directory() {
        let dir = make_project();
        // Missing payload directory is a build error.
        let err = scan_payload(&dir.path().join("nope")).unwrap_err();
        assert!(matches!(err, FormatError::Build(_)), "{err}");
        // A file instead of a directory is also a build error.
        let err = scan_payload(&dir.path().join("xwi.toml")).unwrap_err();
        assert!(matches!(err, FormatError::Build(_)), "{err}");
        // Unsafe names cannot be created literally on NTFS, so they are covered
        // by the path validator tests; scan applies it to every rel path.
        assert!(validate_index_path("docs/CON.txt").is_err());
    }

    #[test]
    fn missing_or_bad_references_are_manifest_errors() {
        let dir = make_project();
        // Missing default locale
        let toml = std::fs::read_to_string(dir.path().join("xwi.toml"))
            .unwrap()
            .replace("default_locale = \"en-US\"", "default_locale = \"fr-FR\"");
        std::fs::write(dir.path().join("xwi.toml"), toml).unwrap();
        let err = load_project(&dir.path().join("xwi.toml")).unwrap_err();
        assert!(matches!(err, FormatError::Manifest(_)), "{err}");
        assert!(err.to_string().contains("ui.default_locale"), "{err}");

        let dir = make_project();
        std::fs::remove_file(dir.path().join("theme.toml")).unwrap();
        let err = load_project(&dir.path().join("xwi.toml")).unwrap_err();
        assert!(matches!(err, FormatError::Io { .. }), "{err}");

        // Locale key sets must match: give the default locale an extra key.
        let dir = make_project();
        let en_path = dir.path().join("locales/en-US.toml");
        let mut en = std::fs::read_to_string(&en_path).unwrap();
        en.push_str("\"extra.note\" = \"only in the default locale\"\n");
        std::fs::write(&en_path, en).unwrap();
        let err = load_project(&dir.path().join("xwi.toml")).unwrap_err();
        assert!(err.to_string().contains("string set differs"), "{err}");

        // Removing a required key from a locale is reported by locale validation.
        let dir = make_project();
        let de_path = dir.path().join("locales/de-DE.toml");
        let de = std::fs::read_to_string(&de_path)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with("\"finish.close\""))
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&de_path, de).unwrap();
        let err = load_project(&dir.path().join("xwi.toml")).unwrap_err();
        assert!(err.to_string().contains("strings.finish.close"), "{err}");
    }

    #[test]
    fn slices_are_stored_in_the_plan() {
        let dir = make_project();
        let project = load_project(&dir.path().join("xwi.toml")).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let slices = vec![SliceInfo {
            name: "Setup-1.bin".into(),
            size: 1234,
            sha256: [7u8; 32],
        }];
        let compiled = compile(&project, &payload, true, slices.clone()).unwrap();
        assert_eq!(compiled.plan.slices, slices);
        let bytes = compiled.plan.encode();
        assert_eq!(Plan::decode(&bytes).unwrap().plan.slices, slices);
    }

    #[test]
    fn parity_lite_fields_compile_to_ops_and_meta() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            r#"
[preflight]
min_windows_build = 19045

[[prerequisites]]
command = "cmd /c exit 0"
success_codes = [0, 1]
reboot_code = 3010

[[associations]]
extension = "npad"
prog_id = "Acme.Npad"

[associations.verbs]
open = "\"${INSTALLDIR}\\AcmeStudio.exe\" \"%1\""

[run_after]
command = "\"${INSTALLDIR}\\tools\\setup.bat\" --first-run"
prompt = true
"#,
        );
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let plan = &compiled.plan;

        assert_eq!(plan.meta.min_windows_build, 19045);
        assert_eq!(
            plan.ops[0].kind,
            OpKind::Prereq {
                command_line: "cmd /c exit 0".into(),
                success_codes: vec![0, 1],
                reboot_code: 3010,
            }
        );
        assert_eq!(
            plan.ops
                .iter()
                .find_map(|op| match &op.kind {
                    OpKind::Assoc { .. } => Some(op.kind.clone()),
                    _ => None,
                })
                .unwrap(),
            OpKind::Assoc {
                extension: "npad".into(),
                prog_id: "Acme.Npad".into(),
                verbs: vec![("open".into(), "\"${INSTALLDIR}\\AcmeStudio.exe\" \"%1\"".into())],
            }
        );
        let last = plan.ops.last().unwrap();
        assert_eq!(last.flags, op_flags::PROMPT);
        assert_eq!(
            last.kind,
            OpKind::RunOnFinish {
                command: "${INSTALLDIR}\\tools\\setup.bat".into(),
                args: "--first-run".into(),
            }
        );
        let decoded = Plan::decode(&plan.encode()).unwrap().plan;
        assert_eq!(decoded.meta.min_windows_build, 19045);
        assert_eq!(decoded.ops, plan.ops);
    }

    #[test]
    fn parity_lite_validation_reports_key_paths() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            r#"
[preflight]
min_windows_build = 42

[[associations]]
extension = ".npad"
prog_id = "Acme.Npad"

[run_after]
prompt = true
"#,
        );
        std::fs::write(&manifest, text).unwrap();
        let err = load_project(&manifest).unwrap_err().to_string();
        assert!(err.contains("preflight.min_windows_build"), "{err}");
        assert!(err.contains("associations[0].extension"), "{err}");
        assert!(err.contains("run_after.command"), "{err}");
    }

    #[test]
    fn license_file_and_inline_text_compile_to_scene_and_meta() {
        for inline in [false, true] {
            let dir = make_project();
            let manifest = dir.path().join("xwi.toml");
            let mut text = std::fs::read_to_string(&manifest).unwrap();
            if inline {
                text.push_str("\n[license]\ntext = \"Terms\\r\\nof use\\n\"\n");
            } else {
                write(&dir.path().join("LICENSE.txt"), b"\xEF\xBB\xBFTerms\r\nof use\n");
                text.push_str("\n[license]\nfile = \"LICENSE.txt\"\n");
            }
            std::fs::write(&manifest, text).unwrap();
            let project = load_project(&manifest).unwrap();
            assert_eq!(project.license_text, "Terms\nof use\n");
            let payload = scan_payload(&project.payload_dir()).unwrap();
            let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
            assert_eq!(compiled.plan.meta.license_text, "Terms\nof use\n");
            let scenes: Vec<u16> = compiled.plan.scenes.iter().map(|s| s.id).collect();
            assert_eq!(scenes, vec![1, 2, 3, 4, 5, 8]);
            let license = &compiled.plan.scenes[1];
            assert!(license
                .elements
                .iter()
                .any(|e| e.kind == element_kind::TEXT && e.props.bind == Some(bind::LICENSE)));
            assert!(license
                .elements
                .iter()
                .any(|e| e.kind == element_kind::CHECKBOX
                    && e.props.text_id == Some(string_id(keys::LICENSE_ACCEPT))));
            let decoded = Plan::decode(&compiled.plan.encode()).unwrap().plan;
            assert_eq!(decoded.meta.license_text, "Terms\nof use\n");
            assert_eq!(decoded.scenes, compiled.plan.scenes);
        }
    }

    #[test]
    fn optional_shortcuts_emit_option_id_and_default_flag() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            r#"
[[shortcuts]]
location = "desktop"
name = "Acme Desktop"
target = "AcmeStudio.exe"
optional = true

[[shortcuts]]
location = "start-menu"
name = "Acme Start"
target = "AcmeStudio.exe"
optional = true
default_on = false
"#,
        );
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let shorts: Vec<_> = compiled
            .plan
            .ops
            .iter()
            .filter(|op| matches!(op.kind, OpKind::Shortcut { .. }))
            .collect();
        assert_eq!(shorts.len(), 3);
        assert_eq!(shorts[1].flags, op_flags::SHORTCUT_DEFAULT_ON);
        assert_eq!(shorts[2].flags, 0);
        let id1 = match &shorts[1].kind {
            OpKind::Shortcut { option_id, .. } => *option_id,
            _ => unreachable!(),
        };
        let id2 = match &shorts[2].kind {
            OpKind::Shortcut { option_id, .. } => *option_id,
            _ => unreachable!(),
        };
        assert_ne!(id1, 0);
        assert_ne!(id2, 0);
        assert_ne!(id1, id2);
        let decoded = Plan::decode(&compiled.plan.encode()).unwrap().plan;
        assert_eq!(decoded.ops, compiled.plan.ops);
    }

    #[test]
    fn environment_entries_compile_to_op8() {
        let dir = make_project();
        let manifest = dir.path().join("xwi.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            r#"
[[environment]]
name = "ACME_HOME"
value = "${INSTALLDIR}"

[[environment]]
name = "PATH"
value = "${INSTALLDIR}\\bin"
scope = "machine"
append_path = true
"#,
        );
        std::fs::write(&manifest, text).unwrap();
        let project = load_project(&manifest).unwrap();
        let payload = scan_payload(&project.payload_dir()).unwrap();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let env_ops: Vec<_> = compiled
            .plan
            .ops
            .iter()
            .filter(|op| matches!(op.kind, OpKind::EnvSet { .. }))
            .collect();
        assert_eq!(env_ops.len(), 2);
        assert_eq!(env_ops[0].flags, 0);
        assert_eq!(
            env_ops[0].kind,
            OpKind::EnvSet {
                scope: EnvScope::User,
                name: "ACME_HOME".into(),
                value: "${INSTALLDIR}".into(),
            }
        );
        assert_eq!(env_ops[1].flags, op_flags::APPEND_PATH);
        assert_eq!(
            env_ops[1].kind,
            OpKind::EnvSet {
                scope: EnvScope::Machine,
                name: "PATH".into(),
                value: "${INSTALLDIR}\\bin".into(),
            }
        );
        let decoded = Plan::decode(&compiled.plan.encode()).unwrap().plan;
        assert_eq!(decoded.ops, compiled.plan.ops);
    }

    #[test]
    fn environment_validation_reports_key_paths() {
        for (snippet, needle) in [
            (
                "\n[[environment]]\nname = \"1BAD\"\nvalue = \"x\"\n",
                "environment[0].name",
            ),
            (
                "\n[[environment]]\nname = \"ACME\"\nvalue = \"\"\n",
                "environment[0].value",
            ),
            (
                "\n[[environment]]\nname = \"ACME\"\nvalue = \"x\"\nappend_path = true\n",
                "environment[0].append_path",
            ),
        ] {
            let dir = make_project();
            let manifest = dir.path().join("xwi.toml");
            let mut text = std::fs::read_to_string(&manifest).unwrap();
            text.push_str(snippet);
            std::fs::write(&manifest, text).unwrap();
            let err = load_project(&manifest).unwrap_err().to_string();
            assert!(err.contains(needle), "{snippet}: {err}");
        }
    }

    #[test]
    fn license_validation_reports_key_paths() {
        for (snippet, needle) in [
            ("\n[license]\nfile = \"LICENSE.txt\"\ntext = \"Terms\"\n", "license"),
            ("\n[license]\nfile = \"../LICENSE.txt\"\n", "license.file"),
            ("\n[license]\nfile = \"missing.txt\"\n", "license.file"),
            ("\n[license]\ntext = \"\"\n", "license.text"),
            ("\n[license]\ntext = \"Terms\\u0001\"\n", "license.text"),
            ("\n[scenes.\"2\"]\nlayout = \"split\"\n", "scene 2 requires [license]"),
        ] {
            let dir = make_project();
            let manifest = dir.path().join("xwi.toml");
            let mut text = std::fs::read_to_string(&manifest).unwrap();
            text.push_str(snippet);
            std::fs::write(&manifest, text).unwrap();
            let err = load_project(&manifest).unwrap_err().to_string();
            assert!(err.contains(needle), "{snippet}: {err}");
        }
    }
}
