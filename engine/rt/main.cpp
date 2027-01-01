// xWI runtime entry point: reads the patched plan or uninstall data, then runs
// the UI or a silent install/uninstall.
#include "archive.h"
#include "common.h"
#include "dat.h"
#include "install.h"
#include "plan.h"
#include "ui.h"

#include <windows.h>
#include <shellapi.h>

#include <algorithm>
#include <cstdio>
#include <memory>
#include <string>
#include <vector>

namespace xwi {
namespace {

struct Args {
  bool silent = false;
  bool noLaunch = false;
  bool noRestart = false;
  bool allUsers = false;
  bool currentUser = false;
  bool uninstall = false;
  bool repair = false;
  bool noShell = false;
  bool help = false;
  bool selftest = false;
  bool dev = false;
  std::wstring installDir;
  std::wstring logPath;
  std::wstring planPath;
  std::wstring root;
  std::wstring selftestDir;
  std::wstring snapshotPath;
  int snapshotDpi = 0;
  int snapshotWidth = 0;
  int snapshotHeight = 0;
  bool snapshotReduced = false;
  bool snapshotHighContrast = false;
  int snapshotSystemDark = -1;
  int cancelAfterProgress = 0;
  int crashAfterProgress = 0;
  int snapshotStage = 0;
  int snapshotPercent = 0;
  bool snapshotCancelling = false;
  std::wstring snapshotFile;
  std::string snapshotLocale;
  std::wstring a11yProbe;
  int screen = 0;
};

bool same(const wchar_t* a, const wchar_t* b) { return _wcsicmp(a, b) == 0; }

bool starts_with_ci(const std::wstring& text, const wchar_t* prefix) {
  const size_t n = wcslen(prefix);
  return text.size() >= n && _wcsnicmp(text.c_str(), prefix, n) == 0;
}

void attach_console() {
  static HANDLE out = INVALID_HANDLE_VALUE;
  if (out != INVALID_HANDLE_VALUE) return;
  HANDLE existing = GetStdHandle(STD_OUTPUT_HANDLE);
  const DWORD type =
      existing && existing != INVALID_HANDLE_VALUE ? GetFileType(existing) : FILE_TYPE_UNKNOWN;
  if (type == FILE_TYPE_PIPE || type == FILE_TYPE_DISK) {
    out = existing;
    return;
  }
  if (!AttachConsole(ATTACH_PARENT_PROCESS)) AllocConsole();
  out = CreateFileW(L"CONOUT$", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                    OPEN_EXISTING, 0, nullptr);
}

void emit(const std::wstring& text) {
  attach_console();
  static HANDLE out = INVALID_HANDLE_VALUE;
  if (out == INVALID_HANDLE_VALUE) {
    out = GetStdHandle(STD_OUTPUT_HANDLE);
    if (!out || out == INVALID_HANDLE_VALUE) {
      out = CreateFileW(L"CONOUT$", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                        OPEN_EXISTING, 0, nullptr);
    }
  }
  if (!out || out == INVALID_HANDLE_VALUE) return;
  DWORD mode = 0;
  if (GetConsoleMode(out, &mode)) {
    DWORD written = 0;
    WriteConsoleW(out, text.c_str(), static_cast<DWORD>(text.size()), &written, nullptr);
  } else {
    const std::string utf8 = wide_to_utf8(text);
    DWORD written = 0;
    WriteFile(out, utf8.data(), static_cast<DWORD>(utf8.size()), &written, nullptr);
  }
}

void usage() {
  emit(
      L"xWI runtime\n"
      L"  /S                 silent install or uninstall\n"
      L"  /D=<path>          install directory\n"
      L"  /LOG=<path>        write a diagnostics log\n"
      L"  /ALLUSERS          install for all users (requires elevation)\n"
      L"  /CURRENTUSER       install for the current user\n"
      L"  /NOLAUNCH          do not launch the app after install\n"
      L"  /NORESTART         never restart\n"
      L"  --plan <file>      use a plan file instead of the embedded plan\n"
      L"  --root <dir>       dev preview (with --plan) or sandbox (without)\n"
      L"  --uninstall        force uninstall mode\n"
      L"  --repair           repair an existing install (verify + restore files)\n"
      L"  --no-shell         skip shell integration during uninstall\n"
      L"  --screen <id>      start at a specific scene (preview)\n"
      L"  --snapshot <file>  render one offscreen frame to BMP, no window, then exit\n"
      L"  --snapshot-dpi <n> snapshot DPI override (default 96)\n"
      L"  --snapshot-size WxH snapshot size override in DIP\n"
      L"  --snapshot-reduced-motion  snapshot with reduced motion forced on\n"
      L"  --snapshot-high-contrast   snapshot with high contrast forced on\n"
      L"  --snapshot-dark | --snapshot-light  force the host light/dark variant\n"
      L"  --snapshot-progress S:P[:C] snapshot a busy progress state (stage 1-4, percent, C=cancelling)\n"
      L"  --snapshot-file <path>     current file label for a progress snapshot\n"
      L"  --snapshot-locale <id>     force a locale id for snapshots / a11y probes\n"
      L"  --a11y-probe <file>  write the accessible control tree for a scene (test hook)\n"
      L"  --cancel-after-progress <n>  test hook: cancel after n progress steps (silent)\n"
      L"  --crash-after-progress <n>   test hook: terminate abruptly after n progress steps (silent)\n"
      L"  --selftest <dir>   parse fixtures and print PASS/FAIL\n");
}

bool read_file(const std::wstring& path, std::vector<uint8_t>& out, std::wstring& err) {
  HANDLE h = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                         OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) {
    err = format(L"cannot open `%s` (error %lu)", path.c_str(), GetLastError());
    return false;
  }
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(h, &size) || size.QuadPart > 256ll * 1024 * 1024) {
    CloseHandle(h);
    err = format(L"`%s` is too large", path.c_str());
    return false;
  }
  out.resize(static_cast<size_t>(size.QuadPart));
  size_t done = 0;
  while (done < out.size()) {
    DWORD got = 0;
    const DWORD chunk = static_cast<DWORD>(std::min<size_t>(out.size() - done, 1u << 20));
    if (!ReadFile(h, out.data() + done, chunk, &got, nullptr) || got == 0) {
      CloseHandle(h);
      err = format(L"cannot read `%s` (error %lu)", path.c_str(), GetLastError());
      return false;
    }
    done += got;
  }
  CloseHandle(h);
  return true;
}

