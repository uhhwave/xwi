// Appearance tab: full theme surface (presets, colors, variants, typography,
// spacing, shape, motion, chrome, layout, components, palette) + live runtime preview.
import {
  state, esc, fmtNum, asHexForPicker, HEX_COLOR, COLOR_KEYS, PALETTE_KEY, SCENE_NAMES,
  activeSceneName, ensureActiveScene,
  markEdited, runPreview, requestRerender, runValidation, toast, openModal, closeModal, updatePreviewDom, invoke,
  isFriendly, presetList, presetMeta, presetStyleVars, presetThumbHtml,
  DESIGN_COMPOSITIONS, DESIGN_MATERIALS, DESIGN_TYPE_VOICES, DESIGN_COLLECTIONS,
} from './lib.js';
const NAMES = { ...SCENE_NAMES, 2: 'License' };
const previewIds = () => ensureActiveScene();

export const PREVIEW_DPIS = [96, 120, 144, 192];
export const MOTION_CURVES = ['ease-out', 'spring', 'ease-in', 'ease-in-out', 'linear'];
export const DRAG_ARROW_STYLES = ['flow', 'curved', 'straight', 'none'];

// The [drag] theme section: every drag-install feel token, with friendly
// labels. icon_size 0 follows type.logo. Ranges are enforced by the writer.
export const DRAG_FIELDS = [
  ['icon_size', 'Icon size (DIP, 0 = follow logo size)', 'Drag icon edge length. 0 follows the Logo size in Typography.'],
  ['follow_stiffness', 'Follow stiffness', 'How tightly the held icon tracks the pointer. Higher = more attached.'],
  ['follow_damping', 'Follow damping', 'Settling. Around 38 is smooth; lower overshoots, higher feels heavy.'],
  ['lift_scale', 'Lift scale (0–0.5)', 'How much bigger the icon gets while held.'],
  ['tilt_degrees', 'Tilt (degrees, 0–30)', 'Lean from sideways movement while dragging.'],
  ['magnet_radius', 'Magnet radius (× folder width)', 'How close before the icon is pulled toward the folder. 0 disables.'],
  ['magnet_strength', 'Magnet strength (0–1)', 'Pull toward the folder centre at closest approach.'],
  ['pulse_amount', 'Folder pulse (0–0.5)', 'Breathing scale of the folder while the icon nears it.'],
  ['motion_amount', 'Motion amount (0–3)', 'Master idle-motion multiplier. 0 = perfectly calm poster.'],
];

const COLOR_LABELS = {
  bg: 'Background', surface: 'Surface', surface_alt: 'Surface alt', text: 'Text', muted: 'Muted text',
  accent: 'Accent', border: 'Border', success: 'Success', danger: 'Danger', on_accent: 'On accent',
};
const FRIENDLY_COLOR_LABELS = {
  bg: 'Background', surface: 'Panels', text: 'Text', accent: 'Accent color',
};
const CORE_COLORS = ['bg', 'surface', 'text', 'accent'];
const TYPE_FIELDS = [
  ['family', 'Font family', 'text'],
  ['display_scale', 'Display scale', 'num'],
  ['body_scale', 'Body scale', 'num'],
  ['caption_scale', 'Caption scale', 'num'],
  ['weight_display', 'Display weight', 'num'],
  ['weight_body', 'Body weight', 'num'],
  ['title', 'Title size', 'num'],
  ['heading', 'Heading size', 'num'],
  ['body', 'Body size', 'num'],
  ['caption', 'Caption size', 'num'],
  ['button', 'Button size', 'num'],
  ['percent', 'Percent size', 'num'],
  ['logo', 'Logo size', 'num'],
];

function theme() { return state.data?.theme || {}; }

function rawVal(section, key) {
  const s = theme()[section];
  return s && typeof s === 'object' && !Array.isArray(s) ? s[key] : undefined;
}

function summaryVal(section, key) {
  return state.summary?.values?.[`${section}.${key}`];
}

function effVal(section, key) {
  const raw = rawVal(section, key);
  return raw !== undefined ? raw : summaryVal(section, key);
}

function ensureSection(section) {
  const t = state.data.theme;
  if (!t[section] || typeof t[section] !== 'object' || Array.isArray(t[section])) t[section] = {};
  return t[section];
}

function setRaw(section, key, value) {
  ensureSection(section)[key] = value;
  markEdited();
}

function delRaw(section, key) {
  const t = state.data.theme;
  const s = t?.[section];
  if (!s || typeof s !== 'object') return;
  delete s[key];
  if (!Array.isArray(s) && Object.keys(s).length === 0) delete t[section];
}

function resetBtn(section, key, show) {
  return `<button type="button" class="reset-btn" data-reset="${section}.${key}" title="Reset ${esc(section)}.${esc(key)} to preset default" aria-label="Reset ${esc(section)}.${esc(key)} to preset default" ${show ? '' : 'hidden'}>↺</button>`;
}

function revealReset(el, section, key) {
  const holder = el.closest('.field, .color-row, .toggle-row, .window-row, .brand-row, .brand-drop');
  const r = holder ? holder.querySelector(`[data-reset="${section}.${key}"]`) : null;
  if (r) r.hidden = false;
}

function numField(section, key, label) {
  const raw = rawVal(section, key);
  const eff = effVal(section, key);
  const text = raw !== undefined && typeof raw === 'number' ? fmtNum(raw) : (raw !== undefined ? String(raw) : fmtNum(eff));
  const id = `th-${section}-${key}`;
  return `<div class="field">
    <label for="${id}">${esc(label)}</label>
    <div class="control">
      <input id="${id}" type="text" inputmode="decimal" class="mono ${raw !== undefined ? 'is-overridden' : ''}" data-ts="${section}" data-tk="${key}" data-tkind="num" value="${esc(text)}" spellcheck="false" autocomplete="off">
      ${resetBtn(section, key, raw !== undefined)}
    </div>
  </div>`;
}

function textField(section, key, label, placeholder = '') {
  const raw = rawVal(section, key);
  const eff = effVal(section, key);
  const id = `th-${section}-${key}`;
  return `<div class="field">
    <label for="${id}">${esc(label)}</label>
    <div class="control">
      <input id="${id}" type="text" class="${raw !== undefined ? 'is-overridden' : ''}" data-ts="${section}" data-tk="${key}" data-tkind="text" value="${esc(raw !== undefined ? raw : (eff ?? ''))}" placeholder="${esc(placeholder)}" spellcheck="false" autocomplete="off">
      ${resetBtn(section, key, raw !== undefined)}
    </div>
  </div>`;
}

function selectField(section, key, label, options) {
  const raw = rawVal(section, key);
  const eff = effVal(section, key);
  const id = `th-${section}-${key}`;
  return `<div class="field">
    <label for="${id}">${esc(label)}</label>
    <div class="control">
      <select id="${id}" class="${raw !== undefined ? 'is-overridden' : ''}" data-ts="${section}" data-tk="${key}" data-tkind="enum">
        ${options.map((o) => `<option value="${esc(o)}" ${String(eff) === o ? 'selected' : ''}>${esc(o)}</option>`).join('')}
      </select>
      ${resetBtn(section, key, raw !== undefined)}
    </div>
  </div>`;
}

function toggleField(section, key, label) {
  const raw = rawVal(section, key);
  const checked = raw !== undefined ? !!raw : !!summaryVal(section, key);
  return `<div class="row toggle-row">
    <label class="toggle"><input type="checkbox" data-ts="${section}" data-tk="${key}" data-tkind="bool" ${checked ? 'checked' : ''}> <span>${esc(label)}</span></label>
    ${resetBtn(section, key, raw !== undefined)}
  </div>`;
}

function swatchColor(effective, raw) {
  const v = effective && effective !== 'system' ? effective : asHexForPicker(raw);
  return v;
}

