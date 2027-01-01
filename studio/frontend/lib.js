// Shared Studio state, Tauri bridge, and cross-view UI helpers.
// Plain ES module — no bundler, no external imports.

export const TABS = ['project', 'appearance', 'strings', 'scenes', 'build'];
export const STUDIO_THEMES = [
  { id: 'midnight', name: 'Midnight', hint: 'Deep navy' },
  { id: 'daylight', name: 'Daylight', hint: 'Clean light' },
  { id: 'blossom', name: 'Blossom', hint: 'Soft rose' },
  { id: 'forest', name: 'Forest', hint: 'Calm green' },
];
const FRIENDLY_NAV = {
  project: 'Basics', appearance: 'Look & feel', strings: 'Text', scenes: 'Screens', build: 'Build & test',
};
const EXPERT_NAV = {
  project: 'Project', appearance: 'Appearance', strings: 'Strings', scenes: 'Scenes', build: 'Build',
};
const PREFS_KEY = 'xwi.studio.prefs.v1';
function loadPrefs() {
  try {
    const raw = JSON.parse(localStorage.getItem(PREFS_KEY) || '{}');
    return raw && typeof raw === 'object' ? raw : {};
  } catch { return {}; }
}
const savedPrefs = loadPrefs();
export const SCENE_IDS = ['1', '3', '4', '5', '8'];
export const SCENE_NAMES = {
  1: 'Welcome', 2: 'License', 3: 'Options', 4: 'Progress', 5: 'Finish', 8: 'Failure',
  10: 'Customize', 11: 'Drag to install',
};
export const SCENE_LAYOUTS = ['centered', 'hero-left', 'split', 'compact', 'rail'];
// Scene ids in the plan's navigation order for the project's presentation style.
export function activeSceneIds() {
  const style = state.data?.manifest?.ui?.style || 'windows';
  const license = !!state.data?.manifest?.license;
  if (style === 'drag') return license ? ['11', '2', '4', '5', '8'] : ['11', '4', '5', '8'];
  if (style === 'pkg') return license ? ['1', '2', '3', '10', '4', '5', '8'] : ['1', '3', '10', '4', '5', '8'];
  return license ? ['1', '2', '3', '4', '5', '8'] : ['1', '3', '4', '5', '8'];
}
export function activeSceneName(id) {
  const style = state.data?.manifest?.ui?.style || 'windows';
  if (String(id) === '3' && style === 'pkg') return 'Destination';
  return SCENE_NAMES[id] || String(id);
}
export function ensureActiveScene() {
  const ids = activeSceneIds();
  if (!ids.includes(String(state.previewScene))) state.previewScene = ids[0];
  return ids;
}
// Fallback gallery (real data comes from the backend `theme_presets` command,
// which resolves the built-in presets with the real theme engine).
export const DEFAULT_PRESETS = [
  { id: 'neutral', title: 'Clean & light', hint: 'Calm, system-native palette that follows Windows light or dark mode.', brightness: 'light', colors: { bg: '#FFFFFF', surface: '#F4F6F9', surfaceAlt: '#E8EBF0', text: '#111827', muted: '#5A6472', accent: '#0078D4', onAccent: '#FFFFFF', border: '#D3D9E2', success: '#176B45', danger: '#B42318' } },
  { id: 'quiet-dark', title: 'Quiet dark', hint: 'Low-glare dark colors, comfortable for evening use.', brightness: 'dark', colors: { bg: '#0B0F16', surface: '#151B26', surfaceAlt: '#1F2733', text: '#F2F5FA', muted: '#A7B0C0', accent: '#0078D4', onAccent: '#FFFFFF', border: '#303A48', success: '#4ADE80', danger: '#F87171' } },
  { id: 'vivid', title: 'Bold & bright', hint: 'Higher-contrast accents that stand out.', brightness: 'light', colors: { bg: '#FFFFFF', surface: '#F6F4FF', surfaceAlt: '#E9E4FA', text: '#171233', muted: '#55507A', accent: '#5B4BD6', onAccent: '#FFFFFF', border: '#D9D2F0', success: '#176B45', danger: '#B42318' } },
];
export const PRESETS = DEFAULT_PRESETS.map((p) => p.id);
export function presetList() {
  const builtin = Array.isArray(state.presets) && state.presets.length ? state.presets : DEFAULT_PRESETS;
  const saved = Array.isArray(state.customPresets) ? state.customPresets : [];
  return saved.length ? [...builtin, ...saved] : builtin;
}
export const DESIGN_COMPOSITIONS = ['auto', 'editorial', 'floating-card', 'band', 'luna-rail', 'aqua-sheet', 'candy-shell'];
export const DESIGN_MATERIALS = ['auto', 'flat', 'mica', 'paper', 'frosted', 'ink', 'soft-card', 'aqua', 'luna', 'candy', 'chrome', 'cyber', 'sticker'];
export const DESIGN_TYPE_VOICES = ['system-ui', 'editorial-serif', 'mono', 'condensed', 'humanist'];
export const DESIGN_COLLECTIONS = ['All', 'Classic', 'Native', 'Print', 'Nordic', 'Studio dark', 'Character', 'Y2K', 'Mine'];
export const DEFAULT_RECIPES = [
  { id: 'standard', title: 'Standard app', hint: 'A classic per-user install with a Start menu shortcut.', scope: 'per-user', preset: 'neutral', startMenuShortcut: true, desktopShortcut: false },
  { id: 'game', title: 'Game launcher', hint: 'Bold dark style with a desktop shortcut ready to play.', scope: 'per-user', preset: 'aurora', startMenuShortcut: false, desktopShortcut: true },
  { id: 'utility', title: 'No-admin utility', hint: 'Small per-user tool with no admin prompt and a crisp dark style.', scope: 'per-user', preset: 'graphite', startMenuShortcut: true, desktopShortcut: false },
  { id: 'system-aware', title: 'System-aware app', hint: 'Follows Windows light or dark mode with a calm ocean palette.', scope: 'per-user', preset: 'ocean', startMenuShortcut: true, desktopShortcut: false },
];
export function recipeList() {
  return Array.isArray(state.recipes) && state.recipes.length ? state.recipes : DEFAULT_RECIPES;
}
export function recipeMeta(id) {
  return recipeList().find((r) => r.id === id) || recipeList()[0];
}
export function presetMeta(id) {
  const list = presetList();
  return list.find((p) => p.id === id) || { id, title: id || 'Custom style', hint: 'Custom style stored in your project.', brightness: 'light', colors: DEFAULT_PRESETS[0].colors };
}
export function presetStyleVars(p) {
  const c = p.colors || {};
  const css = (v, fallback) => esc(!v || v === 'system' ? fallback : v);
  return `--p-bg:${css(c.bg, '#FFFFFF')};--p-surface:${css(c.surface, '#F4F6F9')};--p-alt:${css(c.surfaceAlt, '#E8EBF0')};--p-text:${css(c.text, '#111827')};--p-muted:${css(c.muted, '#5A6472')};--p-accent:${css(c.accent, '#0078D4')};--p-on:${css(c.onAccent, '#FFFFFF')};--p-border:${css(c.border, '#D3D9E2')}`;
}
/// Tiny CSS-only installer window painted from the preset's real palette.
export function presetThumbHtml() {
  return `<span class="style-thumb" aria-hidden="true">
    <span class="st-bar"><span class="st-dot"></span><span class="st-dot"></span><span class="st-dot"></span><span class="st-bar-title"></span></span>
    <span class="st-body">
      <span class="st-mark"></span>
      <span class="st-copy"><span class="st-line st-strong"></span><span class="st-line"></span><span class="st-line st-short"></span></span>
      <span class="st-btn"></span>
    </span>
  </span>`;
}
export const COLOR_KEYS = ['bg', 'surface', 'surface_alt', 'text', 'muted', 'accent', 'border', 'success', 'danger', 'on_accent'];
export const ELEMENT_KINDS = ['text', 'button', 'checkbox', 'progress', 'image', 'link', 'card', 'spacer'];
export const ACTIONS = ['next', 'back', 'install', 'cancel', 'close', 'retry', 'browse'];
export const BINDS = ['none', 'progress', 'stage', 'percent', 'failure', 'install_dir'];
export const STYLES = ['default', 'eyebrow', 'detail'];
export const LOCATIONS = ['start-menu', 'desktop', 'startup'];
export const LOCALE_TAG = /^[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*$/;
export const STRING_KEY = /^[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*$/;
export const PALETTE_KEY = /^[A-Za-z][A-Za-z0-9_-]*$/;
export const HEX_COLOR = /^#[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/;

export const state = {
  data: null,
  dirty: false,
  saving: false,
  loading: false,
  error: '',
  friendly: savedPrefs.friendly !== false,
  studioTheme: STUDIO_THEMES.some((t) => t.id === savedPrefs.studioTheme) ? savedPrefs.studioTheme : 'midnight',
  tab: 'project',
  schema: { required_keys: [], scene_ids: SCENE_IDS.map(Number) },
  presets: [],
  customPresets: [],
  designCollection: 'All',
  designBrightness: 'all',
  designShowAll: false,
  recipes: [],
  defaults: {},
  summary: null,
  summaryError: '',
  validation: { ok: true, lines: [], message: '', checking: false },
  previewScene: '1',
  previewDpi: 96,
  preview: null,
  previewError: '',
  previewStale: true,
  previewLoading: false,
  localeEdit: '',
  addingLocale: false,
  newLocale: '',
  stringFilter: '',
  addingKey: false,
  newKey: '',
  editScene: '1',
  buildOutput: '',
  buildRunning: false,
  lastBuildExit: null,
  lastBuildExe: '',
};

// ---------- Undo / redo history (in-memory project snapshots) ----------
const history = { past: [], future: [], current: '', baseline: '' };
let historyTimer = 0;
const snapshot = () => (state.data ? JSON.stringify(state.data) : '');

export function resetHistory() {
  clearTimeout(historyTimer);
  history.past = [];
  history.future = [];
  history.current = snapshot();
  history.baseline = history.current;
  updateUndoButtons();
}

export function commitHistoryNow() {
  clearTimeout(historyTimer);
  if (!state.data) return;
  const cur = snapshot();
  if (cur === history.current) return;
  history.past.push(history.current);
  if (history.past.length > 80) history.past.shift();
  history.current = cur;
  history.future = [];
  updateUndoButtons();
}

function scheduleHistoryCommit() {
  clearTimeout(historyTimer);
  historyTimer = setTimeout(() => {
    commitHistoryNow();
    // Keep the saved baseline accurate if the user edited back to it.
    state.dirty = snapshot() !== history.baseline;
    updateChrome();
  }, 450);
}

export function markHistorySaved() {
  commitHistoryNow();
  history.baseline = history.current;
  updateUndoButtons();
}

export function canUndo() { return history.past.length > 0 || snapshot() !== history.current; }
export function canRedo() { return history.future.length > 0; }

function updateUndoButtons() {
  const undo = $('#undoBtn');
  const redo = $('#redoBtn');
  if (undo) undo.disabled = !state.data || !canUndo();
  if (redo) redo.disabled = !state.data || !canRedo();
}

function applyHistorySnapshot(snap) {
  state.data = JSON.parse(snap);
  state.dirty = snapshot() !== history.baseline;
  invoke('set_dirty', { dirty: state.dirty }).catch(() => {});
  state.previewStale = true;
  state.validation = { ok: true, lines: [], message: '', checking: true };
  updateChrome();
  requestRerender();
  runValidation();
  if (state.tab === 'appearance') schedulePreview(300);
}

export function undoEdit() {
  if (!state.data) return false;
  // Fold any pending typing into history first so undo steps by edit group.
  commitHistoryNow();
  if (!history.past.length) {
    toast('Nothing to undo', 'No earlier project state in this session.', 'info');
    return false;
  }
  const current = history.current;
  const prev = history.past.pop();
  history.future.push(current);
  history.current = prev;
  updateUndoButtons();
  applyHistorySnapshot(prev);
  toast('Undo', 'Restored the previous project edit.', 'info');
  return true;
}

export function redoEdit() {
  if (!state.data) return false;
  if (!history.future.length) {
    toast('Nothing to redo', 'No later project state in this session.', 'info');
    return false;
  }
  commitHistoryNow();
  const next = history.future.pop();
  history.past.push(history.current);
  history.current = next;
  updateUndoButtons();
  applyHistorySnapshot(next);
  toast('Redo', 'Reapplied the project edit.', 'info');
  return true;
}

const tauri = () => window.__TAURI__ || {};
export const invoke = (cmd, args = {}) => {
  const core = tauri().core;
  if (core && core.invoke) return core.invoke(cmd, args);
  return window.__TAURI_INTERNALS__.invoke(cmd, args);
};

export const $ = (sel, root = document) => root.querySelector(sel);
export const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
export const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
export const clone = (v) => JSON.parse(JSON.stringify(v));
export const isFriendly = () => state.friendly !== false;

function savePrefs() {
  try {
    localStorage.setItem(PREFS_KEY, JSON.stringify({ friendly: !!state.friendly, studioTheme: state.studioTheme }));
  } catch { /* prefs are a convenience */ }
}

/// Reflect Friendly/Expert mode and the Studio theme on the document, and
/// sync the sidebar controls. Safe to call before or after a tab render.
export function applyStudioPrefs() {
  document.documentElement.dataset.studioTheme = state.studioTheme || 'midnight';
  document.body.classList.toggle('friendly', !!state.friendly);
  document.body.classList.toggle('expert', !state.friendly);
  $$('.nav-item[data-tab]').forEach((btn) => {
    const label = btn.querySelector('.nav-label');
    const names = state.friendly ? FRIENDLY_NAV : EXPERT_NAV;
    if (label && names[btn.dataset.tab]) label.textContent = names[btn.dataset.tab];
  });
  $$('.mode-btn[data-mode]').forEach((b) => {
    const active = (b.dataset.mode === 'friendly') === !!state.friendly;
    b.classList.toggle('active', active);
    b.setAttribute('aria-pressed', active ? 'true' : 'false');
  });
  $$('.theme-dot[data-studio-theme]').forEach((b) => {
    const active = b.dataset.studioTheme === state.studioTheme;
    b.classList.toggle('active', active);
    b.setAttribute('aria-pressed', active ? 'true' : 'false');
    const theme = STUDIO_THEMES.find((t) => t.id === b.dataset.studioTheme);
    if (theme) b.title = `${theme.name} - ${theme.hint}`;
  });
}

export function setFriendly(on) {
  const next = !!on;
  if (state.friendly === next) return;
  state.friendly = next;
  savePrefs();
  applyStudioPrefs();
  rerender();
}

export function setStudioTheme(id) {
  if (!STUDIO_THEMES.some((t) => t.id === id) || state.studioTheme === id) return;
  state.studioTheme = id;
  savePrefs();
  applyStudioPrefs();
  updateChrome();
}
export const fmtNum = (v) => (typeof v === 'number' ? String(Math.round(v * 1000) / 1000) : '');
export const asHexForPicker = (value) => {
  const s = String(value ?? '').trim();
  if (HEX_COLOR.test(s)) return s.slice(0, 7);
  return '#0078D4';
};

export function defaultLocaleId() {
  const data = state.data;
  if (!data) return '';
  const wanted = data.manifest?.ui?.default_locale;
  if (wanted && data.locales[wanted]) return wanted;
  const keys = Object.keys(data.locales);
  return keys.includes('en-US') ? 'en-US' : (keys[0] || '');
}

export function openModal({ title, text, buttons = [], input = null }) {
  closeModal();
  const root = $('#modal-root');
  if (!root) return;
  root.innerHTML = `<div class="modal-backdrop" data-modal-backdrop>
    <div class="modal" role="dialog" aria-modal="true" aria-labelledby="modalTitle">
      <h2 id="modalTitle">${esc(title)}</h2>
      <p>${esc(text)}</p>
      ${input ? `<label class="field"><span class="label">${esc(input.label || 'Name')}</span>
        <input type="text" id="modalInput" class="mono" value="${esc(input.value || '')}" placeholder="${esc(input.placeholder || '')}" spellcheck="false" autocomplete="off"></label>` : ''}
      <div class="modal-actions"></div>
    </div>
  </div>`;
  const modalInput = root.querySelector('#modalInput');
  if (modalInput) modalInput.focus();
  const actions = root.querySelector('.modal-actions');
  const backdrop = root.querySelector('[data-modal-backdrop]');
  let cancel = () => closeModal();
  buttons.forEach((b, i) => {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `btn${b.kind === 'primary' ? ' primary' : ''}${b.kind === 'danger' ? ' danger' : ''}`;
    btn.textContent = b.label;
    if (b.cancel) cancel = () => closeModal();
    btn.addEventListener('click', () => {
      if (!b.onClick) { closeModal(); return; }
      const result = b.onClick(modalInput ? modalInput.value : undefined);
      if (result && typeof result.then === 'function') {
        btn.disabled = true;
        result.then((keep) => {
          if (keep === false) btn.disabled = false;
          else closeModal();
        }, () => { btn.disabled = false; });
      } else if (result !== false) {
        closeModal();
      }
    });
    actions.appendChild(btn);
    if (b.kind === 'primary' || (b.cancel && i === buttons.length - 1 && !buttons.some((x) => x.kind === 'primary'))) {
      setTimeout(() => btn.focus(), 0);
    }
  });
  backdrop.addEventListener('mousedown', (e) => { if (e.target === e.currentTarget) cancel(); });
  root.dataset.cancelReady = '1';
  root._cancel = cancel;
}

export function closeModal() {
  const root = $('#modal-root');
  if (!root) return;
  root.innerHTML = '';
  root._cancel = null;
}

export function isModalOpen() {
  const root = $('#modal-root');
  return !!(root && root.firstElementChild);
}

export function cancelModal() {
  const root = $('#modal-root');
  if (root && root._cancel) root._cancel();
  else closeModal();
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && isModalOpen()) {
    e.preventDefault();
    cancelModal();
  }
});