std::string read_resource_bytes(HINSTANCE instance, const wchar_t* name) {
  HRSRC res = FindResourceW(instance, name, RT_RCDATA);
  if (!res) return std::string();
  const DWORD size = SizeofResource(instance, res);
  HGLOBAL handle = LoadResource(instance, res);
  if (!handle) return std::string();
  const void* data = LockResource(handle);
  if (!data || size == 0) return std::string();
  return std::string(static_cast<const char*>(data), size);
}

std::wstring mode_from_resource(HINSTANCE instance) {
  std::string raw = read_resource_bytes(instance, L"XWI_MODE");
  while (!raw.empty() && (raw.back() == '\0' || raw.back() == '\n' || raw.back() == '\r' ||
                          raw.back() == ' ')) {
    raw.pop_back();
  }
  if (raw.empty()) return L"install";
  return lower_wide(utf8_to_wide(raw));
}

std::wstring exe_dir() {
  const std::wstring exe = exe_path();
  const size_t pos = exe.find_last_of(L"\\/");
  return pos == std::wstring::npos ? std::wstring() : exe.substr(0, pos);
}

std::wstring join_path(const std::wstring& dir, const wchar_t* name) {
  if (dir.empty()) return name;
  if (dir.back() == L'\\' || dir.back() == L'/') return dir + name;
  return dir + L"\\" + name;
}

std::wstring full_path(const std::wstring& path) {
  DWORD need = GetFullPathNameW(path.c_str(), 0, nullptr, nullptr);
  if (need == 0) return path;
  std::wstring out(need, L'\0');
  const DWORD written = GetFullPathNameW(path.c_str(), need, out.data(), nullptr);
  if (written == 0 || written >= need) return path;
  out.resize(written);
  return out;
}

