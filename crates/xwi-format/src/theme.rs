//! Theme TOML → a resolved [`plan::Theme`] (v2).
//!
//! Design decisions are written once as tokens and resolved by the writer.
//! The C++ runtime receives only final values. Every authoring key is optional:
//! a `preset` supplies the defaults and the file overrides just what differs.
//! Unknown keys are errors (serde `deny_unknown_fields`).

use std::collections::BTreeMap;
use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{FormatError, Result};
use crate::manifest::toml_error;
use crate::plan::{
    Assets, Backdrop, Branding, Chrome, Colors, Components, Corner, Curve, DragFeel, Layout, Motion,
    Radii,
    Rgba, Spacing, Theme, TypeSizes, Typography, image_magic_ok,
};

/// A theme file. Every section is optional; `preset` (default `neutral`) fills gaps.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    pub preset: Option<String>,
    /// Primitive colors, referenced from `[color]` as `{palette.name}`.
    pub palette: Option<BTreeMap<String, String>>,
    pub color: Option<ColorFile>,
    #[serde(rename = "type")]
    pub typography: Option<TypeFile>,
    pub space: Option<SpaceFile>,
    pub shape: Option<ShapeFile>,
    pub motion: Option<MotionFile>,
    pub chrome: Option<ChromeFile>,
    pub layout: Option<LayoutFile>,
    pub components: Option<ComponentFile>,
    /// Optional custom branding images, relative to the theme file directory.
    pub branding: Option<BrandingFile>,
    /// Optional drag-install feel tokens (drag presentation style only).
    pub drag: Option<DragFile>,
    /// Orthogonal design axes and readable progress pacing (`[design]`).
    pub design: Option<DesignFile>,
    /// Semantic color overrides for light mode (same keys as `[color]`).
    pub light: Option<BTreeMap<String, String>>,
    /// Semantic color overrides for dark mode (same keys as `[color]`).
    pub dark: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ColorFile {
    pub bg: Option<String>,
    pub surface: Option<String>,
    pub surface_alt: Option<String>,
    pub text: Option<String>,
    pub muted: Option<String>,
    pub accent: Option<String>,
    pub border: Option<String>,
    pub success: Option<String>,
    pub danger: Option<String>,
    pub on_accent: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TypeFile {
    /// Empty means the Windows system UI font.
    pub family: Option<String>,
    pub display_scale: Option<f32>,
    pub body_scale: Option<f32>,
    pub caption_scale: Option<f32>,
    pub weight_display: Option<u16>,
    pub weight_body: Option<u16>,
    pub title: Option<f32>,
    pub heading: Option<f32>,
    pub body: Option<f32>,
    pub caption: Option<f32>,
    pub button: Option<f32>,
    pub percent: Option<f32>,
    pub logo: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceFile {
    pub base: Option<f32>,
    pub scale: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShapeFile {
    pub control: Option<f32>,
    pub card: Option<f32>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MotionFile {
    pub enter_ms: Option<u16>,
    pub exit_ms: Option<u16>,
    pub curve: Option<String>,
    pub spring_stiffness: Option<f32>,
    pub spring_damping: Option<f32>,
    pub hover_ms: Option<u16>,
    pub press_ms: Option<u16>,
    pub stagger_ms: Option<u16>,
    pub progress_ms: Option<u16>,
    pub progress_curve: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BrandingFile {
    /// Logo image relative to the theme file directory (PNG/JPEG/BMP/GIF, <= 1 MiB).
    pub logo: Option<String>,
    /// Hero backdrop image relative to the theme file directory (PNG/JPEG/BMP/GIF, <= 4 MiB).
    pub hero: Option<String>,
    /// Hero opacity, 0..=1 (default 0.35).
    pub hero_opacity: Option<f32>,
}

/// `[drag]` section: drag-install feel tokens. Every field is optional and
/// falls back to [`DragFeel`] defaults. Validated ranges mirror the wire
/// check in `plan::Theme::validate`.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DragFile {
    /// Icon edge in DIP; 0 follows `type.logo`. Non-zero must be 48..=320.
    pub icon_size: Option<u16>,
    /// Velocity-smoothing stiffness feeding tilt while held, 1..=4000.
    pub follow_stiffness: Option<f32>,
    /// Velocity-smoothing damping feeding tilt while held, 0..=400.
    pub follow_damping: Option<f32>,
    /// Extra scale while held, 0..=0.5.
    pub lift_scale: Option<f32>,
    /// Max lean from horizontal velocity in degrees, 0..=30.
    pub tilt_degrees: Option<f32>,
    /// Magnetism radius as a fraction of folder width, 0..=2.
    pub magnet_radius: Option<f32>,
    /// Magnet pull strength at the folder centre, 0..=1.
    pub magnet_strength: Option<f32>,
    /// Folder pulse amplitude while magnetised, 0..=0.5.
    pub pulse_amount: Option<f32>,
    /// Master idle/entrance multiplier, 0..=3 (0 = calm still poster).
    pub motion_amount: Option<f32>,
    /// Arrow artwork: `curved`, `straight`, `flow` (animated dashes) or `none`.
    pub arrow_style: Option<String>,
    /// Show the large poster title.
    pub show_title: Option<bool>,
}

impl DragFile {
    fn merge(&mut self, over: DragFile) {
        macro_rules! take {
            ($f:ident) => {
                if over.$f.is_some() {
                    self.$f = over.$f;
                }
            };
        }
        take!(icon_size);
        take!(follow_stiffness);
        take!(follow_damping);
        take!(lift_scale);
        take!(tilt_degrees);
        take!(magnet_radius);
        take!(magnet_strength);
        take!(pulse_amount);
        take!(motion_amount);
        take!(arrow_style);
        take!(show_title);
    }
}

/// `[design]` section: orthogonal design axes and readable progress pacing.
#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignFile {
    /// Composition: `auto`, `editorial`, `floating-card`, `band`, `luna-rail` or `aqua-sheet`.
    pub composition: Option<String>,
    /// Material: `auto`, `flat`, `mica`, `paper`, `frosted`, `ink` or `soft-card`.
    pub material: Option<String>,
    /// Type voice: `system-ui`, `editorial-serif`, `mono`, `condensed`, `humanist`.
    pub type_voice: Option<String>,
    /// Minimum total visible install/uninstall time in ms (0 disables pacing).
    pub min_install_ms: Option<u16>,
    /// Minimum visible time per progress stage in ms (0 disables stage dwell).
    pub min_stage_ms: Option<u16>,
}

impl DesignFile {
    pub const COMPOSITIONS: &'static [&'static str] = &[
        "auto", "editorial", "floating-card", "band", "luna-rail", "aqua-sheet", "candy-shell",
    ];
    pub const MATERIALS: &'static [&'static str] = &[
        "auto", "flat", "mica", "paper", "frosted", "ink", "soft-card",
        "aqua", "luna", "candy", "chrome", "cyber", "sticker",
    ];
    pub const TYPE_VOICES: &'static [&'static str] =
        &["system-ui", "editorial-serif", "mono", "condensed", "humanist"];
    pub const TYPE_VOICE_FAMILIES: &'static [&'static str] =
        &["", "Georgia", "Consolas", "Bahnschrift", "Segoe UI"];

    fn merge(&mut self, over: DesignFile) {
        macro_rules! take {
            ($f:ident) => {
                if over.$f.is_some() {
                    self.$f = over.$f;
                }
            };
        }
        take!(composition);
        take!(material);
        take!(type_voice);
        take!(min_install_ms);
        take!(min_stage_ms);
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChromeFile {
    pub backdrop: Option<String>,
    pub corner: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutFile {
    pub density: Option<String>,
    pub progress: Option<String>,
    pub show_brand: Option<bool>,
    pub show_medallion: Option<bool>,
    pub show_scope: Option<bool>,
    pub show_publisher: Option<bool>,
    pub button_align: Option<String>,
    /// `[width, height]` in DIP.
    pub window: Option<Vec<u16>>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentFile {
    pub card_border: Option<f32>,
    pub control_border: Option<f32>,
    pub ring_stroke: Option<f32>,
    pub ring_radius: Option<f32>,
    pub button_height: Option<f32>,
}

const COLOR_KEYS: [&str; 10] = [
    "bg",
    "surface",
    "surface_alt",
    "text",
    "muted",
    "accent",
    "border",
    "success",
    "danger",
    "on_accent",
];

/// Every shipped preset, in gallery order. Kept as TOML so a new preset is
/// data, not code. Each new preset carries a base palette plus one opposite
/// variant (`[dark]` for light styles, `[light]` for dark styles) and is
/// checked by `all_presets_resolve_and_pass_contrast`; `vivid` is a single
/// palette by design.
pub const PRESET_NAMES: &[&str] = &[
    "neutral",
    "quiet-dark",
    "vivid",
    "paper",
    "mint",
    "ocean",
    "blossom",
    "sunset",
    "midnight",
    "forest",
    "ember",
    "graphite",
    "aurora",
    // Curated design directions (data files in `src/presets/`).
    "win11", "quartz", "obsidian", "high-ink",
    "broadsheet", "linen", "colophon", "folio", "cream-ink",
    "fjord", "birch", "mist", "sage", "slate",
    "noir", "charcoal-gold", "midnight-cobalt", "velvet", "deep-teal",
    "terminal", "retro-tile", "signal", "plum", "blueprint",
    // Y2K collection (aqua / Luna / Bondi / chrome / cyber / sticker).
    "aqua", "luna", "bondi", "chrome-y2k", "cyber-y2k", "millennium",
];

/// Curated design-system presets, each a standalone TOML data file. Adding a
/// new direction means adding one file here + its id in `PRESET_NAMES`.
pub const CURATED_PRESETS: &[(&str, &str)] = &[
    ("birch", include_str!("presets/birch.toml")),
    ("blueprint", include_str!("presets/blueprint.toml")),
    ("broadsheet", include_str!("presets/broadsheet.toml")),
    ("charcoal-gold", include_str!("presets/charcoal-gold.toml")),
    ("colophon", include_str!("presets/colophon.toml")),
    ("cream-ink", include_str!("presets/cream-ink.toml")),
    ("deep-teal", include_str!("presets/deep-teal.toml")),
    ("fjord", include_str!("presets/fjord.toml")),
    ("folio", include_str!("presets/folio.toml")),
    ("high-ink", include_str!("presets/high-ink.toml")),
    ("linen", include_str!("presets/linen.toml")),
    ("midnight-cobalt", include_str!("presets/midnight-cobalt.toml")),
    ("mist", include_str!("presets/mist.toml")),
    ("noir", include_str!("presets/noir.toml")),
    ("obsidian", include_str!("presets/obsidian.toml")),
    ("plum", include_str!("presets/plum.toml")),
    ("quartz", include_str!("presets/quartz.toml")),
    ("retro-tile", include_str!("presets/retro-tile.toml")),
    ("sage", include_str!("presets/sage.toml")),
    ("signal", include_str!("presets/signal.toml")),
    ("slate", include_str!("presets/slate.toml")),
    ("terminal", include_str!("presets/terminal.toml")),
    ("velvet", include_str!("presets/velvet.toml")),
    ("win11", include_str!("presets/win11.toml")),
    ("aqua", include_str!("presets/aqua.toml")),
    ("bondi", include_str!("presets/bondi.toml")),
    ("chrome-y2k", include_str!("presets/chrome-y2k.toml")),
    ("cyber-y2k", include_str!("presets/cyber-y2k.toml")),
    ("luna", include_str!("presets/luna.toml")),
    ("millennium", include_str!("presets/millennium.toml")),
];

/// The shipped presets. Kept as TOML so a new preset is data, not code.
const PRESET_NEUTRAL: &str = r##"
[palette]
paper = "#FFFFFF"
surface = "#F4F6F9"
raised = "#E8EBF0"
ink = "#111827"
muted = "#5A6472"
line = "#D3D9E2"
brand = "system"
good = "#176B45"
bad = "#B42318"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
display_scale = 1.0
body_scale = 1.0
caption_scale = 1.0
weight_display = 600
weight_body = 400
title = 26.0
heading = 20.0
body = 14.0
caption = 11.0
button = 14.0
percent = 22.0
logo = 30.0

[space]
base = 8.0
scale = 1.0

[shape]
control = 4.0
card = 8.0

[motion]
enter_ms = 160
exit_ms = 100
curve = "ease-out"
spring_stiffness = 160.0
spring_damping = 26.0

[chrome]
backdrop = "mica"
corner = "round"

[layout]
density = "cozy"
progress = "bar"
show_brand = false
show_medallion = false
show_scope = true
show_publisher = true
button_align = "trailing"
window = [900, 560]

[components]
card_border = 1.0
control_border = 1.0
ring_stroke = 6.0
ring_radius = 56.0
button_height = 36.0

[dark]
bg = "#0B0F16"
surface = "#151B26"
surface_alt = "#1F2733"
text = "#F2F5FA"
muted = "#A7B0C0"
border = "#303A48"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#0B0F16"
"##;

const PRESET_QUIET_DARK: &str = r##"
[palette]
paper = "#0B0F16"
surface = "#151B26"
raised = "#1F2733"
ink = "#F2F5FA"
muted = "#A7B0C0"
line = "#303A48"
brand = "system"
good = "#4ADE80"
bad = "#F87171"
on_brand = "#0B0F16"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
display_scale = 1.0
body_scale = 1.0
caption_scale = 1.0
weight_display = 600
weight_body = 400
title = 26.0
heading = 20.0
body = 14.0
caption = 11.0
button = 14.0
percent = 22.0
logo = 30.0

[space]
base = 8.0
scale = 1.0

[shape]
control = 4.0
card = 8.0

[motion]
enter_ms = 140
exit_ms = 90
curve = "ease-out"
spring_stiffness = 160.0
spring_damping = 26.0

[chrome]
backdrop = "mica"
corner = "round"

[layout]
density = "cozy"
progress = "bar"
show_brand = false
show_medallion = false
show_scope = true
show_publisher = true
button_align = "trailing"
window = [900, 560]

[components]
card_border = 1.0
control_border = 1.0
ring_stroke = 6.0
ring_radius = 56.0
button_height = 36.0

[light]
bg = "#FFFFFF"
surface = "#F4F6F9"
surface_alt = "#E8EBF0"
text = "#111827"
muted = "#5A6472"
border = "#D3D9E2"
success = "#176B45"
danger = "#B42318"
on_accent = "#FFFFFF"
"##;

const PRESET_VIVID: &str = r##"
[palette]
paper = "#FFFFFF"
surface = "#F6F4FF"
raised = "#E9E4FA"
ink = "#171233"
muted = "#55507A"
line = "#D9D2F0"
brand = "#5B4BD6"
good = "#176B45"
bad = "#B42318"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
display_scale = 1.0
body_scale = 1.0
caption_scale = 1.0
weight_display = 650
weight_body = 400
title = 27.0
heading = 20.0
body = 14.0
caption = 11.0
button = 14.0
percent = 22.0
logo = 30.0

[space]
base = 8.0
scale = 1.0

[shape]
control = 6.0
card = 10.0

[motion]
enter_ms = 180
exit_ms = 110
curve = "ease-out"
spring_stiffness = 160.0
spring_damping = 26.0

[chrome]
backdrop = "mica"
corner = "round"

[layout]
density = "cozy"
progress = "bar"
show_brand = false
show_medallion = false
show_scope = true
show_publisher = true
button_align = "trailing"
window = [900, 560]

[components]
card_border = 1.0
control_border = 1.0
ring_stroke = 6.0
ring_radius = 56.0
button_height = 36.0
"##;

const PRESET_PAPER: &str = r##"
[palette]
paper = "#FAF5EC"
surface = "#FFFDF7"
raised = "#EFE4D2"
ink = "#2A2119"
muted = "#6C5A48"
line = "#E3D5BF"
brand = "#B45309"
good = "#1A7431"
bad = "#B42318"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[shape]
control = 6.0
card = 12.0

[layout]
show_medallion = true

[dark]
bg = "#17130F"
surface = "#211B15"
surface_alt = "#2D251D"
text = "#F5EDE2"
muted = "#C2B09C"
accent = "#F0A04B"
border = "#40352A"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#1B1208"
"##;

const PRESET_MINT: &str = r##"
[palette]
paper = "#F1FAF5"
surface = "#FFFFFF"
raised = "#D9F2E5"
ink = "#0F2A1F"
muted = "#3F6B58"
line = "#BFE3D1"
brand = "#0F766E"
good = "#15803D"
bad = "#B91C1C"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[shape]
control = 8.0
card = 14.0

[dark]
bg = "#081712"
surface = "#0F241C"
surface_alt = "#17352A"
text = "#E8F7EF"
muted = "#A5C8B8"
accent = "#5ED1BA"
border = "#23483B"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#06231C"
"##;

const PRESET_OCEAN: &str = r##"
[palette]
paper = "#EFF7FD"
surface = "#FFFFFF"
raised = "#D3E8F8"
ink = "#0D2436"
muted = "#3F647D"
line = "#BBD8EC"
brand = "#0369A1"
good = "#0F766E"
bad = "#B42318"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
weight_display = 650

[shape]
control = 6.0
card = 10.0

[motion]
hover_ms = 140
press_ms = 80

[dark]
bg = "#081420"
surface = "#0E2030"
surface_alt = "#16304A"
text = "#EAF4FC"
muted = "#A3BBD0"
accent = "#60B8F5"
border = "#224866"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#062033"
"##;

const PRESET_BLOSSOM: &str = r##"
[palette]
paper = "#FFF4F8"
surface = "#FFFFFF"
raised = "#FADCE8"
ink = "#3B1222"
muted = "#7C485C"
line = "#F3C6D8"
brand = "#BE185D"
good = "#15803D"
bad = "#B91C1C"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
weight_display = 650

[shape]
control = 10.0
card = 16.0

[motion]
enter_ms = 180
exit_ms = 110

[dark]
bg = "#1B0B12"
surface = "#27121C"
surface_alt = "#3A1B29"
text = "#FCEBF2"
muted = "#D8ADBF"
accent = "#F472B6"
border = "#4B2537"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#31081B"
"##;

const PRESET_SUNSET: &str = r##"
[palette]
paper = "#FFF3E6"
surface = "#FFFCF8"
raised = "#FFD9B0"
ink = "#2C1606"
muted = "#7A4A24"
line = "#F3C39A"
brand = "#C2410C"
good = "#15803D"
bad = "#991B1B"
on_brand = "#FFFFFF"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[shape]
control = 8.0
card = 14.0

[layout]
show_medallion = true

[dark]
bg = "#1A0F07"
surface = "#26170D"
surface_alt = "#382214"
text = "#FDF0E2"
muted = "#D9B696"
accent = "#FB923C"
border = "#4A2E1B"
success = "#4ADE80"
danger = "#F87171"
on_accent = "#2B1305"
"##;

const PRESET_MIDNIGHT: &str = r##"
[palette]
paper = "#080D1A"
surface = "#0F1730"
raised = "#18244A"
ink = "#EEF2FF"
muted = "#9DAAD0"
line = "#263563"
brand = "#93A5FF"
good = "#4ADE80"
bad = "#FB7185"
on_brand = "#0A1026"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
weight_display = 650

[shape]
control = 6.0
card = 12.0

[layout]
show_medallion = true

[light]
bg = "#F5F7FF"
surface = "#FFFFFF"
surface_alt = "#E4E9FB"
text = "#101A3A"
muted = "#4E5C85"
accent = "#3F51D9"
border = "#D2DBF5"
success = "#15803D"
danger = "#B91C1C"
on_accent = "#FFFFFF"
"##;

const PRESET_FOREST: &str = r##"
[palette]
paper = "#071410"
surface = "#0D211A"
raised = "#16382C"
ink = "#EAF7F0"
muted = "#9BC2B2"
line = "#21483A"
brand = "#6EE7B7"
good = "#34D399"
bad = "#F87171"
on_brand = "#06251A"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[shape]
control = 8.0
card = 14.0

[motion]
enter_ms = 150
exit_ms = 95

[light]
bg = "#F1FAF5"
surface = "#FFFFFF"
surface_alt = "#DAF0E3"
text = "#0D2419"
muted = "#45685A"
accent = "#0F766E"
border = "#BFE0D0"
success = "#15803D"
danger = "#B91C1C"
on_accent = "#FFFFFF"
"##;

const PRESET_EMBER: &str = r##"
[palette]
paper = "#150F0A"
surface = "#1F1610"
raised = "#332216"
ink = "#F7ECE2"
muted = "#C2A692"
line = "#463020"
brand = "#F5B04C"
good = "#4ADE80"
bad = "#F87171"
on_brand = "#201205"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[shape]
control = 6.0
card = 12.0

[layout]
show_medallion = true

[light]
bg = "#FFF7ED"
surface = "#FFFDF9"
surface_alt = "#FDE7CE"
text = "#2B1A0B"
muted = "#755334"
accent = "#B45309"
border = "#EBCFAE"
success = "#15803D"
danger = "#B91C1C"
on_accent = "#FFFFFF"
"##;

const PRESET_GRAPHITE: &str = r##"
[palette]
paper = "#0E1013"
surface = "#16191E"
raised = "#232830"
ink = "#F3F5F8"
muted = "#A3ACB9"
line = "#2C333D"
brand = "#F3F5F8"
good = "#4ADE80"
bad = "#F87171"
on_brand = "#14171C"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
weight_display = 700

[shape]
control = 5.0
card = 10.0

[light]
bg = "#F7F8FA"
surface = "#FFFFFF"
surface_alt = "#E9ECF0"
text = "#12151A"
muted = "#59616D"
accent = "#1F2937"
border = "#D5DAE1"
success = "#15803D"
danger = "#B91C1C"
on_accent = "#FFFFFF"
"##;

const PRESET_AURORA: &str = r##"
[palette]
paper = "#0B0A1F"
surface = "#151233"
raised = "#2A1B5C"
ink = "#F5F1FF"
muted = "#B3A6DF"
line = "#332A66"
brand = "#C084FC"
good = "#4ADE80"
bad = "#FB7185"
on_brand = "#180A2E"

[color]
bg = "{palette.paper}"
surface = "{palette.surface}"
surface_alt = "{palette.raised}"
text = "{palette.ink}"
muted = "{palette.muted}"
accent = "{palette.brand}"
border = "{palette.line}"
success = "{palette.good}"
danger = "{palette.bad}"
on_accent = "{palette.on_brand}"

[type]
weight_display = 650

[shape]
control = 8.0
card = 16.0

[motion]
enter_ms = 180
exit_ms = 110
hover_ms = 130

[layout]
show_medallion = true

[light]
bg = "#F7F4FF"
surface = "#FFFFFF"
surface_alt = "#ECE4FF"
text = "#1B123A"
muted = "#5E5285"
accent = "#7C3AED"
border = "#DCD1F5"
success = "#15803D"
danger = "#B91C1C"
on_accent = "#FFFFFF"
"##;

/// Parse a `#RRGGBB` (opaque) or `#RRGGBBAA` color.
pub fn parse_color(text: &str) -> Option<Rgba> {
    let hex = text.strip_prefix('#')?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nibble = |b: u8| -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => unreachable!(),
        }
    };
    let byte = |hi: u8, lo: u8| (nibble(hi) << 4) | nibble(lo);
    match hex.len() {
        6 => Some(Rgba([
            byte(hex.as_bytes()[0], hex.as_bytes()[1]),
            byte(hex.as_bytes()[2], hex.as_bytes()[3]),
            byte(hex.as_bytes()[4], hex.as_bytes()[5]),
            0xFF,
        ])),
        8 => Some(Rgba([
            byte(hex.as_bytes()[0], hex.as_bytes()[1]),
            byte(hex.as_bytes()[2], hex.as_bytes()[3]),
            byte(hex.as_bytes()[4], hex.as_bytes()[5]),
            byte(hex.as_bytes()[6], hex.as_bytes()[7]),
        ])),
        _ => None,
    }
}

fn linear(channel: u8) -> f32 {
    let c = channel as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(c: Rgba) -> f32 {
    0.2126 * linear(c.0[0]) + 0.7152 * linear(c.0[1]) + 0.0722 * linear(c.0[2])
}

fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (hi, lo) = (
        luminance(a).max(luminance(b)),
        luminance(a).min(luminance(b)),
    );
    (hi + 0.05) / (lo + 0.05)
}

fn merge(base: ThemeFile, over: ThemeFile) -> ThemeFile {
    fn map(
        base: Option<BTreeMap<String, String>>,
        over: Option<BTreeMap<String, String>>,
    ) -> Option<BTreeMap<String, String>> {
        match (base, over) {
            (None, None) => None,
            (Some(mut b), Some(o)) => {
                b.extend(o);
                Some(b)
            }
            (a, b) => a.or(b),
        }
    }
    let c = match (base.color, over.color) {
        (None, None) => None,
        (Some(mut b), Some(o)) => {
            macro_rules! ov {
                ($f:ident) => {
                    if o.$f.is_some() {
                        b.$f = o.$f.clone();
                    }
                };
            }
            ov!(bg);
            ov!(surface);
            ov!(surface_alt);
            ov!(text);
            ov!(muted);
            ov!(accent);
            ov!(border);
            ov!(success);
            ov!(danger);
            ov!(on_accent);
            Some(b)
        }
        (a, b) => a.or(b),
    };
    let t = match (base.typography, over.typography) {
        (None, None) => None,
        (Some(mut b), Some(o)) => {
            macro_rules! ov {
                ($f:ident) => {
                    if o.$f.is_some() {
                        b.$f = o.$f.clone();
                    }
                };
            }
            ov!(family);
            ov!(display_scale);
            ov!(body_scale);
            ov!(caption_scale);
            ov!(weight_display);
            ov!(weight_body);
            ov!(title);
            ov!(heading);
            ov!(body);
            ov!(caption);
            ov!(button);
            ov!(percent);
            ov!(logo);
            Some(b)
        }
        (a, b) => a.or(b),
    };
    let (mut s_base, mut s_over) = (base.space, over.space);
    if let (Some(b), Some(o)) = (&mut s_base, &mut s_over) {
        if o.base.is_some() {
            b.base = o.base;
        }
        if o.scale.is_some() {
            b.scale = o.scale;
        }
    }
    let (mut sh_base, mut sh_over) = (base.shape, over.shape);
    if let (Some(b), Some(o)) = (&mut sh_base, &mut sh_over) {
        if o.control.is_some() {
            b.control = o.control;
        }
        if o.card.is_some() {
            b.card = o.card;
        }
    }
    let (mut m_base, mut m_over) = (base.motion, over.motion);
    if let (Some(b), Some(o)) = (&mut m_base, &mut m_over) {
        if o.enter_ms.is_some() {
            b.enter_ms = o.enter_ms;
        }
        if o.exit_ms.is_some() {
            b.exit_ms = o.exit_ms;
        }
        if o.curve.is_some() {
            b.curve = o.curve.clone();
        }
        if o.spring_stiffness.is_some() {
            b.spring_stiffness = o.spring_stiffness;
        }
        if o.spring_damping.is_some() {
            b.spring_damping = o.spring_damping;
        }
        if o.hover_ms.is_some() {
            b.hover_ms = o.hover_ms;
        }
        if o.press_ms.is_some() {
            b.press_ms = o.press_ms;
        }
        if o.stagger_ms.is_some() {
            b.stagger_ms = o.stagger_ms;
        }
        if o.progress_ms.is_some() {
            b.progress_ms = o.progress_ms;
        }
        if o.progress_curve.is_some() {
            b.progress_curve = o.progress_curve.clone();
        }
    }
    let (mut ch_base, mut ch_over) = (base.chrome, over.chrome);
    if let (Some(b), Some(o)) = (&mut ch_base, &mut ch_over) {
        if o.backdrop.is_some() {
            b.backdrop = o.backdrop.clone();
        }
        if o.corner.is_some() {
            b.corner = o.corner.clone();
        }
    }
    let (mut l_base, mut l_over) = (base.layout, over.layout);
    if let (Some(b), Some(o)) = (&mut l_base, &mut l_over) {
        if o.density.is_some() {
            b.density = o.density.clone();
        }
        if o.progress.is_some() {
            b.progress = o.progress.clone();
        }
        if o.show_brand.is_some() {
            b.show_brand = o.show_brand;
        }
        if o.show_medallion.is_some() {
            b.show_medallion = o.show_medallion;
        }
        if o.show_scope.is_some() {
            b.show_scope = o.show_scope;
        }
        if o.show_publisher.is_some() {
            b.show_publisher = o.show_publisher;
        }
        if o.button_align.is_some() {
            b.button_align = o.button_align.clone();
        }
        if o.window.is_some() {
            b.window = o.window.clone();
        }
    }
    let (mut cp_base, mut cp_over) = (base.components, over.components);
    if let (Some(b), Some(o)) = (&mut cp_base, &mut cp_over) {
        if o.card_border.is_some() {
            b.card_border = o.card_border;
        }
        if o.control_border.is_some() {
            b.control_border = o.control_border;
        }
        if o.ring_stroke.is_some() {
            b.ring_stroke = o.ring_stroke;
        }
        if o.ring_radius.is_some() {
            b.ring_radius = o.ring_radius;
        }
        if o.button_height.is_some() {
            b.button_height = o.button_height;
        }
    }
    let (mut dr_base, mut dr_over) = (base.drag, over.drag);
    if let (Some(b), Some(o)) = (&mut dr_base, &mut dr_over) {
        b.merge(o.clone());
    }
    let (mut de_base, mut de_over) = (base.design, over.design);
    if let (Some(b), Some(o)) = (&mut de_base, &mut de_over) {
        b.merge(o.clone());
    }
    let (mut br_base, mut br_over) = (base.branding, over.branding);
    if let (Some(b), Some(o)) = (&mut br_base, &mut br_over) {
        if o.logo.is_some() {
            b.logo = o.logo.clone();
        }
        if o.hero.is_some() {
            b.hero = o.hero.clone();
        }
        if o.hero_opacity.is_some() {
            b.hero_opacity = o.hero_opacity;
        }
    }
    ThemeFile {
        preset: None,
        palette: map(base.palette, over.palette),
        color: c,
        typography: t,
        // The merge above writes the override's present fields into the base
        // value, so the base (when present) already holds the fully merged
        // result. Picking `over` first would silently drop the preset's other
        // fields for partial `[space]`, `[shape]`, `[motion]`, ... tables.
        space: s_base.or(s_over),
        shape: sh_base.or(sh_over),
        motion: m_base.or(m_over),
        chrome: ch_base.or(ch_over),
        layout: l_base.or(l_over),
        components: cp_base.or(cp_over),
        branding: br_base.or(br_over),
        drag: dr_base.or(dr_over),
        design: de_base.or(de_over),
        light: map(base.light, over.light),
        dark: map(base.dark, over.dark),
    }
}

fn check_range(issues: &mut Vec<String>, file: &str, key: &str, value: f32, lo: f32, hi: f32) {
    if !value.is_finite() {
        issues.push(format!("{file}: {key}: must be a finite number"));
    } else if value < lo || value > hi {
        issues.push(format!(
            "{file}: {key}: {value} is outside the allowed range {lo}..={hi}"
        ));
    }
}

fn preset_file(name: &str, file: &str) -> Result<ThemeFile> {
    let text = match name {
        "neutral" => PRESET_NEUTRAL,
        "quiet-dark" => PRESET_QUIET_DARK,
        "vivid" => PRESET_VIVID,
        "paper" => PRESET_PAPER,
        "mint" => PRESET_MINT,
        "ocean" => PRESET_OCEAN,
        "blossom" => PRESET_BLOSSOM,
        "sunset" => PRESET_SUNSET,
        "midnight" => PRESET_MIDNIGHT,
        "forest" => PRESET_FOREST,
        "ember" => PRESET_EMBER,
        "graphite" => PRESET_GRAPHITE,
        "aurora" => PRESET_AURORA,
        other => {
            if let Some((_, text)) = CURATED_PRESETS.iter().find(|(id, _)| *id == other) {
                return parse_theme(text, file);
            }
            let known = PRESET_NAMES
                .iter()
                .map(|n| format!("`{n}`"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(FormatError::Manifest(format!(
                "{file}: preset: `{other}` is not one of {known}"
            )));
        }
    };
    parse_theme(text, file)
}

fn resolve_alias(
    value: &str,
    palette: &BTreeMap<String, String>,
    colors: &BTreeMap<String, String>,
    seen: &mut Vec<String>,
    field: &str,
) -> Result<String> {
    let value = value.trim();
    if !(value.starts_with('{') && value.ends_with('}')) {
        return Ok(value.to_string());
    }
    let full_path = &value[1..value.len() - 1];
    let (path, from_colors) = match full_path.strip_prefix("color.") {
        Some(rest) => (rest, true),
        None => (
            full_path.strip_prefix("palette.").unwrap_or(full_path),
            false,
        ),
    };
    if seen.iter().any(|p| p == path) {
        return Err(FormatError::Manifest(format!(
            "{field}: circular token alias {{{full_path}}}"
        )));
    }
    let raw = if from_colors {
        colors.get(path)
    } else {
        palette.get(path).or_else(|| colors.get(path))
    }
    .ok_or_else(|| FormatError::Manifest(format!("{field}: unknown token {{{full_path}}}")))?
    .clone();
    seen.push(path.to_string());
    let out = resolve_alias(&raw, palette, colors, seen, field)?;
    seen.pop();
    Ok(out)
}

fn color_value(raw: &str, field: &str, file: &str) -> Result<Rgba> {
    if raw == "system" {
        return Ok(Rgba::SYSTEM_ACCENT);
    }
    parse_color(raw).ok_or_else(|| {
        FormatError::Manifest(format!(
            "{file}: {field}: `{raw}` is not `#RRGGBB`, `#RRGGBBAA` or `system`"
        ))
    })
}

fn semantic_map(colors: Option<&ColorFile>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(c) = colors else { return map };
    macro_rules! put {
        ($f:ident) => {
            if let Some(v) = &c.$f {
                map.insert(stringify!($f).to_string(), v.clone());
            }
        };
    }
    put!(bg);
    put!(surface);
    put!(surface_alt);
    put!(text);
    put!(muted);
    put!(accent);
    put!(border);
    put!(success);
    put!(danger);
    put!(on_accent);
    map
}

fn resolved_colors(
    entries: &BTreeMap<String, String>,
    palette: &BTreeMap<String, String>,
    semantic: &BTreeMap<String, String>,
    file: &str,
) -> Result<Colors> {
    let mut values = Vec::with_capacity(10);
    for key in COLOR_KEYS {
        let raw = entries.get(key).ok_or_else(|| {
            FormatError::Manifest(format!("{file}: color.{key}: missing required token"))
        })?;
        let resolved = resolve_alias(
            raw,
            palette,
            semantic,
            &mut Vec::new(),
            &format!("color.{key}"),
        )?;
        values.push(color_value(&resolved, &format!("color.{key}"), file)?);
    }
    Ok(Colors {
        bg: values[0],
        surface: values[1],
        surface_alt: values[2],
        text: values[3],
        muted: values[4],
        accent: values[5],
        border: values[6],
        success: values[7],
        danger: values[8],
        on_accent: values[9],
    })
}

impl ThemeFile {
    /// Resolve every token to final values. All problems are reported together.
    /// Branding image paths are validated for shape but not read from disk.
    pub fn resolve(&self, file: &str) -> Result<Theme> {
        self.resolve_in(file, None)
    }

    /// Resolve tokens and load branding images relative to `base`
    /// (the directory containing the theme file).
    pub fn resolve_in(&self, file: &str, base_dir: Option<&Path>) -> Result<Theme> {
        let name = self.preset.as_deref().unwrap_or("neutral");
        let base = preset_file(name, file)?;
        let merged = merge(base, self.clone());
        let mut issues = Vec::new();

        let palette = merged.palette.clone().unwrap_or_default();
        let semantic = semantic_map(merged.color.as_ref());
        let colors = resolved_colors(&semantic, &palette, &semantic, file)?;

        let variant = |over: &Option<BTreeMap<String, String>>| -> Result<Option<Colors>> {
            let Some(over) = over else { return Ok(None) };
            for key in over.keys() {
                if !COLOR_KEYS.contains(&key.as_str()) {
                    return Err(FormatError::Manifest(format!(
                        "{file}: variant: unknown color token `{key}`"
                    )));
                }
            }
            let mut entries = semantic.clone();
            for (k, v) in over {
                entries.insert(k.clone(), v.clone());
            }
            resolved_colors(&entries, &palette, &semantic, file).map(Some)
        };
        let light = variant(&merged.light)?;
        let dark = variant(&merged.dark)?;

        let t = merged.typography.unwrap_or_default();
        let num = |issues: &mut Vec<String>, key: &str, v: f32, lo: f32, hi: f32| {
            check_range(issues, file, key, v, lo, hi);
        };
        let display_scale = t.display_scale.unwrap_or(1.0);
        let body_scale = t.body_scale.unwrap_or(1.0);
        let caption_scale = t.caption_scale.unwrap_or(1.0);
        num(&mut issues, "type.display_scale", display_scale, 0.5, 4.0);
        num(&mut issues, "type.body_scale", body_scale, 0.5, 4.0);
        num(&mut issues, "type.caption_scale", caption_scale, 0.5, 4.0);
        let weight_display = t.weight_display.unwrap_or(600);
        let weight_body = t.weight_body.unwrap_or(400);
        for (key, w) in [
            ("type.weight_display", weight_display),
            ("type.weight_body", weight_body),
        ] {
            if !(100..=999).contains(&w) {
                issues.push(format!("{file}: {key}: {w} is outside 100..=999"));
            }
        }
        let sizes = [
            t.title.unwrap_or(26.0),
            t.heading.unwrap_or(20.0),
            t.body.unwrap_or(14.0),
            t.caption.unwrap_or(11.0),
            t.button.unwrap_or(14.0),
            t.percent.unwrap_or(22.0),
            t.logo.unwrap_or(30.0),
        ];
        for (key, v) in [
            "title", "heading", "body", "caption", "button", "percent", "logo",
        ]
        .iter()
        .zip(sizes)
        {
            num(&mut issues, &format!("type.{key}"), v, 6.0, 96.0);
        }

        let s = merged.space.unwrap_or_default();
        let base = s.base.unwrap_or(8.0);
        let scale = s.scale.unwrap_or(1.0);
        num(&mut issues, "space.base", base, 0.0, 64.0);
        num(&mut issues, "space.scale", scale, 0.0, 64.0);
        let sh = merged.shape.unwrap_or_default();
        let control = sh.control.unwrap_or(4.0);
        let card = sh.card.unwrap_or(8.0);
        num(&mut issues, "shape.control", control, 0.0, 64.0);
        num(&mut issues, "shape.card", card, 0.0, 64.0);

        let cp = merged.components.unwrap_or_default();
        let comps = [
            cp.card_border.unwrap_or(1.0),
            cp.control_border.unwrap_or(1.0),
            cp.ring_stroke.unwrap_or(6.0),
            cp.ring_radius.unwrap_or(56.0),
            cp.button_height.unwrap_or(36.0),
        ];
        for (key, v) in [
            "components.card_border",
            "components.control_border",
            "components.ring_stroke",
            "components.ring_radius",
            "components.button_height",
        ]
        .iter()
        .zip(comps)
        {
            num(&mut issues, key, v, 0.0, 128.0);
        }

        let m = merged.motion.unwrap_or_default();
        let enter_ms = m.enter_ms.unwrap_or(160);
        let exit_ms = m.exit_ms.unwrap_or(100);
        for (key, v) in [("motion.enter_ms", enter_ms), ("motion.exit_ms", exit_ms)] {
            if v > 10_000 {
                issues.push(format!("{file}: {key}: {v} is outside 0..=10000"));
            }
        }
        let curve_of = |raw: Option<&str>, key: &str, issues: &mut Vec<String>| -> Curve {
            match raw.unwrap_or("ease-out") {
                "ease-out" => Curve::EaseOut,
                "ease-in" => Curve::EaseIn,
                "ease-in-out" => Curve::EaseInOut,
                "linear" => Curve::Linear,
                "spring" => Curve::Spring,
                other => {
                    issues.push(format!(
                        "{file}: {key}: `{other}` is not `ease-out`, `ease-in`, `ease-in-out`, `linear` or `spring`"
                    ));
                    Curve::EaseOut
                }
            }
        };
        let curve = curve_of(m.curve.as_deref(), "motion.curve", &mut issues);
        let stiffness = m.spring_stiffness.unwrap_or(160.0);
        let damping = m.spring_damping.unwrap_or(26.0);
        num(
            &mut issues,
            "motion.spring_stiffness",
            stiffness,
            1.0,
            2000.0,
        );
        num(&mut issues, "motion.spring_damping", damping, 0.0, 200.0);

        let hover_ms = m.hover_ms.unwrap_or(Motion::DEFAULT_HOVER_MS);
        let press_ms = m.press_ms.unwrap_or(Motion::DEFAULT_PRESS_MS);
        let stagger_ms = m.stagger_ms.unwrap_or(Motion::DEFAULT_STAGGER_MS);
        let progress_ms = m.progress_ms.unwrap_or(Motion::DEFAULT_PROGRESS_MS);
        for (key, v) in [
            ("motion.hover_ms", hover_ms),
            ("motion.press_ms", press_ms),
            ("motion.stagger_ms", stagger_ms),
            ("motion.progress_ms", progress_ms),
        ] {
            if v > 10_000 {
                issues.push(format!("{file}: {key}: {v} is outside 0..=10000"));
            }
        }
        let progress_curve = curve_of(
            Some(m.progress_curve.as_deref().unwrap_or("spring")),
            "motion.progress_curve",
            &mut issues,
        );

        let br = merged.branding.clone().unwrap_or_default();
        let mut branding = Branding::default();
        branding.hero_opacity = br.hero_opacity.unwrap_or(Branding::DEFAULT_HERO_OPACITY);
        num(
            &mut issues,
            "branding.hero_opacity",
            branding.hero_opacity,
            0.0,
            1.0,
        );
        for (key, path, max, slot) in [
            (
                "branding.logo",
                br.logo.as_deref(),
                Branding::MAX_LOGO_BYTES,
                0u8,
            ),
            (
                "branding.hero",
                br.hero.as_deref(),
                Branding::MAX_HERO_BYTES,
                1u8,
            ),
        ] {
            let Some(path) = path.map(str::trim).filter(|p| !p.is_empty()) else {
                continue;
            };
            if !is_safe_theme_asset_path(path) {
                issues.push(format!(
                    "{file}: {key}: `{path}` must be a relative path inside the project (no `..` or drive prefix)"
                ));
                continue;
            }
            let Some(base_dir) = base_dir else { continue };
            let full = base_dir.join(path.replace('/', std::path::MAIN_SEPARATOR_STR));
            let meta = match std::fs::metadata(&full) {
                Ok(m) if m.is_file() => m,
                Ok(_) => {
                    issues.push(format!("{file}: {key}: `{path}` is not a file"));
                    continue;
                }
                Err(e) => {
                    issues.push(format!("{file}: {key}: cannot read `{path}`: {e}"));
                    continue;
                }
            };
            if meta.len() > max as u64 {
                issues.push(format!(
                    "{file}: {key}: `{path}` is {} bytes (maximum {max})",
                    meta.len()
                ));
                continue;
            }
            let bytes = match std::fs::read(&full) {
                Ok(b) => b,
                Err(e) => {
                    issues.push(format!("{file}: {key}: cannot read `{path}`: {e}"));
                    continue;
                }
            };
            if bytes.is_empty() || !image_magic_ok(&bytes) {
                issues.push(format!(
                    "{file}: {key}: `{path}` is not a PNG, JPEG, BMP or GIF image"
                ));
                continue;
            }
            if slot == 0 {
                branding.logo = bytes;
            } else {
                branding.hero = bytes;
            }
        }

        let ch = merged.chrome.unwrap_or_default();
        let backdrop = match ch.backdrop.as_deref().unwrap_or("mica") {
            "solid" => Backdrop::Solid,
            "gradient" => Backdrop::Gradient,
            "mica" => Backdrop::Mica,
            "acrylic" => Backdrop::Acrylic,
            other => {
                issues.push(format!(
                    "{file}: chrome.backdrop: `{other}` is not `solid`, `gradient`, `mica` or `acrylic`"
                ));
                Backdrop::Solid
            }
        };
        let corner = match ch.corner.as_deref().unwrap_or("round") {
            "square" => Corner::Square,
            "round" => Corner::Round,
            other => {
                issues.push(format!(
                    "{file}: chrome.corner: `{other}` is not `square` or `round`"
                ));
                Corner::Square
            }
        };

        let l = merged.layout.unwrap_or_default();
        let density = match l.density.as_deref().unwrap_or("cozy") {
            "compact" => 0,
            "cozy" => 1,
            "relaxed" => 2,
            other => {
                issues.push(format!(
                    "{file}: layout.density: `{other}` is not `compact`, `cozy` or `relaxed`"
                ));
                1
            }
        };
        let progress_style = match l.progress.as_deref().unwrap_or("bar") {
            "bar" => 1,
            "ring" => 0,
            other => {
                issues.push(format!(
                    "{file}: layout.progress: `{other}` is not `bar` or `ring`"
                ));
                1
            }
        };
        let button_align = match l.button_align.as_deref().unwrap_or("trailing") {
            "trailing" => 0,
            "center" => 1,
            other => {
                issues.push(format!(
                    "{file}: layout.button_align: `{other}` is not `trailing` or `center`"
                ));
                0
            }
        };
        let window = l.window.unwrap_or_else(|| vec![900, 560]);
        if window.len() != 2
            || !(640..=4096).contains(&window[0])
            || !(480..=4096).contains(&window[1])
        {
            issues.push(format!(
                "{file}: layout.window: expected `[width, height]` with width 640..=4096 and height 480..=4096"
            ));
        }

        // [design]: orthogonal axes + readable progress pacing.
        let df_design = merged.design.unwrap_or_default();
        let enum_index = |issues: &mut Vec<String>, key: &str, val: Option<&str>, names: &[&str]| -> u16 {
            match val {
                None => 0,
                Some(s) => match names.iter().position(|n| *n == s) {
                    Some(i) => i as u16,
                    None => {
                        issues.push(format!("{file}: {key}: `{s}` is not one of {}", names.join(", ")));
                        0
                    }
                },
            }
        };
        let mut design = crate::plan::Design::default();
        design.composition = enum_index(
            &mut issues, "design.composition", df_design.composition.as_deref(),
            DesignFile::COMPOSITIONS,
        );
        design.material = enum_index(
            &mut issues, "design.material", df_design.material.as_deref(),
            DesignFile::MATERIALS,
        );
        design.type_voice = enum_index(
            &mut issues, "design.type_voice", df_design.type_voice.as_deref(),
            DesignFile::TYPE_VOICES,
        );
        for (key, value) in [
            ("design.min_install_ms", df_design.min_install_ms),
            ("design.min_stage_ms", df_design.min_stage_ms),
        ] {
            if let Some(v) = value {
                if v > crate::plan::Design::MAX_PACING_MS {
                    issues.push(format!(
                        "{file}: {key}: {v} is outside 0..={}",
                        crate::plan::Design::MAX_PACING_MS
                    ));
                }
            }
        }
        design.min_install_ms = df_design.min_install_ms;
        design.min_stage_ms = df_design.min_stage_ms;

        let df = merged.drag.unwrap_or_default();
        let mut drag = DragFeel::default();
        drag.icon_size = df.icon_size.unwrap_or(DragFeel::DEFAULT_ICON_SIZE);
        if !(drag.icon_size == 0 || (48..=320).contains(&drag.icon_size)) {
            issues.push(format!(
                "{file}: drag.icon_size: {} is outside 0 or 48..=320",
                drag.icon_size
            ));
        }
        drag.follow_stiffness = df.follow_stiffness.unwrap_or(DragFeel::DEFAULT_FOLLOW_STIFFNESS);
        num(&mut issues, "drag.follow_stiffness", drag.follow_stiffness, 1.0, 4000.0);
        drag.follow_damping = df.follow_damping.unwrap_or(DragFeel::DEFAULT_FOLLOW_DAMPING);
        num(&mut issues, "drag.follow_damping", drag.follow_damping, 0.0, 400.0);
        drag.lift_scale = df.lift_scale.unwrap_or(DragFeel::DEFAULT_LIFT_SCALE);
        num(&mut issues, "drag.lift_scale", drag.lift_scale, 0.0, 0.5);
        drag.tilt_degrees = df.tilt_degrees.unwrap_or(DragFeel::DEFAULT_TILT_DEGREES);
        num(&mut issues, "drag.tilt_degrees", drag.tilt_degrees, 0.0, 30.0);
        drag.magnet_radius = df.magnet_radius.unwrap_or(DragFeel::DEFAULT_MAGNET_RADIUS);
        num(&mut issues, "drag.magnet_radius", drag.magnet_radius, 0.0, 2.0);
        drag.magnet_strength = df.magnet_strength.unwrap_or(DragFeel::DEFAULT_MAGNET_STRENGTH);
        num(&mut issues, "drag.magnet_strength", drag.magnet_strength, 0.0, 1.0);
        drag.pulse_amount = df.pulse_amount.unwrap_or(DragFeel::DEFAULT_PULSE_AMOUNT);
        num(&mut issues, "drag.pulse_amount", drag.pulse_amount, 0.0, 0.5);
        drag.motion_amount = df.motion_amount.unwrap_or(DragFeel::DEFAULT_MOTION_AMOUNT);
        num(&mut issues, "drag.motion_amount", drag.motion_amount, 0.0, 3.0);
        drag.arrow_style = match df.arrow_style.as_deref().unwrap_or("flow") {
            "curved" => 0,
            "straight" => 1,
            "flow" => 2,
            "none" => 3,
            other => {
                issues.push(format!(
                    "{file}: drag.arrow_style: `{other}` is not `curved`, `straight`, `flow` or `none`"
                ));
                DragFeel::DEFAULT_ARROW_STYLE
            }
        };
        drag.show_title = df.show_title.unwrap_or(true);

        // WCAG 2.2 AA: 4.5:1 for body text, 3:1 for large text and UI components.
        // System accents are resolved by the OS at runtime and cannot be checked here.
        let mut check_pair = |label: &str, a: Rgba, b: Rgba, minimum: f32| {
            if a.is_system_accent() || b.is_system_accent() {
                return;
            }
            let ratio = contrast(a, b);
            if ratio < minimum {
                issues.push(format!(
                    "{file}: {label}: contrast {ratio:.2}:1 is below {minimum:.1}:1"
                ));
            }
        };
        check_pair(
            "color.text on color.surface",
            colors.text,
            colors.surface,
            4.5,
        );
        check_pair(
            "color.muted on color.surface",
            colors.muted,
            colors.surface,
            4.5,
        );
        check_pair(
            "color.on_accent on color.accent",
            colors.on_accent,
            colors.accent,
            4.5,
        );
        if let Some(l) = light {
            check_pair("light.text on light.surface", l.text, l.surface, 4.5);
            check_pair("light.muted on light.surface", l.muted, l.surface, 4.5);
            check_pair("light.on_accent on light.accent", l.on_accent, l.accent, 4.5);
        }
        if let Some(d) = dark {
            check_pair("dark.text on dark.surface", d.text, d.surface, 4.5);
            check_pair("dark.muted on dark.surface", d.muted, d.surface, 4.5);
            check_pair("dark.on_accent on dark.accent", d.on_accent, d.accent, 4.5);
        }

        if !issues.is_empty() {
            return Err(FormatError::Manifest(issues.join("\n")));
        }

        Ok(Theme {
            colors,
            radii: Radii { control, card },
            spacing: Spacing { base, scale },
            typography: Typography {
                family: t.family.unwrap_or_else(|| {
                    DesignFile::TYPE_VOICE_FAMILIES
                        .get(design.type_voice as usize)
                        .copied()
                        .unwrap_or("")
                        .to_string()
                }),
                display_scale,
                body_scale,
                caption_scale,
                weight_display,
                weight_body,
            },
            motion: Motion {
                enter_ms,
                exit_ms,
                curve,
                spring_stiffness: stiffness,
                spring_damping: damping,
                hover_ms,
                press_ms,
                stagger_ms,
                progress_ms,
                progress_curve,
            },
            chrome: Chrome { backdrop, corner },
            assets: Assets::default(),
            branding,
            light,
            dark,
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
                density,
                progress_style,
                show_brand: l.show_brand.unwrap_or(false),
                show_medallion: l.show_medallion.unwrap_or(false),
                show_scope: l.show_scope.unwrap_or(true),
                show_publisher: l.show_publisher.unwrap_or(true),
                button_align,
                window_width: window[0],
                window_height: window[1],
            },
            components: Components {
                card_border: comps[0],
                control_border: comps[1],
                ring_stroke: comps[2],
                ring_radius: comps[3],
                button_height: comps[4],
            },
            drag,
            design,
        })
    }
}

/// Parse theme TOML text. `file` is used in error messages.
pub fn parse_theme(text: &str, file: &str) -> Result<ThemeFile> {
    toml::from_str::<ThemeFile>(text).map_err(|e| toml_error(file, &e))
}

fn is_safe_theme_asset_path(path: &str) -> bool {
    if path.contains('\0') || path.starts_with('/') || path.starts_with('\\') || path.contains(':')
    {
        return false;
    }
    let mut any = false;
    for segment in path.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => return false,
            _ => any = true,
        }
    }
    any
}

