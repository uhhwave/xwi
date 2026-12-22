// xWI engine runtime — shared primitives: bounds-checked TLV reader, UTF-8/16
// helpers, BLAKE3, SHA-256, and the zstd stream wrapper.
#pragma once

#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00
#endif

#include <windows.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <string>
#include <vector>

namespace xwi {

std::wstring utf8_to_wide(const std::string& value);
std::string wide_to_utf8(const std::wstring& value);

struct Error {
  std::wstring message;
  explicit Error(std::wstring m) : message(std::move(m)) {}
  explicit Error(std::string m) : message(utf8_to_wide(m)) {}
};

std::wstring format(const wchar_t* fmt, ...);
std::string hex(const uint8_t* data, size_t len);
std::wstring lower_wide(std::wstring value);
std::string lower_ascii(std::string value);

// Diagnostics log (`/LOG=`, `XWI_RT_LOG`, or the UI failure details).
void log_set_path(const std::wstring& path);
std::wstring log_path();
void log_line(const std::wstring& line);

// Bounds-checked little-endian cursor over a byte buffer.
struct ByteReader {
  const uint8_t* data = nullptr;
  size_t size = 0;
  size_t pos = 0;

  ByteReader() = default;
  ByteReader(const uint8_t* d, size_t n) : data(d), size(n) {}

  size_t remaining() const { return size - pos; }
  bool empty() const { return pos >= size; }
  bool take(size_t n, const uint8_t*& out);
  bool u8(uint8_t& v);
  bool u16(uint16_t& v);
  bool u32(uint32_t& v);
  bool u64(uint64_t& v);
  bool f32(float& v);
  bool bytes(const uint8_t*& out, size_t& len);
  bool str(std::string& out);
  bool tlv(uint16_t& tag, uint16_t& version, const uint8_t*& payload, size_t& plen);
  bool tlvs(std::vector<struct Tlv>& out);
};

struct Tlv {
  uint16_t tag = 0;
  uint16_t version = 0;
  const uint8_t* payload = nullptr;
  size_t length = 0;
};

// Look up a version-1 TLV field by tag; duplicate tags are an error.
const Tlv* find_tlv(const std::vector<Tlv>& fields, uint16_t tag, bool* duplicate);
bool value_str(const Tlv& field, std::string& out);
bool value_u16(const Tlv& field, uint16_t& out);
bool value_u32(const Tlv& field, uint32_t& out);
bool value_u64(const Tlv& field, uint64_t& out);
bool value_f32(const Tlv& field, float& out);

// BLAKE3-256, streaming, unkeyed.
class Blake3 {
 public:
  Blake3();
  void update(const void* data, size_t len);
  std::array<uint8_t, 32> finalize();

 private:
  struct ChunkState {
    uint32_t cv[8]{};
    uint64_t counter = 0;
    uint8_t buf[64]{};
    uint8_t buf_len = 0;
    uint8_t blocks_compressed = 0;
    uint32_t flags = 0;
  };
  void reset();
  void process_chunk(const uint8_t* chunk, size_t len);
  void merge_cv(const uint32_t cv[8]);
  void output_chunk(const ChunkState& state, const uint8_t* data, size_t len, uint32_t out16[16]);

  uint32_t key_[8]{};
  uint32_t flags_ = 0;
  uint64_t chunks_done_ = 0;
  uint8_t buf_[1024]{};
  size_t buf_len_ = 0;
  std::vector<std::array<uint32_t, 8>> stack_;
};

class Sha256 {
 public:
  Sha256();
  void update(const void* data, size_t len);
  std::array<uint8_t, 32> finalize();

 private:
  void block(const uint8_t* p);
  uint32_t h_[8]{};
  uint8_t buf_[64]{};
  size_t buf_len_ = 0;
  uint64_t total_ = 0;
};

// Streaming zstd decompressor: pulls compressed bytes from the caller and
// feeds decompressed chunks to a callback. Enforces an output cap so a hostile
// stream cannot allocate without bound.
class ZstdStream {
 public:
  ZstdStream();
  ~ZstdStream();
  ZstdStream(const ZstdStream&) = delete;
  ZstdStream& operator=(const ZstdStream&) = delete;

  // `next` fills `buf` and returns bytes read (0 at end, -1 on error).
  // `sink` consumes produced bytes and may abort by returning false.
  // Returns false on any decompression or cap error.
  bool run(const std::function<int(uint8_t*, size_t)>& next, uint64_t max_output,
           const std::function<bool(const uint8_t*, size_t)>& sink, uint64_t* written_out);

 private:
  void* ctx_ = nullptr;
};

}  // namespace xwi