bool parse_args(const std::vector<std::wstring>& argv, Args& args, std::wstring& err) {
  for (size_t i = 1; i < argv.size(); ++i) {
    const std::wstring& a = argv[i];
    if (same(a.c_str(), L"/S") || same(a.c_str(), L"-s") || same(a.c_str(), L"--silent")) {
      args.silent = true;
    } else if (same(a.c_str(), L"/NOLAUNCH")) {
      args.noLaunch = true;
    } else if (same(a.c_str(), L"/NORESTART")) {
      args.noRestart = true;
    } else if (same(a.c_str(), L"/ALLUSERS")) {
      args.allUsers = true;
    } else if (same(a.c_str(), L"/CURRENTUSER")) {
      args.currentUser = true;
    } else if (starts_with_ci(a, L"/D=")) {
      // /D= must be last and takes the raw remainder, quotes included.
      std::wstring value = a.substr(3);
      for (size_t j = i + 1; j < argv.size(); ++j) {
        value += L" ";
        value += argv[j];
      }
      while (!value.empty() && (value.front() == L'"' || value.front() == L' ')) value.erase(value.begin());
      while (!value.empty() && (value.back() == L'"' || value.back() == L' ')) value.pop_back();
      if (value.empty()) {
        err = L"/D= requires a directory";
        return false;
      }
      args.installDir = value;
      i = argv.size();
    } else if (starts_with_ci(a, L"/LOG=")) {
      args.logPath = a.substr(5);
    } else if (same(a.c_str(), L"--plan")) {
      if (i + 1 >= argv.size()) {
        err = L"--plan requires a file path";
        return false;
      }
      args.planPath = argv[++i];
      args.dev = true;
    } else if (same(a.c_str(), L"--root")) {
      if (i + 1 >= argv.size()) {
        err = L"--root requires a directory";
        return false;
      }
      args.root = full_path(argv[++i]);
    } else if (same(a.c_str(), L"--uninstall")) {
      args.uninstall = true;
    } else if (same(a.c_str(), L"--repair")) {
      args.repair = true;
    } else if (same(a.c_str(), L"--no-shell")) {
      args.noShell = true;
    } else if (same(a.c_str(), L"--selftest")) {
      if (i + 1 >= argv.size()) {
        err = L"--selftest requires a directory";
        return false;
      }
      args.selftest = true;
      args.selftestDir = full_path(argv[++i]);
    } else if (same(a.c_str(), L"--screen")) {
      if (i + 1 >= argv.size()) {
        err = L"--screen requires a scene id";
        return false;
      }
      args.screen = _wtoi(argv[++i].c_str());
      if (args.screen <= 0) {
        err = L"--screen requires a positive scene id";
        return false;
      }
    } else if (same(a.c_str(), L"--snapshot")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot requires a file path";
        return false;
      }
      args.snapshotPath = full_path(argv[++i]);
    } else if (same(a.c_str(), L"--snapshot-dpi")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot-dpi requires a DPI value";
        return false;
      }
      args.snapshotDpi = _wtoi(argv[++i].c_str());
      if (args.snapshotDpi < 96 || args.snapshotDpi > 480) {
        err = L"--snapshot-dpi must be between 96 and 480";
        return false;
      }
    } else if (same(a.c_str(), L"--snapshot-size")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot-size requires WxH";
        return false;
      }
      const std::wstring value = argv[++i];
      const size_t x = value.find_first_of(L"xX");
      if (x == std::wstring::npos) {
        err = L"--snapshot-size requires WxH";
        return false;
      }
      args.snapshotWidth = _wtoi(value.substr(0, x).c_str());
      args.snapshotHeight = _wtoi(value.substr(x + 1).c_str());
      if (args.snapshotWidth < 640 || args.snapshotHeight < 480 || args.snapshotWidth > 4096 ||
          args.snapshotHeight > 4096) {
        err = L"--snapshot-size must be between 640x480 and 4096x4096";
        return false;
      }
    } else if (same(a.c_str(), L"--a11y-probe")) {
      if (i + 1 >= argv.size()) {
        err = L"--a11y-probe requires a file path";
        return false;
      }
      args.a11yProbe = full_path(argv[++i]);
    } else if (same(a.c_str(), L"--snapshot-reduced-motion")) {
      args.snapshotReduced = true;
    } else if (same(a.c_str(), L"--snapshot-high-contrast")) {
      args.snapshotHighContrast = true;
    } else if (same(a.c_str(), L"--snapshot-dark")) {
      args.snapshotSystemDark = 1;
    } else if (same(a.c_str(), L"--snapshot-light")) {
      args.snapshotSystemDark = 0;
    } else if (same(a.c_str(), L"--snapshot-progress")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot-progress requires STAGE:PERCENT[:C]";
        return false;
      }
      std::wstring value = argv[++i];
      if (!value.empty() && (value.back() == L'C' || value.back() == L'c')) {
        args.snapshotCancelling = true;
        value.pop_back();
        if (!value.empty() && value.back() == L':') value.pop_back();
      }
      const size_t colon = value.find(L':');
      if (colon == std::wstring::npos) {
        err = L"--snapshot-progress requires STAGE:PERCENT[:C]";
        return false;
      }
      args.snapshotStage = _wtoi(value.substr(0, colon).c_str());
      args.snapshotPercent = _wtoi(value.substr(colon + 1).c_str());
      if (args.snapshotStage < 1 || args.snapshotStage > 4 || args.snapshotPercent < 0 ||
          args.snapshotPercent > 100) {
        err = L"--snapshot-progress stage must be 1-4 and percent 0-100";
        return false;
      }
    } else if (same(a.c_str(), L"--snapshot-file")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot-file requires a relative file path";
        return false;
      }
      args.snapshotFile = argv[++i];
    } else if (same(a.c_str(), L"--snapshot-locale")) {
      if (i + 1 >= argv.size()) {
        err = L"--snapshot-locale requires a locale id";
        return false;
      }
      args.snapshotLocale = wide_to_utf8(argv[++i]);
    } else if (same(a.c_str(), L"--cancel-after-progress")) {
      if (i + 1 >= argv.size()) {
        err = L"--cancel-after-progress requires a count";
        return false;
      }
      args.cancelAfterProgress = _wtoi(argv[++i].c_str());
      if (args.cancelAfterProgress <= 0) {
        err = L"--cancel-after-progress requires a positive count";
        return false;
      }
    } else if (same(a.c_str(), L"--crash-after-progress")) {
      if (i + 1 >= argv.size()) {
        err = L"--crash-after-progress requires a count";
        return false;
      }
      args.crashAfterProgress = _wtoi(argv[++i].c_str());
      if (args.crashAfterProgress <= 0) {
        err = L"--crash-after-progress requires a positive count";
        return false;
      }
    } else if (same(a.c_str(), L"--help") || same(a.c_str(), L"-h") || same(a.c_str(), L"/?")) {
      args.help = true;
    } else if (a.rfind(L"--", 0) == 0) {
      err = L"unknown option `" + a + L"`";
      return false;
    } else if (a.rfind(L'/', 0) == 0) {
      // Tolerate unknown switches so installers can pass vendor flags.
      log_line(L"runtime: ignoring unknown switch " + a);
    } else {
      log_line(L"runtime: ignoring argument " + a);
    }
  }
  return true;
}

