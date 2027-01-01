// xWI plan v2 — typed model and parser (`specs/plan-format.md`).
#pragma once

#include "common.h"

#include <array>
#include <string>
#include <utility>
#include <vector>

namespace xwi {

constexpr uint16_t kPlanVersion = 2;
constexpr size_t kPlanHeaderSize = 44;

enum : uint16_t {
  kSectionMeta = 1,
  kSectionOps = 2,
  kSectionScenes = 3,
  kSectionTheme = 4,
  kSectionLocales = 5,
  kSectionSlices = 6,
};

enum : uint16_t {
  kSceneWelcome = 1,
  kSceneLicense = 2,
  kSceneOptions = 3,
  kSceneProgress = 4,
  kSceneFinish = 5,
  kSceneMaintenance = 6,
  kSceneUninstall = 7,
  kSceneFailure = 8,
  kSceneUpdate = 9,
  kSceneCustomize = 10,  // pkg style only (writer-built)
  kSceneDrag = 11,       // drag style only (writer-built)
};

enum : uint16_t {
  kLayoutCentered = 0,
  kLayoutHeroLeft = 1,
  kLayoutSplit = 2,
  kLayoutCompact = 3,
  kLayoutRail = 4,  // pkg style: left step rail + content
};

enum : uint16_t {
  kUiStyleWindows = 0,
  kUiStylePkg = 1,
  kUiStyleDrag = 2,
};

enum : uint16_t {
  kElemText = 1,
  kElemButton = 2,
  kElemImage = 3,
  kElemProgress = 4,
  kElemOptionCard = 5,
  kElemCheckbox = 6,
  kElemLink = 7,
  kElemCard = 8,
  kElemSpacer = 9,
};

enum : uint16_t {
  kActionNone = 0,
  // (values 8-10 are the runtime-only maintenance actions below)
  kActionNext = 1,
  kActionBack = 2,
  kActionInstall = 3,
  kActionCancel = 4,
  kActionClose = 5,
  kActionRetry = 6,
  kActionBrowse = 7,
  // Runtime-built maintenance scenes only (never emitted by the writer):
  // 8 repair, 9 launch the installed uninstaller, 10 go to the uninstall
  // confirmation scene.
  kActionRepair = 8,
  kActionUninstallNow = 9,
  kActionGotoUninstall = 10,
};

enum : uint32_t {
  kBindNone = 0,
  kBindProgress = 1,
  kBindStage = 2,
  kBindPercent = 3,
  kBindFailure = 4,
  kBindInstallDir = 5,
  kBindLicense = 6,
};

enum : uint16_t {
  kOpCreateDir = 1,
  kOpWriteFile = 2,
  kOpDeleteFile = 3,
  kOpRegSet = 4,
  kOpRegDelete = 5,
  kOpShortcut = 6,
  kOpAssoc = 7,
  kOpEnvSet = 8,
  kOpPrereq = 9,
  kOpRunOnFinish = 10,
  kOpService = 11,
  kOpTask = 12,
};

enum : uint16_t {
  kOpFlagOverwrite = 1 << 0,
  kOpFlagBackup = 1 << 1,
  kOpFlagAllowMissing = 1 << 0,
  kOpFlagDeleteKey = 1 << 0,
  kOpFlagAppendPath = 1 << 0,
  kOpFlagPrompt = 1 << 0,
  kOpFlagOptionDefaultOn = 1 << 1,  // Shortcut option checkbox starts checked
  kOpFlagComponentDefaultOn = 1 << 2,  // WriteFile component toggle starts checked
};

enum : uint32_t {
  kMetaFlagUnsignedWarning = 1 << 0,
  kMetaFlagNoArp = 1 << 1,
};

enum : uint16_t {
  kScopePerUser = 0,
  kScopeMachine = 1,
  kScopeAuto = 2,
};

struct Meta {
  std::string app_id;
  std::string name;
  std::string version;
  std::string publisher;
  uint16_t scope = kScopePerUser;
  std::string install_dir;
  std::string launch;
  uint16_t icon_resource_id = 1;
  uint32_t flags = 0;
  std::string update_manifest;
  std::string url;              // optional meta tag 11
  std::string help_url;         // optional meta tag 12
  uint32_t min_windows_build = 0;  // optional meta tag 13
  std::string license_text;        // optional meta tag 14
  uint64_t install_size = 0;       // optional meta tag 15
  uint16_t ui_style = kUiStyleWindows;  // optional meta tag 16
};

struct Op {
  uint16_t code = 0;
  uint16_t flags = 0;

  // CreateDir / WriteFile / DeleteFile
  std::string path;
  uint32_t attrs = 0;
  uint32_t file_id = 0;

  // RegSet / RegDelete
  uint16_t hive = 0;
  std::string key;
  std::string value_name;
  uint16_t reg_type = 0;
  std::vector<uint8_t> data;

