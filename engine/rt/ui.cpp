#include "ui.h"

#include "common.h"

#include <windows.h>
#include <windowsx.h>
#include <dwmapi.h>
#include <d2d1.h>
#include <d2d1helper.h>
#include <dwrite.h>
#include <dxgi.h>
#include <oleacc.h>
#include <oleauto.h>
#include <shellapi.h>
#include <shobjidl.h>
#include <wincodec.h>
#include <winternl.h>
#include <wrl/client.h>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <cwchar>
#include <cwctype>
#include <mutex>
#include <string>
#include <thread>
#include <unordered_map>
#include <utility>
#include <vector>

using Microsoft::WRL::ComPtr;

namespace xwi {

namespace {

constexpr float kPi = 3.14159265358979323846f;
constexpr float kWindowWidth = 960.0f;
constexpr float kWindowHeight = 620.0f;
constexpr float kCaptionHeight = 34.0f;
constexpr float kCaptionButtonWidth = 46.0f;
constexpr float kFooterHeight = 78.0f;
constexpr float kMargin = 56.0f;
constexpr float kPanelWidth = 288.0f;

constexpr DWORD kDwmTransitionsForcedDisabled = 3;
constexpr DWORD kDwmUseImmersiveDarkMode = 20;
constexpr DWORD kDwmWindowCornerPreference = 33;
constexpr DWORD kDwmSystemBackdropType = 38;
constexpr int kCornerDoNotRound = 1;
constexpr int kCornerRound = 2;
constexpr int kBackdropNone = 1;
constexpr int kBackdropMica = 2;
constexpr int kBackdropAcrylic = 3;

constexpr UINT kMsgProgress = WM_APP + 1;
constexpr UINT kMsgDone = WM_APP + 2;
constexpr UINT kMsgProgressFile = WM_APP + 3;

struct ProgressFileMsg {
  std::wstring path;
  float fraction = 0.0f;
};

struct Palette {
  D2D1_COLOR_F bg{};
  D2D1_COLOR_F surface{};
  D2D1_COLOR_F surfaceAlt{};
  D2D1_COLOR_F text{};
  D2D1_COLOR_F muted{};
  D2D1_COLOR_F accent{};
  D2D1_COLOR_F border{};
  D2D1_COLOR_F success{};
  D2D1_COLOR_F danger{};
  D2D1_COLOR_F onAccent{};
  D2D1_COLOR_F cool{};  // secondary aura hue derived from accent + success
};

struct HitTarget {
  D2D1_RECT_F rect{};
  uint16_t action = kActionNone;
  uint32_t check_id = 0;  // non-zero for checkbox toggles
  std::wstring name;      // accessible name (label text)
};

struct App {
  UiConfig cfg{};
  Plan plan;
  UninstallData data;
  const Archive* archive = nullptr;
  bool uninstall = false;
  bool incomplete = false;

  HWND hwnd = nullptr;
  HINSTANCE instance = nullptr;
  UINT dpi = 96;
  // Effective DPI used to rasterize the logical window. It matches `dpi`
  // unless the window at the theme's DIP size would not fit the monitor work
  // area, in which case the whole layout scales down uniformly to fit.
  UINT renderDpi = 96;
  float width = kWindowWidth;
  float height = kWindowHeight;

  ComPtr<ID2D1Factory> d2d;
  ComPtr<IDWriteFactory> dw;
  ComPtr<ID2D1RenderTarget> rt;          // window target or offscreen DC target
  ComPtr<ID2D1HwndRenderTarget> hwnd_rt; // non-null only in window mode
  ComPtr<ID2D1SolidColorBrush> textBrush;
  ComPtr<ID2D1SolidColorBrush> mutedBrush;
  ComPtr<ID2D1SolidColorBrush> accentBrush;
  ComPtr<ID2D1SolidColorBrush> borderBrush;
  ComPtr<ID2D1SolidColorBrush> surfaceBrush;
  ComPtr<ID2D1SolidColorBrush> surfaceAltBrush;
  ComPtr<ID2D1SolidColorBrush> onAccentBrush;
  ComPtr<ID2D1SolidColorBrush> successBrush;
  ComPtr<ID2D1SolidColorBrush> dangerBrush;
  ComPtr<ID2D1SolidColorBrush> trackBrush;
  ComPtr<ID2D1SolidColorBrush> closeBrush;
  ComPtr<ID2D1SolidColorBrush> highlightBrush;
  ComPtr<ID2D1LinearGradientBrush> bgBrush;
  ComPtr<ID2D1LinearGradientBrush> panelBrush;
  ComPtr<ID2D1LinearGradientBrush> tileBrush;
  ComPtr<ID2D1RadialGradientBrush> glowAccent;
  ComPtr<ID2D1RadialGradientBrush> glowCool;
  ComPtr<ID2D1RadialGradientBrush> panelSpot;
  ComPtr<ID2D1Bitmap> captionIcon;
  float captionIconDip = 0.0f;
  ComPtr<ID2D1Bitmap> brandIconBitmap;  // default brand mark from the app icon
  ComPtr<IWICImagingFactory> wic;
  ComPtr<ID2D1Bitmap> logoBitmap;
  ComPtr<ID2D1Bitmap> heroBitmap;
  bool brandingLoaded = false;
  float brandingAlpha = 1.0f;
  std::wstring statusText;
  double statusUntil = 0.0;
  ComPtr<ID2D1StrokeStyle> ringStroke;
  ComPtr<IDWriteTextFormat> titleFmt;
  ComPtr<IDWriteTextFormat> headingFmt;
  ComPtr<IDWriteTextFormat> bodyFmt;
  ComPtr<IDWriteTextFormat> captionFmt;
  ComPtr<IDWriteTextFormat> buttonFmt;
  ComPtr<IDWriteTextFormat> percentFmt;
  ComPtr<IDWriteTextFormat> glyphFmt;
  ComPtr<IDWriteTextFormat> iconFmt;
  ComPtr<IDWriteTextFormat> logoFmt;
  ComPtr<IDWriteTextFormat> licenseFmt;
  float licenseScroll = 0.0f;
  float licenseMaxScroll = 0.0f;
  D2D1_RECT_F licenseBox{};
  bool licenseDragging = false;
  float licenseDragY = 0.0f;

  Palette pal;
  Theme theme;
  LocaleTable locale;
  size_t locale_index = 0;
  bool dark = true;
  bool systemDark = false;
  bool hc = false;
  bool reduced = false;
  bool micaSupported = false;
  bool useMica = false;
  bool active = true;
  DWORD build = 0;

  int hover = -1;
  std::vector<HitTarget> hits;

  uint16_t scene = 0;
  bool busy = false;
  bool closeWhenDone = false;
  bool done = false;
  bool failed = false;
  bool cancelled = false;
  bool cancelling = false;
  std::atomic<bool> cancelFlag{false};
  std::thread worker;
  int stage = 1;
  float fraction = 0.0f;
  float shown = 0.0f;
  float velocity = 0.0f;
  float progressFrom = 0.0f;
  float progressTo = 0.0f;
  float progressT = 1.0f;
  std::wstring failureText;
  std::wstring progressFile;
  float progressFileFraction = 0.0f;
  std::wstring installDir;
  // Leaf folder name of the default install dir ("Acme Studio"); Browse nests
  // the chosen folder under it unless the chosen folder already has this name.
  std::wstring installFolderName;
  bool hasExistingInstall = false;
  std::wstring existingVersion;
  std::wstring existingInstallDir;
  std::wstring preflightError;
  bool snapshotMode = false;
  double busyStart = 0.0;  // now_ms() when the worker started (ETA display)

  bool customDir = false;
  std::wstring launchPath;
  std::vector<std::pair<std::wstring, std::wstring>> runOnFinish;
  bool runOnFinishPrompt = false;
  bool rebootRecommended = false;
  std::wstring tooltipText;
  D2D1_RECT_F tooltipAnchor{};
  bool hasTooltip = false;
  std::unordered_map<uint32_t, bool> checks;
  DWORD exitCode = 0;
  float sceneT = 1.0f;     // scene entrance animation, 0..1
  float hoverT = 0.0f;     // smoothed hover state for the hovered control
  int hoverIndex = -1;
  int pressIndex = -1;     // hit index currently pressed
  float pressT = 0.0f;     // 1 -> 0 press feedback
  int focusIndex = -1;     // keyboard focus ring target
  float sceneShift = 0.0f; // current scene entrance Y translation
  double lastTick = 0.0;
  double entryTick = 0.0;
  bool firstFrame = false;
};

App g;

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

double now_ms() {
  static LARGE_INTEGER frequency{};
  if (frequency.QuadPart == 0) QueryPerformanceFrequency(&frequency);
  LARGE_INTEGER now{};
  QueryPerformanceCounter(&now);
  return static_cast<double>(now.QuadPart) * 1000.0 / static_cast<double>(frequency.QuadPart);
}

// Maps linear 0..1 time onto the theme's motion curve. 0 ease-out,
// 1 spring (can overshoot above 1; callers clamp alpha), 2 ease-in,
// 3 ease-in-out, 4 linear. Unknown values fall back to ease-out.
float curve_ease(uint16_t curve, float t) {
  t = std::clamp(t, 0.0f, 1.0f);
  switch (curve) {
    case 2:
      return t * t * t;
    case 3:
      return t < 0.5f ? 4.0f * t * t * t : 1.0f - std::pow(-2.0f * t + 2.0f, 3.0f) * 0.5f;
    case 4:
      return t;
    case 1: {
      const float stiff = std::max(1.0f, g.theme.spring_stiffness);
      const float omega = std::clamp(std::sqrt(stiff), 2.0f, 40.0f);
      const float zeta =
          std::clamp(g.theme.spring_damping / (2.0f * std::sqrt(stiff)), 0.15f, 2.0f);
      if (zeta < 1.0f) {
        const float wd = omega * std::sqrt(1.0f - zeta * zeta);
        const float envelope = std::exp(-zeta * omega * t);
        return 1.0f - envelope *
                          (std::cos(wd * t) + zeta / std::sqrt(1.0f - zeta * zeta) *
                                                  std::sin(wd * t));
      }
      return 1.0f - std::exp(-omega * t) * (1.0f + omega * t);
    }
    default:
      return 1.0f - std::pow(1.0f - t, 3.0f);
  }
}

D2D1_COLOR_F color_of(const Rgba& c, float alpha = 1.0f) {
  return D2D1::ColorF(c.r / 255.0f, c.g / 255.0f, c.b / 255.0f, (c.a / 255.0f) * alpha);
}

D2D1_COLOR_F with_alpha(D2D1_COLOR_F c, float a) {
  c.a = a;
  return c;
}

D2D1_COLOR_F mix_color(const D2D1_COLOR_F& a, const D2D1_COLOR_F& b, float t) {
  return D2D1::ColorF(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t,
                      a.a + (b.a - a.a) * t);
}

float luminance(const D2D1_COLOR_F& c) { return 0.2126f * c.r + 0.7152f * c.g + 0.0722f * c.b; }

D2D1_COLOR_F sys_color(int index, float alpha = 1.0f) {
  const COLORREF c = GetSysColor(index);
  return D2D1::ColorF(GetRValue(c) / 255.0f, GetGValue(c) / 255.0f, GetBValue(c) / 255.0f, alpha);
}

std::wstring replace_all(std::wstring text, const std::wstring& from, const std::wstring& to) {
  if (from.empty()) return text;
  size_t pos = 0;
  while ((pos = text.find(from, pos)) != std::wstring::npos) {
    text.replace(pos, from.size(), to);
    pos += to.size();
  }
  return text;
}

int compare_versions(const std::wstring& a, const std::wstring& b) {
  size_t ia = 0, ib = 0;
  const auto part = [](const std::wstring& s, size_t& i) -> unsigned long long {
    while (i < s.size() && (s[i] < L'0' || s[i] > L'9')) ++i;
    unsigned long long v = 0;
    while (i < s.size() && s[i] >= L'0' && s[i] <= L'9') {
      v = v * 10 + static_cast<unsigned long long>(s[i] - L'0');
      ++i;
    }
    return v;
  };
  while (true) {
    const bool a_done = ia >= a.size();
    const bool b_done = ib >= b.size();
    if (a_done && b_done) return 0;
    const unsigned long long va = a_done ? 0 : part(a, ia);
    const unsigned long long vb = b_done ? 0 : part(b, ib);
    if (va != vb) return va < vb ? -1 : 1;
    if (a_done || b_done) {
      // One side ran out of numeric parts; remaining non-zero parts differ.
      if (va == 0 && vb == 0) {
        const bool a_more = ia < a.size();
        const bool b_more = ib < b.size();
        if (!a_more && !b_more) return 0;
      }
    }
  }
}

std::wstring eta_label(double seconds) {
  if (seconds < 1.0) return L"less than a second left";
  const unsigned long long total = static_cast<unsigned long long>(std::lround(seconds));
  if (total < 60) return format(L"~%u s left", static_cast<unsigned>(total));
  return format(L"~%u min %u s left", static_cast<unsigned>(total / 60),
                static_cast<unsigned>(total % 60));
}

std::wstring format_percent(const std::wstring& pattern, int value) {
  std::wstring out = replace_all(pattern, L"{0}", std::to_wstring(value));
  if (out.find(L'%') == std::wstring::npos && pattern.find(L"{0}") == std::wstring::npos) {
    out = std::to_wstring(value) + L"%";
  }
  return out;
}

const std::string* lookup_id(uint32_t id) { return g.locale.lookup(id); }

std::wstring lookup_key(const char* key) {
  const std::string* s = lookup_id(string_id(key));
  return s ? utf8_to_wide(*s) : std::wstring();
}

void select_locale(size_t index) {
  if (index >= g.plan.locales.size()) return;
  g.locale_index = index;
  g.locale = g.plan.locales[index];
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}

std::wstring locale_short_label(const std::string& id) {
  std::wstring wide = utf8_to_wide(id);
  const size_t dash = wide.find(L'-');
  const std::wstring tag = dash == std::wstring::npos ? wide : wide.substr(0, dash);
  std::wstring out;
  for (wchar_t c : tag) out.push_back(static_cast<wchar_t>(towupper(c)));
  return out;
}

std::wstring substitute(std::wstring text) {
  text = replace_all(text, L"{name}", utf8_to_wide(g.plan.meta.name));
  text = replace_all(text, L"{version}", utf8_to_wide(g.plan.meta.version));
  text = replace_all(text, L"{publisher}", utf8_to_wide(g.plan.meta.publisher));
  return text;
}

// Optional scene keys fall back to English so plans written before a feature
// gained a new string still show readable labels.
std::wstring optional_key_fallback(uint32_t id) {
  static const std::pair<const char*, const wchar_t*> fallbacks[] = {
      {keys::kLicenseStep, L"Before you install"},
      {keys::kLicenseTitle, L"License agreement"},
      {keys::kLicenseBody, L"Please review the terms below before continuing."},
      {keys::kLicenseAccept, L"I have read and accept the license terms"},
      {keys::kLicenseContinue, L"Accept & continue"},
      {keys::kLicenseRequired, L"Please accept the license terms to continue."},
      {keys::kShortcutStartMenu, L"Add a Start menu shortcut"},
      {keys::kShortcutDesktop, L"Create a desktop shortcut"},
      {keys::kShortcutStartup, L"Start this app with Windows"},
      {keys::kCommonLanguage, L"Language"},
      {keys::kFinishUpdate, L"Check for updates"},
      {keys::kFinishUpdateShort, L"Updates"},
  };
  for (const auto& [key, text] : fallbacks) {
    if (id == string_id(key)) return text;
  }
  return std::wstring();
}

std::wstring optional_label(const char* key, const wchar_t* fallback) {
  std::wstring text = lookup_key(key);
  return text.empty() ? std::wstring(fallback) : text;
}

std::wstring element_text(const Element& e) {
  if (!e.has_text) return std::wstring();
  const std::string* s = lookup_id(e.text_id);
  std::wstring text = s ? utf8_to_wide(*s) : optional_key_fallback(e.text_id);
  return substitute(text);
}

bool license_accepted() {
  auto it = g.checks.find(string_id(keys::kLicenseAccept));
  return it != g.checks.end() && it->second;
}

std::wstring stage_text(int stage) {
  const char* key = keys::kProgressStagePreparing;
  switch (stage) {
    case 1: key = keys::kProgressStagePreparing; break;
    case 2: key = keys::kProgressStageExtracting; break;
    case 3: key = keys::kProgressStageFinishing; break;
    case 4: key = keys::kProgressStageRollingBack; break;
    default: break;
  }
  std::wstring text = lookup_key(key);
  if (text.empty()) {
    switch (stage) {
      case 2: text = L"Extracting files"; break;
      case 3: text = L"Finishing up"; break;
      case 4: text = L"Rolling back"; break;
      default: text = L"Preparing"; break;
    }
  }
  return text;
}

float overall_fraction(int stage, float f) {
  if (f < 0.0f) f = 0.0f;
  if (f > 1.0f) f = 1.0f;
  switch (stage) {
    case 1: return f * 0.04f;
    case 2: return 0.04f + f * 0.86f;
    case 3: return 0.90f + f * 0.10f;
    default: return f;
  }
}

uint32_t canonical_check_id(uint32_t id) {
  // The Options and Finish "Launch" checkboxes are one preference. The Finish
  // page must not silently re-enable a choice the user turned off earlier.
  return id == string_id("finish.launch") ? string_id("options.launch") : id;
}

bool launch_checked() {
  auto it = g.checks.find(canonical_check_id(string_id("options.launch")));
  return it != g.checks.end() && it->second;
}

// ---------------------------------------------------------------------------
// System state, palette, DWM
// ---------------------------------------------------------------------------

void build_palette() {
  if (g.hc) {
    g.pal.bg = sys_color(COLOR_WINDOW);
    g.pal.surface = sys_color(COLOR_WINDOW);
    g.pal.surfaceAlt = sys_color(COLOR_WINDOW);
    g.pal.text = sys_color(COLOR_WINDOWTEXT);
    g.pal.muted = sys_color(COLOR_WINDOWTEXT, 0.8f);
    g.pal.accent = sys_color(COLOR_HIGHLIGHT);
    g.pal.border = sys_color(COLOR_WINDOWTEXT, 0.65f);
    g.pal.success = sys_color(COLOR_WINDOWTEXT);
    g.pal.danger = sys_color(COLOR_WINDOWTEXT);
    g.pal.onAccent = sys_color(COLOR_HIGHLIGHTTEXT);
    g.pal.cool = g.pal.text;
    return;
  }
  // Pick the author-supplied variant that matches the OS light/dark setting.
  const Rgba* src = (g.systemDark && g.theme.has_dark) ? g.theme.dark : g.theme.colors;
  g.pal.bg = color_of(src[0]);
  g.pal.surface = color_of(src[1]);
  g.pal.surfaceAlt = color_of(src[2]);
  g.pal.text = color_of(src[3]);
  g.pal.muted = color_of(src[4]);
  g.pal.border = color_of(src[6]);
  g.pal.success = color_of(src[7]);
  g.pal.danger = color_of(src[8]);
  // All-zero accent is the writer's sentinel for `accent = "system"`; resolve
  // it against the OS highlight pair so the tile, primary buttons, checked
  // boxes, links and progress ring all get a real color and readable text.
  const Rgba& accent = src[5];
  if (accent.r == 0 && accent.g == 0 && accent.b == 0 && accent.a == 0) {
    g.pal.accent = sys_color(COLOR_HIGHLIGHT, 1.0f);
    g.pal.accent.a = 1.0f;
    // GetSysColor never carries alpha, but guard against a black/unset
    // highlight (some custom themes) with a neutral blue fallback.
    if (luminance(g.pal.accent) < 0.02f) {
      g.pal.accent = D2D1::ColorF(0.0f, 0.47f, 0.83f, 1.0f);
    }
    // Pick label color from the accent's perceived brightness so pale system
    // highlights still get readable dark text and dark ones get white text.
    g.pal.onAccent = luminance(g.pal.accent) > 0.45f
                         ? D2D1::ColorF(0.043f, 0.039f, 0.071f, 1.0f)
                         : D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f);
  } else {
    g.pal.accent = color_of(accent);
    g.pal.onAccent = color_of(src[9]);
  }
  g.pal.cool = mix_color(g.pal.accent, g.pal.success, 0.62f);
}

void read_system_state() {
  using RtlGetVersionFn = LONG(WINAPI*)(PRTL_OSVERSIONINFOW);
  RTL_OSVERSIONINFOW version{};
  version.dwOSVersionInfoSize = sizeof(version);
  const auto rtlGetVersion = reinterpret_cast<RtlGetVersionFn>(
      GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "RtlGetVersion"));
  if (rtlGetVersion) rtlGetVersion(&version);
  g.build = version.dwBuildNumber;
  g.micaSupported = g.build >= 22000;

  DWORD light = 1;
  DWORD size = sizeof(light);
  DWORD type = 0;
  HKEY key = nullptr;
  if (RegOpenKeyExW(HKEY_CURRENT_USER,
                    L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", 0, KEY_READ,
                    &key) == ERROR_SUCCESS) {
    RegQueryValueExW(key, L"AppsUseLightTheme", nullptr, &type, reinterpret_cast<LPBYTE>(&light), &size);
    RegCloseKey(key);
  }
  g.systemDark = light == 0;
  if (g.snapshotMode && g.cfg.snapshot_system_dark >= 0) {
    g.systemDark = g.cfg.snapshot_system_dark != 0;
  }

  HIGHCONTRASTW highContrast{};
  highContrast.cbSize = sizeof(highContrast);
  g.hc = false;
  if (SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(highContrast), &highContrast, 0)) {
    g.hc = (highContrast.dwFlags & HCF_HIGHCONTRASTON) != 0;
  }

  BOOL animations = TRUE;
  g.reduced = false;
  if (SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &animations, 0)) {
    g.reduced = animations == FALSE;
  }
  if (g.snapshotMode) {
    if (g.cfg.snapshot_high_contrast) g.hc = true;
    if (g.cfg.snapshot_reduced) g.reduced = true;
  }

  build_palette();
  g.dark = luminance(g.pal.bg) < 0.5f;
  g.useMica = g.micaSupported && !g.hc && (g.theme.backdrop == 2 || g.theme.backdrop == 3);
}

void apply_dwm() {
  if (!g.hwnd) return;
  BOOL disableTransitions = TRUE;
  DwmSetWindowAttribute(g.hwnd, kDwmTransitionsForcedDisabled, &disableTransitions,
                        sizeof(disableTransitions));
  BOOL dark = g.dark ? TRUE : FALSE;
  DwmSetWindowAttribute(g.hwnd, kDwmUseImmersiveDarkMode, &dark, sizeof(dark));
  int corner = g.theme.corner == 0 ? kCornerDoNotRound : kCornerRound;
  DwmSetWindowAttribute(g.hwnd, kDwmWindowCornerPreference, &corner, sizeof(corner));
  int backdrop = kBackdropNone;
  HRESULT backdrop_hr = S_OK;
  if (g.micaSupported) {
    if (g.useMica && g.active) {
      backdrop = g.theme.backdrop == 3 ? kBackdropAcrylic : kBackdropMica;
    }
    backdrop_hr = DwmSetWindowAttribute(g.hwnd, kDwmSystemBackdropType, &backdrop, sizeof(backdrop));
  }
  MARGINS margins = {-1, -1, -1, -1};
  DwmExtendFrameIntoClientArea(g.hwnd, &margins);
  log_line(format(L"ui: dwm build=%u supported=%d useMica=%d active=%d hc=%d theme.backdrop=%u requested=%d hr=0x%08lX",
                  g.build, g.micaSupported ? 1 : 0, g.useMica ? 1 : 0, g.active ? 1 : 0, g.hc ? 1 : 0,
                  static_cast<unsigned>(g.theme.backdrop), backdrop,
                  static_cast<unsigned long>(backdrop_hr)));
}

