#include "dat.h"

#include <cstring>
#include <unordered_set>

namespace xwi {

namespace {

void put_u16(std::vector<uint8_t>& out, uint16_t v) {
  out.push_back(static_cast<uint8_t>(v));
  out.push_back(static_cast<uint8_t>(v >> 8));
}
void put_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (int i = 0; i < 4; ++i) out.push_back(static_cast<uint8_t>(v >> (8 * i)));
}
void put_u64(std::vector<uint8_t>& out, uint64_t v) {
  for (int i = 0; i < 8; ++i) out.push_back(static_cast<uint8_t>(v >> (8 * i)));
}
void put_str(std::vector<uint8_t>& out, const std::string& s) {
  put_u32(out, static_cast<uint32_t>(s.size()));
  out.insert(out.end(), s.begin(), s.end());
}
void put_bytes(std::vector<uint8_t>& out, const uint8_t* data, size_t len) {
  put_u32(out, static_cast<uint32_t>(len));
  out.insert(out.end(), data, data + len);
}
void put_tlv(std::vector<uint8_t>& out, uint16_t tag, const std::vector<uint8_t>& payload) {
  put_u16(out, tag);
  put_u16(out, 1);
  put_u32(out, static_cast<uint32_t>(payload.size()));
  out.insert(out.end(), payload.begin(), payload.end());
}

bool take_u32(ByteReader& r, uint32_t& v) { return r.u32(v); }

uint16_t rd16(const uint8_t* p) { return static_cast<uint16_t>(p[0] | (p[1] << 8)); }
uint32_t rd32(const uint8_t* p) {
  return static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
         (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
}

}  // namespace

std::vector<uint8_t> UninstallData::encode() const {
  std::vector<uint8_t> payload;

  // 1: journal
  {
    std::vector<uint8_t> section;
    for (const JournalEntry& e : journal) {
      std::vector<uint8_t> p;
      switch (e.kind) {
        case kJournalFile:
          put_str(p, e.path);
          put_u64(p, e.size);
          p.insert(p.end(), e.hash.begin(), e.hash.end());
          put_tlv(section, 1, p);
          break;
        case kJournalRegistry:
          put_u16(p, e.hive);
          put_str(p, e.key);
          put_str(p, e.value_name);
          p.push_back(e.created_value ? 1 : 0);
          p.push_back(e.created_key ? 1 : 0);
          put_tlv(section, 2, p);
          break;
        case kJournalShortcut:
          put_str(p, e.path);
          put_tlv(section, 3, p);
          break;
        case kJournalDirectory:
          put_str(p, e.path);
          put_tlv(section, 4, p);
          break;
        case kJournalRestore:
          put_str(p, e.path);
          put_str(p, e.backup);
          put_tlv(section, 5, p);
          break;
        default:
          break;
      }
    }
    put_tlv(payload, 1, section);
  }
  // 2: arp
  {
    std::vector<uint8_t> p;
    auto str_field = [&](uint16_t tag, const std::string& s) {
      std::vector<uint8_t> b;
      put_str(b, s);
      put_tlv(p, tag, b);
    };
    str_field(1, display_name);
    str_field(2, version);
    str_field(3, publisher);
    str_field(4, icon);
    str_field(5, install_location);
    put_tlv(payload, 2, p);
  }
  // 3: overrides
  {
    std::vector<uint8_t> p;
    std::vector<uint8_t> b;
    put_str(b, window_title);
    put_tlv(p, 1, b);
    put_tlv(p, 2, {static_cast<uint8_t>(rtl ? 1 : 0)});
    for (const auto& [id, text] : strings) {
      std::vector<uint8_t> s;
      put_u32(s, id);
      put_str(s, text);
      put_tlv(p, 3, s);
    }
    for (const auto& [tag, value] : theme_tokens) {
      std::vector<uint8_t> s;
      put_u16(s, tag);
      put_bytes(s, value.data(), value.size());
      put_tlv(p, 4, s);
    }
    put_tlv(payload, 3, p);
  }
  // 4: options
  {
    std::vector<uint8_t> p;
    std::vector<uint8_t> b;
    put_u16(b, scope);
    put_tlv(p, 1, b);
    b.clear();
    put_str(b, launch);
    put_tlv(p, 2, b);
    put_tlv(p, 3, {telemetry});
    put_tlv(payload, 4, p);
  }

  std::vector<uint8_t> out;
  static const uint8_t kMagic[8] = {'X', 'W', 'I', 'D', 'A', 'T', '1', 0};
  out.insert(out.end(), kMagic, kMagic + 8);
  put_u16(out, kDatVersion);
  put_u16(out, committed ? kDatFlagCommitted : 0);
  put_u32(out, static_cast<uint32_t>(payload.size()));
  out.insert(out.end(), payload.begin(), payload.end());
  return out;
}

bool UninstallData::decode(const uint8_t* data, size_t len, UninstallData& out, std::wstring& err) {
  if (len < 16) {
    err = L"unins000.dat is truncated";
    return false;
  }
  static const uint8_t kMagic[8] = {'X', 'W', 'I', 'D', 'A', 'T', '1', 0};
  if (std::memcmp(data, kMagic, 8) != 0) {
    err = L"unins000.dat has bad magic";
    return false;
  }
  if (rd16(data + 8) != kDatVersion) {
    err = L"unins000.dat has an unsupported version";
    return false;
  }
  const uint16_t flags = rd16(data + 10);
  if (flags & ~kDatFlagCommitted) {
    err = L"unins000.dat has unknown flags";
    return false;
  }
  const uint32_t payload_size = rd32(data + 12);
  if (static_cast<size_t>(payload_size) != len - 16) {
    err = L"unins000.dat payload size does not match the file";
    return false;
  }
  UninstallData result;
  result.committed = (flags & kDatFlagCommitted) != 0;

  ByteReader r(data + 16, payload_size);
  bool have_journal = false, have_arp = false, have_options = false;
  while (!r.empty()) {
    uint16_t tag = 0, version = 0;
    uint32_t plen = 0;
    const uint8_t* p = nullptr;
    if (!r.u16(tag) || !r.u16(version) || !r.u32(plen) || plen > r.remaining() || !r.take(plen, p)) {
      err = L"unins000.dat has a truncated section";
      return false;
    }
    if (version != 1) continue;
    ByteReader sr(p, plen);
    switch (tag) {
      case 1: {
        if (have_journal) {
          err = L"unins000.dat has a duplicate journal section";
          return false;
        }
        have_journal = true;
        while (!sr.empty()) {
          uint16_t etag = 0, ever = 0;
          uint32_t elen = 0;
          const uint8_t* ep = nullptr;
          if (!sr.u16(etag) || !sr.u16(ever) || !sr.u32(elen) || elen > sr.remaining() || !sr.take(elen, ep)) {
            err = L"unins000.dat has a truncated journal entry";
            return false;
          }
          if (ever != 1) continue;
          ByteReader er(ep, elen);
          JournalEntry e;
          switch (etag) {
            case 1: {
              e.kind = kJournalFile;
              if (!er.str(e.path) || !er.u64(e.size) || er.remaining() < 32) {
                err = L"unins000.dat has a malformed file journal entry";
                return false;
              }
              const uint8_t* hp = nullptr;
              er.take(32, hp);
              std::memcpy(e.hash.data(), hp, 32);
              break;
            }
            case 2: {
              e.kind = kJournalRegistry;
              uint8_t cv = 0, ck = 0;
              if (!er.u16(e.hive) || !er.str(e.key) || !er.str(e.value_name) || !er.u8(cv) || !er.u8(ck)) {
                err = L"unins000.dat has a malformed registry journal entry";
                return false;
              }
              e.created_value = cv != 0;
              e.created_key = ck != 0;
              break;
            }
            case 3:
              e.kind = kJournalShortcut;
              if (!er.str(e.path)) {
                err = L"unins000.dat has a malformed shortcut journal entry";
                return false;
              }
              break;
            case 4:
              e.kind = kJournalDirectory;
              if (!er.str(e.path)) {
                err = L"unins000.dat has a malformed directory journal entry";
                return false;
              }
              break;
            case 5:
              e.kind = kJournalRestore;
              if (!er.str(e.path) || !er.str(e.backup)) {
                err = L"unins000.dat has a malformed restore journal entry";
                return false;
              }
              break;
            default:
              err = L"unins000.dat has an unknown journal entry tag";
              return false;
          }
          if (!er.empty()) {
            err = L"unins000.dat has trailing bytes in a journal entry";
            return false;
          }
          if (e.kind == kJournalFile || e.kind == kJournalShortcut || e.kind == kJournalDirectory ||
              e.kind == kJournalRestore) {
            if (e.path.empty()) {
              err = L"unins000.dat has an empty journal path";
              return false;
            }
          }
          if (e.kind == kJournalRestore && e.backup.empty()) {
            err = L"unins000.dat has an empty restore backup path";
            return false;
          }
          if (e.kind == kJournalRegistry && e.key.empty()) {
            err = L"unins000.dat has an empty registry key";
            return false;
          }
          result.journal.push_back(std::move(e));
        }
        break;
      }
      case 2: {
        if (have_arp) {
          err = L"unins000.dat has a duplicate arp section";
          return false;
        }
        have_arp = true;
        std::vector<Tlv> fields;
        if (!sr.tlvs(fields)) {
          err = L"unins000.dat has a malformed arp section";
          return false;
        }
        auto req = [&](uint16_t tag, std::string& dst) -> bool {
          bool dup = false;
          const Tlv* f = find_tlv(fields, tag, &dup);
          if (!f || dup || !value_str(*f, dst)) return false;
          return true;
        };
        if (!req(1, result.display_name) || !req(2, result.version) || !req(3, result.publisher) ||
            !req(4, result.icon) || !req(5, result.install_location)) {
          err = L"unins000.dat has a malformed arp field";
          return false;
        }
        break;
      }
      case 3: {
        std::vector<Tlv> fields;
        if (!sr.tlvs(fields)) {
          err = L"unins000.dat has a malformed overrides section";
          return false;
        }
        bool dup = false;
        const Tlv* title = find_tlv(fields, 1, &dup);
        if (!title || dup || !value_str(*title, result.window_title)) {
          err = L"unins000.dat has a malformed overrides title";
          return false;
        }
        bool dup_rtl = false;
        if (const Tlv* rtl = find_tlv(fields, 2, &dup_rtl)) {
          if (dup_rtl || rtl->length != 1) {
            err = L"unins000.dat has a malformed overrides rtl field";
            return false;
          }
          result.rtl = rtl->payload[0] != 0;
        }
        std::unordered_set<uint32_t> ids;
        for (const Tlv& f : fields) {
          if (f.version != 1) continue;
          if (f.tag == 3) {
            ByteReader fr(f.payload, f.length);
            uint32_t id = 0;
            std::string text;
            if (!fr.u32(id) || !fr.str(text) || !fr.empty()) {
              err = L"unins000.dat has a malformed override string";
              return false;
            }
            if (!ids.insert(id).second) {
              err = L"unins000.dat has a duplicate override string id";
              return false;
            }
            result.strings.emplace_back(id, std::move(text));
          } else if (f.tag == 4) {
            ByteReader fr(f.payload, f.length);
            uint16_t tok = 0;
            const uint8_t* vp = nullptr;
            size_t vn = 0;
            if (!fr.u16(tok) || !fr.bytes(vp, vn) || !fr.empty()) {
              err = L"unins000.dat has a malformed override theme token";
              return false;
            }
            if (tok >= 1 && tok <= 40) result.theme_tokens.emplace_back(tok, std::vector<uint8_t>(vp, vp + vn));
          }
        }
        break;
      }
      case 4: {
        if (have_options) {
          err = L"unins000.dat has a duplicate options section";
          return false;
        }
        have_options = true;
        std::vector<Tlv> fields;
        if (!sr.tlvs(fields)) {
          err = L"unins000.dat has a malformed options section";
          return false;
        }
        bool dup = false;
        const Tlv* scope = find_tlv(fields, 1, &dup);
        uint16_t scope_value = 0;
        if (!scope || dup || !value_u16(*scope, scope_value) || scope_value > 2) {
          err = L"unins000.dat has a malformed options scope";
          return false;
        }
        result.scope = scope_value;
        const Tlv* launch = find_tlv(fields, 2, &dup);
        if (!launch || dup || !value_str(*launch, result.launch)) {
          err = L"unins000.dat has a malformed options launch field";
          return false;
        }
        bool dup_tel = false;
        if (const Tlv* tel = find_tlv(fields, 3, &dup_tel)) {
          if (dup_tel || tel->length != 1 || tel->payload[0] > 1) {
            err = L"unins000.dat has a malformed options telemetry field";
            return false;
          }
          result.telemetry = tel->payload[0];
        }
        break;
      }
      default:
        break;
    }
  }
  if (!have_journal || !have_arp || !have_options) {
    err = L"unins000.dat is missing a required section";
    return false;
  }
  out = std::move(result);
  return true;
}

}  // namespace xwi
