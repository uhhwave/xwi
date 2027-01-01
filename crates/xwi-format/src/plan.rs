//! The compiled plan (see `specs/plan-format.md`).
//!
//! [`Plan::encode`] writes the binary blob the C++ runtime interprets.
//! [`Plan::decode`] parses it back with the same bounds checks the runtime
//! must apply, which is what makes the golden fixtures meaningful.

use std::collections::HashSet;

use crate::error::{FormatError, Result};
use crate::index::IndexEntry;
use crate::paths::validate_index_path;
use crate::wire::{self, Reader, Tlv, put_bytes, put_str, put_tlv, put_tlv1};

pub const PLAN_MAGIC: &[u8; 8] = b"XWIPLAN\0";
pub const PLAN_VERSION: u16 = 2;
pub const HEADER_SIZE: usize = 44;

pub const SECTION_META: u16 = 1;
pub const SECTION_OPS: u16 = 2;
pub const SECTION_SCENES: u16 = 3;
pub const SECTION_THEME: u16 = 4;
pub const SECTION_LOCALES: u16 = 5;
pub const SECTION_SLICES: u16 = 6;
pub const SECTION_VERSION: u16 = 1;
pub const SECTION_COUNT: u16 = 6;

/// Meta flags.
pub const META_FLAG_UNSIGNED_WARNING: u32 = 1 << 0;
pub const META_FLAG_NO_ARP: u32 = 1 << 1;

/// Op flag bits (bit 0 is reused with a per-op meaning).
pub mod op_flags {
    pub const OVERWRITE: u16 = 1 << 0;
    pub const BACKUP: u16 = 1 << 1;
    pub const ALLOW_MISSING: u16 = 1 << 0;
    pub const DELETE_KEY: u16 = 1 << 0;
    pub const APPEND_PATH: u16 = 1 << 0;
    pub const PROMPT: u16 = 1 << 0;
    /// Shortcut: bit 1 = optional toggle starts checked.
    pub const SHORTCUT_DEFAULT_ON: u16 = 1 << 1;
    /// WriteFile: bit 2 = component toggle starts checked.
    pub const WRITEFILE_DEFAULT_ON: u16 = 1 << 2;
}

/// Built-in scene IDs.
pub mod scene_id {
    pub const WELCOME: u16 = 1;
    pub const LICENSE: u16 = 2;
    pub const OPTIONS: u16 = 3;
    pub const PROGRESS: u16 = 4;
    pub const FINISH: u16 = 5;
    pub const MAINTENANCE: u16 = 6;
    pub const UNINSTALL: u16 = 7;
    pub const FAILURE: u16 = 8;
    pub const UPDATE: u16 = 9;
    /// pkg style only: component selection ("Installation Type").
    pub const CUSTOMIZE: u16 = 10;
    /// drag style only: drag-the-icon install scene.
    pub const DRAG: u16 = 11;
}

/// Scene layouts.
pub mod layout {
    pub const CENTERED: u16 = 0;
    pub const HERO_LEFT: u16 = 1;
    pub const SPLIT: u16 = 2;
    pub const COMPACT: u16 = 3;
    /// Left step rail + content (macOS Installer.app style, `[ui] style = "pkg"`).
    pub const RAIL: u16 = 4;
}

/// Installer presentation style (`meta` tag 16, omitted when windows).
pub mod ui_style {
    pub const WINDOWS: u16 = 0;
    pub const PKG: u16 = 1;
    pub const DRAG: u16 = 2;
}

/// Text styles that give an element a role without new element kinds.
pub mod style {
    pub const DEFAULT: u16 = 0;
    /// Small step label above the title.
    pub const EYEBROW: u16 = 1;
    /// Concrete supporting detail below the body.
    pub const DETAIL: u16 = 2;
}

/// Element kinds.
pub mod element_kind {
    pub const TEXT: u16 = 1;
    pub const BUTTON: u16 = 2;
    pub const IMAGE: u16 = 3;
    pub const PROGRESS: u16 = 4;
    pub const OPTION_CARD: u16 = 5;
    pub const CHECKBOX: u16 = 6;
    pub const LINK: u16 = 7;
    pub const CARD: u16 = 8;
    pub const SPACER: u16 = 9;

    pub fn is_known(kind: u16) -> bool {
        (TEXT..=SPACER).contains(&kind)
    }

    pub fn name(kind: u16) -> &'static str {
        match kind {
            TEXT => "TEXT",
            BUTTON => "BUTTON",
            IMAGE => "IMAGE",
            PROGRESS => "PROGRESS",
            OPTION_CARD => "OPTION_CARD",
            CHECKBOX => "CHECKBOX",
            LINK => "LINK",
            CARD => "CARD",
            SPACER => "SPACER",
            _ => "UNKNOWN",
        }
    }
}

/// Button actions (element prop 6).
pub mod action {
    pub const NONE: u16 = 0;
    pub const NEXT: u16 = 1;
    pub const BACK: u16 = 2;
    pub const INSTALL: u16 = 3;
    pub const CANCEL: u16 = 4;
    pub const CLOSE: u16 = 5;
    pub const RETRY: u16 = 6;
    /// Opens the runtime folder picker for the install-directory field.
    pub const BROWSE: u16 = 7;
}

/// Dynamic bindings (element prop 2).
pub mod bind {
    pub const NONE: u32 = 0;
    pub const PROGRESS: u32 = 1;
    pub const STAGE: u32 = 2;
    pub const PERCENT: u32 = 3;
    pub const FAILURE: u32 = 4;
    pub const INSTALL_DIR: u32 = 5;
    /// Scrollable license text (optional plan meta tag 14).
    pub const LICENSE: u32 = 6;
}

/// String keys every locale must define (see `specs/manifest.md`).
pub mod keys {
    pub const WELCOME_TITLE: &str = "welcome.title";
    pub const WELCOME_BODY: &str = "welcome.body";
    pub const WELCOME_CANCEL: &str = "welcome.cancel";
    pub const OPTIONS_TITLE: &str = "options.title";
    pub const OPTIONS_BODY: &str = "options.body";
    pub const OPTIONS_DIR: &str = "options.dir";
    pub const OPTIONS_LAUNCH: &str = "options.launch";
    pub const OPTIONS_BROWSE: &str = "options.browse";
    /// Title of the runtime folder picker opened by `options.browse`.
    pub const OPTIONS_BROWSE_TITLE: &str = "options.browse_title";
    pub const OPTIONS_BACK: &str = "options.back";
    pub const OPTIONS_CANCEL: &str = "options.cancel";
    pub const OPTIONS_INSTALL: &str = "options.install";
    pub const PROGRESS_TITLE: &str = "progress.title";
    pub const PROGRESS_STAGE_PREPARING: &str = "progress.stage.preparing";
    pub const PROGRESS_STAGE_EXTRACTING: &str = "progress.stage.extracting";
    pub const PROGRESS_STAGE_FINISHING: &str = "progress.stage.finishing";
    pub const PROGRESS_STAGE_ROLLING_BACK: &str = "progress.stage.rolling_back";
    pub const PROGRESS_PERCENT: &str = "progress.percent";
    pub const FINISH_TITLE: &str = "finish.title";
    pub const FINISH_BODY: &str = "finish.body";
    pub const FINISH_LAUNCH: &str = "finish.launch";
    pub const FINISH_CLOSE: &str = "finish.close";
    pub const FAILURE_TITLE: &str = "failure.title";
    pub const FAILURE_BODY: &str = "failure.body";
    pub const FAILURE_RETRY: &str = "failure.retry";
    pub const FAILURE_CLOSE: &str = "failure.close";
    /// Plain-language scope cue shown in the header card.
    pub const SCOPE_PER_USER: &str = "scope.per_user";
    pub const SCOPE_MACHINE: &str = "scope.machine";
    /// "Version {0}" label; keeps the version prefix localizable.
    pub const COMMON_VERSION: &str = "common.version";
    /// Reassurance shown while the installer is busy.
    pub const PROGRESS_CANCEL_HINT: &str = "progress.cancel_hint";
    /// Welcome primary action: review options, do not install yet.
    pub const WELCOME_CONTINUE: &str = "welcome.continue";
    /// Step labels rendered as eyebrows above the title.
    pub const WELCOME_STEP: &str = "welcome.step";
    pub const OPTIONS_STEP: &str = "options.step";
    /// Concrete "what happens" lists rendered as detail text.
    pub const WELCOME_DETAILS: &str = "welcome.details";
    pub const OPTIONS_BEFORE_INSTALL: &str = "options.before_install";
    /// pkg style rail step labels and scene text.
    pub const PKG_INTRODUCTION: &str = "pkg.introduction";
    pub const PKG_LICENSE: &str = "pkg.license";
    pub const PKG_DESTINATION: &str = "pkg.destination";
    pub const PKG_INSTALL_TYPE: &str = "pkg.install_type";
    pub const PKG_INSTALL: &str = "pkg.install";
    pub const PKG_SUMMARY: &str = "pkg.summary";
    pub const PKG_DESTINATION_TITLE: &str = "pkg.destination.title";
    pub const PKG_DESTINATION_BODY: &str = "pkg.destination.body";
    pub const PKG_CUSTOMIZE_TITLE: &str = "pkg.customize.title";
    pub const PKG_CUSTOMIZE_BODY: &str = "pkg.customize.body";
    /// drag style scene text.
    pub const DRAG_TITLE: &str = "drag.title";
    pub const DRAG_BODY: &str = "drag.body";
    pub const DRAG_HINT: &str = "drag.hint";
    pub const DRAG_INSTALL: &str = "drag.install";
    /// Optional keys for the license screen (English fallbacks in the runtime).
    pub const LICENSE_STEP: &str = "license.step";
    pub const LICENSE_TITLE: &str = "license.title";
    pub const LICENSE_BODY: &str = "license.body";
    pub const LICENSE_ACCEPT: &str = "license.accept";
    pub const LICENSE_CONTINUE: &str = "license.continue";
    pub const LICENSE_REQUIRED: &str = "license.required";

    /// Every key required in every locale table.
    pub const REQUIRED: &[&str] = &[
        WELCOME_TITLE,
        WELCOME_BODY,
        WELCOME_CANCEL,
        OPTIONS_TITLE,
        OPTIONS_BODY,
        OPTIONS_DIR,
        OPTIONS_LAUNCH,
        OPTIONS_BROWSE,
        OPTIONS_BROWSE_TITLE,
        OPTIONS_BACK,
        OPTIONS_CANCEL,
        OPTIONS_INSTALL,
        PROGRESS_TITLE,
        PROGRESS_STAGE_PREPARING,
        PROGRESS_STAGE_EXTRACTING,
        PROGRESS_STAGE_FINISHING,
        PROGRESS_STAGE_ROLLING_BACK,
        PROGRESS_PERCENT,
        FINISH_TITLE,
        FINISH_BODY,
        FINISH_LAUNCH,
        FINISH_CLOSE,
        FAILURE_TITLE,
        FAILURE_BODY,
        FAILURE_RETRY,
        FAILURE_CLOSE,
        SCOPE_PER_USER,
        SCOPE_MACHINE,
        COMMON_VERSION,
        PROGRESS_CANCEL_HINT,
        WELCOME_CONTINUE,
        WELCOME_STEP,
        OPTIONS_STEP,
        WELCOME_DETAILS,
        OPTIONS_BEFORE_INSTALL,
        PKG_INTRODUCTION,
        PKG_LICENSE,
        PKG_DESTINATION,
        PKG_INSTALL_TYPE,
        PKG_INSTALL,
        PKG_SUMMARY,
        PKG_DESTINATION_TITLE,
        PKG_DESTINATION_BODY,
        PKG_CUSTOMIZE_TITLE,
        PKG_CUSTOMIZE_BODY,
        DRAG_TITLE,
        DRAG_BODY,
        DRAG_HINT,
        DRAG_INSTALL,
    ];

    /// Stage strings in execution order (index = stage slot).
    pub const STAGES: [&str; 4] = [
        PROGRESS_STAGE_PREPARING,
        PROGRESS_STAGE_EXTRACTING,
        PROGRESS_STAGE_FINISHING,
        PROGRESS_STAGE_ROLLING_BACK,
    ];
}

/// Deterministic string ID derived from a locale key:
/// `u32::from_le_bytes(BLAKE3("xwi.string:" || key)[0..4]) & 0x7FFF_FFFF`.
pub fn string_id(key: &str) -> u32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"xwi.string:");
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    let b = digest.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]]) & 0x7FFF_FFFF
}

macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident, $field:literal, { $($variant:ident = $value:expr),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub fn to_u16(self) -> u16 {
                match self { $(Self::$variant => $value),+ }
            }

            pub fn from_u16(value: u16) -> Result<Self> {
                match value { $($value => Ok(Self::$variant),)+ _ => Err(FormatError::InvalidValue {
                    field: $field,
                    value: value.to_string(),
                }) }
            }
        }
    };
}

wire_enum!(
    /// Install scope.
    Scope, "meta.scope", {
        PerUser = 0,
        Machine = 1,
        Auto = 2,
    }
);

wire_enum!(
    /// Registry root.
    Hive, "op.hive", {
        Hkcu = 0,
        Hklm = 1,
        Hkcr = 2,
        Hku = 3,
    }
);

wire_enum!(
    /// Registry value type.
    RegType, "op.reg_type", {
        Sz = 0,
        ExpandSz = 1,
        Dword = 2,
        Qword = 3,
        Binary = 4,
        MultiSz = 5,
    }
);

wire_enum!(
    /// Shortcut location.
    ShortcutLocation, "op.shortcut.location", {
        Desktop = 0,
        StartMenu = 1,
        Startup = 2,
    }
);

wire_enum!(
    /// Environment variable scope.
    EnvScope, "op.env.scope", {
        User = 0,
        Machine = 1,
    }
);

wire_enum!(
    /// Motion curve. EaseOut..Linear are accepted for scene/entrance and
    /// progress timing; Spring selects the damped-spring progress model.
    Curve, "theme.motion.curve", {
        EaseOut = 0,
        Spring = 1,
        EaseIn = 2,
        EaseInOut = 3,
        Linear = 4,
    }
);

wire_enum!(
    /// Window backdrop material.
    Backdrop, "theme.chrome.backdrop", {
        Solid = 0,
        Gradient = 1,
        Mica = 2,
        Acrylic = 3,
    }
);

wire_enum!(
    /// Window corner style.
    Corner, "theme.chrome.corner", {
        Square = 0,
        Round = 1,
    }
);

// ---------------------------------------------------------------------------
// Meta
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meta {
    pub app_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub scope: Scope,
    pub install_dir: String,
    pub launch: String,
    pub icon_resource_id: u16,
    pub flags: u32,
    pub update_manifest: String,
    /// Optional product URL (`meta` tag 11, omitted when empty).
    pub url: String,
    /// Optional support URL (`meta` tag 12, omitted when empty).
    pub help_url: String,
    /// Optional minimum Windows build number (`meta` tag 13, omitted when 0).
    pub min_windows_build: u32,
    /// Optional UTF-8 license document (`meta` tag 14, omitted when empty).
    pub license_text: String,
    /// Total uncompressed payload size in bytes (`meta` tag 15, omitted when 0).
    pub install_size: u64,
    /// Presentation style (`meta` tag 16, omitted when 0/windows).
    pub ui_style: u16,
}

