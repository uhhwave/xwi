#include "archive.h"

#include <algorithm>
#include <cstring>
#include <unordered_set>

namespace xwi {

namespace {

constexpr uint32_t kMaxEntries = 1000000;
constexpr uint64_t kMaxFileSize = 1ull << 42;        // 4 TiB
constexpr uint64_t kMaxTotalSize = 16ull << 40;      // 16 TiB
constexpr uint64_t kMaxRatio = 1000;                 // decompression ratio cap per file
constexpr size_t kMaxIndexBytes = 512u * 1024u * 1024u;
constexpr uint64_t kSliceHeaderSize = 28;

struct FileHandle {
  HANDLE h = INVALID_HANDLE_VALUE;
  FileHandle() = default;
  ~FileHandle() {
    if (h != INVALID_HANDLE_VALUE) CloseHandle(h);
  }
  FileHandle(const FileHandle&) = delete;
  FileHandle& operator=(const FileHandle&) = delete;
  bool open(const std::wstring& path, DWORD flags = FILE_ATTRIBUTE_NORMAL) {
    h = CreateFileW(path.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    nullptr, OPEN_EXISTING, flags, nullptr);
    return h != INVALID_HANDLE_VALUE;
  }
};

bool read_at(HANDLE h, uint64_t offset, uint8_t* buf, size_t n) {
  size_t done = 0;
  while (done < n) {
    OVERLAPPED ov{};
    const uint64_t off = offset + done;
    ov.Offset = static_cast<DWORD>(off & 0xFFFFFFFFu);
    ov.OffsetHigh = static_cast<DWORD>(off >> 32);
    DWORD got = 0;
    if (!ReadFile(h, buf + done, static_cast<DWORD>(std::min<size_t>(n - done, 1u << 30)), &got, &ov)) {
      if (GetLastError() == ERROR_HANDLE_EOF) return false;
      return false;
    }
    if (got == 0) return false;
    done += got;
  }
  return true;
}

bool get_size(HANDLE h, uint64_t& size) {
  LARGE_INTEGER li{};
  if (!GetFileSizeEx(h, &li) || li.QuadPart < 0) return false;
  size = static_cast<uint64_t>(li.QuadPart);
  return true;
}

uint16_t le16(const uint8_t* p) { return static_cast<uint16_t>(p[0] | (p[1] << 8)); }
uint32_t le32(const uint8_t* p) {
  return static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
         (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
}
uint64_t le64(const uint8_t* p) {
  uint64_t v = 0;
  for (int i = 7; i >= 0; --i) v = (v << 8) | p[i];
  return v;
}

bool parse_index_bytes(const uint8_t* p, size_t n, int slice_index, bool require_position,
                       std::vector<ArchiveEntry>& out, uint64_t& total_out, std::wstring& err) {
  out.clear();
  ByteReader r(p, n);
  uint32_t count = 0;
  if (!r.u32(count)) {
    err = L"archive: index is truncated";
    return false;
  }
  if (count > kMaxEntries) {
    err = format(L"archive: index lists %u files, above the %u limit", count, kMaxEntries);
    return false;
  }
  if (static_cast<uint64_t>(count) > r.remaining() / 70) {
    err = L"archive: index entry count exceeds its byte length";
    return false;
  }
  out.reserve(count);
  std::unordered_set<std::string> seen_paths;
  const std::string* previous = nullptr;
  for (uint32_t i = 0; i < count; ++i) {
    ArchiveEntry e;
    uint16_t codec = 0;
    if (!r.str(e.path) || !r.u32(e.file_id) || !r.u64(e.size) || r.remaining() < 32) {
      err = L"archive: index entry is truncated";
      return false;
    }
    const uint8_t* hp = nullptr;
    r.take(32, hp);
    std::memcpy(e.hash.data(), hp, 32);
    if (!r.u16(codec) || !r.u64(e.block_offset) || !r.u64(e.compressed_size) || !r.u32(e.attrs)) {
      err = L"archive: index entry is truncated";
      return false;
    }
    e.codec = codec;
    e.slice_index = slice_index;
    if (!is_safe_relative_path(e.path)) {
      err = format(L"archive: index path `%hs` is not a safe relative path", e.path.c_str());
      return false;
    }
    if (!seen_paths.insert(wide_to_utf8(lower_wide(utf8_to_wide(e.path)))).second) {
      err = format(L"archive: duplicate index path `%hs` (case-insensitive)", e.path.c_str());
      return false;
    }
    if (previous && previous->compare(e.path) >= 0) {
      err = L"archive: index paths are not strictly sorted";
      return false;
    }
    if (require_position && e.file_id != i) {
      err = format(L"archive: index file_id %u does not match its position %u", e.file_id, i);
      return false;
    }
    if (slice_index >= 0) {
      // Slice indexes keep global ids and list them in ascending order.
      if (!out.empty() && e.file_id <= out.back().file_id) {
        err = L"archive: slice index file_ids are not strictly ascending";
        return false;
      }
    }
    if (e.codec != 0 && e.codec != 1) {
      err = format(L"archive: file_id %u uses unknown codec %u", e.file_id, static_cast<unsigned>(e.codec));
      return false;
    }
    if (e.attrs & ~7u) {
      err = format(L"archive: file_id %u has unknown attribute bits", e.file_id);
      return false;
    }
    if (e.size > kMaxFileSize) {
      err = format(L"archive: `%hs` is larger than the 4 TiB file limit", e.path.c_str());
      return false;
    }
    if (e.codec == 0 && e.compressed_size != e.size) {
      err = format(L"archive: stored entry `%hs` has compressed size != size", e.path.c_str());
      return false;
    }
    if (e.codec == 1 && e.size > e.compressed_size * kMaxRatio) {
      err = format(L"archive: `%hs` exceeds the %llu:1 decompression ratio cap", e.path.c_str(),
                   static_cast<unsigned long long>(kMaxRatio));
      return false;
    }
    if (total_out > kMaxTotalSize - e.size) {
      err = L"archive: total uncompressed size exceeds the 16 TiB limit";
      return false;
    }
    total_out += e.size;
    out.push_back(std::move(e));
  }
  if (!r.empty()) {
    err = L"archive: trailing bytes after the last index entry";
    return false;
  }
  return true;
}

class SourceReader {
 public:
  SourceReader(HANDLE h, uint64_t start, uint64_t length) : h_(h), pos_(start), end_(start + length) {}

  int operator()(uint8_t* buf, size_t cap) {
    if (pos_ >= end_) return 0;
    const size_t want = static_cast<size_t>(std::min<uint64_t>(cap, end_ - pos_));
    if (!read_at(h_, pos_, buf, want)) return -1;
    pos_ += want;
    return static_cast<int>(want);
  }

 private:
  HANDLE h_;
  uint64_t pos_;
  uint64_t end_;
};

}  // namespace

bool read_file_range(const std::wstring& path, uint64_t offset, uint64_t length, std::vector<uint8_t>& out,
                     std::wstring& err) {
  FileHandle f;
  if (!f.open(path)) {
    err = format(L"cannot open `%s` (error %lu)", path.c_str(), GetLastError());
    return false;
  }
  out.resize(static_cast<size_t>(length));
  if (length > 0 && !read_at(f.h, offset, out.data(), static_cast<size_t>(length))) {
    err = format(L"cannot read `%s`", path.c_str());
    return false;
  }
  return true;
}

bool Archive::open_single(const std::wstring& exe_path, std::wstring& err) {
  entries_.clear();
  slice_paths_.clear();
  warnings_.clear();
  single_ = true;
  host_path_ = exe_path;
  FileHandle f;
  if (!f.open(exe_path)) {
    err = format(L"cannot open `%s` (error %lu)", exe_path.c_str(), GetLastError());
    return false;
  }
  uint64_t size = 0;
  if (!get_size(f.h, size)) {
    err = L"archive: cannot size the setup exe";
    return false;
  }
  if (size < 28) {
    err = L"archive: setup exe has no archive footer";
    return false;
  }
  uint8_t footer[28];
  if (!read_at(f.h, size - 28, footer, 28)) {
    err = L"archive: cannot read the archive footer";
    return false;
  }
  if (std::memcmp(footer, "XWIARC1\0", 8) != 0) {
    err = L"archive: bad footer magic";
    return false;
  }
  const uint64_t index_offset = le64(footer + 8);
  const uint32_t index_size = le32(footer + 16);
  const uint32_t block_count = le32(footer + 20);
  const uint16_t version = le16(footer + 24);
  const uint16_t reserved = le16(footer + 26);
  if (version != 1 || reserved != 0) {
    err = L"archive: unsupported footer version";
    return false;
  }
  if (index_offset > size - 28 || static_cast<uint64_t>(index_size) != size - 28 - index_offset) {
    err = L"archive: footer index range does not line up with the end of the file";
    return false;
  }
  if (index_size > kMaxIndexBytes) {
    err = L"archive: index is too large";
    return false;
  }
  std::vector<uint8_t> index;
  if (!read_file_range(exe_path, index_offset, index_size, index, err)) return false;
  uint64_t total = 0;
  if (!parse_index_bytes(index.data(), index.size(), -1, true, entries_, total, err)) return false;
  if (entries_.size() != block_count) {
    err = format(L"archive: footer block_count %u does not match index count %zu", block_count, entries_.size());
    return false;
  }
  for (const ArchiveEntry& e : entries_) {
    if (e.block_offset > index_offset || e.compressed_size > index_offset - e.block_offset) {
      err = format(L"archive: block for `%hs` lies outside the payload region", e.path.c_str());
      return false;
    }
  }
  return true;
}

bool Archive::open_sliced(const std::wstring& exe_path, const Plan& plan, std::wstring& err) {
  entries_.clear();
  slice_paths_.clear();
  warnings_.clear();
  single_ = false;
  host_path_ = exe_path;
  if (plan.slices.empty()) {
    err = L"archive: setup carries no slices (single-exe archive expected)";
    return false;
  }
  std::wstring dir;
  const size_t slash = exe_path.find_last_of(L"\\/");
  if (slash != std::wstring::npos) dir = exe_path.substr(0, slash);
  else dir = L".";
  uint64_t total = 0;
  std::unordered_set<std::string> seen_paths;
  std::string previous_path;
  bool have_previous = false;
  for (size_t i = 0; i < plan.slices.size(); ++i) {
    const SliceInfo& info = plan.slices[i];
    const std::wstring path = dir + L"\\" + utf8_to_wide(info.name);
    FileHandle f;
    if (!f.open(path)) {
      err = format(L"slice `%s` is missing or unreadable (error %lu)", path.c_str(), GetLastError());
      return false;
    }
    uint64_t size = 0;
    if (!get_size(f.h, size)) {
      err = format(L"slice `%s` cannot be sized", path.c_str());
      return false;
    }
    if (size != info.size) {
      err = format(L"slice `%hs` is %llu bytes, expected %llu", info.name.c_str(),
                   static_cast<unsigned long long>(size), static_cast<unsigned long long>(info.size));
      return false;
    }
    if (size < kSliceHeaderSize) {
      err = format(L"slice `%hs` is shorter than its header", info.name.c_str());
      return false;
    }
    // SHA-256 over the whole slice before reading anything from it.
    {
      Sha256 sha;
      std::vector<uint8_t> chunk(1 << 16);
      uint64_t pos = 0;
      while (pos < size) {
        const size_t want = static_cast<size_t>(std::min<uint64_t>(chunk.size(), size - pos));
        if (!read_at(f.h, pos, chunk.data(), want)) {
          err = format(L"cannot read slice `%hs`", info.name.c_str());
          return false;
        }
        sha.update(chunk.data(), want);
        pos += want;
      }
      const auto digest = sha.finalize();
      if (std::memcmp(digest.data(), info.sha256.data(), 32) != 0) {
        err = format(L"slice `%hs`: SHA-256 mismatch (file changed or corrupted)", info.name.c_str());
        return false;
      }
    }
    uint8_t header[kSliceHeaderSize];
    if (!read_at(f.h, 0, header, sizeof(header))) {
      err = format(L"cannot read slice header `%hs`", info.name.c_str());
      return false;
    }
    if (std::memcmp(header, "XWISLICE", 8) != 0) {
      err = format(L"slice `%hs`: bad slice magic", info.name.c_str());
      return false;
    }
    const uint16_t version = le16(header + 8);
    const uint16_t reserved = le16(header + 10);
    const uint64_t index_offset = le64(header + 12);
    const uint32_t index_size = le32(header + 20);
    const uint32_t reserved2 = le32(header + 24);
    if (version != 1 || reserved != 0 || reserved2 != 0) {
      err = format(L"slice `%hs`: unsupported header version or non-zero reserved field", info.name.c_str());
      return false;
    }
    if (index_offset < kSliceHeaderSize || index_offset > size || static_cast<uint64_t>(index_size) != size - index_offset) {
      err = format(L"slice `%hs`: index range does not line up with the slice end", info.name.c_str());
      return false;
    }
    if (index_size > kMaxIndexBytes) {
      err = format(L"slice `%hs`: index is too large", info.name.c_str());
      return false;
    }
    std::vector<uint8_t> index;
    if (!read_file_range(path, index_offset, index_size, index, err)) return false;
    std::vector<ArchiveEntry> local;
    if (!parse_index_bytes(index.data(), index.size(), static_cast<int>(i), false, local, total, err)) return false;
    for (ArchiveEntry& e : local) {
      if (e.block_offset < kSliceHeaderSize || e.block_offset > index_offset ||
          e.compressed_size > index_offset - e.block_offset) {
        err = format(L"slice `%hs`: block for `%hs` lies outside the payload region", info.name.c_str(),
                     e.path.c_str());
        return false;
      }
      if (e.file_id != entries_.size()) {
        err = format(L"slice `%hs`: file_id %u breaks the contiguous global file order", info.name.c_str(),
                     e.file_id);
        return false;
      }
      if (have_previous && previous_path.compare(e.path) >= 0) {
        err = L"archive: slice paths are not globally sorted";
        return false;
      }
      if (!seen_paths.insert(wide_to_utf8(lower_wide(utf8_to_wide(e.path)))).second) {
        err = format(L"archive: duplicate index path `%hs` (case-insensitive)", e.path.c_str());
        return false;
      }
      previous_path = e.path;
      have_previous = true;
      entries_.push_back(std::move(e));
    }
    slice_paths_.push_back(path);
  }
  return true;
}

bool Archive::extract(uint32_t file_id, const std::function<bool(const uint8_t*, size_t)>& sink,
                      std::array<uint8_t, 32>& out_hash, uint64_t& out_size, std::wstring& err) const {
  const ArchiveEntry* e = entry(file_id);
  if (!e) {
    err = format(L"archive: file_id %u is out of range", file_id);
    return false;
  }
  const std::wstring& path = e->slice_index < 0 ? host_path_ : slice_paths_[static_cast<size_t>(e->slice_index)];
  FileHandle f;
  if (!f.open(path)) {
    err = format(L"cannot open payload source `%s` (error %lu)", path.c_str(), GetLastError());
    return false;
  }
  Blake3 hasher;
  uint64_t written = 0;
  bool sink_ok = true;
  const auto feed = [&](const uint8_t* data, size_t len) -> bool {
    hasher.update(data, len);
    written += len;
    if (!sink(data, len)) {
      sink_ok = false;
      return false;
    }
    return true;
  };

  if (e->codec == 0) {
    std::vector<uint8_t> buf(1 << 16);
    uint64_t pos = 0;
    const uint64_t base = e->block_offset;
    const uint64_t len = e->compressed_size;
    while (pos < len) {
      const size_t want = static_cast<size_t>(std::min<uint64_t>(buf.size(), len - pos));
      if (!read_at(f.h, base + pos, buf.data(), want)) {
        err = format(L"cannot read payload block for `%hs`", e->path.c_str());
        return false;
      }
      pos += want;
      if (!feed(buf.data(), want)) break;
    }
  } else {
    SourceReader reader(f.h, e->block_offset, e->compressed_size);
    ZstdStream zstd;
    const uint64_t cap = e->size;
    const bool ok = zstd.run(
        [&](uint8_t* buf, size_t cap_bytes) -> int { return reader(buf, cap_bytes); }, cap, feed,
        &written);
    if (!ok) {
      if (!sink_ok) {
        err = format(L"writing `%hs` failed during extraction", e->path.c_str());
      } else {
        err = format(L"payload block for `%hs` failed to decompress (corrupt, truncated, or above its size cap)",
                     e->path.c_str());
      }
      return false;
    }
  }

  if (!sink_ok) {
    err = format(L"writing `%hs` failed during extraction", e->path.c_str());
    return false;
  }
  if (written != e->size) {
    err = format(L"payload for `%hs` extracted %llu bytes, expected %llu", e->path.c_str(),
                 static_cast<unsigned long long>(written), static_cast<unsigned long long>(e->size));
    return false;
  }
  const auto digest = hasher.finalize();
  if (std::memcmp(digest.data(), e->hash.data(), 32) != 0) {
    err = format(L"payload for `%hs` failed its BLAKE3 integrity check", e->path.c_str());
    return false;
  }
  out_hash = digest;
  out_size = written;
  return true;
}

}  // namespace xwi
