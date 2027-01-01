// D2D/DirectWrite installer UI driven by the plan's scenes, theme, and locales.
#pragma once

#include "archive.h"
#include "install.h"
#include "plan.h"

#include <string>

namespace xwi {

struct UiConfig {
  bool uninstall = false;
  bool repair = false;       // setup launched with --repair: maintenance scene
  bool maintenance = false;  // uninstaller launched with --repair: maintenance scene
  const Plan* plan = nullptr;
  const Archive* archive = nullptr;
  InstallOptions install;
  UninstallOptions uninstall_options;
  const UninstallData* uninstall_data = nullptr;
  std::wstring data_path;
  std::wstring install_dir;
  int initial_screen = 0;  // 0 = default start scene; otherwise a scene id
  // Non-empty: render one frame of the starting scene offscreen into a BMP
  // file at this path (no window is created or shown) and return.
  std::wstring snapshot_path;
  // Optional deterministic snapshot overrides (QA matrix). Zero/false keeps
  // the regular 96 DPI, theme-sized, system-state-driven snapshot.
  int snapshot_dpi = 0;
  int snapshot_width = 0;
  int snapshot_height = 0;
  bool snapshot_reduced = false;
  bool snapshot_high_contrast = false;
  // -1 keeps the host theme, 0/1 forces light/dark variant selection so
  // committed visual-regression snapshots do not depend on the host theme.
  int snapshot_system_dark = -1;
  // Optional progress state for QA snapshots: 0 = off, else stage 1..4.
  int snapshot_stage = 0;
  int snapshot_percent = 0;
  bool snapshot_cancelling = false;
  // Optional current file label shown on progress snapshots (QA).
  std::wstring snapshot_file;
  // Optional locale id forcing the UI language for snapshots / a11y probes.
  std::string snapshot_locale;
  // Non-empty: render once into a hidden window and write the accessible
  // children (name|role|action per line) to this path, then exit (test hook).
  std::wstring a11y_probe;
};

// Builds the built-in uninstaller plan (scenes 4, 5, 7, 8) from unins000.dat.
Plan build_uninstall_plan(const UninstallData& data, bool incomplete, std::wstring& error);

// Marks the start of startup timing (call first thing in wWinMain) so the
// diagnostics log can report time-to-first-frame.
void ui_mark_entry();

// Runs the UI message loop on the calling thread and returns the process exit
// code (0 success, 1602 cancelled, 1603 failure).
int run_ui(HINSTANCE instance, const UiConfig& config);

}  // namespace xwi