// ---------------------------------------------------------------------------
// DirectWrite
// ---------------------------------------------------------------------------

HRESULT make_format(const wchar_t* family, DWRITE_FONT_WEIGHT weight, float size,
                    DWRITE_TEXT_ALIGNMENT alignment, IDWriteTextFormat** out) {
  HRESULT hr = g.dw->CreateTextFormat(family, nullptr, weight, DWRITE_FONT_STYLE_NORMAL,
                                      DWRITE_FONT_STRETCH_NORMAL, size, L"en-US", out);
  if (FAILED(hr)) return hr;
  (*out)->SetTextAlignment(alignment);
  (*out)->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
  (*out)->SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
  return S_OK;
}

HRESULT create_formats() {
  std::wstring chosen = g.theme.family.empty()
                            ? (g.build >= 22000 ? std::wstring(L"Segoe UI Variable Display")
                                                : std::wstring(L"Segoe UI"))
                            : utf8_to_wide(g.theme.family);
  const wchar_t* family = chosen.c_str();

  const float display = g.theme.display_scale <= 0.0f ? 1.0f : g.theme.display_scale;
  const float body = g.theme.body_scale <= 0.0f ? 1.0f : g.theme.body_scale;
  const float caption = g.theme.caption_scale <= 0.0f ? 1.0f : g.theme.caption_scale;
  const auto displayWeight = static_cast<DWRITE_FONT_WEIGHT>(g.theme.weight_display);
  const auto bodyWeight = static_cast<DWRITE_FONT_WEIGHT>(g.theme.weight_body);

  HRESULT hr = make_format(family, displayWeight, g.theme.type_title * display,
                           DWRITE_TEXT_ALIGNMENT_LEADING, g.titleFmt.GetAddressOf());
  if (FAILED(hr)) {
    family = L"Segoe UI";
    hr = make_format(family, displayWeight, g.theme.type_title * display,
                     DWRITE_TEXT_ALIGNMENT_LEADING, g.titleFmt.GetAddressOf());
  }
  if (FAILED(hr)) return hr;
  if (FAILED(hr = make_format(family, displayWeight, g.theme.type_heading * display,
                              DWRITE_TEXT_ALIGNMENT_LEADING, g.headingFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, bodyWeight, g.theme.type_body * body,
                              DWRITE_TEXT_ALIGNMENT_LEADING, g.bodyFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, bodyWeight, g.theme.type_caption * caption,
                              DWRITE_TEXT_ALIGNMENT_LEADING, g.captionFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, displayWeight, g.theme.type_button * body,
                              DWRITE_TEXT_ALIGNMENT_CENTER, g.buttonFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, displayWeight, g.theme.type_percent * display,
                              DWRITE_TEXT_ALIGNMENT_CENTER, g.percentFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(L"Segoe MDL2 Assets", DWRITE_FONT_WEIGHT_NORMAL, 10.0f,
                              DWRITE_TEXT_ALIGNMENT_CENTER, g.glyphFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(L"Segoe MDL2 Assets", DWRITE_FONT_WEIGHT_NORMAL, 16.0f,
                              DWRITE_TEXT_ALIGNMENT_CENTER, g.iconFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, DWRITE_FONT_WEIGHT_BOLD, g.theme.type_logo * display,
                              DWRITE_TEXT_ALIGNMENT_CENTER, g.logoFmt.GetAddressOf())))
    return hr;
  if (FAILED(hr = make_format(family, bodyWeight,
                              std::max(10.0f, g.theme.type_caption * body * 0.92f),
                              DWRITE_TEXT_ALIGNMENT_LEADING, g.licenseFmt.GetAddressOf())))
    return hr;
  return S_OK;
}

// ---------------------------------------------------------------------------
// Drawing helpers
// ---------------------------------------------------------------------------

void draw_text(const std::wstring& text, IDWriteTextFormat* fmt, const D2D1_RECT_F& rect,
               ID2D1Brush* brush, bool center = false, bool vcenter = false) {
  if (!fmt || !brush || text.empty()) return;
  fmt->SetTextAlignment(center ? DWRITE_TEXT_ALIGNMENT_CENTER : DWRITE_TEXT_ALIGNMENT_LEADING);
  if (vcenter) fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
  g.rt->DrawText(text.c_str(), static_cast<UINT32>(text.size()), fmt, rect, brush);
  fmt->SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
  if (vcenter) fmt->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
}

float text_height(const std::wstring& text, IDWriteTextFormat* fmt, float width) {
  if (!fmt || text.empty() || width <= 0.0f) return 0.0f;
  ComPtr<IDWriteTextLayout> layout;
  if (FAILED(g.dw->CreateTextLayout(text.c_str(), static_cast<UINT32>(text.size()), fmt, width,
                                    10000.0f, layout.GetAddressOf()))) {
    return 20.0f;
  }
  DWRITE_TEXT_METRICS metrics{};
  layout->GetMetrics(&metrics);
  return metrics.height;
}

float text_width(const std::wstring& text, IDWriteTextFormat* fmt) {
  if (!fmt || text.empty()) return 0.0f;
  ComPtr<IDWriteTextLayout> layout;
  if (FAILED(g.dw->CreateTextLayout(text.c_str(), static_cast<UINT32>(text.size()), fmt, 100000.0f,
                                    1000.0f, layout.GetAddressOf()))) {
    return 0.0f;
  }
  DWRITE_TEXT_METRICS metrics{};
  layout->GetMetrics(&metrics);
  return metrics.widthIncludingTrailingWhitespace;
}

bool is_high_surrogate(wchar_t c) { return c >= 0xD800 && c <= 0xDBFF; }
bool is_low_surrogate(wchar_t c) { return c >= 0xDC00 && c <= 0xDFFF; }

// Fits a single-line value (usually a path) into `max_width` by replacing the
// middle with an ellipsis. Keeps ~40% of the head and ~60% of the tail so the
// drive and the final folder stay readable. Never splits a surrogate pair.
std::wstring fit_middle(const std::wstring& text, IDWriteTextFormat* fmt, float max_width) {
  if (text.empty() || max_width <= 0.0f || text_width(text, fmt) <= max_width) return text;
  const std::wstring ellipsis = L"\u2026";
  if (text_width(ellipsis, fmt) > max_width) return ellipsis;
  const size_t n = text.size();
  std::wstring best = ellipsis;
  size_t lo = 1;
  size_t hi = n;
  while (lo <= hi) {
    const size_t keep = lo + (hi - lo) / 2;
    size_t head = keep * 2 / 5;
    size_t tail = keep - head;
    if (head > 0 && head < n && is_high_surrogate(text[head - 1])) --head;
    size_t tail_start = n - tail;
    if (tail_start < n && is_low_surrogate(text[tail_start])) ++tail_start;
    bool fits = false;
    std::wstring candidate;
    if (tail_start > head) {
      candidate = text.substr(0, head) + ellipsis + text.substr(tail_start);
      fits = text_width(candidate, fmt) <= max_width;
    }
    if (fits) {
      best = std::move(candidate);
      lo = keep + 1;
    } else {
      if (keep == 0) break;
      hi = keep - 1;
    }
  }
  return best;
}

void draw_ring(float cx, float cy, float radius, float fraction) {
  const float stroke = g.theme.ring_stroke;
  g.rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy), radius, radius), g.trackBrush.Get(), stroke,
                    g.ringStroke.Get());
  if (fraction <= 0.001f) return;
  if (fraction >= 0.999f) {
    g.rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy), radius, radius), g.accentBrush.Get(), stroke,
                      g.ringStroke.Get());
    return;
  }
  ComPtr<ID2D1PathGeometry> path;
  if (FAILED(g.d2d->CreatePathGeometry(path.GetAddressOf()))) return;
  ComPtr<ID2D1GeometrySink> sink;
  if (FAILED(path->Open(sink.GetAddressOf()))) return;
  const float start = -kPi * 0.5f;
  const float end = start + fraction * 2.0f * kPi;
  sink->BeginFigure(D2D1::Point2F(cx + std::cos(start) * radius, cy + std::sin(start) * radius),
                    D2D1_FIGURE_BEGIN_HOLLOW);
  sink->AddArc(D2D1::ArcSegment(
      D2D1::Point2F(cx + std::cos(end) * radius, cy + std::sin(end) * radius),
      D2D1::SizeF(radius, radius), 0.0f, D2D1_SWEEP_DIRECTION_CLOCKWISE,
      fraction > 0.5f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL));
  sink->EndFigure(D2D1_FIGURE_END_OPEN);
  if (SUCCEEDED(sink->Close())) {
    g.rt->DrawGeometry(path.Get(), g.accentBrush.Get(), stroke, g.ringStroke.Get());
  }
}

// A flat linear bar is the default; the ring remains opt-in via theme layout.
void draw_progress(float cx, float cy, float radius, float fraction) {
  fraction = std::clamp(fraction, 0.0f, 1.0f);
  if (g.theme.layout_progress == 0) {
    draw_ring(cx, cy, radius, fraction);
    return;
  }
  const float w = radius * 2.6f;
  const float h = 8.0f;
  const D2D1_RECT_F track =
      D2D1::RectF(cx - w * 0.5f, cy - h * 0.5f, cx + w * 0.5f, cy + h * 0.5f);
  g.rt->FillRoundedRectangle(D2D1::RoundedRect(track, h * 0.5f, h * 0.5f), g.trackBrush.Get());
  if (fraction > 0.001f) {
    const D2D1_RECT_F fill =
        D2D1::RectF(track.left, track.top, track.left + w * fraction, track.bottom);
    g.rt->FillRoundedRectangle(D2D1::RoundedRect(fill, h * 0.5f, h * 0.5f), g.accentBrush.Get());
  }
}

// The percentage sits inside the ring, or above a linear bar so the digits
// never overlap the track.
D2D1_RECT_F percent_text_rect(float cx, float cy) {
  if (g.theme.layout_progress == 0) {
    return D2D1::RectF(cx - 70.0f, cy - 22.0f, cx + 70.0f, cy + 22.0f);
  }
  return D2D1::RectF(cx - 70.0f, cy - 50.0f, cx + 70.0f, cy - 12.0f);
}

void draw_checkbox(float x, float y, bool checked) {
  const float box = 20.0f;
  const D2D1_ROUNDED_RECT rect =
      D2D1::RoundedRect(D2D1::RectF(x, y, x + box, y + box), 5.0f, 5.0f);
  if (checked) {
    g.rt->FillRoundedRectangle(rect, g.accentBrush.Get());
    draw_text(L"\xE73E", g.glyphFmt.Get(), D2D1::RectF(x, y, x + box, y + box),
              g.onAccentBrush.Get(), true, true);
  } else {
    g.rt->FillRoundedRectangle(rect, g.surfaceBrush.Get());
    g.rt->DrawRoundedRectangle(rect, g.borderBrush.Get(), 1.0f);
  }
}

void draw_button(const D2D1_RECT_F& full_rect, const std::wstring& label, bool primary, bool hovered,
                 bool enabled = true, bool pressed = false) {
  const float press = pressed && enabled ? (g.reduced ? 1.0f : std::clamp(g.pressT, 0.0f, 1.0f)) : 0.0f;
  const D2D1_RECT_F rect =
      press > 0.0f ? D2D1::RectF(full_rect.left + 0.8f * press, full_rect.top + 1.4f * press,
                                 full_rect.right - 0.8f * press, full_rect.bottom - 1.4f * press)
                   : full_rect;
  const float hov = hovered ? std::clamp(g.reduced ? 1.0f : g.hoverT, 0.0f, 1.0f) : 0.0f;
  const float radius = g.theme.radius_control > 0.0f ? g.theme.radius_control : 8.0f;
  const D2D1_ROUNDED_RECT rr =
      D2D1::RoundedRect(rect, radius, radius);
  if (!enabled) {
    // Read-only mode (sandbox / dev preview): outlined control with dim label.
    g.rt->FillRoundedRectangle(rr, g.surfaceBrush.Get());
    g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
    draw_text(label, g.buttonFmt.Get(), rect, g.mutedBrush.Get(), true, true);
    return;
  }
  if (primary) {
    g.rt->FillRoundedRectangle(rr, g.accentBrush.Get());
    if (hov > 0.01f) {
      ComPtr<ID2D1SolidColorBrush> b;
      const float a = g.hc ? 0.0f : (g.dark ? 0.12f : 0.06f) * hov;
      if (a > 0.0f &&
          SUCCEEDED(g.rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 1.0f, 1.0f, a), b.GetAddressOf()))) {
        g.rt->FillRoundedRectangle(rr, b.Get());
      }
    }
    if (g.hc && hovered) {
      g.rt->DrawRoundedRectangle(rr, g.textBrush.Get(), 2.0f);
    }
    draw_text(label, g.buttonFmt.Get(), rect, g.onAccentBrush.Get(), true, true);
  } else {
    if (hov > 0.01f) {
      ComPtr<ID2D1SolidColorBrush> b;
      const D2D1_COLOR_F fill = mix_color(g.pal.surface, g.pal.text, 0.08f * hov);
      if (SUCCEEDED(g.rt->CreateSolidColorBrush(fill, b.GetAddressOf()))) {
        g.rt->FillRoundedRectangle(rr, b.Get());
      }
    } else {
      g.rt->FillRoundedRectangle(rr, g.surfaceBrush.Get());
    }
    g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
    draw_text(label, g.buttonFmt.Get(), rect, g.textBrush.Get(), true, true);
  }
}

// ---------------------------------------------------------------------------
// Device resources
// ---------------------------------------------------------------------------

void discard_device() {
  g.textBrush.Reset();
  g.mutedBrush.Reset();
  g.accentBrush.Reset();
  g.borderBrush.Reset();
  g.surfaceBrush.Reset();
  g.surfaceAltBrush.Reset();
  g.onAccentBrush.Reset();
  g.successBrush.Reset();
  g.dangerBrush.Reset();
  g.trackBrush.Reset();
  g.closeBrush.Reset();
  g.highlightBrush.Reset();
  g.bgBrush.Reset();
  g.panelBrush.Reset();
  g.tileBrush.Reset();
  g.glowAccent.Reset();
  g.glowCool.Reset();
  g.panelSpot.Reset();
  g.captionIcon.Reset();
  g.captionIconDip = 0.0f;
  g.brandIconBitmap.Reset();
  g.logoBitmap.Reset();
  g.heroBitmap.Reset();
  // Release the WIC factory while COM is still initialized; `g` is a global
  // destroyed after CoUninitialize, and tearing down WIC then crashes.
  g.wic.Reset();
  g.hwnd_rt.Reset();
  g.rt.Reset();
}

HRESULT create_gradient(const D2D1_COLOR_F& a, const D2D1_COLOR_F& b, float alpha,
                        ComPtr<ID2D1LinearGradientBrush>& out) {
  D2D1_GRADIENT_STOP stops[2]{};
  stops[0].position = 0.0f;
  stops[0].color = with_alpha(a, a.a * alpha);
  stops[1].position = 1.0f;
  stops[1].color = with_alpha(b, b.a * alpha);
  ComPtr<ID2D1GradientStopCollection> collection;
  HRESULT hr = g.rt->CreateGradientStopCollection(stops, 2, collection.GetAddressOf());
  if (FAILED(hr)) return hr;
  const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props = D2D1::LinearGradientBrushProperties(
      D2D1::Point2F(0.0f, 0.0f), D2D1::Point2F(0.0f, g.height));
  return g.rt->CreateLinearGradientBrush(props, collection.Get(), out.GetAddressOf());
}

HRESULT create_linear(const D2D1_COLOR_F& a, const D2D1_COLOR_F& b,
                      ComPtr<ID2D1LinearGradientBrush>& out) {
  D2D1_GRADIENT_STOP stops[2]{};
  stops[0].position = 0.0f;
  stops[0].color = a;
  stops[1].position = 1.0f;
  stops[1].color = b;
  ComPtr<ID2D1GradientStopCollection> collection;
  HRESULT hr = g.rt->CreateGradientStopCollection(stops, 2, collection.GetAddressOf());
  if (FAILED(hr)) return hr;
  const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES props = D2D1::LinearGradientBrushProperties(
      D2D1::Point2F(0.0f, 0.0f), D2D1::Point2F(0.0f, 1.0f));
  return g.rt->CreateLinearGradientBrush(props, collection.Get(), out.GetAddressOf());
}

// Soft elliptical falloff used for ambient aurora glows and the card spotlight.
// Center and radii are set per frame before filling.
HRESULT create_radial(const D2D1_COLOR_F& color, float alpha,
                      ComPtr<ID2D1RadialGradientBrush>& out) {
  D2D1_GRADIENT_STOP stops[3]{};
  stops[0].position = 0.0f;
  stops[0].color = with_alpha(color, alpha);
  stops[1].position = 0.52f;
  stops[1].color = with_alpha(color, alpha * 0.34f);
  stops[2].position = 1.0f;
  stops[2].color = with_alpha(color, 0.0f);
  ComPtr<ID2D1GradientStopCollection> collection;
  HRESULT hr = g.rt->CreateGradientStopCollection(stops, 3, collection.GetAddressOf());
  if (FAILED(hr)) return hr;
  const D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES props = D2D1::RadialGradientBrushProperties(
      D2D1::Point2F(0.0f, 0.0f), D2D1::Point2F(0.0f, 0.0f), 1.0f, 1.0f);
  return g.rt->CreateRadialGradientBrush(props, collection.Get(), out.GetAddressOf());
}

// Loads one of the executable's icon resources (patched in from
// `[install].icon`) as a premultiplied BGRA bitmap at `px` pixels.
void load_app_icon_bitmap(UINT id, int px, ComPtr<ID2D1Bitmap>& target) {
  if (target) return;
  const int size = std::max(1, px);
  HICON icon = static_cast<HICON>(
      LoadImageW(g.instance, MAKEINTRESOURCEW(id), IMAGE_ICON, size, size, LR_DEFAULTCOLOR));
  if (!icon) return;
  ICONINFO info{};
  if (GetIconInfo(icon, &info)) {
    if (info.hbmColor) {
      BITMAP bm{};
      if (GetObjectW(info.hbmColor, sizeof(bm), &bm) && bm.bmWidth > 0 && bm.bmHeight > 0) {
        const int w = bm.bmWidth;
        const int h = bm.bmHeight;
        BITMAPINFO bmi{};
        bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
        bmi.bmiHeader.biWidth = w;
        bmi.bmiHeader.biHeight = -h;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        std::vector<uint8_t> color(static_cast<size_t>(w) * h * 4, 0);
        std::vector<uint8_t> mask(static_cast<size_t>(w) * h * 4, 0);
        const HDC dc = GetDC(nullptr);
        const bool got_color =
            GetDIBits(dc, info.hbmColor, 0, h, color.data(), &bmi, DIB_RGB_COLORS) != 0;
        bool got_mask = false;
        if (info.hbmMask) {
          got_mask = GetDIBits(dc, info.hbmMask, 0, h, mask.data(), &bmi, DIB_RGB_COLORS) != 0;
        }
        ReleaseDC(nullptr, dc);
        if (got_color) {
          bool any_alpha = false;
          for (size_t i = 3; i < color.size(); i += 4) {
            if (color[i] != 0) {
              any_alpha = true;
              break;
            }
          }
          for (size_t i = 0; i < color.size(); i += 4) {
            uint8_t a = color[i + 3];
            if (!any_alpha) a = (got_mask && mask[i] != 0) ? 0 : 255;
            color[i + 0] = static_cast<uint8_t>((color[i + 0] * a + 127) / 255);
            color[i + 1] = static_cast<uint8_t>((color[i + 1] * a + 127) / 255);
            color[i + 2] = static_cast<uint8_t>((color[i + 2] * a + 127) / 255);
            color[i + 3] = a;
          }
          ComPtr<ID2D1Bitmap> bitmap;
          const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
              D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED), 96.0f,
              96.0f);
          if (SUCCEEDED(g.rt->CreateBitmap(D2D1::SizeU(w, h), color.data(), w * 4, props,
                                           bitmap.GetAddressOf()))) {
            target = bitmap;
          }
        }
      }
      DeleteObject(info.hbmColor);
    }
    if (info.hbmMask) DeleteObject(info.hbmMask);
  }
  DestroyIcon(icon);
}

void load_caption_icon() {
  const UINT id = g.plan.meta.icon_resource_id ? g.plan.meta.icon_resource_id : 1u;
  const int px = std::max(1, MulDiv(16, static_cast<int>(g.renderDpi), 96));
  load_app_icon_bitmap(id, px, g.captionIcon);
  if (g.captionIcon) {
    const D2D1_SIZE_F sz = g.captionIcon->GetSize();
    g.captionIconDip = sz.width * 96.0f / static_cast<float>(g.renderDpi);
  }
}

void load_brand_icon() {
  const UINT id = g.plan.meta.icon_resource_id ? g.plan.meta.icon_resource_id : 1u;
  const int px = std::max(1, MulDiv(64, static_cast<int>(g.renderDpi), 96));
  load_app_icon_bitmap(id, px, g.brandIconBitmap);
}

// Decodes PNG/JPEG/BMP/GIF bytes through WIC into a premultiplied BGRA bitmap
// on the active render target. Any failure leaves the bitmap empty and the
// runtime falls back to the vector brand mark / plain background.
HRESULT decode_wic_bitmap(const std::vector<uint8_t>& data, ComPtr<ID2D1Bitmap>& out) {
  out.Reset();
  if (data.empty() || !g.wic || !g.rt) return E_FAIL;
  HGLOBAL mem = GlobalAlloc(GMEM_MOVEABLE, data.size());
  if (!mem) return E_OUTOFMEMORY;
  void* dst = GlobalLock(mem);
  if (!dst) {
    GlobalFree(mem);
    return E_OUTOFMEMORY;
  }
  std::memcpy(dst, data.data(), data.size());
  GlobalUnlock(mem);
  ComPtr<IStream> stream;
  HRESULT hr = CreateStreamOnHGlobal(mem, TRUE, stream.GetAddressOf());
  if (FAILED(hr)) {
    GlobalFree(mem);
    return hr;
  }
  ComPtr<IWICBitmapDecoder> decoder;
  hr = g.wic->CreateDecoderFromStream(stream.Get(), nullptr, WICDecodeMetadataCacheOnLoad,
                                      decoder.GetAddressOf());
  if (FAILED(hr)) return hr;
  ComPtr<IWICBitmapFrameDecode> frame;
  if (FAILED(hr = decoder->GetFrame(0, frame.GetAddressOf()))) return hr;
  ComPtr<IWICFormatConverter> converter;
  if (FAILED(hr = g.wic->CreateFormatConverter(converter.GetAddressOf()))) return hr;
  if (FAILED(hr = converter->Initialize(frame.Get(), GUID_WICPixelFormat32bppPBGRA,
                                        WICBitmapDitherTypeNone, nullptr, 0.0,
                                        WICBitmapPaletteTypeCustom)))
    return hr;
  UINT w = 0, h = 0;
  if (FAILED(hr = converter->GetSize(&w, &h))) return hr;
  if (w == 0 || h == 0 || w > 8192 || h > 8192) return E_FAIL;
  const UINT stride = w * 4u;
  std::vector<uint8_t> pixels(static_cast<size_t>(stride) * h);
  if (FAILED(hr = converter->CopyPixels(nullptr, stride,
                                        static_cast<UINT>(pixels.size()), pixels.data())))
    return hr;
  const D2D1_BITMAP_PROPERTIES props = D2D1::BitmapProperties(
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED), 96.0f, 96.0f);
  return g.rt->CreateBitmap(D2D1::SizeU(w, h), pixels.data(), stride, props,
                            out.GetAddressOf());
}