  // Shortcut
  uint16_t location = 0;
  std::string name;
  std::string target;
  std::string args;
  std::string aumid;
  std::string icon;
  uint32_t option_id = 0;  // optional toggle: shortcut TLV tag 7, WriteFile tag 4
  std::string component_label;  // WriteFile tag 5 (component toggle label)

  // Assoc / Prereq
  std::string extension;
  std::string prog_id;
  std::vector<std::string> verbs;
  std::string command_line;
  std::vector<uint32_t> success_codes;
  uint32_t reboot_code = 0;

  // EnvSet
  uint16_t env_scope = 0;
  std::string env_name;
  std::string env_value;

  // RunOnFinish
  std::string command;
  std::string command_args;
};

struct Element {
  uint16_t kind = 0;
  uint16_t flags = 0;
  bool has_text = false;
  uint32_t text_id = 0;
  uint32_t bind = kBindNone;
  uint16_t style_id = 0;
  uint16_t icon_id = 0;
  uint32_t prop_flags = 0;
  uint16_t action = kActionNone;
};

struct Scene {
  uint16_t id = 0;
  uint16_t layout = 0;
  std::vector<Element> elements;
};

struct Rgba {
  uint8_t r = 0, g = 0, b = 0, a = 255;
};

struct Theme {
  Rgba colors[10]{};  // bg, surface, surface_alt, text, muted, accent, border, success, danger, on_accent
  float radius_control = 4.0f;
  float radius_card = 8.0f;
  float spacing_base = 8.0f;
  float spacing_scale = 1.0f;
  std::string family;  // empty = Windows system UI font
  float display_scale = 1.0f;
  float body_scale = 1.0f;
  float caption_scale = 1.0f;
  uint16_t weight_display = 600;
  uint16_t weight_body = 400;
  uint16_t enter_ms = 160;
  uint16_t exit_ms = 100;
  uint16_t curve = 0;
  float spring_stiffness = 160.0f;
  float spring_damping = 26.0f;
  uint16_t backdrop = 2;  // 0 solid, 1 gradient, 2 mica, 3 acrylic
  uint16_t corner = 1;    // 0 square, 1 round
  uint32_t logo_file_id = 0;
  uint32_t hero_file_id = 0;
  uint16_t icon_set_id = 0;

  // v2 tokens: authorable variants, type sizes and component geometry.
  bool has_light = false;
  bool has_dark = false;
  Rgba light[10]{};
  Rgba dark[10]{};
  float type_title = 26.0f, type_heading = 20.0f, type_body = 14.0f, type_caption = 11.0f;
  float type_button = 14.0f, type_percent = 22.0f, type_logo = 30.0f;
  uint16_t layout_density = 1;     // 0 compact, 1 cozy, 2 relaxed
  uint16_t layout_progress = 1;    // 0 ring, 1 bar
  bool show_brand = false;
  bool show_medallion = false;
  bool show_scope = true;
  bool show_publisher = true;
  uint16_t button_align = 0;       // 0 trailing, 1 centered
  uint16_t window_width = 900;
  uint16_t window_height = 560;
  float card_border = 1.0f, control_border = 1.0f;
  float ring_stroke = 6.0f, ring_radius = 56.0f, button_height = 36.0f;

  // Optional v2.1 tokens (tags 36-40, emitted only when non-default/present).
  uint16_t hover_ms = 110;
  uint16_t press_ms = 70;
  uint16_t stagger_ms = 45;
  uint16_t progress_ms = 420;
  uint16_t progress_curve = 1;  // 0 ease-out, 1 spring, 2 ease-in, 3 ease-in-out, 4 linear
  std::vector<uint8_t> logo_data;  // raw encoded image bytes (tag 37)
  std::vector<uint8_t> hero_data;  // raw encoded image bytes (tag 38)
  float hero_opacity = 0.35f;      // tag 39
  // Drag-install feel (tag 40; defaults when absent, emitted only when set).
  uint16_t drag_icon_size = 0;          // DIP, 0 = follow type.logo
  float drag_follow_stiffness = 1200.0f;
  float drag_follow_damping = 64.0f;
  float drag_lift_scale = 0.07f;
  float drag_tilt_degrees = 3.0f;
  float drag_magnet_radius = 0.62f;
  float drag_magnet_strength = 0.55f;
  float drag_pulse_amount = 0.06f;
  float drag_motion_amount = 1.0f;
  uint16_t drag_arrow_style = 2;        // 0 curved, 1 straight, 2 flow, 3 none
  bool drag_show_title = true;

  // Design axes and readable progress pacing (tag 41).
  // 0xFFFF = absent (use default); explicit 0 disables pacing.
  static constexpr uint16_t kPacingUnset = 0xFFFF;
  uint16_t design_composition = 0;      // 0 auto..4 luna-rail, 5 aqua-sheet, 6 candy-shell
  uint16_t design_material = 0;         // 0 auto..6 soft-card, 7 aqua, 8 luna, 9 candy,
                                        // 10 chrome, 11 cyber, 12 sticker
  uint16_t design_type_voice = 0;       // 0 system-ui, 1 editorial-serif, 2 mono, 3 condensed, 4 humanist
  uint16_t min_install_ms = kPacingUnset;  // default 1400 when unset
  uint16_t min_stage_ms = kPacingUnset;    // default 300 when unset