function colorRow(section, key, label, allowReset) {
  const raw = rawVal(section, key);
  const colors = section === 'color' ? state.summary?.colors : state.summary?.[section];
  const effective = colors?.[key] ?? raw ?? '';
  const text = raw !== undefined ? raw : effective;
  const picker = asHexForPicker(effective);
  const swatch = effective && effective !== 'system' ? effective : picker;
  const id = `col-${section}-${key}`;
  return `<div class="color-row">
    <label for="${id}">${esc(label)}</label>
    <span class="swatch" data-swatch="${section}.${key}" style="background:${esc(swatch)}" aria-hidden="true"></span>
    <input id="${id}" class="mono ${raw !== undefined ? 'is-overridden' : ''}" type="text" data-color-section="${section}" data-color-key="${key}" data-color-text="1" value="${esc(text)}" spellcheck="false" autocomplete="off" placeholder="${effective === 'system' ? 'system' : '#RRGGBB'}" aria-label="${esc(label)} value">
    <input type="color" data-color-section="${section}" data-color-key="${key}" data-color-picker="1" value="${esc(picker)}" aria-label="${esc(label)} color picker">
    ${allowReset ? resetBtn(section, key, raw !== undefined) : ''}
  </div>`;
}

function paletteBox() {
  const palette = theme().palette && typeof theme().palette === 'object' ? theme().palette : {};
  const names = Object.keys(palette);
  return `<div class="variant-box">
    <div class="variant-head">
      <strong>Palette</strong>
      <span class="tag">named colors</span>
      <span class="spacer"></span>
      <span class="faint">Reference from color fields as <span class="mono">{palette.name}</span></span>
    </div>
    ${names.length === 0 ? `<div class="hint-line">No custom palette entries. Preset tokens are still available as <span class="mono">{palette.*}</span>.</div>` : names.map((name) => `
      <div class="palette-row">
        <input type="text" class="mono" data-pal-name="${esc(name)}" value="${esc(name)}" aria-label="Palette token name" spellcheck="false" autocomplete="off">
        <input type="text" class="mono" data-pal-name="${esc(name)}" data-pal-value="1" value="${esc(palette[name])}" aria-label="${esc(name)} value" spellcheck="false" autocomplete="off">
        <button type="button" class="btn tiny danger" data-pal-remove="${esc(name)}" aria-label="Remove palette token ${esc(name)}">Remove</button>
      </div>`).join('')}
    <div class="row wrap palette-add">
      <input type="text" class="mono" id="paletteNewName" placeholder="token name" aria-label="New palette token name" spellcheck="false" autocomplete="off">
      <input type="text" class="mono" id="paletteNewValue" placeholder="#RRGGBB" aria-label="New palette color value" spellcheck="false" autocomplete="off">
      <button type="button" class="btn tiny" data-pal-add>Add palette color</button>
    </div>
  </div>`;
}

function variantBox(section) {
  const label = section === 'light' ? 'Light variant' : 'Dark variant';
  const rawVar = theme()[section] && typeof theme()[section] === 'object' ? theme()[section] : null;
  const sum = state.summary?.[section] || null;
  if (rawVar) {
    return `<div class="variant-box">
      <div class="variant-head">
        <strong>${label}</strong><span class="tag accent">overridden</span>
        <span class="spacer"></span>
        <button type="button" class="btn tiny danger" data-variant-remove="${section}">Remove override</button>
      </div>
      ${COLOR_KEYS.map((k) => colorRow(section, k, COLOR_LABELS[k], true)).join('')}
    </div>`;
  }
  if (sum) {
    return `<div class="variant-box">
      <div class="variant-head">
        <strong>${label}</strong><span class="tag">from preset</span>
        <span class="spacer"></span>
        <button type="button" class="btn tiny" data-variant-add="${section}">Override ${section} variant</button>
      </div>
      <div class="variant-swatches">
        ${COLOR_KEYS.map((k) => `<span class="mini-swatch" title="${esc(COLOR_LABELS[k])}: ${esc(sum[k])}" style="background:${esc(sum[k] === 'system' ? '#0078D4' : sum[k])}"></span>`).join('')}
      </div>
    </div>`;
  }
  return `<div class="variant-box">
    <div class="variant-head"><strong>${label}</strong><span class="tag">not defined</span></div>
    <div class="row">
      <span class="hint-line">No ${section} palette in the active preset or theme file.</span>
      <span class="spacer"></span>
      <button type="button" class="btn tiny" data-variant-add="${section}">Add ${section} variant</button>
    </div>
  </div>`;
}

function windowRow() {
  const raw = rawVal('layout', 'window');
  const eff = Array.isArray(raw) ? raw : (summaryVal('layout', 'window') || [900, 560]);
  const w = Array.isArray(eff) ? eff[0] : 900;
  const h = Array.isArray(eff) ? eff[1] : 560;
  return `<div class="field">
    <span class="label" id="window-label">Window size (DIP)</span>
    <div class="control window-row" role="group" aria-labelledby="window-label">
      <input type="text" inputmode="numeric" class="mono ${raw !== undefined ? 'is-overridden' : ''}" data-window="w" value="${esc(w ?? '')}" aria-label="Window width" spellcheck="false" autocomplete="off">
      <span class="faint">×</span>
      <input type="text" inputmode="numeric" class="mono ${raw !== undefined ? 'is-overridden' : ''}" data-window="h" value="${esc(h ?? '')}" aria-label="Window height" spellcheck="false" autocomplete="off">
      <span class="faint">minimum 640 × 480${state.data?.manifest?.ui?.style === 'drag' ? ' · drag style uses [ui] drag_window or 640 × 480 by default' : ''}</span>
      ${resetBtn('layout', 'window', raw !== undefined)}
    </div>
  </div>`;
}

function rgbToHex(r, g, b) {
  const part = (v) => Math.max(0, Math.min(255, Math.round(v * 255))).toString(16).padStart(2, '0');
  return `#${part(r)}${part(g)}${part(b)}`;
}

function hexToRgb(hex) {
  const h = String(hex || '').replace('#', '');
  if (h.length < 6) return [1, 1, 1];
  return [parseInt(h.slice(0, 2), 16) / 255, parseInt(h.slice(2, 4), 16) / 255, parseInt(h.slice(4, 6), 16) / 255];
}

function srgbLuminance(r, g, b) {
  const lin = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrastHex(a, b) {
  const la = srgbLuminance(...hexToRgb(a));
  const lb = srgbLuminance(...hexToRgb(b));
  const hi = Math.max(la, lb);
  const lo = Math.min(la, lb);
  return (hi + 0.05) / (lo + 0.05);
}

function onAccentFor(hex) {
  const white = contrastHex('#FFFFFF', hex);
  const black = contrastHex('#000000', hex);
  return white >= 4.5 && white >= black ? '#FFFFFF' : black >= 4.5 ? '#000000' : (white >= black ? '#FFFFFF' : '#000000');
}

function rgbToHsl(r, g, b) {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = d / (1 - Math.abs(2 * l - 1));
  let h;
  if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) * 60;
  else if (max === g) h = ((b - r) / d + 2) * 60;
  else h = ((r - g) / d + 4) * 60;
  return [h, s, l];
}

function hslToRgb(h, s, l) {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hp = ((h % 360) + 360) % 360 / 60;
  const x = c * (1 - Math.abs((hp % 2) - 1));
  let [r, g, b] = [0, 0, 0];
  if (hp < 1) [r, g, b] = [c, x, 0];
  else if (hp < 2) [r, g, b] = [x, c, 0];
  else if (hp < 3) [r, g, b] = [0, c, x];
  else if (hp < 4) [r, g, b] = [0, x, c];
  else if (hp < 5) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  const m = l - c / 2;
  return [r + m, g + m, b + m];
}

