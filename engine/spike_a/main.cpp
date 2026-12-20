// xWI engine spike A
//
// Purpose: prove the window/chrome/motion foundation before the real engine is
// written. This is a measurement target, not the final renderer.
//
// What it exercises:
//   - frameless window with DWM rounded corners and Mica (Win11) / solid fallback
//   - custom caption buttons and drag area
//   - D2D + DirectWrite rendering with premultiplied alpha
//   - per-monitor DPI v2 and WM_DPICHANGED
//   - dark/light theme from the registry, system accent
//   - high contrast and reduced-motion respect
//   - inactive window state (Mica goes flat, tint becomes opaque)
//   - a spring-animated progress ring
//   - first-frame timing written to spike-a-result.json with --smoke
//
// Build:
//   cmake -S engine -B engine/build-win -G "Visual Studio 18 2026" -A x64
//   cmake --build engine/build-win --config Release --target spike_a
//
// Run:
//   engine\build-win\Release\spike_a.exe
//   engine\build-win\Release\spike_a.exe --smoke

#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif

#include <windows.h>
#include <dwmapi.h>
#include <d2d1.h>
#include <d2d1helper.h>
#include <dwrite.h>
#include <dxgi.h>
#include <shellapi.h>
#include <winternl.h>
#include <wrl/client.h>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cwchar>
#include <string>

using Microsoft::WRL::ComPtr;