void show_error(const std::wstring& message, bool silent) {
  log_line(L"runtime: " + message);
  if (!silent) {
    MessageBoxW(nullptr, message.c_str(), L"Setup", MB_OK | MB_ICONERROR);
  }
}

int run_selftest(const std::wstring& dir) {
  int failures = 0;
  int passed = 0;
  int skipped = 0;
  std::wstring pattern = join_path(dir, L"*");
  WIN32_FIND_DATAW data{};
  HANDLE find = FindFirstFileW(pattern.c_str(), &data);
  if (find == INVALID_HANDLE_VALUE) {
    emit(format(L"FAIL  cannot enumerate %s (error %lu)\n", dir.c_str(), GetLastError()));
    return 1;
  }
  do {
    if (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) continue;
    const std::wstring name = data.cFileName;
    const std::wstring path = join_path(dir, name.c_str());
    const size_t dot = name.find_last_of(L'.');
    const std::wstring ext = lower_wide(dot == std::wstring::npos ? std::wstring() : name.substr(dot));
    std::wstring error;
    if (ext == L".plan") {
      std::vector<uint8_t> bytes;
      Plan plan;
      const bool ok = read_file(path, bytes, error) &&
                      plan.parse(bytes.data(), bytes.size(), error);
      if (ok) {
        emit(format(L"PASS  %s  (%zu ops, %zu scenes)\n", name.c_str(), plan.ops.size(),
                    plan.scenes.size()));
        ++passed;
      } else {
        emit(format(L"FAIL  %s  %s\n", name.c_str(), error.c_str()));
        ++failures;
      }
    } else if (ext == L".dat") {
      std::vector<uint8_t> bytes;
      UninstallData value;
      const bool ok = read_file(path, bytes, error) &&
                      UninstallData::decode(bytes.data(), bytes.size(), value, error);
      if (ok) {
        emit(format(L"PASS  %s  (%zu journal entries)\n", name.c_str(), value.journal.size()));
        ++passed;
      } else {
        emit(format(L"FAIL  %s  %s\n", name.c_str(), error.c_str()));
        ++failures;
      }
    } else if (ext == L".bin" || ext == L".b3") {
      std::vector<uint8_t> bytes;
      if (read_file(path, bytes, error)) {
        Blake3 hasher;
        hasher.update(bytes.data(), bytes.size());
        const auto digest = hasher.finalize();
        emit(format(L"BLAKE3 %hs  %s  (%zu bytes)\n", hex(digest.data(), digest.size()).c_str(),
                    name.c_str(), bytes.size()));
        ++passed;
      } else {
        emit(format(L"FAIL  %s  %s\n", name.c_str(), error.c_str()));
        ++failures;
      }
    } else if (ext == L".exe" || ext == L".arc") {
      Archive archive;
      if (archive.open_single(path, error)) {
        emit(format(L"PASS  %s  (%zu files)\n", name.c_str(), archive.entry_count()));
        ++passed;
      } else {
        emit(format(L"SKIP  %s  (no archive: %s)\n", name.c_str(), error.c_str()));
        ++skipped;
      }
    } else {
      emit(format(L"SKIP  %s\n", name.c_str()));
      ++skipped;
    }
  } while (FindNextFileW(find, &data));
  FindClose(find);
  emit(format(L"\n%d passed, %d failed, %d skipped\n", passed, failures, skipped));
  return failures == 0 ? 0 : 1;
}

