#include "install.h"

#include <shlobj.h>
#include <shobjidl.h>
#include <propkey.h>
#include <propvarutil.h>
#include <knownfolders.h>
#include <shellapi.h>
#include <winternl.h>
#include <wrl/client.h>

#include <algorithm>
#include <chrono>
#include <cstring>
#include <cwchar>
#include <unordered_map>

using Microsoft::WRL::ComPtr;

namespace xwi {

namespace {

// ---------------------------------------------------------------------------
// Basic helpers
// ---------------------------------------------------------------------------

void report(const Progress& p, int stage, float fraction) {
  if (p.fn) p.fn(stage, fraction);
}

bool is_cancelled(const Progress& p) { return p.cancelled && p.cancelled(); }

std::wstring parent_of(const std::wstring& input) {
  std::wstring p = input;
  while (p.size() > 3 && (p.back() == L'\\' || p.back() == L'/')) p.pop_back();
  while (!p.empty() && p.back() == L'/') p.back() = L'\\';
  if (p.rfind(L"\\\\", 0) == 0) {
    const size_t a = p.find(L'\\', 2);
    if (a == std::wstring::npos) return std::wstring();
    const size_t b = p.find(L'\\', a + 1);
    if (b == std::wstring::npos) return p;  // \\server\share
    return p.substr(0, b);
  }
  const size_t pos = p.find_last_of(L'\\');
  if (pos == std::wstring::npos) return std::wstring();
  if (pos == 2 && p.size() > 2 && p[1] == L':') return p.substr(0, 3);
  if (pos == 0) return L"\\";
  return p.substr(0, pos);
}

std::wstring strip_trailing_seps(std::wstring p) {
  for (wchar_t& c : p) {
    if (c == L'/') c = L'\\';
  }
  while (p.size() > 3 && p.back() == L'\\') p.pop_back();
  if (p.size() == 2 && p[1] == L':') p.push_back(L'\\');
  return p;
}

bool is_absolute_w(const std::wstring& p) {
  if (p.size() >= 3 && ((p[0] >= L'A' && p[0] <= L'Z') || (p[0] >= L'a' && p[0] <= L'z')) &&
      p[1] == L':' && p[2] == L'\\') {
    return true;
  }
  return p.rfind(L"\\\\", 0) == 0;
}

std::wstring full_path_w(const std::wstring& path) {
  DWORD need = GetFullPathNameW(path.c_str(), 0, nullptr, nullptr);
  if (need == 0) return path;
  std::wstring out(need, L'\0');
  const DWORD written = GetFullPathNameW(path.c_str(), need, out.data(), nullptr);
  if (written == 0 || written >= need) return path;
  out.resize(written);
  return out;
}

std::wstring join_abs(const std::wstring& dir, const std::wstring& name) {
  if (dir.empty()) return name;
  if (dir.back() == L'\\') return dir + name;
  return dir + L"\\" + name;
}

std::wstring file_error(const wchar_t* what, const std::wstring& path, DWORD code) {
  return format(L"%s `%s` failed (error %lu)", what, path.c_str(), code);
}

bool write_all(HANDLE h, const uint8_t* data, size_t len) {
  size_t done = 0;
  while (done < len) {
    DWORD wrote = 0;
    const DWORD chunk = static_cast<DWORD>(std::min<size_t>(len - done, 1u << 24));
    if (!WriteFile(h, data + done, chunk, &wrote, nullptr) || wrote == 0) return false;
    done += wrote;
  }
  return true;
}

bool write_file_raw(const std::wstring& path, const uint8_t* data, size_t len, std::wstring& err) {
  HANDLE h = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS,
                         FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH, nullptr);
  if (h == INVALID_HANDLE_VALUE) {
    err = file_error(L"creating", path, GetLastError());
    return false;
  }
  bool ok = write_all(h, data, len);
  const DWORD writeError = ok ? 0 : GetLastError();
  if (ok) FlushFileBuffers(h);
  CloseHandle(h);
  if (!ok) {
    err = file_error(L"writing", path, writeError);
    return false;
  }
  return true;
}

void clear_readonly(const std::wstring& path) {
  const DWORD attrs = GetFileAttributesW(path.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) return;
  if (attrs & FILE_ATTRIBUTE_READONLY) {
    SetFileAttributesW(path.c_str(), attrs & ~static_cast<DWORD>(FILE_ATTRIBUTE_READONLY));
  }
}

bool write_file_atomic(const std::wstring& path, const uint8_t* data, size_t len, std::wstring& err) {
  const std::wstring tmp = path + L".xwi-tmp-" + std::to_wstring(GetCurrentProcessId());
  if (!write_file_raw(tmp, data, len, err)) {
    DeleteFileW(tmp.c_str());
    return false;
  }
  clear_readonly(path);
  if (!MoveFileExW(tmp.c_str(), path.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
    err = file_error(L"replacing", path, GetLastError());
    DeleteFileW(tmp.c_str());
    return false;
  }
  return true;
}

DWORD win_attrs(uint32_t attrs) {
  DWORD out = 0;
  if (attrs & 1u) out |= FILE_ATTRIBUTE_HIDDEN;
  if (attrs & 2u) out |= FILE_ATTRIBUTE_SYSTEM;
  if (attrs & 4u) out |= FILE_ATTRIBUTE_READONLY;
  return out;
}

bool apply_attrs(const std::wstring& path, uint32_t attrs, std::wstring& err) {
  const DWORD a = win_attrs(attrs);
  if (!SetFileAttributesW(path.c_str(), a == 0 ? FILE_ATTRIBUTE_NORMAL : a)) {
    err = file_error(L"setting attributes on", path, GetLastError());
    return false;
  }
  return true;
}

bool delete_file_force(const std::wstring& path) {
  const DWORD attrs = GetFileAttributesW(path.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) {
    return true;  // already gone
  }
  if (attrs & FILE_ATTRIBUTE_DIRECTORY) {
    return RemoveDirectoryW(path.c_str()) != 0;
  }
  if (attrs & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_HIDDEN)) {
    SetFileAttributesW(path.c_str(), FILE_ATTRIBUTE_NORMAL);
  }
  if (DeleteFileW(path.c_str())) return true;
  return GetLastError() == ERROR_FILE_NOT_FOUND;
}

bool remove_dir_if_empty(const std::wstring& path) {
  const DWORD attrs = GetFileAttributesW(path.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) return true;
  if (!(attrs & FILE_ATTRIBUTE_DIRECTORY)) return false;
  if (attrs & FILE_ATTRIBUTE_READONLY) {
    SetFileAttributesW(path.c_str(), attrs & ~static_cast<DWORD>(FILE_ATTRIBUTE_READONLY));
  }
  return RemoveDirectoryW(path.c_str()) != 0 || GetLastError() == ERROR_FILE_NOT_FOUND;
}

// ---------------------------------------------------------------------------
// Registry mapping (real hives or a sandboxed subtree of HKCU)
// ---------------------------------------------------------------------------

std::wstring sandbox_prefix(const std::wstring& sandbox_root) {
  Blake3 h;
  const std::string u = wide_to_utf8(lower_wide(sandbox_root));
  h.update(u.data(), u.size());
  const auto d = h.finalize();
  return L"Software\\xwi-sandbox\\" + utf8_to_wide(hex(d.data(), 4));
}

std::wstring normalize_reg_key(std::wstring key) {
  for (wchar_t& c : key) {
    if (c == L'/') c = L'\\';
  }
  while (!key.empty() && key.front() == L'\\') key.erase(key.begin());
  while (!key.empty() && key.back() == L'\\') key.pop_back();
  return key;
}

struct RegTarget {
  HKEY root = HKEY_CURRENT_USER;
  std::wstring subkey;
};

RegTarget target_for(bool sandbox, const std::wstring& sandbox_root, uint16_t hive, const std::wstring& key) {
  const std::wstring k = normalize_reg_key(key);
  if (sandbox) {
    std::wstring sub = sandbox_prefix(sandbox_root) + L"\\" + std::to_wstring(hive);
    if (!k.empty()) sub += L"\\" + k;
    return {HKEY_CURRENT_USER, sub};
  }
  HKEY root = HKEY_CURRENT_USER;
  switch (hive) {
    case 0: root = HKEY_CURRENT_USER; break;
    case 1: root = HKEY_LOCAL_MACHINE; break;
    case 2: root = HKEY_CLASSES_ROOT; break;
    case 3: root = HKEY_USERS; break;
    default: root = HKEY_CURRENT_USER; break;
  }
  return {root, k};
}

const wchar_t* value_ptr(const std::wstring& name) { return name.empty() ? nullptr : name.c_str(); }

bool reg_key_exists(const RegTarget& t) {
  HKEY key = nullptr;
  const LONG rc = RegOpenKeyExW(t.root, t.subkey.c_str(), 0, KEY_READ, &key);
  if (rc == ERROR_SUCCESS) {
    RegCloseKey(key);
    return true;
  }
  return false;
}

bool reg_value_exists(const RegTarget& t, const std::wstring& name) {
  HKEY key = nullptr;
  if (RegOpenKeyExW(t.root, t.subkey.c_str(), 0, KEY_READ, &key) != ERROR_SUCCESS) return false;
  const LONG rc = RegQueryValueExW(key, value_ptr(name), nullptr, nullptr, nullptr, nullptr);
  RegCloseKey(key);
  return rc == ERROR_SUCCESS;
}

struct Counts {
  DWORD subkeys = 0;
  DWORD values = 0;
};

bool reg_key_counts(const RegTarget& t, Counts& out) {
  HKEY key = nullptr;
  if (RegOpenKeyExW(t.root, t.subkey.c_str(), 0, KEY_READ, &key) != ERROR_SUCCESS) return false;
  const LONG rc = RegQueryInfoKeyW(key, nullptr, nullptr, nullptr, &out.subkeys, nullptr, nullptr,
                                   &out.values, nullptr, nullptr, nullptr, nullptr);
  RegCloseKey(key);
  return rc == ERROR_SUCCESS;
}

// ---------------------------------------------------------------------------
// Install context
// ---------------------------------------------------------------------------

struct InstallCtx {
  const Plan* plan = nullptr;
  const Archive* archive = nullptr;
  InstallOptions opts;
  uint16_t scope = kScopePerUser;
  UninstallData data;
  std::wstring installDir;
  std::wstring datPath;
  std::wstring launchPath;
  std::wstring overrideWindowTitle;
  bool datReady = false;
  Progress progress;
  uint64_t totalWork = 0;
  uint64_t doneWork = 0;
  uint64_t opWeight = 1;
  uint64_t bytesWritten = 0;
  float lastByteFraction = -1.0f;
  std::unordered_map<uint32_t, std::string> devPaths;