// ---------- Toasts ----------
const TOAST_ICONS = {
  ok: 'M5 12l5 5 9-10',
  error: 'M6 6l12 12M18 6L6 18',
  warn: 'M12 4l9 16H3zM12 10v4M12 17v.5',
  info: 'M12 11v6M12 7v.5',
};

export function toast(title, detail = '', kind = 'info', timeout) {
  const root = $('#toasts');
  if (!root) return;
  while (root.children.length >= 4) root.firstElementChild.remove();
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.setAttribute('role', kind === 'error' ? 'alert' : 'status');
  el.innerHTML = `<span class="t-icon" aria-hidden="true"><svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="${TOAST_ICONS[kind] || TOAST_ICONS.info}"/></svg></span>
    <div class="t-body"><div class="t-title">${esc(title)}</div>${detail ? `<div class="t-detail">${esc(detail)}</div>` : ''}</div>
    <button type="button" class="t-close" aria-label="Dismiss notification">✕</button>`;
  el.querySelector('.t-close').addEventListener('click', () => el.remove());
  root.appendChild(el);
  const ms = timeout ?? (kind === 'error' ? 9000 : 4200);
  setTimeout(() => el.remove(), ms);
}

// ---------- Window title / validation / chrome ----------
function setWindowTitle(title) {
  document.title = title;
  try {
    const win = tauri().window?.getCurrentWindow?.();
    if (win && win.setTitle) win.setTitle(title).catch(() => {});
  } catch { /* title is cosmetic */ }
}

