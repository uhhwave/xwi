#include "common.h"

#include <zstd.h>

#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <cwchar>

namespace xwi {

// ---------------------------------------------------------------------------
// Strings
// ---------------------------------------------------------------------------

std::wstring utf8_to_wide(const std::string& value) {
  if (value.empty()) return std::wstring();
  int need = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, value.data(),
                                 static_cast<int>(value.size()), nullptr, 0);
  if (need <= 0) {
    // Invalid UTF-8 slips through as replacement characters rather than
    // failing here; parsers validate strings before they reach the UI.
    need = MultiByteToWideChar(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), nullptr, 0);
    if (need <= 0) return std::wstring();
  }
  std::wstring out(static_cast<size_t>(need), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), out.data(), need);
  return out;
}

std::string wide_to_utf8(const std::wstring& value) {
  if (value.empty()) return std::string();
  int need = WideCharToMultiByte(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), nullptr, 0,
                                 nullptr, nullptr);
  if (need <= 0) return std::string();
  std::string out(static_cast<size_t>(need), '\0');
  WideCharToMultiByte(CP_UTF8, 0, value.data(), static_cast<int>(value.size()), out.data(), need, nullptr,
                      nullptr);
  return out;
}

std::wstring format(const wchar_t* fmt, ...) {
  va_list args;
  va_start(args, fmt);
  va_list copy;
  va_copy(copy, args);
  const int need = _vscwprintf(fmt, copy);
  va_end(copy);
  if (need <= 0) {
    va_end(args);
    return std::wstring();
  }
  std::wstring out(static_cast<size_t>(need) + 1, L'\0');
  _vsnwprintf_s(out.data(), out.size(), _TRUNCATE, fmt, args);
  va_end(args);
  out.resize(static_cast<size_t>(need));
  return out;
}

std::string hex(const uint8_t* data, size_t len) {
  static const char kDigits[] = "0123456789abcdef";
  std::string out;
  out.reserve(len * 2);
  for (size_t i = 0; i < len; ++i) {
    out.push_back(kDigits[data[i] >> 4]);
    out.push_back(kDigits[data[i] & 0x0F]);
  }
  return out;
}

std::wstring lower_wide(std::wstring value) {
  if (!value.empty()) CharLowerBuffW(value.data(), static_cast<DWORD>(value.size()));
  return value;
}

std::string lower_ascii(std::string value) {
  for (char& c : value) {
    if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
  }
  return value;
}

namespace {
std::wstring g_log_path;
}  // namespace

void log_set_path(const std::wstring& path) {
  g_log_path = path;
  if (!path.empty()) {
    const std::wstring dir = path.find_last_of(L"\\/") == std::wstring::npos
                                 ? std::wstring()
                                 : path.substr(0, path.find_last_of(L"\\/"));
    if (!dir.empty()) CreateDirectoryW(dir.c_str(), nullptr);
  }
}

std::wstring log_path() { return g_log_path; }