  bool sandbox() const { return opts.sandbox || opts.devPreview; }
  const std::wstring& sandboxRoot() const {
    return opts.devPreview ? opts.payloadRoot : opts.sandboxRoot;
  }
  bool write_dat(std::wstring& err) {
    const std::vector<uint8_t> bytes = data.encode();
    return write_file_atomic(datPath, bytes.data(), bytes.size(), err);
  }
  bool journal(const JournalEntry& entry, std::wstring& err) {
    data.journal.push_back(entry);
    if (!datReady) return true;
    return write_dat(err);
  }
  bool cancelled() const { return is_cancelled(progress); }
};

// `journal_existing` makes an already-present app-owned directory part of this
// run's journal too. On reinstall the previous journal is replaced, so without
// it the rewritten unins000.dat would forget the install tree's folders (they
// were created by the first install) and leave empty directories behind.
bool ensure_directory(InstallCtx& ctx, const std::wstring& input, std::wstring& err,
                      bool journal_existing = false) {
  std::wstring dir = strip_trailing_seps(input);
  if (dir.empty()) {
    err = L"empty directory path";
    return false;
  }
  const DWORD attrs = GetFileAttributesW(dir.c_str());
  if (attrs != INVALID_FILE_ATTRIBUTES) {
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) {
      err = format(L"refusing to traverse reparse point `%s`", dir.c_str());
      return false;
    }
    if (!(attrs & FILE_ATTRIBUTE_DIRECTORY)) {
      err = format(L"`%s` exists and is not a directory", dir.c_str());
      return false;
    }
    if (journal_existing) {
      const std::string encoded = wide_to_utf8(dir);
      const bool seen = std::any_of(ctx.data.journal.begin(), ctx.data.journal.end(),
                                    [&](const JournalEntry& e) {
                                      return e.kind == kJournalDirectory && e.path == encoded;
                                    });
      if (!seen && !ctx.journal(JournalEntry::directory(encoded), err)) return false;
    }
    return true;
  }
  const std::wstring parent = parent_of(dir);
  if (parent.empty() || parent == dir) {
    err = format(L"cannot locate parent directory of `%s` (error %lu)", dir.c_str(), GetLastError());
    return false;
  }
  if (!ensure_directory(ctx, parent, err)) return false;
  // Another component may have raced in, re-check before journaling creation.
  const DWORD again = GetFileAttributesW(dir.c_str());
  if (again != INVALID_FILE_ATTRIBUTES) {
    if (again & FILE_ATTRIBUTE_REPARSE_POINT) {
      err = format(L"refusing to traverse reparse point `%s`", dir.c_str());
      return false;
    }
    if (again & FILE_ATTRIBUTE_DIRECTORY) return true;
    err = format(L"`%s` exists and is not a directory", dir.c_str());
    return false;
  }
  // Write-ahead: journal the directory before creating it.
  if (!ctx.journal(JournalEntry::directory(wide_to_utf8(dir)), err)) return false;
  if (!CreateDirectoryW(dir.c_str(), nullptr)) {
    const DWORD code = GetLastError();
    if (code != ERROR_ALREADY_EXISTS) {
      err = file_error(L"creating directory", dir, code);
      return false;
    }
  }
  return true;
}

bool reg_set_journaled(InstallCtx& ctx, uint16_t hive, const std::wstring& key, const std::wstring& value_name,
                       DWORD type, const std::vector<uint8_t>& data, std::wstring& err) {
  if (normalize_reg_key(key).empty()) {
    err = L"registry key must not be empty";
    return false;
  }
  const RegTarget t = target_for(ctx.sandbox(), ctx.sandboxRoot(), hive, key);
  const bool created_key = !reg_key_exists(t);
  const bool created_value = !reg_value_exists(t, value_name);
  if (!ctx.journal(JournalEntry::registry(hive, wide_to_utf8(normalize_reg_key(key)),
                                          wide_to_utf8(value_name), created_value, created_key),
                   err)) {
    return false;
  }
  HKEY hkey = nullptr;
  LONG rc = RegCreateKeyExW(t.root, t.subkey.c_str(), 0, nullptr, REG_OPTION_NON_VOLATILE,
                            KEY_SET_VALUE | KEY_QUERY_VALUE, nullptr, &hkey, nullptr);
  if (rc != ERROR_SUCCESS) {
    err = format(L"cannot open registry key `%s` (error %ld)", t.subkey.c_str(), rc);
    return false;
  }
  rc = RegSetValueExW(hkey, value_ptr(value_name), 0, type, data.empty() ? nullptr : data.data(),
                      static_cast<DWORD>(data.size()));
  RegCloseKey(hkey);
  if (rc != ERROR_SUCCESS) {
    err = format(L"cannot set registry value `%s` (error %ld)", value_name.c_str(), rc);
    return false;
  }
  return true;
}

bool reg_delete_value(const RegTarget& t, const std::wstring& name) {
  HKEY key = nullptr;
  if (RegOpenKeyExW(t.root, t.subkey.c_str(), 0, KEY_SET_VALUE, &key) != ERROR_SUCCESS) return true;
  const LONG rc = RegDeleteValueW(key, value_ptr(name));
  RegCloseKey(key);
  return rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND;
}

bool reg_delete_empty_key(const RegTarget& t) {
  Counts c;
  if (!reg_key_counts(t, c)) return true;
  if (c.subkeys != 0 || c.values != 0) return false;
  const LONG rc = RegDeleteKeyW(t.root, t.subkey.c_str());
  return rc == ERROR_SUCCESS || rc == ERROR_FILE_NOT_FOUND;
}

std::vector<uint8_t> wide_bytes_z(const std::wstring& text, bool double_nul = false) {
  std::vector<uint8_t> out;
  out.reserve(text.size() * 2 + (double_nul ? 4 : 2));
  for (wchar_t c : text) {
    out.push_back(static_cast<uint8_t>(c & 0xFF));
    out.push_back(static_cast<uint8_t>((c >> 8) & 0xFF));
  }
  out.push_back(0);
  out.push_back(0);
  if (double_nul) {
    out.push_back(0);
    out.push_back(0);
  }
  return out;
}

std::vector<uint8_t> dword_bytes(uint32_t v) {
  return {static_cast<uint8_t>(v), static_cast<uint8_t>(v >> 8), static_cast<uint8_t>(v >> 16),
          static_cast<uint8_t>(v >> 24)};
}

// ---------------------------------------------------------------------------
// Payload writes
// ---------------------------------------------------------------------------

class TempWriter {
 public:
  TempWriter() = default;
  ~TempWriter() { close(); }
  TempWriter(const TempWriter&) = delete;
  TempWriter& operator=(const TempWriter&) = delete;

  bool open(const std::wstring& path) { return open_path(path); }

  bool open_path(const std::wstring& path) {
    h_ = CreateFileW(path.c_str(), GENERIC_WRITE, 0, nullptr, CREATE_ALWAYS,
                     FILE_ATTRIBUTE_NORMAL | FILE_FLAG_WRITE_THROUGH, nullptr);
    return h_ != INVALID_HANDLE_VALUE;
  }

  bool write(const uint8_t* data, size_t len) {
    if (!write_all(h_, data, len)) return false;
    return true;
  }

  bool close() {
    if (h_ == INVALID_HANDLE_VALUE) return true;
    bool ok = FlushFileBuffers(h_) != 0;
    if (!CloseHandle(h_)) ok = false;
    h_ = INVALID_HANDLE_VALUE;
    return ok;
  }

  HANDLE handle() const { return h_; }

 private:
  HANDLE h_ = INVALID_HANDLE_VALUE;
};

// True when an existing file cannot be opened for writing because another
// process holds it without sharing write access (a running app image, a file
// locked by an editor). Read-only files are not reported as in use.
bool file_in_use(const std::wstring& path) {
  const DWORD attrs = GetFileAttributesW(path.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES || (attrs & FILE_ATTRIBUTE_DIRECTORY)) return false;
  HANDLE h = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                         OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h != INVALID_HANDLE_VALUE) {
    CloseHandle(h);
    return false;
  }
  return GetLastError() == ERROR_SHARING_VIOLATION;
}

std::wstring leaf_of(const std::wstring& path) {
  size_t end = path.size();
  while (end > 3 && (path[end - 1] == L'\\' || path[end - 1] == L'/')) --end;
  const std::wstring trimmed = path.substr(0, end);
  const size_t pos = trimmed.find_last_of(L"\\/");
  return pos == std::wstring::npos ? trimmed : trimmed.substr(pos + 1);
}

std::wstring write_failure_message(const std::wstring& full, DWORD code, const wchar_t* action) {
  if (code == ERROR_SHARING_VIOLATION || (code == ERROR_ACCESS_DENIED && file_in_use(full))) {
    return format(L"%s is in use by another program. Close it and try again.",
                  leaf_of(full).c_str());
  }
  if (code == ERROR_DISK_FULL || code == ERROR_HANDLE_DISK_FULL) {
    return format(L"The disk is full while %s `%s`. Free up space and try again.", action,
                  full.c_str());
  }
  if (code == ERROR_ACCESS_DENIED) {
    return format(L"Access denied while %s `%s`. Choose another folder or run as administrator.",
                  action, full.c_str());
  }
  return file_error(action, full, code);
}