/// Read, parse, and resolve a theme file. Branding image paths are read
/// relative to the directory containing the theme file.
pub fn load_theme(path: &Path) -> Result<Theme> {
    let file = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|e| FormatError::Io {
        path: file.clone(),
        message: e.to_string(),
    })?;
    let base = path.parent().filter(|p| !p.as_os_str().is_empty());
    parse_theme(&text, &file)?.resolve_in(&file, base)
}

/// Minimal theme used by fixtures and `xwi new`. Kept for compatibility with
/// older tests that imported this constant by name.
pub const AURORA_TOML: &str = "preset = \"neutral\"\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_preset_is_a_light_flat_palette() {
        let theme = parse_theme(AURORA_TOML, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap();
        assert_eq!(theme.colors.bg, Rgba([0xFF, 0xFF, 0xFF, 0xFF]));
        assert_eq!(theme.colors.text, Rgba([0x11, 0x18, 0x27, 0xFF]));
        assert!(theme.colors.accent.is_system_accent());
        assert_eq!(theme.layout.progress_style, 1);
        assert!(!theme.layout.show_brand);
        assert!(theme.dark.is_some());
        theme.validate().unwrap();
    }

    #[test]
    fn all_presets_resolve_and_pass_contrast() {
        for name in PRESET_NAMES {
            let text = format!("preset = \"{name}\"\n");
            let theme = parse_theme(&text, "theme.toml")
                .unwrap()
                .resolve("theme.toml")
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            theme.validate().unwrap_or_else(|e| panic!("{name}: {e}"));
            if *name == "vivid" || CURATED_PRESETS.iter().any(|(id, _)| *id == *name) {
                // Single-palette directions intentionally keep their own
                // mood on every OS mode (like `vivid`); variants are optional
                // and, when present, must pass the AA checks inside resolve().
                assert!(!(theme.light.is_some() && theme.dark.is_some()), "{name}");
            } else {
                assert!(
                    theme.light.is_some() != theme.dark.is_some(),
                    "{name}: expected exactly one opposite-mode variant"
                );
            }
        }
        let err = parse_theme("preset = \"nope\"", "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("`aurora`") && err.contains("`paper`"), "{err}");
    }

    #[test]
    fn aliases_resolve_and_cycles_are_errors() {
        let text = r##"
preset = "neutral"
[palette]
paper = "#FFFFFF"
[color]
bg = "{palette.paper}"
"##;
        let theme = parse_theme(text, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap();
        assert_eq!(theme.colors.bg, Rgba([0xFF, 0xFF, 0xFF, 0xFF]));

        let cycle = r##"
preset = "neutral"
[color]
bg = "{color.surface}"
surface = "{color.bg}"
"##;
        let err = parse_theme(cycle, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("circular token alias"), "{err}");
    }

    #[test]
    fn variant_overrides_produce_a_dark_palette() {
        let theme = parse_theme(AURORA_TOML, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap();
        let dark = theme.dark.unwrap();
        assert_eq!(dark.bg, Rgba([0x0B, 0x0F, 0x16, 0xFF]));
        assert_ne!(dark.text, theme.colors.text);
        assert_eq!(theme.light, None);
    }

    #[test]
    fn contrast_gate_rejects_low_contrast() {
        let text = r##"
preset = "neutral"
[color]
text = "#EEEEEE"
surface = "#FFFFFF"
"##;
        let err = parse_theme(text, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("contrast"), "{err}");
        assert!(err.contains("4.5:1"), "{err}");
    }

    #[test]
    fn unknown_key_names_the_file_and_key() {
        let err = parse_theme("preset = \"neutral\"\ncornder = 1", "theme.toml")
            .unwrap_err()
            .to_string();
        assert!(err.contains("theme.toml"), "{err}");
        assert!(err.contains("cornder"), "{err}");
    }

    #[test]
    fn partial_override_tables_keep_preset_values() {
        let text = r##"
preset = "quiet-dark"
[motion]
enter_ms = 220
[layout]
density = "relaxed"
[components]
ring_radius = 40.0
"##;
        let theme = parse_theme(text, "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap();
        assert_eq!(theme.motion.enter_ms, 220);
        assert_eq!(theme.motion.exit_ms, 90);
        assert_eq!(theme.motion.curve, Curve::EaseOut);
        assert_eq!(theme.motion.spring_stiffness, 160.0);
        assert_eq!(theme.motion.spring_damping, 26.0);
        assert_eq!(theme.layout.density, 2);
        assert_eq!(theme.layout.progress_style, 1);
        assert_eq!(theme.layout.window_width, 900);
        assert_eq!(theme.layout.window_height, 560);
        assert_eq!(theme.components.ring_radius, 40.0);
        assert_eq!(theme.components.button_height, 36.0);
    }

    #[test]
    fn invalid_window_is_a_validation_error_not_a_panic() {
        for bad in [
            "window = []",
            "window = [900]",
            "window = [320, 200]",
            "window = [900, 560, 1]",
        ] {
            let text = format!("preset = \"neutral\"\n[layout]\n{bad}\n");
            let parsed = parse_theme(&text, "theme.toml").unwrap();
            let err = parsed.resolve("theme.toml").unwrap_err().to_string();
            assert!(err.contains("layout.window"), "{bad}: {err}");
        }
    }

    #[test]
    fn branding_and_motion_extras_resolve_relative_to_theme_file() {
        let dir = tempfile::tempdir().unwrap();
        let assets = dir.path().join("assets");
        std::fs::create_dir_all(&assets).unwrap();
        let logo = b"\x89PNG\r\n\x1a\nlogo-data".to_vec();
        let hero = b"\xff\xd8\xffhero-data".to_vec();
        std::fs::write(assets.join("logo.png"), &logo).unwrap();
        std::fs::write(assets.join("hero.jpg"), &hero).unwrap();
        let text = r##"
preset = "neutral"
[motion]
curve = "ease-in-out"
hover_ms = 180
press_ms = 60
stagger_ms = 30
progress_ms = 480
progress_curve = "linear"
[branding]
logo = "assets/logo.png"
hero = "assets/hero.jpg"
hero_opacity = 0.5
"##;
        let theme = parse_theme(text, "theme.toml")
            .unwrap()
            .resolve_in("theme.toml", Some(dir.path()))
            .unwrap();
        assert_eq!(theme.motion.curve, Curve::EaseInOut);
        assert_eq!(theme.motion.hover_ms, 180);
        assert_eq!(theme.motion.press_ms, 60);
        assert_eq!(theme.motion.stagger_ms, 30);
        assert_eq!(theme.motion.progress_ms, 480);
        assert_eq!(theme.motion.progress_curve, Curve::Linear);
        assert_eq!(theme.branding.logo, logo);
        assert_eq!(theme.branding.hero, hero);
        assert_eq!(theme.branding.hero_opacity, 0.5);
        theme.validate().unwrap();

        let defaults = parse_theme("preset = \"neutral\"\n", "theme.toml")
            .unwrap()
            .resolve("theme.toml")
            .unwrap();
        assert!(defaults.branding.logo.is_empty());
        assert!(defaults.branding.hero.is_empty());
        assert_eq!(
            defaults.branding.hero_opacity,
            Branding::DEFAULT_HERO_OPACITY
        );
        assert_eq!(defaults.motion.hover_ms, Motion::DEFAULT_HOVER_MS);
        assert_eq!(defaults.motion.progress_curve, Curve::Spring);
    }

    #[test]
    fn branding_rejects_missing_unsafe_bad_and_oversized_images() {
        let dir = tempfile::tempdir().unwrap();
        let base = Some(dir.path());
        let resolve_err = |text: &str, base: Option<&Path>| {
            parse_theme(text, "theme.toml")
                .unwrap()
                .resolve_in("theme.toml", base)
                .unwrap_err()
                .to_string()
        };

        let missing = resolve_err("[branding]\nlogo = \"assets/missing.png\"\n", base);
        assert!(missing.contains("branding.logo"), "{missing}");
        assert!(missing.contains("cannot read"), "{missing}");

        let unsafe_path = resolve_err("[branding]\nlogo = \"../outside.png\"\n", base);
        assert!(unsafe_path.contains("branding.logo"), "{unsafe_path}");
        assert!(unsafe_path.contains("relative path"), "{unsafe_path}");

        let absolute = resolve_err("[branding]\nhero = \"C:/outside.png\"\n", None);
        assert!(absolute.contains("branding.hero"), "{absolute}");
        assert!(absolute.contains("relative path"), "{absolute}");

        std::fs::write(dir.path().join("notes.txt"), b"hello").unwrap();
        let bad = resolve_err("[branding]\nlogo = \"notes.txt\"\n", base);
        assert!(bad.contains("branding.logo"), "{bad}");
        assert!(bad.contains("not a PNG"), "{bad}");

        let mut huge = b"\x89PNG\r\n\x1a\n".to_vec();
        huge.resize(Branding::MAX_LOGO_BYTES + 1, 0);
        std::fs::write(dir.path().join("huge.png"), &huge).unwrap();
        let oversized = resolve_err("[branding]\nlogo = \"huge.png\"\n", base);
        assert!(oversized.contains("branding.logo"), "{oversized}");
        assert!(oversized.contains("maximum"), "{oversized}");

        let opacity = resolve_err("[branding]\nhero_opacity = 1.5\n", base);
        assert!(opacity.contains("branding.hero_opacity"), "{opacity}");
        let opacity_low = resolve_err("[branding]\nhero_opacity = -0.1\n", base);
        assert!(
            opacity_low.contains("branding.hero_opacity"),
            "{opacity_low}"
        );

        let bad_curve = resolve_err("[motion]\nprogress_curve = \"bouncy\"\n", base);
        assert!(bad_curve.contains("motion.progress_curve"), "{bad_curve}");
        let bad_curve2 = resolve_err("[motion]\ncurve = \"bouncy\"\n", base);
        assert!(bad_curve2.contains("motion.curve"), "{bad_curve2}");
        let slow = resolve_err("[motion]\nhover_ms = 10001\n", base);
        assert!(slow.contains("motion.hover_ms"), "{slow}");

        let unknown_brand = parse_theme("[branding]\nbanner = \"assets/x.png\"\n", "theme.toml")
            .unwrap_err()
            .to_string();
        assert!(unknown_brand.contains("banner"), "{unknown_brand}");
        let unknown_motion = parse_theme("[motion]\nwobble_ms = 5\n", "theme.toml")
            .unwrap_err()
            .to_string();
        assert!(unknown_motion.contains("wobble_ms"), "{unknown_motion}");
    }

    #[test]
    fn parse_color_forms() {
        assert_eq!(parse_color("#112233"), Some(Rgba([0x11, 0x22, 0x33, 0xFF])));
        assert_eq!(
            parse_color("#11223344"),
            Some(Rgba([0x11, 0x22, 0x33, 0x44]))
        );
        assert_eq!(parse_color("#aAbBcC"), Some(Rgba([0xAA, 0xBB, 0xCC, 0xFF])));
        assert_eq!(parse_color("112233"), None);
        assert_eq!(parse_color("#1122"), None);
        assert_eq!(parse_color("#GG2233"), None);
    }
}