export function updateChrome() {
  const has = !!state.data;
  const manifest = has ? (state.data.manifest || {}) : {};
  const app = manifest.app || {};
  const name = app.name || 'Untitled';

  $$('.nav-item[data-tab]').forEach((b) => {
    const active = b.dataset.tab === state.tab && has;
    b.classList.toggle('active', active);
    if (active) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
    b.disabled = !has;
  });

  const saveBtn = $('#saveBtn');
  if (saveBtn) saveBtn.disabled = !has || state.saving || !state.dirty;
  const dirtyBadge = $('#dirtyBadge');
  if (dirtyBadge) dirtyBadge.hidden = !(has && state.dirty);

  const pill = $('#validationPill');
  if (pill) {
    const friendly = isFriendly();
    pill.classList.remove('ok', 'bad', 'busy');
    if (!has) {
      pill.textContent = 'No project';
    } else if (state.loading) {
      pill.classList.add('busy');
      pill.textContent = 'Opening…';
    } else if (state.validation.checking) {
      pill.classList.add('busy');
      pill.textContent = 'Checking…';
    } else if (state.validation.ok) {
      pill.classList.add('ok');
      pill.textContent = friendly ? 'All good' : 'Valid';
    } else {
      const count = state.validation.lines.length || 1;
      pill.classList.add('bad');
      pill.textContent = friendly ? `${count} to fix` : `${count} issue${count === 1 ? '' : 's'}`;
    }
  }

  const projName = $('#projectName');
  if (projName) projName.textContent = has ? name : (isFriendly() ? 'Open a project' : 'Open project.');
  const projPath = $('#projectPath');
  if (projPath) projPath.textContent = has ? state.data.path : '';

  const card = $('#projectCard');
  if (card) {
    if (has) {
      const locales = Object.keys(state.data.locales || {}).length;
      const shortcuts = (manifest.shortcuts || []).length;
      const scenes = Object.keys(manifest.scenes || {}).length;
      card.innerHTML = `<div class="pc-label">${esc(name)} <span class="faint">${esc(app.version || '')}</span></div>
        <div class="pc-path" title="${esc(state.data.path)}">${esc(state.data.path)}</div>
        <div class="pc-meta"><span>${locales} ${isFriendly() ? (locales === 1 ? 'language' : 'languages') : (locales === 1 ? 'locale' : 'locales')}</span><span>${shortcuts} shortcut${shortcuts === 1 ? '' : 's'}</span><span>${scenes} ${isFriendly() ? (scenes === 1 ? 'screen' : 'screens') : (scenes === 1 ? 'scene' : 'scenes')}</span></div>`;
    } else {
      card.innerHTML = isFriendly()
        ? `<div class="pc-label">No project open</div><div class="pc-path">Create a new installer or open a folder that has <span class="mono">xwi.toml</span>.</div>`
        : `<div class="pc-label">No project open</div><div class="pc-path">Open a folder containing <span class="mono">xwi.toml</span></div>`;
    }
  }

  const welcomeTag = $('#welcomeThemeTag');
  if (welcomeTag) {
    const theme = STUDIO_THEMES.find((t) => t.id === state.studioTheme);
    if (theme) welcomeTag.textContent = `${theme.name} look`;
  }

  setWindowTitle(has ? `${name}${state.dirty ? ' •' : ''} — xWI Studio` : 'xWI Studio');

  const banner = $('#validationBanner');
  if (banner) {
    const lines = state.validation.lines || [];
    if (!has || state.validation.ok || !lines.length) {
      banner.hidden = true;
      banner.innerHTML = '';
    } else {
      banner.hidden = false;
      banner.innerHTML = `<div class="vb-title">${isFriendly() ? 'Please fix these before saving' : 'Validation failed — fix before saving'}</div><ul>${lines.map((l) => `<li>${esc(l)}</li>`).join('')}</ul>`;
    }
  }
  markInvalidFields();
  syncAppearanceStatus();
  updateUndoButtons();
  applyStudioPrefs();
}