// ---------------------------------------------------------------------------
// Ops
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Op {
    pub flags: u16,
    pub kind: OpKind,
}

impl Op {
    pub fn new(kind: OpKind) -> Self {
        Self { flags: 0, kind }
    }

    pub fn with_flags(flags: u16, kind: OpKind) -> Self {
        Self { flags, kind }
    }

    pub fn code(&self) -> u16 {
        self.kind.code()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpKind {
    CreateDir {
        path: String,
        attrs: u32,
    },
    WriteFile {
        file_id: u32,
        path: String,
        attrs: u32,
        /// Non-zero when the file belongs to an optional component
        /// (`[[components]]`); tag 4, omitted when 0.
        option_id: u32,
        /// Component display name for its toggle (tag 5, omitted when empty).
        option_label: String,
    },
    DeleteFile {
        path: String,
    },
    RegSet {
        hive: Hive,
        key: String,
        value_name: String,
        reg_type: RegType,
        data: Vec<u8>,
    },
    RegDelete {
        hive: Hive,
        key: String,
        value_name: String,
    },
    Shortcut {
        location: ShortcutLocation,
        name: String,
        target: String,
        args: String,
        aumid: String,
        icon: String,
        /// Non-zero when the shortcut is controlled by an Options checkbox.
        option_id: u32,
    },
    Assoc {
        extension: String,
        prog_id: String,
        verbs: Vec<(String, String)>,
    },
    EnvSet {
        scope: EnvScope,
        name: String,
        value: String,
    },
    Prereq {
        command_line: String,
        success_codes: Vec<u32>,
        reboot_code: u32,
    },
    RunOnFinish {
        command: String,
        args: String,
    },
}

impl OpKind {
    pub fn code(&self) -> u16 {
        match self {
            Self::CreateDir { .. } => 1,
            Self::WriteFile { .. } => 2,
            Self::DeleteFile { .. } => 3,
            Self::RegSet { .. } => 4,
            Self::RegDelete { .. } => 5,
            Self::Shortcut { .. } => 6,
            Self::Assoc { .. } => 7,
            Self::EnvSet { .. } => 8,
            Self::Prereq { .. } => 9,
            Self::RunOnFinish { .. } => 10,
        }
    }

    pub fn name(code: u16) -> &'static str {
        match code {
            1 => "CREATE_DIR",
            2 => "WRITE_FILE",
            3 => "DELETE_FILE",
            4 => "REG_SET",
            5 => "REG_DELETE",
            6 => "SHORTCUT",
            7 => "ASSOC",
            8 => "ENV_SET",
            9 => "PREREQ",
            10 => "RUN_ON_FINISH",
            11 => "SERVICE",
            12 => "TASK",
            _ => "UNKNOWN",
        }
    }
}

// ---------------------------------------------------------------------------
// Scenes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    pub id: u16,
    pub layout: u16,
    pub elements: Vec<Element>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub kind: u16,
    pub flags: u16,
    pub props: ElementProps,
}

impl Element {
    pub fn new(kind: u16) -> Self {
        Self {
            kind,
            flags: 0,
            props: ElementProps::default(),
        }
    }

    pub fn text(key: &str) -> Self {
        Self::new(element_kind::TEXT).with_text_id(string_id(key))
    }

    pub fn with_text_id(mut self, text_id: u32) -> Self {
        self.props.text_id = Some(text_id);
        self
    }

    pub fn with_bind(mut self, value: u32) -> Self {
        self.props.bind = Some(value);
        self
    }

    pub fn with_action(mut self, value: u16) -> Self {
        self.props.action = Some(value);
        self
    }

    pub fn with_style(mut self, value: u16) -> Self {
        self.props.style_id = Some(value);
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ElementProps {
    pub text_id: Option<u32>,
    pub bind: Option<u32>,
    pub style_id: Option<u16>,
    pub icon_id: Option<u16>,
    pub flags: Option<u32>,
    pub action: Option<u16>,
}

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    /// All-zero accent means "use the OS accent color".
    pub const SYSTEM_ACCENT: Rgba = Rgba([0, 0, 0, 0]);

    pub fn is_system_accent(self) -> bool {
        self.0 == [0, 0, 0, 0]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Base palette. The runtime uses this when no variant is selected.
    pub colors: Colors,
    pub radii: Radii,
    pub spacing: Spacing,
    pub typography: Typography,
    pub motion: Motion,
    pub chrome: Chrome,
    pub assets: Assets,
    /// Optional branding images (raw encoded bytes) and hero opacity.
    pub branding: Branding,
    /// Explicit light/dark palette overrides. Absent means "reuse base colors".
    pub light: Option<Colors>,
    pub dark: Option<Colors>,
    pub type_sizes: TypeSizes,
    pub layout: Layout,
    pub components: Components,
    /// Drag-install feel (tag 40; defaults when the tag is absent).
    pub drag: DragFeel,
    /// Design-system axes and readable progress pacing (tag 41; omitted when default).
    pub design: Design,
}

/// Orthogonal design axes and readable progress pacing (theme tag 41).
/// All zero/None values mean "use the runtime's default design", so the
/// v2/v2.1 byte layout of existing themes stays unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Design {
    /// 0 scene default, 1 editorial, 2 floating-card, 3 band, 4 luna-rail,
    /// 5 aqua-sheet, 6 candy-shell.
    pub composition: u16,
    /// 0 auto, 1 flat, 2 mica, 3 paper, 4 frosted, 5 ink, 6 soft-card,
    /// 7 aqua, 8 luna, 9 candy, 10 chrome, 11 cyber, 12 sticker.
    pub material: u16,
    /// 0 system-ui, 1 editorial-serif, 2 mono, 3 condensed, 4 humanist.
    pub type_voice: u16,
    /// Minimum total visible install/uninstall time in ms; None = default 1400, Some(0) = off.
    pub min_install_ms: Option<u16>,
    /// Minimum visible time per progress stage in ms; None = default 300, Some(0) = off.
    pub min_stage_ms: Option<u16>,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            composition: 0,
            material: 0,
            type_voice: 0,
            min_install_ms: None,
            min_stage_ms: None,
        }
    }
}

impl Design {
    pub const WIRE_LEN: usize = 10;
    pub const PACING_UNSET: u16 = 0xFFFF;
    pub const DEFAULT_MIN_INSTALL_MS: u16 = 1400;
    pub const DEFAULT_MIN_STAGE_MS: u16 = 300;
    pub const MAX_PACING_MS: u16 = 10_000;

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn word(&self) -> u16 {
        self.min_install_ms.unwrap_or(Self::PACING_UNSET)
    }

    fn stage_word(&self) -> u16 {
        self.min_stage_ms.unwrap_or(Self::PACING_UNSET)
    }

    pub fn to_wire(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(Self::WIRE_LEN);
        for v in [
            self.composition,
            self.material,
            self.type_voice,
            self.word(),
            self.stage_word(),
        ] {
            out.extend_from_slice(&u16_payload(v));
        }
        out
    }

    pub fn from_wire(p: &[u8]) -> Result<Self> {
        if p.len() != Self::WIRE_LEN {
            return Err(FormatError::FieldSize {
                field: "theme.design",
                expected: Self::WIRE_LEN,
                actual: p.len(),
            });
        }
        let at = |i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
        let bad = |field: &'static str, value: u16| FormatError::InvalidValue {
            field,
            value: value.to_string(),
        };
        let composition = at(0);
        let material = at(1);
        let type_voice = at(2);
        let install_word = at(3);
        let stage_word = at(4);
        if composition > 6 {
            return Err(bad("theme.design.composition", composition));
        }
        if material > 12 {
            return Err(bad("theme.design.material", material));
        }
        if type_voice > 4 {
            return Err(bad("theme.design.type_voice", type_voice));
        }
        let pacing = |field: &'static str, word: u16| -> Result<Option<u16>> {
            if word == Self::PACING_UNSET {
                Ok(None)
            } else if word <= Self::MAX_PACING_MS {
                Ok(Some(word))
            } else {
                Err(bad(field, word))
            }
        };
        Ok(Self {
            composition,
            material,
            type_voice,
            min_install_ms: pacing("theme.design.min_install_ms", install_word)?,
            min_stage_ms: pacing("theme.design.min_stage_ms", stage_word)?,
        })
    }
}

/// Absolute text sizes in DIP. Replaces the hard-coded sizes in `ui.cpp`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeSizes {
    pub title: f32,
    pub heading: f32,
    pub body: f32,
    pub caption: f32,
    pub button: f32,
    pub percent: f32,
    pub logo: f32,
}

/// Authorable chrome decisions. The runtime no longer guesses these from scene IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub density: u16,        // 0 compact, 1 cozy, 2 relaxed
    pub progress_style: u16, // 0 ring, 1 bar
    pub show_brand: bool,
    pub show_medallion: bool,
    pub show_scope: bool,
    pub show_publisher: bool,
    pub button_align: u16, // 0 trailing, 1 centered
    pub window_width: u16,
    pub window_height: u16,
}