bool finish_payload(InstallCtx& ctx, const std::wstring& temp, const std::wstring& full, uint64_t size,
                    const std::array<uint8_t, 32>& hash, uint32_t attrs, std::wstring& err) {
  const DWORD existing = GetFileAttributesW(full.c_str());
  const bool exists = existing != INVALID_FILE_ATTRIBUTES;
  if (exists) {
    if (existing & FILE_ATTRIBUTE_REPARSE_POINT) {
      err = format(L"refusing to replace reparse point `%s`", full.c_str());
      DeleteFileW(temp.c_str());
      return false;
    }
    if (existing & FILE_ATTRIBUTE_DIRECTORY) {
      err = format(L"cannot replace directory `%s` with a file", full.c_str());
      DeleteFileW(temp.c_str());
      return false;
    }
  }
  // Upgrades keep the file being replaced until the install commits, so a
  // cancel, a failure or an abrupt exit restores the previous version. The
  // restore entry is journaled before the backup rename (write-ahead) and
  // before the file entry so reverse rollback deletes the new file first and
  // then moves the backup back into place.
  std::wstring backup;
  if (exists) {
    backup = full + L".xwi-bak-" + std::to_wstring(GetCurrentProcessId());
    if (!ctx.journal(JournalEntry::restore(wide_to_utf8(full), wide_to_utf8(backup)), err)) {
      DeleteFileW(temp.c_str());
      return false;
    }
    clear_readonly(full);
    if (!MoveFileExW(full.c_str(), backup.c_str(), MOVEFILE_WRITE_THROUGH)) {
      const DWORD code = GetLastError();
      err = write_failure_message(full, code, L"replacing");
      DeleteFileW(temp.c_str());
      return false;
    }
  }
  if (!ctx.journal(JournalEntry::file(wide_to_utf8(full), size, hash), err)) {
    DeleteFileW(temp.c_str());
    return false;
  }
  if (!MoveFileExW(temp.c_str(), full.c_str(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) {
    const DWORD code = GetLastError();
    err = write_failure_message(full, code, L"moving payload file into");
    DeleteFileW(temp.c_str());
    return false;
  }
  if (!apply_attrs(full, attrs, err)) return false;
  return true;
}

bool write_payload_archive(InstallCtx& ctx, const Op& op, const ArchiveEntry& entry, const std::wstring& full,
                           std::wstring& err) {
  const std::wstring temp = full + L".xwi-tmp-" + std::to_wstring(GetCurrentProcessId());
  TempWriter writer;
  if (!writer.open(temp)) {
    err = file_error(L"creating temporary file", temp, GetLastError());
    return false;
  }
  bool sink_ok = true;
  std::wstring sink_err;
  bool cancel_seen = false;
  uint64_t written = 0;
  uint64_t last_file_report = 0;
  const uint64_t file_size =
      ctx.archive && ctx.archive->entry(op.file_id) ? ctx.archive->entry(op.file_id)->size : 0;
  const auto report_file = [&]() {
    if (!ctx.progress.file || file_size == 0) return;
    const uint64_t step = std::max<uint64_t>(1, file_size / 40);
    if (written == 0 || written == file_size || written - last_file_report >= step) {
      last_file_report = written;
      ctx.progress.file(utf8_to_wide(op.path),
                        std::clamp(static_cast<float>(static_cast<double>(written) /
                                                      static_cast<double>(file_size)),
                                   0.0f, 1.0f));
    }
  };
  report_file();
  const auto sink = [&](const uint8_t* data, size_t len) -> bool {
    if (ctx.cancelled()) {
      cancel_seen = true;
      sink_ok = false;
      return false;
    }
    if (!writer.write(data, len)) {
      sink_ok = false;
      const DWORD code = GetLastError();
      sink_err = (code == ERROR_DISK_FULL || code == ERROR_HANDLE_DISK_FULL)
                     ? format(L"The disk is full while writing `%s`. Free up space and try again.",
                              temp.c_str())
                     : file_error(L"writing temporary file", temp, code);
      return false;
    }
    if (ctx.progress.bytes && ctx.totalWork > 0) {
      written += len;
      const uint64_t within = std::min<uint64_t>(written, ctx.opWeight);
      const float f = static_cast<float>(
          static_cast<double>(ctx.doneWork + within) / static_cast<double>(ctx.totalWork));
      if (f - ctx.lastByteFraction >= 0.002f || f >= 1.0f) {
        ctx.lastByteFraction = f;
        ctx.progress.bytes(std::clamp(f, 0.0f, 1.0f));
      }
    }
    report_file();
    return true;
  };
  std::array<uint8_t, 32> hash{};
  uint64_t size = 0;
  const bool ok = ctx.archive->extract(op.file_id, sink, hash, size, err);
  if (!ok) {
    writer.close();
    DeleteFileW(temp.c_str());
    if (!sink_ok && !sink_err.empty()) err = sink_err;
    else if (cancel_seen) err = L"cancelled";
    return false;
  }
  if (!writer.close()) {
    err = format(L"flushing `%s` failed", temp.c_str());
    DeleteFileW(temp.c_str());
    return false;
  }
  return finish_payload(ctx, temp, full, size, hash, op.attrs | entry.attrs, err);
}

bool write_payload_dev(InstallCtx& ctx, const Op& op, const std::wstring& full, std::wstring& err) {
  const std::wstring source = join_install_path(ctx.opts.payloadRoot, op.path);
  HANDLE in = CreateFileW(source.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                          nullptr, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (in == INVALID_HANDLE_VALUE) {
    err = file_error(L"opening dev payload source", source, GetLastError());
    return false;
  }
  const std::wstring temp = full + L".xwi-tmp-" + std::to_wstring(GetCurrentProcessId());
  TempWriter writer;
  if (!writer.open(temp)) {
    const DWORD code = GetLastError();
    CloseHandle(in);
    err = file_error(L"creating temporary file", temp, code);
    return false;
  }
  Blake3 hasher;
  uint64_t total = 0;
  std::vector<uint8_t> buf(1 << 16);
  bool ok = true;
  LARGE_INTEGER file_len{};
  const uint64_t dev_size = GetFileSizeEx(in, &file_len) && file_len.QuadPart > 0
                                ? static_cast<uint64_t>(file_len.QuadPart)
                                : 0;
  if (ctx.progress.file) ctx.progress.file(utf8_to_wide(op.path), 0.0f);
  while (true) {
    if (ctx.cancelled()) {
      err = L"cancelled";
      ok = false;
      break;
    }
    DWORD got = 0;
    if (!ReadFile(in, buf.data(), static_cast<DWORD>(buf.size()), &got, nullptr)) {
      err = file_error(L"reading dev payload", source, GetLastError());
      ok = false;
      break;
    }
    if (got == 0) break;
    hasher.update(buf.data(), got);
    total += got;
    if (!writer.write(buf.data(), got)) {
      err = file_error(L"writing temporary file", temp, GetLastError());
      ok = false;
      break;
    }
  }
  CloseHandle(in);
  if (ctx.progress.file && dev_size > 0) {
    ctx.progress.file(utf8_to_wide(op.path),
                      std::clamp(static_cast<float>(static_cast<double>(total) /
                                                    static_cast<double>(dev_size)),
                                 0.0f, 1.0f));
  }
  if (ok && !writer.close()) {
    err = format(L"flushing `%s` failed", temp.c_str());
    ok = false;
  }
  if (ok) writer.close();
  if (!ok) {
    DeleteFileW(temp.c_str());
    return false;
  }
  const auto hash = hasher.finalize();
  return finish_payload(ctx, temp, full, total, hash, op.attrs, err);
}

// ---------------------------------------------------------------------------
// Ops
// ---------------------------------------------------------------------------

bool do_create_dir(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const std::wstring full = join_install_path(ctx.installDir, op.path);
  if (!ensure_directory(ctx, full, err, true)) return false;
  if (op.attrs != 0) {
    const DWORD a = win_attrs(op.attrs);
    SetFileAttributesW(full.c_str(), a == 0 ? FILE_ATTRIBUTE_NORMAL : a);
  }
  return true;
}

bool do_write_file(InstallCtx& ctx, const Op& op, std::wstring& err) {
  if (op.option_id != 0) {
    const bool enabled = ctx.opts.option_enabled
                             ? ctx.opts.option_enabled(op.option_id)
                             : (op.flags & kOpFlagComponentDefaultOn) != 0;
    if (!enabled) return true;  // component toggled off (Customize, or default_on = false)
  }
  const std::wstring full = join_install_path(ctx.installDir, op.path);
  const std::wstring parent = parent_of(full);
  if (!ensure_directory(ctx, parent, err, true)) return false;
  if (ctx.opts.devPreview) return write_payload_dev(ctx, op, full, err);
  const ArchiveEntry* entry = ctx.archive ? ctx.archive->entry(op.file_id) : nullptr;
  if (!entry || entry->path != op.path) {
    err = format(L"payload file_id %u does not match `%hs`", op.file_id, op.path.c_str());
    return false;
  }
  return write_payload_archive(ctx, op, *entry, full, err);
}

bool do_delete_file(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const std::wstring full = join_install_path(ctx.installDir, op.path);
  const DWORD attrs = GetFileAttributesW(full.c_str());
  if (attrs == INVALID_FILE_ATTRIBUTES) {
    if (op.flags & kOpFlagAllowMissing) return true;
    err = format(L"cannot delete missing file `%s`", full.c_str());
    return false;
  }
  if (attrs & FILE_ATTRIBUTE_DIRECTORY) {
    err = format(L"cannot delete directory `%s` with a file-delete op", full.c_str());
    return false;
  }
  if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) {
    err = format(L"refusing to delete reparse point `%s`", full.c_str());
    return false;
  }
  // Write-ahead: journal a restore entry and rename the target aside before
  // deleting, so a later failure (or abrupt exit) rolls the file back into
  // place instead of losing it. The rename itself performs the deletion;
  // committed cleanup removes the backup and drops the restore entry.
  const std::wstring backup = full + L".xwi-bak-" + std::to_wstring(GetCurrentProcessId());
  if (!ctx.journal(JournalEntry::restore(wide_to_utf8(full), wide_to_utf8(backup)), err)) {
    return false;
  }
  clear_readonly(full);
  // A stale backup from an earlier op in this run (same pid suffix) must not
  // block the rename; the newest pre-delete bytes are the ones rollback needs.
  clear_readonly(backup);
  DeleteFileW(backup.c_str());
  if (!MoveFileExW(full.c_str(), backup.c_str(), MOVEFILE_WRITE_THROUGH)) {
    err = file_error(L"deleting", full, GetLastError());
    return false;
  }
  return true;
}

bool do_reg_set(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const std::wstring key = utf8_to_wide(op.key);
  const std::wstring name = utf8_to_wide(op.value_name);
  DWORD type = REG_SZ;
  switch (op.reg_type) {
    case 0: type = REG_SZ; break;
    case 1: type = REG_EXPAND_SZ; break;
    case 2: type = REG_DWORD; break;
    case 3: type = REG_QWORD; break;
    case 4: type = REG_BINARY; break;
    case 5: type = REG_MULTI_SZ; break;
    default:
      err = format(L"REG_SET has unknown registry type %u", static_cast<unsigned>(op.reg_type));
      return false;
  }
  if (op.reg_type == 2 && op.data.size() != 4) {
    err = L"REG_SET REG_DWORD data must be 4 bytes";
    return false;
  }
  if (op.reg_type == 3 && op.data.size() != 8) {
    err = L"REG_SET REG_QWORD data must be 8 bytes";
    return false;
  }
  return reg_set_journaled(ctx, op.hive, key, name, type, op.data, err);
}

bool do_reg_delete(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const RegTarget t = target_for(ctx.sandbox(), ctx.sandboxRoot(), op.hive, utf8_to_wide(op.key));
  if (op.flags & kOpFlagDeleteKey) {
    if (normalize_reg_key(utf8_to_wide(op.key)).empty()) {
      err = L"REG_DELETE cannot delete a registry root";
      return false;
    }
    const LONG rc = RegDeleteTreeW(t.root, t.subkey.c_str());
    if (rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND && rc != ERROR_PATH_NOT_FOUND) {
      err = format(L"cannot delete registry key `%s` (error %ld)", t.subkey.c_str(), rc);
      return false;
    }
    return true;
  }
  if (!reg_delete_value(t, utf8_to_wide(op.value_name))) {
    err = format(L"cannot delete registry value `%s`", utf8_to_wide(op.value_name).c_str());
    return false;
  }
  return true;
}

bool resolve_shortcut_dir(InstallCtx& ctx, uint16_t location, std::wstring& dir, std::wstring& err) {
  if (ctx.sandbox()) {
    const wchar_t* sub = location == 0 ? L"desktop" : (location == 1 ? L"start-menu" : L"startup");
    const std::wstring base = join_abs(ctx.sandboxRoot(), L"shortcuts");
    if (!ensure_directory(ctx, base, err, true)) return false;
    dir = join_abs(base, sub);
    return ensure_directory(ctx, dir, err, true);
  }
  KNOWNFOLDERID id = FOLDERID_Desktop;
  if (location == 1) id = FOLDERID_Programs;
  else if (location == 2) id = FOLDERID_Startup;
  PWSTR raw = nullptr;
  const HRESULT hr = SHGetKnownFolderPath(id, 0, nullptr, &raw);
  if (FAILED(hr) || !raw) {
    err = format(L"cannot locate shell folder for shortcut (HRESULT %08lX)", static_cast<unsigned long>(hr));
    if (raw) CoTaskMemFree(raw);
    return false;
  }
  dir = raw;
  CoTaskMemFree(raw);
  return true;
}

std::wstring resolve_icon_ref(const std::wstring& icon, const std::wstring& install_dir, int& index) {
  index = 0;
  if (icon.empty()) return std::wstring();
  std::wstring path = icon;
  const size_t comma = path.find_last_of(L',');
  if (comma != std::wstring::npos) {
    const std::wstring tail = path.substr(comma + 1);
    wchar_t* end = nullptr;
    const long n = wcstol(tail.c_str(), &end, 10);
    if (end && *end == L'\0' && !tail.empty()) {
      index = static_cast<int>(n);
      path = path.substr(0, comma);
    }
  }
  if (!is_absolute_w(path)) path = join_install_path(install_dir, wide_to_utf8(path));
  return path;
}

bool do_shortcut(InstallCtx& ctx, const Op& op, std::wstring& err) {
  if (op.option_id != 0) {
    const bool enabled = ctx.opts.option_enabled
                             ? ctx.opts.option_enabled(op.option_id)
                             : (op.flags & kOpFlagOptionDefaultOn) != 0;
    if (!enabled) return true;  // user unchecked it on Options (or default_on = false)
  }
  const std::string lnk_name = op.name + ".lnk";
  if (!is_safe_bare_name(lnk_name)) {
    err = format(L"shortcut name `%hs` is not a safe file name", op.name.c_str());
    return false;
  }
  std::wstring dir;
  if (!resolve_shortcut_dir(ctx, op.location, dir, err)) return false;
  const std::wstring full = join_abs(dir, utf8_to_wide(lnk_name));
  const std::wstring target = join_install_path(ctx.installDir, op.target);
  const std::wstring args = utf8_to_wide(op.args);
  const std::wstring aumid = utf8_to_wide(op.aumid);
  const std::wstring icon = utf8_to_wide(op.icon);

  const HRESULT co = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  const bool co_init = SUCCEEDED(co);
  struct CoGuard {
    bool init;
    ~CoGuard() {
      if (init) CoUninitialize();
    }
  } guard{co_init};

  ComPtr<IShellLinkW> link;
  HRESULT hr = CoCreateInstance(CLSID_ShellLink, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&link));
  if (FAILED(hr)) {
    err = format(L"cannot create shell link (HRESULT %08lX)", static_cast<unsigned long>(hr));
    return false;
  }
  link->SetPath(target.c_str());
  link->SetArguments(args.c_str());
  link->SetWorkingDirectory(ctx.installDir.c_str());
  link->SetDescription(utf8_to_wide(ctx.plan->meta.name).c_str());
  if (!icon.empty()) {
    int icon_index = 0;
    const std::wstring icon_path = resolve_icon_ref(icon, ctx.installDir, icon_index);
    if (!icon_path.empty()) link->SetIconLocation(icon_path.c_str(), icon_index);
  }
  if (!aumid.empty()) {
    ComPtr<IPropertyStore> store;
    if (SUCCEEDED(link.As(&store))) {
      PROPVARIANT pv;
      PropVariantInit(&pv);
      if (SUCCEEDED(InitPropVariantFromString(aumid.c_str(), &pv))) {
        store->SetValue(PKEY_AppUserModel_ID, pv);
        store->Commit();
      }
      PropVariantClear(&pv);
    }
  }
  // Upgrades: keep an existing shortcut so rollback restores it instead of
  // leaving the old install without its Start menu/desktop entry.
  {
    const DWORD existing = GetFileAttributesW(full.c_str());
    if (existing != INVALID_FILE_ATTRIBUTES && !(existing & FILE_ATTRIBUTE_DIRECTORY) &&
        !(existing & FILE_ATTRIBUTE_REPARSE_POINT)) {
      const std::wstring backup = full + L".xwi-bak-" + std::to_wstring(GetCurrentProcessId());
      if (CopyFileW(full.c_str(), backup.c_str(), FALSE)) {
        if (!ctx.journal(JournalEntry::restore(wide_to_utf8(full), wide_to_utf8(backup)), err)) {
          DeleteFileW(backup.c_str());
          return false;
        }
      }
    }
  }
  // Write-ahead: record the shortcut path before creating the file.
  if (!ctx.journal(JournalEntry::shortcut(wide_to_utf8(full)), err)) return false;
  ComPtr<IPersistFile> persist;
  hr = link.As(&persist);
  if (FAILED(hr)) {
    err = L"shell link does not expose IPersistFile";
    return false;
  }
  clear_readonly(full);
  hr = persist->Save(full.c_str(), TRUE);
  if (FAILED(hr)) {
    DeleteFileW(full.c_str());
    err = format(L"cannot save shortcut `%s` (HRESULT %08lX)", full.c_str(), static_cast<unsigned long>(hr));
    return false;
  }
  return true;
}

// `${INSTALLDIR}` expands to the resolved install directory in command and
// environment strings; `%VAR%` expansion is delegated to expand_vars.
std::wstring expand_command(const std::wstring& text, const std::wstring& install_dir) {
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
  bool missing = false;
  return expand_vars(out, &missing);
}

bool do_env_set(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const std::wstring name = utf8_to_wide(op.env_name);
  std::wstring value = expand_command(utf8_to_wide(op.env_value), ctx.installDir);
  if (name.empty()) {
    err = L"ENV_SET name must not be empty";
    return false;
  }
  const uint16_t hive = op.env_scope == 1 ? 1 : 0;
  const std::wstring key = op.env_scope == 1 ? L"SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"
                                             : L"Environment";
  const bool is_path = lower_wide(name) == L"path";
  if ((op.flags & kOpFlagAppendPath) && is_path) {
    const RegTarget t = target_for(ctx.sandbox(), ctx.sandboxRoot(), hive, key);
    HKEY hkey = nullptr;
    if (RegOpenKeyExW(t.root, t.subkey.c_str(), 0, KEY_READ, &hkey) == ERROR_SUCCESS) {
      DWORD type = 0;
      DWORD bytes = 0;
      if (RegQueryValueExW(hkey, name.c_str(), nullptr, &type, nullptr, &bytes) == ERROR_SUCCESS &&
          bytes > 0 && (type == REG_SZ || type == REG_EXPAND_SZ)) {
        std::vector<uint8_t> raw(bytes + 2, 0);
        DWORD got = bytes;
        if (RegQueryValueExW(hkey, name.c_str(), nullptr, &type, raw.data(), &got) == ERROR_SUCCESS) {
          std::wstring existing(reinterpret_cast<const wchar_t*>(raw.data()), got / 2);
          while (!existing.empty() && existing.back() == L'\0') existing.pop_back();
          // Append only when the exact entry is not already present.
          bool present = false;
          size_t start = 0;
          while (start <= existing.size()) {
            const size_t semi = existing.find(L';', start);
            const std::wstring item = existing.substr(start, semi == std::wstring::npos ? std::wstring::npos : semi - start);
            if (!item.empty() && item == value) {
              present = true;
              break;
            }
            if (semi == std::wstring::npos) break;
            start = semi + 1;
          }
          if (present || existing.empty()) {
            if (present) {
              RegCloseKey(hkey);
              return true;
            }
          } else if (!value.empty()) {
            value = existing + L";" + value;
          }
        }
      }
      RegCloseKey(hkey);
    }
  }
  const std::vector<uint8_t> data = wide_bytes_z(value);
  const DWORD type = is_path ? REG_EXPAND_SZ : REG_SZ;
  if (!reg_set_journaled(ctx, hive, key, name, type, data, err)) return false;
  DWORD_PTR result = 0;
  SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, reinterpret_cast<LPARAM>(L"Environment"),
                      SMTO_ABORTIFHUNG, 1000, &result);
  return true;
}

