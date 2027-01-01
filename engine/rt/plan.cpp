#include "plan.h"

#include <algorithm>
#include <cmath>
#include <cstring>
#include <cwchar>

namespace xwi {

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

Theme Theme::defaults() {
  Theme t;
  t.colors[0] = {0xFF, 0xFF, 0xFF, 0xFF};  // bg
  t.colors[1] = {0xF4, 0xF6, 0xF9, 0xFF};  // surface
  t.colors[2] = {0xE8, 0xEB, 0xF0, 0xFF};  // surface_alt
  t.colors[3] = {0x11, 0x18, 0x27, 0xFF};  // text
  t.colors[4] = {0x5A, 0x64, 0x72, 0xFF};  // muted
  t.colors[5] = {0x00, 0x00, 0x00, 0x00};  // accent: system
  t.colors[6] = {0xD3, 0xD9, 0xE2, 0xFF};  // border
  t.colors[7] = {0x17, 0x6B, 0x45, 0xFF};  // success
  t.colors[8] = {0xB4, 0x23, 0x18, 0xFF};  // danger
  t.colors[9] = {0xFF, 0xFF, 0xFF, 0xFF};  // on_accent
  t.has_dark = true;
  t.dark[0] = {0x0B, 0x0F, 0x16, 0xFF};
  t.dark[1] = {0x15, 0x1B, 0x26, 0xFF};
  t.dark[2] = {0x1F, 0x27, 0x33, 0xFF};
  t.dark[3] = {0xF2, 0xF5, 0xFA, 0xFF};
  t.dark[4] = {0xA7, 0xB0, 0xC0, 0xFF};
  t.dark[5] = {0x00, 0x00, 0x00, 0x00};
  t.dark[6] = {0x30, 0x3A, 0x48, 0xFF};
  t.dark[7] = {0x4A, 0xDE, 0x80, 0xFF};
  t.dark[8] = {0xF8, 0x71, 0x71, 0xFF};
  t.dark[9] = {0x0B, 0x0F, 0x16, 0xFF};
  return t;
}

bool Theme::apply_token(uint16_t tag, const uint8_t* p, size_t len) {
  auto color = [&](Rgba& c) -> bool {
    if (len != 4) return false;
    c = {p[0], p[1], p[2], p[3]};
    return true;
  };
  auto f32 = [&](float& v) -> bool {
    if (len != 4) return false;
    uint32_t bits = static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
                    (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
    float f = 0.0f;
    std::memcpy(&f, &bits, sizeof(f));
    if (!std::isfinite(f)) return false;
    v = f;
    return true;
  };
  auto u16 = [&](uint16_t& v) -> bool {
    if (len != 2) return false;
    v = static_cast<uint16_t>(p[0] | (p[1] << 8));
    return true;
  };
  auto u32 = [&](uint32_t& v) -> bool {
    if (len != 4) return false;
    v = static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) |
        (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
    return true;
  };
  auto text = [&](std::string& v) -> bool {
    v.assign(reinterpret_cast<const char*>(p), len);
    return v.size() <= 128;
  };
  auto palette = [&](Rgba* dst) -> bool {
    if (len != 40) return false;
    for (int i = 0; i < 10; ++i) {
      dst[i] = {p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]};
    }
    return true;
  };
  auto floats = [&](float* dst, size_t count) -> bool {
    if (len != count * 4) return false;
    for (size_t i = 0; i < count; ++i) {
      uint32_t bits = static_cast<uint32_t>(p[i * 4]) |
                      (static_cast<uint32_t>(p[i * 4 + 1]) << 8) |
                      (static_cast<uint32_t>(p[i * 4 + 2]) << 16) |
                      (static_cast<uint32_t>(p[i * 4 + 3]) << 24);
      float f = 0.0f;
      std::memcpy(&f, &bits, sizeof(f));
      if (!std::isfinite(f)) return false;
      dst[i] = f;
    }
    return true;
  };
  switch (tag) {
    case 1: return color(colors[0]);
    case 2: return color(colors[1]);
    case 3: return color(colors[2]);
    case 4: return color(colors[3]);
    case 5: return color(colors[4]);
    case 6: return color(colors[5]);
    case 7: return color(colors[6]);
    case 8: return color(colors[7]);
    case 9: return color(colors[8]);
    case 10: return color(colors[9]);
    case 11: return f32(radius_control);
    case 12: return f32(radius_card);
    case 13: return f32(spacing_base);
    case 14: return f32(spacing_scale);
    case 15: return text(family);
    case 16: return f32(display_scale);
    case 17: return f32(body_scale);
    case 18: return f32(caption_scale);
    case 19: {
      uint16_t v = 0;
      if (!u16(v) || v < 100 || v > 999) return false;
      weight_display = v;
      return true;
    }
    case 20: {
      uint16_t v = 0;
      if (!u16(v) || v < 100 || v > 999) return false;
      weight_body = v;
      return true;
    }
    case 21: return u16(enter_ms);
    case 22: return u16(exit_ms);
    case 23: return u16(curve);
    case 24: return f32(spring_stiffness);
    case 25: return f32(spring_damping);
    case 26: return u16(backdrop);
    case 27: return u16(corner);
    case 28: return u32(logo_file_id);
    case 29: return u32(hero_file_id);
    case 30: return u16(icon_set_id);
    case 31:
      if (!palette(light)) return false;
      has_light = true;
      return true;
    case 32:
      if (!palette(dark)) return false;
      has_dark = true;
      return true;
    case 33: {
      float values[7]{};
      if (!floats(values, 7)) return false;
      type_title = values[0];
      type_heading = values[1];
      type_body = values[2];
      type_caption = values[3];
      type_button = values[4];
      type_percent = values[5];
      type_logo = values[6];
      return true;
    }
    case 34: {
      if (len != 14) return false;
      // Mirror the writer's Theme::validate ranges so a corrupt plan cannot
      // drive the layout code with out-of-enum or sub-minimum values.
      auto at = [&](size_t i) { return static_cast<uint16_t>(p[i] | (p[i + 1] << 8)); };
      if (at(0) > 2 || at(2) > 1 || at(8) > 1) return false;
      if (at(10) < 640 || at(12) < 480) return false;
      layout_density = at(0);
      layout_progress = at(2);
      show_brand = p[4] != 0;
      show_medallion = p[5] != 0;
      show_scope = p[6] != 0;
      show_publisher = p[7] != 0;
      button_align = at(8);
      window_width = at(10);
      window_height = at(12);
      return true;
    }
    case 35: {
      float values[5]{};
      if (!floats(values, 5)) return false;
      card_border = values[0];
      control_border = values[1];
      ring_stroke = values[2];
      ring_radius = values[3];
      button_height = values[4];
      return true;
    }
    case 36: {
      if (len != 10) return false;
      uint16_t values[5]{};
      for (int i = 0; i < 5; ++i) {
        values[i] = static_cast<uint16_t>(p[i * 2] | (p[i * 2 + 1] << 8));
      }
      if (values[4] > 4) return false;
      if (values[0] > 10000 || values[1] > 10000 || values[2] > 10000 || values[3] > 10000)
        return false;
      hover_ms = values[0];
      press_ms = values[1];
      stagger_ms = values[2];
      progress_ms = values[3];
      progress_curve = values[4];
      return true;
    }
    case 37:
      if (len > 1024u * 1024u) return false;
      logo_data.assign(p, p + len);
      return true;
    case 38:
      if (len > 4u * 1024u * 1024u) return false;
      hero_data.assign(p, p + len);
      return true;
    case 39: {
      float value = 0.0f;
      if (!f32(value)) return false;
      if (value < 0.0f || value > 1.0f) return false;
      hero_opacity = value;
      return true;
    }
    case 40: {
      // Drag feel: u16 icon, 8xf32, u16 style, u8 title = 37 bytes. Mirror
      // the writer ranges so corrupt values cannot unbound the spring.
      if (len != 37) return false;
      auto u16at = [&](size_t off) {
        return static_cast<uint16_t>(p[off] | (p[off + 1] << 8));
      };
      auto f32at = [&](size_t off, float& v) {
        uint32_t bits = static_cast<uint32_t>(p[off]) | (static_cast<uint32_t>(p[off + 1]) << 8) |
                        (static_cast<uint32_t>(p[off + 2]) << 16) |
                        (static_cast<uint32_t>(p[off + 3]) << 24);
        float f = 0.0f;
        std::memcpy(&f, &bits, sizeof(f));
        if (!std::isfinite(f)) return false;
        v = f;
        return true;
      };
      const uint16_t icon_size = u16at(0);
      if (!(icon_size == 0 || (icon_size >= 48 && icon_size <= 320))) return false;
      float stiffness = 0.0f, damping = 0.0f, lift = 0.0f, tilt = 0.0f;
      float radius = 0.0f, strength = 0.0f, pulse = 0.0f, motion = 0.0f;
      if (!f32at(2, stiffness) || !f32at(6, damping) || !f32at(10, lift) ||
          !f32at(14, tilt) || !f32at(18, radius) || !f32at(22, strength) ||
          !f32at(26, pulse) || !f32at(30, motion))
        return false;
      auto in = [](float v, float lo, float hi) { return v >= lo && v <= hi; };
      if (!in(stiffness, 1.0f, 4000.0f) || !in(damping, 0.0f, 400.0f) ||
          !in(lift, 0.0f, 0.5f) || !in(tilt, 0.0f, 30.0f) ||
          !in(radius, 0.0f, 2.0f) || !in(strength, 0.0f, 1.0f) ||
          !in(pulse, 0.0f, 0.5f) || !in(motion, 0.0f, 3.0f))
        return false;
      const uint16_t style = u16at(34);
      if (style > 3) return false;
      drag_icon_size = icon_size;
      drag_follow_stiffness = stiffness;
      drag_follow_damping = damping;
      drag_lift_scale = lift;
      drag_tilt_degrees = tilt;
      drag_magnet_radius = radius;
      drag_magnet_strength = strength;
      drag_pulse_amount = pulse;
      drag_motion_amount = motion;
      drag_arrow_style = style;
      drag_show_title = p[36] != 0;
      return true;
    }
    case 41: {
      // Design axes and pacing: 5 x u16 = 10 bytes.
      if (len != 10) return false;
      auto u16at = [&](size_t off) {
        return static_cast<uint16_t>(p[off] | (p[off + 1] << 8));
      };
      const uint16_t composition = u16at(0);
      const uint16_t material = u16at(2);
      const uint16_t type_voice = u16at(4);
      const uint16_t install_ms = u16at(6);
      const uint16_t stage_ms = u16at(8);
      if (composition > 6 || material > 12 || type_voice > 4) return false;
      auto valid_pacing = [](uint16_t v) { return v == 0xFFFF || v <= 10000; };
      if (!valid_pacing(install_ms) || !valid_pacing(stage_ms)) return false;
      design_composition = composition;
      design_material = material;
      design_type_voice = type_voice;
      min_install_ms = install_ms;
      min_stage_ms = stage_ms;
      return true;
    }
    default: return true;  // unknown token: skip
  }
}

namespace {

template <typename T>
void put_le(std::vector<uint8_t>& out, T value) {
  for (size_t i = 0; i < sizeof(T); ++i) out.push_back(static_cast<uint8_t>(value >> (8 * i)));
}

void put_f32(std::vector<uint8_t>& out, float value) {
  uint32_t bits = 0;
  std::memcpy(&bits, &value, sizeof(bits));
  put_le<uint32_t>(out, bits);
}

}  // namespace

std::vector<uint8_t> Theme::token_value(uint16_t tag) const {
  std::vector<uint8_t> out;
  if (tag >= 1 && tag <= 10) {
    const Rgba& c = colors[tag - 1];
    out = {c.r, c.g, c.b, c.a};
    return out;
  }
  switch (tag) {
    case 11: put_f32(out, radius_control); break;
    case 12: put_f32(out, radius_card); break;
    case 13: put_f32(out, spacing_base); break;
    case 14: put_f32(out, spacing_scale); break;
    case 15:
      out.assign(family.begin(), family.end());
      break;
    case 16: put_f32(out, display_scale); break;
    case 17: put_f32(out, body_scale); break;
    case 18: put_f32(out, caption_scale); break;
    case 19: put_le<uint16_t>(out, weight_display); break;
    case 20: put_le<uint16_t>(out, weight_body); break;
    case 21: put_le<uint16_t>(out, enter_ms); break;
    case 22: put_le<uint16_t>(out, exit_ms); break;
    case 23: put_le<uint16_t>(out, curve); break;
    case 24: put_f32(out, spring_stiffness); break;
    case 25: put_f32(out, spring_damping); break;
    case 26: put_le<uint16_t>(out, backdrop); break;
    case 27: put_le<uint16_t>(out, corner); break;
    case 28: put_le<uint32_t>(out, logo_file_id); break;
    case 29: put_le<uint32_t>(out, hero_file_id); break;
    case 30: put_le<uint16_t>(out, icon_set_id); break;
    case 31:
      for (const Rgba& c : (has_light ? light : colors)) {
        out.push_back(c.r); out.push_back(c.g); out.push_back(c.b); out.push_back(c.a);
      }
      break;
    case 32:
      for (const Rgba& c : (has_dark ? dark : colors)) {
        out.push_back(c.r); out.push_back(c.g); out.push_back(c.b); out.push_back(c.a);
      }
      break;
    case 33:
      put_f32(out, type_title); put_f32(out, type_heading); put_f32(out, type_body);
      put_f32(out, type_caption); put_f32(out, type_button); put_f32(out, type_percent);
      put_f32(out, type_logo);
      break;
    case 34:
      put_le<uint16_t>(out, layout_density); put_le<uint16_t>(out, layout_progress);
      out.push_back(show_brand ? 1 : 0); out.push_back(show_medallion ? 1 : 0);
      out.push_back(show_scope ? 1 : 0); out.push_back(show_publisher ? 1 : 0);
      put_le<uint16_t>(out, button_align); put_le<uint16_t>(out, window_width);
      put_le<uint16_t>(out, window_height);
      break;
    case 35:
      put_f32(out, card_border); put_f32(out, control_border); put_f32(out, ring_stroke);
      put_f32(out, ring_radius); put_f32(out, button_height);
      break;
    case 36:
      put_le<uint16_t>(out, hover_ms); put_le<uint16_t>(out, press_ms);
      put_le<uint16_t>(out, stagger_ms); put_le<uint16_t>(out, progress_ms);
      put_le<uint16_t>(out, progress_curve);
      break;
    case 37:
      out = logo_data;
      break;
    case 38:
      out = hero_data;
      break;
    case 39:
      put_f32(out, hero_opacity);
      break;
    case 40:
      put_le<uint16_t>(out, drag_icon_size);
      put_f32(out, drag_follow_stiffness);
      put_f32(out, drag_follow_damping);
      put_f32(out, drag_lift_scale);
      put_f32(out, drag_tilt_degrees);
      put_f32(out, drag_magnet_radius);
      put_f32(out, drag_magnet_strength);
      put_f32(out, drag_pulse_amount);
      put_f32(out, drag_motion_amount);
      put_le<uint16_t>(out, drag_arrow_style);
      out.push_back(drag_show_title ? 1 : 0);
      break;
    case 41:
      put_le<uint16_t>(out, design_composition);
      put_le<uint16_t>(out, design_material);
      put_le<uint16_t>(out, design_type_voice);
      put_le<uint16_t>(out, min_install_ms);
      put_le<uint16_t>(out, min_stage_ms);
      break;
    default: break;
  }
  return out;
}

Theme Theme::from_tokens(const std::vector<std::pair<uint16_t, std::vector<uint8_t>>>& tokens) {
  Theme t = Theme::defaults();
  // Variants are opt-in: only a tag 31/32 carried by the plan enables them.
  // Without this, a single-palette theme (e.g. the light `vivid` preset) would
  // inherit the built-in dark fallback on a dark-mode system.
  t.has_light = false;
  t.has_dark = false;
  for (const auto& [tag, value] : tokens) {
    if (tag >= 1 && tag <= 41) t.apply_token(tag, value.data(), value.size());
  }
  return t;
}

const std::string* LocaleTable::lookup(uint32_t id) const {
  size_t lo = 0, hi = strings.size();
  while (lo < hi) {
    const size_t mid = lo + (hi - lo) / 2;
    if (strings[mid].first < id) lo = mid + 1;
    else if (strings[mid].first > id) hi = mid;
    else return &strings[mid].second;
  }
  return nullptr;
}

uint32_t string_id(const std::string& key) {
  Blake3 h;
  static const char kPrefix[] = "xwi.string:";
  h.update(kPrefix, sizeof(kPrefix) - 1);
  h.update(key.data(), key.size());
  const auto digest = h.finalize();
  const uint32_t raw = static_cast<uint32_t>(digest[0]) | (static_cast<uint32_t>(digest[1]) << 8) |
                       (static_cast<uint32_t>(digest[2]) << 16) |
                       (static_cast<uint32_t>(digest[3]) << 24);
  return raw & 0x7FFFFFFFu;
}

namespace {

bool is_reserved_device(const std::string& segment) {
  std::string base = segment.substr(0, segment.find('.'));
  base = lower_ascii(base);
  while (!base.empty() && base.back() == ' ') base.pop_back();
  if (base == "con" || base == "prn" || base == "aux" || base == "nul") return true;
  if (base.size() == 4 && (base.compare(0, 3, "com") == 0 || base.compare(0, 3, "lpt") == 0) &&
      base[3] >= '1' && base[3] <= '9') {
    return true;
  }
  // Windows also reserves the superscript forms COM¹/COM²/COM³ (and LPT…),
  // which are multi-byte in UTF-8; match the Rust writer's rule.
  if ((base.compare(0, 3, "com") == 0 || base.compare(0, 3, "lpt") == 0)) {
    const std::string rest = base.substr(3);
    if (rest == "\xC2\xB9" || rest == "\xC2\xB2" || rest == "\xC2\xB3") return true;
  }
  return false;
}

bool valid_segment(const std::string& seg) {
  if (seg.empty() || seg == "." || seg == "..") return false;
  if (seg.back() == '.' || seg.back() == ' ') return false;
  for (unsigned char c : seg) {
    if (c < 0x20 || c == 0x7F || c == ':' || c == '\\' || c == '/' || c == '<' || c == '>' ||
        c == '"' || c == '|' || c == '?' || c == '*') {
      return false;
    }
  }
  if (is_reserved_device(seg)) return false;
  return true;
}

}  // namespace

bool is_safe_relative_path(const std::string& path) {
  if (path.empty()) return false;
  if (path[0] == '/' || path[0] == '\\') return false;
  if (path.size() >= 2 && path[1] == ':') return false;
  if (path.back() == '/') return false;
  if (utf8_to_wide(path).size() > 32767) return false;
  size_t start = 0;
  while (start <= path.size()) {
    const size_t slash = path.find('/', start);
    const std::string seg = path.substr(start, slash == std::string::npos ? std::string::npos : slash - start);
    if (!valid_segment(seg)) return false;
    if (utf8_to_wide(seg).size() > 255) return false;
    if (slash == std::string::npos) break;
    start = slash + 1;
    if (start == path.size()) return false;
  }
  return true;
}

bool is_safe_bare_name(const std::string& name) {
  if (name.empty()) return false;
  if (utf8_to_wide(name).size() > 32767) return false;
  if (name == "." || name == "..") return false;
  if (name.find('/') != std::string::npos || name.find('\\') != std::string::npos) return false;
  if (name.find(':') != std::string::npos) return false;
  if (name.back() == '.' || name.back() == ' ') return false;
  for (unsigned char c : name) {
    if (c < 0x20 || c == 0x7F || c == '<' || c == '>' || c == '"' || c == '|' || c == '?' ||
        c == '*') {
      return false;
    }
  }
  if (name[0] == ' ') return false;
  return !is_reserved_device(name);
}

std::wstring join_install_path(const std::wstring& dir, const std::string& relative) {
  std::wstring rel = utf8_to_wide(relative);
  for (wchar_t& c : rel) {
    if (c == L'/') c = L'\\';
  }
  if (dir.empty()) return rel;
  if (dir.back() == L'\\') return dir + rel;
  return dir + L"\\" + rel;
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

namespace {

struct Reader {
  ByteReader r;
  std::wstring* err;
  const wchar_t* what;

  Reader(const uint8_t* p, size_t n, std::wstring* e, const wchar_t* w) : r(p, n), err(e), what(w) {}

  bool fail(const std::wstring& msg) {
    if (err->empty()) *err = std::wstring(what) + L": " + msg;
    return false;
  }
  bool tlvs(std::vector<Tlv>& out, const wchar_t* label) {
    if (!r.tlvs(out)) return fail(std::wstring(L"truncated TLV in ") + label);
    return true;
  }
};

bool unique_field(const std::vector<Tlv>& fields, uint16_t tag, const Tlv** out, std::wstring& err,
                  const wchar_t* what) {
  const Tlv* found = nullptr;
  int count = 0;
  for (const Tlv& f : fields) {
    if (f.tag == tag && f.version == 1) {
      found = &f;
      ++count;
    }
  }
  if (count == 0) {
    err = format(L"%s: missing required field %u", what, static_cast<unsigned>(tag));
    return false;
  }
  if (count > 1) {
    err = format(L"%s: duplicate field %u", what, static_cast<unsigned>(tag));
    return false;
  }
  *out = found;
  return true;
}

bool field_str(const std::vector<Tlv>& fields, uint16_t tag, std::string& out, std::wstring& err,
               const wchar_t* what, const wchar_t* name) {
  const Tlv* f = nullptr;
  if (!unique_field(fields, tag, &f, err, what)) return false;
  if (!value_str(*f, out)) {
    err = format(L"%s: field %s is not a valid string", what, name);
    return false;
  }
  return true;
}

bool field_u16(const std::vector<Tlv>& fields, uint16_t tag, uint16_t& out, std::wstring& err,
               const wchar_t* what, const wchar_t* name) {
  const Tlv* f = nullptr;
  if (!unique_field(fields, tag, &f, err, what)) return false;
  if (!value_u16(*f, out)) {
    err = format(L"%s: field %s must be a u16", what, name);
    return false;
  }
  return true;
}

bool field_u32(const std::vector<Tlv>& fields, uint16_t tag, uint32_t& out, std::wstring& err,
               const wchar_t* what, const wchar_t* name) {
  const Tlv* f = nullptr;
  if (!unique_field(fields, tag, &f, err, what)) return false;
  if (!value_u32(*f, out)) {
    err = format(L"%s: field %s must be a u32", what, name);
    return false;
  }
  return true;
}

bool field_bytes(const std::vector<Tlv>& fields, uint16_t tag, std::vector<uint8_t>& out, std::wstring& err,
                 const wchar_t* what, const wchar_t* name) {
  const Tlv* f = nullptr;
  if (!unique_field(fields, tag, &f, err, what)) return false;
  ByteReader r(f->payload, f->length);
  const uint8_t* p = nullptr;
  size_t n = 0;
  if (!r.bytes(p, n) || !r.empty()) {
    err = format(L"%s: field %s must be bytes", what, name);
    return false;
  }
  out.assign(p, p + n);
  return true;
}

bool parse_meta(const uint8_t* p, size_t n, Meta& meta, std::wstring& err) {
  std::vector<Tlv> fields;
  ByteReader r(p, n);
  if (!r.tlvs(fields)) {
    err = L"meta: truncated TLV";
    return false;
  }
  for (uint16_t tag = 1; tag <= 10; ++tag) {
    const Tlv* f = nullptr;
    if (!unique_field(fields, tag, &f, err, L"meta")) return false;
  }
  if (!field_str(fields, 1, meta.app_id, err, L"meta", L"app_id")) return false;
  if (!field_str(fields, 2, meta.name, err, L"meta", L"name")) return false;
  if (!field_str(fields, 3, meta.version, err, L"meta", L"version")) return false;
  if (!field_str(fields, 4, meta.publisher, err, L"meta", L"publisher")) return false;
  if (!field_u16(fields, 5, meta.scope, err, L"meta", L"scope")) return false;
  if (meta.scope > kScopeAuto) {
    err = L"meta: scope is not a known enum value";
    return false;
  }
  if (!field_str(fields, 6, meta.install_dir, err, L"meta", L"install_dir")) return false;
  if (!field_str(fields, 7, meta.launch, err, L"meta", L"launch")) return false;
  if (!field_u16(fields, 8, meta.icon_resource_id, err, L"meta", L"icon_resource_id")) return false;
  if (!field_u32(fields, 9, meta.flags, err, L"meta", L"flags")) return false;
  if (!field_str(fields, 10, meta.update_manifest, err, L"meta", L"update_manifest")) return false;
  for (uint16_t tag = 11; tag <= 12; ++tag) {
    const Tlv* f = nullptr;
    int count = 0;
    for (const Tlv& field : fields) {
      if (field.tag == tag && field.version == 1) {
        f = &field;
        ++count;
      }
    }
    if (count > 1) {
      err = format(L"meta: duplicate field %u", static_cast<unsigned>(tag));
      return false;
    }
    if (count == 1) {
      std::string* dst = tag == 11 ? &meta.url : &meta.help_url;
      if (!value_str(*f, *dst)) {
        err = format(L"meta: field %s is not a valid string", tag == 11 ? L"url" : L"help_url");
        return false;
      }
    }
  }
  {
    const Tlv* f = nullptr;
    int count = 0;
    for (const Tlv& field : fields) {
      if (field.tag == 13 && field.version == 1) {
        f = &field;
        ++count;
      }
    }
    if (count > 1) {
      err = L"meta: duplicate field 13";
      return false;
    }
    if (count == 1 && !value_u32(*f, meta.min_windows_build)) {
      err = L"meta: min_windows_build is not a valid u32";
      return false;
    }
  }
  {
    const Tlv* f = nullptr;
    int count = 0;
    for (const Tlv& field : fields) {
      if (field.tag == 14 && field.version == 1) {
        f = &field;
        ++count;
      }
    }
    if (count > 1) {
      err = L"meta: duplicate field 14";
      return false;
    }
    if (count == 1 && !value_str(*f, meta.license_text)) {
      err = L"meta: license_text is not a valid string";
      return false;
    }
  }
  {
    const Tlv* f = nullptr;
    int count = 0;
    for (const Tlv& field : fields) {
      if (field.tag == 15 && field.version == 1) {
        f = &field;
        ++count;
      }
    }
    if (count > 1) {
      err = L"meta: duplicate field 15";
      return false;
    }
    if (count == 1 && (!value_u64(*f, meta.install_size) || meta.install_size == 0)) {
      err = L"meta: install_size is not a valid u64";
      return false;
    }
  }
  {
    const Tlv* f = nullptr;
    int count = 0;
    for (const Tlv& field : fields) {
      if (field.tag == 16 && field.version == 1) {
        f = &field;
        ++count;
      }
    }
    if (count > 1) {
      err = L"meta: duplicate field 16";
      return false;
    }
    if (count == 1 && (!value_u16(*f, meta.ui_style) || meta.ui_style > kUiStyleDrag)) {
      err = L"meta: ui_style is not a valid u16";
      return false;
    }
  }
  if (meta.app_id.empty()) {
    err = L"meta: app_id must not be empty";
    return false;
  }
  return true;
}

bool parse_op(const uint8_t* p, size_t n, uint16_t code, uint16_t flags, Op& op, std::wstring& err,
              size_t index) {
  std::wstring what = format(L"ops[%zu]", index);
  std::vector<Tlv> fields;
  ByteReader r(p, n);
  if (!r.tlvs(fields)) {
    err = what + L": truncated TLV";
    return false;
  }
  op.code = code;
  op.flags = flags;
  const wchar_t* w = what.c_str();
  auto check_path = [&](std::string& value, const wchar_t* name) -> bool {
    if (!is_safe_relative_path(value)) {
      err = format(L"%s: %s `%hs` is not a safe relative path", w, name, value.c_str());
      return false;
    }
    return true;
  };
  switch (code) {
    case kOpCreateDir:
      if (!field_str(fields, 1, op.path, err, w, L"path")) return false;
      if (!field_u32(fields, 2, op.attrs, err, w, L"attrs")) return false;
      return check_path(op.path, L"path");
    case kOpWriteFile: {
      if (!field_u32(fields, 1, op.file_id, err, w, L"file_id")) return false;
      if (!field_str(fields, 2, op.path, err, w, L"path")) return false;
      if (!field_u32(fields, 3, op.attrs, err, w, L"attrs")) return false;
      // Optional component toggle: tag 4 = option_id, tag 5 = label.
      for (const Tlv& field : fields) {
        if (field.tag == 4 && field.version == 1) {
          if (op.option_id != 0 || !value_u32(field, op.option_id) || op.option_id == 0) {
            err = what + L": option_id is not a valid u32";
            return false;
          }
        } else if (field.tag == 5 && field.version == 1) {
          if (!op.component_label.empty() || !value_str(field, op.component_label)) {
            err = what + L": option_label is not a valid string";
            return false;
          }
        }
      }
      if ((op.option_id == 0) != op.component_label.empty()) {
        err = what + L": component option_id and label must appear together";
        return false;
      }
      return check_path(op.path, L"path");
    }
    case kOpDeleteFile:
      if (!field_str(fields, 1, op.path, err, w, L"path")) return false;
      return check_path(op.path, L"path");
    case kOpRegSet:
      if (!field_u16(fields, 1, op.hive, err, w, L"hive")) return false;
      if (!field_str(fields, 2, op.key, err, w, L"key")) return false;
      if (!field_str(fields, 3, op.value_name, err, w, L"value_name")) return false;
      if (!field_u16(fields, 4, op.reg_type, err, w, L"type")) return false;
      if (!field_bytes(fields, 5, op.data, err, w, L"data")) return false;
      if (op.hive > 3 || op.reg_type > 5) {
        err = what + L": invalid hive or registry type";
        return false;
      }
      return true;
    case kOpRegDelete:
      if (!field_u16(fields, 1, op.hive, err, w, L"hive")) return false;
      if (!field_str(fields, 2, op.key, err, w, L"key")) return false;
      if (!field_str(fields, 3, op.value_name, err, w, L"value_name")) return false;
      if (op.hive > 3) {
        err = what + L": invalid hive";
        return false;
      }
      return true;
    case kOpShortcut:
      if (!field_u16(fields, 1, op.location, err, w, L"location")) return false;
      if (!field_str(fields, 2, op.name, err, w, L"name")) return false;
      if (!field_str(fields, 3, op.target, err, w, L"target")) return false;
      if (!field_str(fields, 4, op.args, err, w, L"args")) return false;
      if (!field_str(fields, 5, op.aumid, err, w, L"aumid")) return false;
      if (!field_str(fields, 6, op.icon, err, w, L"icon")) return false;
      {
        const Tlv* f = nullptr;
        int count = 0;
        for (const Tlv& field : fields) {
          if (field.tag == 7 && field.version == 1) {
            f = &field;
            ++count;
          }
        }
        if (count > 1) {
          err = what + L": duplicate field 7";
          return false;
        }
        if (count == 1 && (!value_u32(*f, op.option_id) || op.option_id == 0)) {
          err = what + L": option_id is not a valid u32";
          return false;
        }
      }
      if (op.location > 2) {
        err = what + L": shortcut location is not a known enum value";
        return false;
      }
      if (op.name.empty() || op.name.find_first_of("\\/:*?\"<>|") != std::string::npos) {
        err = what + L": shortcut name is not a safe file name";
        return false;
      }
      return check_path(op.target, L"target");
    case kOpAssoc: {
      if (!field_str(fields, 1, op.extension, err, w, L"extension")) return false;
      if (!field_str(fields, 2, op.prog_id, err, w, L"prog_id")) return false;
      if (op.extension.empty() || op.prog_id.empty() ||
          op.extension.find_first_of(".\\/") != std::string::npos) {
        err = what + L": invalid extension or prog_id";
        return false;
      }
      for (const Tlv& f : fields) {
        if (f.tag == 3 && f.version == 1) {
          std::string verb;
          if (!value_str(f, verb)) {
            err = what + L": verb record is not a string";
            return false;
          }
          const size_t eq = verb.find('=');
          if (eq == std::string::npos || eq == 0 || verb.find('=', eq + 1) != std::string::npos ||
              verb.substr(eq + 1).empty()) {
            err = what + L": verb must be `verb=command`";
            return false;
          }
          op.verbs.push_back(verb);
        }
      }
      return true;
    }
    case kOpEnvSet:
      if (!field_u16(fields, 1, op.env_scope, err, w, L"scope")) return false;
      if (!field_str(fields, 2, op.env_name, err, w, L"name")) return false;
      if (!field_str(fields, 3, op.env_value, err, w, L"value")) return false;
      if (op.env_scope > 1) {
        err = what + L": env scope is not a known enum value";
        return false;
      }
      return true;
    case kOpPrereq: {
      if (!field_str(fields, 1, op.command_line, err, w, L"command_line")) return false;
      for (const Tlv& f : fields) {
        if (f.tag == 2 && f.version == 1) {
          uint32_t code_value = 0;
          if (!value_u32(f, code_value)) {
            err = what + L": success code must be a u32";
            return false;
          }
          op.success_codes.push_back(code_value);
        }
      }
      if (!field_u32(fields, 3, op.reboot_code, err, w, L"reboot_code")) return false;
      if (op.command_line.empty()) {
        err = what + L": empty command_line";
        return false;
      }
      if (op.success_codes.empty()) op.success_codes.push_back(0);
      return true;
    }
    case kOpRunOnFinish:
      if (!field_str(fields, 1, op.command, err, w, L"command")) return false;
      if (!field_str(fields, 2, op.command_args, err, w, L"args")) return false;
      if (op.command.empty()) {
        err = what + L": empty command";
        return false;
      }
      return true;
    default:
      return true;
  }
}

bool parse_ops(const uint8_t* p, size_t n, Plan& plan, std::wstring& err) {
  ByteReader r(p, n);
  size_t index = 0;
  while (!r.empty()) {
    uint16_t code = 0, flags = 0;
    uint32_t len = 0;
    const uint8_t* payload = nullptr;
    if (!r.u16(code) || !r.u16(flags) || !r.u32(len) || !r.take(len, payload)) {
      err = format(L"ops[%zu]: truncated op record", index);
      return false;
    }
    if (code == kOpService || code == kOpTask || code > kOpTask) {
      plan.warnings.push_back(format(L"ops[%zu]: unknown or reserved op code %u skipped", index,
                                     static_cast<unsigned>(code)));
      ++index;
      continue;
    }
    Op op;
    if (!parse_op(payload, len, code, flags, op, err, index)) return false;
    plan.ops.push_back(std::move(op));
    ++index;
  }
  return true;
}

bool parse_scenes(const uint8_t* p, size_t n, std::vector<Scene>& scenes, std::wstring& err) {
  ByteReader r(p, n);
  while (!r.empty()) {
    uint16_t id = 0, layout = 0;
    uint32_t len = 0;
    const uint8_t* elements = nullptr;
    if (!r.u16(id) || !r.u16(layout) || !r.u32(len) || !r.take(len, elements)) {
      err = L"scenes: truncated scene record";
      return false;
    }
    for (const Scene& s : scenes) {
      if (s.id == id) {
        err = format(L"scenes: duplicate scene id %u", static_cast<unsigned>(id));
        return false;
      }
    }
    if (layout > kLayoutRail) {
      err = format(L"scenes[%u]: layout %u is not a known layout", static_cast<unsigned>(id),
                   static_cast<unsigned>(layout));
      return false;
    }
    Scene scene;
    scene.id = id;
    scene.layout = layout;
    ByteReader er(elements, len);
    size_t element_index = 0;
    while (!er.empty()) {
      uint16_t kind = 0, eflags = 0;
      uint32_t props_len = 0;
      const uint8_t* props = nullptr;
      if (!er.u16(kind) || !er.u16(eflags) || !er.u32(props_len) || !er.take(props_len, props)) {
        err = format(L"scenes[%u]: truncated element record", static_cast<unsigned>(id));
        return false;
      }
      if (kind < kElemText || kind > kElemSpacer) {
        // Unknown element kinds are skipped with a warning (never executed).
        continue;
      }
      Element element;
      element.kind = kind;
      element.flags = eflags;
      ByteReader pr(props, props_len);
      uint32_t seen = 0;
      bool bad = false;
      while (!pr.empty()) {
        uint16_t tag = 0, version = 0;
        uint32_t plen = 0;
        const uint8_t* pp = nullptr;
        if (!pr.u16(tag) || !pr.u16(version) || !pr.u32(plen) || !pr.take(plen, pp)) {
          err = format(L"scenes[%u].elements[%zu]: truncated prop TLV", static_cast<unsigned>(id), element_index);
          return false;
        }
        if (version != 1) continue;
        Tlv field{tag, version, pp, plen};
        if (tag >= 1 && tag <= 6) {
          const uint32_t bit = 1u << (tag - 1);
          if (seen & bit) {
            err = format(L"scenes[%u].elements[%zu]: duplicate prop %u", static_cast<unsigned>(id), element_index,
                         static_cast<unsigned>(tag));
            return false;
          }
          seen |= bit;
        }
        switch (tag) {
          case 1:
            if (!value_u32(field, element.text_id)) bad = true;
            element.has_text = true;
            break;
          case 2:
            if (!value_u32(field, element.bind)) bad = true;
            break;
          case 3:
            if (!value_u16(field, element.style_id)) bad = true;
            break;
          case 4:
            if (!value_u16(field, element.icon_id)) bad = true;
            break;
          case 5:
            if (!value_u32(field, element.prop_flags)) bad = true;
            break;
          case 6:
            if (!value_u16(field, element.action)) bad = true;
            break;
          default:
            break;
        }
        if (bad) {
          err = format(L"scenes[%u].elements[%zu]: prop %u has the wrong size", static_cast<unsigned>(id),
                       element_index, static_cast<unsigned>(tag));
          return false;
        }
      }
      // Unknown bind/action values are treated as none (spec).
      if (element.bind > kBindLicense) element.bind = kBindNone;
      if (element.action > kActionGotoUninstall) element.action = kActionNone;
      scene.elements.push_back(element);
      ++element_index;
    }
    scenes.push_back(std::move(scene));
  }
  return true;
}

bool parse_theme(const uint8_t* p, size_t n, Theme& theme, std::wstring& err) {
  std::vector<Tlv> fields;
  ByteReader r(p, n);
  if (!r.tlvs(fields)) {
    err = L"theme: truncated TLV";
    return false;
  }
  theme = Theme::defaults();
  theme.has_light = false;
  theme.has_dark = false;
  uint64_t seen = 0;
  for (const Tlv& f : fields) {
    if (f.version != 1) continue;
    if (f.tag < 1 || f.tag > 41) continue;
    const uint64_t bit = 1ULL << (f.tag - 1);
    if (seen & bit) {
      err = format(L"theme: duplicate token %u", static_cast<unsigned>(f.tag));
      return false;
    }
    seen |= bit;
    if (!theme.apply_token(f.tag, f.payload, f.length)) {
      err = format(L"theme: token %u has the wrong size or a non-finite number", static_cast<unsigned>(f.tag));
      return false;
    }
  }
  for (uint16_t tag = 1; tag <= 35; ++tag) {
    if (tag == 31 || tag == 32) continue;  // optional variants
    if (!(seen & (1ULL << (tag - 1)))) {
      err = format(L"theme: required token %u is missing", static_cast<unsigned>(tag));
      return false;
    }
  }
  return true;
}

bool parse_locales(const uint8_t* p, size_t n, std::vector<LocaleTable>& locales, std::wstring& err) {
  ByteReader r(p, n);
  while (!r.empty()) {
    uint16_t tag = 0, version = 0;
    uint32_t len = 0;
    const uint8_t* payload = nullptr;
    if (!r.u16(tag) || !r.u16(version) || !r.u32(len) || !r.take(len, payload)) {
      err = L"locales: truncated locale record";
      return false;
    }
    if (tag != 1 || version != 1) continue;
    ByteReader lr(payload, len);
    LocaleTable table;
    uint8_t rtl = 0;
    uint32_t count = 0;
    if (!lr.str(table.locale_id) || !lr.u8(rtl) || !lr.u32(count)) {
      err = L"locales: truncated locale payload";
      return false;
    }
    table.rtl = rtl != 0;
    if (count > lr.remaining() / 8) {
      err = L"locales: entry count exceeds payload";
      return false;
    }
    bool have_prev = false;
    uint32_t prev = 0;
    for (uint32_t i = 0; i < count; ++i) {
      uint32_t id = 0;
      std::string text;
      if (!lr.u32(id) || !lr.str(text)) {
        err = L"locales: truncated string entry";
        return false;
      }
      if (have_prev && id <= prev) {
        err = L"locales: string ids must be strictly ascending (duplicate or unsorted)";
        return false;
      }
      have_prev = true;
      prev = id;
      table.strings.emplace_back(id, std::move(text));
    }
    if (!lr.empty()) {
      err = L"locales: trailing bytes in locale record";
      return false;
    }
    for (const LocaleTable& existing : locales) {
      if (existing.locale_id == table.locale_id) {
        err = L"locales: duplicate locale id";
        return false;
      }
    }
    locales.push_back(std::move(table));
  }
  if (locales.empty()) {
    err = L"locales: at least one locale is required";
    return false;
  }
  return true;
}

bool parse_slices(const uint8_t* p, size_t n, std::vector<SliceInfo>& slices, std::wstring& err) {
  ByteReader r(p, n);
  while (!r.empty()) {
    uint16_t tag = 0, version = 0;
    uint32_t len = 0;
    const uint8_t* payload = nullptr;
    if (!r.u16(tag) || !r.u16(version) || !r.u32(len) || !r.take(len, payload)) {
      err = L"slices: truncated slice record";
      return false;
    }
    if (tag != 1 || version != 1) continue;
    ByteReader sr(payload, len);
    SliceInfo info;
    if (!sr.str(info.name) || !sr.u64(info.size) || !sr.take(32, payload) || !sr.empty()) {
      err = L"slices: malformed slice record";
      return false;
    }
    std::memcpy(info.sha256.data(), payload, 32);
    if (!is_safe_bare_name(info.name)) {
      err = format(L"slices: `%hs` is not a safe bare file name", info.name.c_str());
      return false;
    }
    for (const SliceInfo& existing : slices) {
      if (existing.name == info.name) {
        err = format(L"slices: duplicate slice name `%hs`", info.name.c_str());
        return false;
      }
    }
    slices.push_back(std::move(info));
  }
  return true;
}

}  // namespace

const Scene* Plan::scene(uint16_t id) const {
  for (const Scene& s : scenes) {
    if (s.id == id) return &s;
  }
  return nullptr;
}

const std::string* Plan::lookup_string(uint32_t id) const {
  if (const LocaleTable* table = default_locale()) return table->lookup(id);
  return nullptr;
}

bool Plan::parse(const uint8_t* data, size_t len, std::wstring& error) {
  error.clear();
  warnings.clear();
  ops.clear();
  scenes.clear();
  locales.clear();
  slices.clear();
  theme = Theme::defaults();
  meta = Meta{};

  if (len < kPlanHeaderSize) {
    error = L"plan: blob is shorter than the 44-byte header";
    return false;
  }
  if (std::memcmp(data, "XWIPLAN\0", 8) != 0) {
    error = L"plan: bad magic";
    return false;
  }
  auto rd16 = [&](size_t off) {
    return static_cast<uint16_t>(data[off] | (data[off + 1] << 8));
  };
  auto rd32 = [&](size_t off) {
    return static_cast<uint32_t>(data[off]) | (static_cast<uint32_t>(data[off + 1]) << 8) |
           (static_cast<uint32_t>(data[off + 2]) << 16) | (static_cast<uint32_t>(data[off + 3]) << 24);
  };
  const uint16_t version = rd16(8);
  const uint16_t flags = rd16(10);
  const uint16_t section_count = rd16(12);
  const uint16_t reserved = rd16(14);
  const uint32_t blob_size = rd32(16);
  if (version != kPlanVersion) {
    error = format(L"plan: unsupported version %u", static_cast<unsigned>(version));
    return false;
  }
  if (flags != 0 || reserved != 0) {
    error = L"plan: header flags and reserved must be zero";
    return false;
  }
  if (section_count != 6) {
    error = format(L"plan: section_count is %u, expected 6", static_cast<unsigned>(section_count));
    return false;
  }
  if (blob_size < kPlanHeaderSize || blob_size > len) {
    error = L"plan: blob_size is outside the containing resource";
    return false;
  }
  uint32_t offsets[6];
  for (int i = 0; i < 6; ++i) offsets[i] = rd32(20 + 4 * i);
  struct Span {
    size_t begin, end;
  };
  Span spans[6];
  const uint8_t* payload[6]{};
  size_t payload_len[6]{};
  for (int i = 0; i < 6; ++i) {
    const uint32_t off = offsets[i];
    if (off < kPlanHeaderSize || off > blob_size || blob_size - off < 8) {
      error = format(L"plan: section %d offset is outside the blob", i + 1);
      return false;
    }
    const uint16_t tag = rd16(off);
    const uint16_t sversion = rd16(off + 2);
    const uint32_t slen = rd32(off + 4);
    if (tag != i + 1) {
      error = format(L"plan: header offset %d points at tag %u, expected %u", i + 1, static_cast<unsigned>(tag),
                     static_cast<unsigned>(i + 1));
      return false;
    }
    if (sversion != 1) {
      error = format(L"plan: section %d has unsupported version %u", i + 1, static_cast<unsigned>(sversion));
      return false;
    }
    if (slen > blob_size - off - 8) {
      error = format(L"plan: section %d overruns blob_size", i + 1);
      return false;
    }
    spans[i] = {off, static_cast<size_t>(off) + 8 + slen};
    payload[i] = data + off + 8;
    payload_len[i] = slen;
  }
  for (int i = 0; i < 6; ++i) {
    for (int j = i + 1; j < 6; ++j) {
      if (spans[i].begin < spans[j].end && spans[j].begin < spans[i].end) {
        error = format(L"plan: sections %d and %d overlap", i + 1, j + 1);
        return false;
      }
    }
  }
  if (!parse_meta(payload[0], payload_len[0], meta, error)) return false;
  if (!parse_ops(payload[1], payload_len[1], *this, error)) return false;
  if (!parse_scenes(payload[2], payload_len[2], scenes, error)) return false;
  if (!parse_theme(payload[3], payload_len[3], theme, error)) return false;
  if (!parse_locales(payload[4], payload_len[4], locales, error)) return false;
  if (!parse_slices(payload[5], payload_len[5], slices, error)) return false;

  // Every text_id must resolve in the default locale, except optional scene
  // keys whose English fallback lives in the runtime.
  const uint32_t optional_ids[] = {
      string_id(keys::kLicenseStep),    string_id(keys::kLicenseTitle),
      string_id(keys::kLicenseBody),    string_id(keys::kLicenseAccept),
      string_id(keys::kLicenseContinue),
  };
  for (const Scene& scene : scenes) {
    for (const Element& element : scene.elements) {
      if (!element.has_text) continue;
      if (lookup_string(element.text_id)) continue;
      bool optional = false;
      for (uint32_t id : optional_ids) {
        if (id == element.text_id) {
          optional = true;
          break;
        }
      }
      if (!optional) {
        error = format(L"plan: scene %u references text_id %u missing from the default locale",
                       static_cast<unsigned>(scene.id), element.text_id);
        return false;
      }
    }
  }
  return true;
}

}  // namespace xwi
