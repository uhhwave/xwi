// Install / uninstall execution engine with write-ahead journal and rollback.
#pragma once

#include "archive.h"
#include "dat.h"
#include "plan.h"

#include <functional>
#include <string>
#include <vector>

namespace xwi {

struct InstallOptions {
  bool silent = false;
  bool noLaunch = false;
  bool noRestart = false;
  bool allUsers = false;
  bool currentUser = false;
  bool sandbox = false;             // redirect registry; used by `xwi test`
  bool devPreview = false;          // plan comes from --plan; files from --root
  std::wstring sandboxRoot;         // --root
  std::wstring payloadRoot;         // dev preview payload directory
  std::wstring installDirOverride;  // /D=
  std::wstring logPath;             // /LOG=
  // Optional callback gating optional shortcut ops by their option_id.
  std::function<bool(uint32_t)> option_enabled;
};

struct Progress {
  // stage: 1 preparing, 2 extracting, 3 finishing, 4 rolling back
  std::function<void(int stage, float fraction)> fn;
  std::function<bool()> cancelled;
  // Optional intra-file byte progress (0..1 overall extraction work) for the
  // live UI. Test hooks leave this unset, so progress-report counts stay one
  // per op for `--cancel-after-progress` / `--crash-after-progress`.
  std::function<void(float fraction)> bytes;
  // Optional per-file detail (relative path, 0..1 of that file) for the live UI.
  std::function<void(const std::wstring& path, float fraction)> file;
};

struct InstallResult {
  bool ok = false;
  bool cancelled = false;
  DWORD exitCode = 1603;
  std::wstring message;
  std::wstring installDir;
  std::wstring launchPath;
  std::vector<std::pair<std::wstring, std::wstring>> runOnFinish;  // command, args
  bool runOnFinishPrompt = false;
  bool rebootRecommended = false;
};

struct UninstallOptions {
  bool silent = false;
  bool sandbox = false;
  bool noShell = false;
  std::wstring sandboxRoot;
  std::wstring logPath;
  std::wstring selfPath;
};

struct UninstallResult {
  bool ok = false;
  bool cancelled = false;
  DWORD exitCode = 1603;
  std::wstring message;
  bool incompleteRolledBack = false;
  bool pendingReboot = false;
};

// Effective scope for a plan + CLI overrides: 0 per-user, 1 per-machine.
uint16_t resolve_scope(const Plan& plan, const InstallOptions& options);
bool is_elevated();
bool needs_elevation(const Plan& plan, const InstallOptions& options);
// Re-launches the current exe elevated with the original command line.
// Returns false only on internal failure; `cancelled` is set on UAC cancel.
bool relaunch_elevated(DWORD& child_exit_code, bool& cancelled);

std::wstring expand_vars(const std::wstring& text, bool* missing);
std::wstring exe_path();

InstallResult run_install(const Plan& plan, const Archive* archive, const InstallOptions& options,
                          const Progress& progress);

// Repair an existing installation of this app: verify every journaled file
// against the archive (existence + BLAKE3) and re-extract the missing or
// corrupt ones, recreate missing shortcuts, and refresh the uninstall
// journal. Registry/association/environment drift is intentionally not
// repaired (see specs/plan-format.md). Requires a committed unins000.dat at
// the resolved install directory whose display name matches this plan.
InstallResult repair_install(const Plan& plan, const Archive* archive, const InstallOptions& options,
                             const Progress& progress);

// Validates the target directory and free space before any write. Returns an
// empty string when the install can proceed. Used by both the UI (inline
// Options feedback) and `run_install` (silent/defensive check).
std::wstring preflight_install(const Plan& plan, const Archive* archive, const InstallOptions& options);

// Reads the Apps & Features entry for this plan, if one exists. `version` and
// `location` are cleared when no entry is found. Used to pre-fill the install
// directory and word the Options page as an update.
bool read_arp_install(const Plan& plan, const InstallOptions& options, std::wstring& version,
                      std::wstring& location);

// Named-mutex key for the target install directory: two setup copies for the
// same tree are serialized by the runtime's single-instance guard.
std::wstring install_mutex_name(const Plan& plan, const InstallOptions& options);
std::wstring path_mutex_name(const std::wstring& path);

UninstallResult run_uninstall(const UninstallOptions& options, const UninstallData& data,
                              const std::wstring& data_path, const std::wstring& install_dir,
                              const Progress& progress);

// Best-effort uninstaller self removal after a successful uninstall.
void schedule_self_delete(const std::wstring& self_path, const std::wstring& install_dir, bool sandbox);

}  // namespace xwi