function markInvalidFields() {
  const lines = state.validation.ok ? [] : (state.validation.lines || []);
  const bad = (token) => token && lines.some((l) => l.includes(`${token}:`) || l.includes(` ${token} `) || l.includes(`\`${token}\``));
  $$('[data-ts][data-tk]').forEach((input) => {
    const token = `${input.dataset.ts}.${input.dataset.tk}`;
    const invalid = bad(token);
    input.classList.toggle('invalid', invalid);
    input.setAttribute('aria-invalid', invalid ? 'true' : 'false');
  });
  $$('[data-window]').forEach((input) => {
    const invalid = bad('layout.window');
    input.classList.toggle('invalid', invalid);
    input.setAttribute('aria-invalid', invalid ? 'true' : 'false');
  });
  $$('[data-mpath]').forEach((input) => {
    const invalid = bad(input.dataset.mpath);
    input.classList.toggle('invalid', invalid);
    input.setAttribute('aria-invalid', invalid ? 'true' : 'false');
  });
}

export function syncAppearanceStatus() {
  const status = $('#themeStatus');
  if (status) {
    if (state.summaryError) {
      status.textContent = `Theme error: ${state.summaryError}`;
      status.classList.add('preview-error');
    } else if (state.summary) {
      const preset = state.data?.theme?.preset || 'neutral';
      status.textContent = isFriendly()
        ? `Showing the "${presetMeta(preset).title}" style with your changes.`
        : `Resolved preset "${preset}" with the real theme resolver.`;
      status.classList.remove('preview-error');
    } else if (state.data) {
      status.textContent = 'Resolving theme…';
      status.classList.remove('preview-error');
    }
  }
  updatePreviewDom();
}