/// Component-level geometry, all in DIP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Components {
    pub card_border: f32,
    pub control_border: f32,
    pub ring_stroke: f32,
    pub ring_radius: f32,
    pub button_height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface_alt: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub border: Rgba,
    pub success: Rgba,
    pub danger: Rgba,
    pub on_accent: Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radii {
    pub control: f32,
    pub card: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spacing {
    pub base: f32,
    pub scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Typography {
    /// Font family name; empty means the Windows system UI font.
    pub family: String,
    pub display_scale: f32,
    pub body_scale: f32,
    pub caption_scale: f32,
    pub weight_display: u16,
    pub weight_body: u16,
}
// f32 fields prevent deriving Eq; PartialEq is all that is needed.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub enter_ms: u16,
    pub exit_ms: u16,
    pub curve: Curve,
    pub spring_stiffness: f32,
    pub spring_damping: f32,
    /// Hover fade duration in ms (tag 36).
    pub hover_ms: u16,
    /// Press feedback duration in ms (tag 36).
    pub press_ms: u16,
    /// Per-item entrance stagger in ms; 0 disables staggering (tag 36).
    pub stagger_ms: u16,
    /// Progress easing duration for non-spring progress curves (tag 36).
    pub progress_ms: u16,
    /// Easing used for the progress value; Spring keeps the spring model (tag 36).
    pub progress_curve: Curve,
}

impl Motion {
    pub const DEFAULT_HOVER_MS: u16 = 110;
    pub const DEFAULT_PRESS_MS: u16 = 70;
    pub const DEFAULT_STAGGER_MS: u16 = 45;
    pub const DEFAULT_PROGRESS_MS: u16 = 420;
    pub const DEFAULT_PROGRESS_CURVE: Curve = Curve::Spring;

    pub fn has_extras(&self) -> bool {
        self.hover_ms != Self::DEFAULT_HOVER_MS
            || self.press_ms != Self::DEFAULT_PRESS_MS
            || self.stagger_ms != Self::DEFAULT_STAGGER_MS
            || self.progress_ms != Self::DEFAULT_PROGRESS_MS
            || self.progress_curve != Self::DEFAULT_PROGRESS_CURVE
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Branding {
    /// Raw encoded image bytes for the brand mark (PNG/JPEG/BMP/GIF).
    pub logo: Vec<u8>,
    /// Raw encoded image bytes for the hero backdrop (PNG/JPEG/BMP/GIF).
    pub hero: Vec<u8>,
    /// Hero backdrop opacity, 0..=1 (tag 39; default 0.35).
    pub hero_opacity: f32,
}

impl Default for Branding {
    fn default() -> Self {
        Self {
            logo: Vec::new(),
            hero: Vec::new(),
            hero_opacity: Self::DEFAULT_HERO_OPACITY,
        }
    }
}

impl Branding {
    pub const DEFAULT_HERO_OPACITY: f32 = 0.35;
    pub const MAX_LOGO_BYTES: usize = 1024 * 1024;
    pub const MAX_HERO_BYTES: usize = 4 * 1024 * 1024;
}

/// Drag-install scene feel (theme tag 40; emitted only when non-default, so
/// classic/pkg themes keep the exact v2/v2.1 byte layout).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragFeel {
    /// Icon edge in DIP; 0 follows theme `type.logo` (tag 40). Validated 0 or 48..=320.
    pub icon_size: u16,
    /// Stiffness of the velocity smoothing that feeds tilt while held (tag 40).
    /// Positional follow is direct 1:1; these tokens shape feel, not lag.
    pub follow_stiffness: f32,
    /// Damping of the velocity smoothing that feeds tilt while held (tag 40).
    pub follow_damping: f32,
    /// Extra scale while held, 0..=0.5 (tag 40).
    pub lift_scale: f32,
    /// Max lean from horizontal velocity, degrees 0..=30 (tag 40). Default 3: larger values visibly wobble at coarse frame steps.
    pub tilt_degrees: f32,
    /// Magnetism radius as a fraction of folder width, 0..=2 (tag 40).
    pub magnet_radius: f32,
    /// Magnet pull strength at the folder centre, 0..=1 (tag 40).
    pub magnet_strength: f32,
    /// Folder pulse amplitude while magnetised, 0..=0.5 (tag 40).
    pub pulse_amount: f32,
    /// Master idle/entrance multiplier, 0..=3 (tag 40); 0 is fully calm.
    pub motion_amount: f32,
    /// 0 curved, 1 straight, 2 dash-flow, 3 none (tag 40).
    pub arrow_style: u16,
    /// Show the large poster title (tag 40).
    pub show_title: bool,
}

impl Default for DragFeel {
    fn default() -> Self {
        Self {
            icon_size: 0,
            follow_stiffness: Self::DEFAULT_FOLLOW_STIFFNESS,
            follow_damping: Self::DEFAULT_FOLLOW_DAMPING,
            lift_scale: Self::DEFAULT_LIFT_SCALE,
            tilt_degrees: Self::DEFAULT_TILT_DEGREES,
            magnet_radius: Self::DEFAULT_MAGNET_RADIUS,
            magnet_strength: Self::DEFAULT_MAGNET_STRENGTH,
            pulse_amount: Self::DEFAULT_PULSE_AMOUNT,
            motion_amount: Self::DEFAULT_MOTION_AMOUNT,
            arrow_style: Self::DEFAULT_ARROW_STYLE,
            show_title: true,
        }
    }
}

impl DragFeel {
    pub const DEFAULT_ICON_SIZE: u16 = 0;
    pub const DEFAULT_FOLLOW_STIFFNESS: f32 = 1200.0;
    pub const DEFAULT_FOLLOW_DAMPING: f32 = 64.0;
    pub const DEFAULT_LIFT_SCALE: f32 = 0.07;
    pub const DEFAULT_TILT_DEGREES: f32 = 3.0;
    pub const DEFAULT_MAGNET_RADIUS: f32 = 0.62;
    pub const DEFAULT_MAGNET_STRENGTH: f32 = 0.55;
    pub const DEFAULT_PULSE_AMOUNT: f32 = 0.06;
    pub const DEFAULT_MOTION_AMOUNT: f32 = 1.0;
    pub const DEFAULT_ARROW_STYLE: u16 = 2;

    /// Fixed wire payload size: u16 icon, 8×f32 feel, u16 style, u8 title.
    pub const WIRE_LEN: usize = 37;

    pub fn has_extras(&self) -> bool {
        self.icon_size != Self::DEFAULT_ICON_SIZE
            || (self.follow_stiffness - Self::DEFAULT_FOLLOW_STIFFNESS).abs() > f32::EPSILON
            || (self.follow_damping - Self::DEFAULT_FOLLOW_DAMPING).abs() > f32::EPSILON
            || (self.lift_scale - Self::DEFAULT_LIFT_SCALE).abs() > f32::EPSILON
            || (self.tilt_degrees - Self::DEFAULT_TILT_DEGREES).abs() > f32::EPSILON
            || (self.magnet_radius - Self::DEFAULT_MAGNET_RADIUS).abs() > f32::EPSILON
            || (self.magnet_strength - Self::DEFAULT_MAGNET_STRENGTH).abs() > f32::EPSILON
            || (self.pulse_amount - Self::DEFAULT_PULSE_AMOUNT).abs() > f32::EPSILON
            || (self.motion_amount - Self::DEFAULT_MOTION_AMOUNT).abs() > f32::EPSILON
            || self.arrow_style != Self::DEFAULT_ARROW_STYLE
            || self.show_title != true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chrome {
    pub backdrop: Backdrop,
    pub corner: Corner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Assets {
    pub logo_file_id: u32,
    pub hero_file_id: u32,
    pub icon_set_id: u16,
}

// ---------------------------------------------------------------------------
// Locales
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocaleTable {
    pub locale_id: String,
    pub rtl: bool,
    /// `(string_id, text)`, strictly ascending by `string_id`.
    pub strings: Vec<(u32, String)>,
}

impl LocaleTable {
    pub fn get(&self, id: u32) -> Option<&str> {
        self.strings
            .binary_search_by_key(&id, |(key, _)| *key)
            .ok()
            .map(|index| self.strings[index].1.as_str())
    }

    pub fn get_key(&self, key: &str) -> Option<&str> {
        self.get(string_id(key))
    }

    /// Build a table from `(key, text)` pairs, sorted by derived ID.
    pub fn from_keys(locale_id: &str, rtl: bool, pairs: &[(&str, &str)]) -> Result<Self> {
        let mut seen = std::collections::HashMap::new();
        let mut strings = Vec::with_capacity(pairs.len());
        for (key, text) in pairs {
            let id = string_id(key);
            if let Some(previous) = seen.insert(id, *key) {
                if previous != *key {
                    return Err(FormatError::InvalidValue {
                        field: "locale.string_id",
                        value: format!("collision between keys `{previous}` and `{key}` (id {id})"),
                    });
                }
                return Err(FormatError::Duplicate {
                    what: "locale key",
                    value: (*key).to_string(),
                });
            }
            strings.push((id, (*text).to_string()));
        }
        strings.sort_by_key(|(id, _)| *id);
        Ok(Self {
            locale_id: locale_id.to_string(),
            rtl,
            strings,
        })
    }
}

// ---------------------------------------------------------------------------
// Plan
// ---------------------------------------------------------------------------

/// One sliced-mode data file next to `Setup.exe` (see `specs/archive.md`).
/// Empty `slices` means single mode (payload blocks live in the setup exe).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SliceInfo {
    pub name: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Header flags (reserved 0 in v1).
    pub flags: u16,
    pub meta: Meta,
    pub ops: Vec<Op>,
    pub scenes: Vec<Scene>,
    pub theme: Theme,
    pub locales: Vec<LocaleTable>,
    /// Sliced-mode files in numeric order (`Setup-1.bin`, ...). Empty in
    /// single mode.
    pub slices: Vec<SliceInfo>,
}

/// One file that an op writes, known before compression: the sorted index
/// path list in `file_id` order. The archive index (not the plan) is the
/// authority for hashes, compression, and block offsets.

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedPlan {
    pub plan: Plan,
    /// Skipped unknown/reserved ops and elements encountered while decoding.
    pub warnings: Vec<String>,
}

impl Plan {
    /// Cross-reference and field checks the runtime also performs.
    pub fn validate(&self) -> Result<()> {
        if self.meta.ui_style > ui_style::DRAG {
            return Err(FormatError::InvalidValue {
                field: "meta.ui_style",
                value: self.meta.ui_style.to_string(),
            });
        }
        if self.meta.app_id.is_empty() {
            return Err(FormatError::MissingField("meta.app_id"));
        }
        if self.meta.name.is_empty() {
            return Err(FormatError::MissingField("meta.name"));
        }
        if self.meta.install_dir.is_empty() {
            return Err(FormatError::MissingField("meta.install_dir"));
        }
        if !self.meta.launch.is_empty() {
            validate_index_path(&self.meta.launch)?;
        }

        for op in &self.ops {
            op.kind.validate()?;
        }

        if self.locales.is_empty() {
            return Err(FormatError::MissingField("locales"));
        }
        // Style tags and the scene set must agree. The runtime keys drag and
        // Customize behaviour off scene ids 11/10, so a mismatched plan would
        // silently lose its presentation flow.
        let has_scene = |id: u16| self.scenes.iter().any(|s| s.id == id);
        match self.meta.ui_style {
            ui_style::PKG => {
                if !has_scene(scene_id::CUSTOMIZE) || has_scene(scene_id::DRAG) {
                    return Err(FormatError::InvalidValue {
                        field: "meta.ui_style",
                        value: format!("{} (scenes must include 10 and exclude 11)", self.meta.ui_style),
                    });
                }
            }
            ui_style::DRAG => {
                if !has_scene(scene_id::DRAG) || has_scene(scene_id::CUSTOMIZE) ||
                    has_scene(scene_id::WELCOME) || has_scene(scene_id::OPTIONS)
                {
                    return Err(FormatError::InvalidValue {
                        field: "meta.ui_style",
                        value: format!("{} (scenes must include 11 and exclude 1, 3, 10)", self.meta.ui_style),
                    });
                }
            }
            _ => {
                if has_scene(scene_id::CUSTOMIZE) || has_scene(scene_id::DRAG) {
                    return Err(FormatError::InvalidValue {
                        field: "meta.ui_style",
                        value: format!("{} (scenes 10/11 require pkg/drag style)", self.meta.ui_style),
                    });
                }
            }
        }

        let mut locale_ids = HashSet::new();
        for table in &self.locales {
            if table.locale_id.is_empty() {
                return Err(FormatError::MissingField("locale.locale_id"));
            }
            if !locale_ids.insert(table.locale_id.as_str()) {
                return Err(FormatError::Duplicate {
                    what: "locale",
                    value: table.locale_id.clone(),
                });
            }
            table.validate()?;
        }

        let default_locale = &self.locales[0];
        let mut scene_ids = HashSet::new();
        for scene in &self.scenes {
            if scene.id == 0 {
                return Err(FormatError::InvalidValue {
                    field: "scene.id",
                    value: "0".to_string(),
                });
            }
            if !scene_ids.insert(scene.id) {
                return Err(FormatError::Duplicate {
                    what: "scene_id",
                    value: scene.id.to_string(),
                });
            }
            if scene.layout > layout::RAIL {
                return Err(FormatError::InvalidValue {
                    field: "scene.layout",
                    value: scene.layout.to_string(),
                });
            }
            for element in &scene.elements {
                if !element_kind::is_known(element.kind) {
                    return Err(FormatError::InvalidValue {
                        field: "element.kind",
                        value: element.kind.to_string(),
                    });
                }
                if let Some(text_id) = element.props.text_id {
                    // Optional scene keys fall back to English in the runtime so
                    // existing locale files stay valid when a license is added.
                    let optional = [
                        keys::LICENSE_STEP,
                        keys::LICENSE_TITLE,
                        keys::LICENSE_BODY,
                        keys::LICENSE_ACCEPT,
                        keys::LICENSE_CONTINUE,
                    ]
                    .iter()
                    .any(|key| string_id(key) == text_id);
                    if default_locale.get(text_id).is_none() && !optional {
                        return Err(FormatError::Unresolved {
                            what: "text_id",
                            value: format!(
                                "{text_id} in default locale {}",
                                default_locale.locale_id
                            ),
                        });
                    }
                }
            }
        }

        let mut slice_names = HashSet::new();
        for slice in &self.slices {
            validate_index_path(&slice.name)?;
            if slice.name.contains('/') {
                return Err(FormatError::InvalidPath {
                    path: slice.name.clone(),
                    reason: "slice name must be a bare file name",
                });
            }
            if !slice_names.insert(slice.name.as_str()) {
                return Err(FormatError::Duplicate {
                    what: "slice name",
                    value: slice.name.clone(),
                });
            }
        }
        self.theme.validate()?;
        Ok(())
    }

    /// Cross-check the plan against the payload archive index: a valid index,
    /// `file_id == position`, and every `WRITE_FILE` op naming an existing
    /// entry whose path matches the op. The runtime performs this after
    /// reading the index from the setup exe overlay or slice.
    pub fn validate_with_index(&self, index: &[IndexEntry]) -> Result<()> {
        crate::index::validate_index(index)?;
        for (position, entry) in index.iter().enumerate() {
            if entry.file_id as usize != position {
                return Err(FormatError::InvalidValue {
                    field: "index.file_id",
                    value: format!("{} (expected {position})", entry.file_id),
                });
            }
        }
        for op in &self.ops {
            if let OpKind::WriteFile { file_id, path, .. } = &op.kind {
                let Some(entry) = index.get(*file_id as usize) else {
                    return Err(FormatError::Unresolved {
                        what: "file_id",
                        value: format!("{file_id} (index has {} entries)", index.len()),
                    });
                };
                if entry.path != *path {
                    return Err(FormatError::InvalidValue {
                        field: "op.write_file.path",
                        value: format!(
                            "`{path}` does not match index entry {file_id} (`{}`)",
                            entry.path
                        ),
                    });
                }
            }
        }
        Ok(())
    }
}

impl OpKind {
    fn validate(&self) -> Result<()> {
        let check_path = |path: &str| -> Result<()> {
            if path.is_empty() {
                return Err(FormatError::InvalidValue {
                    field: "op.path",
                    value: "empty".to_string(),
                });
            }
            validate_index_path(path)
        };
        match self {
            OpKind::CreateDir { path, .. } => check_path(path),
            OpKind::WriteFile {
                path,
                option_id,
                option_label,
                ..
            } => {
                check_path(path)?;
                if *option_id != 0 && option_label.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.write_file.option_label",
                        value: "component files need a label".to_string(),
                    });
                }
                if *option_id == 0 && !option_label.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.write_file.option_label",
                        value: "label without option_id".to_string(),
                    });
                }
                if option_label
                    .chars()
                    .any(|c| (c as u32) < 0x20 || c == '\u{7F}')
                {
                    return Err(FormatError::InvalidValue {
                        field: "op.write_file.option_label",
                        value: "control characters".to_string(),
                    });
                }
                Ok(())
            }
            OpKind::DeleteFile { path } => check_path(path),
            OpKind::RegSet {
                key,
                reg_type,
                data,
                ..
            } => {
                if key.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.reg_set.key",
                        value: "empty".to_string(),
                    });
                }
                match reg_type {
                    RegType::Dword if data.len() != 4 => Err(FormatError::FieldSize {
                        field: "op.reg_set.data (REG_DWORD)",
                        expected: 4,
                        actual: data.len(),
                    }),
                    RegType::Qword if data.len() != 8 => Err(FormatError::FieldSize {
                        field: "op.reg_set.data (REG_QWORD)",
                        expected: 8,
                        actual: data.len(),
                    }),
                    RegType::Sz | RegType::ExpandSz | RegType::MultiSz => {
                        if data.len() % 2 != 0 {
                            return Err(FormatError::InvalidValue {
                                field: "op.reg_set.data (UTF-16LE)",
                                value: format!("odd byte length {}", data.len()),
                            });
                        }
                        Ok(())
                    }
                    _ => Ok(()),
                }
            }
            OpKind::RegDelete { key, .. } => {
                if key.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.reg_delete.key",
                        value: "empty".to_string(),
                    });
                }
                Ok(())
            }
            OpKind::Shortcut { name, target, .. } => {
                check_path(target)?;
                if name.is_empty() || name.contains(['/', '\\']) {
                    return Err(FormatError::InvalidValue {
                        field: "op.shortcut.name",
                        value: format!("`{name}`"),
                    });
                }
                Ok(())
            }
            OpKind::Assoc {
                extension, prog_id, ..
            } => {
                if extension.is_empty() || extension.contains(['.', '/', '\\']) {
                    return Err(FormatError::InvalidValue {
                        field: "op.assoc.extension",
                        value: format!("`{extension}`"),
                    });
                }
                if prog_id.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.assoc.prog_id",
                        value: "empty".to_string(),
                    });
                }
                Ok(())
            }
            OpKind::EnvSet { name, .. } => {
                if name.is_empty() || name.contains('=') {
                    return Err(FormatError::InvalidValue {
                        field: "op.env_set.name",
                        value: format!("`{name}`"),
                    });
                }
                Ok(())
            }
            OpKind::Prereq { command_line, .. } => {
                if command_line.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.prereq.command_line",
                        value: "empty".to_string(),
                    });
                }
                Ok(())
            }
            OpKind::RunOnFinish { command, .. } => {
                if command.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.run_on_finish.command",
                        value: "empty".to_string(),
                    });
                }
                Ok(())
            }
        }
    }
}

impl LocaleTable {
    fn validate(&self) -> Result<()> {
        let mut previous: Option<u32> = None;
        for (id, _) in &self.strings {
            if let Some(prev) = previous {
                if prev == *id {
                    return Err(FormatError::Duplicate {
                        what: "string_id",
                        value: format!("{id} in locale {}", self.locale_id),
                    });
                }
                if prev > *id {
                    return Err(FormatError::NotSorted {
                        what: "locale.strings",
                    });
                }
            }
            previous = Some(*id);
        }
        Ok(())
    }
}

/// True when the bytes start with a recognised PNG, JPEG, BMP or GIF header.
pub fn image_magic_ok(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"BM")
        || bytes.starts_with(b"GIF87a")
        || bytes.starts_with(b"GIF89a")
}