// Sum of the uncompressed payload bytes the archive will write. Used for the
// free-space preflight and the Apps & Features `EstimatedSize` value.
uint64_t payload_bytes(const Archive* archive) {
  if (!archive) return 0;
  uint64_t total = 0;
  for (size_t i = 0; i < archive->entry_count(); ++i) {
    const ArchiveEntry* e = archive->entry(static_cast<uint32_t>(i));
    if (e) total += e->size;
  }
  return total;
}

bool register_arp(InstallCtx& ctx, std::wstring& err) {
  if (ctx.plan->meta.flags & kMetaFlagNoArp) return true;
  const uint16_t hive = ctx.scope == kScopeMachine ? 1 : 0;
  const std::wstring key =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\" + utf8_to_wide(ctx.plan->meta.app_id);
  const std::wstring name = utf8_to_wide(ctx.plan->meta.name);
  const std::wstring version = utf8_to_wide(ctx.plan->meta.version);
  const std::wstring publisher = utf8_to_wide(ctx.plan->meta.publisher);
  const std::wstring icon = utf8_to_wide(ctx.data.icon);
  const std::wstring install_location = ctx.installDir;
  const std::wstring unins = join_abs(ctx.installDir, L"unins000.exe");

  // Reinstalls own this app's ARP key fresh. Dropping the old key first makes
  // every value (and the key itself) created-and-journaled by this run, so a
  // later uninstall removes the entry instead of leaving the previous values
  // behind. The key belongs to this app id, so no unrelated data is removed.
  {
    const RegTarget arp = target_for(ctx.sandbox(), ctx.sandboxRoot(), hive, key);
    RegDeleteTreeW(arp.root, arp.subkey.c_str());
  }

  const auto set_str = [&](const wchar_t* value_name, const std::wstring& value) -> bool {
    return reg_set_journaled(ctx, hive, key, value_name, REG_SZ, wide_bytes_z(value), err);
  };
  if (!set_str(L"DisplayName", name)) return false;
  if (!set_str(L"DisplayVersion", version)) return false;
  if (!set_str(L"Publisher", publisher)) return false;
  if (!set_str(L"InstallLocation", install_location)) return false;
  if (!set_str(L"UninstallString", L"\"" + unins + L"\"")) return false;
  if (!set_str(L"QuietUninstallString", L"\"" + unins + L"\" /S")) return false;
  if (!set_str(L"DisplayIcon", icon)) return false;
  if (!ctx.plan->meta.url.empty()) {
    if (!set_str(L"URLInfoAbout", utf8_to_wide(ctx.plan->meta.url))) return false;
  }
  if (!ctx.plan->meta.help_url.empty()) {
    if (!set_str(L"HelpLink", utf8_to_wide(ctx.plan->meta.help_url))) return false;
  }
  const uint64_t bytes = payload_bytes(ctx.archive);
  if (bytes > 0) {
    const uint32_t kb = static_cast<uint32_t>(std::min<uint64_t>((bytes + 1023) / 1024, 0xFFFFFFFFu));
    if (!reg_set_journaled(ctx, hive, key, L"EstimatedSize", REG_DWORD, dword_bytes(kb), err)) {
      return false;
    }
  }
  SYSTEMTIME now{};
  GetLocalTime(&now);
  const std::wstring install_date = format(L"%04u%02u%02u", now.wYear, now.wMonth, now.wDay);
  if (!set_str(L"InstallDate", install_date)) return false;
  // Modify opens the uninstaller's maintenance scene (scene 6), from which
  // repair delegates back to a Setup program carrying the archive.
  if (!set_str(L"ModifyPath", L"\"" + unins + L"\" --repair")) return false;
  // Ensure the key is created even when every string value is empty.
  return true;
}

}  // namespace

// ---------------------------------------------------------------------------
// Scope and elevation
// ---------------------------------------------------------------------------

bool is_elevated() {
  HANDLE token = nullptr;
  if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return false;
  TOKEN_ELEVATION elevation{};
  DWORD size = sizeof(elevation);
  bool elevated = false;
  if (GetTokenInformation(token, TokenElevation, &elevation, sizeof(elevation), &size)) {
    elevated = elevation.TokenIsElevated != 0;
  }
  CloseHandle(token);
  return elevated;
}

uint16_t resolve_scope(const Plan& plan, const InstallOptions& options) {
  if (options.currentUser) return kScopePerUser;
  if (options.allUsers) return kScopeMachine;
  if (plan.meta.scope == kScopeMachine) return kScopeMachine;
  if (plan.meta.scope == kScopeAuto) return is_elevated() ? kScopeMachine : kScopePerUser;
  return kScopePerUser;
}

bool needs_elevation(const Plan& plan, const InstallOptions& options) {
  if (options.sandbox || options.devPreview) return false;
  return resolve_scope(plan, options) == kScopeMachine && !is_elevated();
}

bool relaunch_elevated(DWORD& child_exit_code, bool& cancelled) {
  cancelled = false;
  child_exit_code = 0;
  std::wstring cmd = GetCommandLineW();
  // Skip argv[0] (quoted or unquoted) to obtain the parameter tail.
  size_t pos = 0;
  while (pos < cmd.size() && (cmd[pos] == L' ' || cmd[pos] == L'\t')) ++pos;
  if (pos < cmd.size() && cmd[pos] == L'"') {
    ++pos;
    while (pos < cmd.size() && cmd[pos] != L'"') ++pos;
    if (pos < cmd.size()) ++pos;
  } else {
    while (pos < cmd.size() && cmd[pos] != L' ' && cmd[pos] != L'\t') ++pos;
  }
  const std::wstring params = pos < cmd.size() ? cmd.substr(pos) : std::wstring();
  const std::wstring exe = exe_path();
  SHELLEXECUTEINFOW sei{};
  sei.cbSize = sizeof(sei);
  sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
  sei.lpVerb = L"runas";
  sei.lpFile = exe.c_str();
  sei.lpParameters = params.empty() ? nullptr : params.c_str();
  sei.nShow = SW_SHOWNORMAL;
  if (!ShellExecuteExW(&sei)) {
    const DWORD code = GetLastError();
    if (code == ERROR_CANCELLED) {
      cancelled = true;
      return false;
    }
    log_line(format(L"elevation failed (error %lu)", code));
    return false;
  }
  if (sei.hProcess) {
    WaitForSingleObject(sei.hProcess, INFINITE);
    DWORD code = 1603;
    GetExitCodeProcess(sei.hProcess, &code);
    CloseHandle(sei.hProcess);
    child_exit_code = code;
  }
  return true;
}

// ---------------------------------------------------------------------------
// Environment variables and module path
// ---------------------------------------------------------------------------

std::wstring exe_path() {
  DWORD cap = 520;
  while (cap < (1u << 20)) {
    std::wstring buf(cap, L'\0');
    const DWORD n = GetModuleFileNameW(nullptr, buf.data(), cap);
    if (n == 0) return std::wstring();
    if (n < cap - 1) {
      buf.resize(n);
      return buf;
    }
    cap *= 2;
  }
  return std::wstring();
}