void load_branding_images() {
  g.logoBitmap.Reset();
  g.heroBitmap.Reset();
  if (g.theme.logo_data.empty() && g.theme.hero_data.empty()) return;
  if (!g.wic) {
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER,
                                IID_PPV_ARGS(g.wic.GetAddressOf())))) {
      g.wic.Reset();
      log_line(L"ui: WIC unavailable; branding images skipped");
      return;
    }
  }
  if (!g.theme.logo_data.empty()) {
    const HRESULT hr = decode_wic_bitmap(g.theme.logo_data, g.logoBitmap);
    log_line(format(L"ui: branding logo %s (%zu bytes)", SUCCEEDED(hr) ? L"decoded" : L"failed",
                    g.theme.logo_data.size()));
  }
  if (!g.theme.hero_data.empty()) {
    const HRESULT hr = decode_wic_bitmap(g.theme.hero_data, g.heroBitmap);
    log_line(format(L"ui: branding hero %s (%zu bytes)", SUCCEEDED(hr) ? L"decoded" : L"failed",
                    g.theme.hero_data.size()));
  }
}

// Chooses the effective DPI so a theme-sized window (logical DIPs) fits the
// monitor work area. Returns the effective DPI and the physical pixel size.
UINT fit_window_metrics(UINT os_dpi, HMONITOR monitor, UINT logical_w, UINT logical_h, UINT& px_w,
                        UINT& px_h) {
  MONITORINFO info{};
  info.cbSize = sizeof(info);
  RECT work{};
  if (monitor && GetMonitorInfoW(monitor, &info)) {
    work = info.rcWork;
  } else {
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work, 0);
  }
  const int avail_w = std::max(320, static_cast<int>(work.right - work.left) - 16);
  const int avail_h = std::max(240, static_cast<int>(work.bottom - work.top) - 16);
  const UINT base = os_dpi > 0 ? os_dpi : 96;
  const auto measure = [&](UINT dpi) {
    px_w = static_cast<UINT>(std::max(1, MulDiv(static_cast<int>(logical_w), static_cast<int>(dpi), 96)));
    px_h = static_cast<UINT>(std::max(1, MulDiv(static_cast<int>(logical_h), static_cast<int>(dpi), 96)));
  };
  UINT eff = base;
  measure(eff);
  if (static_cast<int>(px_w) <= avail_w && static_cast<int>(px_h) <= avail_h) return eff;
  const double sx = static_cast<double>(avail_w) * 96.0 / static_cast<double>(logical_w);
  const double sy = static_cast<double>(avail_h) * 96.0 / static_cast<double>(logical_h);
  const double target = std::min<double>({static_cast<double>(base), sx, sy});
  eff = static_cast<UINT>(std::max(48.0, std::floor(target)));
  measure(eff);
  while ((static_cast<int>(px_w) > avail_w || static_cast<int>(px_h) > avail_h) && eff > 48) {
    --eff;
    measure(eff);
  }
  return eff;
}

HRESULT create_device() {
  if (!g.rt) {
    if (!g.hwnd) return E_FAIL;
    RECT client{};
    GetClientRect(g.hwnd, &client);
    const UINT32 width = client.right > 0 ? static_cast<UINT32>(client.right) : 1;
    const UINT32 height = client.bottom > 0 ? static_cast<UINT32>(client.bottom) : 1;
    const D2D1_RENDER_TARGET_PROPERTIES properties = D2D1::RenderTargetProperties(
        D2D1_RENDER_TARGET_TYPE_SOFTWARE,
        D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
    const D2D1_HWND_RENDER_TARGET_PROPERTIES hwnd_props = D2D1::HwndRenderTargetProperties(
        g.hwnd, D2D1::SizeU(width, height), D2D1_PRESENT_OPTIONS_NONE);
    HRESULT hr = g.d2d->CreateHwndRenderTarget(properties, hwnd_props, g.hwnd_rt.GetAddressOf());
    if (FAILED(hr)) return hr;
    g.hwnd_rt->SetDpi(static_cast<float>(g.renderDpi), static_cast<float>(g.renderDpi));
    g.hwnd_rt->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    g.hwnd_rt->SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    g.rt = g.hwnd_rt;
  }

  HRESULT hr = g.rt->CreateSolidColorBrush(g.pal.text, g.textBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.muted, g.mutedBrush.GetAddressOf()))) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.accent, g.accentBrush.GetAddressOf()))) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.border, g.borderBrush.GetAddressOf()))) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.surface, g.surfaceBrush.GetAddressOf()))) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.surfaceAlt, g.surfaceAltBrush.GetAddressOf())))
    return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.onAccent, g.onAccentBrush.GetAddressOf())))
    return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.success, g.successBrush.GetAddressOf())))
    return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(g.pal.danger, g.dangerBrush.GetAddressOf()))) return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(with_alpha(g.pal.text, 0.10f),
                                              g.trackBrush.GetAddressOf())))
    return hr;
  if (FAILED(hr = g.rt->CreateSolidColorBrush(D2D1::ColorF(0.77f, 0.17f, 0.11f, 1.0f),
                                              g.closeBrush.GetAddressOf())))
    return hr;

  // Mica is only attached while the window is active (see apply_dwm), so the
  // translucent fill is only valid while it is actually showing. Inactive or
  // non-Mica windows get the opaque gradient fallback.
  const bool mica_live = g.useMica && g.active;
  if (!g.firstFrame && g.entryTick > 0.0) {
    log_line(format(L"ui: device ready at %.1f ms (mica_live=%d)", now_ms() - g.entryTick,
                    mica_live ? 1 : 0));
  }
  const float bg_alpha = mica_live ? 0.62f : 1.0f;
  if (FAILED(hr = create_gradient(g.pal.bg, g.pal.surfaceAlt, bg_alpha, g.bgBrush))) return hr;
  if (FAILED(hr = create_gradient(g.pal.surface, g.pal.surfaceAlt, mica_live ? 0.55f : 1.0f,
                                  g.panelBrush)))
    return hr;

  const D2D1_COLOR_F highlight =
      g.dark ? D2D1::ColorF(1.0f, 1.0f, 1.0f, 0.12f) : D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.07f);
  if (FAILED(hr = g.rt->CreateSolidColorBrush(highlight, g.highlightBrush.GetAddressOf())))
    return hr;
  if (!g.hc) {
    if (FAILED(hr = create_radial(g.pal.accent, g.dark ? 0.24f : 0.13f, g.glowAccent))) return hr;
    if (FAILED(hr = create_radial(g.pal.cool, g.dark ? 0.09f : 0.05f, g.glowCool))) return hr;
    if (FAILED(hr = create_radial(g.pal.accent, g.dark ? 0.30f : 0.18f, g.panelSpot))) return hr;
    const D2D1_COLOR_F tile_top =
        mix_color(g.pal.accent, D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f), 0.30f);
    const D2D1_COLOR_F tile_bottom =
        with_alpha(mix_color(g.pal.accent, D2D1::ColorF(0.0f, 0.0f, 0.0f, 1.0f), 0.14f),
                   g.pal.accent.a);
    if (FAILED(hr = create_linear(tile_top, tile_bottom, g.tileBrush))) return hr;
  }
  load_caption_icon();
  load_brand_icon();
  // Branding images are decoded once after the first frame so their decode
  // time never delays presenting the window. On a device recreate they are
  // re-created from the cached raw bytes because D2D bitmaps are per-device.
  if (g.brandingLoaded) load_branding_images();
  return S_OK;
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

struct Layout {
  float left = kMargin;
  float top = 84.0f;
  float width = 520.0f;
  bool centered = false;
  bool has_panel = false;
  D2D1_RECT_F panel{};
};

Layout scene_layout(const Scene& s) {
  const auto panel_rect = [&]() {
    const float ph = 320.0f;
    const float top = std::max(64.0f, (g.height - kFooterHeight - ph) * 0.5f);
    return D2D1::RectF(g.width - kMargin - kPanelWidth, top, g.width - kMargin, top + ph);
  };
  Layout l;
  if (s.layout == kLayoutCentered) {
    l.centered = true;
    l.width = std::min(600.0f, g.width - 160.0f);
    l.left = (g.width - l.width) * 0.5f;
    l.top = 164.0f;
  } else if (s.layout == kLayoutCompact) {
    l.centered = true;
    l.width = std::min(440.0f, g.width - 160.0f);
    l.left = (g.width - l.width) * 0.5f;
    l.top = 150.0f;
  } else if (s.layout == kLayoutHeroLeft) {
    l.left = kMargin;
    l.width = g.width - 2.0f * kMargin - 140.0f;
    l.top = 64.0f;
    l.has_panel = true;
    l.panel = panel_rect();
  } else {  // split
    l.left = kMargin;
    l.has_panel = true;
    l.panel = panel_rect();
    l.width = l.panel.left - 40.0f - l.left;
    l.top = 84.0f;
  }
  return l;
}

bool scene_has_progress(const Scene& s) {
  for (const Element& e : s.elements) {
    if (e.kind == kElemProgress) return true;
  }
  return false;
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

void render_background() {
  const D2D1_SIZE_F size = g.rt->GetSize();
  g.rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));

  if (g.hc) {
    g.rt->FillRectangle(D2D1::RectF(0.0f, 0.0f, size.width, size.height), g.surfaceBrush.Get());
  } else if (g.bgBrush) {
    g.bgBrush->SetStartPoint(D2D1::Point2F(0.0f, 0.0f));
    g.bgBrush->SetEndPoint(D2D1::Point2F(0.0f, size.height));
    g.rt->FillRectangle(D2D1::RectF(0.0f, 0.0f, size.width, size.height), g.bgBrush.Get());
  }

  // Optional hero image: cover-fit behind the panel and content, faded by
  // `branding.hero_opacity`. High contrast keeps the plain system background.
  if (g.heroBitmap && !g.hc && g.theme.hero_opacity > 0.001f && g.brandingAlpha > 0.001f) {
    const D2D1_SIZE_F hs = g.heroBitmap->GetSize();
    if (hs.width > 0.0f && hs.height > 0.0f) {
      const float scale = std::max(size.width / hs.width, size.height / hs.height);
      const float sw = size.width / scale;
      const float sh = size.height / scale;
      const D2D1_RECT_F src = D2D1::RectF((hs.width - sw) * 0.5f, (hs.height - sh) * 0.5f,
                                          (hs.width - sw) * 0.5f + sw,
                                          (hs.height - sh) * 0.5f + sh);
      g.rt->DrawBitmap(g.heroBitmap.Get(), D2D1::RectF(0.0f, 0.0f, size.width, size.height),
                       std::clamp(g.theme.hero_opacity, 0.0f, 1.0f) * g.brandingAlpha,
                       D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, src);
    }
  }

  const float radius = g.theme.corner == 0 ? 0.0f : g.theme.radius_card;
  const D2D1_ROUNDED_RECT frame = D2D1::RoundedRect(
      D2D1::RectF(0.5f, 0.5f, size.width - 0.5f, size.height - 0.5f), radius, radius);
  g.rt->DrawRoundedRectangle(frame, g.borderBrush.Get(), 1.0f);
}

// Draws a decoded image inside `area`, preserving aspect ratio and centering.
void draw_bitmap_fit(ID2D1Bitmap* bitmap, const D2D1_RECT_F& area, float opacity = 1.0f) {
  if (!bitmap || opacity <= 0.001f) return;
  const D2D1_SIZE_F sz = bitmap->GetSize();
  if (sz.width <= 0.0f || sz.height <= 0.0f) return;
  const float aw = area.right - area.left;
  const float ah = area.bottom - area.top;
  if (aw <= 0.0f || ah <= 0.0f) return;
  const float scale = std::min(aw / sz.width, ah / sz.height);
  const float w = sz.width * scale;
  const float h = sz.height * scale;
  const float x = area.left + (aw - w) * 0.5f;
  const float y = area.top + (ah - h) * 0.5f;
  g.rt->DrawBitmap(bitmap, D2D1::RectF(x, y, x + w, y + h), std::clamp(opacity, 0.0f, 1.0f),
                   D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
}

// Draws the accent spotlight inside the card, clipped to its rounded outline.
void draw_panel_spot(const D2D1_RECT_F& panel, float radius, float cx, float cy, float rx,
                     float ry) {
  if (g.hc || !g.panelSpot || !g.d2d) return;
  ComPtr<ID2D1RoundedRectangleGeometry> geometry;
  if (FAILED(g.d2d->CreateRoundedRectangleGeometry(D2D1::RoundedRect(panel, radius, radius),
                                                   geometry.GetAddressOf())))
    return;
  const D2D1_RECT_F infinite = D2D1::RectF(-100000.0f, -100000.0f, 100000.0f, 100000.0f);
  const D2D1_LAYER_PARAMETERS params = D2D1::LayerParameters(
      infinite, geometry.Get(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), 1.0f,
      nullptr, D2D1_LAYER_OPTIONS_NONE);
  g.rt->PushLayer(params, nullptr);
  g.panelSpot->SetCenter(D2D1::Point2F(cx, cy));
  g.panelSpot->SetRadiusX(rx);
  g.panelSpot->SetRadiusY(ry);
  g.rt->FillRectangle(panel, g.panelSpot.Get());
  g.rt->PopLayer();
}

std::wstring scope_label() {
  uint16_t scope = g.plan.meta.scope;
  if (g.uninstall) scope = g.data.scope;
  // English fallbacks keep plans from older writers readable.
  std::wstring text = lookup_key(scope == kScopeMachine ? keys::kScopeMachine
                                                        : keys::kScopePerUser);
  if (text.empty()) text = scope == kScopeMachine ? L"Everyone on this PC \u00B7 admin needed"
                                                  : L"Just me \u00B7 no admin needed";
  return text;
}

std::wstring install_summary() {
  size_t files = 0;
  size_t shortcuts = 0;
  if (g.uninstall) {
    // The uninstaller plan is synthetic (no payload ops); count what the
    // journal will actually remove so the panel does not claim "0 files".
    for (const JournalEntry& e : g.data.journal) {
      if (e.kind == kJournalFile) ++files;
      else if (e.kind == kJournalShortcut) ++shortcuts;
    }
  } else {
    for (const Op& op : g.plan.ops) {
      if (op.code == kOpWriteFile) ++files;
      else if (op.code == kOpShortcut) {
        if (op.option_id != 0) {
          auto it = g.checks.find(op.option_id);
          if (it == g.checks.end() || !it->second) continue;
        }
        ++shortcuts;
      }
    }
  }
  return format(L"%u files  \u00B7  %u shortcut%s", static_cast<unsigned>(files),
                 static_cast<unsigned>(shortcuts), shortcuts == 1 ? L"" : L"s");
}

std::wstring format_bytes(uint64_t bytes) {
  if (bytes >= 1024ull * 1024 * 1024) {
    return format(L"%.1f GB", static_cast<double>(bytes) / (1024.0 * 1024.0 * 1024.0));
  }
  if (bytes >= 1024ull * 1024) {
    return format(L"%.1f MB", static_cast<double>(bytes) / (1024.0 * 1024.0));
  }
  return format(L"%llu KB",
                static_cast<unsigned long long>(std::max<uint64_t>(1, bytes / 1024ull)));
}

uint64_t free_space_bytes(const std::wstring& dir) {
  std::wstring probe = dir;
  while (probe.size() > 3) {
    if (GetFileAttributesW(probe.c_str()) != INVALID_FILE_ATTRIBUTES) break;
    const size_t pos = probe.find_last_of(L"\\/");
    if (pos == std::wstring::npos) break;
    probe = probe.substr(0, pos);
  }
  wchar_t volume[MAX_PATH]{};
  ULARGE_INTEGER free_bytes{};
  if (GetVolumePathNameW(probe.c_str(), volume, MAX_PATH) &&
      GetDiskFreeSpaceExW(volume, &free_bytes, nullptr, nullptr)) {
    return free_bytes.QuadPart;
  }
  return 0;
}

std::wstring install_footprint_label() {
  if (g.plan.meta.install_size == 0) return std::wstring();
  std::wstring label = L"Needs " + format_bytes(g.plan.meta.install_size);
  const uint64_t free_bytes = free_space_bytes(g.installDir);
  if (free_bytes > 0) label += L"  \u00B7  " + format_bytes(free_bytes) + L" free";
  return label;
}

std::wstring progress_file_label(float max_width) {
  if (!g.busy || g.progressFile.empty()) return std::wstring();
  const int pct =
      static_cast<int>(std::lround(std::clamp(g.progressFileFraction, 0.0f, 1.0f) * 100.0f));
  return fit_middle(g.progressFile + L"  \u00B7  " + std::to_wstring(pct) + L"%",
                    g.captionFmt.Get(), max_width);
}

std::wstring version_label() {
  std::wstring pattern = lookup_key(keys::kCommonVersion);
  if (pattern.empty()) pattern = L"Version {0}";
  return replace_all(pattern, L"{0}", utf8_to_wide(g.plan.meta.version));
}

std::wstring cancel_hint() {
  std::wstring text;
  if (g.cancelling) {
    text = lookup_key("progress.cancelling");
    if (!text.empty()) return text;
    return g.uninstall ? L"Cancelling\u2026" : L"Cancelling and undoing changes\u2026";
  }
  if (g.uninstall) {
    text = lookup_key("uninstall.cancel_hint");
    return text.empty() ? L"This can take a moment." : text;
  }
  if (g.stage == 4) {
    text = lookup_key(keys::kProgressStageRollingBack);
    if (!text.empty()) return text;
    return L"Rolling back";
  }
  text = lookup_key(keys::kProgressCancelHint);
  return text.empty() ? L"You can cancel at any time" : text;
}

void draw_steps(float cx, float top, float max_width);

void render_panel(const Layout& l, const Scene& s, bool has_progress) {
  (void)s;
  if (!l.has_panel) return;
  const float radius = g.theme.radius_card > 0.0f ? g.theme.radius_card : 16.0f;
  const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(l.panel, radius, radius);
  g.rt->FillRoundedRectangle(rr, g.surfaceBrush.Get());
  g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), g.theme.card_border);

  const float cx = (l.panel.left + l.panel.right) * 0.5f;
  if (has_progress) {
    // Stack the bar, stage, hint and three-step indicator in the upper three
    // quarters of the card and anchor the product name below them so nothing
    // overlaps even when the hint wraps to a longer localized string.
    const float ph = l.panel.bottom - l.panel.top;
    const float cy = l.panel.top + ph * 0.30f;
    const float stage_top = cy + ph * 0.18f;
    const float hint_top = stage_top + 26.0f;
    const float inner = l.panel.right - l.panel.left - 24.0f;
    const std::wstring file_label =
        g.theme.show_scope ? progress_file_label(inner) : std::wstring();
    const float steps_top = hint_top + (file_label.empty() ? 26.0f : 46.0f);
    draw_progress(cx, cy, g.theme.ring_radius, g.shown);
    int pct = static_cast<int>(std::lround(std::clamp(g.shown, 0.0f, 1.0f) * 100.0f));
    std::wstring pattern = lookup_key(keys::kProgressPercent);
    if (pattern.empty()) pattern = L"{0}%";
    draw_text(format_percent(pattern, pct), g.percentFmt.Get(), percent_text_rect(cx, cy),
              g.textBrush.Get(), true, true);
    std::wstring stage_value = stage_text(g.busy ? g.stage : 3);
    if (g.busy && !g.snapshotMode && g.busyStart > 0.0 && g.shown > 0.03f && g.stage == 2) {
      const double elapsed = (now_ms() - g.busyStart) / 1000.0;
      if (elapsed > 0.4) {
        const double remaining = elapsed * (1.0 - g.shown) / std::max(0.03f, g.shown);
        if (remaining >= 1.0 && remaining < 86400.0) {
          stage_value += L"  \u00B7  " + eta_label(remaining);
        }
      }
    }
    const std::wstring stage = fit_middle(stage_value, g.captionFmt.Get(), inner);
    draw_text(stage, g.captionFmt.Get(),
              D2D1::RectF(cx - inner * 0.5f, stage_top, cx + inner * 0.5f, stage_top + 24.0f),
              g.mutedBrush.Get(), true, true);
    if (g.busy && g.theme.show_scope) {
      if (!file_label.empty()) {
        draw_text(file_label, g.captionFmt.Get(),
                  D2D1::RectF(cx - inner * 0.5f, hint_top, cx + inner * 0.5f, hint_top + 20.0f),
                  g.mutedBrush.Get(), true, true);
      }
      draw_text(fit_middle(cancel_hint(), g.captionFmt.Get(), inner), g.captionFmt.Get(),
                D2D1::RectF(cx - inner * 0.5f, hint_top + (file_label.empty() ? 0.0f : 20.0f),
                            cx + inner * 0.5f,
                            hint_top + (file_label.empty() ? 22.0f : 42.0f)),
                g.mutedBrush.Get(), true, true);
    }
    draw_steps(cx, steps_top, inner);
    const std::wstring name = fit_middle(utf8_to_wide(g.plan.meta.name), g.captionFmt.Get(), inner);
    draw_text(name, g.captionFmt.Get(),
              D2D1::RectF(l.panel.left + 24.0f, l.panel.bottom - 42.0f, l.panel.right - 24.0f,
                          l.panel.bottom - 20.0f),
              g.mutedBrush.Get(), true, true);
    return;
  }

  // Flat brand mark (opt-in), product name, version, scope pill.
  const std::wstring name = utf8_to_wide(g.plan.meta.name);
  float content_y = l.panel.top + 64.0f;
  if (g.theme.show_brand) {
    const float box = 48.0f;
    const float top = l.panel.top + 40.0f;
    const D2D1_RECT_F logo_rect = D2D1::RectF(cx - box * 0.5f, top, cx + box * 0.5f, top + box);
    if (g.logoBitmap) {
      // Custom brand mark: aspect-fit inside the same 48 DIP slot.
      draw_bitmap_fit(g.logoBitmap.Get(), D2D1::RectF(logo_rect.left - 2.0f, logo_rect.top - 2.0f,
                                                      logo_rect.right + 2.0f,
                                                      logo_rect.bottom + 2.0f),
                      g.brandingAlpha);
    } else if (g.brandIconBitmap) {
      draw_bitmap_fit(g.brandIconBitmap.Get(), logo_rect);
    } else {
      const D2D1_ROUNDED_RECT logo_rr =
          D2D1::RoundedRect(logo_rect, g.theme.radius_control, g.theme.radius_control);
      g.rt->FillRoundedRectangle(logo_rr, g.accentBrush.Get());
      if (g.hc) g.rt->DrawRoundedRectangle(logo_rr, g.textBrush.Get(), 1.0f);
      std::wstring letter = L"x";
      if (!name.empty()) letter.assign(1, static_cast<wchar_t>(std::towupper(name[0])));
      draw_text(letter, g.logoFmt.Get(), logo_rect, g.onAccentBrush.Get(), true, true);
    }
    content_y = l.panel.top + 104.0f;
  }
  const float inner = l.panel.right - l.panel.left - 40.0f;
  draw_text(fit_middle(name, g.headingFmt.Get(), inner), g.headingFmt.Get(),
            D2D1::RectF(l.panel.left + 20.0f, content_y, l.panel.right - 20.0f, content_y + 32.0f),
            g.textBrush.Get(), true, true);
  std::wstring version = g.plan.meta.version.empty() ? std::wstring() : version_label();
  draw_text(version, g.captionFmt.Get(),
            D2D1::RectF(l.panel.left + 24.0f, content_y + 36.0f, l.panel.right - 24.0f,
                        content_y + 56.0f),
            g.mutedBrush.Get(), true, true);

  // Scope pill: a small accent dot plus plain-language trust cue.
  const std::wstring scope = scope_label();
  if (!scope.empty() && g.theme.show_scope) {
    const float tw = text_width(scope, g.captionFmt.Get());
    const float pw = std::min(inner, tw + 40.0f);
    const float ph = 26.0f;
    const float py = content_y + 72.0f;
    const D2D1_RECT_F pill = D2D1::RectF(cx - pw * 0.5f, py, cx + pw * 0.5f, py + ph);
    const D2D1_ROUNDED_RECT pill_rr = D2D1::RoundedRect(pill, ph * 0.5f, ph * 0.5f);
    g.rt->FillRoundedRectangle(pill_rr, g.surfaceAltBrush.Get());
    g.rt->DrawRoundedRectangle(pill_rr, g.borderBrush.Get(), 1.0f);
    g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(pill.left + 15.0f, py + ph * 0.5f), 3.0f, 3.0f),
                      g.accentBrush.Get());
    draw_text(fit_middle(scope, g.captionFmt.Get(), pw - 40.0f), g.captionFmt.Get(),
              D2D1::RectF(pill.left + 24.0f, py, pill.right - 10.0f, py + ph), g.textBrush.Get(),
              false, true);
  }

  // Concrete, derived facts beat vague reassurance: this is what will change.
  draw_text(install_summary(), g.captionFmt.Get(),
            D2D1::RectF(l.panel.left + 20.0f, content_y + 110.0f, l.panel.right - 20.0f,
                        content_y + 132.0f),
            g.mutedBrush.Get(), true, true);

  // Publisher footer, separated by a hairline to anchor the bottom of the card.
  if (g.theme.show_publisher && !g.plan.meta.publisher.empty()) {
    const float rule_y = l.panel.bottom - 84.0f;
    g.rt->DrawLine(D2D1::Point2F(l.panel.left + 44.0f, rule_y),
                   D2D1::Point2F(l.panel.right - 44.0f, rule_y), g.borderBrush.Get(), 1.0f);
    draw_text(fit_middle(utf8_to_wide(g.plan.meta.publisher), g.captionFmt.Get(), inner),
              g.captionFmt.Get(),
              D2D1::RectF(l.panel.left + 20.0f, l.panel.bottom - 56.0f, l.panel.right - 20.0f,
                          l.panel.bottom - 24.0f),
              g.mutedBrush.Get(), true, true);
  }
}

