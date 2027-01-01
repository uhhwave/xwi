// xWI Studio frontend entry: boot, topbar, tabs, project lifecycle and shortcuts.
import {
  state, TABS, $, $$, esc, invoke, setRerender, updateChrome, saveProject, setDirtyFlag,
  runValidation, runPreview, schedulePreview, openModal, isModalOpen, toast,
  resetHistory, undoEdit, redoEdit, isFriendly, applyStudioPrefs, setFriendly, setStudioTheme,
  setReloadHandler, STUDIO_THEMES, ensureActiveScene, activeSceneIds,
} from './lib.js';
import { renderProject } from './project.js';
import { renderAppearance } from './appearance.js';
import { renderStrings } from './strings.js';
import { renderScenes } from './scenes.js';
import { renderBuild } from './build.js';
import { openSetupWizard } from './setup.js';

const RENDERERS = {
  project: renderProject,
  appearance: renderAppearance,
  strings: renderStrings,
  scenes: renderScenes,
  build: renderBuild,
};

const FEATURE_ICONS = {
  project: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h10"/></svg>',
  appearance: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8"/><path d="M12 4v16M4 12h16"/></svg>',
  text: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 18l4-12 4 12M6.5 14h5M15 18v-8m3 8V6"/></svg>',
  build: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 7l5 5-5 5M12 17h7"/></svg>',
};

function initialTab() {
  const configured = window.XWI_STUDIO_DEFAULT_TAB;
  return TABS.includes(configured) ? configured : 'project';
}

function currentThemeName() {
  return STUDIO_THEMES.find((t) => t.id === state.studioTheme)?.name || 'Midnight';
}