impl Theme {
    pub fn validate(&self) -> Result<()> {
        for (name, value) in [
            ("theme.radii.control", self.radii.control),
            ("theme.radii.card", self.radii.card),
            ("theme.spacing.base", self.spacing.base),
            ("theme.spacing.scale", self.spacing.scale),
            ("theme.type.display_scale", self.typography.display_scale),
            ("theme.type.body_scale", self.typography.body_scale),
            ("theme.type.caption_scale", self.typography.caption_scale),
            (
                "theme.motion.spring_stiffness",
                self.motion.spring_stiffness,
            ),
            ("theme.motion.spring_damping", self.motion.spring_damping),
            ("theme.type.title", self.type_sizes.title),
            ("theme.type.heading", self.type_sizes.heading),
            ("theme.type.body", self.type_sizes.body),
            ("theme.type.caption", self.type_sizes.caption),
            ("theme.type.button", self.type_sizes.button),
            ("theme.type.percent", self.type_sizes.percent),
            ("theme.type.logo", self.type_sizes.logo),
            ("theme.components.card_border", self.components.card_border),
            (
                "theme.components.control_border",
                self.components.control_border,
            ),
            ("theme.components.ring_stroke", self.components.ring_stroke),
            ("theme.components.ring_radius", self.components.ring_radius),
            (
                "theme.components.button_height",
                self.components.button_height,
            ),
        ] {
            if !value.is_finite() {
                return Err(FormatError::NonFinite(name));
            }
        }
        if self.typography.family.chars().count() > 128 {
            return Err(FormatError::InvalidValue {
                field: "theme.type.family",
                value: "longer than 128 characters".into(),
            });
        }
        for (field, weight) in [
            ("theme.type.weight_display", self.typography.weight_display),
            ("theme.type.weight_body", self.typography.weight_body),
        ] {
            if !(100..=999).contains(&weight) {
                return Err(FormatError::InvalidValue {
                    field,
                    value: weight.to_string(),
                });
            }
        }
        for (field, value) in [
            ("theme.layout.density", self.layout.density),
            ("theme.layout.progress_style", self.layout.progress_style),
            ("theme.layout.button_align", self.layout.button_align),
        ] {
            let max = if field == "theme.layout.density" {
                2
            } else {
                1
            };
            if value > max {
                return Err(FormatError::InvalidValue {
                    field,
                    value: value.to_string(),
                });
            }
        }
        if self.window_too_small() {
            return Err(FormatError::InvalidValue {
                field: "theme.layout.window",
                value: format!("{}x{}", self.layout.window_width, self.layout.window_height),
            });
        }
        for (field, value) in [
            ("theme.motion.hover_ms", self.motion.hover_ms),
            ("theme.motion.press_ms", self.motion.press_ms),
            ("theme.motion.stagger_ms", self.motion.stagger_ms),
            ("theme.motion.progress_ms", self.motion.progress_ms),
        ] {
            if value > 10_000 {
                return Err(FormatError::InvalidValue {
                    field,
                    value: value.to_string(),
                });
            }
        }
        if !self.branding.hero_opacity.is_finite()
            || !(0.0..=1.0).contains(&self.branding.hero_opacity)
        {
            return Err(FormatError::InvalidValue {
                field: "theme.branding.hero_opacity",
                value: self.branding.hero_opacity.to_string(),
            });
        }
        // Drag feel ranges mirror the TOML writer check so a hand-built or
        // corrupt plan cannot drive the chase spring/magnetism unbounded.
        let drag = &self.drag;
        if !(drag.icon_size == 0 || (48..=320).contains(&drag.icon_size)) {
            return Err(FormatError::InvalidValue {
                field: "theme.drag.icon_size",
                value: drag.icon_size.to_string(),
            });
        }
        for (field, value, lo, hi) in [
            ("theme.drag.follow_stiffness", drag.follow_stiffness, 1.0_f32, 4000.0_f32),
            ("theme.drag.follow_damping", drag.follow_damping, 0.0, 400.0),
            ("theme.drag.lift_scale", drag.lift_scale, 0.0, 0.5),
            ("theme.drag.tilt_degrees", drag.tilt_degrees, 0.0, 30.0),
            ("theme.drag.magnet_radius", drag.magnet_radius, 0.0, 2.0),
            ("theme.drag.magnet_strength", drag.magnet_strength, 0.0, 1.0),
            ("theme.drag.pulse_amount", drag.pulse_amount, 0.0, 0.5),
            ("theme.drag.motion_amount", drag.motion_amount, 0.0, 3.0),
        ] {
            if !value.is_finite() || value < lo || value > hi {
                return Err(FormatError::InvalidValue {
                    field,
                    value: value.to_string(),
                });
            }
        }
        if drag.arrow_style > 3 {
            return Err(FormatError::InvalidValue {
                field: "theme.drag.arrow_style",
                value: drag.arrow_style.to_string(),
            });
        }
        for (field, bytes, max) in [
            (
                "theme.branding.logo",
                &self.branding.logo,
                Branding::MAX_LOGO_BYTES,
            ),
            (
                "theme.branding.hero",
                &self.branding.hero,
                Branding::MAX_HERO_BYTES,
            ),
        ] {
            if bytes.is_empty() {
                continue;
            }
            if bytes.len() > max {
                return Err(FormatError::InvalidValue {
                    field,
                    value: format!("{} bytes (maximum {max})", bytes.len()),
                });
            }
            if !image_magic_ok(bytes) {
                return Err(FormatError::InvalidValue {
                    field,
                    value: "unsupported image format (use PNG, JPEG, BMP or GIF)".into(),
                });
            }
        }
        Ok(())
    }

    fn window_too_small(&self) -> bool {
        self.layout.window_width < 640
            || self.layout.window_width > 4096
            || self.layout.window_height < 480
            || self.layout.window_height > 4096
    }
}

// ---------------------------------------------------------------------------
// Encoding
// ---------------------------------------------------------------------------

fn u16_payload(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

fn u32_payload(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

fn f32_payload(value: f32) -> [u8; 4] {
    value.to_bits().to_le_bytes()
}

fn str_payload(value: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 4);
    put_str(&mut out, value);
    out
}

fn bytes_payload(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() + 4);
    put_bytes(&mut out, value);
    out
}

fn encode_meta(meta: &Meta) -> Vec<u8> {
    let mut out = Vec::new();
    put_tlv1(&mut out, 1, &str_payload(&meta.app_id));
    put_tlv1(&mut out, 2, &str_payload(&meta.name));
    put_tlv1(&mut out, 3, &str_payload(&meta.version));
    put_tlv1(&mut out, 4, &str_payload(&meta.publisher));
    put_tlv1(&mut out, 5, &u16_payload(meta.scope.to_u16()));
    put_tlv1(&mut out, 6, &str_payload(&meta.install_dir));
    put_tlv1(&mut out, 7, &str_payload(&meta.launch));
    put_tlv1(&mut out, 8, &u16_payload(meta.icon_resource_id));
    put_tlv1(&mut out, 9, &u32_payload(meta.flags));
    put_tlv1(&mut out, 10, &str_payload(&meta.update_manifest));
    if !meta.url.is_empty() {
        put_tlv1(&mut out, 11, &str_payload(&meta.url));
    }
    if !meta.help_url.is_empty() {
        put_tlv1(&mut out, 12, &str_payload(&meta.help_url));
    }
    if meta.min_windows_build != 0 {
        put_tlv1(&mut out, 13, &u32_payload(meta.min_windows_build));
    }
    if !meta.license_text.is_empty() {
        put_tlv1(&mut out, 14, &str_payload(&meta.license_text));
    }
    if meta.install_size != 0 {
        put_tlv1(&mut out, 15, &meta.install_size.to_le_bytes());
    }
    if meta.ui_style != 0 {
        put_tlv1(&mut out, 16, &u16_payload(meta.ui_style));
    }
    out
}

fn encode_op(kind: &OpKind, flags: u16) -> Vec<u8> {
    let mut fields = Vec::new();
    match kind {
        OpKind::CreateDir { path, attrs } => {
            put_tlv1(&mut fields, 1, &str_payload(path));
            put_tlv1(&mut fields, 2, &u32_payload(*attrs));
        }
        OpKind::WriteFile {
            file_id,
            path,
            attrs,
            option_id,
            option_label,
        } => {
            put_tlv1(&mut fields, 1, &u32_payload(*file_id));
            put_tlv1(&mut fields, 2, &str_payload(path));
            put_tlv1(&mut fields, 3, &u32_payload(*attrs));
            if *option_id != 0 {
                put_tlv1(&mut fields, 4, &u32_payload(*option_id));
                put_tlv1(&mut fields, 5, &str_payload(option_label));
            }
        }
        OpKind::DeleteFile { path } => {
            put_tlv1(&mut fields, 1, &str_payload(path));
        }
        OpKind::RegSet {
            hive,
            key,
            value_name,
            reg_type,
            data,
        } => {
            put_tlv1(&mut fields, 1, &u16_payload(hive.to_u16()));
            put_tlv1(&mut fields, 2, &str_payload(key));
            put_tlv1(&mut fields, 3, &str_payload(value_name));
            put_tlv1(&mut fields, 4, &u16_payload(reg_type.to_u16()));
            put_tlv1(&mut fields, 5, &bytes_payload(data));
        }
        OpKind::RegDelete {
            hive,
            key,
            value_name,
        } => {
            put_tlv1(&mut fields, 1, &u16_payload(hive.to_u16()));
            put_tlv1(&mut fields, 2, &str_payload(key));
            put_tlv1(&mut fields, 3, &str_payload(value_name));
        }
        OpKind::Shortcut {
            location,
            name,
            target,
            args,
            aumid,
            icon,
            option_id,
        } => {
            put_tlv1(&mut fields, 1, &u16_payload(location.to_u16()));
            put_tlv1(&mut fields, 2, &str_payload(name));
            put_tlv1(&mut fields, 3, &str_payload(target));
            put_tlv1(&mut fields, 4, &str_payload(args));
            put_tlv1(&mut fields, 5, &str_payload(aumid));
            put_tlv1(&mut fields, 6, &str_payload(icon));
            if *option_id != 0 {
                put_tlv1(&mut fields, 7, &u32_payload(*option_id));
            }
        }
        OpKind::Assoc {
            extension,
            prog_id,
            verbs,
        } => {
            put_tlv1(&mut fields, 1, &str_payload(extension));
            put_tlv1(&mut fields, 2, &str_payload(prog_id));
            for (verb, command) in verbs {
                put_tlv1(&mut fields, 3, &str_payload(&format!("{verb}={command}")));
            }
        }
        OpKind::EnvSet { scope, name, value } => {
            put_tlv1(&mut fields, 1, &u16_payload(scope.to_u16()));
            put_tlv1(&mut fields, 2, &str_payload(name));
            put_tlv1(&mut fields, 3, &str_payload(value));
        }
        OpKind::Prereq {
            command_line,
            success_codes,
            reboot_code,
        } => {
            put_tlv1(&mut fields, 1, &str_payload(command_line));
            for code in success_codes {
                put_tlv1(&mut fields, 2, &u32_payload(*code));
            }
            put_tlv1(&mut fields, 3, &u32_payload(*reboot_code));
        }
        OpKind::RunOnFinish { command, args } => {
            put_tlv1(&mut fields, 1, &str_payload(command));
            put_tlv1(&mut fields, 2, &str_payload(args));
        }
    }

    let mut out = Vec::with_capacity(fields.len() + 8);
    out.extend_from_slice(&kind.code().to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&u32_payload(fields.len() as u32));
    out.extend_from_slice(&fields);
    out
}

fn encode_ops(ops: &[Op]) -> Vec<u8> {
    let mut out = Vec::new();
    for op in ops {
        out.extend_from_slice(&encode_op(&op.kind, op.flags));
    }
    out
}

fn encode_element(element: &Element) -> Vec<u8> {
    let mut props = Vec::new();
    let p = &element.props;
    if let Some(v) = p.text_id {
        put_tlv1(&mut props, 1, &u32_payload(v));
    }
    if let Some(v) = p.bind {
        put_tlv1(&mut props, 2, &u32_payload(v));
    }
    if let Some(v) = p.style_id {
        put_tlv1(&mut props, 3, &u16_payload(v));
    }
    if let Some(v) = p.icon_id {
        put_tlv1(&mut props, 4, &u16_payload(v));
    }
    if let Some(v) = p.flags {
        put_tlv1(&mut props, 5, &u32_payload(v));
    }
    if let Some(v) = p.action {
        put_tlv1(&mut props, 6, &u16_payload(v));
    }
    let mut out = Vec::with_capacity(props.len() + 8);
    out.extend_from_slice(&element.kind.to_le_bytes());
    out.extend_from_slice(&element.flags.to_le_bytes());
    out.extend_from_slice(&u32_payload(props.len() as u32));
    out.extend_from_slice(&props);
    out
}

fn encode_scenes(scenes: &[Scene]) -> Vec<u8> {
    let mut out = Vec::new();
    for scene in scenes {
        let mut elements = Vec::new();
        for element in &scene.elements {
            elements.extend_from_slice(&encode_element(element));
        }
        out.extend_from_slice(&scene.id.to_le_bytes());
        out.extend_from_slice(&scene.layout.to_le_bytes());
        out.extend_from_slice(&u32_payload(elements.len() as u32));
        out.extend_from_slice(&elements);
    }
    out
}