void log_line(const std::wstring& line) {
  OutputDebugStringW((line + L"\n").c_str());
  if (g_log_path.empty()) return;
  const std::string utf8 = wide_to_utf8(line) + "\r\n";
  HANDLE h = CreateFileW(g_log_path.c_str(), FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
                         nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (h == INVALID_HANDLE_VALUE) return;
  DWORD written = 0;
  WriteFile(h, utf8.data(), static_cast<DWORD>(utf8.size()), &written, nullptr);
  CloseHandle(h);
}

// ---------------------------------------------------------------------------
// ByteReader
// ---------------------------------------------------------------------------

bool ByteReader::take(size_t n, const uint8_t*& out) {
  if (n > remaining()) return false;
  out = data + pos;
  pos += n;
  return true;
}

bool ByteReader::u8(uint8_t& v) {
  const uint8_t* p = nullptr;
  if (!take(1, p)) return false;
  v = p[0];
  return true;
}

bool ByteReader::u16(uint16_t& v) {
  const uint8_t* p = nullptr;
  if (!take(2, p)) return false;
  v = static_cast<uint16_t>(p[0] | (p[1] << 8));
  return true;
}

bool ByteReader::u32(uint32_t& v) {
  const uint8_t* p = nullptr;
  if (!take(4, p)) return false;
  v = static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
      (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
  return true;
}

bool ByteReader::u64(uint64_t& v) {
  const uint8_t* p = nullptr;
  if (!take(8, p)) return false;
  v = 0;
  for (int i = 7; i >= 0; --i) v = (v << 8) | p[i];
  return true;
}

bool ByteReader::f32(float& v) {
  uint32_t bits = 0;
  if (!u32(bits)) return false;
  std::memcpy(&v, &bits, sizeof(v));
  return true;
}

bool ByteReader::bytes(const uint8_t*& out, size_t& len) {
  uint32_t n = 0;
  if (!u32(n)) return false;
  if (n > remaining()) return false;
  if (!take(n, out)) return false;
  len = n;
  return true;
}

bool ByteReader::str(std::string& out) {
  const uint8_t* p = nullptr;
  size_t n = 0;
  if (!bytes(p, n)) return false;
  out.assign(reinterpret_cast<const char*>(p), n);
  return true;
}

bool ByteReader::tlv(uint16_t& tag, uint16_t& version, const uint8_t*& payload, size_t& plen) {
  if (remaining() < 8) return false;
  if (!u16(tag) || !u16(version)) return false;
  uint32_t len = 0;
  if (!u32(len)) return false;
  if (len > remaining()) return false;
  if (!take(len, payload)) return false;
  plen = len;
  return true;
}

bool ByteReader::tlvs(std::vector<Tlv>& out) {
  while (!empty()) {
    Tlv t;
    if (!tlv(t.tag, t.version, t.payload, t.length)) return false;
    out.push_back(t);
  }
  return true;
}

const Tlv* find_tlv(const std::vector<Tlv>& fields, uint16_t tag, bool* duplicate) {
  const Tlv* found = nullptr;
  bool dup = false;
  for (const Tlv& f : fields) {
    if (f.tag != tag || f.version != 1) continue;
    if (found) dup = true;
    else found = &f;
  }
  if (duplicate) *duplicate = dup;
  return found;
}

bool value_str(const Tlv& field, std::string& out) {
  ByteReader r(field.payload, field.length);
  if (!r.str(out)) return false;
  return r.empty();
}

bool value_u16(const Tlv& field, uint16_t& out) {
  if (field.length != 2) return false;
  out = static_cast<uint16_t>(field.payload[0] | (field.payload[1] << 8));
  return true;
}

bool value_u32(const Tlv& field, uint32_t& out) {
  if (field.length != 4) return false;
  out = static_cast<uint32_t>(field.payload[0]) | (static_cast<uint32_t>(field.payload[1]) << 8) |
        (static_cast<uint32_t>(field.payload[2]) << 16) | (static_cast<uint32_t>(field.payload[3]) << 24);
  return true;
}

bool value_u64(const Tlv& field, uint64_t& out) {
  if (field.length != 8) return false;
  uint64_t v = 0;
  for (int i = 7; i >= 0; --i) v = (v << 8) | field.payload[i];
  out = v;
  return true;
}

bool value_f32(const Tlv& field, float& out) {
  uint32_t bits = 0;
  if (!value_u32(field, bits)) return false;
  std::memcpy(&out, &bits, sizeof(out));
  return out == out && out < 1e30f && out > -1e30f;
}

// ---------------------------------------------------------------------------
// BLAKE3
// ---------------------------------------------------------------------------

namespace {

constexpr uint32_t kB3Iv[8] = {0x6A09E667u, 0xBB67AE85u, 0x3C6EF372u, 0xA54FF53Au,
                               0x510E527Fu, 0x9B05688Cu, 0x1F83D9ABu, 0x5BE0CD19u};
constexpr uint32_t kB3ChunkStart = 1;
constexpr uint32_t kB3ChunkEnd = 2;
constexpr uint32_t kB3Parent = 4;
constexpr uint32_t kB3Root = 8;

inline uint32_t rotr32(uint32_t x, int n) { return (x >> n) | (x << (32 - n)); }

inline void b3_g(uint32_t s[16], int a, int b, int c, int d, uint32_t mx, uint32_t my) {
  s[a] = s[a] + s[b] + mx;
  s[d] = rotr32(s[d] ^ s[a], 16);
  s[c] = s[c] + s[d];
  s[b] = rotr32(s[b] ^ s[c], 12);
  s[a] = s[a] + s[b] + my;
  s[d] = rotr32(s[d] ^ s[a], 8);
  s[c] = s[c] + s[d];
  s[b] = rotr32(s[b] ^ s[c], 7);
}

void b3_compress(const uint32_t cv[8], const uint32_t block[16], uint64_t counter, uint32_t block_len,
                 uint32_t flags, uint32_t out[16]) {
  uint32_t s[16];
  for (int i = 0; i < 8; ++i) s[i] = cv[i];
  for (int i = 0; i < 4; ++i) s[8 + i] = kB3Iv[i];
  s[12] = static_cast<uint32_t>(counter);
  s[13] = static_cast<uint32_t>(counter >> 32);
  s[14] = block_len;
  s[15] = flags;
  uint32_t m[16];
  std::memcpy(m, block, sizeof(m));
  static constexpr uint8_t kPerm[16] = {2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8};
  for (int round = 0; round < 7; ++round) {
    b3_g(s, 0, 4, 8, 12, m[0], m[1]);
    b3_g(s, 1, 5, 9, 13, m[2], m[3]);
    b3_g(s, 2, 6, 10, 14, m[4], m[5]);
    b3_g(s, 3, 7, 11, 15, m[6], m[7]);
    b3_g(s, 0, 5, 10, 15, m[8], m[9]);
    b3_g(s, 1, 6, 11, 12, m[10], m[11]);
    b3_g(s, 2, 7, 8, 13, m[12], m[13]);
    b3_g(s, 3, 4, 9, 14, m[14], m[15]);
    if (round < 6) {
      uint32_t p[16];
      for (int i = 0; i < 16; ++i) p[i] = m[kPerm[i]];
      std::memcpy(m, p, sizeof(m));
    }
  }
  for (int i = 0; i < 8; ++i) {
    s[i] ^= s[i + 8];
    s[i + 8] ^= cv[i];
  }
  std::memcpy(out, s, sizeof(s));
}

void b3_load_block(const uint8_t* p, uint32_t block[16]) {
  for (int i = 0; i < 16; ++i) {
    block[i] = static_cast<uint32_t>(p[4 * i]) | (static_cast<uint32_t>(p[4 * i + 1]) << 8) |
               (static_cast<uint32_t>(p[4 * i + 2]) << 16) | (static_cast<uint32_t>(p[4 * i + 3]) << 24);
  }
}

// Computes the chaining value (first 8 output words) of one chunk.
void b3_chunk_cv(const uint8_t* data, size_t len, uint64_t counter, uint32_t flags, uint32_t out_cv[8]) {
  uint32_t cv[8];
  std::memcpy(cv, kB3Iv, sizeof(cv));
  if (flags != 0) {
    // Keyed/derived modes are unused in v1; cv starts at IV for the unkeyed hash.
  }
  size_t pos = 0;
  size_t remaining = len;
  uint8_t blocks = 0;
  uint32_t out[16];
  while (remaining > 64) {
    uint32_t block[16];
    b3_load_block(data + pos, block);
    const uint32_t f = flags | (blocks == 0 ? kB3ChunkStart : 0);
    b3_compress(cv, block, counter, 64, f, out);
    std::memcpy(cv, out, 32);
    blocks++;
    pos += 64;
    remaining -= 64;
  }
  uint8_t last[64] = {0};
  if (remaining > 0) std::memcpy(last, data + pos, remaining);
  uint32_t block[16];
  b3_load_block(last, block);
  const uint32_t f = flags | kB3ChunkEnd | (blocks == 0 ? kB3ChunkStart : 0);
  b3_compress(cv, block, counter, static_cast<uint32_t>(remaining), f, out);
  std::memcpy(out_cv, out, 32);
}

}  // namespace

Blake3::Blake3() { reset(); }

void Blake3::reset() {
  std::memcpy(key_, kB3Iv, sizeof(key_));
  flags_ = 0;
  chunks_done_ = 0;
  buf_len_ = 0;
  stack_.clear();
}

void Blake3::merge_cv(const uint32_t in_cv[8]) {
  uint32_t cv[8];
  std::memcpy(cv, in_cv, sizeof(cv));
  uint64_t total = chunks_done_ + 1;
  while ((total & 1) == 0 && !stack_.empty()) {
    uint32_t words[16];
    std::memcpy(words, stack_.back().data(), 32);
    std::memcpy(words + 8, cv, 32);
    uint32_t out[16];
    b3_compress(key_, words, 0, 64, flags_ | kB3Parent, out);
    std::memcpy(cv, out, 32);
    stack_.pop_back();
    total >>= 1;
  }
  std::array<uint32_t, 8> entry;
  std::memcpy(entry.data(), cv, 32);
  stack_.push_back(entry);
  chunks_done_++;
}

void Blake3::process_chunk(const uint8_t* chunk, size_t len) {
  uint32_t cv[8];
  b3_chunk_cv(chunk, len, chunks_done_, flags_, cv);
  merge_cv(cv);
}

void Blake3::update(const void* data, size_t len) {
  const uint8_t* p = static_cast<const uint8_t*>(data);
  while (len > 0) {
    if (buf_len_ == 0 && len > 1024) {
      process_chunk(p, 1024);
      p += 1024;
      len -= 1024;
      continue;
    }
    size_t take = 1024 - buf_len_;
    if (take > len) take = len;
    std::memcpy(buf_ + buf_len_, p, take);
    buf_len_ += take;
    p += take;
    len -= take;
    if (buf_len_ == 1024 && len > 0) {
      process_chunk(buf_, 1024);
      buf_len_ = 0;
    }
  }
}

std::array<uint8_t, 32> Blake3::finalize() {
  // Final chunk output (chunk not yet committed to the tree).
  uint32_t ch_cv[8];
  std::memcpy(ch_cv, key_, 32);
  size_t pos = 0;
  size_t remaining = buf_len_;
  uint8_t blocks = 0;
  uint32_t out[16];
  while (remaining > 64) {
    uint32_t block[16];
    b3_load_block(buf_ + pos, block);
    const uint32_t f = flags_ | (blocks == 0 ? kB3ChunkStart : 0);
    b3_compress(ch_cv, block, chunks_done_, 64, f, out);
    std::memcpy(ch_cv, out, 32);
    blocks++;
    pos += 64;
    remaining -= 64;
  }
  uint8_t last[64] = {0};
  if (remaining > 0) std::memcpy(last, buf_ + pos, remaining);
  uint32_t in_cv[8];
  std::memcpy(in_cv, ch_cv, 32);
  uint32_t words[16];
  b3_load_block(last, words);
  uint32_t block_len = static_cast<uint32_t>(remaining);
  uint32_t out_flags = flags_ | kB3ChunkEnd | (blocks == 0 ? kB3ChunkStart : 0);

  uint64_t counter = chunks_done_;
  while (!stack_.empty()) {
    b3_compress(in_cv, words, counter, block_len, out_flags, out);
    uint32_t parent_words[16];
    std::memcpy(parent_words, stack_.back().data(), 32);
    std::memcpy(parent_words + 8, out, 32);
    stack_.pop_back();
    std::memcpy(in_cv, key_, 32);
    std::memcpy(words, parent_words, sizeof(words));
    block_len = 64;
    out_flags = flags_ | kB3Parent;
    counter = 0;
  }
  b3_compress(in_cv, words, counter, block_len, out_flags | kB3Root, out);
  std::array<uint8_t, 32> result{};
  for (int i = 0; i < 8; ++i) {
    result[4 * i] = static_cast<uint8_t>(out[i]);
    result[4 * i + 1] = static_cast<uint8_t>(out[i] >> 8);
    result[4 * i + 2] = static_cast<uint8_t>(out[i] >> 16);
    result[4 * i + 3] = static_cast<uint8_t>(out[i] >> 24);
  }
  reset();
  return result;
}

// ---------------------------------------------------------------------------
// SHA-256
// ---------------------------------------------------------------------------

namespace {

constexpr uint32_t kShaK[64] = {
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2};

inline uint32_t rotr32s(uint32_t x, int n) { return (x >> n) | (x << (32 - n)); }

}  // namespace

Sha256::Sha256() {
  h_[0] = 0x6a09e667;
  h_[1] = 0xbb67ae85;
  h_[2] = 0x3c6ef372;
  h_[3] = 0xa54ff53a;
  h_[4] = 0x510e527f;
  h_[5] = 0x9b05688c;
  h_[6] = 0x1f83d9ab;
  h_[7] = 0x5be0cd19;
}

void Sha256::block(const uint8_t* p) {
  uint32_t w[64];
  for (int i = 0; i < 16; ++i) {
    w[i] = (static_cast<uint32_t>(p[4 * i]) << 24) | (static_cast<uint32_t>(p[4 * i + 1]) << 16) |
           (static_cast<uint32_t>(p[4 * i + 2]) << 8) | static_cast<uint32_t>(p[4 * i + 3]);
  }
  for (int i = 16; i < 64; ++i) {
    const uint32_t s0 = rotr32s(w[i - 15], 7) ^ rotr32s(w[i - 15], 18) ^ (w[i - 15] >> 3);
    const uint32_t s1 = rotr32s(w[i - 2], 17) ^ rotr32s(w[i - 2], 19) ^ (w[i - 2] >> 10);
    w[i] = w[i - 16] + s0 + w[i - 7] + s1;
  }
  uint32_t a = h_[0], b = h_[1], c = h_[2], d = h_[3], e = h_[4], f = h_[5], g = h_[6], h = h_[7];
  for (int i = 0; i < 64; ++i) {
    const uint32_t s1 = rotr32s(e, 6) ^ rotr32s(e, 11) ^ rotr32s(e, 25);
    const uint32_t ch = (e & f) ^ (~e & g);
    const uint32_t t1 = h + s1 + ch + kShaK[i] + w[i];
    const uint32_t s0 = rotr32s(a, 2) ^ rotr32s(a, 13) ^ rotr32s(a, 22);
    const uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
    const uint32_t t2 = s0 + maj;
    h = g;
    g = f;
    f = e;
    e = d + t1;
    d = c;
    c = b;
    b = a;
    a = t1 + t2;
  }
  h_[0] += a;
  h_[1] += b;
  h_[2] += c;
  h_[3] += d;
  h_[4] += e;
  h_[5] += f;
  h_[6] += g;
  h_[7] += h;
}

void Sha256::update(const void* data, size_t len) {
  const uint8_t* p = static_cast<const uint8_t*>(data);
  total_ += len;
  if (buf_len_ > 0) {
    size_t take = 64 - buf_len_;
    if (take > len) take = len;
    std::memcpy(buf_ + buf_len_, p, take);
    buf_len_ += take;
    p += take;
    len -= take;
    if (buf_len_ == 64) {
      block(buf_);
      buf_len_ = 0;
    }
  }
  while (len >= 64) {
    block(p);
    p += 64;
    len -= 64;
  }
  if (len > 0) {
    std::memcpy(buf_, p, len);
    buf_len_ = len;
  }
}

std::array<uint8_t, 32> Sha256::finalize() {
  const uint64_t bits = total_ * 8;
  uint8_t pad[72];
  std::memset(pad, 0, sizeof(pad));
  pad[0] = 0x80;
  size_t pad_len = (buf_len_ < 56) ? (56 - buf_len_) : (120 - buf_len_);
  for (int i = 0; i < 8; ++i) pad[pad_len + i] = static_cast<uint8_t>(bits >> (56 - 8 * i));
  update(pad, pad_len + 8);
  std::array<uint8_t, 32> out{};
  for (int i = 0; i < 8; ++i) {
    out[4 * i] = static_cast<uint8_t>(h_[i] >> 24);
    out[4 * i + 1] = static_cast<uint8_t>(h_[i] >> 16);
    out[4 * i + 2] = static_cast<uint8_t>(h_[i] >> 8);
    out[4 * i + 3] = static_cast<uint8_t>(h_[i]);
  }
  return out;
}

// ---------------------------------------------------------------------------
// ZstdStream
// ---------------------------------------------------------------------------

ZstdStream::ZstdStream() { ctx_ = ZSTD_createDCtx(); }

ZstdStream::~ZstdStream() {
  if (ctx_) ZSTD_freeDCtx(static_cast<ZSTD_DCtx*>(ctx_));
}

bool ZstdStream::run(const std::function<int(uint8_t*, size_t)>& next, uint64_t max_output,
                     const std::function<bool(const uint8_t*, size_t)>& sink, uint64_t* written_out) {
  if (!ctx_) return false;
  ZSTD_DCtx* dctx = static_cast<ZSTD_DCtx*>(ctx_);
  ZSTD_DCtx_reset(dctx, ZSTD_reset_session_only);
  std::vector<uint8_t> inbuf(ZSTD_DStreamInSize());
  std::vector<uint8_t> outbuf(ZSTD_DStreamOutSize());
  ZSTD_inBuffer in{inbuf.data(), 0, 0};
  uint64_t total = 0;
  size_t last_ret = 1;
  bool any_frame = false;
  while (true) {
    if (in.pos == in.size) {
      const int n = next(inbuf.data(), inbuf.size());
      if (n < 0) return false;
      if (n == 0) break;
      in.size = static_cast<size_t>(n);
      in.pos = 0;
    }
    while (in.pos < in.size) {
      ZSTD_outBuffer out{outbuf.data(), outbuf.size(), 0};
      const size_t ret = ZSTD_decompressStream(dctx, &out, &in);
      if (ZSTD_isError(ret)) return false;
      last_ret = ret;
      any_frame = true;
      if (out.pos > 0) {
        if (static_cast<uint64_t>(out.pos) > max_output - total) return false;
        total += out.pos;
        if (!sink(outbuf.data(), out.pos)) return false;
      }
    }
  }
  if (!any_frame || last_ret != 0) return false;
  if (written_out) *written_out = total;
  return true;
}

}  // namespace xwi