/// Pick the dominant vivid color from a logo data URL. Returns two tuned
/// accents (for light and dark surfaces) or null when the logo is monochrome.
function extractLogoAccent(src) {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => {
      try {
        const nw = img.naturalWidth || img.width || 1;
        const nh = img.naturalHeight || img.height || 1;
        const scale = Math.min(1, 96 / Math.max(nw, nh));
        const w = Math.max(1, Math.round(nw * scale));
        const h = Math.max(1, Math.round(nh * scale));
        const canvas = document.createElement('canvas');
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) throw new Error('Canvas is unavailable.');
        ctx.drawImage(img, 0, 0, w, h);
        const data = ctx.getImageData(0, 0, w, h).data;
        const buckets = new Map();
        let opaque = 0;
        let sr = 0, sg = 0, sb = 0, satSum = 0;
        for (let i = 0; i < data.length; i += 4) {
          const a = data[i + 3];
          if (a < 128) continue;
          const r = data[i] / 255, g = data[i + 1] / 255, b = data[i + 2] / 255;
          opaque += 1;
          sr += r; sg += g; sb += b;
          const max = Math.max(r, g, b), min = Math.min(r, g, b);
          const l = (max + min) / 2;
          const d = max - min;
          const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
          satSum += s;
          if (s < 0.22 || l < 0.12 || l > 0.92) continue;
          let hue;
          if (max === r) hue = ((g - b) / d + (g < b ? 6 : 0)) * 60;
          else if (max === g) hue = ((b - r) / d + 2) * 60;
          else hue = ((r - g) / d + 4) * 60;
          const hb = Math.floor(hue / 15) % 24;
          const weight = s * (1 - Math.abs(l - 0.55) * 0.7);
          const cur = buckets.get(hb) || { w: 0, r: 0, g: 0, b: 0 };
          cur.w += weight; cur.r += r * weight; cur.g += g * weight; cur.b += b * weight;
          buckets.set(hb, cur);
        }
        if (opaque === 0) return resolve(null);
        let best = null;
        for (const v of buckets.values()) if (!best || v.w > best.w) best = v;
        let rgb;
        if (best && best.w > 0.5) {
          rgb = [best.r / best.w, best.g / best.w, best.b / best.w];
        } else {
          if (satSum / opaque < 0.08) return resolve(null);
          rgb = [sr / opaque, sg / opaque, sb / opaque];
        }
        const [hue, sat, lum] = rgbToHsl(rgb[0], rgb[1], rgb[2]);
        const s = Math.max(0.42, Math.min(0.92, sat));
        const lightL = Math.max(0.32, Math.min(0.54, lum));
        const darkL = Math.max(0.63, Math.min(0.80, lum));
        resolve({
          light: rgbToHex(...hslToRgb(hue, s, lightL)),
          dark: rgbToHex(...hslToRgb(hue, Math.min(s, 0.86), darkL)),
        });
      } catch (e) {
        reject(e);
      }
    };
    img.onerror = () => reject(new Error('Could not decode the logo image.'));
    img.src = src;
  });
}

function dragBox() {
  const style = state.data?.manifest?.ui?.style || 'windows';
  const isDrag = style === 'drag';
  const friendly = isFriendly();
  if (!isDrag) {
    return `<div class="card">
      <div class="card-head"><div><h2>Drag feel</h2><div class="hint">These settings shape the drag-to-install screen.</div></div></div>
      <div class="hint-line">This installer uses the <strong>${esc(style)}</strong> presentation. Switch to <strong>Drag to install</strong> in the Basics style picker to tune the drag feel here. You can also edit the <span class="mono">[drag]</span> theme section directly — every value below is still saved and validated.</div>
      ${DRAG_FIELDS.map(([key, label]) => numField('drag', key, friendly ? label.split(' (')[0] : label)).join('')}
      ${selectField('drag', 'arrow_style', 'Arrow style', DRAG_ARROW_STYLES)}
      ${toggleField('drag', 'show_title', 'Show the big poster title')}
    </div>`;
  }
  return `<div class="card">
    <div class="card-head"><div><h2>${friendly ? 'Drag feel' : 'Drag install feel'}</h2><div class="hint">${friendly
      ? 'How the drag-to-install screen moves. Everything here is optional — clear a field to fall back to the built-in feel.'
      : 'Drag scene feel tokens ([drag] in theme.toml). Icon size 0 follows type.logo; arrow flow dashes animate toward the folder.'}</div></div></div>
    ${DRAG_FIELDS.map(([key, label]) => numField('drag', key, label)).join('')}
    ${selectField('drag', 'arrow_style', 'Arrow style', DRAG_ARROW_STYLES)}
    ${toggleField('drag', 'show_title', 'Show the big poster title')}
    <div class="hint-line">The held icon follows your pointer 1:1 at runtime; the preview shows the resting poster. These tokens shape tilt, lift, magnetism and idle motion. Reduced motion in Windows snaps the icon home and stops the pulse.</div>
  </div>`;
}

function brandingBox() {
  const friendly = isFriendly();
  const vals = state.summary?.values || {};
  const zone = (kind, label, hint) => {
    const raw = rawVal('branding', kind);
    const bytes = Number(vals[`branding.${kind}_bytes`] || 0);
    const id = `th-branding-${kind}`;
    return `<div class="brand-row">
      <div class="brand-copy">
        <label for="${id}"><strong>${esc(label)}</strong></label>
        <span class="hint-line">${hint}</span>
      </div>
      <div class="brand-drop" data-brand-drop="${kind}">
        <div class="control">
          <input id="${id}" type="text" class="mono ${raw !== undefined ? 'is-overridden' : ''}" data-ts="branding" data-tk="${kind}" data-tkind="text" value="${esc(raw ?? '')}" placeholder="assets/${kind}.png" spellcheck="false" autocomplete="off">
          ${resetBtn('branding', kind, raw !== undefined)}
        </div>
        <div class="row wrap brand-actions">
          <button type="button" class="btn tiny" data-brand-import="${kind}">${friendly ? `Choose ${kind === 'logo' ? 'logo' : 'image'}…` : `Import ${kind}.`}</button>
          ${kind === 'logo' ? `<button type="button" class="btn tiny" data-brand-accent ${raw ? '' : 'disabled'} title="${raw ? 'Pick an accent color from your logo' : 'Add a logo first'}">${friendly ? 'Match accent to logo' : 'Use logo color'}</button>` : ''}
          <button type="button" class="btn tiny" data-brand-clear="${kind}" ${raw ? '' : 'disabled'}>${friendly ? 'Remove' : 'Clear'}</button>
          <span class="tag">${bytes ? (bytes < 1024 ? `${bytes} B embedded` : `${Math.round(bytes / 1024)} KB embedded`) : 'PNG / JPEG / BMP / GIF'}</span>
          <span class="hint-line">or drop a file here</span>
        </div>
      </div>
    </div>`;
  };
  const rawOpacity = rawVal('branding', 'hero_opacity');
  const effOpacity = rawOpacity !== undefined ? rawOpacity : (vals['branding.hero_opacity'] ?? 0.35);
  const sliderVal = Number.isFinite(Number(effOpacity)) ? Math.max(0, Math.min(1, Number(effOpacity))) : 0.35;
  return `<div class="card">
    <div class="card-head"><div><h2>${friendly ? 'Logo & hero image' : 'Branding images'}</h2><div class="hint">${friendly
      ? 'Add your own artwork. It is embedded into the installer; if an image cannot be read, the built-in graphics are used instead.'
      : 'Optional custom art embedded in the plan. Relative to the theme file; the runtime decodes with WIC and falls back to vectors on failure.'}</div></div></div>
    ${zone('logo', friendly ? 'Logo' : 'Logo mark', friendly
      ? 'A small image shown next to your app name. Up to 1 MB.'
      : 'Shown in the welcome/options brand slot when <span class="mono">show_brand</span> is on. Max 1 MB; aspect-fit into 48 DIP.')}
    ${zone('hero', friendly ? 'Hero image' : 'Hero image', friendly
      ? 'A large background image behind the installer window. Up to 4 MB.'
      : 'Cover-fit behind the whole window, faded by hero opacity. Max 4 MB; skipped in high contrast.')}
    <div class="field">
      <label for="th-branding-hero_opacity">${friendly ? 'Image strength' : 'Hero opacity'}</label>
      <div class="control brand-opacity">
        <input type="range" min="0" max="1" step="0.01" value="${sliderVal}" data-brand-opacity aria-label="Hero opacity slider">
        <input id="th-branding-hero_opacity" type="text" inputmode="decimal" class="mono ${rawOpacity !== undefined ? 'is-overridden' : ''}" data-ts="branding" data-tk="hero_opacity" data-tkind="num" value="${esc(rawOpacity !== undefined ? fmtNum(rawOpacity) : fmtNum(effOpacity))}" spellcheck="false" autocomplete="off">
        ${resetBtn('branding', 'hero_opacity', rawOpacity !== undefined)}
      </div>
    </div>
    <div class="hint-line expert-only">Branding also travels to the uninstaller through <span class="mono">unins000.dat</span>. A failed image decode logs and leaves the vector fallback in place.</div>
    <div class="hint-line friendly-only">The hero image is skipped in Windows high-contrast mode.</div>
  </div>`;
}