fn encode_theme(theme: &Theme) -> Vec<u8> {
    fn color(out: &mut Vec<u8>, tag: u16, value: Rgba) {
        put_tlv1(out, tag, &value.0);
    }
    let mut out = Vec::new();
    let c = &theme.colors;
    color(&mut out, 1, c.bg);
    color(&mut out, 2, c.surface);
    color(&mut out, 3, c.surface_alt);
    color(&mut out, 4, c.text);
    color(&mut out, 5, c.muted);
    color(&mut out, 6, c.accent);
    color(&mut out, 7, c.border);
    color(&mut out, 8, c.success);
    color(&mut out, 9, c.danger);
    color(&mut out, 10, c.on_accent);
    put_tlv1(&mut out, 11, &f32_payload(theme.radii.control));
    put_tlv1(&mut out, 12, &f32_payload(theme.radii.card));
    put_tlv1(&mut out, 13, &f32_payload(theme.spacing.base));
    put_tlv1(&mut out, 14, &f32_payload(theme.spacing.scale));
    put_tlv1(&mut out, 15, &str_payload(&theme.typography.family));
    put_tlv1(&mut out, 16, &f32_payload(theme.typography.display_scale));
    put_tlv1(&mut out, 17, &f32_payload(theme.typography.body_scale));
    put_tlv1(&mut out, 18, &f32_payload(theme.typography.caption_scale));
    put_tlv1(&mut out, 19, &u16_payload(theme.typography.weight_display));
    put_tlv1(&mut out, 20, &u16_payload(theme.typography.weight_body));
    put_tlv1(&mut out, 21, &u16_payload(theme.motion.enter_ms));
    put_tlv1(&mut out, 22, &u16_payload(theme.motion.exit_ms));
    put_tlv1(&mut out, 23, &u16_payload(theme.motion.curve.to_u16()));
    put_tlv1(&mut out, 24, &f32_payload(theme.motion.spring_stiffness));
    put_tlv1(&mut out, 25, &f32_payload(theme.motion.spring_damping));
    put_tlv1(&mut out, 26, &u16_payload(theme.chrome.backdrop.to_u16()));
    put_tlv1(&mut out, 27, &u16_payload(theme.chrome.corner.to_u16()));
    put_tlv1(&mut out, 28, &u32_payload(theme.assets.logo_file_id));
    put_tlv1(&mut out, 29, &u32_payload(theme.assets.hero_file_id));
    put_tlv1(&mut out, 30, &u16_payload(theme.assets.icon_set_id));

    // v2 theme tokens. Tags 31/32 are optional variants; 33-35 are required.
    fn put_colors(out: &mut Vec<u8>, tag: u16, c: &Colors) {
        let mut p = Vec::with_capacity(40);
        for v in [
            c.bg,
            c.surface,
            c.surface_alt,
            c.text,
            c.muted,
            c.accent,
            c.border,
            c.success,
            c.danger,
            c.on_accent,
        ] {
            p.extend_from_slice(&v.0);
        }
        put_tlv1(out, tag, &p);
    }
    if let Some(c) = &theme.light {
        put_colors(&mut out, 31, c);
    }
    if let Some(c) = &theme.dark {
        put_colors(&mut out, 32, c);
    }
    let t = &theme.type_sizes;
    let mut sizes = Vec::with_capacity(28);
    for v in [
        t.title, t.heading, t.body, t.caption, t.button, t.percent, t.logo,
    ] {
        sizes.extend_from_slice(&f32_payload(v));
    }
    put_tlv1(&mut out, 33, &sizes);

    let l = &theme.layout;
    let mut layout = Vec::with_capacity(14);
    layout.extend_from_slice(&u16_payload(l.density));
    layout.extend_from_slice(&u16_payload(l.progress_style));
    layout.push(u8::from(l.show_brand));
    layout.push(u8::from(l.show_medallion));
    layout.push(u8::from(l.show_scope));
    layout.push(u8::from(l.show_publisher));
    layout.extend_from_slice(&u16_payload(l.button_align));
    layout.extend_from_slice(&u16_payload(l.window_width));
    layout.extend_from_slice(&u16_payload(l.window_height));
    put_tlv1(&mut out, 34, &layout);

    let c = &theme.components;
    let mut components = Vec::with_capacity(20);
    for v in [
        c.card_border,
        c.control_border,
        c.ring_stroke,
        c.ring_radius,
        c.button_height,
    ] {
        components.extend_from_slice(&f32_payload(v));
    }
    put_tlv1(&mut out, 35, &components);

    // Optional v2.1 tokens (tags 36-40). Emitted only when used/non-default so
    // themes without branding or motion extras keep the v2 byte layout.
    let m = &theme.motion;
    if m.has_extras() {
        let mut extras = Vec::with_capacity(10);
        for v in [
            m.hover_ms,
            m.press_ms,
            m.stagger_ms,
            m.progress_ms,
            m.progress_curve.to_u16(),
        ] {
            extras.extend_from_slice(&u16_payload(v));
        }
        put_tlv1(&mut out, 36, &extras);
    }
    if !theme.branding.logo.is_empty() {
        put_tlv1(&mut out, 37, &theme.branding.logo);
    }
    if !theme.branding.hero.is_empty() {
        put_tlv1(&mut out, 38, &theme.branding.hero);
    }
    if (theme.branding.hero_opacity - Branding::DEFAULT_HERO_OPACITY).abs() > f32::EPSILON {
        put_tlv1(&mut out, 39, &f32_payload(theme.branding.hero_opacity));
    }
    if theme.drag.has_extras() {
        let mut payload = Vec::with_capacity(DragFeel::WIRE_LEN);
        payload.extend_from_slice(&u16_payload(theme.drag.icon_size));
        for v in [
            theme.drag.follow_stiffness,
            theme.drag.follow_damping,
            theme.drag.lift_scale,
            theme.drag.tilt_degrees,
            theme.drag.magnet_radius,
            theme.drag.magnet_strength,
            theme.drag.pulse_amount,
            theme.drag.motion_amount,
        ] {
            payload.extend_from_slice(&f32_payload(v));
        }
        payload.extend_from_slice(&u16_payload(theme.drag.arrow_style));
        payload.push(u8::from(theme.drag.show_title));
        put_tlv1(&mut out, 40, &payload);
    }
    if !theme.design.is_default() {
        put_tlv1(&mut out, 41, &theme.design.to_wire());
    }
    out
}

fn encode_locales(locales: &[LocaleTable]) -> Vec<u8> {
    let mut out = Vec::new();
    for table in locales {
        let mut payload = Vec::new();
        put_str(&mut payload, &table.locale_id);
        payload.push(u8::from(table.rtl));
        payload.extend_from_slice(&u32_payload(table.strings.len() as u32));
        for (id, text) in &table.strings {
            payload.extend_from_slice(&u32_payload(*id));
            put_str(&mut payload, text);
        }
        put_tlv(&mut out, 1, 1, &payload);
    }
    out
}

fn encode_slices(slices: &[SliceInfo]) -> Vec<u8> {
    let mut out = Vec::new();
    for slice in slices {
        let mut payload = Vec::new();
        put_str(&mut payload, &slice.name);
        payload.extend_from_slice(&slice.size.to_le_bytes());
        payload.extend_from_slice(&slice.sha256);
        put_tlv1(&mut out, 1, &payload);
    }
    out
}

fn decode_slices(payload: &[u8]) -> Result<Vec<SliceInfo>> {
    let mut r = Reader::new(payload);
    let mut slices = Vec::new();
    while let Some(record) = r.tlv()? {
        if record.tag != 1 || record.version != 1 {
            continue;
        }
        let mut sr = Reader::new(record.payload);
        let name = sr.string()?.to_string();
        let size = sr.u64()?;
        let hash = sr.take(32)?;
        let mut sha256 = [0u8; 32];
        sha256.copy_from_slice(hash);
        if !sr.is_empty() {
            return Err(FormatError::TrailingBytes("slice"));
        }
        slices.push(SliceInfo { name, size, sha256 });
    }
    Ok(slices)
}

fn append_section(out: &mut Vec<u8>, tag: u16, payload: &[u8]) -> u32 {
    let offset = out.len() as u32;
    put_tlv(out, tag, SECTION_VERSION, payload);
    offset
}

impl Plan {
    /// Encode to the binary plan blob. Call [`Plan::validate`] first for
    /// untrusted input; this function is a pure serializer.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![0u8; HEADER_SIZE];

        let meta_offset = append_section(&mut out, SECTION_META, &encode_meta(&self.meta));
        let ops_offset = append_section(&mut out, SECTION_OPS, &encode_ops(&self.ops));
        let scenes_offset = append_section(&mut out, SECTION_SCENES, &encode_scenes(&self.scenes));
        let theme_offset = append_section(&mut out, SECTION_THEME, &encode_theme(&self.theme));
        let locales_offset =
            append_section(&mut out, SECTION_LOCALES, &encode_locales(&self.locales));

        let slices_offset = append_section(&mut out, SECTION_SLICES, &encode_slices(&self.slices));

        let blob_size = out.len() as u32;

        let header = &mut out[..HEADER_SIZE];
        header[0..8].copy_from_slice(PLAN_MAGIC);
        header[8..10].copy_from_slice(&PLAN_VERSION.to_le_bytes());
        header[10..12].copy_from_slice(&self.flags.to_le_bytes());
        header[12..14].copy_from_slice(&SECTION_COUNT.to_le_bytes());
        header[14..16].copy_from_slice(&0u16.to_le_bytes());
        header[16..20].copy_from_slice(&blob_size.to_le_bytes());
        header[20..24].copy_from_slice(&meta_offset.to_le_bytes());
        header[24..28].copy_from_slice(&ops_offset.to_le_bytes());
        header[28..32].copy_from_slice(&scenes_offset.to_le_bytes());
        header[32..36].copy_from_slice(&theme_offset.to_le_bytes());
        header[36..40].copy_from_slice(&locales_offset.to_le_bytes());
        header[40..44].copy_from_slice(&slices_offset.to_le_bytes());
        out
    }
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

fn value_bytes(payload: &[u8], field: &'static str) -> Result<Vec<u8>> {
    let mut r = Reader::new(payload);
    let data = r.bytes()?;
    if !r.is_empty() {
        return Err(FormatError::TrailingBytes(field));
    }
    Ok(data.to_vec())
}

fn distinct<'a>(fields: &[Tlv<'a>], tag: u16) -> Vec<&'a [u8]> {
    fields
        .iter()
        .filter(|t| t.tag == tag && t.version == 1)
        .map(|t| t.payload)
        .collect()
}

fn parse_op(op_code: u16, payload: &[u8]) -> Result<OpKind> {
    let fields = Reader::new(payload).tlvs()?;
    let kind = match op_code {
        1 => OpKind::CreateDir {
            path: wire::req_str(&fields, 1, "op.create_dir.path")?.to_string(),
            attrs: wire::req_u32(&fields, 2, "op.create_dir.attrs")?,
        },
        2 => OpKind::WriteFile {
            file_id: wire::req_u32(&fields, 1, "op.write_file.file_id")?,
            path: wire::req_str(&fields, 2, "op.write_file.path")?.to_string(),
            attrs: wire::req_u32(&fields, 3, "op.write_file.attrs")?,
            option_id: wire::field_u32(&fields, 4, "op.write_file.option_id")?.unwrap_or(0),
            option_label: wire::field_str(&fields, 5, "op.write_file.option_label")?
                .unwrap_or("")
                .to_string(),
        },
        3 => OpKind::DeleteFile {
            path: wire::req_str(&fields, 1, "op.delete_file.path")?.to_string(),
        },
        4 => OpKind::RegSet {
            hive: Hive::from_u16(wire::req_u16(&fields, 1, "op.reg_set.hive")?)?,
            key: wire::req_str(&fields, 2, "op.reg_set.key")?.to_string(),
            value_name: wire::req_str(&fields, 3, "op.reg_set.value_name")?.to_string(),
            reg_type: RegType::from_u16(wire::req_u16(&fields, 4, "op.reg_set.type")?)?,
            data: value_bytes(
                wire::require(&fields, 5, "op.reg_set.data")?,
                "op.reg_set.data",
            )?,
        },
        5 => OpKind::RegDelete {
            hive: Hive::from_u16(wire::req_u16(&fields, 1, "op.reg_delete.hive")?)?,
            key: wire::req_str(&fields, 2, "op.reg_delete.key")?.to_string(),
            value_name: wire::req_str(&fields, 3, "op.reg_delete.value_name")?.to_string(),
        },
        6 => OpKind::Shortcut {
            location: ShortcutLocation::from_u16(wire::req_u16(
                &fields,
                1,
                "op.shortcut.location",
            )?)?,
            name: wire::req_str(&fields, 2, "op.shortcut.name")?.to_string(),
            target: wire::req_str(&fields, 3, "op.shortcut.target")?.to_string(),
            args: wire::req_str(&fields, 4, "op.shortcut.args")?.to_string(),
            aumid: wire::req_str(&fields, 5, "op.shortcut.aumid")?.to_string(),
            icon: wire::req_str(&fields, 6, "op.shortcut.icon")?.to_string(),
            option_id: wire::field_u32(&fields, 7, "op.shortcut.option_id")?.unwrap_or(0),
        },
        7 => {
            let extension = wire::req_str(&fields, 1, "op.assoc.extension")?.to_string();
            let prog_id = wire::req_str(&fields, 2, "op.assoc.prog_id")?.to_string();
            let mut verbs = Vec::new();
            for raw in distinct(&fields, 3) {
                let text = wire::value_str(raw, "op.assoc.verb")?;
                let (verb, command) =
                    text.split_once('=')
                        .ok_or_else(|| FormatError::InvalidValue {
                            field: "op.assoc.verb",
                            value: text.to_string(),
                        })?;
                if verb.is_empty() {
                    return Err(FormatError::InvalidValue {
                        field: "op.assoc.verb",
                        value: text.to_string(),
                    });
                }
                verbs.push((verb.to_string(), command.to_string()));
            }
            OpKind::Assoc {
                extension,
                prog_id,
                verbs,
            }
        }
        8 => OpKind::EnvSet {
            scope: EnvScope::from_u16(wire::req_u16(&fields, 1, "op.env_set.scope")?)?,
            name: wire::req_str(&fields, 2, "op.env_set.name")?.to_string(),
            value: wire::req_str(&fields, 3, "op.env_set.value")?.to_string(),
        },
        9 => {
            let command_line = wire::req_str(&fields, 1, "op.prereq.command_line")?.to_string();
            let mut success_codes = Vec::new();
            for raw in distinct(&fields, 2) {
                success_codes.push(wire::value_u32(raw, "op.prereq.success_code")?);
            }
            if success_codes.is_empty() {
                return Err(FormatError::MissingField("op.prereq.success_code"));
            }
            let reboot_code = wire::req_u32(&fields, 3, "op.prereq.reboot_code")?;
            OpKind::Prereq {
                command_line,
                success_codes,
                reboot_code,
            }
        }
        10 => OpKind::RunOnFinish {
            command: wire::req_str(&fields, 1, "op.run_on_finish.command")?.to_string(),
            args: wire::req_str(&fields, 2, "op.run_on_finish.args")?.to_string(),
        },
        other => {
            return Err(FormatError::InvalidValue {
                field: "op.code",
                value: other.to_string(),
            });
        }
    };
    Ok(kind)
}

fn decode_meta(payload: &[u8]) -> Result<Meta> {
    let fields = Reader::new(payload).tlvs()?;
    Ok(Meta {
        app_id: wire::req_str(&fields, 1, "meta.app_id")?.to_string(),
        name: wire::req_str(&fields, 2, "meta.name")?.to_string(),
        version: wire::req_str(&fields, 3, "meta.version")?.to_string(),
        publisher: wire::req_str(&fields, 4, "meta.publisher")?.to_string(),
        scope: Scope::from_u16(wire::req_u16(&fields, 5, "meta.scope")?)?,
        install_dir: wire::req_str(&fields, 6, "meta.install_dir")?.to_string(),
        launch: wire::req_str(&fields, 7, "meta.launch")?.to_string(),
        icon_resource_id: wire::req_u16(&fields, 8, "meta.icon_resource_id")?,
        flags: wire::req_u32(&fields, 9, "meta.flags")?,
        update_manifest: wire::req_str(&fields, 10, "meta.update_manifest")?.to_string(),
        url: wire::field_str(&fields, 11, "meta.url")?.unwrap_or("").to_string(),
        help_url: wire::field_str(&fields, 12, "meta.help_url")?.unwrap_or("").to_string(),
        min_windows_build: wire::field_u32(&fields, 13, "meta.min_windows_build")?.unwrap_or(0),
        license_text: wire::field_str(&fields, 14, "meta.license_text")?
            .unwrap_or("")
            .to_string(),
        install_size: wire::field_u64(&fields, 15, "meta.install_size")?.unwrap_or(0),
        ui_style: wire::field_u16(&fields, 16, "meta.ui_style")?.unwrap_or(0),
    })
}

fn decode_ops(payload: &[u8], warnings: &mut Vec<String>) -> Result<Vec<Op>> {
    let mut r = Reader::new(payload);
    let mut ops = Vec::new();
    while !r.is_empty() {
        let code = r.u16()?;
        let flags = r.u16()?;
        let len = r.u32()? as usize;
        let body = r.take(len)?;
        if (1..=10).contains(&code) {
            ops.push(Op {
                flags,
                kind: parse_op(code, body)?,
            });
        } else if code == 11 || code == 12 {
            warnings.push(format!(
                "skipped reserved op {} (code {code})",
                OpKind::name(code)
            ));
        } else {
            warnings.push(format!("skipped unknown op code {code}"));
        }
    }
    Ok(ops)
}