std::wstring expand_vars(const std::wstring& text, bool* missing) {
  if (missing) *missing = false;
  std::wstring out;
  out.reserve(text.size());
  size_t i = 0;
  const auto lookup = [&](const std::wstring& name, std::wstring& value) -> bool {
    if (name.empty()) return false;
    DWORD need = GetEnvironmentVariableW(name.c_str(), nullptr, 0);
    if (need == 0) {
      if (GetLastError() == ERROR_ENVVAR_NOT_FOUND) return false;
      value.clear();
      return true;  // defined but empty
    }
    value.assign(need, L'\0');
    const DWORD got = GetEnvironmentVariableW(name.c_str(), value.data(), need);
    if (got == 0) return false;
    value.resize(got);
    return true;
  };
  while (i < text.size()) {
    if (text[i] == L'$' && i + 1 < text.size() && text[i + 1] == L'{') {
      const size_t close = text.find(L'}', i + 2);
      if (close != std::wstring::npos) {
        const std::wstring name = text.substr(i + 2, close - (i + 2));
        std::wstring value;
        if (lookup(name, value)) {
          out += value;
        } else {
          if (missing) *missing = true;
          out.append(text, i, close + 1 - i);
        }
        i = close + 1;
        continue;
      }
    }
    if (text[i] == L'%') {
      const size_t close = text.find(L'%', i + 1);
      if (close != std::wstring::npos && close > i + 1) {
        const std::wstring name = text.substr(i + 1, close - (i + 1));
        std::wstring value;
        if (lookup(name, value)) {
          out += value;
        } else {
          if (missing) *missing = true;
          out.append(text, i, close + 1 - i);
        }
        i = close + 1;
        continue;
      }
    }
    out.push_back(text[i]);
    ++i;
  }
  return out;
}

namespace {

std::wstring resolve_install_dir(const Plan& plan, const InstallOptions& options, bool& ok, std::wstring& err) {
  ok = false;
  if (options.sandbox) {
    if (options.sandboxRoot.empty()) {
      err = L"sandbox mode requires --root <dir>";
      return std::wstring();
    }
    ok = true;
    return join_abs(strip_trailing_seps(options.sandboxRoot), L"install");
  }
  if (options.devPreview) {
    if (options.payloadRoot.empty()) {
      err = L"dev preview mode requires --root <payload>";
      return std::wstring();
    }
    ok = true;
    return join_abs(strip_trailing_seps(options.payloadRoot), L".xwi-dev-install");
  }
  std::wstring dir;
  if (!options.installDirOverride.empty()) {
    dir = options.installDirOverride;
  } else {
    bool missing = false;
    dir = expand_vars(utf8_to_wide(plan.meta.install_dir), &missing);
    if (missing) {
      err = format(L"install_dir `%hs` uses an undefined environment variable", plan.meta.install_dir.c_str());
      return std::wstring();
    }
  }
  dir = strip_trailing_seps(dir);
  if (dir.empty()) {
    err = L"install directory is empty";
    return std::wstring();
  }
  if (!is_absolute_w(dir)) {
    err = format(L"install directory `%s` is not an absolute path", dir.c_str());
    return std::wstring();
  }
  dir = strip_trailing_seps(full_path_w(dir));
  ok = true;
  return dir;
}

std::wstring preflight_problem(const std::wstring& dir, uint64_t bytes_needed) {
  if (dir.size() >= 32000) {
    return L"The install folder path is too long.";
  }
  DWORD attrs = GetFileAttributesW(dir.c_str());
  if (attrs != INVALID_FILE_ATTRIBUTES && !(attrs & FILE_ATTRIBUTE_DIRECTORY)) {
    return format(L"`%s` is a file, not a folder.", dir.c_str());
  }
  // Find the nearest existing ancestor and verify that we can add entries to
  // it. Opening with FILE_ADD_FILE checks write permission without creating a
  // probe file or leaving anything behind.
  std::wstring probe = dir;
  attrs = INVALID_FILE_ATTRIBUTES;
  while (!probe.empty()) {
    attrs = GetFileAttributesW(probe.c_str());
    if (attrs != INVALID_FILE_ATTRIBUTES) break;
    const std::wstring parent = parent_of(probe);
    if (parent.empty() || parent == probe) break;
    probe = parent;
  }
  if (!probe.empty() && attrs != INVALID_FILE_ATTRIBUTES) {
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) {
      return format(L"`%s` is a link or reparse point. Choose a normal folder.", probe.c_str());
    }
    if (!(attrs & FILE_ATTRIBUTE_DIRECTORY)) {
      return format(L"`%s` is not a folder.", probe.c_str());
    }
    HANDLE handle = CreateFileW(probe.c_str(), FILE_ADD_FILE, FILE_SHARE_READ | FILE_SHARE_WRITE,
                                nullptr, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, nullptr);
    if (handle == INVALID_HANDLE_VALUE) {
      const DWORD code = GetLastError();
      if (code == ERROR_ACCESS_DENIED) {
        return format(L"You do not have permission to write to `%s`.", probe.c_str());
      }
    } else {
      CloseHandle(handle);
    }
  }
  if (bytes_needed > 0) {
    wchar_t volume[MAX_PATH]{};
    if (GetVolumePathNameW(dir.c_str(), volume, MAX_PATH)) {
      ULARGE_INTEGER free_bytes{};
      ULARGE_INTEGER total_bytes{};
      ULARGE_INTEGER total_free{};
      if (GetDiskFreeSpaceExW(volume, &free_bytes, &total_bytes, &total_free)) {
        const uint64_t reserve = 64ull * 1024 * 1024;
        if (free_bytes.QuadPart < bytes_needed + reserve) {
          return format(L"Not enough free space on %s. Need %llu MB, only %llu MB available.",
                        volume, (bytes_needed + reserve) / (1024ull * 1024ull),
                        static_cast<unsigned long long>(free_bytes.QuadPart) / (1024ull * 1024ull));
        }
      }
    }
  }
  return std::wstring();
}


void apply_uninstall_entry(const JournalEntry& e, bool sandbox, const std::wstring& sandbox_root,
                           const std::wstring& skip_a, const std::wstring& skip_b) {
  switch (e.kind) {
    case kJournalFile:
    case kJournalShortcut: {
      const std::wstring path = utf8_to_wide(e.path);
      if ((!skip_a.empty() && _wcsicmp(path.c_str(), skip_a.c_str()) == 0) ||
          (!skip_b.empty() && _wcsicmp(path.c_str(), skip_b.c_str()) == 0)) {
        return;
      }
      delete_file_force(path);
      break;
    }
    case kJournalDirectory:
      remove_dir_if_empty(utf8_to_wide(e.path));
      break;
    case kJournalRestore: {
      // Restore a file replaced by an upgrade. A missing backup means the
      // replace never happened (or already committed), so leave the file.
      const std::wstring original = utf8_to_wide(e.path);
      const std::wstring backup = utf8_to_wide(e.backup);
      if (GetFileAttributesW(backup.c_str()) == INVALID_FILE_ATTRIBUTES) break;
      // skip_a is the running uninstaller itself (cannot be replaced); skip_b
      // is the new dat, but an old dat backup must be restored over it.
      if (!skip_a.empty() && _wcsicmp(original.c_str(), skip_a.c_str()) == 0) {
        // The running uninstaller cannot replace itself; drop the stale
        // backup so no .xwi-bak file is left behind.
        DeleteFileW(backup.c_str());
        break;
      }
      clear_readonly(original);
      delete_file_force(original);
      clear_readonly(backup);
      MoveFileExW(backup.c_str(), original.c_str(),
                  MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH);
      break;
    }
    case kJournalRegistry: {
      const RegTarget t = target_for(sandbox, sandbox_root, e.hive, utf8_to_wide(e.key));
      if (e.created_value) {
        reg_delete_value(t, utf8_to_wide(e.value_name));
      }
      if (e.created_key) {
        if (sandbox) {
          RegTarget cur = t;
          const std::wstring keep = L"Software\\xwi-sandbox";
          while (cur.subkey.size() > keep.size()) {
            Counts counts;
            if (!reg_key_counts(cur, counts) || counts.subkeys != 0 || counts.values != 0) break;
            if (RegDeleteKeyW(cur.root, cur.subkey.c_str()) != ERROR_SUCCESS) break;
            const size_t pos = cur.subkey.find_last_of(L'\\');
            if (pos == std::wstring::npos) break;
            cur.subkey.resize(pos);
          }
          // Remove the shared sandbox root too when it is empty, so routing
          // every sandbox key through HKCU leaves no orphaned registry key.
          if (cur.subkey == keep) {
            Counts counts;
            if (reg_key_counts(cur, counts) && counts.subkeys == 0 && counts.values == 0) {
              RegDeleteKeyW(cur.root, cur.subkey.c_str());
            }
          }
        } else {
          reg_delete_empty_key(t);
        }
      }
      break;
    }
    default:
      break;
  }
}

void rollback_journal(const UninstallData& data, bool sandbox, const std::wstring& sandbox_root,
                      const std::wstring& skip_a, const std::wstring& skip_b, const Progress& progress) {
  const size_t total = data.journal.size();
  for (size_t i = 0; i < total; ++i) {
    const JournalEntry& e = data.journal[total - 1 - i];
    apply_uninstall_entry(e, sandbox, sandbox_root, skip_a, skip_b);
    if (total > 0) report(progress, 4, static_cast<float>(i + 1) / static_cast<float>(total));
  }
}

}  // namespace

// ---------------------------------------------------------------------------
// Preflight, prerequisites and file associations
// ---------------------------------------------------------------------------

uint32_t windows_build_number() {
  using Fn = LONG(WINAPI*)(PRTL_OSVERSIONINFOW);
  HMODULE ntdll = GetModuleHandleW(L"ntdll.dll");
  auto fn = ntdll ? reinterpret_cast<Fn>(GetProcAddress(ntdll, "RtlGetVersion")) : nullptr;
  if (!fn) return 0;
  RTL_OSVERSIONINFOW info{};
  info.dwOSVersionInfoSize = sizeof(info);
  if (fn(&info) != 0) return 0;
  return info.dwBuildNumber;
}

std::wstring preflight_build(const Plan& plan) {
  if (plan.meta.min_windows_build == 0) return std::wstring();
  const uint32_t actual = windows_build_number();
  if (actual == 0) return L"Could not determine this PC's Windows build number.";
  if (actual >= plan.meta.min_windows_build) return std::wstring();
  return format(L"This app needs Windows build %lu or newer (this PC has build %lu).",
                static_cast<unsigned long>(plan.meta.min_windows_build),
                static_cast<unsigned long>(actual));
}

// PREREQ ops run before any directory, file or registry change.
std::wstring run_prereqs(const Plan& plan, const InstallOptions& options,
                         const std::wstring& install_dir, const Progress& progress,
                         bool& reboot_recommended) {
  reboot_recommended = false;
  for (const Op& op : plan.ops) {
    if (op.code != kOpPrereq) continue;
    const std::wstring cmd = expand_command(utf8_to_wide(op.command_line), install_dir);
    log_line(L"install: prerequisite: " + cmd);
    STARTUPINFOW si{};
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi{};
    std::vector<wchar_t> mutable_cmd(cmd.begin(), cmd.end());
    mutable_cmd.push_back(L'\0');
    const DWORD flags = options.silent ? CREATE_NO_WINDOW : 0;
    if (!CreateProcessW(nullptr, mutable_cmd.data(), nullptr, nullptr, FALSE, flags, nullptr,
                        nullptr, &si, &pi)) {
      return format(L"Prerequisite could not start (`%s`, error %lu).", cmd.c_str(), GetLastError());
    }
    DWORD code = 1;
    bool cancelled = false;
    for (;;) {
      const DWORD wait = WaitForSingleObject(pi.hProcess, 100);
      if (wait == WAIT_OBJECT_0) {
        GetExitCodeProcess(pi.hProcess, &code);
        break;
      }
      if (wait != WAIT_TIMEOUT || is_cancelled(progress)) {
        TerminateProcess(pi.hProcess, 1602);
        WaitForSingleObject(pi.hProcess, 500);
        cancelled = true;
        break;
      }
    }
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
    if (cancelled) return L"cancelled";
    if (op.reboot_code != 0 && code == op.reboot_code) {
      reboot_recommended = true;
      log_line(format(L"install: prerequisite requested a reboot (exit %lu)",
                      static_cast<unsigned long>(code)));
      continue;
    }
    const bool ok = std::find(op.success_codes.begin(), op.success_codes.end(), code) !=
                    op.success_codes.end();
    if (!ok) {
      return format(L"Prerequisite failed (`%s`, exit code %lu).", cmd.c_str(),
                    static_cast<unsigned long>(code));
    }
  }
  return std::wstring();
}