async function importBrandingFile(kind, source) {
  if (!state.data || !source) return;
  try {
    const rel = await invoke('import_branding_image', { data: state.data, kind, source });
    ensureSection('branding')[kind] = rel;
    markEdited();
    await refreshNow();
    toast(`${kind === 'logo' ? 'Logo' : 'Hero'} imported`, rel, 'ok');
  } catch (e) {
    toast('Image import failed', String(e), 'error');
  }
}

function dropKindAt(position) {
  if (!position) return null;
  const dpr = window.devicePixelRatio || 1;
  const x = position.x / dpr;
  const y = position.y / dpr;
  const el = document.elementFromPoint(x, y);
  const zone = el && el.closest ? el.closest('[data-brand-drop]') : null;
  return zone ? zone.dataset.brandDrop : null;
}

function highlightBrandDrop(kind) {
  document.querySelectorAll('[data-brand-drop]').forEach((zone) => {
    zone.classList.toggle('drag-over', !!kind && zone.dataset.brandDrop === kind);
  });
}

let brandingDropInit = false;
function initBrandingDrop() {
  if (brandingDropInit) return;
  const tauri = window.__TAURI__;
  if (!tauri?.event?.listen) return;
  brandingDropInit = true;
  tauri.event.listen('tauri://drag-enter', (e) => {
    if (state.tab !== 'appearance') return;
    highlightBrandDrop(dropKindAt(e.payload?.position));
  }).catch(() => {});
  tauri.event.listen('tauri://drag-over', (e) => {
    if (state.tab !== 'appearance') return;
    highlightBrandDrop(dropKindAt(e.payload?.position));
  }).catch(() => {});
  tauri.event.listen('tauri://drag-leave', () => highlightBrandDrop(null)).catch(() => {});
  tauri.event.listen('tauri://drag-drop', async (e) => {
    highlightBrandDrop(null);
    if (state.tab !== 'appearance' || !state.data) return;
    const paths = e.payload?.paths || [];
    const kind = dropKindAt(e.payload?.position);
    if (kind && paths.length) {
      await importBrandingFile(kind, paths[0]);
    } else if (paths.length) {
      toast('Drop on a branding zone', 'Drop the image onto Logo mark or Hero image in Appearance.', 'info');
    }
  }).catch(() => {});
}
initBrandingDrop();

// Curated compatibility matrix: which material + type voices belong together.
// "Surprise me" only chooses combinations validated by this matrix.
const TASTE_MATRIX = {
  editorial: { materials: ['paper', 'ink', 'soft-card'], voices: ['editorial-serif', 'humanist'] },
  'floating-card': { materials: ['soft-card', 'mica', 'frosted', 'paper'], voices: ['humanist', 'editorial-serif'] },
  band: { materials: ['frosted', 'paper', 'flat', 'chrome'], voices: ['condensed', 'humanist'] },
  'luna-rail': { materials: ['luna', 'flat'], voices: ['humanist', 'system-ui'] },
  'aqua-sheet': { materials: ['aqua', 'flat'], voices: ['humanist', 'system-ui'] },
  'candy-shell': { materials: ['candy', 'soft-card'], voices: ['humanist', 'condensed'] },
  auto: { materials: ['mica', 'flat', 'ink', 'cyber'], voices: ['system-ui', 'mono', 'condensed'] },
};
// Y2K gel materials only pair with the rounded floating-card / luna-rail
// compositions; keep "Surprise me" inside the taste-constrained matrix.
const Y2K_GEL_MATERIALS = ['aqua', 'candy', 'sticker'];
function tasteFor(preset) {
  const base = TASTE_MATRIX[preset.composition] || TASTE_MATRIX.auto;
  if (preset.collection !== 'Y2K') return base;
  const materials = preset.composition === 'floating-card'
    ? [...base.materials, ...Y2K_GEL_MATERIALS] : base.materials;
  return { materials, voices: [...base.voices, 'condensed', 'humanist'] };
}

function designSelect(key, label, options) {
  const raw = rawVal('design', key);
  const eff = effVal('design', key) || options[0];
  return `<div class="field">
    <label for="ds-${key}">${esc(label)}</label>
    <div class="control">
      <select id="ds-${key}" data-ds="${esc(key)}" class="${raw !== undefined ? 'is-overridden' : ''}">
        ${options.map((o) => `<option value="${esc(o)}" ${eff === o ? 'selected' : ''}>${esc(o)}</option>`).join('')}
      </select>
      ${resetBtn('design', key, raw !== undefined)}
    </div>
  </div>`;
}

function designSystemBox(friendly) {
  const all = presetList();
  const saved = Array.isArray(state.customPresets) ? state.customPresets : [];
  return `<div class="card">
    <div class="card-head">
      <div>
        <h2>${friendly ? 'Design your look' : 'Design axes'}</h2>
        <div class="hint">${friendly
          ? 'Four decisions shape the whole installer. Mix any combination — everything is checked for readability.'
          : '[design] axes: composition, material, type voice and readable install pacing (theme tag 41).'}</div>
      </div>
      <button type="button" class="btn tiny" data-design-surprise>${friendly ? 'Surprise me (with taste)' : 'Curated random'}</button>
    </div>
    ${friendly ? `<div class="hint-line">Start with a <strong>mood</strong> below, then refine composition, type and pace here.</div>` : ''}
    <div class="grid two">
      ${designSelect('composition', friendly ? 'Composition' : 'Composition', DESIGN_COMPOSITIONS)}
      ${designSelect('material', friendly ? 'Material' : 'Material', DESIGN_MATERIALS)}
      ${designSelect('type_voice', friendly ? 'Type voice' : 'Type voice', DESIGN_TYPE_VOICES)}
      ${selectField('design', 'min_install_ms', friendly ? 'Minimum time to read install progress' : 'min_install_ms (0 = off)', ['1400', '2000', '3000', '0'])}
    </div>
    <div class="hint-line">Progress paces itself to at least ${esc(effVal('design', 'min_install_ms') || 1400)} ms on interactive installs (300 ms per stage), so short payloads stay readable. Silent installs never wait.</div>
    <div class="divider"></div>
    <div class="row">
      <button type="button" class="btn tiny primary" data-design-save>${friendly ? 'Save this look as my preset' : 'Save as custom preset'}</button>
      ${saved.length ? `<span class="faint">${saved.length} saved in %APPDATA%\\xwi\\presets</span>` : ''}
    </div>
    ${!friendly ? `<div class="hint-line">${all.length} presets available (${saved.length} saved by you).</div>` : ''}
  </div>`;
}