namespace {

constexpr float kPi = 3.14159265358979323846f;
constexpr float kWindowWidthDip = 960.0f;
constexpr float kWindowHeightDip = 600.0f;
constexpr float kCaptionHeightDip = 32.0f;
constexpr float kCaptionButtonWidthDip = 46.0f;

// DWM attribute values. Kept numeric so the spike compiles against older SDKs.
constexpr DWORD kDwmUseImmersiveDarkMode = 20;
constexpr DWORD kDwmWindowCornerPreference = 33;
constexpr DWORD kDwmSystemBackdropType = 38;
constexpr DWORD kDwmTransitionsForcedDisabled = 3;
constexpr int kCornerRound = 2;
constexpr int kBackdropNone = 1;
constexpr int kBackdropMica = 2;

struct Palette {
  D2D1_COLOR_F bg0{};
  D2D1_COLOR_F bg1{};
  D2D1_COLOR_F text{};
  D2D1_COLOR_F muted{};
  D2D1_COLOR_F accent{};
  D2D1_COLOR_F accent2{};
  D2D1_COLOR_F border{};
  D2D1_COLOR_F track{};
  D2D1_COLOR_F closeHover{};
};

HINSTANCE g_instance = nullptr;
HWND g_hwnd = nullptr;
UINT g_dpi = 96;
float g_widthDip = kWindowWidthDip;
float g_heightDip = kWindowHeightDip;

bool g_smoke = false;
int g_benchFrames = 0;
double g_benchTotalMs = 0.0;
double g_benchWorstMs = 0.0;
bool g_dark = true;
bool g_active = true;
bool g_highContrast = false;
bool g_reducedMotion = false;
bool g_micaSupported = false;
bool g_useMica = false;
bool g_noMica = false;
bool g_software = true;  // D2D software target (WARP) is the default; see README.
DWORD g_build = 0;
D2D1_COLOR_F g_systemAccent{};
int g_hover = 0;  // 0 none, 1 minimize, 3 close

double g_startMs = 0.0;
double g_firstFrameMs = -1.0;
double g_tFactory = 0.0;
double g_tFormats = 0.0;
double g_tWindow = 0.0;
double g_tState = 0.0;
double g_tDwm = 0.0;
double g_tDevice = 0.0;
double g_tTarget = 0.0;
double g_tBrushes = 0.0;
double g_tShow = 0.0;
double g_tUpdate = 0.0;
double g_tRenderBegin = 0.0;
double g_tRenderContent = 0.0;
double g_tBeginDrawDone = 0.0;
double g_tRenderEnd = 0.0;
double g_tEndDraw = 0.0;
bool g_firstFrame = false;
double g_lastTick = 0.0;
double g_nextToggle = 0.0;

double g_value = 0.0;
double g_velocity = 0.0;
double g_target = 0.86;

ComPtr<ID2D1Factory> g_d2d;
ComPtr<IDWriteFactory> g_dw;
ComPtr<ID2D1HwndRenderTarget> g_rt;
ComPtr<ID2D1LinearGradientBrush> g_bgBrush;
ComPtr<ID2D1LinearGradientBrush> g_bgInactiveBrush;
ComPtr<ID2D1SolidColorBrush> g_textBrush;
ComPtr<ID2D1SolidColorBrush> g_mutedBrush;
ComPtr<ID2D1SolidColorBrush> g_accentBrush;
ComPtr<ID2D1SolidColorBrush> g_borderBrush;
ComPtr<ID2D1SolidColorBrush> g_trackBrush;
ComPtr<ID2D1SolidColorBrush> g_closeBrush;
ComPtr<ID2D1SolidColorBrush> g_onAccentBrush;
ComPtr<ID2D1StrokeStyle> g_ringStroke;
ComPtr<IDWriteTextFormat> g_titleFmt;
ComPtr<IDWriteTextFormat> g_subFmt;
ComPtr<IDWriteTextFormat> g_headingFmt;
ComPtr<IDWriteTextFormat> g_bodyFmt;
ComPtr<IDWriteTextFormat> g_footerFmt;
ComPtr<IDWriteTextFormat> g_percentFmt;
ComPtr<IDWriteTextFormat> g_glyphFmt;
ComPtr<IDWriteTextFormat> g_logoFmt;
ComPtr<IDWriteTextFormat> g_statusFmt;
Palette g_pal;

double NowMs() {
  static LARGE_INTEGER frequency{};
  if (frequency.QuadPart == 0) QueryPerformanceFrequency(&frequency);
  LARGE_INTEGER now{};
  QueryPerformanceCounter(&now);
  return static_cast<double>(now.QuadPart) * 1000.0 / static_cast<double>(frequency.QuadPart);
}

D2D1_COLOR_F WithAlpha(D2D1_COLOR_F color, float alpha) {
  color.a = alpha;
  return color;
}

D2D1_COLOR_F SysColor(int index, float alpha = 1.0f) {
  const COLORREF color = GetSysColor(index);
  return D2D1::ColorF(GetRValue(color) / 255.0f, GetGValue(color) / 255.0f, GetBValue(color) / 255.0f, alpha);
}

void BuildPalette() {
  if (g_highContrast) {
    g_pal.bg0 = SysColor(COLOR_WINDOW);
    g_pal.bg1 = SysColor(COLOR_WINDOW);
    g_pal.text = SysColor(COLOR_WINDOWTEXT);
    g_pal.muted = SysColor(COLOR_WINDOWTEXT, 0.85f);
    g_pal.accent = SysColor(COLOR_HIGHLIGHT);
    g_pal.accent2 = SysColor(COLOR_HIGHLIGHT);
    g_pal.border = SysColor(COLOR_WINDOWTEXT, 0.65f);
    g_pal.track = SysColor(COLOR_WINDOWTEXT, 0.25f);
    g_pal.closeHover = SysColor(COLOR_HIGHLIGHT);
    return;
  }

  if (g_dark) {
    g_pal.bg0 = D2D1::ColorF(0.035f, 0.040f, 0.055f, 1.0f);
    g_pal.bg1 = D2D1::ColorF(0.085f, 0.060f, 0.150f, 1.0f);
    g_pal.text = D2D1::ColorF(0.930f, 0.940f, 0.970f, 1.0f);
    g_pal.muted = D2D1::ColorF(0.600f, 0.630f, 0.700f, 1.0f);
    g_pal.accent = g_systemAccent;
    g_pal.accent2 = D2D1::ColorF(0.200f, 0.750f, 0.950f, 1.0f);
    g_pal.border = D2D1::ColorF(1.0f, 1.0f, 1.0f, 0.10f);
    g_pal.track = D2D1::ColorF(1.0f, 1.0f, 1.0f, 0.10f);
    g_pal.closeHover = D2D1::ColorF(0.770f, 0.170f, 0.110f, 1.0f);
  } else {
    g_pal.bg0 = D2D1::ColorF(0.965f, 0.970f, 0.985f, 1.0f);
    g_pal.bg1 = D2D1::ColorF(0.900f, 0.920f, 0.980f, 1.0f);
    g_pal.text = D2D1::ColorF(0.090f, 0.100f, 0.130f, 1.0f);
    g_pal.muted = D2D1::ColorF(0.380f, 0.410f, 0.470f, 1.0f);
    g_pal.accent = g_systemAccent;
    g_pal.accent2 = D2D1::ColorF(0.100f, 0.550f, 0.850f, 1.0f);
    g_pal.border = D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.10f);
    g_pal.track = D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.08f);
    g_pal.closeHover = D2D1::ColorF(0.770f, 0.170f, 0.110f, 1.0f);
  }
}

