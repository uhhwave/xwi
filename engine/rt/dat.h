// `unins000.dat` encode/decode — mirrors `crates/xwi-format/src/dat.rs`.
#pragma once

#include "common.h"

#include <array>
#include <cstdint>
#include <string>
#include <utility>
#include <vector>

namespace xwi {

constexpr uint16_t kDatVersion = 2;
constexpr uint16_t kDatFlagCommitted = 1 << 0;

enum : uint8_t {
  kJournalFile = 1,
  kJournalRegistry = 2,
  kJournalShortcut = 3,
  kJournalDirectory = 4,
  kJournalRestore = 5,
};

struct JournalEntry {
  uint8_t kind = 0;
  std::string path;  // absolute path for file/shortcut/directory/restore target
  std::string backup;  // kJournalRestore: where the replaced file was moved
  uint64_t size = 0;
  std::array<uint8_t, 32> hash{};
  uint16_t hive = 0;
  std::string key;
  std::string value_name;
  bool created_value = false;
  bool created_key = false;

  static JournalEntry file(const std::string& path, uint64_t size, const std::array<uint8_t, 32>& hash) {
    JournalEntry e;
    e.kind = kJournalFile;
    e.path = path;
    e.size = size;
    e.hash = hash;
    return e;
  }
  // A file replaced during an update: rollback deletes `path` (the new file)
  // and moves `backup` back over it when the backup still exists.
  static JournalEntry restore(const std::string& path, const std::string& backup) {
    JournalEntry e;
    e.kind = kJournalRestore;
    e.path = path;
    e.backup = backup;
    return e;
  }
  static JournalEntry directory(const std::string& path) {
    JournalEntry e;
    e.kind = kJournalDirectory;
    e.path = path;
    return e;
  }
  static JournalEntry shortcut(const std::string& path) {
    JournalEntry e;
    e.kind = kJournalShortcut;
    e.path = path;
    return e;
  }
  static JournalEntry registry(uint16_t hive, const std::string& key, const std::string& value_name,
                               bool created_value, bool created_key) {
    JournalEntry e;
    e.kind = kJournalRegistry;
    e.hive = hive;
    e.key = key;
    e.value_name = value_name;
    e.created_value = created_value;
    e.created_key = created_key;
    return e;
  }
};

struct UninstallData {
  bool committed = false;
  std::vector<JournalEntry> journal;

  // Apps & Features
  std::string display_name;
  std::string version;
  std::string publisher;
  std::string icon;
  std::string install_location;

  // Uninstaller UI overrides
  std::string window_title;
  bool rtl = false;
  std::vector<std::pair<uint32_t, std::string>> strings;
  std::vector<std::pair<uint16_t, std::vector<uint8_t>>> theme_tokens;

  // Install options
  uint16_t scope = 0;
  std::string launch;
  uint8_t telemetry = 0;

  std::vector<uint8_t> encode() const;
  static bool decode(const uint8_t* data, size_t len, UninstallData& out, std::wstring& err);
};

}  // namespace xwi