export function renderAppearance() {
  if (!state.data) return '';
  const friendly = isFriendly();
  const currentPreset = theme().preset ?? 'neutral';
  const allPresets = presetList();
  const styles = allPresets.some((p) => p.id === currentPreset) ? allPresets : [...allPresets, presetMeta(currentPreset)];
  const currentMeta = presetMeta(currentPreset);
  const collection = state.designCollection || 'All';
  const brightness = state.designBrightness || 'all';
  const filtered = styles.filter((p) =>
    (collection === 'All' || (p.collection || 'Classic') === collection) &&
    (brightness === 'all' || (p.brightness || 'light') === brightness));
  const featured = filtered.slice(0, 6);
  const shown = state.designShowAll || collection !== 'All' || brightness !== 'all' ? filtered : featured;
  const presetCard = (p) => {
    const active = currentPreset === p.id;
    return `<button type="button" class="preset-card ${active ? 'active' : ''}" data-preset="${esc(p.id)}" aria-pressed="${active}" title="${esc(p.hint)}" style="${presetStyleVars(p)}">
      ${presetThumbHtml()}
      <span class="pc-body">
        <span class="pc-title">${esc(p.title)}</span>
        <span class="pc-sub">${esc(p.hint)}</span>
        <span class="pc-id">${esc(p.collection || 'Classic')} · ${esc(p.composition || 'auto')} · ${esc(p.type_voice || 'system-ui')}</span>
      </span>
      ${active ? '<span class="preset-check" aria-hidden="true">&#10003;</span>' : ''}
    </button>`;
  };
  const lightCards = shown.filter((p) => p.brightness !== 'dark').map(presetCard).join('');
  const darkCards = shown.filter((p) => p.brightness === 'dark').map(presetCard).join('');
  const coreColors = new Set(CORE_COLORS);
  const colorRows = COLOR_KEYS.map((k) => {
    const row = colorRow('color', k, friendly ? (FRIENDLY_COLOR_LABELS[k] || COLOR_LABELS[k]) : COLOR_LABELS[k], true);
    return coreColors.has(k) ? row : `<div class="expert-only">${row}</div>`;
  }).join('');

  return `<div class="hero">
      <div>
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Look &amp; feel' : 'Appearance'}</h1>
        <p>${friendly
          ? 'Pick a style, tune your colors and add your logo. The preview on the right is the real installer, updated with your changes.'
          : 'Theme tokens for the native runtime UI. Every value resolves through the real theme validator; the preview is the actual stub.'}</p>
      </div>
      <div class="hero-actions">
        <button type="button" class="btn" data-action="theme-reset">${friendly ? 'Reset changes' : 'Reset all overrides'}</button>
      </div>
    </div>

    <div class="grid two">
      <div>
        <div class="card">
          <div class="card-head">
            <div><h2>${friendly ? 'Style' : 'Preset'}</h2><div class="hint">${friendly
              ? `Choose a starting look. Your custom changes below are kept when you switch. <strong>${esc(currentMeta.title)}</strong>: ${esc(currentMeta.hint)}`
              : esc(currentMeta.hint || 'Base tokens; anything set below overrides the preset.')}</div></div>
          </div>
          <div class="row" style="flex-wrap:wrap;gap:6px;margin-bottom:10px" role="group" aria-label="Style collections">
            ${DESIGN_COLLECTIONS.filter((c) => c === 'All' || styles.some((p) => (p.collection || 'Classic') === c)).map((c) => `
              <button type="button" class="pill ${collection === c ? 'active' : ''}" data-design-collection="${esc(c)}" aria-pressed="${collection === c}">${esc(c)}</button>`).join('')}
            <span class="spacer"></span>
            <select data-design-brightness aria-label="Filter by brightness" style="width:auto">
              <option value="all" ${brightness === 'all' ? 'selected' : ''}>Any brightness</option>
              <option value="light" ${brightness === 'light' ? 'selected' : ''}>Light</option>
              <option value="dark" ${brightness === 'dark' ? 'selected' : ''}>Dark</option>
            </select>
          </div>
          ${lightCards ? `<div class="preset-group-title">${friendly ? 'Light styles' : 'Light base'}</div>
          <div class="preset-grid" role="group" aria-label="Light style presets">${lightCards}</div>` : ''}
          ${darkCards ? `<div class="preset-group-title">${friendly ? 'Dark styles' : 'Dark base'}</div>
          <div class="preset-grid" role="group" aria-label="Dark style presets">${darkCards}</div>` : ''}
          <div class="hint-line">${esc(shown.length)} of ${styles.length} design directions${friendly ? ' · each varies composition, material, type and palette — not just a hue.' : ' · switching presets keeps your overrides.'}</div>
          ${collection === 'All' && brightness === 'all' && filtered.length > 6 ? `<div style="margin-top:8px">
            <button type="button" class="btn tiny" data-design-showall>${state.designShowAll ? 'Show fewer styles' : `Show all ${filtered.length} styles`}</button>
          </div>` : ''}
        </div>

        ${designSystemBox(friendly)}

        <div class="card">
          <div class="card-head"><div><h2>Colors</h2><div class="hint">${friendly
            ? 'The main colors of your installer. Changes appear in the preview on the right.'
            : 'Semantic base colors. Use <span class="mono">#RRGGBB</span>, <span class="mono">#RRGGBBAA</span>, <span class="mono">{palette.name}</span>, or <span class="mono">system</span> for the accent.'}</div></div></div>
          ${colorRows}
          <div class="hint-line">${friendly
            ? 'Text readability is checked automatically when you save.'
            : 'WCAG contrast pairs (text/surface, muted/surface, accent/on-accent, …) are checked by the validator.'}</div>
          <div class="expert-only">
            <div class="divider"></div>
            ${paletteBox()}
          </div>
        </div>

        <div class="card expert-only">
          <div class="card-head"><div><h2>Mode variants</h2><div class="hint">Light and dark color overrides follow the OS theme at runtime.</div></div></div>
          ${variantBox('light')}
          ${variantBox('dark')}
        </div>

        ${brandingBox()}

        ${dragBox()}

        <div class="card">
          <div class="card-head"><div><h2>${friendly ? 'Window &amp; extras' : 'Window chrome &amp; layout'}</h2><div class="hint">${friendly
            ? 'Choose which finishing touches appear in the installer.'
            : 'Backdrop, window corners, density and visible UI affordances.'}</div></div></div>
          <div class="expert-only">
            <div class="group-title">Chrome</div>
            ${selectField('chrome', 'backdrop', 'Backdrop', ['mica', 'acrylic', 'gradient', 'solid'])}
            ${selectField('chrome', 'corner', 'Corners', ['round', 'square'])}
            <div class="group-title">Layout</div>
            ${selectField('layout', 'density', 'Density', ['compact', 'cozy', 'relaxed'])}
            ${selectField('layout', 'progress', 'Progress indicator', ['bar', 'ring'])}
            ${selectField('layout', 'button_align', 'Button alignment', ['trailing', 'center'])}
            ${windowRow()}
          </div>
          <div class="divider"></div>
          <div class="group-title">${friendly ? 'Finishing touches' : 'Visible UI'}</div>
          ${toggleField('layout', 'show_brand', friendly ? 'Show the logo on the welcome screen' : 'Show brand mark on welcome')}
          ${toggleField('layout', 'show_medallion', friendly ? 'Show a success badge when finished' : 'Show finish / failure medallion')}
          ${toggleField('layout', 'show_scope', friendly ? 'Show who can install the app' : 'Show install scope caption')}
          ${toggleField('layout', 'show_publisher', friendly ? 'Show the publisher name' : 'Show publisher caption')}
        </div>

        <div class="card expert-only">
          <div class="card-head"><div><h2>Typography</h2><div class="hint">Font family, scale factors and type sizes in DIP.</div></div></div>
          ${TYPE_FIELDS.map(([key, label, kind]) => kind === 'text'
            ? textField('type', key, label, 'Segoe UI Variable')
            : numField('type', key, label)).join('')}
          <div class="hint-line">Font family blank uses the Windows system UI font. Weights range 100–999.</div>
        </div>

        <div class="card expert-only">
          <div class="card-head"><div><h2>Spacing, shape &amp; components</h2><div class="hint">Density rhythm, corner radii, borders and control geometry.</div></div></div>
          <div class="group-title">Spacing</div>
          ${numField('space', 'base', 'Base unit')}
          ${numField('space', 'scale', 'Scale factor')}
          <div class="group-title">Shape</div>
          ${numField('shape', 'control', 'Control radius')}
          ${numField('shape', 'card', 'Card radius')}
          <div class="group-title">Components</div>
          ${numField('components', 'card_border', 'Card border width')}
          ${numField('components', 'control_border', 'Control border width')}
          ${numField('components', 'ring_stroke', 'Progress ring stroke')}
          ${numField('components', 'ring_radius', 'Progress ring radius')}
          ${numField('components', 'button_height', 'Button height')}
        </div>

        <div class="card expert-only">
          <div class="card-head"><div><h2>Motion</h2><div class="hint">Scene entrance/exit, interactive fades, element stagger and progress easing.</div></div></div>
          ${numField('motion', 'enter_ms', 'Enter duration (ms)')}
          ${numField('motion', 'exit_ms', 'Exit duration (ms)')}
          ${selectField('motion', 'curve', 'Entrance curve', MOTION_CURVES)}
          ${numField('motion', 'spring_stiffness', 'Spring stiffness')}
          ${numField('motion', 'spring_damping', 'Spring damping')}
          <div class="divider"></div>
          <div class="group-title">Interactive &amp; progress</div>
          ${numField('motion', 'hover_ms', 'Hover fade (ms)')}
          ${numField('motion', 'press_ms', 'Press feedback (ms)')}
          ${numField('motion', 'stagger_ms', 'Per-element stagger (ms)')}
          ${numField('motion', 'progress_ms', 'Progress easing (ms)')}
          ${selectField('motion', 'progress_curve', 'Progress curve', MOTION_CURVES)}
          <div class="hint-line"><span class="mono">stagger_ms = 0</span> shows every element together. <span class="mono">progress_curve = spring</span> uses the spring parameters above; other curves use <span class="mono">progress_ms</span>. Reduced-motion snaps everything to the final state.</div>
        </div>
      </div>

      <div class="preview-col">
        <div class="card preview-card">
          <div class="card-head">
            <div><h2>Live preview</h2><div class="hint">${friendly
              ? 'The real installer, rendered with your current settings. Unsaved edits are included; nothing is written to disk.'
              : 'Captured from the real stub with the in-memory theme and scene.'}</div></div>
            <span class="tag accent">Real runtime</span>
          </div>
          <div class="preview-scene-row">
            <div class="seg" role="group" aria-label="Preview scene">
              ${previewIds().map((id) => `<button type="button" class="${state.previewScene === id ? 'active' : ''}" data-preview-scene="${id}" aria-pressed="${state.previewScene === id}">${esc(NAMES[id])}</button>`).join('')}
            </div>
            <span class="spacer"></span>
            <span class="preview-dpi-label" title="Simulated display scaling for the preview">DPI</span>
            <div class="seg" role="group" aria-label="Preview DPI">
              ${PREVIEW_DPIS.map((d) => `<button type="button" class="${Number(state.previewDpi) === d ? 'active' : ''}" data-preview-dpi="${d}" aria-pressed="${Number(state.previewDpi) === d}">${d}</button>`).join('')}
            </div>
            <button type="button" class="btn tiny" data-action="preview-refresh" title="Refresh preview">Refresh</button>
            <button type="button" class="btn tiny" data-action="qa-sheet" title="Render every screen at this DPI into one contact sheet">QA sheet</button>
          </div>
          <div id="previewBox" class="preview-box"></div>
          <div class="preview-meta" id="previewMeta"></div>
          <div class="preview-meta" id="themeStatus"></div>
        </div>
      </div>
    </div>`;
}