void render_progress_block(const Layout& l, float& y, bool in_panel) {
  if (in_panel) return;
  const float cx = l.left + l.width * 0.5f;
  const float cy = y + 118.0f;
  draw_progress(cx, cy, g.theme.ring_radius, g.shown);
  int pct = static_cast<int>(std::lround(std::clamp(g.shown, 0.0f, 1.0f) * 100.0f));
  std::wstring pattern = lookup_key(keys::kProgressPercent);
  if (pattern.empty()) pattern = L"{0}%";
  draw_text(format_percent(pattern, pct), g.percentFmt.Get(), percent_text_rect(cx, cy),
            g.textBrush.Get(), true, true);
  draw_text(stage_text(g.busy ? g.stage : 3), g.captionFmt.Get(),
            D2D1::RectF(cx - 140.0f, cy + 80.0f, cx + 140.0f, cy + 104.0f), g.mutedBrush.Get(),
            true, true);
  if (g.busy) {
    const std::wstring file_label =
        g.theme.show_scope ? progress_file_label(std::min(l.width, 300.0f)) : std::wstring();
    if (!file_label.empty()) {
      draw_text(file_label, g.captionFmt.Get(),
                D2D1::RectF(cx - 150.0f, cy + 108.0f, cx + 150.0f, cy + 128.0f),
                g.mutedBrush.Get(), true, true);
    }
    draw_text(cancel_hint(), g.captionFmt.Get(),
              D2D1::RectF(cx - 150.0f, cy + (file_label.empty() ? 110.0f : 128.0f),
                          cx + 150.0f, cy + (file_label.empty() ? 132.0f : 148.0f)),
              g.mutedBrush.Get(), true, true);
  }
  draw_steps(cx, cy + (g.busy && !g.progressFile.empty() ? 166.0f : 144.0f),
             std::min(l.width, g.width - 80.0f));
  y += 304.0f;
}

void draw_medallion(float cx, float cy, bool success) {
  const float r = 30.0f;
  if (success) {
    g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy), r, r), g.accentBrush.Get());
    g.rt->DrawLine(D2D1::Point2F(cx - 11.0f, cy + 0.5f), D2D1::Point2F(cx - 3.5f, cy + 8.0f),
                   g.onAccentBrush.Get(), 3.2f, g.ringStroke.Get());
    g.rt->DrawLine(D2D1::Point2F(cx - 3.5f, cy + 8.0f), D2D1::Point2F(cx + 11.5f, cy - 7.5f),
                   g.onAccentBrush.Get(), 3.2f, g.ringStroke.Get());
    return;
  }
  g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy), r, r), g.dangerBrush.Get());
  ComPtr<ID2D1SolidColorBrush> white;
  if (SUCCEEDED(g.rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f), white.GetAddressOf()))) {
    g.rt->DrawLine(D2D1::Point2F(cx, cy - 12.0f), D2D1::Point2F(cx, cy + 3.0f), white.Get(), 3.4f,
                   g.ringStroke.Get());
    g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(cx, cy + 11.5f), 2.2f, 2.2f), white.Get());
  }
}

// Three-step stage indicator (Preparing -> Installing -> Finishing) used on
// the progress page and in the split progress panel.
void draw_steps(float cx, float top, float max_width) {
  const std::wstring labels[3] = {stage_text(1), stage_text(2), stage_text(3)};
  int current = 3;
  if (g.busy) current = g.stage == 4 ? 3 : std::clamp(g.stage, 1, 3);
  const bool rollback = g.busy && g.stage == 4;
  // Keep the labels only when all three fit side by side; the full current
  // stage is already shown above, so long localized labels fall back to dots.
  float labels_need = 0.0f;
  for (int i = 0; i < 3; ++i) labels_need += text_width(labels[i], g.captionFmt.Get()) + 18.0f;
  const bool show_labels = labels_need <= max_width;
  const float total = std::max(60.0f, std::min(252.0f, max_width));
  const float left = std::max(8.0f, cx - total * 0.5f);
  const float step = total / 3.0f;
  const float cy = top + 6.0f;
  g.rt->DrawLine(D2D1::Point2F(left + step * 0.5f, cy), D2D1::Point2F(left + step * 2.5f, cy),
                 g.borderBrush.Get(), 1.0f);
  for (int i = 0; i < 3; ++i) {
    const float sx = left + step * (i + 0.5f);
    const bool complete = (i + 1) < current || (!g.busy && g.done);
    const bool active = (i + 1) == current;
    if (complete) {
      g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(sx, cy), 5.0f, 5.0f), g.accentBrush.Get());
    } else if (active) {
      ID2D1Brush* dot_brush = rollback ? g.dangerBrush.Get() : g.accentBrush.Get();
      g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(sx, cy), 5.5f, 5.5f), dot_brush);
    } else {
      g.rt->FillEllipse(D2D1::Ellipse(D2D1::Point2F(sx, cy), 4.5f, 4.5f), g.surfaceBrush.Get());
      g.rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(sx, cy), 4.5f, 4.5f), g.borderBrush.Get(), 1.0f);
    }
    if (!show_labels) continue;
    ID2D1Brush* label_brush = (complete || active) ? g.textBrush.Get() : g.mutedBrush.Get();
    draw_text(labels[i], g.captionFmt.Get(),
              D2D1::RectF(sx - step * 0.5f + 2.0f, top + 16.0f, sx + step * 0.5f - 2.0f,
                          top + 48.0f),
              label_brush, true);
  }
}

void draw_status_toast() {
  if (g.statusText.empty() || now_ms() > g.statusUntil) return;
  const float tw = text_width(g.statusText, g.bodyFmt.Get());
  const float w = std::min(g.width - 48.0f, tw + 44.0f);
  const float h = 38.0f;
  const float x = (g.width - w) * 0.5f;
  const float y = g.height - kFooterHeight - 52.0f;
  const D2D1_RECT_F rect = D2D1::RectF(x, y, x + w, y + h);
  const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, 19.0f, 19.0f);
  g.rt->FillRoundedRectangle(rr, g.surfaceAltBrush.Get());
  g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
  draw_text(g.statusText, g.bodyFmt.Get(), rect, g.textBrush.Get(), true, true);
}

void draw_tooltip() {
  if (!g.hasTooltip || g.tooltipText.empty()) return;
  if (g.hover < 0 || g.hover >= static_cast<int>(g.hits.size())) return;
  if (g.hits[static_cast<size_t>(g.hover)].action != 1002) return;
  const float max_text = g.width - 72.0f;
  const float tw = std::min(max_text, text_width(g.tooltipText, g.bodyFmt.Get()) + 2.0f);
  const float th = text_height(g.tooltipText, g.bodyFmt.Get(), tw);
  const float w = tw + 24.0f;
  const float h = th + 16.0f;
  const float x = std::clamp(g.tooltipAnchor.left, 16.0f, g.width - 16.0f - w);
  float y = g.tooltipAnchor.bottom + 8.0f;
  if (y + h > g.height - 16.0f) y = g.tooltipAnchor.top - h - 8.0f;
  const D2D1_RECT_F rect = D2D1::RectF(x, y, x + w, y + h);
  const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, 8.0f, 8.0f);
  g.rt->FillRoundedRectangle(rr, g.surfaceAltBrush.Get());
  g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
  draw_text(g.tooltipText, g.bodyFmt.Get(),
            D2D1::RectF(x + 12.0f, y + 8.0f, x + 12.0f + tw, y + 8.0f + th), g.textBrush.Get());
}