bool do_assoc(InstallCtx& ctx, const Op& op, std::wstring& err) {
  const bool per_user = ctx.scope != kScopeMachine;
  const uint16_t hive = per_user ? 0 : 2;  // HKCU\Software\Classes or HKCR
  const std::wstring classes = per_user ? L"Software\\Classes\\" : L"";
  const std::wstring ext = L"." + utf8_to_wide(op.extension);
  const std::wstring prog = utf8_to_wide(op.prog_id);
  const std::vector<uint8_t> prog_bytes = wide_bytes_z(prog);
  if (!reg_set_journaled(ctx, hive, classes + ext, L"", REG_SZ, prog_bytes, err)) return false;
  if (per_user &&
      !reg_set_journaled(ctx, hive, classes + ext + L"\\OpenWithProgids", prog, REG_NONE, {}, err)) {
    return false;
  }
  if (!reg_set_journaled(ctx, hive, classes + prog, L"", REG_SZ, prog_bytes, err)) return false;
  for (const std::string& record : op.verbs) {
    const size_t eq = record.find('=');
    if (eq == std::string::npos) continue;
    const std::wstring verb = utf8_to_wide(record.substr(0, eq));
    const std::wstring command =
        expand_command(utf8_to_wide(record.substr(eq + 1)), ctx.installDir);
    const std::wstring key = classes + prog + L"\\shell\\" + verb + L"\\command";
    if (!reg_set_journaled(ctx, hive, key, L"", REG_SZ, wide_bytes_z(command), err)) return false;
  }
  return true;
}

std::wstring preflight_install(const Plan& plan, const Archive* archive, const InstallOptions& options) {
  const std::wstring build_problem = preflight_build(plan);
  if (!build_problem.empty()) return build_problem;
  bool ok = false;
  std::wstring err;
  const std::wstring dir = resolve_install_dir(plan, options, ok, err);
  if (!ok) return err.empty() ? L"The install folder is not valid." : err;
  const std::wstring problem = preflight_problem(dir, payload_bytes(archive));
  if (!problem.empty()) return problem;
  // An existing app that is still running would make replacing the launched
  // executable fail mid-install; catch it here with an actionable message.
  if (!plan.meta.launch.empty()) {
    const std::wstring target = join_install_path(dir, plan.meta.launch);
    if (file_in_use(target)) {
      return format(L"%s is running. Close it and try again.", leaf_of(target).c_str());
    }
  }
  return std::wstring();
}

bool read_arp_install(const Plan& plan, const InstallOptions& options, std::wstring& version,
                      std::wstring& location) {
  version.clear();
  location.clear();
  if (options.sandbox || options.devPreview) return false;
  const uint16_t hive = resolve_scope(plan, options) == kScopeMachine ? 1 : 0;
  const std::wstring key =
      L"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\" + utf8_to_wide(plan.meta.app_id);
  const RegTarget target = target_for(false, std::wstring(), hive, key);
  HKEY handle = nullptr;
  if (RegOpenKeyExW(target.root, target.subkey.c_str(), 0, KEY_READ, &handle) != ERROR_SUCCESS) {
    return false;
  }
  const auto read = [&](const wchar_t* name, std::wstring& out) {
    DWORD type = 0;
    DWORD bytes = 0;
    if (RegQueryValueExW(handle, name, nullptr, &type, nullptr, &bytes) != ERROR_SUCCESS ||
        bytes == 0 || (type != REG_SZ && type != REG_EXPAND_SZ)) {
      return;
    }
    std::vector<wchar_t> buffer(bytes / sizeof(wchar_t) + 1, L'\0');
    if (RegQueryValueExW(handle, name, nullptr, &type, reinterpret_cast<LPBYTE>(buffer.data()),
                         &bytes) == ERROR_SUCCESS) {
      out.assign(buffer.data());
    }
  };
  std::wstring name;
  read(L"DisplayName", name);
  read(L"DisplayVersion", version);
  read(L"InstallLocation", location);
  RegCloseKey(handle);
  return !name.empty();
}

// ---------------------------------------------------------------------------
// Install
// ---------------------------------------------------------------------------

// Readable progress pacing. Waits before a stage boundary so short payloads
// do not flash Preparing -> Extracting -> Finishing in under a second, while
// polling cancellation every 20 ms: the user can still abort before commit.
// Silent installs never pace.
void pace_until(const InstallCtx& ctx, std::chrono::steady_clock::time_point start, int min_ms) {
  using namespace std::chrono;
  if (min_ms <= 0 || ctx.cancelled()) return;
  for (;;) {
    const auto elapsed = duration_cast<milliseconds>(steady_clock::now() - start).count();
    if (elapsed >= min_ms) break;
    Sleep(static_cast<DWORD>((std::min)(20LL, static_cast<long long>(min_ms - elapsed))));
  }
}