fn decode_element(kind: u16, flags: u16, payload: &[u8]) -> Result<Element> {
    let fields = Reader::new(payload).tlvs()?;
    Ok(Element {
        kind,
        flags,
        props: ElementProps {
            text_id: wire::field_u32(&fields, 1, "element.text_id")?,
            bind: wire::field_u32(&fields, 2, "element.bind")?,
            style_id: wire::field_u16(&fields, 3, "element.style_id")?,
            icon_id: wire::field_u16(&fields, 4, "element.icon_id")?,
            flags: wire::field_u32(&fields, 5, "element.props.flags")?,
            action: wire::field_u16(&fields, 6, "element.action")?,
        },
    })
}

fn decode_scenes(payload: &[u8], warnings: &mut Vec<String>) -> Result<Vec<Scene>> {
    let mut r = Reader::new(payload);
    let mut scenes = Vec::new();
    while !r.is_empty() {
        let id = r.u16()?;
        let layout = r.u16()?;
        let len = r.u32()? as usize;
        let body = r.take(len)?;
        let mut er = Reader::new(body);
        let mut elements = Vec::new();
        while !er.is_empty() {
            let kind = er.u16()?;
            let flags = er.u16()?;
            let elen = er.u32()? as usize;
            let ebody = er.take(elen)?;
            if element_kind::is_known(kind) {
                elements.push(decode_element(kind, flags, ebody)?);
            } else {
                warnings.push(format!("skipped unknown element kind {kind} in scene {id}"));
            }
        }
        scenes.push(Scene {
            id,
            layout,
            elements,
        });
    }
    Ok(scenes)
}

fn decode_theme(payload: &[u8]) -> Result<Theme> {
    let fields = Reader::new(payload).tlvs()?;

    fn color(fields: &[Tlv<'_>], tag: u16, name: &'static str) -> Result<Rgba> {
        let p = wire::require(fields, tag, name)?;
        if p.len() != 4 {
            return Err(FormatError::FieldSize {
                field: name,
                expected: 4,
                actual: p.len(),
            });
        }
        Ok(Rgba([p[0], p[1], p[2], p[3]]))
    }

    fn number(fields: &[Tlv<'_>], tag: u16, name: &'static str) -> Result<f32> {
        wire::value_f32(wire::require(fields, tag, name)?, name)
    }

    fn floats(payload: &[u8], count: usize, name: &'static str) -> Result<Vec<f32>> {
        if payload.len() != count * 4 {
            return Err(FormatError::FieldSize {
                field: name,
                expected: count * 4,
                actual: payload.len(),
            });
        }
        (0..count)
            .map(|i| {
                let bits = u32::from_le_bytes(payload[i * 4..i * 4 + 4].try_into().unwrap());
                let value = f32::from_bits(bits);
                if value.is_finite() {
                    Ok(value)
                } else {
                    Err(FormatError::NonFinite(name))
                }
            })
            .collect()
    }

    fn variant_colors(fields: &[Tlv<'_>], tag: u16, name: &'static str) -> Result<Option<Colors>> {
        let Some(p) = wire::find(fields, tag, name)? else {
            return Ok(None);
        };
        if p.len() != 40 {
            return Err(FormatError::FieldSize {
                field: name,
                expected: 40,
                actual: p.len(),
            });
        }
        let colors: Vec<Rgba> = p
            .chunks_exact(4)
            .map(|c| Rgba([c[0], c[1], c[2], c[3]]))
            .collect();
        Ok(Some(Colors {
            bg: colors[0],
            surface: colors[1],
            surface_alt: colors[2],
            text: colors[3],
            muted: colors[4],
            accent: colors[5],
            border: colors[6],
            success: colors[7],
            danger: colors[8],
            on_accent: colors[9],
        }))
    }

    let sizes = floats(
        wire::require(&fields, 33, "theme.type.sizes")?,
        7,
        "theme.type.sizes",
    )?;
    let l = wire::require(&fields, 34, "theme.layout")?;
    if l.len() != 14 {
        return Err(FormatError::FieldSize {
            field: "theme.layout",
            expected: 14,
            actual: l.len(),
        });
    }
    let u16_at = |i: usize| u16::from_le_bytes([l[i * 2], l[i * 2 + 1]]);
    let comp = floats(
        wire::require(&fields, 35, "theme.components")?,
        5,
        "theme.components",
    )?;

    // Optional tags 36-40 (motion extras, branding, drag feel).
    let mut hover_ms = Motion::DEFAULT_HOVER_MS;
    let mut press_ms = Motion::DEFAULT_PRESS_MS;
    let mut stagger_ms = Motion::DEFAULT_STAGGER_MS;
    let mut progress_ms = Motion::DEFAULT_PROGRESS_MS;
    let mut progress_curve = Motion::DEFAULT_PROGRESS_CURVE;
    if let Some(p) = wire::find(&fields, 36, "theme.motion.extras")? {
        if p.len() != 10 {
            return Err(FormatError::FieldSize {
                field: "theme.motion.extras",
                expected: 10,
                actual: p.len(),
            });
        }
        let at = |i: usize| u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
        hover_ms = at(0);
        press_ms = at(1);
        stagger_ms = at(2);
        progress_ms = at(3);
        progress_curve = Curve::from_u16(at(4))?;
    }
    let mut branding = Branding::default();
    if let Some(p) = wire::find(&fields, 37, "theme.branding.logo")? {
        branding.logo = p.to_vec();
    }
    if let Some(p) = wire::find(&fields, 38, "theme.branding.hero")? {
        branding.hero = p.to_vec();
    }
    if let Some(p) = wire::find(&fields, 39, "theme.branding.hero_opacity")? {
        if p.len() != 4 {
            return Err(FormatError::FieldSize {
                field: "theme.branding.hero_opacity",
                expected: 4,
                actual: p.len(),
            });
        }
        let value = f32::from_bits(u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
        if !value.is_finite() {
            return Err(FormatError::NonFinite("theme.branding.hero_opacity"));
        }
        branding.hero_opacity = value;
    }
    let mut drag = DragFeel::default();
    if let Some(p) = wire::find(&fields, 40, "theme.drag")? {
        if p.len() != DragFeel::WIRE_LEN {
            return Err(FormatError::FieldSize {
                field: "theme.drag",
                expected: DragFeel::WIRE_LEN,
                actual: p.len(),
            });
        }
        let u16_at = |i: usize| u16::from_le_bytes([p[i], p[i + 1]]);
        let f32_at = |off: usize| {
            f32::from_bits(u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]]))
        };
        drag.icon_size = u16_at(0);
        drag.follow_stiffness = f32_at(2);
        drag.follow_damping = f32_at(6);
        drag.lift_scale = f32_at(10);
        drag.tilt_degrees = f32_at(14);
        drag.magnet_radius = f32_at(18);
        drag.magnet_strength = f32_at(22);
        drag.pulse_amount = f32_at(26);
        drag.motion_amount = f32_at(30);
        drag.arrow_style = u16_at(34);
        drag.show_title = p[DragFeel::WIRE_LEN - 1] != 0;
        // Range-check here too: most paths call validate(), but a caller
        // that skips it must still never see unbounded feel values.
        let bad = |field: &'static str, value: String| FormatError::InvalidValue { field, value };
        if !(drag.icon_size == 0 || (48..=320).contains(&drag.icon_size)) {
            return Err(bad("theme.drag.icon_size", drag.icon_size.to_string()));
        }
        for (field, value, lo, hi) in [
            ("theme.drag.follow_stiffness", drag.follow_stiffness, 1.0_f32, 4000.0_f32),
            ("theme.drag.follow_damping", drag.follow_damping, 0.0, 400.0),
            ("theme.drag.lift_scale", drag.lift_scale, 0.0, 0.5),
            ("theme.drag.tilt_degrees", drag.tilt_degrees, 0.0, 30.0),
            ("theme.drag.magnet_radius", drag.magnet_radius, 0.0, 2.0),
            ("theme.drag.magnet_strength", drag.magnet_strength, 0.0, 1.0),
            ("theme.drag.pulse_amount", drag.pulse_amount, 0.0, 0.5),
            ("theme.drag.motion_amount", drag.motion_amount, 0.0, 3.0),
        ] {
            if !value.is_finite() || value < lo || value > hi {
                return Err(bad(field, value.to_string()));
            }
        }
        if drag.arrow_style > 3 {
            return Err(bad("theme.drag.arrow_style", drag.arrow_style.to_string()));
        }
    }
    let design = match wire::find(&fields, 41, "theme.design")? {
        Some(p) => Design::from_wire(p)?,
        None => Design::default(),
    };

    Ok(Theme {
        colors: Colors {
            bg: color(&fields, 1, "theme.colors.bg")?,
            surface: color(&fields, 2, "theme.colors.surface")?,
            surface_alt: color(&fields, 3, "theme.colors.surface_alt")?,
            text: color(&fields, 4, "theme.colors.text")?,
            muted: color(&fields, 5, "theme.colors.muted")?,
            accent: color(&fields, 6, "theme.colors.accent")?,
            border: color(&fields, 7, "theme.colors.border")?,
            success: color(&fields, 8, "theme.colors.success")?,
            danger: color(&fields, 9, "theme.colors.danger")?,
            on_accent: color(&fields, 10, "theme.colors.on_accent")?,
        },
        radii: Radii {
            control: number(&fields, 11, "theme.radii.control")?,
            card: number(&fields, 12, "theme.radii.card")?,
        },
        spacing: Spacing {
            base: number(&fields, 13, "theme.spacing.base")?,
            scale: number(&fields, 14, "theme.spacing.scale")?,
        },
        typography: Typography {
            family: wire::value_str(
                wire::require(&fields, 15, "theme.type.family")?,
                "theme.type.family",
            )?
            .to_string(),
            display_scale: number(&fields, 16, "theme.type.display_scale")?,
            body_scale: number(&fields, 17, "theme.type.body_scale")?,
            caption_scale: number(&fields, 18, "theme.type.caption_scale")?,
            weight_display: wire::req_u16(&fields, 19, "theme.type.weight_display")?,
            weight_body: wire::req_u16(&fields, 20, "theme.type.weight_body")?,
        },
        motion: Motion {
            enter_ms: wire::req_u16(&fields, 21, "theme.motion.enter_ms")?,
            exit_ms: wire::req_u16(&fields, 22, "theme.motion.exit_ms")?,
            curve: Curve::from_u16(wire::req_u16(&fields, 23, "theme.motion.curve")?)?,
            spring_stiffness: number(&fields, 24, "theme.motion.spring_stiffness")?,
            spring_damping: number(&fields, 25, "theme.motion.spring_damping")?,
            hover_ms,
            press_ms,
            stagger_ms,
            progress_ms,
            progress_curve,
        },
        chrome: Chrome {
            backdrop: Backdrop::from_u16(wire::req_u16(&fields, 26, "theme.chrome.backdrop")?)?,
            corner: Corner::from_u16(wire::req_u16(&fields, 27, "theme.chrome.corner")?)?,
        },
        assets: Assets {
            logo_file_id: wire::req_u32(&fields, 28, "theme.assets.logo_file_id")?,
            hero_file_id: wire::req_u32(&fields, 29, "theme.assets.hero_file_id")?,
            icon_set_id: wire::req_u16(&fields, 30, "theme.assets.icon_set_id")?,
        },
        branding,
        light: variant_colors(&fields, 31, "theme.light")?,
        dark: variant_colors(&fields, 32, "theme.dark")?,
        type_sizes: TypeSizes {
            title: sizes[0],
            heading: sizes[1],
            body: sizes[2],
            caption: sizes[3],
            button: sizes[4],
            percent: sizes[5],
            logo: sizes[6],
        },
        layout: Layout {
            density: u16_at(0),
            progress_style: u16_at(1),
            show_brand: l[4] != 0,
            show_medallion: l[5] != 0,
            show_scope: l[6] != 0,
            show_publisher: l[7] != 0,
            button_align: u16_at(4),
            window_width: u16_at(5),
            window_height: u16_at(6),
        },
        components: Components {
            card_border: comp[0],
            control_border: comp[1],
            ring_stroke: comp[2],
            ring_radius: comp[3],
            button_height: comp[4],
        },
        drag,
        design,
    })
}

fn decode_locales(payload: &[u8]) -> Result<Vec<LocaleTable>> {
    let mut r = Reader::new(payload);
    let mut tables = Vec::new();
    while !r.is_empty() {
        let record = r.tlv()?.ok_or(FormatError::Truncated {
            offset: r.pos(),
            needed: 1,
        })?;
        if record.tag != 1 {
            continue;
        }
        if record.version != 1 {
            continue;
        }
        let mut lr = Reader::new(record.payload);
        let locale_id = lr.string()?.to_string();
        let rtl = lr.u8()? != 0;
        let count = lr.u32()? as usize;
        if count > lr.remaining() / 8 {
            return Err(FormatError::Truncated {
                offset: lr.pos(),
                needed: count.saturating_mul(8).saturating_sub(lr.remaining()),
            });
        }
        let mut strings = Vec::with_capacity(count);
        for _ in 0..count {
            let id = lr.u32()?;
            let text = lr.string()?.to_string();
            strings.push((id, text));
        }
        if !lr.is_empty() {
            return Err(FormatError::TrailingBytes("locale"));
        }
        tables.push(LocaleTable {
            locale_id,
            rtl,
            strings,
        });
    }
    Ok(tables)
}

struct SectionSlice<'a> {
    payload: &'a [u8],
    start: usize,
    end: usize,
}

fn read_section<'a>(
    blob: &'a [u8],
    offset: u32,
    expected_tag: u16,
    name: &'static str,
) -> Result<SectionSlice<'a>> {
    let blob_size = blob.len();
    let start = offset as usize;
    if start.checked_add(8).is_none_or(|end| end > blob_size) {
        return Err(FormatError::SectionOutOfBounds {
            section: name,
            offset: start,
            length: 8,
            blob_size,
        });
    }
    let mut r = Reader::new(&blob[start..]);
    let tag = r.u16()?;
    let version = r.u16()?;
    let len = r.u32()? as usize;
    let end = start
        .checked_add(8)
        .and_then(|v| v.checked_add(len))
        .ok_or(FormatError::Overflow)?;
    if end > blob_size {
        return Err(FormatError::SectionOutOfBounds {
            section: name,
            offset: start,
            length: len.saturating_add(8),
            blob_size,
        });
    }
    if tag != expected_tag {
        return Err(FormatError::InvalidValue {
            field: "section.tag",
            value: format!("{tag} (expected {expected_tag} for `{name}`)"),
        });
    }
    if version != SECTION_VERSION {
        return Err(FormatError::SectionVersion {
            section: name,
            version,
        });
    }
    Ok(SectionSlice {
        payload: &blob[start + 8..end],
        start,
        end,
    })
}