  uint16_t effective_min_install_ms() const {
    return min_install_ms == kPacingUnset ? 1400 : min_install_ms;
  }
  uint16_t effective_min_stage_ms() const {
    return min_stage_ms == kPacingUnset ? 300 : min_stage_ms;
  }

  static Theme defaults();
  // Applies one theme token (tags 1..=41). Returns false on malformed payload.
  // Unknown tags are ignored and return true.
  bool apply_token(uint16_t tag, const uint8_t* payload, size_t len);
  std::vector<uint8_t> token_value(uint16_t tag) const;
  // Rebuilds a theme from uninstaller override tokens, starting from defaults.
  static Theme from_tokens(const std::vector<std::pair<uint16_t, std::vector<uint8_t>>>& tokens);
};

struct LocaleTable {
  std::string locale_id;
  bool rtl = false;
  std::vector<std::pair<uint32_t, std::string>> strings;

  const std::string* lookup(uint32_t id) const;
};

struct SliceInfo {
  std::string name;
  uint64_t size = 0;
  std::array<uint8_t, 32> sha256{};
};

struct Plan {
  Meta meta;
  std::vector<Op> ops;
  std::vector<Scene> scenes;
  Theme theme;
  std::vector<LocaleTable> locales;
  std::vector<SliceInfo> slices;
  std::vector<std::wstring> warnings;

  bool parse(const uint8_t* data, size_t len, std::wstring& error);
  const Scene* scene(uint16_t id) const;
  const LocaleTable* default_locale() const { return locales.empty() ? nullptr : &locales[0]; }
  const std::string* lookup_string(uint32_t id) const;
};

// Derived string id: first 4 bytes (LE) of BLAKE3("xwi.string:" || key), top
// bit cleared.
uint32_t string_id(const std::string& key);

// Sample keys every v1 locale must define (`specs/manifest.md`).
namespace keys {
constexpr const char* kWelcomeTitle = "welcome.title";
constexpr const char* kProgressTitle = "progress.title";
constexpr const char* kProgressStagePreparing = "progress.stage.preparing";
constexpr const char* kProgressStageExtracting = "progress.stage.extracting";
constexpr const char* kProgressStageFinishing = "progress.stage.finishing";
constexpr const char* kProgressStageRollingBack = "progress.stage.rolling_back";
constexpr const char* kProgressPercent = "progress.percent";
constexpr const char* kOptionsBrowseTitle = "options.browse_title";
constexpr const char* kOptionsDir = "options.dir";
constexpr const char* kScopePerUser = "scope.per_user";
constexpr const char* kScopeMachine = "scope.machine";
constexpr const char* kCommonVersion = "common.version";
constexpr const char* kProgressCancelHint = "progress.cancel_hint";
constexpr const char* kWelcomeContinue = "welcome.continue";
constexpr const char* kWelcomeStep = "welcome.step";
constexpr const char* kOptionsStep = "options.step";
constexpr const char* kWelcomeDetails = "welcome.details";
constexpr const char* kOptionsBeforeInstall = "options.before_install";
constexpr const char* kLicenseStep = "license.step";
constexpr const char* kLicenseTitle = "license.title";
constexpr const char* kLicenseBody = "license.body";
constexpr const char* kLicenseAccept = "license.accept";
constexpr const char* kLicenseContinue = "license.continue";
constexpr const char* kLicenseRequired = "license.required";
constexpr const char* kShortcutStartMenu = "shortcut.start_menu";
constexpr const char* kShortcutDesktop = "shortcut.desktop";
constexpr const char* kShortcutStartup = "shortcut.startup";
constexpr const char* kCommonLanguage = "common.language";
constexpr const char* kFinishUpdate = "finish.update";
constexpr const char* kFinishUpdateShort = "finish.update_short";
constexpr const char* kPkgIntroduction = "pkg.introduction";
constexpr const char* kPkgLicense = "pkg.license";
constexpr const char* kPkgDestination = "pkg.destination";
constexpr const char* kPkgInstallType = "pkg.install_type";
constexpr const char* kPkgInstall = "pkg.install";
constexpr const char* kPkgSummary = "pkg.summary";
constexpr const char* kDragHint = "drag.hint";
constexpr const char* kDragBody = "drag.body";
}  // namespace keys

enum : uint16_t {
  kStyleDefault = 0,
  kStyleEyebrow = 1,
  kStyleDetail = 2,
};

bool is_safe_relative_path(const std::string& path);
bool is_safe_bare_name(const std::string& name);
// Joins install_dir + relative path with `\`; relative must be safe.
std::wstring join_install_path(const std::wstring& dir, const std::string& relative);

}  // namespace xwi