// ---------- Dirty tracking, validation, summary, preview ----------
let validateTimer = 0;
let validateToken = 0;
let previewTimer = 0;
let previewToken = 0;
let previewEditSeq = 0;
let editSeq = 0;
let rerender = () => {};
let reloadHandler = async () => false;
export function setReloadHandler(fn) { reloadHandler = fn; }

export function setRerender(fn) { rerender = fn; }
export function requestRerender() { rerender(); }

export function setDirtyFlag(dirty, notify = true) {
  state.dirty = dirty;
  if (notify) invoke('set_dirty', { dirty }).catch(() => {});
  updateChrome();
}

export function markEdited() {
  if (!state.data) return;
  editSeq += 1;
  clearTimeout(previewTimer);
  state.previewStale = true;
  state.dirty = true;
  scheduleHistoryCommit();
  invoke('set_dirty', { dirty: true }).catch(() => {});
  scheduleRevalidate();
}

export function scheduleRevalidate(delay = 380) {
  state.validation.checking = true;
  updateChrome();
  clearTimeout(validateTimer);
  validateTimer = setTimeout(() => { runValidation(); }, delay);
}

export async function runValidation() {
  if (!state.data) return;
  const token = ++validateToken;
  const data = state.data;
  state.validation.checking = true;
  let result;
  try {
    result = await invoke('validate_project', { data });
  } catch (e) {
    result = { ok: false, message: String(e), lines: String(e).split('\n').filter(Boolean) };
  }
  let summary = null;
  let summaryError = '';
  try {
    summary = await invoke('theme_summary', { data });
  } catch (e) {
    summaryError = String(e);
  }
  if (token !== validateToken) return;
  const hadSummary = !!state.summary;
  const lines = Array.isArray(result.lines) && result.lines.length ? result.lines : (result.message ? String(result.message).split('\n').filter(Boolean) : []);
  state.validation = { ok: !!result.ok, lines, message: result.message || '', checking: false };
  state.summary = summary;
  state.summaryError = summaryError;
  updateChrome();
  if (state.tab === 'appearance') {
    if (!hadSummary && summary) {
      // First summary after load: fill effective values the fields rendered without.
      rerender();
      if (state.validation.ok) schedulePreview(300);
    } else if (state.validation.ok && !state.summaryError) {
      schedulePreview(650);
    } else if (state.validation.ok && state.summaryError) {
      previewToken += 1;
      state.previewLoading = false;
      state.previewError = state.summaryError;
      updatePreviewDom();
    } else {
      previewToken += 1;
      state.previewLoading = false;
      state.previewError = state.summaryError || 'Fix the validation issues to render a preview.';
      updatePreviewDom();
    }
  }
}