void render_scene() {
  const Scene* s = g.plan.scene(g.scene);
  if (!s) {
    // Unknown scene id: fall back to the first scene so previews never blank.
    if (!g.plan.scenes.empty()) s = &g.plan.scenes.front();
  }
  if (!s) return;

  g.hasTooltip = false;
  g.tooltipText.clear();
  const Layout l = scene_layout(*s);
  const bool has_progress = scene_has_progress(*s);
  const bool in_panel = has_progress && l.has_panel;
  render_panel(l, *s, in_panel);

  const float right = g.width - kMargin;
  const float bottom = g.height - kFooterHeight;
  std::vector<const Element*> buttons;
  std::wstring browse_label;
  for (const Element& e : s->elements) {
    if (e.kind != kElemButton) continue;
    if (e.action == kActionBrowse) {
      browse_label = element_text(e);
      continue;
    }
    buttons.push_back(&e);
  }

  size_t optional_shortcut_count = 0;
  for (const Op& op : g.plan.ops) {
    if (op.code == kOpShortcut && op.option_id != 0) ++optional_shortcut_count;
  }
  const bool compact_options = s->id == kSceneOptions && !g.uninstall && !in_panel && !g.busy &&
                               optional_shortcut_count > 0 && g.height < 540.0f;
  float y = compact_options ? 52.0f : l.top;
  // Multi-locale plans offer an unobtrusive language switch on Welcome.
  if (s->id == kSceneWelcome && !g.uninstall && !g.busy && g.plan.locales.size() > 1 &&
      l.top > 50.0f) {
    const std::wstring label =
        optional_label("common.language", L"Language");
    const float label_w = text_width(label, g.captionFmt.Get());
    const float pill_y = l.top - 26.0f;
    const float pill_h = 20.0f;
    draw_text(label, g.captionFmt.Get(),
              D2D1::RectF(l.left, pill_y, l.left + label_w + 6.0f, pill_y + pill_h),
              g.mutedBrush.Get(), false, true);
    float px = l.left + label_w + 12.0f;
    for (size_t i = 0; i < g.plan.locales.size(); ++i) {
      const std::wstring tag = locale_short_label(g.plan.locales[i].locale_id);
      const float pw = std::max(38.0f, text_width(tag, g.captionFmt.Get()) + 18.0f);
      if (px + pw > l.left + l.width) break;
      const D2D1_RECT_F rect = D2D1::RectF(px, pill_y, px + pw, pill_y + pill_h);
      const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, pill_h * 0.5f, pill_h * 0.5f);
      const bool active = i == g.locale_index;
      g.rt->FillRoundedRectangle(rr, active ? g.accentBrush.Get() : g.surfaceAltBrush.Get());
      g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), active ? 0.0f : 1.0f);
      draw_text(tag, g.captionFmt.Get(), rect, active ? g.onAccentBrush.Get() : g.textBrush.Get(),
                true, true);
      HitTarget hit{rect, 1007, static_cast<uint32_t>(i + 1)};
      hit.name = L"Language: " + utf8_to_wide(g.plan.locales[i].locale_id) +
                 (active ? L" (current)" : L"");
      g.hits.push_back(std::move(hit));
      px += pw + 6.0f;
    }
  }
  // Centered completion / failure scenes get a medallion above the title so
  // the page has a clear focal point instead of a bare heading in empty space.
  if (g.theme.show_medallion && l.centered &&
      (s->id == kSceneFinish || s->id == kSceneFailure)) {
    const float mcx = l.left + l.width * 0.5f;
    const float mcy = y + 30.0f;
    if (!g.reduced && g.sceneT < 1.0f) {
      // Pop-in: scale from 70% with a slight curve overshoot and fade in.
      const float pop = curve_ease(g.theme.curve, g.sceneT);
      const float scale = 0.70f + 0.30f * std::max(0.0f, std::min(pop, 1.15f));
      const float alpha = std::clamp(g.sceneT * 2.2f, 0.0f, 1.0f);
      const D2D1_LAYER_PARAMETERS lp = D2D1::LayerParameters(
          D2D1::RectF(0.0f, 0.0f, g.width, g.height), nullptr,
          D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), alpha, nullptr,
          D2D1_LAYER_OPTIONS_NONE);
      g.rt->PushLayer(lp, nullptr);
      g.rt->SetTransform(D2D1::Matrix3x2F::Scale(scale, scale, D2D1::Point2F(mcx, mcy)) *
                         D2D1::Matrix3x2F::Translation(0.0f, g.sceneShift));
      draw_medallion(mcx, mcy, s->id == kSceneFinish);
      g.rt->SetTransform(D2D1::Matrix3x2F::Translation(0.0f, g.sceneShift));
      g.rt->PopLayer();
    } else {
      draw_medallion(mcx, mcy, s->id == kSceneFinish);
    }
    y += 80.0f;
  }
  bool first_text = true;
  int elem_anim_index = 0;
  for (const Element& e : s->elements) {
    if (e.kind == kElemButton) continue;
    if (in_panel && (e.kind == kElemProgress || e.bind == kBindStage || e.bind == kBindPercent)) {
      continue;
    }
    // Per-element stagger: each item starts `stagger_ms` after the previous
    // one and eases in with the theme curve. Snapshot/reduced render at rest.
    const bool animating = !g.reduced && g.sceneT < 1.0f;
    float elem_alpha = 1.0f;
    float elem_dy = 0.0f;
    if (animating) {
      const float enter = std::max(1.0f, static_cast<float>(g.theme.enter_ms));
      const float elapsed = g.sceneT * enter;
      const float delay =
          static_cast<float>(elem_anim_index) * static_cast<float>(g.theme.stagger_ms);
      const float local = std::clamp((elapsed - delay) / enter, 0.0f, 1.0f);
      const float eased = curve_ease(g.theme.curve, local);
      elem_alpha = std::clamp(eased, 0.0f, 1.0f);
      elem_dy = (1.0f - std::clamp(eased, 0.0f, 1.15f)) * 10.0f;
    }
    const bool elem_layer = animating && (elem_alpha < 0.999f || std::fabs(elem_dy) > 0.01f);
    if (elem_layer) {
      const D2D1_LAYER_PARAMETERS lp = D2D1::LayerParameters(
          D2D1::RectF(0.0f, 0.0f, g.width, g.height), nullptr,
          D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), elem_alpha, nullptr,
          D2D1_LAYER_OPTIONS_NONE);
      g.rt->PushLayer(lp, nullptr);
      g.rt->SetTransform(D2D1::Matrix3x2F::Translation(0.0f, g.sceneShift + elem_dy));
    }
    const std::wstring text = element_text(e);
    switch (e.kind) {
      case kElemText: {
        if (e.style_id == kStyleEyebrow) {
          // A small step marker: a short accent rule followed by a quiet label.
          g.rt->FillRoundedRectangle(
              D2D1::RoundedRect(D2D1::RectF(l.left, y + 7.0f, l.left + 20.0f, y + 10.0f), 1.5f, 1.5f),
              g.accentBrush.Get());
          draw_text(text, g.captionFmt.Get(),
                    D2D1::RectF(l.left + 30.0f, y, l.left + l.width, y + 18.0f),
                    g.mutedBrush.Get(), l.centered, true);
          y += compact_options ? 24.0f : 34.0f;
          break;
        }
        if (e.style_id == kStyleDetail) {
          if (compact_options) break;  // keep room for optional shortcut toggles
          const float h = text_height(text, g.bodyFmt.Get(), l.width);
          draw_text(text, g.bodyFmt.Get(),
                    D2D1::RectF(l.left, y, l.left + l.width, y + h + 4.0f),
                    g.mutedBrush.Get(), l.centered);
          y += h + 22.0f;
          break;
        }
        if (e.bind == kBindStage || e.bind == kBindPercent) {
          // Only shown when the scene has no progress element of its own.
          if (has_progress) break;
          std::wstring value;
          if (e.bind == kBindStage) {
            value = stage_text(g.busy ? g.stage : 3);
          } else {
            std::wstring pattern = text.empty() ? L"{0}%" : text;
            value = format_percent(pattern,
                                   static_cast<int>(std::lround(std::clamp(g.shown, 0.0f, 1.0f) * 100.0f)));
          }
          draw_text(value, g.captionFmt.Get(),
                    D2D1::RectF(l.left, y, l.left + l.width, y + 22.0f), g.mutedBrush.Get(),
                    l.centered);
          y += 26.0f;
          break;
        }
        if (e.bind == kBindFailure) {
          const std::wstring body = g.failureText.empty() ? text : g.failureText;
          const float h = text_height(body, g.bodyFmt.Get(), l.width);
          draw_text(body, g.bodyFmt.Get(), D2D1::RectF(l.left, y, l.left + l.width, y + h + 4.0f),
                    g.dangerBrush.Get(), l.centered);
          y += h + 20.0f;
          break;
        }
        if (e.bind == kBindLicense) {
          // Scrollable, clipped legal text with a proportional thumb. The
          // document travels in meta tag 14 so no loose file is ever dropped.
          const float box_h = std::max(80.0f, g.height - kFooterHeight - y - 68.0f);
          const D2D1_RECT_F box = D2D1::RectF(l.left, y, l.left + l.width, y + box_h);
          g.licenseBox = box;
          const float radius = g.theme.radius_control > 0.0f ? g.theme.radius_control : 10.0f;
          const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(box, radius, radius);
          g.rt->FillRoundedRectangle(rr, g.surfaceBrush.Get());
          g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), g.theme.card_border);

          const std::wstring wide = utf8_to_wide(g.plan.meta.license_text);
          const float text_w = std::max(40.0f, box.right - box.left - 30.0f);
          ComPtr<IDWriteTextLayout> layout;
          HRESULT hr = g.dw->CreateTextLayout(
              wide.c_str(), static_cast<UINT32>(wide.size()), g.licenseFmt.Get(), text_w,
              100000.0f, layout.GetAddressOf());
          float total_h = 0.0f;
          if (SUCCEEDED(hr) && layout) {
            DWRITE_TEXT_METRICS metrics{};
            if (SUCCEEDED(layout->GetMetrics(&metrics))) total_h = metrics.height + 16.0f;
          }
          const float view_h = box.bottom - box.top - 16.0f;
          g.licenseMaxScroll = std::max(0.0f, total_h - view_h);
          g.licenseScroll = std::clamp(g.licenseScroll, 0.0f, g.licenseMaxScroll);
          const D2D1_RECT_F clip = D2D1::RectF(box.left + 4.0f, box.top + 4.0f,
                                               box.right - 4.0f, box.bottom - 4.0f);
          g.rt->PushAxisAlignedClip(clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
          if (layout) {
            g.rt->DrawTextLayout(
                D2D1::Point2F(box.left + 12.0f, box.top + 8.0f - g.licenseScroll), layout.Get(),
                g.textBrush.Get(), D2D1_DRAW_TEXT_OPTIONS_CLIP);
          }
          g.rt->PopAxisAlignedClip();
          if (g.licenseMaxScroll > 0.5f) {
            const float tx = box.right - 8.0f;
            const float ty = box.top + 8.0f;
            const float th = box_h - 16.0f;
            const D2D1_ROUNDED_RECT track =
                D2D1::RoundedRect(D2D1::RectF(tx, ty, tx + 3.0f, ty + th), 1.5f, 1.5f);
            g.rt->FillRoundedRectangle(track, g.surfaceAltBrush.Get());
            const float thumb_h = std::max(24.0f, th * view_h / std::max(1.0f, total_h));
            const float thumb_y = ty + (th - thumb_h) * (g.licenseScroll / g.licenseMaxScroll);
            const D2D1_ROUNDED_RECT thumb =
                D2D1::RoundedRect(D2D1::RectF(tx - 1.0f, thumb_y, tx + 4.0f, thumb_y + thumb_h),
                                  2.5f, 2.5f);
            g.rt->FillRoundedRectangle(thumb, g.mutedBrush.Get());
          }
          y += box_h + 16.0f;
          break;
        }
        if (e.bind == kBindInstallDir) {
          const float box_h = 60.0f;
          const D2D1_RECT_F field = D2D1::RectF(l.left, y, l.left + l.width, y + box_h);
          const D2D1_ROUNDED_RECT box = D2D1::RoundedRect(field, 10.0f, 10.0f);
          g.rt->FillRoundedRectangle(box, g.surfaceBrush.Get());
          g.rt->DrawRoundedRectangle(box, g.borderBrush.Get(), 1.0f);
          // Below ~250 DIP the folder tile and a narrower Browse button leave
          // enough room for the path and label instead of ellipsizing both.
          const bool narrow = l.width < 250.0f;
          if (!narrow) {
            // Vector folder glyph in a soft tile so the field reads as a location.
            const D2D1_RECT_F tile =
                D2D1::RectF(l.left + 12.0f, y + 13.0f, l.left + 46.0f, y + 47.0f);
            g.rt->FillRoundedRectangle(D2D1::RoundedRect(tile, 9.0f, 9.0f), g.surfaceAltBrush.Get());
            const float fx = tile.left + 8.0f;
            const float fy = tile.top + 10.0f;
            g.rt->FillRoundedRectangle(
                D2D1::RoundedRect(D2D1::RectF(fx, fy, fx + 9.0f, fy + 6.0f), 1.5f, 1.5f),
                g.accentBrush.Get());
            g.rt->FillRoundedRectangle(
                D2D1::RoundedRect(D2D1::RectF(fx, fy + 3.0f, fx + 18.0f, fy + 14.0f), 2.0f, 2.0f),
                g.accentBrush.Get());
          }

          // Clicking anywhere on the field shows the full path when truncated;
          // the Browse button is pushed afterwards so it wins hit-testing.
          g.hits.push_back(HitTarget{field, 1002, 0});

          const float tx = l.left + (narrow ? 14.0f : 58.0f);
          float tw = l.left + l.width - 14.0f - tx;
          if (!browse_label.empty()) {
            const float bw = narrow ? 68.0f : 88.0f;
            const float bh = 32.0f;
            const D2D1_RECT_F brect = D2D1::RectF(field.right - 10.0f - bw,
                                                  y + (box_h - bh) * 0.5f,
                                                  field.right - 10.0f, y + (box_h + bh) * 0.5f);
            const bool available = !(g.cfg.install.sandbox || g.cfg.install.devPreview);
            draw_button(brect, browse_label, false,
                        g.hover == static_cast<int>(g.hits.size()), available,
                        g.pressIndex == static_cast<int>(g.hits.size()));
            if (available) {
              HitTarget hit{brect, kActionBrowse, 0};
              hit.name = browse_label;
              g.hits.push_back(std::move(hit));
            }
            tw = brect.left - 10.0f - tx;
          }
          if (tw < 40.0f) tw = 40.0f;
          std::wstring label = text;
          if (label.empty()) label = L"Install location";
          draw_text(fit_middle(label, g.captionFmt.Get(), tw), g.captionFmt.Get(),
                    D2D1::RectF(tx, y + 9.0f, tx + tw, y + 24.0f), g.mutedBrush.Get(), false, true);
          const std::wstring value = g.installDir.empty() ? L"" : g.installDir;
          const std::wstring fitted = fit_middle(value, g.bodyFmt.Get(), tw);
          draw_text(fitted, g.bodyFmt.Get(), D2D1::RectF(tx, y + 26.0f, tx + tw, y + 50.0f),
                    g.textBrush.Get(), false, true);
          if (fitted != value) {
            g.hasTooltip = true;
            g.tooltipText = value;
            g.tooltipAnchor = field;
          }
          y += box_h + 16.0f;
          if (s->id == kSceneOptions && !in_panel && !g.busy) {
            std::wstring notice;
            bool is_error = false;
            if (!g.preflightError.empty()) {
              notice = g.preflightError;
              is_error = true;
            } else if (g.hasExistingInstall) {
              const std::wstring next = utf8_to_wide(g.plan.meta.version);
              if (g.existingVersion.empty()) {
                notice = L"An earlier version is already installed. This will update it in place.";
              } else if (!next.empty() && compare_versions(g.existingVersion, next) < 0) {
                notice = format(L"Version %s is installed. This will update it to %s.",
                                g.existingVersion.c_str(), next.c_str());
              } else if (!next.empty() && compare_versions(g.existingVersion, next) > 0) {
                notice = format(L"Version %s is installed. Installing %s will downgrade it.",
                                g.existingVersion.c_str(), next.c_str());
              } else {
                notice = format(L"Version %s is already installed. This will reinstall it in place.",
                                g.existingVersion.c_str());
              }
            }
            if (!notice.empty()) {
              const float h = text_height(notice, g.bodyFmt.Get(), l.width);
              draw_text(notice, g.bodyFmt.Get(),
                        D2D1::RectF(l.left, y - 4.0f, l.left + l.width, y + h + 4.0f),
                        is_error ? g.dangerBrush.Get() : g.mutedBrush.Get());
              y += h + 12.0f;
            }
          }
          const std::wstring footprint = install_footprint_label();
          if (!footprint.empty()) {
            draw_text(footprint, g.captionFmt.Get(),
                      D2D1::RectF(l.left, y - 4.0f, l.left + l.width, y + 14.0f),
                      g.mutedBrush.Get(), false, true);
            y += compact_options ? 12.0f : 16.0f;
          }
          break;
        }
        if (first_text) {
          const float h = text_height(text, g.titleFmt.Get(), l.width);
          draw_text(text, g.titleFmt.Get(),
                    D2D1::RectF(l.left, y, l.left + l.width, y + h + 6.0f), g.textBrush.Get(),
                    l.centered);
          y += h + (compact_options ? 8.0f : 16.0f);
          first_text = false;
        } else {
          const float h = text_height(text, g.bodyFmt.Get(), l.width);
          draw_text(text, g.bodyFmt.Get(),
                    D2D1::RectF(l.left, y, l.left + l.width, y + h + 4.0f), g.mutedBrush.Get(),
                    l.centered);
          y += h + (compact_options ? 10.0f : 18.0f);
        }
        break;
      }
      case kElemCheckbox: {
        const uint32_t id = canonical_check_id(e.text_id);
        auto it = g.checks.find(id);
        if (it == g.checks.end()) {
          const bool launch = id == string_id("options.launch");
          it = g.checks.emplace(id, launch).first;
        }
        const float box_y = y + 4.0f;
        float x = l.left;
        float label_right = l.left + l.width;
        if (l.centered) {
          // Center the box + label as one group on centered pages.
          const float tw = text_width(text, g.bodyFmt.Get());
          const float total = 32.0f + tw;
          x = l.left + std::max(0.0f, (l.width - total) * 0.5f);
          label_right = x + total + 4.0f;
        }
        // Long localized / narrow-column labels step down to caption type and
        // grow the row; single-line labels keep the original geometry.
        const float label_w = std::max(40.0f, label_right - x - 32.0f);
        const bool fits = text_width(text, g.bodyFmt.Get()) <= label_w;
        const float row_h = compact_options
                                ? 30.0f
                                : (fits ? 36.0f
                                        : std::max(36.0f,
                                                   text_height(text, g.captionFmt.Get(), label_w) +
                                                       12.0f));
        draw_checkbox(x, box_y, it->second);
        draw_text(text, fits ? g.bodyFmt.Get() : g.captionFmt.Get(),
                  D2D1::RectF(x + 32.0f, box_y, label_right,
                              box_y + (fits ? 20.0f : row_h - 4.0f)),
                  g.textBrush.Get(), false, true);
        HitTarget check_hit{D2D1::RectF(x - 4.0f, y - 2.0f, label_right + 4.0f, y + row_h - 6.0f),
                            kActionNone, id};
        check_hit.name = text;
        g.hits.push_back(std::move(check_hit));
        y += row_h;
        break;
      }
      case kElemProgress:
        render_progress_block(l, y, in_panel);
        break;
      case kElemImage: {
        const float h = 112.0f;
        const D2D1_RECT_F rect = D2D1::RectF(l.left, y, l.left + std::min(l.width, 260.0f), y + h);
        const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, 14.0f, 14.0f);
        g.rt->FillRoundedRectangle(rr, g.surfaceAltBrush.Get());
        g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
        y += h + 16.0f;
        break;
      }
      case kElemLink: {
        const float h = text_height(text, g.bodyFmt.Get(), l.width);
        draw_text(text, g.bodyFmt.Get(), D2D1::RectF(l.left, y, l.left + l.width, y + h + 4.0f),
                  g.accentBrush.Get());
        y += h + 12.0f;
        break;
      }
      case kElemCard:
      case kElemOptionCard: {
        const float h = e.kind == kElemCard ? 88.0f : 64.0f;
        const D2D1_RECT_F rect = D2D1::RectF(l.left, y, l.left + l.width, y + h);
        const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(rect, 12.0f, 12.0f);
        g.rt->FillRoundedRectangle(rr, g.surfaceBrush.Get());
        g.rt->DrawRoundedRectangle(rr, g.borderBrush.Get(), 1.0f);
        draw_text(text, g.bodyFmt.Get(),
                  D2D1::RectF(l.left + 16.0f, y + 14.0f, l.left + l.width - 16.0f, y + h - 12.0f),
                  g.textBrush.Get());
        y += h + 14.0f;
        break;
      }
      case kElemSpacer:
        y += 16.0f;
        break;
      default:
        break;
    }
    if (elem_layer) {
      g.rt->SetTransform(D2D1::Matrix3x2F::Translation(0.0f, g.sceneShift));
      g.rt->PopLayer();
    }
    ++elem_anim_index;
  }

  // Optional shortcut toggles derived from SHORTCUT ops. Optional shortcut.*
  // locale keys provide localized labels with English fallbacks.
  if (s->id == kSceneOptions && !g.uninstall && !in_panel && !g.busy) {
    for (const Op& op : g.plan.ops) {
      if (op.code != kOpShortcut || op.option_id == 0) continue;
      const char* key = op.location == 0    ? keys::kShortcutStartMenu
                        : op.location == 1  ? keys::kShortcutDesktop
                                            : keys::kShortcutStartup;
      const std::wstring label =
          optional_label(key, op.location == 0    ? L"Add a Start menu shortcut"
                              : op.location == 1 ? L"Create a desktop shortcut"
                                                 : L"Start this app with Windows");
      const float box_y = y + 4.0f;
      const float label_w = std::max(40.0f, l.width - 32.0f);
      const bool fits = text_width(label, g.bodyFmt.Get()) <= label_w;
      const float row_h = compact_options
                              ? 30.0f
                              : (fits ? 36.0f
                                      : std::max(36.0f,
                                                 text_height(label, g.captionFmt.Get(), label_w) +
                                                     12.0f));
      auto it = g.checks.find(op.option_id);
      const bool checked = it != g.checks.end() && it->second;
      draw_checkbox(l.left, box_y, checked);
      draw_text(label, fits ? g.bodyFmt.Get() : g.captionFmt.Get(),
                D2D1::RectF(l.left + 32.0f, box_y, l.left + l.width,
                            box_y + (fits ? 20.0f : row_h - 4.0f)),
                g.textBrush.Get(), false, true);
      HitTarget hit{D2D1::RectF(l.left - 4.0f, y - 2.0f, l.left + l.width + 4.0f,
                                y + row_h - 6.0f),
                    kActionNone, op.option_id};
      hit.name = label;
      g.hits.push_back(std::move(hit));
      y += row_h;
    }
  }

  // Footer buttons: primary rightmost, secondary to its left.
  const float button_height = g.theme.button_height;
  const float button_y = g.height - button_height - 22.0f;
  const Element* primary = nullptr;
  for (const Element* e : buttons) {
    if (e->action == kActionInstall || e->action == kActionNext || e->action == kActionClose ||
        e->action == kActionRetry) {
      primary = e;
    }
  }
  float total_width = 0.0f;
  if (primary) total_width += 150.0f + 12.0f;
  for (const Element* e : buttons) {
    if (e != primary) total_width += 124.0f + 12.0f;
  }
  float x = g.theme.button_align == 1 ? (g.width + total_width) * 0.5f - 12.0f : right;
  float row_left = g.width;
  const bool license_gate = !g.uninstall && g.scene == kSceneLicense && !g.plan.meta.license_text.empty();
  if (primary) {
    const std::wstring label = element_text(*primary);
    const float w = 150.0f;
    const bool enabled = (!g.busy || primary->action == kActionCancel) &&
                         !(license_gate && primary->action == kActionNext && !license_accepted());
    x -= w;
    const D2D1_RECT_F rect = D2D1::RectF(x, button_y, x + w, button_y + button_height);
    row_left = std::min(row_left, rect.left);
    draw_button(rect, label, true, g.hover == static_cast<int>(g.hits.size()), enabled,
                g.pressIndex == static_cast<int>(g.hits.size()));
    if (enabled) {
      HitTarget hit{rect, primary->action, 0};
      hit.name = label;
      g.hits.push_back(std::move(hit));
    }
    x -= 12.0f;
  }
  for (auto it = buttons.rbegin(); it != buttons.rend(); ++it) {
    const Element* e = *it;
    if (e == primary) continue;
    const std::wstring label = element_text(*e);
    const float w = 124.0f;
    const bool enabled = !g.busy || e->action == kActionCancel;
    x -= w;
    const D2D1_RECT_F rect = D2D1::RectF(x, button_y, x + w, button_y + button_height);
    row_left = std::min(row_left, rect.left);
    draw_button(rect, label, false, g.hover == static_cast<int>(g.hits.size()), enabled,
                g.pressIndex == static_cast<int>(g.hits.size()));
    if (enabled) {
      HitTarget hit{rect, e->action, 0};
      hit.name = label;
      g.hits.push_back(std::move(hit));
    }
    x -= 12.0f;
  }

  // Contextual runtime actions that stay out of the binary plan: an explicit
  // Cancel on the progress page, Open folder on Finish and Copy error details
  // on Failure. Labels can be localized with optional locale keys.
  const bool had_buttons = !buttons.empty();
  const auto extra_button = [&](const std::wstring& label, uint16_t action, float width,
                                bool enabled) {
    if (g.width < 700.0f && s->id == kSceneFinish) width = std::min(width, 120.0f);
    if (had_buttons) {
      x -= width;
    } else {
      x = g.theme.button_align == 1 ? (g.width - width) * 0.5f : right - width;
    }
    const D2D1_RECT_F rect = D2D1::RectF(x, button_y, x + width, button_y + button_height);
    row_left = std::min(row_left, rect.left);
    const bool hovered = g.hover == static_cast<int>(g.hits.size());
    draw_button(rect, label, false, hovered, enabled,
                g.pressIndex == static_cast<int>(g.hits.size()));
    if (enabled) {
      HitTarget hit{rect, action, 0};
      hit.name = label;
      g.hits.push_back(std::move(hit));
    }
    x -= 12.0f;
  };
  if (g.busy && !g.uninstall && s->id == kSceneProgress) {
    const std::wstring label = optional_label("progress.cancel", L"Cancel");
    extra_button(label, kActionCancel, 124.0f, !g.cancelling);
  }
  if (!g.busy && !g.uninstall && g.done && s->id == kSceneFinish && !g.installDir.empty()) {
    extra_button(optional_label("finish.open_folder", L"Open folder"), 1003, 140.0f, true);
  }
  if (!g.busy && !g.uninstall && g.done && s->id == kSceneFinish &&
      !g.plan.meta.update_manifest.empty()) {
    extra_button(g.width < 700.0f ? optional_label(keys::kFinishUpdateShort, L"Updates")
                                  : optional_label(keys::kFinishUpdate, L"Check for updates"),
                 1008, 150.0f, true);
  }
  if (!g.busy && !g.uninstall && g.done && s->id == kSceneFinish && g.rebootRecommended &&
      !g.cfg.install.noRestart && !g.cfg.install.sandbox && !g.cfg.install.devPreview) {
    extra_button(optional_label("finish.restart", L"Restart now"), 1006, 124.0f, true);
  }
  if (!g.busy && g.failed && s->id == kSceneFailure) {
    extra_button(optional_label("failure.copy_details", L"Copy error details"), 1004, 172.0f,
                 true);
    if (!log_path().empty()) {
      extra_button(optional_label("failure.open_log", L"Open log"), 1005, 104.0f, true);
    }
  }

  g.rt->DrawLine(D2D1::Point2F(kMargin, bottom), D2D1::Point2F(g.width - kMargin, bottom),
                 g.borderBrush.Get(), 1.0f);
  std::wstring footer = utf8_to_wide(g.plan.meta.name);
  if (!g.plan.meta.version.empty()) {
    if (!footer.empty()) footer += L"  \x00B7  ";
    footer += utf8_to_wide(g.plan.meta.version);
  }
  // The footer buttons sit in the same vertical band as the product label, so
  // at narrow widths (e.g. 640 DIP with three Failure actions) the label is
  // omitted rather than drawn underneath the button row.
  const float footer_right = row_left >= g.width ? g.width - kMargin : row_left - 16.0f;
  if (footer.empty() || text_width(footer, g.captionFmt.Get()) <= footer_right - kMargin) {
    draw_text(footer, g.captionFmt.Get(),
              D2D1::RectF(kMargin, g.height - 40.0f, std::max(kMargin, footer_right),
                          g.height - 16.0f),
              g.mutedBrush.Get(), false, true);
  }

  // Caption bar: optional app icon, title, then system buttons. Everything is
  // vertically centered in the 34 DIP caption strip.
  std::wstring caption = g.uninstall ? utf8_to_wide(g.data.window_title)
                                     : utf8_to_wide(g.plan.meta.name) + L" Setup";
  if (caption.empty()) caption = g.uninstall ? L"Uninstall" : L"Setup";
  float caption_text_x = 18.0f;
  if (g.captionIcon && g.captionIconDip > 0.0f) {
    const float isz = std::min(g.captionIconDip, 18.0f);
    const float iy = (kCaptionHeight - isz) * 0.5f;
    g.rt->DrawBitmap(g.captionIcon.Get(), D2D1::RectF(16.0f, iy, 16.0f + isz, iy + isz));
    caption_text_x = 16.0f + isz + 8.0f;
  }
  draw_text(fit_middle(caption, g.captionFmt.Get(), g.width - 110.0f - caption_text_x),
            g.captionFmt.Get(),
            D2D1::RectF(caption_text_x, 0.0f, g.width - 106.0f, kCaptionHeight),
            g.textBrush.Get(), false, true);

  // System buttons are drawn as vector strokes so they stay optically centered
  // at every DPI and never depend on an icon font being installed.
  const auto caption_button = [&](float bx, bool close, int id) {
    const bool hovered = g.hover == id;
    if (hovered) {
      const D2D1_ROUNDED_RECT rr = D2D1::RoundedRect(
          D2D1::RectF(bx + 3.0f, 4.0f, bx + kCaptionButtonWidth - 3.0f, kCaptionHeight - 4.0f), 6.0f,
          6.0f);
      g.rt->FillRoundedRectangle(rr, close ? g.closeBrush.Get() : g.trackBrush.Get());
    }
    ID2D1Brush* stroke = (hovered && close) ? g.onAccentBrush.Get() : g.textBrush.Get();
    const float cx = bx + kCaptionButtonWidth * 0.5f;
    const float cy = kCaptionHeight * 0.5f;
    if (close) {
      const float d = 4.75f;
      g.rt->DrawLine(D2D1::Point2F(cx - d, cy - d), D2D1::Point2F(cx + d, cy + d), stroke, 1.1f);
      g.rt->DrawLine(D2D1::Point2F(cx - d, cy + d), D2D1::Point2F(cx + d, cy - d), stroke, 1.1f);
    } else {
      const float d = 5.5f;
      g.rt->DrawLine(D2D1::Point2F(cx - d, cy), D2D1::Point2F(cx + d, cy), stroke, 1.1f);
    }
    HitTarget cap_hit{D2D1::RectF(bx, 0.0f, bx + kCaptionButtonWidth, kCaptionHeight),
                      static_cast<uint16_t>(close ? 1000 : 1001), 0};
    cap_hit.name = close ? L"Close" : L"Minimize";
    g.hits.push_back(std::move(cap_hit));
  };
  caption_button(g.width - kCaptionButtonWidth, true, 1000);
  caption_button(g.width - kCaptionButtonWidth * 2.0f, false, 1001);

  // Keyboard focus ring (Tab / Shift+Tab) drawn around the focused target.
  if (g.focusIndex >= 0 && g.focusIndex < static_cast<int>(g.hits.size())) {
    const D2D1_RECT_F r = g.hits[static_cast<size_t>(g.focusIndex)].rect;
    if (r.right > r.left && r.bottom > r.top) {
      const D2D1_ROUNDED_RECT ring = D2D1::RoundedRect(
          D2D1::RectF(r.left - 2.0f, r.top - 2.0f, r.right + 2.0f, r.bottom + 2.0f), 7.0f, 7.0f);
      g.rt->DrawRoundedRectangle(ring, g.accentBrush.Get(), 2.0f);
    }
  }
  draw_status_toast();
  draw_tooltip();
}

HRESULT render() {
  if (!g.rt) {
    if (FAILED(create_device())) return E_FAIL;
  }
  const D2D1_SIZE_F size = g.rt->GetSize();
  if (size.width > 0.0f) g.width = size.width;
  if (size.height > 0.0f) g.height = size.height;

  g.rt->BeginDraw();
  g.hits.clear();
  render_background();
  if (g.sceneT < 1.0f && !g.reduced) {
    const float t = std::clamp(curve_ease(g.theme.curve, g.sceneT), 0.0f, 1.0f);
    g.sceneShift = (1.0f - t) * 12.0f;
    const D2D1_LAYER_PARAMETERS params = D2D1::LayerParameters(
        D2D1::RectF(0.0f, 0.0f, size.width, size.height), nullptr,
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1::IdentityMatrix(), t, nullptr,
        D2D1_LAYER_OPTIONS_NONE);
    g.rt->PushLayer(params, nullptr);
    g.rt->SetTransform(D2D1::Matrix3x2F::Translation(0.0f, g.sceneShift));
    render_scene();
    g.rt->SetTransform(D2D1::IdentityMatrix());
    g.rt->PopLayer();
  } else {
    g.sceneShift = 0.0f;
    render_scene();
  }
  const HRESULT hr = g.rt->EndDraw();
  if (hr == D2DERR_RECREATE_TARGET) {
    discard_device();
    return hr;
  }
  if (FAILED(hr)) return hr;
  if (!g.firstFrame) {
    g.firstFrame = true;
    // Spike A gate metric: wWinMain entry to the first presented frame.
    // Logged after EndDraw so the measurement itself never delays paint.
    if (g.hwnd && g.entryTick > 0.0) {
      const double ms = now_ms() - g.entryTick;
      log_line(format(L"ui: first frame presented %.1f ms after entry", ms));
    }
    // Decode branding images only now, after the first frame is on screen, so
    // a large hero/logo never delays startup. The fade-in runs next frames.
    if (!g.brandingLoaded) {
      g.brandingLoaded = true;
      const bool has_images = !g.theme.logo_data.empty() || !g.theme.hero_data.empty();
      if (has_images && g.rt) {
        load_branding_images();
        g.brandingAlpha = g.reduced ? 1.0f : 0.0f;
        if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
      } else {
        g.brandingAlpha = 1.0f;
      }
    }
  }
  return hr;
}

// ---------------------------------------------------------------------------
// Offscreen snapshot (`--snapshot <file.bmp>`)
// ---------------------------------------------------------------------------

bool write_bmp_file(const std::wstring& path, const uint8_t* bgra, UINT width, UINT height) {
  const UINT stride = (width * 3u + 3u) & ~3u;
  BITMAPFILEHEADER file{};
  file.bfType = 0x4D42;  // "BM"
  file.bfOffBits = sizeof(BITMAPFILEHEADER) + sizeof(BITMAPINFOHEADER);
  file.bfSize = file.bfOffBits + stride * height;
  BITMAPINFOHEADER info{};
  info.biSize = sizeof(BITMAPINFOHEADER);
  info.biWidth = static_cast<LONG>(width);
  info.biHeight = static_cast<LONG>(height);  // bottom-up rows
  info.biPlanes = 1;
  info.biBitCount = 24;
  info.biCompression = BI_RGB;
  info.biSizeImage = stride * height;

  HANDLE h = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS,
                         FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) return false;
  bool ok = false;
  DWORD wrote = 0;
  if (WriteFile(h, &file, sizeof(file), &wrote, nullptr) && wrote == sizeof(file) &&
      WriteFile(h, &info, sizeof(info), &wrote, nullptr) && wrote == sizeof(info)) {
    ok = true;
    std::vector<uint8_t> row(stride, 0);
    for (UINT y = height; y-- > 0;) {
      const uint8_t* src = bgra + static_cast<size_t>(y) * width * 4;
      for (UINT x = 0; x < width; ++x) {
        row[x * 3 + 0] = src[x * 4 + 0];
        row[x * 3 + 1] = src[x * 4 + 1];
        row[x * 3 + 2] = src[x * 4 + 2];
      }
      if (!WriteFile(h, row.data(), stride, &wrote, nullptr) || wrote != stride) {
        ok = false;
        break;
      }
    }
  }
  CloseHandle(h);
  return ok;
}

