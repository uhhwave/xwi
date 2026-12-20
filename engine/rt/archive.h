// Payload archive reader: single-exe overlay or slice files (`specs/archive.md`).
#pragma once

#include "common.h"
#include "plan.h"

#include <array>
#include <functional>
#include <string>
#include <vector>

namespace xwi {

struct ArchiveEntry {
  std::string path;
  uint32_t file_id = 0;
  uint64_t size = 0;
  std::array<uint8_t, 32> hash{};
  uint16_t codec = 0;
  uint64_t block_offset = 0;
  uint64_t compressed_size = 0;
  uint32_t attrs = 0;
  int slice_index = -1;  // -1: host exe overlay; >=0: slice file index
};

class Archive {
 public:
  bool open_single(const std::wstring& exe_path, std::wstring& err);
  bool open_sliced(const std::wstring& exe_path, const Plan& plan, std::wstring& err);

  // Streams the uncompressed bytes of `file_id` into `sink` while verifying
  // size, decompression caps, and BLAKE3. The caller commits only on true.
  bool extract(uint32_t file_id, const std::function<bool(const uint8_t*, size_t)>& sink,
               std::array<uint8_t, 32>& out_hash, uint64_t& out_size, std::wstring& err) const;

  const ArchiveEntry* entry(uint32_t file_id) const {
    return file_id < entries_.size() ? &entries_[file_id] : nullptr;
  }
  size_t entry_count() const { return entries_.size(); }
  bool single() const { return single_; }
  const std::vector<std::wstring>& slice_paths() const { return slice_paths_; }
  const std::vector<std::wstring>& warnings() const { return warnings_; }

 private:
  bool single_ = true;
  std::wstring host_path_;
  std::vector<std::wstring> slice_paths_;
  std::vector<ArchiveEntry> entries_;
  std::vector<std::wstring> warnings_;
};

// Reads a file into memory with size cap; used for small headers/indexes.
bool read_file_range(const std::wstring& path, uint64_t offset, uint64_t length, std::vector<uint8_t>& out,
                     std::wstring& err);

}  // namespace xwi