void ReadSystemState() {
  using RtlGetVersionFn = LONG(WINAPI*)(PRTL_OSVERSIONINFOW);
  RTL_OSVERSIONINFOW version{};
  version.dwOSVersionInfoSize = sizeof(version);
  const auto rtlGetVersion = reinterpret_cast<RtlGetVersionFn>(
      GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "RtlGetVersion"));
  if (rtlGetVersion) rtlGetVersion(&version);
  g_build = version.dwBuildNumber;
  g_micaSupported = g_build >= 22000;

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
  g_dark = light == 0;

  HIGHCONTRASTW highContrast{};
  highContrast.cbSize = sizeof(highContrast);
  if (SystemParametersInfoW(SPI_GETHIGHCONTRAST, sizeof(highContrast), &highContrast, 0)) {
    g_highContrast = (highContrast.dwFlags & HCF_HIGHCONTRASTON) != 0;
  }

  BOOL animations = TRUE;
  if (SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &animations, 0)) {
    g_reducedMotion = animations == FALSE;
  }

  DWORD colorization = 0;
  BOOL opaque = FALSE;
  if (SUCCEEDED(DwmGetColorizationColor(&colorization, &opaque))) {
    float r = GetRValue(colorization) / 255.0f;
    float g = GetGValue(colorization) / 255.0f;
    float b = GetBValue(colorization) / 255.0f;
    const float luminance = 0.2126f * r + 0.7152f * g + 0.0722f * b;
    if (luminance < 0.38f) {
      r = r * 0.45f + 0.55f;
      g = g * 0.45f + 0.55f;
      b = b * 0.45f + 0.55f;
    }
    g_systemAccent = D2D1::ColorF(r, g, b, 1.0f);
  } else {
    g_systemAccent = D2D1::ColorF(0.49f, 0.36f, 1.0f, 1.0f);
  }

  g_useMica = g_micaSupported && !g_highContrast && !g_noMica;
  BuildPalette();
}

void ApplyDwm() {
  if (!g_hwnd) return;
  BOOL disableTransitions = TRUE;
  DwmSetWindowAttribute(g_hwnd, kDwmTransitionsForcedDisabled, &disableTransitions,
                        sizeof(disableTransitions));
  BOOL dark = g_dark ? TRUE : FALSE;
  DwmSetWindowAttribute(g_hwnd, kDwmUseImmersiveDarkMode, &dark, sizeof(dark));
  int corner = kCornerRound;
  DwmSetWindowAttribute(g_hwnd, kDwmWindowCornerPreference, &corner, sizeof(corner));
  if (g_micaSupported) {
    int backdrop = (g_useMica && g_active) ? kBackdropMica : kBackdropNone;
    DwmSetWindowAttribute(g_hwnd, kDwmSystemBackdropType, &backdrop, sizeof(backdrop));
  }
  MARGINS margins = {-1, -1, -1, -1};
  DwmExtendFrameIntoClientArea(g_hwnd, &margins);
}

HRESULT MakeFormat(const wchar_t* family, DWRITE_FONT_WEIGHT weight, float size,
                   DWRITE_TEXT_ALIGNMENT alignment, DWRITE_PARAGRAPH_ALIGNMENT paragraph,
                   IDWriteTextFormat** out) {
  HRESULT hr = g_dw->CreateTextFormat(family, nullptr, weight, DWRITE_FONT_STYLE_NORMAL,
                                      DWRITE_FONT_STRETCH_NORMAL, size, L"en-US", out);
  if (FAILED(hr)) return hr;
  (*out)->SetTextAlignment(alignment);
  (*out)->SetParagraphAlignment(paragraph);
  (*out)->SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
  return S_OK;
}