function welcomeHtml() {
  const friendly = isFriendly();
  if (state.error) {
    return `<div class="welcome">
      <div class="card welcome-card">
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Hmm, we could not open that folder' : 'Could not open the project'}</h1>
        <p class="hint">${friendly
          ? 'That folder does not look like an xWI project yet. Pick a folder that contains <span class="mono">xwi.toml</span>, or start a brand-new installer instead.'
          : 'Choose a folder containing a valid <span class="mono">xwi.toml</span>.'}</p>
        <div class="preview-error">${esc(state.error)}</div>
        <div class="welcome-actions">
          <button type="button" class="btn primary" data-action="open-project">Choose another folder.</button>
          <button type="button" class="btn" data-action="new-project">${friendly ? 'Create a new installer instead' : 'New project'}</button>
        </div>
      </div>
    </div>`;
  }
  return `<div class="welcome">
    <div class="welcome-hero">
      <div class="welcome-hero-copy">
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Let&#39;s make your installer.' : 'Shape a native installer.'}</h1>
        <p>${friendly
          ? 'No setup skills needed. Answer a few friendly questions and Studio creates a real, ready-to-edit Windows installer project - then polish its look, words and screens with live previews from the actual installer engine.'
          : 'xWI Studio edits <span class="mono">xwi.toml</span>, theme tokens and locale strings, previews every scene in the real runtime, and builds a setup exe with the real CLI.'}</p>
        <div class="welcome-actions">
          <button type="button" class="btn primary big" data-action="new-project" id="welcomeNewBtn">${friendly ? 'Create a new installer' : 'New project'}</button>
          <button type="button" class="btn big" data-action="open-project" id="welcomeOpenBtn">${friendly ? 'Open existing project' : 'Open project folder'}</button>
          <span class="hint-line">${friendly ? 'Already have a project folder? <kbd>Ctrl+O</kbd>' : '<kbd>Ctrl+O</kbd>'}</span>
        </div>
      </div>
      <div class="welcome-illustration" aria-hidden="true">
        <div class="wi-window">
          <div class="wi-bar"><span class="wi-dot"></span><span class="wi-dot"></span><span class="wi-dot"></span><span class="wi-title">Setup</span></div>
          <div class="wi-body">
            <div class="wi-mark">A</div>
            <div class="wi-line long"></div>
            <div class="wi-line"></div>
            <div class="wi-progress"><span></span></div>
            <div class="wi-actions"><span class="wi-btn ghost"></span><span class="wi-btn"></span><span class="wi-btn accent"></span></div>
          </div>
        </div>
        <span class="visual-tag t1">Your logo</span>
        <span class="visual-tag t2">Your colors</span>
        <span class="visual-tag t3">Your words</span>
      </div>
    </div>
    <div class="start-grid">
      <div class="card start-card start-new">
        <div class="start-step-badge">New here?</div>
        <h2>${friendly ? 'Start with the setup helper' : 'Create a project'}</h2>
        <p class="hint">${friendly
          ? 'Four easy steps: name your app, point to its files, pick a look and choose where to save it. Studio does the technical setup for you.'
          : 'Scaffolds <span class="mono">xwi.toml</span>, theme, locale and payload folder with the real validators.'}</p>
        <ol class="start-steps">
          <li><span>1</span> Name your app</li>
          <li><span>2</span> Add its files &amp; install folder</li>
          <li><span>3</span> Pick a look</li>
          <li><span>4</span> Create &amp; open it</li>
        </ol>
        <div class="welcome-actions"><button type="button" class="btn primary" data-action="new-project">${friendly ? 'Start the setup helper' : 'New project'}</button></div>
      </div>
      <div class="card start-card">
        <div class="start-step-badge">Already started?</div>
        <h2>${friendly ? 'Open a project you already have' : 'Open a project'}</h2>
        <p class="hint">${friendly
          ? 'Choose the folder that holds your <span class="mono">xwi.toml</span> - for example <span class="mono">specs/golden/sample</span>. Changes stay in memory until you press Save.'
          : 'Pick a folder containing <span class="mono">xwi.toml</span>, such as <span class="mono">specs/golden/sample</span>. Edits stay in memory until Save.'}</p>
        <div class="welcome-open">
          <button type="button" class="btn" data-action="open-project">Open project folder.</button>
          <kbd>Ctrl+O</kbd>
        </div>
        <div class="hint-line" style="margin-top:10px">${friendly
          ? 'Your project stays where it is. Studio never moves or touches your app files until you press Save or build.'
          : 'Edits are validated in memory and written only on Save.'}</div>
      </div>
    </div>
    <div class="welcome-features">
      <div class="feature">
        <span class="feature-ico">${FEATURE_ICONS.project}</span>
        <div><strong>${friendly ? 'Set the basics' : 'Project'}</strong><span>${friendly
          ? 'Name your app, choose its install folder, add shortcuts and pick its main language.'
          : 'Manifest, install layout, shortcuts, archive mode and signing profile - validated on save.'}</span></div>
      </div>
      <div class="feature">
        <span class="feature-ico">${FEATURE_ICONS.appearance}</span>
        <div><strong>${friendly ? 'Style every screen' : 'Appearance'}</strong><span>${friendly
          ? 'Pick a look, tune colors, add a logo or hero image and watch the real installer preview update.'
          : 'Full theme surface with live preview captured from the real stub, not a mock.'}</span></div>
      </div>
      <div class="feature">
        <span class="feature-ico">${FEATURE_ICONS.text}</span>
        <div><strong>${friendly ? 'Edit words & screens' : 'Strings &amp; scenes'}</strong><span>${friendly
          ? 'Rewrite the text on each screen, add more languages and customize the built-in screens.'
          : 'Locale files, required keys, and per-scene element overrides.'}</span></div>
      </div>
      <div class="feature">
        <span class="feature-ico">${FEATURE_ICONS.build}</span>
        <div><strong>${friendly ? 'Build & test' : 'Build'}</strong><span>${friendly
          ? 'Make the setup&#8288;.exe, try a safe install-and-uninstall test and check the finished file.'
          : 'Run the real <span class="mono">xwi</span> CLI: build, test round-trip, doctor and verify.'}</span></div>
      </div>
    </div>
  </div>`;
}

const TAB_GUIDE = [
  { tab: 'project', label: 'Basics', blurb: 'Name your app, choose where it installs and add shortcuts.' },
  { tab: 'appearance', label: 'Look & feel', blurb: 'Pick a style, tune colors, add a logo or hero image and watch the live preview.' },
  { tab: 'strings', label: 'Text', blurb: 'Rewrite the words on every screen and add more languages.' },
  { tab: 'scenes', label: 'Screens', blurb: 'See the setup screens and customize what appears on each one.' },
  { tab: 'build', label: 'Build & test', blurb: 'Make the setup exe, try it safely and check the finished file.' },
];