export function schedulePreview(delay = 750) {
  clearTimeout(previewTimer);
  if (state.tab !== 'appearance' || !state.data) return;
  previewTimer = setTimeout(() => { runPreview(); }, delay);
}

export async function runPreview() {
  if (!state.data || state.tab !== 'appearance') return;
  if (!state.validation.ok) {
    state.previewError = state.summaryError || 'Fix the validation issues to render a preview.';
    state.previewLoading = false;
    updatePreviewDom();
    return;
  }
  const token = ++previewToken;
  const seqAtStart = editSeq;
  ensureActiveScene();
  const screen = Number(state.previewScene);
  const dpi = Number(state.previewDpi) || 96;
  state.previewLoading = true;
  state.previewError = '';
  updatePreviewDom();
  try {
    const b64 = await invoke('preview', { data: state.data, screen, dpi });
    if (token !== previewToken) return;
    state.preview = { screen: String(state.previewScene), dpi: String(dpi), url: `data:image/png;base64,${b64}` };
    state.previewLoading = false;
    state.previewError = '';
    if (seqAtStart === editSeq) state.previewStale = false;
    updatePreviewDom();
    if (seqAtStart !== editSeq) schedulePreview(300);
  } catch (e) {
    if (token !== previewToken) return;
    state.previewLoading = false;
    state.previewError = String(e || 'preview failed');
    updatePreviewDom();
  }
}