HRESULT CreateFormats() {
  const wchar_t* family = g_build >= 22000 ? L"Segoe UI Variable Display" : L"Segoe UI";

  HRESULT hr = MakeFormat(family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 26.0f,
                          DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                          g_titleFmt.GetAddressOf());
  if (FAILED(hr)) {
    family = L"Segoe UI";
    hr = MakeFormat(family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 26.0f,
                    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    g_titleFmt.GetAddressOf());
  }
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_NORMAL, 12.0f,
                  DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                  g_subFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 18.0f,
                  DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                  g_headingFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_NORMAL, 13.0f,
                  DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                  g_bodyFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_NORMAL, 10.5f,
                  DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                  g_footerFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_SEMI_BOLD, 19.0f,
                  DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                  g_percentFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(L"Segoe MDL2 Assets", DWRITE_FONT_WEIGHT_NORMAL, 9.5f,
                  DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                  g_glyphFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_BOLD, 22.0f,
                  DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                  g_logoFmt.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = MakeFormat(family, DWRITE_FONT_WEIGHT_NORMAL, 11.0f,
                  DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                  g_statusFmt.GetAddressOf());
  return hr;
}

void DiscardDeviceResources() {
  g_bgBrush.Reset();
  g_bgInactiveBrush.Reset();
  g_textBrush.Reset();
  g_mutedBrush.Reset();
  g_accentBrush.Reset();
  g_borderBrush.Reset();
  g_trackBrush.Reset();
  g_closeBrush.Reset();
  g_onAccentBrush.Reset();
  g_rt.Reset();
}

HRESULT CreateDeviceResources() {
  if (!g_rt) {
    RECT client{};
    GetClientRect(g_hwnd, &client);
    const UINT32 width = client.right > 0 ? static_cast<UINT32>(client.right) : 1;
    const UINT32 height = client.bottom > 0 ? static_cast<UINT32>(client.bottom) : 1;

    const D2D1_RENDER_TARGET_PROPERTIES properties = D2D1::RenderTargetProperties(
        g_software ? D2D1_RENDER_TARGET_TYPE_SOFTWARE : D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_PREMULTIPLIED));
    const D2D1_HWND_RENDER_TARGET_PROPERTIES hwndProperties = D2D1::HwndRenderTargetProperties(
        g_hwnd, D2D1::SizeU(width, height), D2D1_PRESENT_OPTIONS_NONE);

    HRESULT hr = g_d2d->CreateHwndRenderTarget(properties, hwndProperties, g_rt.GetAddressOf());
    if (FAILED(hr)) return hr;
    g_rt->SetDpi(static_cast<float>(g_dpi), static_cast<float>(g_dpi));
    g_rt->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
    g_rt->SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
  }
  if (!g_firstFrame) g_tTarget = NowMs() - g_startMs;

  HRESULT hr = g_rt->CreateSolidColorBrush(g_pal.text, g_textBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(g_pal.muted, g_mutedBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(g_pal.accent, g_accentBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(g_pal.border, g_borderBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(g_pal.track, g_trackBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(g_pal.closeHover, g_closeBrush.GetAddressOf());
  if (FAILED(hr)) return hr;
  hr = g_rt->CreateSolidColorBrush(D2D1::ColorF(1.0f, 1.0f, 1.0f, 1.0f), g_onAccentBrush.GetAddressOf());
  if (FAILED(hr)) return hr;

  const auto makeBrush = [&](float alpha, ComPtr<ID2D1LinearGradientBrush>& target) -> HRESULT {
    D2D1_GRADIENT_STOP stops[3]{};
    stops[0].position = 0.0f;
    stops[0].color = WithAlpha(g_pal.bg0, alpha);
    stops[1].position = 0.55f;
    stops[1].color = WithAlpha(g_pal.bg1, alpha);
    stops[2].position = 1.0f;
    stops[2].color = WithAlpha(g_pal.bg0, alpha);

    ComPtr<ID2D1GradientStopCollection> collection;
    HRESULT result = g_rt->CreateGradientStopCollection(stops, 3, collection.GetAddressOf());
    if (FAILED(result)) return result;

    const D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES gradientProperties =
        D2D1::LinearGradientBrushProperties(D2D1::Point2F(0.0f, 0.0f),
                                            D2D1::Point2F(0.0f, g_heightDip));
    return g_rt->CreateLinearGradientBrush(gradientProperties, collection.Get(),
                                           target.GetAddressOf());
  };

  hr = makeBrush(g_useMica ? 0.70f : 1.0f, g_bgBrush);
  if (FAILED(hr)) return hr;
  hr = makeBrush(1.0f, g_bgInactiveBrush);
  if (!g_firstFrame) g_tBrushes = NowMs() - g_startMs;
  return hr;
}

void UpdateAnimation() {
  const double now = NowMs();
  double dt = (now - g_lastTick) / 1000.0;
  g_lastTick = now;
  if (dt <= 0.0 || dt > 0.1) dt = 0.016;

  if (g_reducedMotion) {
    g_value = g_target;
    g_velocity = 0.0;
    return;
  }

  const double stiffness = 160.0;
  const double damping = 26.0;
  const double acceleration = (g_target - g_value) * stiffness - g_velocity * damping;
  g_velocity += acceleration * dt;
  g_value += g_velocity * dt;

  if (std::fabs(g_target - g_value) < 0.0005 && std::fabs(g_velocity) < 0.0005) {
    g_value = g_target;
    g_velocity = 0.0;
  }

  if (now >= g_nextToggle) {
    g_target = g_target > 0.6 ? 0.35 : 0.88;
    g_nextToggle = now + 2400.0;
  }
}

// Always measure text with wcslen. Hard-coded counts silently truncate or,
// worse, read past the literal (the first spike capture showed the bug).
void DrawTextIn(const wchar_t* text, IDWriteTextFormat* format, const D2D1_RECT_F& rect,
                ID2D1Brush* brush) {
  if (!text || !format || !brush) return;
  g_rt->DrawText(text, static_cast<UINT32>(wcslen(text)), format, rect, brush);
}

void DrawCentered(const wchar_t* text, IDWriteTextFormat* format, const D2D1_RECT_F& rect,
                  ID2D1Brush* brush) {
  DrawTextIn(text, format, rect, brush);
}

// Smooth progress arc as a stroked path geometry with round caps.
// 0 < fraction < 1 uses an arc segment; 1 draws the full circle.
void DrawRing(float centerX, float centerY, float radius, float fraction) {
  constexpr float stroke = 10.0f;
  const float start = -kPi * 0.5f;
  if (!g_ringStroke || fraction <= 0.001f) return;

  if (fraction >= 0.999f) {
    g_rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(centerX, centerY), radius, radius),
                      g_accentBrush.Get(), stroke, g_ringStroke.Get());
    return;
  }

  ComPtr<ID2D1PathGeometry> path;
  if (FAILED(g_d2d->CreatePathGeometry(path.GetAddressOf()))) return;
  ComPtr<ID2D1GeometrySink> sink;
  if (FAILED(path->Open(sink.GetAddressOf()))) return;

  const float end = start + fraction * 2.0f * kPi;
  sink->BeginFigure(
      D2D1::Point2F(centerX + std::cos(start) * radius, centerY + std::sin(start) * radius),
      D2D1_FIGURE_BEGIN_HOLLOW);
  sink->AddArc(D2D1::ArcSegment(
      D2D1::Point2F(centerX + std::cos(end) * radius, centerY + std::sin(end) * radius),
      D2D1::SizeF(radius, radius), 0.0f, D2D1_SWEEP_DIRECTION_CLOCKWISE,
      fraction > 0.5f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL));
  sink->EndFigure(D2D1_FIGURE_END_OPEN);
  if (SUCCEEDED(sink->Close())) {
    g_rt->DrawGeometry(path.Get(), g_accentBrush.Get(), stroke, g_ringStroke.Get());
  }
}

int ButtonAt(float x, float y) {
  if (y < 0.0f || y > kCaptionHeightDip) return 0;
  const float right = g_widthDip;
  if (x >= right - kCaptionButtonWidthDip && x <= right) return 3;
  if (x >= right - kCaptionButtonWidthDip * 2.0f && x <= right - kCaptionButtonWidthDip) return 1;
  return 0;
}

void Render() {
  if (!g_rt) {
    if (FAILED(CreateDeviceResources())) return;
    if (g_tDevice == 0.0) g_tDevice = NowMs() - g_startMs;
  }

  const D2D1_SIZE_F size = g_rt->GetSize();
  if (size.width > 0.0f) g_widthDip = size.width;
  if (size.height > 0.0f) g_heightDip = size.height;

  ID2D1LinearGradientBrush* background = g_active ? g_bgBrush.Get() : g_bgInactiveBrush.Get();
  if (!g_firstFrame) g_tRenderBegin = NowMs() - g_startMs;

  g_rt->BeginDraw();
  if (!g_firstFrame) g_tBeginDrawDone = NowMs() - g_startMs;
  g_rt->Clear(D2D1::ColorF(0.0f, 0.0f, 0.0f, 0.0f));

  if (background) {
    background->SetStartPoint(D2D1::Point2F(0.0f, 0.0f));
    background->SetEndPoint(D2D1::Point2F(0.0f, size.height));
    g_rt->FillRectangle(D2D1::RectF(0.0f, 0.0f, size.width, size.height), background);
  }

  const D2D1_ROUNDED_RECT frame =
      D2D1::RoundedRect(D2D1::RectF(0.5f, 0.5f, size.width - 0.5f, size.height - 0.5f), 8.0f, 8.0f);
  g_rt->DrawRoundedRectangle(frame, g_borderBrush.Get(), 1.0f);

  // Brand mark.
  const D2D1_ROUNDED_RECT logo = D2D1::RoundedRect(D2D1::RectF(64.0f, 64.0f, 120.0f, 120.0f), 14.0f, 14.0f);
  g_rt->FillRoundedRectangle(logo, g_accentBrush.Get());
  DrawCentered(L"A", g_logoFmt.Get(), D2D1::RectF(64.0f, 64.0f, 120.0f, 120.0f), g_onAccentBrush.Get());

  DrawTextIn(L"Acme Studio", g_titleFmt.Get(),
             D2D1::RectF(136.0f, 64.0f, size.width - 160.0f, 100.0f), g_textBrush.Get());
  DrawTextIn(L"Setup  \x00B7  Version 1.4.0", g_subFmt.Get(),
             D2D1::RectF(136.0f, 100.0f, size.width - 160.0f, 124.0f), g_mutedBrush.Get());

  g_rt->DrawLine(D2D1::Point2F(64.0f, 156.0f), D2D1::Point2F(size.width - 64.0f, 156.0f),
                 g_borderBrush.Get(), 1.0f);

  DrawTextIn(L"Preparing your installation", g_headingFmt.Get(),
             D2D1::RectF(64.0f, 188.0f, size.width - 320.0f, 220.0f), g_textBrush.Get());
  DrawTextIn(L"This will install Acme Studio for you. No administrator rights are required, and your "
             L"settings stay where they are.",
             g_bodyFmt.Get(), D2D1::RectF(64.0f, 224.0f, size.width - 340.0f, 300.0f),
             g_mutedBrush.Get());

  const float ringX = size.width - 180.0f;
  const float ringY = 300.0f;
  const float ringRadius = 58.0f;
  g_rt->DrawEllipse(D2D1::Ellipse(D2D1::Point2F(ringX, ringY), ringRadius, ringRadius),
                    g_trackBrush.Get(), 10.0f, g_ringStroke.Get());
  DrawRing(ringX, ringY, ringRadius, static_cast<float>(g_value));

  wchar_t percent[8]{};
  swprintf_s(percent, L"%d%%", static_cast<int>(std::lround(g_value * 100.0)));
  DrawCentered(percent, g_percentFmt.Get(),
               D2D1::RectF(ringX - 60.0f, ringY - 22.0f, ringX + 60.0f, ringY + 22.0f),
               g_textBrush.Get());

  const wchar_t* status = g_value < 0.33 ? L"Preparing" : (g_value < 0.66 ? L"Extracting files" : L"Finishing up");
  DrawCentered(status, g_statusFmt.Get(),
               D2D1::RectF(ringX - 110.0f, ringY + 76.0f, ringX + 110.0f, ringY + 100.0f),
               g_mutedBrush.Get());

  // Caption buttons.
  const float buttonHeight = kCaptionHeightDip;
  const float right = size.width;
  const auto drawButton = [&](float x, const wchar_t* glyph, bool hover, bool close) {
    if (hover) {
      const D2D1_ROUNDED_RECT background = D2D1::RoundedRect(
          D2D1::RectF(x + 2.0f, 2.0f, x + kCaptionButtonWidthDip - 2.0f, buttonHeight - 2.0f), 6.0f, 6.0f);
      g_rt->FillRoundedRectangle(background, close ? g_closeBrush.Get() : g_trackBrush.Get());
    }
    DrawCentered(glyph, g_glyphFmt.Get(),
                 D2D1::RectF(x, 0.0f, x + kCaptionButtonWidthDip, buttonHeight),
                 hover && close ? g_onAccentBrush.Get() : g_textBrush.Get());
  };
  drawButton(right - kCaptionButtonWidthDip, L"\xE8BB", g_hover == 3, true);
  drawButton(right - kCaptionButtonWidthDip * 2.0f, L"\xE921", g_hover == 1, false);

  wchar_t footer[160]{};
  swprintf_s(footer,
             L"xWI spike A  \x00B7  D2D  \x00B7  %s  \x00B7  first frame %.1f ms",
             g_useMica ? L"Mica" : L"solid fallback", g_firstFrameMs);
  DrawTextIn(footer, g_footerFmt.Get(),
             D2D1::RectF(64.0f, size.height - 40.0f, size.width - 64.0f, size.height - 18.0f),
             g_mutedBrush.Get());

  if (!g_firstFrame) g_tRenderContent = NowMs() - g_startMs;
  const HRESULT hr = g_rt->EndDraw();
  if (hr == D2DERR_RECREATE_TARGET) {
    DiscardDeviceResources();
    return;
  }
  if (!g_firstFrame) {
    g_tRenderEnd = NowMs() - g_startMs;
    g_firstFrame = true;
    g_firstFrameMs = g_tRenderEnd;
  }
}

void WriteResult() {
  wchar_t exePath[MAX_PATH]{};
  GetModuleFileNameW(nullptr, exePath, MAX_PATH);
  LONGLONG exeBytes = 0;
  HANDLE file = CreateFileW(exePath, GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                            OPEN_EXISTING, 0, nullptr);
  if (file != INVALID_HANDLE_VALUE) {
    LARGE_INTEGER size{};
    if (GetFileSizeEx(file, &size)) exeBytes = size.QuadPart;
    CloseHandle(file);
  }

  FILE* out = nullptr;
  if (fopen_s(&out, "spike-a-result.json", "w") != 0 || !out) return;
  fprintf(out,
          "{\n"
          "  \"first_frame_ms\": %.3f,\n"
          "  \"factory_ms\": %.3f,\n"
          "  \"formats_ms\": %.3f,\n"
          "  \"window_ms\": %.3f,\n"
          "  \"state_ms\": %.3f,\n"
          "  \"dwm_ms\": %.3f,\n"
          "  \"device_ms\": %.3f,\n"
          "  \"target_ms\": %.3f,\n"
          "  \"brushes_ms\": %.3f,\n"
          "  \"show_ms\": %.3f,\n"
          "  \"update_ms\": %.3f,\n"
          "  \"render_begin_ms\": %.3f,\n"
          "  \"begin_draw_done_ms\": %.3f,\n"
          "  \"render_content_ms\": %.3f,\n"
          "  \"render_end_ms\": %.3f,\n"
          "  \"build\": %lu,\n"
          "  \"dpi\": %u,\n"
          "  \"dark\": %s,\n"
          "  \"mica\": %s,\n"
          "  \"high_contrast\": %s,\n"
          "  \"reduced_motion\": %s,\n"
          "  \"software\": %s,\n"
          "  \"bench_frames\": %d,\n"
          "  \"frame_avg_ms\": %.3f,\n"
          "  \"frame_worst_ms\": %.3f,\n"
          "  \"window_dip\": [%.0f, %.0f],\n"
          "  \"window_px\": [%u, %u],\n"
          "  \"exe_bytes\": %lld\n"
          "}\n",
          g_firstFrameMs, g_tFactory, g_tFormats, g_tWindow, g_tState, g_tDwm, g_tDevice, g_tTarget,
          g_tBrushes, g_tShow, g_tUpdate, g_tRenderBegin,
          g_tBeginDrawDone, g_tRenderContent, g_tRenderEnd, g_build, g_dpi, g_dark ? "true" : "false",
          g_useMica ? "true" : "false", g_highContrast ? "true" : "false",
          g_reducedMotion ? "true" : "false", g_software ? "true" : "false", g_benchFrames,
          g_benchFrames > 0 ? g_benchTotalMs / g_benchFrames : 0.0, g_benchWorstMs, g_widthDip,
          g_heightDip,
          static_cast<unsigned>(g_widthDip * g_dpi / 96.0f),
          static_cast<unsigned>(g_heightDip * g_dpi / 96.0f), exeBytes);
  fclose(out);
}

LRESULT CALLBACK WndProc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
  switch (message) {
    case WM_CREATE:
      g_hwnd = window;
      g_dpi = GetDpiForWindow(window);
      // System state was already read in WinMain before formats were built.
      ApplyDwm();
      g_tDwm = NowMs() - g_startMs;
      // Render target is created lazily on the first paint (see Render).
      g_lastTick = NowMs();
      g_nextToggle = g_lastTick + 2400.0;
      if (!g_smoke) SetTimer(window, 1, 16, nullptr);
      return 0;

    case WM_TIMER:
      UpdateAnimation();
      Render();
      return 0;

    case WM_PAINT: {
      PAINTSTRUCT paint{};
      BeginPaint(window, &paint);
      Render();
      EndPaint(window, &paint);
      return 0;
    }

    case WM_ERASEBKGND:
      return 1;

    case WM_SIZE:
      if (wparam != SIZE_MINIMIZED) {
        const UINT width = LOWORD(lparam);
        const UINT height = HIWORD(lparam);
        if (g_dpi > 0) {
          g_widthDip = width * 96.0f / static_cast<float>(g_dpi);
          g_heightDip = height * 96.0f / static_cast<float>(g_dpi);
        }
        if (g_rt) g_rt->Resize(D2D1::SizeU(width, height));
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;

    case WM_DPICHANGED: {
      g_dpi = HIWORD(wparam);
      const RECT* suggested = reinterpret_cast<const RECT*>(lparam);
      SetWindowPos(window, nullptr, suggested->left, suggested->top, suggested->right - suggested->left,
                   suggested->bottom - suggested->top, SWP_NOZORDER | SWP_NOACTIVATE);
      if (g_rt) g_rt->SetDpi(static_cast<float>(g_dpi), static_cast<float>(g_dpi));
      InvalidateRect(window, nullptr, FALSE);
      return 0;
    }

    case WM_ACTIVATE:
      g_active = LOWORD(wparam) != WA_INACTIVE;
      ApplyDwm();
      InvalidateRect(window, nullptr, FALSE);
      return 0;

    case WM_SETTINGCHANGE:
    case WM_THEMECHANGED:
      ReadSystemState();
      ApplyDwm();
      DiscardDeviceResources();
      if (FAILED(CreateDeviceResources())) return 0;
      InvalidateRect(window, nullptr, FALSE);
      return 0;

    case WM_DWMCOMPOSITIONCHANGED:
      ApplyDwm();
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

    case WM_NCHITTEST: {
      POINT point{static_cast<short>(LOWORD(lparam)), static_cast<short>(HIWORD(lparam))};
      ScreenToClient(window, &point);
      const float scale = static_cast<float>(g_dpi) / 96.0f;
      const float x = point.x / scale;
      const float y = point.y / scale;
      if (ButtonAt(x, y) != 0) return HTCLIENT;
      if (y < 56.0f) return HTCAPTION;
      return HTCLIENT;
    }

    case WM_MOUSEMOVE: {
      const float scale = static_cast<float>(g_dpi) / 96.0f;
      const float x = static_cast<short>(LOWORD(lparam)) / scale;
      const float y = static_cast<short>(HIWORD(lparam)) / scale;
      const int hover = ButtonAt(x, y);
      if (hover != g_hover) {
        g_hover = hover;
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
      if (g_hover != 0) {
        g_hover = 0;
        InvalidateRect(window, nullptr, FALSE);
      }
      return 0;

    case WM_LBUTTONUP: {
      const float scale = static_cast<float>(g_dpi) / 96.0f;
      const float x = static_cast<short>(LOWORD(lparam)) / scale;
      const float y = static_cast<short>(HIWORD(lparam)) / scale;
      const int button = ButtonAt(x, y);
      if (button == 3) {
        PostMessageW(window, WM_CLOSE, 0, 0);
      } else if (button == 1) {
        ShowWindow(window, SW_MINIMIZE);
      }
      return 0;
    }

    case WM_CLOSE:
      DestroyWindow(window);
      return 0;

    case WM_DESTROY:
      KillTimer(window, 1);
      PostQuitMessage(0);
      return 0;

    default:
      break;
  }
  return DefWindowProcW(window, message, wparam, lparam);
}

}  // namespace

int WINAPI WinMain(HINSTANCE instance, HINSTANCE, LPSTR, int) {
  g_startMs = NowMs();
  g_instance = instance;

  int argc = 0;
  LPWSTR* argv = CommandLineToArgvW(GetCommandLineW(), &argc);
  if (argv) {
    for (int i = 1; i < argc; ++i) {
      if (wcscmp(argv[i], L"--smoke") == 0) g_smoke = true;
      if (wcscmp(argv[i], L"--no-mica") == 0) g_noMica = true;
      if (wcscmp(argv[i], L"--software") == 0) g_software = true;
      if (wcscmp(argv[i], L"--hardware") == 0) g_software = false;
      if (wcscmp(argv[i], L"--frames") == 0 && i + 1 < argc) {
        g_benchFrames = _wtoi(argv[++i]);
        if (g_benchFrames < 0) g_benchFrames = 0;
      }
    }
    LocalFree(argv);
  }

  if (!SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)) {
    SetProcessDPIAware();
  }
  CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  if (FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, __uuidof(ID2D1Factory), nullptr,
                               reinterpret_cast<void**>(g_d2d.GetAddressOf())))) {
    return 1;
  }
  g_tFactory = NowMs() - g_startMs;
  const D2D1_STROKE_STYLE_PROPERTIES strokeProperties = D2D1::StrokeStyleProperties(
      D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND, D2D1_CAP_STYLE_ROUND);
  if (FAILED(g_d2d->CreateStrokeStyle(strokeProperties, nullptr, 0, g_ringStroke.GetAddressOf()))) {
    return 1;
  }
  if (FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                 reinterpret_cast<IUnknown**>(g_dw.GetAddressOf())))) {
    return 1;
  }
  ReadSystemState();
  g_tState = NowMs() - g_startMs;
  if (FAILED(CreateFormats())) return 1;
  g_tFormats = NowMs() - g_startMs;

  WNDCLASSEXW windowClass{};
  windowClass.cbSize = sizeof(windowClass);
  windowClass.style = CS_HREDRAW | CS_VREDRAW;
  windowClass.lpfnWndProc = WndProc;
  windowClass.hInstance = instance;
  windowClass.hCursor = LoadCursorW(nullptr, IDC_ARROW);
  windowClass.hIcon = LoadIconW(nullptr, IDI_APPLICATION);
  windowClass.lpszClassName = L"XwiSpikeAWindow";
  if (!RegisterClassExW(&windowClass)) return 1;

  const UINT dpi = GetDpiForSystem();
  const int width = MulDiv(static_cast<int>(kWindowWidthDip), dpi, 96);
  const int height = MulDiv(static_cast<int>(kWindowHeightDip), dpi, 96);

  RECT workArea{};
  SystemParametersInfoW(SPI_GETWORKAREA, 0, &workArea, 0);
  const int x = workArea.left + ((workArea.right - workArea.left) - width) / 2;
  const int y = workArea.top + ((workArea.bottom - workArea.top) - height) / 2;

  g_hwnd = CreateWindowExW(WS_EX_APPWINDOW, windowClass.lpszClassName, L"Acme Studio Setup",
                           WS_POPUP | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN, x, y, width, height,
                           nullptr, nullptr, instance, nullptr);
  if (!g_hwnd) return 1;
  g_tWindow = NowMs() - g_startMs;

  ShowWindow(g_hwnd, SW_SHOW);
  g_tShow = NowMs() - g_startMs;
  UpdateWindow(g_hwnd);
  g_tUpdate = NowMs() - g_startMs;

  if (g_smoke) {
    g_value = g_target;
    Render();
    // Steady-state animation cost: draw the ring at a moving fraction.
    for (int frame = 0; frame < g_benchFrames; ++frame) {
      g_value = g_target + 0.12 * std::sin(static_cast<double>(frame) * 0.15);
      const double frameStart = NowMs();
      Render();
      const double frameMs = NowMs() - frameStart;
      g_benchTotalMs += frameMs;
      if (frameMs > g_benchWorstMs) g_benchWorstMs = frameMs;
    }
    WriteResult();
    DestroyWindow(g_hwnd);
    CoUninitialize();
    return 0;
  }

  MSG message{};
  while (GetMessageW(&message, nullptr, 0, 0) > 0) {
    TranslateMessage(&message);
    DispatchMessageW(&message);
  }

  CoUninitialize();
  return 0;
}