InstallResult run_install(const Plan& plan, const Archive* archive, const InstallOptions& options_in,
                          const Progress& progress) {
  InstallResult result;
  InstallOptions options = options_in;
  result.exitCode = 1603;

  InstallCtx ctx;
  ctx.plan = &plan;
  ctx.archive = archive;
  ctx.opts = options;
  ctx.progress = progress;
  ctx.scope = resolve_scope(plan, options);
  ctx.data.committed = false;
  ctx.data.scope = ctx.scope;

  std::wstring err;
  bool dir_ok = false;
  ctx.installDir = resolve_install_dir(plan, options, dir_ok, err);
  if (!dir_ok) {
    result.message = err;
    log_line(L"install: " + err);
    return result;
  }
  result.installDir = ctx.installDir;
  ctx.datPath = join_abs(ctx.installDir, L"unins000.dat");

  // Validate ops before touching the machine.
  for (const Op& op : plan.ops) {
    if (op.code == kOpWriteFile) {
      if (options.devPreview) {
        auto it = ctx.devPaths.find(op.file_id);
        if (it != ctx.devPaths.end() && it->second != op.path) {
          result.message = format(L"file_id %u maps to two different paths (`%hs`, `%hs`)", op.file_id,
                                  it->second.c_str(), op.path.c_str());
          log_line(L"install: " + result.message);
          return result;
        }
        ctx.devPaths[op.file_id] = op.path;
      } else {
        const ArchiveEntry* e = archive ? archive->entry(op.file_id) : nullptr;
        if (!e) {
          result.message = archive ? format(L"WRITE_FILE references file_id %u outside the archive", op.file_id)
                                   : L"payload archive is missing";
          log_line(L"install: " + result.message);
          return result;
        }
        if (e->path != op.path) {
          result.message = format(L"WRITE_FILE `%hs` does not match archive entry `%hs` for file_id %u",
                                  op.path.c_str(), e->path.c_str(), op.file_id);
          log_line(L"install: " + result.message);
          return result;
        }
      }
    }
  }

  if (!options.devPreview) {
    if (!archive) {
      result.message = L"payload archive is missing";
      log_line(L"install: " + result.message);
      return result;
    }
    bool have_uninstaller = false;
    for (size_t i = 0; i < archive->entry_count(); ++i) {
      const ArchiveEntry* e = archive->entry(static_cast<uint32_t>(i));
      if (e && e->path == "unins000.exe") {
        have_uninstaller = true;
        break;
      }
    }
    if (!have_uninstaller) {
      result.message = L"payload archive does not contain unins000.exe";
      log_line(L"install: " + result.message);
      return result;
    }
  }

  const std::wstring preflight = preflight_install(plan, archive, options);
  if (!preflight.empty()) {
    result.message = preflight;
    log_line(L"install: preflight: " + preflight);
    return result;
  }

  const std::wstring prereq_problem =
      run_prereqs(plan, options, ctx.installDir, progress, result.rebootRecommended);
  if (!prereq_problem.empty()) {
    result.message = prereq_problem;
    result.cancelled = prereq_problem == L"cancelled";
    result.exitCode = result.cancelled ? 1602 : 1603;
    log_line(L"install: prerequisite failed: " + prereq_problem);
    return result;
  }

  const auto pacing_start = std::chrono::steady_clock::now();
  const int stage_ms = options.silent ? 0 : static_cast<int>(plan.theme.effective_min_stage_ms());
  const int total_ms = options.silent ? 0 : static_cast<int>(plan.theme.effective_min_install_ms());
  report(progress, 1, 0.0f);
  pace_until(ctx, pacing_start, stage_ms);
  if (ctx.cancelled()) {
    result.cancelled = true;
    result.exitCode = 1602;
    result.message = L"cancelled";
    return result;
  }

  // ARP details and uninstaller overrides.
  ctx.data.display_name = plan.meta.name;
  ctx.data.version = plan.meta.version;
  ctx.data.publisher = plan.meta.publisher;
  const std::wstring icon_rel = !plan.meta.launch.empty() ? utf8_to_wide(plan.meta.launch) : L"unins000.exe";
  ctx.data.icon = wide_to_utf8(join_install_path(ctx.installDir, wide_to_utf8(icon_rel))) + "," +
                  std::to_string(plan.meta.icon_resource_id);
  ctx.data.install_location = wide_to_utf8(ctx.installDir);
  if (const LocaleTable* loc = plan.default_locale()) {
    ctx.data.rtl = loc->rtl;
    ctx.data.strings = loc->strings;
  }
  // Strings for the built-in uninstaller scene, localized for the v1
  // languages. The uninstaller binary is signed once and never changes, so
  // these travel in unins000.dat alongside the app's locale strings.
  {
    const std::string locale_id =
        plan.locales.empty() ? std::string("en-US") : lower_ascii(plan.locales[0].locale_id);
    const bool german = locale_id.rfind("de", 0) == 0;
    auto put = [&](const char* key, const char* text) {
      const uint32_t id = string_id(key);
      for (auto& kv : ctx.data.strings) {
        if (kv.first == id) {
          kv.second = text;
          return;
        }
      }
      ctx.data.strings.emplace_back(id, text);
    };
    put("uninstall.title", german ? "{name} deinstallieren" : "Uninstall {name}");
    put("uninstall.body",
        german ? "Dies entfernt {name} {version}, seine Verkn\u00fcpfungen und den Eintrag unter Apps & Features. Selbst erstellte Dateien bleiben erhalten."
               : "This removes {name} {version}, its shortcuts and its Apps & Features entry. Files you created elsewhere are left alone.");
    put("uninstall.confirm", german ? "Deinstallieren" : "Uninstall");
    put("uninstall.incomplete",
        german ? "Die vorherige Installation wurde nicht abgeschlossen. Ausstehende \u00c4nderungen werden zur\u00fcckgerollt."
               : "The previous installation did not finish. Pending changes will be rolled back.");
    put("uninstall.progress", german ? "{name} wird entfernt" : "Removing {name}");
    put("uninstall.done.title", german ? "{name} wurde deinstalliert" : "{name} was uninstalled");
    put("uninstall.done.body",
        german ? "Entfernt wurden {name} {version}, seine Verkn\u00fcpfungen und der Eintrag unter Apps & Features. Ihre pers\u00f6nlichen Dateien bleiben erhalten."
               : "Removed {name} {version}, its shortcuts and its Apps & Features entry. Your personal files were left alone.");
    put("uninstall.cancel_hint", german ? "Dies kann einen Moment dauern." : "This can take a moment.");
    put("failure.title", german ? "Deinstallation fehlgeschlagen" : "Uninstall failed");
    put("failure.body",
        german ? "Einige Elemente konnten nicht entfernt werden. Schlie\u00dfen Sie dieses Fenster und versuchen Sie es erneut."
               : "Some items could not be removed. Close this window and try again.");
    put("failure.retry", german ? "Erneut versuchen" : "Try again");
    put("failure.close", german ? "Schlie\u00dfen" : "Close");
    put(keys::kProgressStagePreparing, german ? "Wird vorbereitet" : "Preparing");
    put(keys::kProgressStageExtracting, german ? "Dateien werden entfernt" : "Removing files");
    put(keys::kProgressStageFinishing, german ? "Wird abgeschlossen" : "Finishing up");
    put(keys::kProgressStageRollingBack, german ? "Änderungen werden zurückgerollt" : "Rolling back");
    put(keys::kProgressPercent, "{0}%");
    // put() appends unseen keys; LocaleTable::lookup binary-searches, so the
    // table must stay sorted by string id.
    std::sort(ctx.data.strings.begin(), ctx.data.strings.end(),
              [](const auto& a, const auto& b) { return a.first < b.first; });
    const std::wstring name = utf8_to_wide(plan.meta.name);
    ctx.data.window_title = wide_to_utf8(german ? name + L" deinstallieren" : L"Uninstall " + name);
  }
  for (uint16_t tag = 1; tag <= 40; ++tag) {
    ctx.data.theme_tokens.emplace_back(tag, plan.theme.token_value(tag));
  }
  ctx.data.scope = ctx.scope;
  ctx.data.telemetry = 0;
  if (!plan.meta.launch.empty()) {
    ctx.launchPath = join_install_path(ctx.installDir, plan.meta.launch);
    ctx.data.launch = wide_to_utf8(ctx.launchPath);
  }
  result.launchPath = ctx.launchPath;

  // Create the install directory (journaling every directory we make, and
  // re-journaling it on reinstall so the fresh dat still owns it).
  if (!ensure_directory(ctx, ctx.installDir, err, true)) {
    result.message = err;
    log_line(L"install: " + result.message);
    rollback_journal(ctx.data, ctx.sandbox(), ctx.sandboxRoot(), std::wstring(), std::wstring(), progress);
    return result;
  }
  // Upgrades: copy the previous uninstaller data aside before overwriting it
  // with the new (uncommitted) journal. A failed or rolled-back update then
  // restores the old dat and the old installation stays fully uninstallable.
  bool have_dat_backup = false;
  {
    const DWORD dat_attr = GetFileAttributesW(ctx.datPath.c_str());
    if (dat_attr != INVALID_FILE_ATTRIBUTES &&
        !(dat_attr & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT))) {
      const std::wstring dat_backup =
          ctx.datPath + L".xwi-bak-" + std::to_wstring(GetCurrentProcessId());
      if (!CopyFileW(ctx.datPath.c_str(), dat_backup.c_str(), FALSE)) {
        err = write_failure_message(ctx.datPath, GetLastError(), L"backing up uninstall data");
        result.message = err;
        log_line(L"install: " + result.message);
        rollback_journal(ctx.data, ctx.sandbox(), ctx.sandboxRoot(), std::wstring(), std::wstring(),
                         progress);
        return result;
      }
      const std::wstring original = ctx.datPath;
      const bool journaled =
          ctx.journal(JournalEntry::restore(wide_to_utf8(ctx.datPath), wide_to_utf8(dat_backup)), err);
      if (!journaled) {
        result.message = err;
        log_line(L"install: " + result.message);
        DeleteFileW(dat_backup.c_str());
        rollback_journal(ctx.data, ctx.sandbox(), ctx.sandboxRoot(), std::wstring(), std::wstring(),
                         progress);
        return result;
      }
      have_dat_backup = true;
      (void)original;
    }
  }
  if (!ctx.write_dat(err)) {
    result.message = err;
    log_line(L"install: " + result.message);
    rollback_journal(ctx.data, ctx.sandbox(), ctx.sandboxRoot(), std::wstring(), std::wstring(), progress);
    return result;
  }
  ctx.datReady = true;

  // Weight ops by the uncompressed payload bytes they write (other ops get a
  // 1 KiB equivalent) so progress tracks real extraction work, not op count.
  const auto weight_of = [&](const Op& op) -> uint64_t {
    if (op.code == kOpWriteFile) {
      const ArchiveEntry* e = ctx.archive ? ctx.archive->entry(op.file_id) : nullptr;
      if (e && e->size > 0) return e->size;
    }
    return 1024;
  };
  for (const Op& op : plan.ops) ctx.totalWork += weight_of(op);
  if (ctx.totalWork == 0) ctx.totalWork = 1;
  const auto extract_start = std::chrono::steady_clock::now();
  pace_until(ctx, extract_start, stage_ms);
  bool failed = false;
  for (const Op& op : plan.ops) {
    if (ctx.cancelled()) {
      result.cancelled = true;
      err = L"cancelled";
      failed = true;
      break;
    }
    ctx.opWeight = weight_of(op);
    ctx.bytesWritten = 0;
    ctx.lastByteFraction = -1.0f;
    const float fraction = static_cast<float>(
        static_cast<double>(ctx.doneWork) / static_cast<double>(ctx.totalWork));
    report(progress, 2, fraction);
    bool op_ok = true;
    switch (op.code) {
      case kOpCreateDir: op_ok = do_create_dir(ctx, op, err); break;
      case kOpWriteFile: op_ok = do_write_file(ctx, op, err); break;
      case kOpDeleteFile: op_ok = do_delete_file(ctx, op, err); break;
      case kOpRegSet: op_ok = do_reg_set(ctx, op, err); break;
      case kOpRegDelete: op_ok = do_reg_delete(ctx, op, err); break;
      case kOpShortcut: op_ok = do_shortcut(ctx, op, err); break;
      case kOpEnvSet: op_ok = do_env_set(ctx, op, err); break;
      case kOpAssoc: op_ok = do_assoc(ctx, op, err); break;
      case kOpPrereq: break;  // executed in preflight before any machine change
      case kOpRunOnFinish:
        result.runOnFinish.emplace_back(utf8_to_wide(op.command), utf8_to_wide(op.command_args));
        if (op.flags & kOpFlagPrompt) result.runOnFinishPrompt = true;
        break;
      default:
        log_line(format(L"install: skipping unknown op %u", static_cast<unsigned>(op.code)));
        break;
    }
    if (!op_ok) {
      // A cancellation that lands inside an op's payload sink reports
      // `cancelled` through err, so mark the result here for exit code 1602.
      if (ctx.cancelled()) result.cancelled = true;
      failed = true;
      break;
    }
    ctx.doneWork += ctx.opWeight;
  }

  if (!failed) {
    if (ctx.cancelled()) {
      result.cancelled = true;
      err = L"cancelled";
      failed = true;
    } else {
      const auto finish_start = std::chrono::steady_clock::now();
      report(progress, 3, 0.0f);
      pace_until(ctx, finish_start, stage_ms);
      if (ctx.cancelled()) {
        result.cancelled = true;
        err = L"cancelled";
        failed = true;
      } else if (!register_arp(ctx, err)) {
        failed = true;
      } else {
        // Upgrades: everything applied, so drop backup copies and their
        // restore entries before the journal is marked committed.
        {
          std::vector<JournalEntry> kept;
          kept.reserve(ctx.data.journal.size());
          for (const JournalEntry& e : ctx.data.journal) {
            if (e.kind == kJournalRestore) {
              clear_readonly(utf8_to_wide(e.backup));
              delete_file_force(utf8_to_wide(e.backup));
              continue;
            }
            kept.push_back(e);
          }
          ctx.data.journal.swap(kept);
        }
        report(progress, 3, 1.0f);
        // Hold the final progress frame long enough to read before commit;
        // cancellation here still rolls back because committed is false.
        pace_until(ctx, pacing_start, total_ms);
        if (ctx.cancelled()) {
          result.cancelled = true;
          err = L"cancelled";
          failed = true;
        } else {
          ctx.data.committed = true;
          if (!ctx.write_dat(err)) failed = true;
        }
      }
    }
  }
  pace_until(ctx, extract_start, stage_ms);

  if (failed) {
    result.message = err.empty() ? (result.cancelled ? L"cancelled" : L"install failed") : err;
    if (result.cancelled) result.exitCode = 1602;
    log_line(L"install: failed: " + result.message + L"; rolling back");
    report(progress, 4, 0.0f);
    rollback_journal(ctx.data, ctx.sandbox(), ctx.sandboxRoot(), std::wstring(), std::wstring(), progress);
    if (ctx.datReady && !have_dat_backup) delete_file_force(ctx.datPath);
    // Remove the install directory last if it is now empty.
    if (!have_dat_backup) remove_dir_if_empty(ctx.installDir);
    return result;
  }

  report(progress, 3, 1.0f);
  result.ok = true;
  result.exitCode = 0;
  result.message.clear();
  return result;
}

// ---------------------------------------------------------------------------
// Repair
// ---------------------------------------------------------------------------

namespace {

bool repair_read_file(const std::wstring& path, std::vector<uint8_t>& out, std::wstring& err) {
  HANDLE h = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                         OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) {
    err = format(L"cannot open `%s` (error %lu)", path.c_str(), GetLastError());
    return false;
  }
  LARGE_INTEGER size{};
  if (!GetFileSizeEx(h, &size) || size.QuadPart < 0 || size.QuadPart > 256ll * 1024 * 1024) {
    CloseHandle(h);
    err = format(L"`%s` is too large to be an uninstall journal", path.c_str());
    return false;
  }
  out.resize(static_cast<size_t>(size.QuadPart));
  size_t done = 0;
  while (done < out.size()) {
    DWORD got = 0;
    const DWORD chunk = static_cast<DWORD>(std::min<size_t>(out.size() - done, 1u << 20));
    if (!ReadFile(h, out.data() + done, chunk, &got, nullptr) || got == 0) {
      CloseHandle(h);
      err = format(L"cannot read `%s`", path.c_str());
      return false;
    }
    done += got;
  }
  CloseHandle(h);
  return true;
}

bool repair_file_hash(const std::wstring& path, std::array<uint8_t, 32>& digest, uint64_t& size) {
  HANDLE h = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
                         OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) return false;
  Blake3 hasher;
  size = 0;
  uint8_t buf[64 * 1024];
  for (;;) {
    DWORD got = 0;
    if (!ReadFile(h, buf, sizeof(buf), &got, nullptr)) {
      CloseHandle(h);
      return false;
    }
    if (got == 0) break;
    hasher.update(buf, got);
    size += got;
  }
  CloseHandle(h);
  digest = hasher.finalize();
  return true;
}

std::wstring repair_norm_seps(std::wstring p) {
  for (wchar_t& c : p) {
    if (c == L'/') c = L'\\';
  }
  return p;
}

}  // namespace