function guideBarHtml() {
  if (!isFriendly() || !state.data) return '';
  const idx = Math.max(0, TAB_GUIDE.findIndex((g) => g.tab === state.tab));
  const cur = TAB_GUIDE[idx];
  const prev = TAB_GUIDE[idx - 1];
  const next = TAB_GUIDE[idx + 1];
  return `<nav class="guide-bar" aria-label="Guided setup steps">
    <div class="guide-dots" aria-hidden="true">${TAB_GUIDE.map((g, i) => `<span class="${i === idx ? 'active' : i < idx ? 'done' : ''}"></span>`).join('')}</div>
    <div class="guide-copy">
      <div class="guide-eyebrow">Step ${idx + 1} of ${TAB_GUIDE.length} &middot; ${esc(cur.label)}</div>
      <div class="guide-blurb">${esc(cur.blurb)}</div>
    </div>
    <div class="guide-actions">
      ${prev ? `<button type="button" class="btn" data-action="guide-tab" data-tab="${prev.tab}">&larr; ${esc(prev.label)}</button>` : ''}
      ${next
        ? `<button type="button" class="btn primary" data-action="guide-tab" data-tab="${next.tab}">Next: ${esc(next.label)} &rarr;</button>`
        : `<button type="button" class="btn" data-action="guide-tab" data-tab="project">Start over at Basics</button>`}
    </div>
  </nav>`;
}

function startNewProject() {
  openSetupWizard(async (created) => {
    const ok = await openProject(created.path, { quiet: true });
    if (!ok) return;
    const files = Number(created.copiedFiles) || 0;
    const detail = files > 0
      ? `Copied ${files} file${files === 1 ? '' : 's'} into payload. Follow the five guided steps at the bottom of each page to finish your installer.`
      : 'Follow the five guided steps at the bottom of each page, then build your installer on Build & test.';
    toast(isFriendly() ? 'Your installer project is ready!' : 'Project created', detail, 'ok');
  });
}

function renderTab() {
  const content = $('#content');
  if (!content) return;
  if (!state.data) {
    content.innerHTML = `<div class="view">${welcomeHtml()}</div>`;
    updateChrome();
    return;
  }
  const renderer = RENDERERS[state.tab] || renderProject;
  content.innerHTML = `<div class="view">${renderer()}${guideBarHtml()}</div>`;
  updateChrome();
  if (state.tab === 'appearance') {
    if (state.summary == null && !state.validation.checking) runValidation();
    else if (state.validation.ok && state.summary && (!state.preview || state.previewStale || state.preview.screen !== state.previewScene || Number(state.preview.dpi) !== Number(state.previewDpi))) {
      schedulePreview(50);
    }
  }
  if (state.tab === 'build') {
    const pre = $('#console');
    if (pre) pre.scrollTop = pre.scrollHeight;
  }
}

function switchTab(tab) {
  if (!TABS.includes(tab) || !state.data) return;
  state.tab = tab;
  renderTab();
  const content = $('#content');
  if (content) {
    content.scrollTop = 0;
    content.focus({ preventScroll: true });
  }
}

async function openProject(path, opts = {}) {
  if (!path || state.loading) return false;
  state.loading = true;
  updateChrome();
  let data;
  try {
    data = await invoke('read_project', { path });
  } catch (e) {
    state.loading = false;
    if (!state.data) state.error = String(e);
    renderTab();
    updateChrome();
    toast(isFriendly() ? 'Could not open that project' : 'Could not open project', String(e), 'error');
    return false;
  }
  state.loading = false;
  state.data = data;
  state.error = '';
  state.dirty = false;
  invoke('set_dirty', { dirty: false }).catch(() => {});
  state.tab = initialTab();
  state.validation = { ok: true, lines: [], message: '', checking: true };
  state.summary = null;
  state.summaryError = '';
  state.preview = null;
  state.previewError = '';
  state.previewLoading = false;
  state.previewStale = true;
  state.previewDpi = 96;
  ensureActiveScene();
  state.editScene = activeSceneIds()[0];
  state.localeEdit = data.manifest?.ui?.default_locale || Object.keys(data.locales || {})[0] || '';
  state.addingLocale = false;
  state.newLocale = '';
  state.stringFilter = '';
  state.addingKey = false;
  state.newKey = '';
  state.buildOutput = '';
  state.lastBuildExit = null;
  state.lastBuildExe = '';
  state.buildRunning = false;
  resetHistory();
  renderTab();
  if (!opts.quiet) toast(isFriendly() ? 'Project opened' : 'Project opened', data.path, 'ok');
  await runValidation();
  return true;
}