async function refreshNow() {
  await runValidation();
  requestRerender();
}

function showSheetModal(statusHtml, image = '', error = '') {
  const root = document.querySelector('#modal-root');
  if (!root) return;
  const dpi = Number(state.previewDpi) || 96;
  const scenes = previewIds().map((id) => activeSceneName(id)).join(' / ');
  root.innerHTML = `<div class="modal-backdrop" data-modal-backdrop>
    <div class="modal modal-wide" role="dialog" aria-modal="true" aria-labelledby="sheetTitle">
      <h2 id="sheetTitle">QA contact sheet</h2>
      <p>${esc(scenes.length)} built-in screens rendered by the real installer at ${esc(dpi)} DPI: ${esc(scenes)}.</p>
      ${image
        ? `<img class="contact-sheet-img" alt="Contact sheet of the installer screens at ${esc(dpi)} DPI" src="data:image/png;base64,${image}">`
        : statusHtml || `<div class="preview-error" role="alert">${esc(error || 'Contact sheet failed')}</div>`}
      <div class="modal-actions sheet-actions">
        ${error ? `<button type="button" class="btn tiny" data-sheet-retry>Try again</button>` : ''}
        <button type="button" class="btn" data-sheet-save ${image ? '' : 'disabled'}>Save PNG...</button>
        <button type="button" class="btn primary" data-sheet-close>Close</button>
      </div>
    </div>
  </div>`;
  const close = () => closeModal();
  root._cancel = close;
  root.dataset.cancelReady = '1';
  root.querySelector('[data-modal-backdrop]').addEventListener('mousedown', (e) => { if (e.target === e.currentTarget) close(); });
  root.querySelector('[data-sheet-close]').addEventListener('click', close);
  const saveBtn = root.querySelector('[data-sheet-save]');
  saveBtn.addEventListener('click', async () => {
    saveBtn.disabled = true;
    try {
      const saved = await invoke('save_contact_sheet', { data: state.data, dpi: Number(state.previewDpi) || 96 });
      if (saved) toast('Contact sheet saved', saved, 'ok');
      else toast(isFriendly() ? 'Save cancelled' : 'Save cancelled', 'No contact sheet was written.', 'info');
      saveBtn.disabled = false;
    } catch (e) {
      toast('Could not save contact sheet', String(e), 'error');
      saveBtn.disabled = false;
    }
  });
  root.querySelector('[data-sheet-retry]')?.addEventListener('click', () => { loadQaSheet(); });
  root.querySelector('[data-sheet-close]')?.focus();
}

async function loadQaSheet() {
  const dpi = Number(state.previewDpi) || 96;
  showSheetModal(`<div class="contact-sheet-loading"><div class="spinner" aria-hidden="true"></div><div>Rendering all ${esc(previewIds().length)} screens at ${esc(dpi)} DPI...</div></div>`);
  try {
    const image = await invoke('contact_sheet', { data: state.data, dpi });
    showSheetModal('', image);
  } catch (e) {
    showSheetModal('', '', String(e || 'contact sheet failed'));
  }
}

function applyWindow(el) {
  const wEl = document.querySelector('[data-window="w"]');
  const hEl = document.querySelector('[data-window="h"]');
  if (!wEl || !hEl) return;
  const wt = wEl.value.trim();
  const ht = hEl.value.trim();
  if (wt === '' && ht === '') {
    delRaw('layout', 'window');
    markEdited();
    return;
  }
  const w = Number(wt);
  const h = Number(ht);
  if (/^\d+$/.test(wt) && /^\d+$/.test(ht) && Number.isFinite(w) && Number.isFinite(h)) {
    ensureSection('layout').window = [Math.round(w), Math.round(h)];
    markEdited();
    revealReset(el, 'layout', 'window');
  }
}