// Renders one frame of the current scene into a memory DIB (no window is
// created or shown) and writes it as a 24-bpp BMP. At the default 96 DPI a
// DIP is one pixel.
int render_snapshot(const std::wstring& out_path) {
  const UINT width = g.cfg.snapshot_width > 0 ? static_cast<UINT>(g.cfg.snapshot_width)
                                              : static_cast<UINT>(g.theme.window_width);
  const UINT height = g.cfg.snapshot_height > 0 ? static_cast<UINT>(g.cfg.snapshot_height)
                                                : static_cast<UINT>(g.theme.window_height);
  if (width == 0 || height == 0) return 3;
  const int dpi = g.cfg.snapshot_dpi > 0 ? g.cfg.snapshot_dpi : 96;
  const UINT pixel_width = static_cast<UINT>(MulDiv(static_cast<int>(width), dpi, 96));
  const UINT pixel_height = static_cast<UINT>(MulDiv(static_cast<int>(height), dpi, 96));
  if (pixel_width == 0 || pixel_height == 0) return 3;
  g.dpi = static_cast<UINT>(dpi);
  g.renderDpi = static_cast<UINT>(dpi);
  g.snapshotMode = true;
  g.active = false;  // opaque fallback background; no DWM backdrop offscreen
  g.sceneT = 1.0f;   // no entrance animation in a single frame
  g.brandingAlpha = 1.0f;
  if (g.cfg.snapshot_stage > 0) {
    g.busy = true;
    g.stage = g.cfg.snapshot_stage;
    g.fraction = static_cast<float>(g.cfg.snapshot_percent) / 100.0f;
    g.shown = overall_fraction(g.stage, g.fraction);
    g.cancelling = g.cfg.snapshot_cancelling;
    g.progressFile = g.cfg.snapshot_file;
    g.progressFileFraction = std::clamp(g.cfg.snapshot_percent / 100.0f, 0.0f, 1.0f);
  }
  // Snapshots represent the steady state of the scene they show, so Finish
  // and Failure expose their done/failed runtime actions.
  if (g.scene == kSceneFinish) {
    g.done = true;
    g.stage = 3;
    g.fraction = 1.0f;
    g.shown = 1.0f;
  } else if (g.scene == kSceneFailure) {
    g.failed = true;
  }

  HDC screen = GetDC(nullptr);
  if (!screen) return 3;
  HDC mem = CreateCompatibleDC(screen);
  if (!mem) {
    ReleaseDC(nullptr, screen);
    return 3;
  }
  BITMAPINFO bmi{};
  bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
  bmi.bmiHeader.biWidth = static_cast<LONG>(pixel_width);
  bmi.bmiHeader.biHeight = -static_cast<LONG>(pixel_height);  // top-down DIB
  bmi.bmiHeader.biPlanes = 1;
  bmi.bmiHeader.biBitCount = 32;
  bmi.bmiHeader.biCompression = BI_RGB;
  void* bits = nullptr;
  HBITMAP dib = CreateDIBSection(mem, &bmi, DIB_RGB_COLORS, &bits, nullptr, 0);
  if (!dib || !bits) {
    if (dib) DeleteObject(dib);
    DeleteDC(mem);
    ReleaseDC(nullptr, screen);
    return 3;
  }
  HGDIOBJ old = SelectObject(mem, dib);

  const D2D1_RENDER_TARGET_PROPERTIES props = D2D1::RenderTargetProperties(
      D2D1_RENDER_TARGET_TYPE_SOFTWARE,
      D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
  ComPtr<ID2D1DCRenderTarget> dc_rt;
  HRESULT hr = g.d2d->CreateDCRenderTarget(&props, dc_rt.GetAddressOf());
  if (SUCCEEDED(hr)) {
    RECT bounds{0, 0, static_cast<LONG>(pixel_width), static_cast<LONG>(pixel_height)};
    hr = dc_rt->BindDC(mem, &bounds);
  }
  if (SUCCEEDED(hr)) {
    dc_rt->SetDpi(static_cast<float>(dpi), static_cast<float>(dpi));
    dc_rt->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    dc_rt->SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    g.rt = dc_rt;
    hr = create_device();
  }
  bool wrote = false;
  if (SUCCEEDED(hr)) {
    // A snapshot shows the steady state, so decode branding synchronously
    // instead of deferring it like the live window does.
    load_branding_images();
    g.brandingLoaded = true;
    g.brandingAlpha = 1.0f;
    hr = render();
    if (SUCCEEDED(hr)) {
      wrote = write_bmp_file(out_path, static_cast<const uint8_t*>(bits), pixel_width, pixel_height);
      if (wrote) {
        log_line(L"ui: snapshot rendered " + std::to_wstring(width) + L"x" +
                 std::to_wstring(height) + L" DIP at " + std::to_wstring(dpi) + L" DPI (" +
                 std::to_wstring(pixel_width) + L"x" + std::to_wstring(pixel_height) + L" px)");
      } else {
        log_line(L"ui: snapshot write failed");
      }
    }
  }
  discard_device();
  SelectObject(mem, old);
  DeleteObject(dib);
  DeleteDC(mem);
  ReleaseDC(nullptr, screen);
  return (SUCCEEDED(hr) && wrote) ? 0 : 3;
}

// ---------------------------------------------------------------------------
// Preflight, existing-install state and runtime actions
// ---------------------------------------------------------------------------

void refresh_preflight() {
  if (g.uninstall || g.cfg.install.sandbox || g.cfg.install.devPreview) {
    g.preflightError.clear();
    return;
  }
  InstallOptions opts = g.cfg.install;
  opts.installDirOverride = g.installDir;
  g.preflightError = preflight_install(g.plan, g.archive, opts);
}

void detect_existing_install() {
  g.hasExistingInstall = false;
  g.existingVersion.clear();
  g.existingInstallDir.clear();
  if (g.uninstall || g.cfg.install.sandbox || g.cfg.install.devPreview) return;
  std::wstring version;
  std::wstring location;
  if (!read_arp_install(g.plan, g.cfg.install, version, location)) return;
  g.hasExistingInstall = true;
  g.existingVersion = version;
  g.existingInstallDir = location;
  while (location.size() > 3 && (location.back() == L'\\' || location.back() == L'/')) {
    location.pop_back();
  }
  if (!g.customDir && !location.empty()) {
    g.installDir = location;
    g.customDir = true;
  }
  log_line(format(L"ui: existing install detected version=`%s` location=`%s`",
                  version.c_str(), location.c_str()));
}

bool copy_to_clipboard(const std::wstring& text) {
  if (!OpenClipboard(g.hwnd)) return false;
  EmptyClipboard();
  const size_t bytes = (text.size() + 1) * sizeof(wchar_t);
  HGLOBAL mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
  bool ok = false;
  if (mem) {
    void* dst = GlobalLock(mem);
    if (dst) {
      std::memcpy(dst, text.c_str(), bytes);
      GlobalUnlock(mem);
      if (SetClipboardData(CF_UNICODETEXT, mem)) {
        ok = true;
      } else {
        GlobalFree(mem);
      }
    } else {
      GlobalFree(mem);
    }
  }
  CloseClipboard();
  return ok;
}

void open_install_folder() {
  if (g.installDir.empty()) return;
  const HINSTANCE rc = ShellExecuteW(nullptr, L"open", g.installDir.c_str(), nullptr, nullptr,
                                     SW_SHOWNORMAL);
  if (reinterpret_cast<INT_PTR>(rc) <= 32) {
    g.statusText = L"Could not open the install folder.";
    g.statusUntil = now_ms() + 3000.0;
  }
}

void copy_error_details() {
  std::wstring details = utf8_to_wide(g.plan.meta.name);
  if (!g.plan.meta.version.empty()) details += L" " + utf8_to_wide(g.plan.meta.version);
  details += L"\n";
  if (!g.installDir.empty()) details += L"Install folder: " + g.installDir + L"\n";
  if (!g.failureText.empty()) details += L"Details: " + g.failureText + L"\n";
  if (!g.cfg.install.logPath.empty()) details += L"Log: " + g.cfg.install.logPath + L"\n";
  if (!g.cfg.uninstall_options.logPath.empty()) {
    details += L"Log: " + g.cfg.uninstall_options.logPath + L"\n";
  }
  const bool ok = copy_to_clipboard(details);
  std::wstring message = lookup_key("failure.copied");
  if (message.empty()) message = ok ? L"Error details copied" : L"Could not copy error details";
  g.statusText = message;
  g.statusUntil = now_ms() + 2600.0;
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}

// ---------------------------------------------------------------------------
// Flow control
// ---------------------------------------------------------------------------

void go_scene(uint16_t id) {
  if (id != g.scene) {
    g.sceneT = g.reduced ? 1.0f : 0.0f;
    if (id == kSceneLicense) {
      g.licenseScroll = 0.0f;
      g.licenseDragging = false;
    }
  }
  if (id == kSceneOptions && !g.uninstall) refresh_preflight();
  g.scene = id;
  g.hits.clear();
  g.hover = -1;
  g.hoverIndex = -1;
  g.hoverT = 0.0f;
  g.pressIndex = -1;
  g.pressT = 0.0f;
  g.focusIndex = -1;
  g.sceneShift = 0.0f;
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}

uint16_t first_scene() { return g.plan.scenes.empty() ? 0 : g.plan.scenes.front().id; }

uint16_t scene_or(uint16_t id, uint16_t fallback) {
  return g.plan.scene(id) ? id : fallback;
}

uint16_t progress_scene() { return scene_or(kSceneProgress, first_scene()); }
uint16_t finish_scene() { return scene_or(kSceneFinish, first_scene()); }
uint16_t failure_scene() { return scene_or(kSceneFailure, first_scene()); }
uint16_t welcome_scene() { return scene_or(kSceneWelcome, first_scene()); }
uint16_t options_scene() { return scene_or(kSceneOptions, welcome_scene()); }

uint16_t next_scene() {
  if (g.uninstall) return 0;
  for (size_t i = 0; i < g.plan.scenes.size(); ++i) {
    if (g.plan.scenes[i].id == g.scene && i + 1 < g.plan.scenes.size()) {
      return g.plan.scenes[i + 1].id;
    }
  }
  return options_scene();
}

std::wstring parent_dir(const std::wstring& path) {
  const size_t pos = path.find_last_of(L"\\/");
  if (pos == std::wstring::npos) return std::wstring();
  return path.substr(0, pos);
}

std::wstring path_leaf(const std::wstring& path) {
  const size_t end = path.find_last_not_of(L"\\/");
  if (end == std::wstring::npos) return std::wstring();
  const size_t pos = path.find_last_of(L"\\/", end);
  const size_t start = pos == std::wstring::npos ? 0 : pos + 1;
  return path.substr(start, end - start + 1);
}

bool browse_for_folder() {
  if (g.cfg.install.sandbox || g.cfg.install.devPreview) return false;
  ComPtr<IFileOpenDialog> dialog;
  if (FAILED(CoCreateInstance(CLSID_FileOpenDialog, nullptr, CLSCTX_INPROC_SERVER,
                              IID_PPV_ARGS(dialog.GetAddressOf())))) {
    return false;
  }
  DWORD options = 0;
  if (SUCCEEDED(dialog->GetOptions(&options))) {
    dialog->SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST |
                       FOS_NOCHANGEDIR);
  }
  std::wstring title = lookup_key(keys::kOptionsBrowseTitle);
  if (title.empty()) title = L"Select install location";
  dialog->SetTitle(title.c_str());
  // Start at the current target, or its nearest existing ancestor.
  std::wstring probe = g.installDir;
  while (probe.size() > 3) {
    ComPtr<IShellItem> folder;
    if (SUCCEEDED(SHCreateItemFromParsingName(probe.c_str(), nullptr,
                                              IID_PPV_ARGS(folder.GetAddressOf())))) {
      dialog->SetFolder(folder.Get());
      break;
    }
    probe = parent_dir(probe);
  }
  if (FAILED(dialog->Show(g.hwnd))) return false;
  ComPtr<IShellItem> result;
  if (FAILED(dialog->GetResult(result.GetAddressOf()))) return false;
  PWSTR path = nullptr;
  if (FAILED(result->GetDisplayName(SIGDN_FILESYSPATH, &path)) || !path) return false;
  std::wstring chosen(path);
  CoTaskMemFree(path);
  while (chosen.size() > 3 && (chosen.back() == L'\\' || chosen.back() == L'/')) chosen.pop_back();
  if (chosen.empty()) return false;
  // Picking `D:\Apps` must not dump loose files straight into `D:\Apps`.
  // Install into `<chosen>\<app folder>` unless the chosen folder already is
  // the app folder (same leaf name, case-insensitive).
  if (!g.installFolderName.empty() &&
      _wcsicmp(path_leaf(chosen).c_str(), g.installFolderName.c_str()) != 0) {
    if (chosen.back() != L'\\' && chosen.back() != L'/') chosen += L'\\';
    chosen += g.installFolderName;
  }
  g.installDir = chosen;
  g.customDir = true;
  refresh_preflight();
  return true;
}

std::wstring expand_install_dir_token(const std::wstring& text, const std::wstring& install_dir) {
  const std::wstring token = L"${INSTALLDIR}";
  std::wstring out;
  out.reserve(text.size());
  size_t i = 0;
  while (i < text.size()) {
    if (text.compare(i, token.size(), token) == 0) {
      out += install_dir;
      i += token.size();
      continue;
    }
    out.push_back(text[i++]);
  }
  return out;
}

// Returns false only when the app was asked to launch and starting it failed;
// callers keep the Finish window open with a status hint in that case.
bool launch_after_install() {
  if (g.uninstall || !g.done || g.failed) return true;
  if (g.cfg.install.noLaunch || g.cfg.install.sandbox || g.cfg.install.devPreview) return true;
  bool ok = true;
  if (!g.launchPath.empty() && launch_checked()) {
    const std::wstring dir = parent_dir(g.launchPath);
    const HINSTANCE rc = ShellExecuteW(nullptr, L"open", g.launchPath.c_str(), nullptr,
                                       dir.empty() ? nullptr : dir.c_str(), SW_SHOWNORMAL);
    if (reinterpret_cast<INT_PTR>(rc) <= 32) {
      g.statusText = L"Could not start the app. Use Open folder to launch it yourself.";
      g.statusUntil = now_ms() + 4000.0;
      if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
      ok = false;
    }
  }
  if (!g.runOnFinish.empty()) {
    bool allow = true;
    if (g.runOnFinishPrompt) {
      allow = MessageBoxW(g.hwnd, L"This setup can run an extra step now. Allow it?",
                          L"After install", MB_YESNO | MB_ICONQUESTION) == IDYES;
    }
    if (allow) {
      for (const auto& item : g.runOnFinish) {
        std::wstring exe = expand_install_dir_token(item.first, g.installDir);
        std::wstring args = expand_install_dir_token(item.second, g.installDir);
        std::wstring cmd = exe;
        if (cmd.find(L' ') != std::wstring::npos && cmd.front() != L'"') {
          cmd = L"\"" + cmd + L"\"";
        }
        if (!args.empty()) cmd += L" " + args;
        log_line(L"ui: run after install: " + cmd);
        STARTUPINFOW si{};
        si.cb = sizeof(si);
        PROCESS_INFORMATION pi{};
        std::vector<wchar_t> mutable_cmd(cmd.begin(), cmd.end());
        mutable_cmd.push_back(L'\0');
        if (!CreateProcessW(nullptr, mutable_cmd.data(), nullptr, nullptr, FALSE, 0, nullptr,
                            nullptr, &si, &pi)) {
          g.statusText = L"An extra step could not start. Check the install log.";
          g.statusUntil = now_ms() + 4000.0;
          if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
          ok = false;
          continue;
        }
        WaitForSingleObject(pi.hProcess, INFINITE);
        DWORD code = 0;
        GetExitCodeProcess(pi.hProcess, &code);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
        if (code != 0) {
          g.statusText = L"An extra step returned an error. Check the install log.";
          g.statusUntil = now_ms() + 4000.0;
          if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
          ok = false;
        }
      }
    }
  }
  return ok;
}

void start_install() {
  if (g.busy) return;
  refresh_preflight();
  if (!g.preflightError.empty()) {
    log_line(L"ui: preflight blocked install: " + g.preflightError);
    if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
    return;
  }
  g.busy = true;
  g.done = false;
  g.failed = false;
  g.cancelled = false;
  g.cancelling = false;
  g.closeWhenDone = false;
  g.cancelFlag = false;
  g.stage = 1;
  g.fraction = 0.0f;
  g.shown = 0.0f;
  g.velocity = 0.0f;
  g.progressFrom = 0.0f;
  g.progressTo = 0.0f;
  g.progressT = 1.0f;
  g.failureText.clear();
  g.progressFile.clear();
  g.progressFileFraction = 0.0f;
  g.exitCode = 1603;
  g.busyStart = now_ms();
  go_scene(progress_scene());

  InstallOptions opts = g.cfg.install;
  opts.silent = false;
  const auto option_checks = g.checks;
  opts.option_enabled = [option_checks](uint32_t id) {
    auto it = option_checks.find(id);
    return it == option_checks.end() || it->second;
  };
  // Folders chosen in the UI override the manifest's default (ignored by the
  // runtime in sandbox / dev-preview modes, where the target is fixed).
  if (g.customDir && !g.installDir.empty()) opts.installDirOverride = g.installDir;
  g.worker = std::thread([opts]() {
    Progress p;
    p.fn = [](int stage, float fraction) {
      PostMessageW(g.hwnd, kMsgProgress, static_cast<WPARAM>(stage),
                   static_cast<LPARAM>(std::lround(fraction * 10000.0f)));
    };
    p.bytes = [](float fraction) {
      PostMessageW(g.hwnd, kMsgProgress, 2,
                   static_cast<LPARAM>(std::lround(fraction * 10000.0f)));
    };
    p.file = [](const std::wstring& path, float fraction) {
      auto* msg = new ProgressFileMsg{path, fraction};
      if (!PostMessageW(g.hwnd, kMsgProgressFile, 0, reinterpret_cast<LPARAM>(msg))) delete msg;
    };
    p.cancelled = []() { return g.cancelFlag.load(); };
    auto* result = new InstallResult(run_install(g.plan, g.archive, opts, p));
    PostMessageW(g.hwnd, kMsgDone, 1, reinterpret_cast<LPARAM>(result));
  });
}

void start_uninstall() {
  if (g.busy) return;
  g.busy = true;
  g.done = false;
  g.failed = false;
  g.closeWhenDone = false;
  g.cancelling = false;
  g.stage = 1;
  g.fraction = 0.0f;
  g.shown = 0.0f;
  g.velocity = 0.0f;
  g.progressFrom = 0.0f;
  g.progressTo = 0.0f;
  g.progressT = 1.0f;
  g.failureText.clear();
  g.exitCode = 1603;
  g.busyStart = now_ms();
  go_scene(progress_scene());

  UninstallOptions opts = g.cfg.uninstall_options;
  opts.silent = false;
  if (opts.selfPath.empty()) opts.selfPath = exe_path();
  g.worker = std::thread([opts]() {
    Progress p;
    p.fn = [](int stage, float fraction) {
      PostMessageW(g.hwnd, kMsgProgress, static_cast<WPARAM>(stage),
                   static_cast<LPARAM>(std::lround(fraction * 10000.0f)));
    };
    p.cancelled = []() { return g.cancelFlag.load(); };
    auto* result = new UninstallResult(
        run_uninstall(opts, g.data, g.cfg.data_path, g.cfg.install_dir, p));
    PostMessageW(g.hwnd, kMsgDone, 2, reinterpret_cast<LPARAM>(result));
  });
}

void finish_install(const InstallResult& r) {
  g.busy = false;
  if (r.ok) {
    g.installDir = r.installDir;
    g.launchPath = r.launchPath;
    g.runOnFinish = r.runOnFinish;
    g.runOnFinishPrompt = r.runOnFinishPrompt;
    g.rebootRecommended = r.rebootRecommended;
    if (r.rebootRecommended) {
      g.statusText = L"A prerequisite requested a restart. Restart your PC before using the app.";
      g.statusUntil = now_ms() + 8000.0;
    }
    g.stage = 3;
    g.fraction = 1.0f;
    g.shown = 1.0f;
    g.done = true;
    g.exitCode = 0;
    if (g.closeWhenDone) {
      DestroyWindow(g.hwnd);
      return;
    }
    go_scene(finish_scene());
    return;
  }
  g.failed = true;
  g.cancelled = r.cancelled;
  g.failureText = r.message;
  g.exitCode = r.cancelled ? 1602 : 1603;
  if (r.cancelled || g.closeWhenDone) {
    DestroyWindow(g.hwnd);
    return;
  }
  go_scene(failure_scene());
}

void finish_uninstall(const UninstallResult& r) {
  g.busy = false;
  if (r.ok) {
    g.done = true;
    g.stage = 3;
    g.fraction = 1.0f;
    g.shown = 1.0f;
    g.exitCode = 0;
    if (g.closeWhenDone) {
      DestroyWindow(g.hwnd);
      return;
    }
    go_scene(finish_scene());
    return;
  }
  g.failed = true;
  g.cancelled = r.cancelled;
  g.failureText = r.message;
  g.exitCode = r.cancelled ? 1602 : 1603;
  if (r.cancelled || g.closeWhenDone) {
    DestroyWindow(g.hwnd);
    return;
  }
  go_scene(failure_scene());
}

void request_close() {
  if (!g.busy) {
    DestroyWindow(g.hwnd);
    return;
  }
  // Ask the worker to stop; it rolls back (install) or stops removing entries
  // (uninstall) and only then posts kMsgDone. The window stays up showing the
  // cancelling state until the rollback has actually finished.
  g.closeWhenDone = true;
  g.cancelling = true;
  g.cancelFlag = true;
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}

bool browse_for_folder();

void on_action(uint16_t action) {
  switch (action) {
    case kActionBrowse:
      if (browse_for_folder() && g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
      break;
    case kActionNext:
      // "Continue" never commits to an install; it only advances the story.
      if (!g.uninstall && g.scene == kSceneLicense && !g.plan.meta.license_text.empty() &&
          !license_accepted()) {
        g.statusText = optional_label(keys::kLicenseRequired, L"Please accept the license terms to continue.");
        g.statusUntil = now_ms() + 3000.0;
        if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
        break;
      }
      if (g.uninstall) start_uninstall();
      else go_scene(next_scene());
      break;
    case kActionInstall:
      if (g.busy) return;
      if (g.uninstall) {
        start_uninstall();
      } else if (g.scene == welcome_scene() && g.plan.scene(kSceneOptions)) {
        go_scene(kSceneOptions);
      } else {
        start_install();
      }
      break;
    case kActionBack:
      go_scene(welcome_scene());
      break;
    case kActionCancel:
      if (g.busy) {
        request_close();
      } else {
        DestroyWindow(g.hwnd);
      }
      break;
    case kActionClose:
      if (launch_after_install()) DestroyWindow(g.hwnd);
      break;
    case 1003:
      open_install_folder();
      break;
    case 1004:
      copy_error_details();
      break;
    case 1006:
      ExitWindowsEx(EWX_REBOOT | EWX_FORCEIFHUNG, 0);
      DestroyWindow(g.hwnd);
      break;
    case 1008: {
      const std::wstring url = utf8_to_wide(g.plan.meta.update_manifest);
      const HINSTANCE rc = ShellExecuteW(nullptr, L"open", url.c_str(), nullptr, nullptr, SW_SHOWNORMAL);
      if (!rc || reinterpret_cast<INT_PTR>(rc) <= 32) {
        g.statusText = L"Could not open the update page.";
        g.statusUntil = now_ms() + 3000.0;
        if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
      }
      break;
    }
    case 1005: {
      const std::wstring path = log_path();
      const HINSTANCE rc = path.empty() ? nullptr
                                        : ShellExecuteW(nullptr, L"open", path.c_str(), nullptr,
                                                        nullptr, SW_SHOWNORMAL);
      if (!rc || reinterpret_cast<INT_PTR>(rc) <= 32) {
        g.statusText = L"Could not open the log file.";
        g.statusUntil = now_ms() + 3000.0;
        if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
      }
      break;
    }
    case kActionRetry:
      g.failureText.clear();
      g.failed = false;
      go_scene(g.uninstall ? scene_or(kSceneUninstall, welcome_scene()) : options_scene());
      break;
    default:
      break;
  }
}

void toggle_check(uint32_t id) {
  auto it = g.checks.find(id);
  if (it == g.checks.end()) {
    g.checks.emplace(id, true);
  } else {
    it->second = !it->second;
  }
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}

void update_animation() {
  const double now = now_ms();
  double dt = (now - g.lastTick) / 1000.0;
  g.lastTick = now;
  if (dt <= 0.0 || dt > 0.1) dt = 0.016;
  const float dt_ms = static_cast<float>(dt) * 1000.0f;

  const float enter_ms = g.theme.enter_ms > 0 ? static_cast<float>(g.theme.enter_ms) : 160.0f;
  if (g.sceneT < 1.0f) {
    g.sceneT = std::min(1.0f, g.sceneT + dt_ms / enter_ms);
  }
  if (g.reduced) g.sceneT = 1.0f;

  // Smoothed hover fade and press feedback driven by motion.hover_ms/press_ms.
  if (g.reduced) {
    g.hoverT = g.hover >= 0 ? 1.0f : 0.0f;
    g.pressT = 0.0f;
  } else {
    const float hover_ms = std::max(1.0f, static_cast<float>(g.theme.hover_ms));
    const float hover_target = g.hover >= 0 ? 1.0f : 0.0f;
    if (g.hoverT < hover_target) g.hoverT = std::min(hover_target, g.hoverT + dt_ms / hover_ms);
    else if (g.hoverT > hover_target) g.hoverT = std::max(hover_target, g.hoverT - dt_ms / hover_ms);
    if (g.pressIndex >= 0 && g.pressT > 0.0f) {
      const float press_ms = std::max(1.0f, static_cast<float>(g.theme.press_ms));
      g.pressT = std::max(0.0f, g.pressT - dt_ms / press_ms);
    }
  }

  // Branding images decode after the first frame and fade in over ~280 ms.
  if (g.brandingAlpha < 1.0f) {
    if (g.reduced) g.brandingAlpha = 1.0f;
    else g.brandingAlpha = std::min(1.0f, g.brandingAlpha + dt_ms / 280.0f);
  }

  float target = g.shown;
  if (g.busy) {
    target = overall_fraction(g.stage, g.fraction);
  } else if (g.done) {
    target = 1.0f;
  }
  if (g.reduced) {
    g.shown = target;
    g.velocity = 0.0f;
    g.progressFrom = target;
    g.progressTo = target;
    g.progressT = 1.0f;
    return;
  }
  if (g.theme.progress_curve == 1) {
    // Damped spring (the default, and the historical progress model).
    g.progressT = 1.0f;
    g.progressTo = target;
    const float stiffness = g.theme.spring_stiffness > 1.0f ? g.theme.spring_stiffness : 160.0f;
    const float damping = g.theme.spring_damping > 0.0f ? g.theme.spring_damping : 26.0f;
    const float acceleration = (target - g.shown) * stiffness - g.velocity * damping;
    g.velocity += acceleration * static_cast<float>(dt);
    g.shown += g.velocity * static_cast<float>(dt);
    if (std::fabs(target - g.shown) < 0.0005f && std::fabs(g.velocity) < 0.0005f) {
      g.shown = target;
      g.velocity = 0.0f;
    }
    return;
  }
  // Time-based progress easing (ease-out / ease-in / ease-in-out / linear).
  g.velocity = 0.0f;
  if (std::fabs(target - g.progressTo) > 0.00001f) {
    const bool fresh = g.progressT >= 1.0f || std::fabs(target - g.progressTo) > 0.25f ||
                       target < g.progressTo;
    if (fresh) {
      g.progressFrom = g.shown;
      g.progressT = 0.0f;
    }
    g.progressTo = target;
  }
  if (g.progressT < 1.0f) {
    const float progress_ms = std::max(1.0f, static_cast<float>(g.theme.progress_ms));
    g.progressT = std::min(1.0f, g.progressT + dt_ms / progress_ms);
    const float e = std::clamp(curve_ease(g.theme.progress_curve, g.progressT), 0.0f, 1.0f);
    g.shown = g.progressFrom + (g.progressTo - g.progressFrom) * e;
    if (g.progressT >= 1.0f) g.shown = g.progressTo;
  } else {
    g.shown = target;
  }
}

// ---------------------------------------------------------------------------
// Window procedure
// ---------------------------------------------------------------------------

int hit_at(float x, float y) {
  for (int i = static_cast<int>(g.hits.size()) - 1; i >= 0; --i) {
    const D2D1_RECT_F& r = g.hits[static_cast<size_t>(i)].rect;
    if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) return i;
  }
  return -1;
}