InstallResult repair_install(const Plan& plan, const Archive* archive, const InstallOptions& options,
                             const Progress& progress) {
  InstallResult result;
  result.exitCode = 1603;
  std::wstring err;
  bool dir_ok = false;
  const std::wstring install_dir = resolve_install_dir(plan, options, dir_ok, err);
  if (!dir_ok) {
    result.message = err;
    return result;
  }
  result.installDir = install_dir;
  if (!plan.meta.launch.empty()) {
    result.launchPath = join_install_path(install_dir, plan.meta.launch);
  }

  const std::wstring dat_path = join_abs(install_dir, L"unins000.dat");
  std::vector<uint8_t> dat_bytes;
  UninstallData data;
  if (!repair_read_file(dat_path, dat_bytes, err) ||
      !UninstallData::decode(dat_bytes.data(), dat_bytes.size(), data, err)) {
    result.message = err.empty() ? L"Cannot read the existing uninstall journal" : err;
    return result;
  }
  if (!data.committed) {
    result.message =
        L"The previous installation did not finish. Uninstall it or run Setup again instead of repairing.";
    return result;
  }
  if (_wcsicmp(utf8_to_wide(data.display_name).c_str(), utf8_to_wide(plan.meta.name).c_str()) != 0) {
    result.message = format(L"This Setup is for `%hs`, not the installed `%hs`.",
                             plan.meta.name.c_str(), data.display_name.c_str());
    return result;
  }

  // Map journal-relative paths to their WRITE_FILE ops.
  std::unordered_map<std::string, const Op*> write_by_path;
  for (const Op& op : plan.ops) {
    if (op.code == kOpWriteFile) write_by_path.emplace(lower_ascii(op.path), &op);
  }
  const std::wstring dir_norm = repair_norm_seps(lower_wide(install_dir));

  InstallCtx ctx;
  ctx.plan = &plan;
  ctx.archive = archive;
  ctx.opts = options;
  ctx.scope = resolve_scope(plan, options);
  ctx.data = data;
  ctx.installDir = install_dir;
  ctx.datPath = dat_path;
  ctx.datReady = true;
  ctx.progress = progress;

  // Verify pass: collect the files that are missing or no longer match.
  std::vector<const Op*> to_restore;
  std::vector<std::wstring> to_restore_paths;
  const std::string dir8 = wide_to_utf8(install_dir);
  size_t checked = 0;
  size_t verified = 0;
  report(progress, 1, 0.0f);
  for (const JournalEntry& e : data.journal) {
    if (e.kind != kJournalFile) continue;
    ++checked;
    if (checked > 0) {
      report(progress, 2, static_cast<float>(checked) /
                              static_cast<float>(std::max<size_t>(data.journal.size(), 1)));
    }
    if (is_cancelled(progress)) {
      result.cancelled = true;
      result.exitCode = 1602;
      result.message = L"Repair cancelled";
      return result;
    }
    const std::wstring full = utf8_to_wide(e.path);
    const std::wstring full_norm = repair_norm_seps(lower_wide(full));
    if (full_norm.size() <= dir_norm.size() ||
        full_norm.compare(0, dir_norm.size(), dir_norm) != 0 ||
        (dir_norm.back() != L'\\' && full_norm[dir_norm.size()] != L'\\')) {
      log_line(L"repair: skipping journal path outside the install folder: " + full);
      continue;
    }
    std::string rel = wide_to_utf8(repair_norm_seps(full).substr(install_dir.size() + 1));
    for (char& c : rel) {
      if (c == '\\') c = '/';
    }
    const auto it = write_by_path.find(lower_ascii(rel));
    if (it == write_by_path.end()) {
      log_line(L"repair: no WRITE_FILE op for journal path " + full);
      continue;
    }
    const Op* op = it->second;
    if (op->option_id != 0) {
      const bool enabled = options.option_enabled
                               ? options.option_enabled(op->option_id)
                               : (op->flags & kOpFlagComponentDefaultOn) != 0;
      if (!enabled) continue;  // component the user did not install: nothing to repair
    }
    std::array<uint8_t, 32> want{};
    uint64_t want_size = 0;
    bool have_want = false;
    if (archive) {
      const ArchiveEntry* entry = archive->entry(op->file_id);
      if (entry) {
        want = entry->hash;
        want_size = entry->size;
        have_want = true;
      }
    } else {
      // Dev preview: the payload mirror is the reference copy.
      const std::wstring source = join_abs(options.payloadRoot, utf8_to_wide(op->path));
      have_want = repair_file_hash(source, want, want_size);
    }
    if (!have_want) {
      log_line(L"repair: cannot verify " + full + L" (no archive entry)");
      continue;
    }
    std::array<uint8_t, 32> got{};
    uint64_t got_size = 0;
    if (repair_file_hash(full, got, got_size) && got_size == want_size && got == want) {
      ++verified;
      continue;
    }
    if (std::find(to_restore.begin(), to_restore.end(), op) == to_restore.end()) {
      to_restore.push_back(op);
      to_restore_paths.push_back(full);
    }
  }
  (void)dir8;

  // Shortcuts: recreate any that are missing.
  std::vector<const Op*> shortcuts_to_restore;
  std::vector<std::wstring> shortcut_paths;
  for (const Op& op : plan.ops) {
    if (op.code != kOpShortcut) continue;
    if (op.option_id != 0 && options.option_enabled && !options.option_enabled(op.option_id)) continue;
    std::wstring dir;
    std::wstring serr;
    // resolve_shortcut_dir creates sandbox folders as needed; that is fine.
    InstallCtx probe = ctx;
    probe.data.journal.clear();
    probe.datReady = false;
    if (!resolve_shortcut_dir(probe, op.location, dir, serr)) continue;
    const std::wstring full = join_abs(dir, utf8_to_wide(op.name + ".lnk"));
    if (GetFileAttributesW(full.c_str()) == INVALID_FILE_ATTRIBUTES) {
      shortcuts_to_restore.push_back(&op);
      shortcut_paths.push_back(full);
    }
  }

  if (to_restore.empty() && shortcuts_to_restore.empty()) {
    report(progress, 3, 1.0f);
    result.ok = true;
    result.exitCode = 0;
    result.message =
        format(L"Repair complete: %zu file(s) verified, nothing to restore.", verified);
    log_line(L"repair: " + result.message);
    return result;
  }

  // Drop the journal entries being replaced so the fresh ones written by the
  // ops below do not duplicate them, then re-apply. datReady is set, so every
  // journal() call persists the dat incrementally (crash-safe between ops).
  const auto drop_entries = [&](const std::vector<std::wstring>& paths, uint16_t kind) {
    std::vector<std::string> keys;
    for (const std::wstring& p : paths) keys.push_back(wide_to_utf8(lower_wide(repair_norm_seps(p))));
    std::vector<JournalEntry> kept;
    kept.reserve(ctx.data.journal.size());
    for (const JournalEntry& e : ctx.data.journal) {
      bool drop = false;
      if (e.kind == kind) {
        const std::string key = wide_to_utf8(lower_wide(repair_norm_seps(utf8_to_wide(e.path))));
        drop = std::find(keys.begin(), keys.end(), key) != keys.end();
      }
      if (!drop) kept.push_back(e);
    }
    ctx.data.journal = std::move(kept);
  };
  drop_entries(to_restore_paths, kJournalFile);
  drop_entries(shortcut_paths, kJournalShortcut);

  size_t restored = 0;
  for (const Op* op : to_restore) {
    if (is_cancelled(progress)) {
      result.cancelled = true;
      result.exitCode = 1602;
      result.message = L"Repair cancelled";
      return result;
    }
    if (!do_write_file(ctx, *op, err)) {
      // Restored files already hold correct bytes, so do not roll back.
      result.message = err;
      log_line(L"repair: failed restoring a file: " + err);
      return result;
    }
    ++restored;
    log_line(L"repair: restored " + utf8_to_wide(op->path));
    report(progress, 2, static_cast<float>(restored) /
                             static_cast<float>(std::max<size_t>(to_restore.size(), 1)));
  }
  size_t shortcuts_restored = 0;
  for (const Op* op : shortcuts_to_restore) {
    if (!do_shortcut(ctx, *op, err)) {
      result.message = err;
      log_line(L"repair: failed recreating a shortcut: " + err);
      return result;
    }
    ++shortcuts_restored;
  }
  // Replaced files/shortcuts journaled Restore entries with .xwi-bak backups
  // (run_install's committed cleanup normally drops them). Repair must do
  // the same, or a later uninstall rollback would resurrect the damaged bytes.
  {
    std::vector<std::wstring> restored_paths = to_restore_paths;
    restored_paths.insert(restored_paths.end(), shortcut_paths.begin(), shortcut_paths.end());
    std::vector<std::string> keys;
    for (const std::wstring& p : restored_paths) {
      keys.push_back(wide_to_utf8(lower_wide(repair_norm_seps(p))));
    }
    std::vector<JournalEntry> kept;
    kept.reserve(ctx.data.journal.size());
    for (const JournalEntry& e : ctx.data.journal) {
      bool drop = false;
      if (e.kind == kJournalRestore) {
        const std::string key =
            wide_to_utf8(lower_wide(repair_norm_seps(utf8_to_wide(e.path))));
        drop = std::find(keys.begin(), keys.end(), key) != keys.end();
        if (drop) {
          const std::wstring backup = utf8_to_wide(e.backup);
          clear_readonly(backup);
          delete_file_force(backup);
        }
      }
      if (!drop) kept.push_back(e);
    }
    ctx.data.journal = std::move(kept);
  }
  if (!ctx.write_dat(err)) {
    result.message = err;
    return result;
  }
  report(progress, 3, 1.0f);
  result.ok = true;
  result.exitCode = 0;
  result.message = format(L"Repair complete: %zu file(s) restored, %zu verified, %zu shortcut(s) recreated.",
                           restored, verified, shortcuts_restored);
  log_line(L"repair: " + result.message);
  return result;
}

// ---------------------------------------------------------------------------
// Uninstall
// ---------------------------------------------------------------------------

UninstallResult run_uninstall(const UninstallOptions& options, const UninstallData& data,
                              const std::wstring& data_path, const std::wstring& install_dir,
                              const Progress& progress) {
  UninstallResult result;
  result.exitCode = 1603;
  (void)install_dir;

  if (is_cancelled(progress)) {
    result.cancelled = true;
    result.exitCode = 1602;
    result.message = L"cancelled";
    return result;
  }

  if (!data.committed) {
    // Incomplete install: roll back only what the journal recorded. An update
    // over an existing install restores the previous unins000.dat backup, so
    // keep it; a first-time incomplete install deletes the journal instead.
    log_line(L"uninstall: incomplete journal found; rolling back");
    report(progress, 4, 0.0f);
    const std::string data_utf8 = lower_ascii(wide_to_utf8(data_path));
    std::wstring old_dat_backup;
    for (const JournalEntry& e : data.journal) {
      if (e.kind == kJournalRestore && lower_ascii(e.path) == data_utf8) {
        old_dat_backup = utf8_to_wide(e.backup);
      }
    }
    const bool backup_existed =
        !old_dat_backup.empty() &&
        GetFileAttributesW(old_dat_backup.c_str()) != INVALID_FILE_ATTRIBUTES;
    rollback_journal(data, options.sandbox, options.sandboxRoot, options.selfPath, data_path, progress);
    const bool restored_old_data =
        backup_existed &&
        GetFileAttributesW(old_dat_backup.c_str()) == INVALID_FILE_ATTRIBUTES &&
        GetFileAttributesW(data_path.c_str()) != INVALID_FILE_ATTRIBUTES;
    if (!restored_old_data) DeleteFileW(data_path.c_str());
    result.incompleteRolledBack = true;
    result.ok = true;
    result.exitCode = 0;
    log_line(L"uninstall: incomplete install rolled back");
    return result;
  }

  report(progress, 2, 0.0f);
  const size_t total = data.journal.size();
  for (size_t i = 0; i < total; ++i) {
    if (is_cancelled(progress)) {
      result.cancelled = true;
      result.exitCode = 1602;
      result.message = L"cancelled";
      log_line(L"uninstall: cancelled");
      return result;
    }
    const JournalEntry& e = data.journal[total - 1 - i];
    apply_uninstall_entry(e, options.sandbox, options.sandboxRoot, options.selfPath, data_path);
    if (total > 0) report(progress, 2, static_cast<float>(i + 1) / static_cast<float>(total));
  }
  report(progress, 3, 0.5f);
  // The archive's uninstaller entry may have been recorded; self deletion is
  // scheduled by the caller after this process exits.
  clear_readonly(data_path);
  DeleteFileW(data_path.c_str());
  report(progress, 3, 1.0f);
  result.ok = true;
  result.exitCode = 0;
  log_line(L"uninstall: completed");
  return result;
}

// ---------------------------------------------------------------------------
// Single-instance guard keys
// ---------------------------------------------------------------------------

std::wstring path_mutex_name(const std::wstring& path) {
  const std::string key = wide_to_utf8(lower_wide(path));
  Blake3 hasher;
  hasher.update(key.data(), key.size());
  const auto digest = hasher.finalize();
  return L"Local\\xwi-setup-" + utf8_to_wide(hex(digest.data(), 8));
}

std::wstring install_mutex_name(const Plan& plan, const InstallOptions& options) {
  bool ok = false;
  std::wstring err;
  std::wstring dir = resolve_install_dir(plan, options, ok, err);
  if (!ok || dir.empty()) dir = utf8_to_wide(plan.meta.app_id);
  return path_mutex_name(dir);
}

void schedule_self_delete(const std::wstring& self_path, const std::wstring& install_dir, bool sandbox) {
  if (self_path.empty()) return;
  std::wstring cmd = L"cmd.exe /d /s /c \"ping -n 2 127.0.0.1 >nul & del /f /q \"";
  cmd += self_path;
  cmd += L"\"";
  if (!install_dir.empty()) {
    cmd += L" & rmdir \"";
    cmd += install_dir;
    cmd += L"\"";
  }
  cmd += L"\"";
  STARTUPINFOW si{};
  si.cb = sizeof(si);
  PROCESS_INFORMATION pi{};
  std::wstring mutable_cmd = cmd;
  const BOOL ok = CreateProcessW(nullptr, mutable_cmd.data(), nullptr, nullptr, FALSE, CREATE_NO_WINDOW,
                                 nullptr, nullptr, &si, &pi);
  if (ok) {
    CloseHandle(pi.hThread);
    CloseHandle(pi.hProcess);
  } else {
    log_line(format(L"self-delete schedule failed (error %lu)", GetLastError()));
  }
  (void)sandbox;
}

}  // namespace xwi