document.addEventListener('input', (e) => {
  const el = e.target;
  if (!state.data || !el.dataset) return;

  if (el.dataset.brandOpacity !== undefined) {
    const v = Number(el.value);
    if (!Number.isFinite(v)) return;
    const num = document.querySelector('[data-ts="branding"][data-tk="hero_opacity"]');
    if (num) num.value = fmtNum(v);
    setRaw('branding', 'hero_opacity', v);
    revealReset(el, 'branding', 'hero_opacity');
    return;
  }

  if (el.dataset.ts && el.dataset.tk && el.type !== 'checkbox' && el.tagName !== 'SELECT') {
    const { ts: section, tk: key, tkind: kind } = el.dataset;
    if (kind === 'num') {
      const v = el.value;
      if (v.trim() === '') { delRaw(section, key); markEdited(); return; }
      const n = Number(v);
      setRaw(section, key, Number.isFinite(n) ? n : v);
      if (section === 'branding' && key === 'hero_opacity' && Number.isFinite(n)) {
        const slider = document.querySelector('[data-brand-opacity]');
        if (slider) slider.value = String(Math.max(0, Math.min(1, n)));
      }
      revealReset(el, section, key);
    } else {
      if (el.value === '') {
        delRaw(section, key);
        markEdited();
      } else {
        setRaw(section, key, el.value);
        revealReset(el, section, key);
      }
      // Branding path fields enable their Match accent / Remove buttons as
      // soon as text is typed, without waiting for a rerender.
      if (section === 'branding' && (key === 'logo' || key === 'hero')) {
        const drop = el.closest('.brand-drop');
        const has = el.value.trim() !== '';
        if (drop) {
          const clear = drop.querySelector(`[data-brand-clear="${key}"]`);
          if (clear) clear.disabled = !has;
          if (key === 'logo') {
            const match = drop.querySelector('[data-brand-accent]');
            if (match) match.disabled = !has;
          }
        }
        if (!has) {
          const holder = el.closest('.field, .brand-drop');
          const r = holder ? holder.querySelector(`[data-reset="branding.${key}"]`) : null;
          if (r) r.hidden = true;
        }
      }
    }
    return;
  }

  if (el.dataset.colorPicker) {
    const { colorSection: section, colorKey: key } = el.dataset;
    const v = el.value.toLowerCase();
    setRaw(section, key, v);
    const text = document.querySelector(`[data-color-text][data-color-section="${section}"][data-color-key="${key}"]`);
    if (text) text.value = v;
    const sw = document.querySelector(`[data-swatch="${section}.${key}"]`);
    if (sw) sw.style.background = v;
    revealReset(el, section, key);
    return;
  }

  if (el.dataset.colorText) {
    const { colorSection: section, colorKey: key } = el.dataset;
    const v = el.value.trim();
    const sw = document.querySelector(`[data-swatch="${section}.${key}"]`);
    const picker = document.querySelector(`[data-color-picker][data-color-section="${section}"][data-color-key="${key}"]`);
    if (v === '') {
      delRaw(section, key);
      markEdited();
      return;
    }
    setRaw(section, key, v);
    if (HEX_COLOR.test(v)) {
      if (picker) picker.value = v.slice(0, 7);
      if (sw) sw.style.background = v;
    } else if (v === 'system') {
      if (sw) sw.style.background = 'linear-gradient(135deg, #2563EB, #7C3AED)';
    } else if (sw) {
      sw.style.background = v;
    }
    revealReset(el, section, key);
    return;
  }

  if (el.dataset.window) {
    applyWindow(el);
  }
});

document.addEventListener('change', async (e) => {
  const el = e.target;
  if (!state.data || !el.dataset) return;

  if (el.dataset.ts && el.dataset.tk && (el.type === 'checkbox' || el.tagName === 'SELECT')) {
    const { ts: section, tk: key, tkind: kind } = el.dataset;
    if (kind === 'bool') setRaw(section, key, el.checked);
    else setRaw(section, key, el.value);
    revealReset(el, section, key);
    return;
  }

  if (el.dataset.ds) {
    if (el.value === 'auto') delRaw('design', el.dataset.ds);
    else setRaw('design', el.dataset.ds, el.value);
    if (el.dataset.ds === 'type_voice' && state.data.theme.type?.family) {
      delete state.data.theme.type.family;
    }
    await refreshNow();
    return;
  }
  if (el.dataset.designBrightness) {
    state.designBrightness = el.value;
    requestRerender();
    return;
  }

  if (el.dataset.colorText && el.value.trim() === '') {
    refreshNow();
    return;
  }

  if (el.dataset.window) {
    applyWindow(el);
    const wEl = document.querySelector('[data-window="w"]');
    const hEl = document.querySelector('[data-window="h"]');
    if (wEl && hEl && (wEl.value.trim() === '' || hEl.value.trim() === '')) refreshNow();
    return;
  }

  if (el.dataset.palName) {
    const oldName = el.dataset.palName;
    const palette = ensureSection('palette');
    if (el.dataset.palValue) {
      palette[oldName] = el.value;
      markEdited();
      return;
    }
    const newName = el.value.trim();
    if (!PALETTE_KEY.test(newName)) {
      toast('Invalid palette token name', 'Use letters, digits, "_" or "-", starting with a letter.', 'warn');
      requestRerender();
      return;
    }
    if (newName !== oldName && newName in palette) {
      toast('Duplicate palette token', `"${newName}" already exists.`, 'warn');
      requestRerender();
      return;
    }
    if (newName !== oldName) {
      const entries = Object.entries(palette).map(([k, v]) => [k === oldName ? newName : k, v]);
      state.data.theme.palette = Object.fromEntries(entries);
      markEdited();
      refreshNow();
    }
    else if (el.value !== oldName) requestRerender();
  }
});