export function updatePreviewDom() {
  const box = $('#previewBox');
  if (!box) return;
  const sceneName = activeSceneName(state.previewScene);
  const friendly = isFriendly();
  if (state.previewLoading) {
    box.innerHTML = `<div class="preview-empty"><div class="spinner" aria-hidden="true"></div><div>${friendly ? 'Rendering' : 'Capturing scene'} ${esc(state.previewScene)} - ${esc(sceneName)} at ${esc(state.previewDpi)} DPI ${friendly ? 'with the real installer.' : 'with the real runtime.'}</div></div>`;
  } else if (state.previewError) {
    box.innerHTML = `<div class="preview-empty preview-error-panel" role="alert"><div class="t-title">Preview unavailable</div><div class="preview-error">${esc(state.previewError)}</div><button type="button" class="btn tiny" data-action="preview-refresh">Try again</button></div>`;
  } else if (state.preview) {
    box.innerHTML = `<img class="preview-frame" alt="Runtime preview of ${esc(activeSceneName(state.preview.screen))} at ${esc(state.preview.dpi || state.previewDpi)} DPI" src="${state.preview.url}">`;
  } else {
    box.innerHTML = `<div class="preview-empty"><div>${friendly ? 'Your preview will appear here.' : 'No preview yet.'}</div><div class="faint">${friendly ? 'Pick a screen below and edit the theme - it updates automatically.' : 'Select a scene and refresh, or edit the theme to capture it.'}</div></div>`;
  }
  const meta = $('#previewMeta');
  if (meta) {
    const stale = state.previewStale && state.preview && !state.previewLoading ? (friendly ? ' - updating when you pause' : ' - capture is stale') : '';
    const dpi = state.preview?.dpi || state.previewDpi;
    meta.textContent = state.preview
      ? `Scene ${state.preview.screen} - ${activeSceneName(state.preview.screen)} - ${dpi} DPI${friendly ? ' - real installer preview' : ' - real stub capture'}${stale}`
      : (friendly ? 'Rendered by the real installer engine, not a mockup.' : 'Preview is rendered by the real native stub, not a mock.');
  }
}