// Test hook: counts progress reports and reports cancellation once `limit`
// reports have been seen. Used by the reliability tests to stop deterministic
// mid-extract (install) and mid-loop (uninstall) runs.
Progress cancel_after_progress(int limit) {
  Progress progress;
  if (limit > 0) {
    auto count = std::make_shared<int>(0);
    progress.fn = [count](int, float) { ++(*count); };
    progress.cancelled = [count, limit]() { return *count >= limit; };
  }
  return progress;
}

// Single-instance guard: setup/uninstall mutate the same tree only while the
// process owns this named mutex. Snapshots and probes never mutate anything,
// so they skip it; concurrent UI/silent runs log and exit 0.
struct SingleInstanceGuard {
  HANDLE handle = nullptr;
  bool acquire(const std::wstring& name, const wchar_t* what) {
    handle = CreateMutexW(nullptr, FALSE, name.c_str());
    if (handle && GetLastError() == ERROR_ALREADY_EXISTS) {
      log_line(std::wstring(L"runtime: another ") + what +
               L" is already running for this install folder; exiting");
      CloseHandle(handle);
      handle = nullptr;
      return false;
    }
    return true;
  }
  ~SingleInstanceGuard() {
    if (handle) CloseHandle(handle);
  }
};

int uninstall_exit(const UninstallData& data, const UninstallOptions& options,
                   const std::wstring& data_path, const std::wstring& install_dir, bool silent,
                   int cancel_after = 0) {
  const Progress progress = cancel_after_progress(cancel_after);
  const UninstallResult result = run_uninstall(options, data, data_path, install_dir, progress);
  if (!result.ok && !silent) {
    show_error(result.message.empty() ? L"Uninstall failed" : result.message, silent);
  }
  if (result.ok) {
    // Self-deletion is cleanup, not optional shell integration: `--no-shell`
    // only skips shortcuts/Start menu/ARP shell work.
    schedule_self_delete(options.selfPath, install_dir, options.sandbox);
  }
  return static_cast<int>(result.exitCode);
}

}  // namespace
}  // namespace xwi