impl Plan {
    /// Parse a binary plan blob. The slice may be larger than `blob_size`
    /// (for example a resource buffer with padding); only `blob_size` bytes
    /// are interpreted.
    pub fn decode(bytes: &[u8]) -> Result<DecodedPlan> {
        if bytes.len() < HEADER_SIZE {
            return Err(FormatError::Truncated {
                offset: bytes.len(),
                needed: HEADER_SIZE - bytes.len(),
            });
        }
        if &bytes[0..8] != PLAN_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let header = &bytes[..HEADER_SIZE];
        let version = u16::from_le_bytes([header[8], header[9]]);
        if version != PLAN_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let flags = u16::from_le_bytes([header[10], header[11]]);
        let section_count = u16::from_le_bytes([header[12], header[13]]);
        let reserved = u16::from_le_bytes([header[14], header[15]]);
        if reserved != 0 {
            return Err(FormatError::ReservedNotZero);
        }
        if flags != 0 {
            return Err(FormatError::InvalidValue {
                field: "plan.flags",
                value: flags.to_string(),
            });
        }
        if section_count != SECTION_COUNT {
            return Err(FormatError::InvalidValue {
                field: "plan.section_count",
                value: section_count.to_string(),
            });
        }
        let blob_size = u32::from_le_bytes(header[16..20].try_into().unwrap()) as usize;
        if blob_size < HEADER_SIZE {
            return Err(FormatError::BlobTooLarge {
                blob_size,
                available: bytes.len(),
            });
        }
        if blob_size > bytes.len() {
            return Err(FormatError::BlobTooLarge {
                blob_size,
                available: bytes.len(),
            });
        }
        let blob = &bytes[..blob_size];
        let read_u32 = |at: usize| u32::from_le_bytes(header[at..at + 4].try_into().unwrap());
        let (meta_off, ops_off, scenes_off, theme_off, locales_off, slices_off) = (
            read_u32(20),
            read_u32(24),
            read_u32(28),
            read_u32(32),
            read_u32(36),
            read_u32(40),
        );

        let meta = read_section(blob, meta_off, SECTION_META, "meta")?;
        let ops = read_section(blob, ops_off, SECTION_OPS, "ops")?;
        let scenes = read_section(blob, scenes_off, SECTION_SCENES, "scenes")?;
        let theme = read_section(blob, theme_off, SECTION_THEME, "theme")?;
        let locales = read_section(blob, locales_off, SECTION_LOCALES, "locales")?;
        let slices = read_section(blob, slices_off, SECTION_SLICES, "slices")?;

        // No two regions may overlap
        let mut ranges: Vec<(usize, usize, &'static str)> = vec![
            (0, HEADER_SIZE, "header"),
            (meta.start, meta.end, "meta"),
            (ops.start, ops.end, "ops"),
            (scenes.start, scenes.end, "scenes"),
            (theme.start, theme.end, "theme"),
            (locales.start, locales.end, "locales"),
            (slices.start, slices.end, "slices"),
        ];
        ranges.sort_by_key(|(start, _, _)| *start);
        for pair in ranges.windows(2) {
            let (_, a_end, a_name) = pair[0];
            let (b_start, _, b_name) = pair[1];
            if a_end > b_start {
                return Err(FormatError::Overlap {
                    a: a_name,
                    b: b_name,
                });
            }
        }

        let mut warnings = Vec::new();
        let plan = Plan {
            flags,
            meta: decode_meta(meta.payload)?,
            ops: decode_ops(ops.payload, &mut warnings)?,
            scenes: decode_scenes(scenes.payload, &mut warnings)?,
            theme: decode_theme(theme.payload)?,
            locales: decode_locales(locales.payload)?,
            slices: decode_slices(slices.payload)?,
        };
        plan.validate()?;
        Ok(DecodedPlan { plan, warnings })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locale_en() -> LocaleTable {
        let pairs: Vec<(&str, &str)> = keys::REQUIRED
            .iter()
            .map(|k| {
                let text = if *k == keys::WELCOME_TITLE {
                    "Welcome to {name}"
                } else {
                    "x"
                };
                (*k, text)
            })
            .collect();
        LocaleTable::from_keys("en-US", false, &pairs).unwrap()
    }

    fn minimal_theme() -> Theme {
        Theme {
            colors: Colors {
                bg: Rgba([1, 2, 3, 255]),
                surface: Rgba([4, 5, 6, 255]),
                surface_alt: Rgba([7, 8, 9, 255]),
                text: Rgba([10, 11, 12, 255]),
                muted: Rgba([13, 14, 15, 255]),
                accent: Rgba::SYSTEM_ACCENT,
                border: Rgba([16, 17, 18, 26]),
                success: Rgba([19, 20, 21, 255]),
                danger: Rgba([22, 23, 24, 255]),
                on_accent: Rgba([25, 26, 27, 255]),
            },
            radii: Radii {
                control: 8.0,
                card: 16.0,
            },
            spacing: Spacing {
                base: 8.0,
                scale: 1.0,
            },
            typography: Typography {
                family: String::new(),
                display_scale: 1.0,
                body_scale: 1.0,
                caption_scale: 1.0,
                weight_display: 600,
                weight_body: 400,
            },
            motion: Motion {
                enter_ms: 220,
                exit_ms: 140,
                curve: Curve::Spring,
                spring_stiffness: 160.0,
                spring_damping: 26.0,
                hover_ms: Motion::DEFAULT_HOVER_MS,
                press_ms: Motion::DEFAULT_PRESS_MS,
                stagger_ms: Motion::DEFAULT_STAGGER_MS,
                progress_ms: Motion::DEFAULT_PROGRESS_MS,
                progress_curve: Motion::DEFAULT_PROGRESS_CURVE,
            },
            chrome: Chrome {
                backdrop: Backdrop::Mica,
                corner: Corner::Round,
            },
            assets: Assets::default(),
            branding: Branding::default(),
            light: None,
            dark: None,
            type_sizes: TypeSizes {
                title: 26.0,
                heading: 20.0,
                body: 14.0,
                caption: 11.0,
                button: 14.0,
                percent: 22.0,
                logo: 30.0,
            },
            layout: Layout {
                density: 1,
                progress_style: 1,
                show_brand: true,
                show_medallion: true,
                show_scope: true,
                show_publisher: true,
                button_align: 0,
                window_width: 960,
                window_height: 620,
            },
            components: Components {
                card_border: 1.0,
                control_border: 1.0,
                ring_stroke: 7.0,
                ring_radius: 56.0,
                button_height: 36.0,
            },
            drag: DragFeel::default(),
            design: Design::default(),
        }
    }

    fn sample_plan() -> Plan {
        Plan {
            flags: 0,
            meta: Meta {
                app_id: "com.acme.studio".into(),
                name: "Acme Studio".into(),
                version: "1.4.0".into(),
                publisher: "Acme, Inc.".into(),
                scope: Scope::PerUser,
                install_dir: "${LOCALAPPDATA}\\Programs\\Acme Studio".into(),
                launch: "app.exe".into(),
                icon_resource_id: 1,
                flags: META_FLAG_UNSIGNED_WARNING,
                update_manifest: String::new(),
                url: String::new(),
                help_url: String::new(),
                min_windows_build: 0,
                license_text: String::new(),
                install_size: 0,
                ui_style: 0,
            },
            ops: vec![
                Op::new(OpKind::CreateDir {
                    path: "docs".into(),
                    attrs: 0,
                }),
                Op::with_flags(
                    op_flags::OVERWRITE,
                    OpKind::WriteFile {
                        file_id: 0,
                        path: "app.exe".into(),
                        attrs: 0,
                        option_id: 0,
                        option_label: String::new(),
                    },
                ),
                Op::with_flags(
                    op_flags::OVERWRITE,
                    OpKind::WriteFile {
                        file_id: 1,
                        path: "docs/readme.txt".into(),
                        attrs: 0,
                        option_id: 0,
                        option_label: String::new(),
                    },
                ),
                Op::new(OpKind::Shortcut {
                    location: ShortcutLocation::StartMenu,
                    name: "Acme Studio".into(),
                    target: "app.exe".into(),
                    args: "--start".into(),
                    aumid: "com.acme.studio".into(),
                    icon: "".into(),
                    option_id: 0,
                }),
            ],
            scenes: vec![
                Scene {
                    id: scene_id::WELCOME,
                    layout: layout::SPLIT,
                    elements: vec![
                        Element::text(keys::WELCOME_TITLE),
                        Element::text(keys::WELCOME_BODY),
                        Element::new(element_kind::BUTTON)
                            .with_text_id(string_id(keys::WELCOME_CONTINUE))
                            .with_action(action::NEXT),
                        Element::new(element_kind::BUTTON)
                            .with_text_id(string_id(keys::WELCOME_CANCEL))
                            .with_action(action::CANCEL),
                    ],
                },
                Scene {
                    id: scene_id::PROGRESS,
                    layout: layout::SPLIT,
                    elements: vec![
                        Element::text(keys::PROGRESS_TITLE),
                        Element::new(element_kind::PROGRESS).with_bind(bind::PROGRESS),
                        Element::new(element_kind::TEXT).with_bind(bind::STAGE),
                        Element::new(element_kind::TEXT).with_bind(bind::PERCENT),
                    ],
                },
            ],
            theme: minimal_theme(),
            locales: vec![locale_en()],
            slices: Vec::new(),
        }
    }

    #[test]
    fn plan_round_trip() {
        let plan = sample_plan();
        plan.validate().unwrap();
        let bytes = plan.encode();
        let decoded = Plan::decode(&bytes).unwrap();
        assert!(decoded.warnings.is_empty());
        assert_eq!(decoded.plan, plan);
        assert_eq!(decoded.plan.encode(), bytes);
    }

    #[test]
    fn ui_style_must_agree_with_scene_set() {
        let mut pkg = sample_plan();
        pkg.meta.ui_style = ui_style::PKG;
        assert!(pkg.validate().is_err()); // no scene 10
        pkg.scenes.push(Scene {
            id: scene_id::CUSTOMIZE,
            layout: layout::RAIL,
            elements: vec![],
        });
        pkg.validate().unwrap();

        let mut drag = sample_plan();
        drag.meta.ui_style = ui_style::DRAG;
        assert!(drag.validate().is_err()); // no scene 11, still has 1/3
        drag.scenes.retain(|s| s.id != scene_id::WELCOME && s.id != scene_id::OPTIONS);
        drag.scenes.push(Scene {
            id: scene_id::DRAG,
            layout: layout::CENTERED,
            elements: vec![],
        });
        drag.validate().unwrap();

        // Windows style cannot carry scenes 10/11.
        let mut windows = pkg;
        windows.meta.ui_style = ui_style::WINDOWS;
        assert!(windows.validate().is_err());
    }

    #[test]
    fn arp_urls_round_trip_and_are_omitted_when_empty() {
        let base = sample_plan().encode();
        let golden = sample_plan().encode();
        assert_eq!(base, golden);
        let mut plan = sample_plan();
        plan.meta.url = "https://acme.example/studio".into();
        plan.meta.help_url = "https://help.acme.example/".into();
        plan.validate().unwrap();
        let bytes = plan.encode();
        let decoded = Plan::decode(&bytes).unwrap();
        assert!(decoded.warnings.is_empty());
        assert_eq!(decoded.plan.meta.url, "https://acme.example/studio");
        assert_eq!(decoded.plan.meta.help_url, "https://help.acme.example/");
        assert_eq!(decoded.plan.encode(), bytes);
        // The default sample carries no URLs, so their tags stay out of the stream.
        let empty_tags = sample_meta_tags();
        assert!(!empty_tags.contains(&11));
        assert!(!empty_tags.contains(&12));
    }

    fn sample_meta_tags() -> Vec<u16> {
        let bytes = sample_plan().encode();
        let meta_off = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
        let mut pos = meta_off + 8;
        let end = meta_off + 8 + u32::from_le_bytes(bytes[meta_off + 4..meta_off + 8].try_into().unwrap()) as usize;
        let mut tags = Vec::new();
        while pos + 4 <= end {
            let tag = u16::from_le_bytes(bytes[pos..pos + 2].try_into().unwrap());
            let len = u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().unwrap()) as usize;
            tags.push(tag);
            pos += 4 + len;
        }
        tags
    }