document.addEventListener('click', async (e) => {
  const btn = e.target.closest('button');
  if (!btn || !state.data) return;

  if (btn.dataset.reset) {
    const [section, key] = btn.dataset.reset.split('.');
    delRaw(section, key);
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.dataset.preset) {
    state.data.theme.preset = btn.dataset.preset;
    // A new direction brings its own axes; clear the previous one's design
    // overrides (and an explicit font family from a previous type voice).
    if (state.data.theme.design) delete state.data.theme.design;
    if (state.data.theme.type?.family) delete state.data.theme.type.family;
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.dataset.designCollection) {
    state.designCollection = btn.dataset.designCollection;
    requestRerender();
    return;
  }
  if (btn.dataset.designShowall !== undefined) {
    state.designShowAll = !state.designShowAll;
    requestRerender();
    return;
  }
  if (btn.dataset.designSurprise !== undefined) {
    // Pick a curated direction from the active collection, then apply one
    // tasteful axis tweak from the compatibility matrix.
    const pool = presetList().filter((p) =>
      (state.designCollection === 'All' || (p.collection || 'Classic') === state.designCollection) &&
      (state.designBrightness === 'all' || p.brightness === state.designBrightness) &&
      p.composition && p.composition !== 'auto');
    const choices = pool.length ? pool : presetList().filter((p) => p.composition && p.composition !== 'auto');
    if (!choices.length) return;
    const pick = choices[Math.floor(Math.random() * choices.length)];
    state.data.theme.preset = pick.id;
    delete state.data.theme.design;
    delete state.data.theme.type?.family;
    const allowed = tasteFor(pick);
    const material = allowed.materials[Math.floor(Math.random() * allowed.materials.length)];
    const voice = allowed.voices[Math.floor(Math.random() * allowed.voices.length)];
    setRaw('design', 'composition', pick.composition);
    setRaw('design', 'material', material);
    setRaw('design', 'type_voice', voice);
    toast(isFriendly() ? 'A fresh look for you' : 'Curated direction applied',
          `${pick.title} · ${material} · ${voice}`, 'ok');
    await refreshNow();
    return;
  }
  if (btn.dataset.designSave !== undefined) {
    const suggested = state.data.app?.name ? `${state.data.app.name} look` : 'My look';
    openModal({
      title: isFriendly() ? 'Save this look' : 'Save custom preset',
      text: 'Give your design direction a name. It is saved locally in %APPDATA%\\xwi\\presets and appears under "Mine" in the gallery.',
      input: { label: 'Name', value: suggested, placeholder: 'My look' },
      buttons: [
        { label: 'Save', kind: 'primary', onClick: async (value) => {
          try {
            const id = await invoke('save_custom_preset', { data: state.data, name: value || suggested });
            state.customPresets = await invoke('custom_presets');
            state.designCollection = 'Mine';
            requestRerender();
            toast('Look saved', `Saved as "${id}" under Mine.`, 'ok');
          } catch (err) {
            toast('Could not save that look', String(err), 'error');
          }
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
    return;
  }

  if (btn.dataset.brandImport) {
    const kind = btn.dataset.brandImport;
    let picked = '';
    const promptTitle = isFriendly() ? `Choose your ${kind === 'logo' ? 'logo' : 'hero'} image` : `Choose branding ${kind} image`;
    try {
      picked = await invoke('pick_file', {
        title: promptTitle,
        start: state.data.path,
        extensions: ['png', 'jpg', 'jpeg', 'bmp', 'gif'],
      });
    } catch (err) {
      toast('File picker failed', String(err), 'error');
      return;
    }
    if (picked) await importBrandingFile(kind, picked);
    return;
  }

  if (btn.hasAttribute('data-brand-accent')) {
    if (!rawVal('branding', 'logo')) return;
    btn.disabled = true;
    try {
      const url = await invoke('branding_image_data_url', { data: state.data, kind: 'logo' });
      if (!url) {
        toast('No logo image', 'Add a logo image first.', 'info');
        return;
      }
      const extracted = await extractLogoAccent(url);
      if (!extracted) {
        toast('No strong color in that logo', 'It looks monochrome, so pick an accent color manually.', 'info');
        return;
      }
      const summary = state.summary || {};
      const baseRgb = hexToRgb(summary.colors?.bg || '#FFFFFF');
      const baseIsDark = srgbLuminance(baseRgb[0], baseRgb[1], baseRgb[2]) < 0.35;
      const baseAccent = baseIsDark ? extracted.dark : extracted.light;
      setRaw('color', 'accent', baseAccent);
      setRaw('color', 'on_accent', onAccentFor(baseAccent));
      if (summary.dark) {
        const dark = ensureSection('dark');
        dark.accent = extracted.dark;
        dark.on_accent = onAccentFor(extracted.dark);
      }
      if (summary.light) {
        const light = ensureSection('light');
        light.accent = extracted.light;
        light.on_accent = onAccentFor(extracted.light);
      }
      await refreshNow();
      toast('Accent matched to your logo', `Using ${baseAccent}${summary.dark || summary.light ? ' in both light and dark modes' : ''}.`, 'ok');
    } catch (e) {
      toast('Could not read logo color', String(e), 'error');
    } finally {
      const still = document.querySelector('[data-brand-accent]');
      if (still) still.disabled = !rawVal('branding', 'logo');
    }
    return;
  }

  if (btn.dataset.brandClear) {
    delRaw('branding', btn.dataset.brandClear);
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.dataset.action === 'preview-refresh') {
    btn.disabled = true;
    await runPreview();
    btn.disabled = false;
    return;
  }

  if (btn.dataset.action === 'qa-sheet') {
    if (!state.validation.ok) {
      toast('Fix validation issues first', 'The QA contact sheet renders through the real installer, so the project must be valid.', 'warn');
      return;
    }
    btn.disabled = true;
    await loadQaSheet();
    btn.disabled = false;
    return;
  }

  if (btn.dataset.previewDpi) {
    const dpi = Number(btn.dataset.previewDpi);
    if (PREVIEW_DPIS.includes(dpi)) state.previewDpi = dpi;
    const group = btn.closest('.seg');
    if (group) {
      group.querySelectorAll('button[data-preview-dpi]').forEach((b) => {
        const active = Number(b.dataset.previewDpi) === Number(state.previewDpi);
        b.classList.toggle('active', active);
        b.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
    }
    state.previewError = '';
    state.previewStale = true;
    updatePreviewDom();
    await runPreview();
    return;
  }

  if (btn.dataset.previewScene) {
    state.previewScene = btn.dataset.previewScene;
    const group = btn.closest('.seg');
    if (group) {
      group.querySelectorAll('button[data-preview-scene]').forEach((b) => {
        const active = b.dataset.previewScene === state.previewScene;
        b.classList.toggle('active', active);
        b.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
    }
    state.previewError = '';
    updatePreviewDom();
    await runPreview();
    return;
  }

  if (btn.dataset.variantAdd) {
    const section = btn.dataset.variantAdd;
    const source = state.summary?.[section] || state.summary?.colors || {};
    const copy = {};
    for (const k of COLOR_KEYS) {
      const v = source[k];
      if (v && v !== 'system') copy[k] = v;
    }
    if (Object.keys(copy).length === 0) {
      copy.bg = section === 'dark' ? '#101010' : '#FFFFFF';
      copy.text = section === 'dark' ? '#F5F5F5' : '#111111';
    }
    state.data.theme[section] = copy;
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.dataset.variantRemove) {
    delete state.data.theme[btn.dataset.variantRemove];
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.hasAttribute('data-pal-add')) {
    const nameEl = document.querySelector('#paletteNewName');
    const valueEl = document.querySelector('#paletteNewValue');
    const name = (nameEl?.value || '').trim();
    const value = (valueEl?.value || '').trim();
    if (!PALETTE_KEY.test(name)) {
      toast('Invalid palette token name', 'Use letters, digits, "_" or "-", starting with a letter.', 'warn');
      nameEl?.focus();
      return;
    }
    if (!value) {
      toast('Palette value required', 'Enter a color such as #336699.', 'warn');
      valueEl?.focus();
      return;
    }
    const palette = ensureSection('palette');
    if (palette[name] !== undefined) {
      toast('Duplicate palette token', `"${name}" already exists.`, 'warn');
      return;
    }
    palette[name] = value;
    markEdited();
    await refreshNow();
    return;
  }

  if (btn.dataset.palRemove) {
    const palette = theme().palette;
    if (palette && typeof palette === 'object') {
      delete palette[btn.dataset.palRemove];
      if (Object.keys(palette).length === 0) delete state.data.theme.palette;
      markEdited();
      await refreshNow();
    }
    return;
  }

  if (btn.dataset.action === 'theme-reset') {
    const friendly = isFriendly();
    const preset = theme().preset ?? 'neutral';
    openModal({
      title: friendly ? 'Reset all look & feel changes?' : 'Reset all theme overrides?',
      text: friendly
        ? 'This removes your custom colors, logo, layout and motion changes and goes back to the chosen style. You can still undo with Ctrl+Z.'
        : `This removes every custom color, type, layout and motion token and keeps preset "${preset}". You can undo with Ctrl+Z.`,
      buttons: [
        { label: friendly ? 'Reset changes' : 'Reset overrides', kind: 'danger', onClick: async () => {
          state.data.theme = { preset };
          markEdited();
          await refreshNow();
          toast(friendly ? 'Changes reset' : 'Theme reset', friendly
            ? 'Removed your custom look & feel changes and restored the selected style.'
            : `Kept preset "${preset}" and removed all overrides.`, 'info');
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
  }
});