int WINAPI wWinMain(HINSTANCE instance, HINSTANCE, PWSTR, int) {
  using namespace xwi;

  ui_mark_entry();
  int argc = 0;
  LPWSTR* raw = CommandLineToArgvW(GetCommandLineW(), &argc);
  std::vector<std::wstring> argv;
  for (int i = 0; i < argc; ++i) argv.emplace_back(raw[i]);
  if (raw) LocalFree(raw);

  Args args;
  std::wstring error;
  if (!parse_args(argv, args, error)) {
    show_error(error, args.silent);
    return 2;
  }
  if (args.help) {
    usage();
    return 0;
  }

  if (!args.logPath.empty()) {
    log_set_path(args.logPath);
  } else {
    wchar_t env[1024]{};
    if (GetEnvironmentVariableW(L"XWI_RT_LOG", env, 1024) > 0) log_set_path(env);
  }
  log_line(L"runtime: starting");

  if (args.selftest) return run_selftest(args.selftestDir);

  const std::wstring mode = mode_from_resource(instance);
  const bool uninstall_mode = args.uninstall || mode == L"uninstall";
  const bool sandbox = !args.root.empty() && args.planPath.empty();
  const bool dev_preview = !args.root.empty() && !args.planPath.empty();

  if (uninstall_mode) {
    const std::wstring root = sandbox ? join_path(args.root, L"install") : exe_dir();
    const std::wstring data_path = join_path(root, L"unins000.dat");
    std::vector<uint8_t> bytes;
    UninstallData data;
    if (!read_file(data_path, bytes, error) ||
        !UninstallData::decode(bytes.data(), bytes.size(), data, error)) {
      show_error(error.empty() ? L"Cannot read uninstall data" : error, args.silent);
      return 3;
    }
    std::wstring install_dir = utf8_to_wide(data.install_location);
    if (install_dir.empty()) install_dir = root;

    UninstallOptions options;
    options.silent = args.silent;
    options.sandbox = sandbox;
    options.noShell = args.noShell;
    options.sandboxRoot = args.root;
    options.logPath = args.logPath;
    options.selfPath = exe_path();

    if (!sandbox && data.scope == kScopeMachine && !is_elevated()) {
      DWORD child = 0;
      bool cancelled = false;
      if (relaunch_elevated(child, cancelled)) return static_cast<int>(child);
      if (cancelled) return 1602;
      return 1603;
    }

    SingleInstanceGuard instance_guard;
    if (args.snapshotPath.empty() && args.a11yProbe.empty() &&
        !instance_guard.acquire(path_mutex_name(data_path), L"uninstall")) {
      return 0;
    }

    if (args.silent && args.repair) {
      // The uninstaller carries no payload archive, so it cannot restore
      // files itself; point at the Setup program a human/IT run provides.
      show_error(L"Repair needs the original Setup program (it carries the payload archive). "
                 L"Run: <Setup>.exe --repair /S",
                 true);
      return 3;
    }

    if (args.silent) {
      return uninstall_exit(data, options, data_path, install_dir, true, args.cancelAfterProgress);
    }

    std::wstring plan_error;
    const Plan plan = build_uninstall_plan(data, !data.committed, plan_error);
    if (!plan_error.empty()) {
      show_error(plan_error, false);
      return 3;
    }

    UiConfig config;
    config.uninstall = true;
    config.maintenance = args.repair;
    config.plan = &plan;
    config.archive = nullptr;
    config.uninstall_options = options;
    config.uninstall_data = &data;
    config.data_path = data_path;
    config.install_dir = install_dir;
    config.initial_screen = args.screen;
    config.snapshot_path = args.snapshotPath;
    config.snapshot_dpi = args.snapshotDpi;
    config.snapshot_width = args.snapshotWidth;
    config.snapshot_height = args.snapshotHeight;
    config.snapshot_reduced = args.snapshotReduced;
    config.snapshot_high_contrast = args.snapshotHighContrast;
    config.snapshot_system_dark = args.snapshotSystemDark;
    config.snapshot_stage = args.snapshotStage;
    config.snapshot_percent = args.snapshotPercent;
    config.snapshot_cancelling = args.snapshotCancelling;
    config.snapshot_file = args.snapshotFile;
    config.snapshot_locale = args.snapshotLocale;
    config.a11y_probe = args.a11yProbe;
    return run_ui(instance, config);
  }

  // Install mode.
  std::vector<uint8_t> plan_bytes;
  std::wstring plan_error;
  if (!args.planPath.empty()) {
    if (!read_file(full_path(args.planPath), plan_bytes, plan_error)) {
      show_error(plan_error, args.silent);
      return 3;
    }
  } else {
    const std::string resource = read_resource_bytes(instance, L"XWI_PLAN");
    if (resource.size() >= kPlanHeaderSize && std::memcmp(resource.data(), "XWIPLAN\0", 8) == 0) {
      plan_bytes.assign(resource.begin(), resource.end());
    } else {
      show_error(L"The setup plan is missing or corrupt.", args.silent);
      return 3;
    }
  }

  Plan plan;
  if (!plan.parse(plan_bytes.data(), plan_bytes.size(), plan_error)) {
    show_error(plan_error, args.silent);
    return 3;
  }

  InstallOptions options;
  options.silent = args.silent;
  options.noLaunch = args.noLaunch;
  options.noRestart = args.noRestart;
  options.allUsers = args.allUsers;
  options.currentUser = args.currentUser;
  options.sandbox = sandbox;
  options.devPreview = dev_preview;
  options.sandboxRoot = args.root;
  options.payloadRoot = args.root;
  options.installDirOverride = args.installDir;
  options.logPath = args.logPath;

  Archive archive;
  if (!dev_preview) {
    const bool ok = plan.slices.empty() ? archive.open_single(exe_path(), plan_error)
                                        : archive.open_sliced(exe_path(), plan, plan_error);
    if (!ok) {
      show_error(plan_error, args.silent);
      return 3;
    }
  }

  if (!sandbox && needs_elevation(plan, options)) {
    DWORD child = 0;
    bool cancelled = false;
    if (relaunch_elevated(child, cancelled)) return static_cast<int>(child);
    if (cancelled) return 1602;
    return 1603;
  }

  SingleInstanceGuard instance_guard;
  if (args.snapshotPath.empty() && args.a11yProbe.empty() &&
      !instance_guard.acquire(install_mutex_name(plan, options), L"setup")) {
    return 0;
  }

  if (args.silent) {
    Progress progress = cancel_after_progress(args.cancelAfterProgress);
    if (args.crashAfterProgress > 0) {
      // Test hook: die without rollback right after the Nth progress report,
      // leaving an uncommitted journal for the next uninstaller to clean up.
      auto count = std::make_shared<int>(0);
      const int limit = args.crashAfterProgress;
      progress.fn = [count, limit](int, float) {
        if (++(*count) >= limit) TerminateProcess(GetCurrentProcess(), 1603);
      };
    }
    const InstallResult result = args.repair
        ? repair_install(plan, dev_preview ? nullptr : &archive, options, progress)
        : run_install(plan, dev_preview ? nullptr : &archive, options, progress);
    if (!result.ok && !result.cancelled) {
      show_error(result.message.empty() ? L"Install failed" : result.message, true);
    }
    return static_cast<int>(result.exitCode);
  }

  UiConfig config;
  config.repair = args.repair;
  config.plan = &plan;
  config.archive = dev_preview ? nullptr : &archive;
  config.install = options;
  config.initial_screen = args.screen;
  config.snapshot_path = args.snapshotPath;
  config.snapshot_dpi = args.snapshotDpi;
  config.snapshot_width = args.snapshotWidth;
  config.snapshot_height = args.snapshotHeight;
  config.snapshot_reduced = args.snapshotReduced;
  config.snapshot_high_contrast = args.snapshotHighContrast;
  config.snapshot_system_dark = args.snapshotSystemDark;
  config.snapshot_stage = args.snapshotStage;
  config.snapshot_percent = args.snapshotPercent;
  config.snapshot_cancelling = args.snapshotCancelling;
  config.snapshot_file = args.snapshotFile;
  config.snapshot_locale = args.snapshotLocale;
  config.a11y_probe = args.a11yProbe;
  return run_ui(instance, config);
}