    #[test]
    fn header_offsets_are_absolute_and_blob_size_matches() {
        let bytes = sample_plan().encode();
        assert_eq!(HEADER_SIZE, 44);
        assert_eq!(&bytes[0..8], PLAN_MAGIC);
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), PLAN_VERSION);
        assert_eq!(u16::from_le_bytes([bytes[12], bytes[13]]), SECTION_COUNT);
        assert_eq!(SECTION_COUNT, 6);
        assert_eq!(u16::from_le_bytes([bytes[14], bytes[15]]), 0);
        assert_eq!(
            u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize,
            bytes.len()
        );
        let meta_off = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
        assert_eq!(meta_off, HEADER_SIZE);
        assert_eq!(
            u16::from_le_bytes([bytes[HEADER_SIZE], bytes[HEADER_SIZE + 1]]),
            SECTION_META
        );
        // The last section (slices) ends exactly at blob_size.
        let slices_off = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
        let slices_len =
            u32::from_le_bytes(bytes[slices_off + 4..slices_off + 8].try_into().unwrap()) as usize;
        assert_eq!(slices_off + 8 + slices_len, bytes.len());
    }

    #[test]
    fn slices_round_trip() {
        let mut plan = sample_plan();
        plan.slices = vec![
            SliceInfo {
                name: "Setup-1.bin".into(),
                size: 2 * 1024 * 1024 * 1024,
                sha256: [0x11; 32],
            },
            SliceInfo {
                name: "Setup-2.bin".into(),
                size: 1024,
                sha256: [0x22; 32],
            },
        ];
        plan.validate().unwrap();
        let bytes = plan.encode();
        assert_eq!(Plan::decode(&bytes).unwrap().plan, plan);
    }

    #[test]
    fn validate_with_index_checks_file_ids_and_paths() {
        let plan = sample_plan();
        let mut entries = vec![
            IndexEntry::new("app.exe", 0, b"application", 1),
            IndexEntry::new("docs/readme.txt", 0, b"hello", 0),
        ];
        crate::index::sort_and_number(&mut entries);
        plan.validate_with_index(&entries).unwrap();

        // Out of range file_id.
        let mut bad = plan.clone();
        if let Op {
            kind: OpKind::WriteFile { file_id, .. },
            ..
        } = &mut bad.ops[1]
        {
            *file_id = 9;
        }
        assert!(matches!(
            bad.validate_with_index(&entries),
            Err(FormatError::Unresolved {
                what: "file_id",
                ..
            })
        ));

        // Wrong path for the id.
        let mut bad = plan;
        if let Op {
            kind: OpKind::WriteFile { path, .. },
            ..
        } = &mut bad.ops[1]
        {
            *path = "other.exe".into();
        }
        assert!(matches!(
            bad.validate_with_index(&entries),
            Err(FormatError::InvalidValue {
                field: "op.write_file.path",
                ..
            })
        ));

        // Index with bad numbering is rejected too.
        let mut wrong = entries.clone();
        wrong[0].file_id = 5;
        assert!(matches!(
            sample_plan().validate_with_index(&wrong),
            Err(FormatError::InvalidValue {
                field: "index.file_id",
                ..
            })
        ));
    }

    #[test]
    fn trailing_bytes_after_blob_are_ignored() {
        let mut bytes = sample_plan().encode();
        let clean = Plan::decode(&bytes).unwrap();
        bytes.extend_from_slice(&[0xAA; 17]);
        let padded = Plan::decode(&bytes).unwrap();
        assert_eq!(clean.plan, padded.plan);
    }

    #[test]
    fn rejects_bad_magic_and_version() {
        let mut bytes = sample_plan().encode();
        bytes[0] = b'Y';
        assert_eq!(Plan::decode(&bytes), Err(FormatError::BadMagic));

        let mut bytes = sample_plan().encode();
        let future = PLAN_VERSION + 1;
        bytes[8..10].copy_from_slice(&future.to_le_bytes());
        assert_eq!(
            Plan::decode(&bytes),
            Err(FormatError::UnsupportedVersion(future))
        );
    }

    #[test]
    fn rejects_nonzero_reserved_header() {
        let mut bytes = sample_plan().encode();
        bytes[14] = 1;
        assert_eq!(Plan::decode(&bytes), Err(FormatError::ReservedNotZero));
    }

    #[test]
    fn rejects_nonzero_flags_and_wrong_section_count() {
        // The C++ runtime refuses both; the Rust reader must agree so a plan
        // that `xwi verify` accepts can never be rejected at install time.
        let mut flags = sample_plan().encode();
        flags[10] = 1;
        assert!(matches!(
            Plan::decode(&flags),
            Err(FormatError::InvalidValue {
                field: "plan.flags",
                ..
            })
        ));
        let mut count = sample_plan().encode();
        count[12..14].copy_from_slice(&5u16.to_le_bytes());
        assert!(matches!(
            Plan::decode(&count),
            Err(FormatError::InvalidValue {
                field: "plan.section_count",
                ..
            })
        ));
    }

    #[test]
    fn rejects_short_and_oversized_blobs() {
        let bytes = sample_plan().encode();
        assert!(matches!(
            Plan::decode(&bytes[..20]),
            Err(FormatError::Truncated { .. })
        ));
        let mut short = bytes.clone();
        short.truncate(bytes.len() - 1);
        assert!(matches!(
            Plan::decode(&short),
            Err(FormatError::BlobTooLarge { .. })
        ));
        let mut big = bytes;
        let size = (big.len() as u32) + 100;
        big[16..20].copy_from_slice(&size.to_le_bytes());
        assert!(matches!(
            Plan::decode(&big),
            Err(FormatError::BlobTooLarge { .. })
        ));
    }

    #[test]
    fn section_out_of_bounds_is_rejected() {
        let mut bytes = sample_plan().encode();
        let size = bytes.len() as u32;
        // meta offset beyond blob
        bytes[20..24].copy_from_slice(&(size + 4).to_le_bytes());
        assert!(matches!(
            Plan::decode(&bytes),
            Err(FormatError::SectionOutOfBounds {
                section: "meta",
                ..
            })
        ));

        // meta length runs past the blob
        let mut bytes = sample_plan().encode();
        let meta_len_off = HEADER_SIZE + 4;
        bytes[meta_len_off..meta_len_off + 4].copy_from_slice(&(size * 2).to_le_bytes());
        assert!(matches!(
            Plan::decode(&bytes),
            Err(FormatError::SectionOutOfBounds {
                section: "meta",
                ..
            })
        ));
    }

    #[test]
    fn overlapping_sections_are_rejected() {
        let mut bytes = sample_plan().encode();
        // Point ops at the meta section.
        let meta_off = bytes[20..24].to_vec();
        bytes[24..28].copy_from_slice(&meta_off);
        assert!(matches!(
            Plan::decode(&bytes),
            Err(FormatError::InvalidValue {
                field: "section.tag",
                ..
            })
        ));
        // Extend meta to swallow ops: tag still matches, overlap check fires.
        let mut bytes = sample_plan().encode();
        let ops_off = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
        let meta_len = ((ops_off - HEADER_SIZE - 8) + 12) as u32;
        bytes[HEADER_SIZE + 4..HEADER_SIZE + 8].copy_from_slice(&meta_len.to_le_bytes());
        assert!(matches!(
            Plan::decode(&bytes),
            Err(FormatError::Overlap {
                a: "meta",
                b: "ops"
            })
        ));
    }

    #[test]
    fn truncated_at_every_byte_never_panics() {
        let bytes = sample_plan().encode();
        for cut in 0..bytes.len() {
            let _ = Plan::decode(&bytes[..cut]);
        }
    }

    #[test]
    fn single_byte_mutations_never_panic() {
        let bytes = sample_plan().encode();
        for index in 0..bytes.len().min(400) {
            for value in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut mutated = bytes.clone();
                mutated[index] = value;
                if let Ok(decoded) = Plan::decode(&mutated) {
                    // Anything that decodes must be structurally valid and
                    // re-encodable.
                    decoded.plan.validate().unwrap();
                    let again = decoded.plan.encode();
                    Plan::decode(&again).unwrap();
                }
            }
        }
    }

    #[test]
    fn unknown_op_and_element_are_skipped_with_warning() {
        let mut plan = sample_plan();
        let mut bytes = plan.encode();
        // Append an unknown op record (code 99) and re-encode the ops section
        // by hand: easier to construct a plan with an extra raw op.
        // Instead, mutate the last shortcut op code to 99 inside the ops section.
        let ops_off = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
        let ops_len =
            u32::from_le_bytes(bytes[ops_off + 4..ops_off + 8].try_into().unwrap()) as usize;
        let last_op_code_off = ops_off + 8 + ops_len - 8; // header of last (small) op
        // Find the last op header reliably by walking the section.
        let mut cursor = ops_off + 8;
        let mut last = cursor;
        while cursor < ops_off + 8 + ops_len {
            last = cursor;
            let len =
                u32::from_le_bytes(bytes[cursor + 4..cursor + 8].try_into().unwrap()) as usize;
            cursor += 8 + len;
        }
        let _ = last_op_code_off;
        bytes[last..last + 2].copy_from_slice(&99u16.to_le_bytes());
        let decoded = Plan::decode(&bytes).unwrap();
        assert_eq!(decoded.warnings.len(), 1);
        assert!(decoded.warnings[0].contains("unknown op code 99"));
        assert_eq!(decoded.plan.ops.len(), plan.ops.len() - 1);

        // Reserved op code 11 is also skipped with a warning.
        let mut bytes = plan.encode();
        bytes[last..last + 2].copy_from_slice(&11u16.to_le_bytes());
        let decoded = Plan::decode(&bytes).unwrap();
        assert!(decoded.warnings[0].contains("reserved op SERVICE"));

        // Dropping a scene element's kind to 0xEE skips it with a warning.
        plan.scenes[0].elements.pop();
        let bytes = plan.encode();
        let scenes_off = u32::from_le_bytes(bytes[28..32].try_into().unwrap()) as usize;
        // First element of first scene starts at scene payload + 8.
        let first_el = scenes_off + 8 + 8;
        let mut mutated = bytes.clone();
        mutated[first_el..first_el + 2].copy_from_slice(&0xEEu16.to_le_bytes());
        let decoded = Plan::decode(&mutated).unwrap();
        assert!(
            decoded
                .warnings
                .iter()
                .any(|w| w.contains("unknown element kind 238"))
        );
    }

    #[test]
    fn duplicate_scene_ids_and_missing_text_are_rejected() {
        let mut plan = sample_plan();
        plan.scenes[1].id = plan.scenes[0].id;
        assert!(matches!(
            plan.validate(),
            Err(FormatError::Duplicate {
                what: "scene_id",
                ..
            })
        ));

        let mut plan = sample_plan();
        plan.scenes[0].elements[0].props.text_id = Some(0xDEAD_BEEF);
        assert!(matches!(
            plan.validate(),
            Err(FormatError::Unresolved {
                what: "text_id",
                ..
            })
        ));
    }

    #[test]
    fn string_ids_are_stable_and_key_based() {
        // Pinned value: changing the derivation breaks every saved plan.
        assert_eq!(string_id("welcome.title"), 2_106_624_483);
        // Recompute independently to make sure the formula is what the spec says.
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"xwi.string:");
        hasher.update(b"welcome.title");
        let digest = hasher.finalize();
        let expected =
            u32::from_le_bytes(digest.as_bytes()[0..4].try_into().unwrap()) & 0x7FFF_FFFF;
        assert_eq!(string_id("welcome.title"), expected);
        assert!(string_id("welcome.title") < 0x8000_0000);
        let mut ids: Vec<u32> = keys::REQUIRED.iter().map(|k| string_id(k)).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), keys::REQUIRED.len());
    }

    #[test]
    fn locale_table_round_trip_and_ordering() {
        let table = locale_en();
        let mut previous = 0;
        for (id, _) in &table.strings {
            assert!(*id > previous);
            previous = *id;
        }
        assert_eq!(
            table.get_key(keys::WELCOME_TITLE),
            Some("Welcome to {name}")
        );
        let plan = sample_plan();
        let bytes = plan.encode();
        let decoded = Plan::decode(&bytes).unwrap();
        assert_eq!(decoded.plan.locales, plan.locales);
    }

    #[test]
    fn register_data_size_rules() {
        let mut plan = sample_plan();
        plan.ops.push(Op::new(OpKind::RegSet {
            hive: Hive::Hkcu,
            key: "Software\\Acme".into(),
            value_name: "Flag".into(),
            reg_type: RegType::Dword,
            data: vec![1, 2, 3],
        }));
        assert!(matches!(
            plan.validate(),
            Err(FormatError::FieldSize { .. })
        ));
        if let Some(Op {
            kind: OpKind::RegSet { data, .. },
            ..
        }) = plan.ops.last_mut()
        {
            *data = 7u32.to_le_bytes().to_vec();
        }
        plan.validate().unwrap();
        let bytes = plan.encode();
        assert_eq!(Plan::decode(&bytes).unwrap().plan, plan);
    }

    fn has_tlv_tag(bytes: &[u8], want: u16) -> bool {
        let mut i = 0;
        while i + 8 <= bytes.len() {
            let tag = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
            let len = u32::from_le_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
            if tag == want {
                return true;
            }
            i += 8 + len;
        }
        false
    }

    #[test]
    fn motion_extras_and_branding_round_trip_and_omit_defaults() {
        let mut plan = sample_plan();
        let defaults = encode_theme(&plan.theme);
        for tag in 36u16..=39 {
            assert!(
                !has_tlv_tag(&defaults, tag),
                "default theme emitted tag {tag}"
            );
        }

        let png = b"\x89PNG\r\n\x1a\nlogo-payload".to_vec();
        let jpg = b"\xff\xd8\xffhero-payload".to_vec();
        plan.theme.motion.hover_ms = 150;
        plan.theme.motion.press_ms = 90;
        plan.theme.motion.stagger_ms = 60;
        plan.theme.motion.progress_ms = 500;
        plan.theme.motion.progress_curve = Curve::EaseInOut;
        plan.theme.branding.logo = png.clone();
        plan.theme.branding.hero = jpg.clone();
        plan.theme.branding.hero_opacity = 0.6;

        let bytes = encode_theme(&plan.theme);
        for tag in 36u16..=39 {
            assert!(has_tlv_tag(&bytes, tag), "custom theme omitted tag {tag}");
        }
        let decoded = decode_theme(&bytes).unwrap();
        assert_eq!(decoded, plan.theme);
        assert_eq!(decoded.branding.logo, png);
        assert_eq!(decoded.branding.hero, jpg);
        assert_eq!(decoded.motion.progress_curve, Curve::EaseInOut);

        // Unknown optional tags appended after tag 41 are skipped by the reader.
        let mut with_unknown = bytes.clone();
        put_tlv1(&mut with_unknown, 42, &[1, 2, 3]);
        assert_eq!(decode_theme(&with_unknown).unwrap(), plan.theme);

        plan.validate().unwrap();
        let plan_bytes = plan.encode();
        assert_eq!(Plan::decode(&plan_bytes).unwrap().plan, plan);
    }

    #[test]
    fn drag_feel_round_trips_and_omits_at_defaults() {
        let mut theme = minimal_theme();
        // Defaults omit tag 40 entirely (byte layout unchanged).
        let bytes = encode_theme(&theme);
        assert!(!has_tlv_tag(&bytes, 40));
        assert_eq!(decode_theme(&bytes).unwrap(), theme);

        theme.drag.icon_size = 160;
        theme.drag.follow_stiffness = 700.0;
        theme.drag.magnet_strength = 0.8;
        theme.drag.motion_amount = 0.0;
        theme.drag.arrow_style = 0;
        theme.drag.show_title = false;
        theme.validate().unwrap();
        let bytes = encode_theme(&theme);
        assert!(has_tlv_tag(&bytes, 40));
        assert_eq!(decode_theme(&bytes).unwrap(), theme);

        // Out-of-range feel values are rejected by validate().
        theme.drag.follow_stiffness = 0.0;
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.drag.follow_stiffness",
                ..
            })
        ));
        theme.drag.follow_stiffness = DragFeel::DEFAULT_FOLLOW_STIFFNESS;
        theme.drag.arrow_style = 9;
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.drag.arrow_style",
                ..
            })
        ));
    }

    #[test]
    fn invalid_branding_and_motion_extras_are_rejected() {
        let mut theme = minimal_theme();
        theme.branding.hero_opacity = 1.5;
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.branding.hero_opacity",
                ..
            })
        ));
        theme.branding.hero_opacity = Branding::DEFAULT_HERO_OPACITY;
        theme.branding.logo = b"not an image".to_vec();
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.branding.logo",
                ..
            })
        ));
        theme.branding.logo = b"\x89PNG\r\n\x1a\n"
            .iter()
            .copied()
            .chain(std::iter::repeat(0u8))
            .take(Branding::MAX_LOGO_BYTES + 1)
            .collect();
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.branding.logo",
                ..
            })
        ));
        theme.branding.logo.clear();
        theme.branding.hero = b"BM"
            .iter()
            .copied()
            .chain(std::iter::repeat(0u8))
            .take(Branding::MAX_HERO_BYTES + 1)
            .collect();
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.branding.hero",
                ..
            })
        ));
        theme.branding.hero.clear();
        theme.motion.stagger_ms = 10_001;
        assert!(matches!(
            theme.validate(),
            Err(FormatError::InvalidValue {
                field: "theme.motion.stagger_ms",
                ..
            })
        ));
    }

    #[test]
    fn curve_ids_round_trip_and_reject_unknown() {
        for curve in [
            Curve::EaseOut,
            Curve::Spring,
            Curve::EaseIn,
            Curve::EaseInOut,
            Curve::Linear,
        ] {
            assert_eq!(Curve::from_u16(curve.to_u16()).unwrap(), curve);
        }
        assert!(Curve::from_u16(5).is_err());
    }
}