async function pickAndOpen() {
  let picked;
  try {
    picked = await invoke('pick_folder', {
      title: isFriendly() ? 'Choose your xWI project folder' : 'Open xWI project folder',
      start: state.data?.path || null,
    });
  } catch (e) {
    toast(isFriendly() ? 'Folder picker failed' : 'Folder picker failed', String(e), 'error');
    return;
  }
  if (!picked) return;
  await openProject(picked);
}

async function requestOpen() {
  if (state.loading) return;
  if (state.data && state.dirty) {
    openModal({
      title: isFriendly() ? 'You have unsaved changes' : 'Unsaved changes',
      text: isFriendly()
        ? `Save your edits to ${state.data.manifest?.app?.name || 'this project'} before opening another project?`
        : `Save changes to ${state.data.manifest?.app?.name || 'this project'} before opening another project?`,
      buttons: [
        { label: 'Save & open', kind: 'primary', onClick: async () => {
          const ok = await saveProject();
          if (!ok) return false;
          await pickAndOpen();
        } },
        { label: isFriendly() ? 'Discard & open' : 'Discard & open', kind: 'danger', onClick: async () => {
          setDirtyFlag(false);
          await pickAndOpen();
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
    return;
  }
  await pickAndOpen();
}

async function requestClose() {
  if (!state.data || !state.dirty) {
    try { await invoke('confirm_close'); } catch { /* window is closing */ }
    return;
  }
  openModal({
    title: isFriendly() ? 'You have unsaved changes' : 'Unsaved changes',
    text: `Save changes to ${state.data.manifest?.app?.name || 'this project'} before closing Studio?`,
    buttons: [
      { label: 'Save & close', kind: 'primary', onClick: async () => {
        const ok = await saveProject();
        if (!ok) return false;
        await invoke('confirm_close');
      } },
      { label: 'Discard & close', kind: 'danger', onClick: async () => {
        setDirtyFlag(false);
        await invoke('confirm_close');
      } },
      { label: 'Cancel', cancel: true },
    ],
  });
}

function showShortcuts() {
  const friendly = isFriendly();
  openModal({
    title: friendly ? 'Keyboard shortcuts' : 'Keyboard shortcuts',
    text: friendly
      ? 'Save Ctrl+S · Open Ctrl+O · Undo Ctrl+Z · Redo Ctrl+Shift+Z or Ctrl+Y · Tabs Ctrl+1…5 · Validate F5'
      : 'Ctrl+S save · Ctrl+O open · Ctrl+Z undo · Ctrl+Shift+Z / Ctrl+Y redo · Ctrl+1…5 tabs · F5 validate or refresh preview.',
    buttons: [{ label: 'Got it', kind: 'primary', cancel: true }],
  });
}

function bindChrome() {
  $('#saveBtn')?.addEventListener('click', () => { saveProject(); });
  $('#openBtn')?.addEventListener('click', () => { requestOpen(); });
  $('#undoBtn')?.addEventListener('click', () => { undoEdit(); });
  $('#redoBtn')?.addEventListener('click', () => { redoEdit(); });
  $('#shortcutsBtn')?.addEventListener('click', () => { showShortcuts(); });

  $$('.nav-item[data-tab]').forEach((btn) => {
    btn.addEventListener('click', () => { switchTab(btn.dataset.tab); });
  });

  $$('.theme-dot[data-studio-theme]').forEach((btn) => {
    btn.addEventListener('click', () => {
      setStudioTheme(btn.dataset.studioTheme);
      const name = STUDIO_THEMES.find((t) => t.id === btn.dataset.studioTheme)?.name;
      if (name) toast(`${name} look`, `Studio switched to the ${name} theme.`, 'info');
    });
  });

  $$('.mode-btn[data-mode]').forEach((btn) => {
    btn.addEventListener('click', () => {
      const friendly = btn.dataset.mode === 'friendly';
      if (friendly === isFriendly()) return;
      setFriendly(friendly);
      toast(friendly ? 'Friendly mode' : 'Expert mode', friendly
        ? 'Plain-language labels and only the controls most people need. Switch back to Expert for raw options.'
        : 'Showing raw TOML keys and every advanced control.', 'info');
    });
  });

  document.addEventListener('click', (e) => {
    const btn = e.target.closest('button');
    if (!btn) return;
    const action = btn.dataset.action;
    if (action === 'open-project') requestOpen();
    else if (action === 'new-project') startNewProject();
    else if (action === 'guide-tab') {
      if (!state.data || !TABS.includes(btn.dataset.tab)) return;
      switchTab(btn.dataset.tab);
    }
  });

  document.addEventListener('keydown', (e) => {
    if (isModalOpen() && e.key !== 'Escape') return;
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey;
    const key = e.key.toLowerCase();
    if (mod && key === 's') {
      e.preventDefault();
      if (state.data) saveProject();
      return;
    }
    if (mod && key === 'o') {
      e.preventDefault();
      requestOpen();
      return;
    }
    if (mod && key === 'z') {
      e.preventDefault();
      if (e.shiftKey) redoEdit(); else undoEdit();
      return;
    }
    if (mod && key === 'y') {
      e.preventDefault();
      redoEdit();
      return;
    }
    if (mod && ['1', '2', '3', '4', '5'].includes(e.key)) {
      e.preventDefault();
      if (state.data) switchTab(TABS[Number(e.key) - 1]);
      return;
    }
    if (e.key === 'F5' && state.data) {
      e.preventDefault();
      const friendly = isFriendly();
      if (state.tab === 'appearance') {
        runPreview();
      } else {
        runValidation().then(() => {
          if (state.validation.ok) toast(friendly ? 'Everything looks good' : 'Project is valid', friendly
            ? 'Your project passed every check and is ready to save or build.'
            : 'Manifest, theme and locales passed validation.', 'ok');
          else toast(friendly ? 'Some things need attention' : 'Validation failed', state.validation.lines.join('\n'), 'error');
        });
      }
    }
  });

  const tauri = window.__TAURI__;
  if (tauri?.event?.listen) {
    tauri.event.listen('xwi://close-requested', () => { requestClose(); }).catch(() => {});
  } else if (window.__TAURI_INTERNALS__?.invoke) {
    // withGlobalTauri is enabled; event.listen exists in normal builds.
  }
}

async function boot() {
  setRerender(renderTab);
  setReloadHandler((path) => openProject(path));
  applyStudioPrefs();
  bindChrome();
  try {
    const [schema, defaults, presets, savedPresets, recipes] = await Promise.all([
      invoke('studio_schema'),
      invoke('scene_defaults'),
      invoke('theme_presets').catch(() => null),
      invoke('custom_presets').catch(() => null),
      invoke('wizard_recipes').catch(() => null),
    ]);
    if (schema) state.schema = schema;
    if (defaults) state.defaults = defaults;
    if (Array.isArray(presets) && presets.length) state.presets = presets;
    if (Array.isArray(savedPresets)) state.customPresets = savedPresets;
    if (Array.isArray(recipes) && recipes.length) state.recipes = recipes;
  } catch (e) {
    toast(isFriendly() ? 'Studio backend unavailable' : 'Studio backend unavailable', String(e), 'error');
  }
  state.tab = initialTab();
  renderTab();

  let path = '';
  if (typeof window.XWI_STUDIO_DEFAULT_PROJECT === 'string') {
    path = window.XWI_STUDIO_DEFAULT_PROJECT.trim();
  }
  if (!path) {
    try { path = (await invoke('initial_project')) || ''; } catch { path = ''; }
  }
  if (path) await openProject(path);
}

boot();