void activate_target(const HitTarget& target) {
  if (target.action == 1000) {
    request_close();
  } else if (target.action == 1001) {
    ShowWindow(g.hwnd, SW_MINIMIZE);
  } else if (target.action == 1007) {
    if (target.check_id > 0) select_locale(static_cast<size_t>(target.check_id - 1));
  } else if (target.action != kActionNone) {
    on_action(target.action);
  } else if (target.check_id != 0) {
    toggle_check(target.check_id);
  }
}

bool in_license_box(float x, float y) {
  const D2D1_RECT_F& b = g.licenseBox;
  return b.right > b.left && x >= b.left && x <= b.right && y >= b.top && y <= b.bottom;
}

void scroll_license(float delta) {
  g.licenseScroll = std::clamp(g.licenseScroll + delta, 0.0f, g.licenseMaxScroll);
  if (g.hwnd) InvalidateRect(g.hwnd, nullptr, FALSE);
}


// ---------------------------------------------------------------------------
// Accessibility baseline (MSAA / IAccessible)
// ---------------------------------------------------------------------------
// Interactive targets are custom-drawn, so the window exposes them as simple
// MSAA children (buttons, checkboxes, the location field's Browse button, the
// caption buttons and the busy progress bar) with names, roles, states,
// default actions and screen bounds. Screen readers such as Narrator can
// enumerate, focus and press them; WM_GETOBJECT hands out this object.

constexpr UINT kMsgA11yActivate = WM_APP + 10;
constexpr UINT kMsgA11yFocus = WM_APP + 11;

bool a11y_hit_for_child(long id, size_t& index) {
  if (id <= 0) return false;
  long seen = 0;
  for (size_t i = 0; i < g.hits.size(); ++i) {
    if (g.hits[i].action == 1002) continue;  // tooltip anchor, not a control
    if (++seen == id) {
      index = i;
      return true;
    }
  }
  return false;
}

long a11y_child_count() {
  long n = 0;
  for (const HitTarget& hit : g.hits) {
    if (hit.action != 1002) ++n;
  }
  if (g.busy && g.scene == kSceneProgress) ++n;
  return n;
}

bool a11y_progress_child(long id) {
  return id > 0 && g.busy && g.scene == kSceneProgress && id == a11y_child_count();
}

bool a11y_check_checked(uint32_t id) {
  auto it = g.checks.find(id);
  if (it == g.checks.end()) return id == string_id("options.launch");
  return it->second;
}

class XwiAccessible final : public IAccessible {
 public:
  XwiAccessible() = default;

  HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** ppv) override {
    if (!ppv) return E_POINTER;
    if (riid == IID_IUnknown || riid == IID_IDispatch || riid == IID_IAccessible) {
      *ppv = static_cast<IAccessible*>(this);
      AddRef();
      return S_OK;
    }
    *ppv = nullptr;
    return E_NOINTERFACE;
  }
  ULONG STDMETHODCALLTYPE AddRef() override {
    return static_cast<ULONG>(InterlockedIncrement(&ref_));
  }
  ULONG STDMETHODCALLTYPE Release() override {
    const LONG n = InterlockedDecrement(&ref_);
    if (n == 0) delete this;
    return static_cast<ULONG>(n);
  }

  // IDispatch (IAccessible is dual; clients use the vtable directly).
  HRESULT STDMETHODCALLTYPE GetTypeInfoCount(UINT* count) override {
    if (count) *count = 0;
    return S_OK;
  }
  HRESULT STDMETHODCALLTYPE GetTypeInfo(UINT, LCID, ITypeInfo** info) override {
    if (info) *info = nullptr;
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE GetIDsOfNames(REFIID, LPOLESTR*, UINT, LCID, DISPID*) override {
    return E_NOTIMPL;
  }
  HRESULT STDMETHODCALLTYPE Invoke(DISPID, REFIID, LCID, WORD, DISPPARAMS*, VARIANT*, EXCEPINFO*,
                                   UINT*) override {
    return E_NOTIMPL;
  }

  HRESULT STDMETHODCALLTYPE get_accParent(IDispatch** ppdispParent) override {
    if (!ppdispParent) return E_INVALIDARG;
    *ppdispParent = nullptr;
    if (!g.hwnd) return S_FALSE;
    IAccessible* parent = nullptr;
    if (SUCCEEDED(AccessibleObjectFromWindow(g.hwnd, OBJID_WINDOW, IID_IAccessible,
                                             reinterpret_cast<void**>(&parent))) &&
        parent) {
      *ppdispParent = static_cast<IDispatch*>(parent);
      return S_OK;
    }
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE get_accChildCount(long* pcountChildren) override {
    if (!pcountChildren) return E_INVALIDARG;
    *pcountChildren = a11y_child_count();
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE get_accChild(VARIANT, IDispatch** ppdispChild) override {
    if (ppdispChild) *ppdispChild = nullptr;
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE get_accName(VARIANT varChild, BSTR* pszName) override {
    if (!pszName) return E_INVALIDARG;
    *pszName = nullptr;
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    std::wstring name;
    if (varChild.lVal == CHILDID_SELF) {
      wchar_t title[256]{};
      if (g.hwnd) GetWindowTextW(g.hwnd, title, 256);
      name = title;
    } else if (a11y_progress_child(varChild.lVal)) {
      name = stage_text(g.stage);
    } else {
      size_t index = 0;
      if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
      name = g.hits[index].name;
      if (name.empty()) name = L"Button";
    }
    *pszName = SysAllocStringLen(name.c_str(), static_cast<UINT>(name.size()));
    return *pszName ? S_OK : E_OUTOFMEMORY;
  }

  HRESULT STDMETHODCALLTYPE get_accValue(VARIANT varChild, BSTR* pszValue) override {
    if (!pszValue) return E_INVALIDARG;
    *pszValue = nullptr;
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    if (a11y_progress_child(varChild.lVal)) {
      const std::wstring text = format_percent(L"{0}%", static_cast<int>(std::lround(
                                                       std::clamp(g.shown, 0.0f, 1.0f) * 100.0f)));
      *pszValue = SysAllocStringLen(text.c_str(), static_cast<UINT>(text.size()));
      return *pszValue ? S_OK : E_OUTOFMEMORY;
    }
    if (varChild.lVal > CHILDID_SELF) {
      size_t index = 0;
      if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
      if (g.hits[index].check_id != 0) {
        const std::wstring text =
            a11y_check_checked(g.hits[index].check_id) ? L"Checked" : L"Not checked";
        *pszValue = SysAllocStringLen(text.c_str(), static_cast<UINT>(text.size()));
        return *pszValue ? S_OK : E_OUTOFMEMORY;
      }
    }
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE get_accDescription(VARIANT varChild, BSTR* pszDescription) override {
    if (!pszDescription) return E_INVALIDARG;
    *pszDescription = nullptr;
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    if (varChild.lVal != CHILDID_SELF) return S_FALSE;
    std::wstring text = g.failureText.empty() ? g.preflightError : g.failureText;
    if (text.empty()) text = g.statusText;
    if (text.empty() && g.scene == kSceneLicense && !g.plan.meta.license_text.empty()) {
      text = utf8_to_wide(g.plan.meta.license_text);
      if (text.size() > 600) text.resize(600);
    }
    if (text.empty()) return S_FALSE;
    *pszDescription = SysAllocStringLen(text.c_str(), static_cast<UINT>(text.size()));
    return *pszDescription ? S_OK : E_OUTOFMEMORY;
  }

  HRESULT STDMETHODCALLTYPE get_accRole(VARIANT varChild, VARIANT* pvarRole) override {
    if (!pvarRole) return E_INVALIDARG;
    VariantInit(pvarRole);
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    pvarRole->vt = VT_I4;
    if (varChild.lVal == CHILDID_SELF) {
      pvarRole->lVal = ROLE_SYSTEM_DIALOG;
      return S_OK;
    }
    if (a11y_progress_child(varChild.lVal)) {
      pvarRole->lVal = ROLE_SYSTEM_PROGRESSBAR;
      return S_OK;
    }
    size_t index = 0;
    if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
    pvarRole->lVal = g.hits[index].check_id != 0 ? ROLE_SYSTEM_CHECKBUTTON : ROLE_SYSTEM_PUSHBUTTON;
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE get_accState(VARIANT varChild, VARIANT* pvarState) override {
    if (!pvarState) return E_INVALIDARG;
    VariantInit(pvarState);
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    pvarState->vt = VT_I4;
    pvarState->lVal = 0;
    if (varChild.lVal == CHILDID_SELF) {
      pvarState->lVal = STATE_SYSTEM_FOCUSABLE;
      return S_OK;
    }
    if (a11y_progress_child(varChild.lVal)) return S_OK;
    size_t index = 0;
    if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
    long state = STATE_SYSTEM_FOCUSABLE;
    if (g.focusIndex == static_cast<int>(index)) state |= STATE_SYSTEM_FOCUSED | STATE_SYSTEM_SELECTED;
    const uint32_t check_id = g.hits[index].check_id;
    if (check_id != 0 && a11y_check_checked(check_id)) state |= STATE_SYSTEM_CHECKED;
    pvarState->lVal = state;
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE get_accHelp(VARIANT, BSTR* pszHelp) override {
    if (pszHelp) *pszHelp = nullptr;
    return S_FALSE;
  }
  HRESULT STDMETHODCALLTYPE get_accHelpTopic(BSTR* pszHelpFile, VARIANT, long* pidTopic) override {
    if (pszHelpFile) *pszHelpFile = nullptr;
    if (pidTopic) *pidTopic = 0;
    return S_FALSE;
  }
  HRESULT STDMETHODCALLTYPE get_accKeyboardShortcut(VARIANT, BSTR* pszKeyboardShortcut) override {
    if (pszKeyboardShortcut) *pszKeyboardShortcut = nullptr;
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE get_accFocus(VARIANT* pvarChild) override {
    if (!pvarChild) return E_INVALIDARG;
    VariantInit(pvarChild);
    pvarChild->vt = VT_I4;
    pvarChild->lVal = CHILDID_SELF;
    if (g.focusIndex >= 0) {
      long seen = 0;
      for (size_t i = 0; i < g.hits.size(); ++i) {
        if (g.hits[i].action == 1002) continue;
        ++seen;
        if (static_cast<int>(i) == g.focusIndex) {
          pvarChild->lVal = seen;
          break;
        }
      }
    }
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE get_accSelection(VARIANT* pvarSelectedChildren) override {
    if (!pvarSelectedChildren) return E_INVALIDARG;
    VariantInit(pvarSelectedChildren);
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE get_accDefaultAction(VARIANT varChild, BSTR* pszDefaultAction) override {
    if (!pszDefaultAction) return E_INVALIDARG;
    *pszDefaultAction = nullptr;
    if (varChild.vt != VT_I4) return E_INVALIDARG;
    size_t index = 0;
    if (varChild.lVal <= CHILDID_SELF || a11y_progress_child(varChild.lVal) ||
        !a11y_hit_for_child(varChild.lVal, index)) {
      return S_FALSE;
    }
    const wchar_t* action = L"Press";
    *pszDefaultAction = SysAllocString(action);
    return *pszDefaultAction ? S_OK : E_OUTOFMEMORY;
  }

  HRESULT STDMETHODCALLTYPE accSelect(long flagsSelect, VARIANT varChild) override {
    if (varChild.vt != VT_I4 || varChild.lVal <= CHILDID_SELF) return E_INVALIDARG;
    size_t index = 0;
    if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
    if ((flagsSelect & (SELFLAG_TAKEFOCUS | SELFLAG_TAKESELECTION | SELFLAG_EXTENDSELECTION |
                        SELFLAG_ADDSELECTION | SELFLAG_REMOVESELECTION)) == 0) {
      return E_INVALIDARG;
    }
    if (!g.hwnd) return E_FAIL;
    PostMessageW(g.hwnd, kMsgA11yFocus, 0, static_cast<LPARAM>(index));
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE accLocation(long* pxLeft, long* pyTop, long* pcxWidth,
                                        long* pcyHeight, VARIANT varChild) override {
    if (!pxLeft || !pyTop || !pcxWidth || !pcyHeight) return E_INVALIDARG;
    *pxLeft = *pyTop = *pcxWidth = *pcyHeight = 0;
    if (varChild.vt != VT_I4 || !g.hwnd) return E_INVALIDARG;
    RECT rect{};
    if (varChild.lVal == CHILDID_SELF) {
      if (!GetWindowRect(g.hwnd, &rect)) return E_FAIL;
    } else if (a11y_progress_child(varChild.lVal)) {
      RECT client{};
      GetClientRect(g.hwnd, &client);
      POINT origin{0, 0};
      ClientToScreen(g.hwnd, &origin);
      const LONG w = client.right;
      const LONG h = client.bottom;
      rect = {origin.x + w / 4, origin.y + h / 3, origin.x + (3 * w) / 4,
              origin.y + h / 3 + h / 4};
    } else {
      size_t index = 0;
      if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
      const D2D1_RECT_F& r = g.hits[index].rect;
      POINT origin{0, 0};
      ClientToScreen(g.hwnd, &origin);
      const float scale = static_cast<float>(g.renderDpi) / 96.0f;
      rect = {origin.x + std::lround(r.left * scale), origin.y + std::lround(r.top * scale),
              origin.x + std::lround(r.right * scale), origin.y + std::lround(r.bottom * scale)};
    }
    *pxLeft = rect.left;
    *pyTop = rect.top;
    *pcxWidth = rect.right - rect.left;
    *pcyHeight = rect.bottom - rect.top;
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE accNavigate(long navDir, VARIANT varStart,
                                        VARIANT* pvarEndUpAt) override {
    if (!pvarEndUpAt) return E_INVALIDARG;
    VariantInit(pvarEndUpAt);
    pvarEndUpAt->vt = VT_I4;
    pvarEndUpAt->lVal = 0;
    const long count = a11y_child_count();
    if (varStart.vt == VT_EMPTY || (varStart.vt == VT_I4 && varStart.lVal == CHILDID_SELF)) {
      if (navDir == NAVDIR_FIRSTCHILD && count > 0) {
        pvarEndUpAt->lVal = 1;
        return S_OK;
      }
      if (navDir == NAVDIR_LASTCHILD && count > 0) {
        pvarEndUpAt->lVal = count;
        return S_OK;
      }
      return S_FALSE;
    }
    if (varStart.vt != VT_I4 || varStart.lVal <= 0) return E_INVALIDARG;
    if (navDir == NAVDIR_NEXT && varStart.lVal < count) {
      pvarEndUpAt->lVal = varStart.lVal + 1;
      return S_OK;
    }
    if (navDir == NAVDIR_PREVIOUS && varStart.lVal > 1) {
      pvarEndUpAt->lVal = varStart.lVal - 1;
      return S_OK;
    }
    return S_FALSE;
  }

  HRESULT STDMETHODCALLTYPE accHitTest(long xLeft, long yTop, VARIANT* pvarChild) override {
    if (!pvarChild) return E_INVALIDARG;
    VariantInit(pvarChild);
    pvarChild->vt = VT_I4;
    pvarChild->lVal = CHILDID_SELF;
    if (!g.hwnd) return E_INVALIDARG;
    POINT pt{xLeft, yTop};
    if (!ScreenToClient(g.hwnd, &pt)) return E_FAIL;
    const float scale = static_cast<float>(g.renderDpi) / 96.0f;
    const float x = static_cast<float>(pt.x) / scale;
    const float y = static_cast<float>(pt.y) / scale;
    const int hit = hit_at(x, y);
    if (hit >= 0 && hit < static_cast<int>(g.hits.size()) &&
        g.hits[static_cast<size_t>(hit)].action != 1002) {
      long child = 0;
      for (int i = 0; i <= hit; ++i) {
        if (g.hits[static_cast<size_t>(i)].action != 1002) ++child;
      }
      pvarChild->lVal = child;
    }
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE accDoDefaultAction(VARIANT varChild) override {
    if (varChild.vt != VT_I4 || varChild.lVal <= CHILDID_SELF) return E_INVALIDARG;
    if (a11y_progress_child(varChild.lVal)) return DISP_E_MEMBERNOTFOUND;
    size_t index = 0;
    if (!a11y_hit_for_child(varChild.lVal, index)) return E_INVALIDARG;
    if (!g.hwnd) return E_FAIL;
    PostMessageW(g.hwnd, kMsgA11yActivate, 0, static_cast<LPARAM>(index));
    return S_OK;
  }

  HRESULT STDMETHODCALLTYPE put_accName(VARIANT, BSTR) override { return E_NOTIMPL; }
  HRESULT STDMETHODCALLTYPE put_accValue(VARIANT, BSTR) override { return E_NOTIMPL; }

 private:
  LONG ref_ = 1;
};

std::wstring a11y_probe_dump() {
  XwiAccessible accessible;
  accessible.AddRef();
  long count = 0;
  accessible.get_accChildCount(&count);
  std::wstring out = L"locale=" + utf8_to_wide(g.locale.locale_id) + L"\n";
  for (long i = 1; i <= count; ++i) {
    VARIANT child;
    VariantInit(&child);
    child.vt = VT_I4;
    child.lVal = i;
    BSTR name = nullptr;
    BSTR action = nullptr;
    BSTR value = nullptr;
    VARIANT role;
    VARIANT state;
    VariantInit(&role);
    VariantInit(&state);
    accessible.get_accName(child, &name);
    accessible.get_accRole(child, &role);
    accessible.get_accState(child, &state);
    accessible.get_accDefaultAction(child, &action);
    accessible.get_accValue(child, &value);
    long left = 0, top = 0, width = 0, height = 0;
    accessible.accLocation(&left, &top, &width, &height, child);
    out += name ? std::wstring(name, SysStringLen(name)) : L"";
    out += L"|role=" + std::to_wstring(role.vt == VT_I4 ? role.lVal : 0);
    out += L"|state=" + std::to_wstring(state.vt == VT_I4 ? state.lVal : 0);
    out += L"|action=" + std::wstring(action ? action : L"");
    if (value) {
      out += L"|value=";
      out += std::wstring(value, SysStringLen(value));
    }
    out += L"|bounds=" + std::to_wstring(width) + L"x" + std::to_wstring(height);
    out += L"\n";
    if (name) SysFreeString(name);
    if (action) SysFreeString(action);
    if (value) SysFreeString(value);
  }
  accessible.Release();
  return out;
}

bool write_utf8_text(const std::wstring& path, const std::wstring& text) {
  HANDLE h = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS,
                         FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) return false;
  const std::string data = wide_to_utf8(text);
  DWORD written = 0;
  const bool ok = WriteFile(h, data.data(), static_cast<DWORD>(data.size()), &written, nullptr) != 0;
  CloseHandle(h);
  return ok;
}

LRESULT CALLBACK wnd_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
  switch (message) {
    case WM_CREATE:
      g.hwnd = window;
      g.dpi = GetDpiForWindow(window);
      if (g.dpi == 0) g.dpi = 96;
      apply_dwm();
      g.lastTick = now_ms();
      SetTimer(window, 1, 16, nullptr);
      return 0;

    case WM_TIMER:
      update_animation();
      render();
      return 0;

    case WM_PAINT: {
      PAINTSTRUCT paint{};
      BeginPaint(window, &paint);
      render();
      EndPaint(window, &paint);
      return 0;
    }

    case WM_ERASEBKGND:
      return 1;

    case WM_SIZE:
      if (wparam != SIZE_MINIMIZED) {
        const UINT width = LOWORD(lparam);
        const UINT height = HIWORD(lparam);
        if (g.renderDpi > 0) {
          g.width = width * 96.0f / static_cast<float>(g.renderDpi);
          g.height = height * 96.0f / static_cast<float>(g.renderDpi);
        }
        if (g.hwnd_rt) g.hwnd_rt->Resize(D2D1::SizeU(width, height));
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;

    case WM_DPICHANGED: {
      g.dpi = HIWORD(wparam);
      const RECT* suggested = reinterpret_cast<const RECT*>(lparam);
      HMONITOR monitor = MonitorFromRect(suggested, MONITOR_DEFAULTTONEAREST);
      MONITORINFO info{};
      info.cbSize = sizeof(info);
      RECT work{};
      if (GetMonitorInfoW(monitor, &info)) work = info.rcWork;
      else work = *suggested;
      UINT px_w = 0;
      UINT px_h = 0;
      g.renderDpi = fit_window_metrics(g.dpi, monitor, g.theme.window_width, g.theme.window_height,
                                       px_w, px_h);
      const LONG cx = (work.left + work.right) / 2;
      const LONG cy = (work.top + work.bottom) / 2;
      SetWindowPos(window, nullptr, cx - static_cast<LONG>(px_w) / 2,
                   cy - static_cast<LONG>(px_h) / 2, static_cast<int>(px_w), static_cast<int>(px_h),
                   SWP_NOZORDER | SWP_NOACTIVATE);
      if (g.rt) g.rt->SetDpi(static_cast<float>(g.renderDpi), static_cast<float>(g.renderDpi));
      InvalidateRect(window, nullptr, FALSE);
      return 0;
    }

    case WM_ACTIVATE: {
      const bool was_active = g.active;
      g.active = LOWORD(wparam) != WA_INACTIVE;
      apply_dwm();
      // Background/panel alpha depends on whether Mica is attached, so the
      // brushes must be rebuilt when activation flips.
      if (g.active != was_active) discard_device();
      InvalidateRect(window, nullptr, FALSE);
      return 0;
    }

    case WM_SETTINGCHANGE:
    case WM_THEMECHANGED:
      read_system_state();
      apply_dwm();
      discard_device();
      InvalidateRect(window, nullptr, FALSE);
      return 0;

    case WM_DWMCOMPOSITIONCHANGED:
      apply_dwm();
      InvalidateRect(window, nullptr, FALSE);
      return 0;

    case WM_NCCALCSIZE:
      if (wparam == TRUE) return 0;
      break;

    case WM_NCACTIVATE:
      return TRUE;

    case WM_NCPAINT:
      return 0;

    case WM_NCLBUTTONDBLCLK:
      return 0;

    case WM_SYSCOMMAND:
      if ((wparam & 0xFFF0) == SC_MAXIMIZE || (wparam & 0xFFF0) == SC_RESTORE) return 0;
      break;

    case WM_NCHITTEST: {
      POINT point{static_cast<short>(LOWORD(lparam)), static_cast<short>(HIWORD(lparam))};
      ScreenToClient(window, &point);
      const float scale = static_cast<float>(g.renderDpi) / 96.0f;
      const float x = point.x / scale;
      const float y = point.y / scale;
      if (y < kCaptionHeight) {
        if (x >= g.width - kCaptionButtonWidth * 2.0f) return HTCLIENT;
        return HTCAPTION;
      }
      return HTCLIENT;
    }

    case WM_GETOBJECT: {
      if (static_cast<LONG>(lparam) == OBJID_CLIENT) {
        auto* acc = new XwiAccessible();
        const LRESULT result = LresultFromObject(IID_IAccessible, wparam, acc);
        acc->Release();
        return result;
      }
      break;
    }

    case kMsgA11yActivate: {
      const size_t index = static_cast<size_t>(lparam);
      if (index < g.hits.size()) activate_target(g.hits[index]);
      return 0;
    }

    case kMsgA11yFocus: {
      const size_t index = static_cast<size_t>(lparam);
      if (index < g.hits.size()) {
        g.focusIndex = static_cast<int>(index);
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;
    }

    case WM_MOUSEWHEEL: {
      if (g.scene == kSceneLicense && g.licenseMaxScroll > 0.5f) {
        POINT pt{static_cast<short>(GET_X_LPARAM(lparam)), static_cast<short>(GET_Y_LPARAM(lparam))};
        ScreenToClient(window, &pt);
        const float scale = static_cast<float>(g.renderDpi) / 96.0f;
        if (in_license_box(pt.x / scale, pt.y / scale)) {
          scroll_license(-GET_WHEEL_DELTA_WPARAM(wparam) / static_cast<float>(WHEEL_DELTA) * 48.0f);
          return 0;
        }
      }
      break;
    }

    case WM_MOUSEMOVE: {
      const float scale = static_cast<float>(g.renderDpi) / 96.0f;
      const float x = GET_X_LPARAM(lparam) / scale;
      const float y = GET_Y_LPARAM(lparam) / scale;
      if (g.licenseDragging && g.scene == kSceneLicense) {
        scroll_license(g.licenseDragY - y);
        g.licenseDragY = y;
        return 0;
      }
      const int hit = hit_at(x, y);
      if (hit != g.hover) {
        g.hover = hit;
        g.hoverT = 0.0f;
        g.hoverIndex = hit;
        InvalidateRect(window, nullptr, FALSE);
      }
      TRACKMOUSEEVENT track{};
      track.cbSize = sizeof(track);
      track.dwFlags = TME_LEAVE;
      track.hwndTrack = window;
      TrackMouseEvent(&track);
      return 0;
    }

    case WM_MOUSELEAVE:
      if (g.hover != -1) {
        g.hover = -1;
        g.hoverIndex = -1;
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;

    case WM_LBUTTONDOWN: {
      const float scale = static_cast<float>(g.renderDpi) / 96.0f;
      const float x = GET_X_LPARAM(lparam) / scale;
      const float y = GET_Y_LPARAM(lparam) / scale;
      const int hit = hit_at(x, y);
      if (g.scene == kSceneLicense && hit < 0 && in_license_box(x, y)) {
        g.licenseDragging = true;
        g.licenseDragY = y;
        return 0;
      }
      g.pressIndex = hit;
      g.pressT = hit >= 0 ? 1.0f : 0.0f;
      if (hit >= 0) g.focusIndex = hit;
      InvalidateRect(window, nullptr, FALSE);
      return 0;
    }

    case WM_LBUTTONUP: {
      if (g.licenseDragging) {
        g.licenseDragging = false;
        return 0;
      }
      const float scale = static_cast<float>(g.renderDpi) / 96.0f;
      const float x = GET_X_LPARAM(lparam) / scale;
      const float y = GET_Y_LPARAM(lparam) / scale;
      const int hit = hit_at(x, y);
      g.pressIndex = -1;
      g.pressT = 0.0f;
      if (hit >= 0) {
        const HitTarget target = g.hits[static_cast<size_t>(hit)];
        activate_target(target);
      }
      InvalidateRect(window, nullptr, FALSE);
      return 0;
    }

    case WM_KEYDOWN:
      if (wparam == VK_ESCAPE) {
        request_close();
        return 0;
      }
      if (wparam == VK_TAB && !g.hits.empty()) {
        const int n = static_cast<int>(g.hits.size());
        const int dir = (GetKeyState(VK_SHIFT) & 0x8000) ? -1 : 1;
        for (int step = 1; step <= n; ++step) {
          const int idx = ((g.focusIndex + dir * step) % n + n) % n;
          if (g.hits[static_cast<size_t>(idx)].action == 1002) continue;  // tooltip anchor
          g.focusIndex = idx;
          break;
        }
        InvalidateRect(window, nullptr, FALSE);
        return 0;
      }
      if ((wparam == VK_RETURN || wparam == VK_SPACE) && g.focusIndex >= 0 &&
          g.focusIndex < static_cast<int>(g.hits.size())) {
        const HitTarget target = g.hits[static_cast<size_t>(g.focusIndex)];
        if (target.action != 1002) {
          activate_target(target);
          InvalidateRect(window, nullptr, FALSE);
          return 0;
        }
      }
      if (g.scene == kSceneLicense && g.licenseMaxScroll > 0.5f) {
        if (wparam == VK_PRIOR) {
          scroll_license(-96.0f);
          return 0;
        }
        if (wparam == VK_NEXT) {
          scroll_license(96.0f);
          return 0;
        }
        if (wparam == VK_UP) {
          scroll_license(-32.0f);
          return 0;
        }
        if (wparam == VK_DOWN) {
          scroll_license(32.0f);
          return 0;
        }
      }
      break;

    case kMsgProgressFile: {
      auto* msg = reinterpret_cast<ProgressFileMsg*>(lparam);
      if (msg) {
        g.progressFile = msg->path;
        g.progressFileFraction = msg->fraction;
        delete msg;
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;
    }

    case kMsgProgress:
      g.stage = static_cast<int>(wparam);
      g.fraction = static_cast<float>(static_cast<int>(lparam)) / 10000.0f;
      if (g.reduced) {
        g.shown = overall_fraction(g.stage, g.fraction);
        g.progressFrom = g.shown;
        g.progressTo = g.shown;
        g.progressT = 1.0f;
      }
      InvalidateRect(window, nullptr, FALSE);
      return 0;

    case kMsgDone: {
      const bool install = wparam == 1;
      if (g.worker.joinable()) g.worker.join();
      if (install) {
        auto* result = reinterpret_cast<InstallResult*>(lparam);
        if (result) {
          finish_install(*result);
          delete result;
        }
      } else {
        auto* result = reinterpret_cast<UninstallResult*>(lparam);
        if (result) {
          finish_uninstall(*result);
          delete result;
        }
      }
      return 0;
    }

    case WM_CLOSE:
      request_close();
      return 0;

    case WM_DESTROY:
      KillTimer(window, 1);
      g.cancelFlag = true;
      if (g.worker.joinable()) g.worker.join();
      g.hwnd = nullptr;
      PostQuitMessage(static_cast<int>(g.exitCode));
      return 0;

    default:
      break;
  }
  return DefWindowProcW(window, message, wparam, lparam);
}

std::wstring display_install_dir() {
  if (g.cfg.install.devPreview) {
    std::wstring root = g.cfg.install.payloadRoot;
    while (root.size() > 3 && (root.back() == L'\\' || root.back() == L'/')) root.pop_back();
    return root + L"\\.xwi-dev-install";
  }
  if (g.cfg.install.sandbox) {
    std::wstring root = g.cfg.install.sandboxRoot;
    while (root.size() > 3 && (root.back() == L'\\' || root.back() == L'/')) root.pop_back();
    return root + L"\\install";
  }
  if (!g.cfg.install.installDirOverride.empty()) return g.cfg.install.installDirOverride;
  bool missing = false;
  std::wstring dir = expand_vars(utf8_to_wide(g.plan.meta.install_dir), &missing);
  return dir;
}

}  // namespace

// ---------------------------------------------------------------------------
// Built-in uninstaller plan
// ---------------------------------------------------------------------------

Plan build_uninstall_plan(const UninstallData& data, bool incomplete, std::wstring& error) {
  error.clear();
  Plan plan;
  plan.meta.name = data.display_name;
  plan.meta.app_id = data.display_name;
  plan.meta.version = data.version;
  plan.meta.publisher = data.publisher;
  plan.meta.scope = data.scope;
  plan.meta.install_dir = data.install_location;
  plan.meta.launch = data.launch;
  plan.meta.icon_resource_id = 1;
  plan.theme = Theme::from_tokens(data.theme_tokens);

  LocaleTable locale;
  locale.locale_id = "en-US";
  locale.rtl = data.rtl;
  locale.strings = data.strings;
  const auto ensure = [&](const char* key, const char* fallback) {
    const uint32_t id = string_id(key);
    if (!locale.lookup(id)) locale.strings.emplace_back(id, fallback);
  };
  const std::wstring name = utf8_to_wide(data.display_name);
  const std::string name8 = wide_to_utf8(name.empty() ? L"the application" : name);
  ensure("uninstall.title", ("Uninstall " + name8).c_str());
  ensure("uninstall.body", ("This removes " + name8 + " and its shortcuts and Apps & Features entry. Files you created elsewhere are left alone.").c_str());
  ensure("uninstall.confirm", "Uninstall");
  ensure("uninstall.incomplete",
         "The previous installation did not finish. Pending changes will be rolled back.");
  ensure("uninstall.progress", ("Removing " + name8).c_str());
  ensure("uninstall.done.title", (name8 + " was uninstalled").c_str());
  ensure("uninstall.done.body", ("Removed " + name8 + ", its shortcuts and its Apps & Features entry. Your personal files were left alone.").c_str());
  ensure("uninstall.cancel_hint", "This can take a moment.");
  ensure(keys::kProgressStagePreparing, "Preparing");
  ensure(keys::kProgressStageExtracting, "Removing files");
  ensure(keys::kProgressStageFinishing, "Finishing up");
  ensure(keys::kProgressStageRollingBack, "Rolling back");
  ensure(keys::kProgressPercent, "{0}%");
  ensure("failure.title", "Uninstall failed");
  ensure("failure.body", "Some items could not be removed. Close this window and try again.");
  ensure("failure.retry", "Try again");
  ensure("failure.close", "Close");
  // LocaleTable lookups binary-search; keep the fallback-appended table sorted.
  std::sort(locale.strings.begin(), locale.strings.end(),
            [](const auto& a, const auto& b) { return a.first < b.first; });
  plan.locales.push_back(std::move(locale));

  const auto text = [](const char* key) {
    Element e;
    e.kind = kElemText;
    e.has_text = true;
    e.text_id = string_id(key);
    return e;
  };
  const auto bound = [](uint16_t kind, uint32_t bind) {
    Element e;
    e.kind = kind;
    e.bind = bind;
    return e;
  };
  const auto button = [](const char* key, uint16_t action) {
    Element e;
    e.kind = kElemButton;
    e.has_text = true;
    e.text_id = string_id(key);
    e.action = action;
    return e;
  };

  Scene confirm;
  confirm.id = kSceneUninstall;
  confirm.layout = kLayoutSplit;
  confirm.elements.push_back(text("uninstall.title"));
  confirm.elements.push_back(text(incomplete ? "uninstall.incomplete" : "uninstall.body"));
  confirm.elements.push_back(button("uninstall.confirm", kActionInstall));
  confirm.elements.push_back(button("failure.close", kActionCancel));

  Scene progress;
  progress.id = kSceneProgress;
  progress.layout = kLayoutSplit;
  progress.elements.push_back(text("uninstall.progress"));
  progress.elements.push_back(bound(kElemProgress, kBindProgress));
  progress.elements.push_back(bound(kElemText, kBindStage));
  progress.elements.push_back(bound(kElemText, kBindPercent));

  Scene done;
  done.id = kSceneFinish;
  done.layout = kLayoutCentered;
  done.elements.push_back(text("uninstall.done.title"));
  done.elements.push_back(text("uninstall.done.body"));
  done.elements.push_back(button("failure.close", kActionClose));

  Scene failure;
  failure.id = kSceneFailure;
  failure.layout = kLayoutCentered;
  failure.elements.push_back(text("failure.title"));
  failure.elements.push_back(bound(kElemText, kBindFailure));
  failure.elements.push_back(text("failure.body"));
  failure.elements.push_back(button("failure.retry", kActionRetry));
  failure.elements.push_back(button("failure.close", kActionClose));

  plan.scenes.push_back(std::move(confirm));
  plan.scenes.push_back(std::move(progress));
  plan.scenes.push_back(std::move(done));
  plan.scenes.push_back(std::move(failure));
  return plan;
}

// ---------------------------------------------------------------------------
// Entry
// ---------------------------------------------------------------------------

void ui_mark_entry() {
  if (g.entryTick == 0.0) g.entryTick = now_ms();
}

int run_ui(HINSTANCE instance, const UiConfig& config) {
  if (!config.plan) return 1603;
  g.cfg = config;
  g.instance = instance;
  g.plan = *config.plan;
  g.archive = config.archive;
  g.uninstall = config.uninstall;
  g.theme = g.plan.theme;
  if (config.uninstall && config.uninstall_data) {
    g.data = *config.uninstall_data;
    g.incomplete = !g.data.committed;
  }
  size_t initial_locale = 0;
  if (!config.snapshot_locale.empty()) {
    const std::string forced = lower_ascii(config.snapshot_locale);
    for (size_t i = 0; i < g.plan.locales.size(); ++i) {
      if (lower_ascii(g.plan.locales[i].locale_id) == forced) {
        initial_locale = i;
        break;
      }
    }
  } else if (g.plan.locales.size() > 1) {
    // Match the Windows UI language when the plan ships a matching locale.
    wchar_t ui_name[LOCALE_NAME_MAX_LENGTH]{};
    if (GetUserDefaultLocaleName(ui_name, LOCALE_NAME_MAX_LENGTH) > 0) {
      const std::string ui = lower_ascii(wide_to_utf8(ui_name));
      const std::string primary = ui.substr(0, ui.find('-'));
      for (size_t i = 0; i < g.plan.locales.size(); ++i) {
        if (lower_ascii(g.plan.locales[i].locale_id) == ui) {
          initial_locale = i;
          break;
        }
      }
      if (initial_locale == 0) {
        for (size_t i = 0; i < g.plan.locales.size(); ++i) {
          const std::string loc = lower_ascii(g.plan.locales[i].locale_id);
          if (loc.rfind(primary + "-", 0) == 0 || loc == primary) {
            initial_locale = i;
            break;
          }
        }
      }
    }
  }
  g.locale_index = initial_locale;
  if (!g.plan.locales.empty()) {
    g.locale = g.plan.locales[initial_locale];
  } else {
    g.locale.locale_id = "en-US";
  }
  for (const Op& op : g.plan.ops) {
    if (op.code == kOpShortcut && op.option_id != 0) {
      g.checks[op.option_id] = (op.flags & kOpFlagOptionDefaultOn) != 0;
    }
  }
  g.snapshotMode = !config.snapshot_path.empty();
  g.installDir = display_install_dir();
  g.installFolderName = path_leaf(g.installDir);
  g.exitCode = 0;

  if (!SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)) {
    SetProcessDPIAware();
  }
  CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  if (FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, __uuidof(ID2D1Factory), nullptr,
                               reinterpret_cast<void**>(g.d2d.GetAddressOf())))) {
    CoUninitialize();
    return 1603;
  }
  const D2D1_STROKE_STYLE_PROPERTIES stroke_props = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND);
  if (FAILED(g.d2d->CreateStrokeStyle(stroke_props, nullptr, 0, g.ringStroke.GetAddressOf()))) {
    CoUninitialize();
    return 1603;
  }
  if (FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                 reinterpret_cast<IUnknown**>(g.dw.GetAddressOf())))) {
    CoUninitialize();
    return 1603;
  }

  read_system_state();
  if (!g.uninstall) {
    if (!g.snapshotMode) detect_existing_install();
    refresh_preflight();
  }
  if (FAILED(create_formats())) {
    CoUninitialize();
    return 1603;
  }
  if (g.entryTick > 0.0) log_line(format(L"ui: formats ready at %.1f ms", now_ms() - g.entryTick));

  if (config.initial_screen != 0) {
    g.scene = static_cast<uint16_t>(config.initial_screen);
  } else if (g.uninstall) {
    g.scene = scene_or(kSceneUninstall, scene_or(kSceneFailure, first_scene()));
  } else {
    g.scene = scene_or(kSceneWelcome, scene_or(kSceneOptions, first_scene()));
  }

  if (!config.snapshot_path.empty()) {
    const int status = render_snapshot(config.snapshot_path);
    CoUninitialize();
    return status;
  }

  WNDCLASSEXW window_class{};
  window_class.cbSize = sizeof(window_class);
  window_class.style = CS_HREDRAW | CS_VREDRAW;
  window_class.lpfnWndProc = wnd_proc;
  window_class.hInstance = instance;
  window_class.hCursor = LoadCursorW(nullptr, IDC_ARROW);
  HICON icon = LoadIconW(instance, MAKEINTRESOURCEW(1));
  if (!icon) icon = LoadIconW(nullptr, IDI_APPLICATION);
  window_class.hIcon = icon;
  window_class.hIconSm = icon;
  window_class.lpszClassName = L"XwiRuntimeWindow";
  if (!RegisterClassExW(&window_class)) {
    CoUninitialize();
    return 1603;
  }

  std::wstring title;
  if (g.uninstall) {
    title = utf8_to_wide(g.data.window_title);
    if (title.empty()) title = L"Uninstall " + utf8_to_wide(g.plan.meta.name);
  } else {
    title = utf8_to_wide(g.plan.meta.name);
    if (!title.empty()) title += L" Setup";
    if (title.empty()) title = L"Setup";
  }

  // Place and scale on the monitor under the pointer (multi-monitor setups
  // treat each display's own DPI and work area independently).
  POINT cursor{};
  GetCursorPos(&cursor);
  const HMONITOR start_monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
  g.dpi = GetDpiForSystem();
  if (start_monitor) {
    using GetDpiForMonitorFn = HRESULT(WINAPI*)(HMONITOR, int, UINT*, UINT*);
    HMODULE shcore = GetModuleHandleW(L"shcore.dll");
    if (shcore) {
      auto fn = reinterpret_cast<GetDpiForMonitorFn>(GetProcAddress(shcore, "GetDpiForMonitor"));
      UINT dpi_x = 0, dpi_y = 0;
      if (fn && SUCCEEDED(fn(start_monitor, 0, &dpi_x, &dpi_y)) && dpi_x > 0) g.dpi = dpi_x;
    }
  }
  if (g.dpi == 0) g.dpi = 96;
  UINT width = 0;
  UINT height = 0;
  g.renderDpi = fit_window_metrics(g.dpi, start_monitor,
                                   g.theme.window_width, g.theme.window_height, width, height);
  RECT work_area{};
  MONITORINFO monitor_info{};
  monitor_info.cbSize = sizeof(monitor_info);
  if (!start_monitor || !GetMonitorInfoW(start_monitor, &monitor_info)) {
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &work_area, 0);
  } else {
    work_area = monitor_info.rcWork;
  }
  const int x = work_area.left + ((work_area.right - work_area.left) - static_cast<int>(width)) / 2;
  const int y = work_area.top + ((work_area.bottom - work_area.top) - static_cast<int>(height)) / 2;

  g.hwnd = CreateWindowExW(WS_EX_APPWINDOW, window_class.lpszClassName, title.c_str(),
                           WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN, x, y,
                           static_cast<int>(width), static_cast<int>(height), nullptr, nullptr,
                           instance, nullptr);
  if (!g.hwnd) {
    CoUninitialize();
    return 1603;
  }

  if (HMENU menu = GetSystemMenu(g.hwnd, FALSE)) {
    DeleteMenu(menu, SC_MAXIMIZE, MF_BYCOMMAND);
    DeleteMenu(menu, SC_RESTORE, MF_BYCOMMAND);
    EnableMenuItem(menu, SC_MAXIMIZE, MF_BYCOMMAND | MF_GRAYED);
  }
  if (g.entryTick > 0.0) log_line(format(L"ui: window created at %.1f ms", now_ms() - g.entryTick));
  if (!config.a11y_probe.empty()) {
    // Accessibility test hook: render into the (still hidden) window so the
    // hit targets exist, then write the accessible children to the probe file.
    // Mirror the steady state of completion / failure scenes as snapshots do.
    if (g.scene == kSceneFinish) {
      g.done = true;
      g.stage = 3;
      g.fraction = 1.0f;
      g.shown = 1.0f;
    } else if (g.scene == kSceneFailure) {
      g.failed = true;
    }
    render();
    const std::wstring dump = a11y_probe_dump();
    const bool wrote = write_utf8_text(config.a11y_probe, dump);
    log_line(wrote ? L"ui: a11y probe written" : L"ui: a11y probe write failed");
    DestroyWindow(g.hwnd);
    discard_device();
    CoUninitialize();
    return wrote ? 0 : 3;
  }
  ShowWindow(g.hwnd, SW_SHOW);
  if (g.entryTick > 0.0) log_line(format(L"ui: shown at %.1f ms", now_ms() - g.entryTick));
  UpdateWindow(g.hwnd);
  if (g.entryTick > 0.0) log_line(format(L"ui: first update done at %.1f ms", now_ms() - g.entryTick));

  MSG message{};
  while (GetMessageW(&message, nullptr, 0, 0) > 0) {
    TranslateMessage(&message);
    DispatchMessageW(&message);
  }

  // Release D2D/WIC COM objects while COM is still initialized; the global
  // `g` destructor runs after CoUninitialize and would tear down WIC there.
  discard_device();

  if (g.uninstall && g.done) {
    schedule_self_delete(exe_path(), g.cfg.install_dir, g.cfg.uninstall_options.sandbox);
  }

  CoUninitialize();
  return static_cast<int>(g.exitCode);
}

}  // namespace xwi