// ---------- Save ----------
async function saveInternal({ silent = false, force = false } = {}) {
  if (!state.data || state.saving) return false;
  state.saving = true;
  updateChrome();
  const payload = force ? { ...state.data, disk_hash: '' } : state.data;
  try {
    const message = await invoke('write_project', { data: payload });
    state.saving = false;
    state.validation = { ok: true, lines: [], message: '', checking: false };
    state.dirty = false;
    markHistorySaved();
    invoke('set_dirty', { dirty: false }).catch(() => {});
    updateChrome();
    try {
      state.data.disk_hash = await invoke('project_hash', { path: state.data.path });
    } catch { /* conflict tracking falls back to the next read */ }
    if (!silent) toast('Saved', message, 'ok');
    return true;
  } catch (e) {
    const text = String(e || 'save failed');
    state.saving = false;
    if (text.startsWith('save conflict:')) {
      updateChrome();
      const detail = text.replace(/^save conflict:\s*/, '');
      openModal({
        title: 'Project changed on disk',
        text: `${detail} Choose Overwrite files to keep your Studio edits, or Reload from disk to discard them and load the current files.`,
        buttons: [
          { label: 'Overwrite files', kind: 'danger', onClick: async () => { await saveInternal({ silent, force: true }); } },
          { label: 'Reload from disk', onClick: async () => { if (state.data) await reloadHandler(state.data.path); } },
          { label: 'Cancel', cancel: true },
        ],
      });
      return false;
    }
    state.validation = { ok: false, lines: text.split('\n').filter(Boolean), message: text, checking: false };
    updateChrome();
    if (!silent) toast('Not saved', text, 'error');
    return false;
  }
}

export async function saveProject(options = {}) {
  return saveInternal(options);
}

// ---------- Validation for picking ----------
const STRING_KEY_WARN = new Set();

export function stringValue(localeId, key) {
  const v = state.data?.locales?.[localeId]?.strings?.[key];
  return v == null ? undefined : String(v);
}

export function ensureLocaleStrings(localeId) {
  const data = state.data;
  if (!data) return {};
  if (!data.locales[localeId]) data.locales[localeId] = { locale: localeId, strings: {} };
  const loc = data.locales[localeId];
  if (!loc.strings || typeof loc.strings !== 'object') loc.strings = {};
  return loc.strings;
}

export function missingRequiredKeys(localeId) {
  const strings = state.data?.locales?.[localeId]?.strings || {};
  return (state.schema.required_keys || []).filter((k) => !(k in strings));
}

export function localeStringsUrl(localeId) {
  return `locales/${localeId}.toml`;
}

export function unusedStringKeyWarnings() {
  return STRING_KEY_WARN;
}
