// New installer setup wizard: four plain-language steps that scaffold a valid
// xWI project with the backend `create_project` command and open it in Studio.
import { $, esc, invoke, closeModal, state, presetList, presetStyleVars, presetThumbHtml, recipeList, recipeMeta } from './lib.js';

// How many styles the "Pick a look" step shows before "Show all styles".
const FEATURED_PRESETS = 6;
const PREVIEW_SCENES = [
  { id: '1', label: 'Welcome' },
  { id: '3', label: 'Options' },
  { id: '5', label: 'Finish' },
];
const UI_STYLES = [
  { id: 'windows', title: 'Classic wizard', hint: 'Welcome, then options, then Install.' },
  { id: 'pkg', title: 'Step-by-step', hint: 'Like macOS Installer: step rail, destination page, and a Customize page for optional parts.' },
  { id: 'drag', title: 'Drag to install', hint: 'Like a macOS disk image: one window, drag the app icon onto the folder.' },
];
function previewScenes() {
  if (wiz.uiStyle === 'pkg') {
    return [
      { id: '1', label: 'Welcome' },
      { id: '3', label: 'Destination' },
      { id: '10', label: 'Customize' },
      { id: '5', label: 'Finish' },
    ];
  }
  if (wiz.uiStyle === 'drag') {
    return [
      { id: '11', label: 'Drag to install' },
      { id: '5', label: 'Finish' },
    ];
  }
  return PREVIEW_SCENES;
}
let previewTimer = 0;
let previewSeq = 0;

const STEPS = [
  { key: 'app', label: 'Name it' },
  { key: 'files', label: 'Files & place' },
  { key: 'look', label: 'Pick a look' },
  { key: 'finish', label: 'Create' },
];

const SCOPE_CARDS = [
  {
    id: 'per-user', title: 'Just me', badge: 'Recommended',
    hint: 'Installs for your Windows account with no administrator prompt.',
  },
  {
    id: 'machine', title: 'Everyone on this PC',
    hint: 'Installs for all Windows users. Windows asks for administrator approval.',
  },
];

const wiz = {
  step: 0,
  appName: '',
  version: '1.0.0',
  publisher: '',
  payloadSource: '',
  launch: '',
  scope: 'per-user',
  installDir: '',
  installDirTouched: false,
  startMenu: true,
  desktop: false,
  preset: 'neutral',
  accent: '',
  showAllPresets: false,
  recipe: 'standard',
  uiStyle: 'windows',
  // Drag-feel overrides (only used when uiStyle is 'drag'). Empty fields
  // fall back to the built-in feel; every value is validated by the writer.
  dragIconSize: '',
  dragMotion: '',
  dragArrow: 'flow',
  dragTitle: true,
  previewScene: '1',
  previewKey: '',
  previewImage: '',
  previewError: '',
  parent: '',
  folder: '',
  folderTouched: false,
  creating: false,
  error: '',
};

let onDoneCb = null;

function slugId(name) {
  let out = '';
  for (const ch of String(name || '')) {
    if (/[a-z0-9]/i.test(ch)) out += ch.toLowerCase();
    else if (out && !out.endsWith('-')) out += '-';
  }
  out = out.replace(/^-+|-+$/g, '');
  return `com.example.${out || 'app'}`;
}

function dirSegment(name) {
  const cleaned = String(name || '')
    .replace(/[\u0000-\u001f\u007f:*?"<>|{}/\\]/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/[. ]+$/g, '');
  if (!cleaned || cleaned === '.' || cleaned === '..') return 'App';
  return Array.from(cleaned).slice(0, 64).join('').replace(/[. ]+$/g, '') || 'App';
}

function defaultInstallDir(scope, name) {
  const leaf = dirSegment(name);
  return scope === 'machine'
    ? '${PROGRAMFILES}\\' + leaf
    : '${LOCALAPPDATA}\\Programs\\' + leaf;
}

function displayInstallDir() {
  return wiz.installDir || defaultInstallDir(wiz.scope, wiz.appName);
}

function defaultFolder(name) {
  return dirSegment(name);
}

function stepLabel(index) {
  return STEPS[index]?.label || '';
}

function dragFeelError() {
  if (wiz.uiStyle !== 'drag') return '';
  const iconRaw = String(wiz.dragIconSize).trim();
  if (iconRaw !== '') {
    const n = Number(iconRaw);
    if (!Number.isInteger(n) || !(n === 0 || (n >= 48 && n <= 320))) {
      return 'Icon size must be blank (follow logo size), 0, or 48–320 DIP.';
    }
  }
  const motionRaw = String(wiz.dragMotion).trim();
  if (motionRaw !== '') {
    const n = Number(motionRaw);
    if (!Number.isFinite(n) || n < 0 || n > 3) return 'Motion amount must be between 0 and 3.';
  }
  return '';
}

export function canStartStep() {
  if (dragFeelError()) return false;
  if (wiz.step === 0) return wiz.appName.trim().length > 0;
  if (wiz.step === 1) return displayInstallDir().trim().length > 0;
  if (wiz.step === 2) return presetList().some((p) => p.id === wiz.preset);
  return wiz.parent.trim().length > 0 && wiz.folder.trim().length > 0;
}

function presetCard(id) {
  return presetList().find((p) => p.id === id) || presetList()[0];
}

function applyRecipe(id) {
  const recipe = recipeList().find((r) => r.id === id) || recipeList()[0];
  wiz.recipe = recipe.id;
  wiz.scope = recipe.scope;
  wiz.preset = recipe.preset;
  wiz.startMenu = !!recipe.startMenuShortcut;
  wiz.desktop = !!recipe.desktopShortcut;
  if (!wiz.installDirTouched) wiz.installDir = defaultInstallDir(wiz.scope, wiz.appName);
  wiz.accent = '';
  render();
}

function dragOverrides() {
  if (wiz.uiStyle !== 'drag') return null;
  const out = {};
  const icon = Number(wiz.dragIconSize);
  if (String(wiz.dragIconSize).trim() !== '' && Number.isFinite(icon)) out.icon_size = Math.round(icon);
  const motion = Number(wiz.dragMotion);
  if (String(wiz.dragMotion).trim() !== '' && Number.isFinite(motion)) out.motion_amount = motion;
  if (wiz.dragArrow && wiz.dragArrow !== 'flow') out.arrow_style = wiz.dragArrow;
  if (wiz.dragTitle === false) out.show_title = false;
  return Object.keys(out).length ? out : null;
}

function dragControlsHtml() {
  if (wiz.uiStyle !== 'drag') return '';
  return `<div class="wf wiz-drag-controls">
    <span class="wf-label">Drag feel</span>
    <div class="wiz-drag-grid">
      <label class="wf"><span>Icon size (DIP, blank = follow logo)</span>
        <input type="text" inputmode="numeric" data-wiz-drag="icon" value="${esc(wiz.dragIconSize)}" placeholder="128" autocomplete="off">
      </label>
      <label class="wf"><span>Motion amount (0 calm – 3 lively)</span>
        <input type="text" inputmode="decimal" data-wiz-drag="motion" value="${esc(wiz.dragMotion)}" placeholder="1" autocomplete="off">
      </label>
      <label class="wf"><span>Arrow</span>
        <select data-wiz-drag="arrow">
          ${['flow', 'curved', 'straight', 'none'].map((a) => `<option value="${a}" ${wiz.dragArrow === a ? 'selected' : ''}>${a}</option>`).join('')}
        </select>
      </label>
      <label class="toggle"><input type="checkbox" data-wiz-drag="title" ${wiz.dragTitle ? 'checked' : ''}> <span>Show the big title</span></label>
    </div>
    <span class="hint-line">Fine-tune follow stiffness, magnet pull, pulse and tilt later in Appearance &rarr; Drag feel.</span>
    ${dragFeelError() ? `<div class="wizard-error" role="alert">${esc(dragFeelError())}</div>` : ''}
  </div>`;
}

function wizardRequest() {
  return {
    parent: wiz.parent.trim(),
    folder: (wiz.folder.trim() || defaultFolder(wiz.appName)),
    appName: wiz.appName.trim(),
    appId: '',
    version: wiz.version.trim() || '1.0.0',
    publisher: wiz.publisher.trim(),
    scope: wiz.scope,
    installDir: displayInstallDir().trim(),
    payloadSource: wiz.payloadSource.trim(),
    launch: wiz.launch.trim(),
    preset: wiz.preset,
    accent: wiz.accent || '',
    recipe: wiz.recipe || 'standard',
    startMenuShortcut: !!wiz.startMenu,
    desktopShortcut: !!wiz.desktop,
    ui_style: wiz.uiStyle || 'windows',
    drag: dragOverrides(),
  };
}

function draftPreviewKey() {
  return JSON.stringify([
    wiz.previewScene,
    wiz.appName.trim(),
    wiz.version.trim(),
    wiz.publisher.trim(),
    wiz.scope,
    displayInstallDir().trim(),
    wiz.payloadSource.trim(),
    wiz.launch.trim(),
    wiz.preset,
    wiz.accent,
    wiz.uiStyle,
    wiz.dragIconSize,
    wiz.dragMotion,
    wiz.dragArrow,
    !!wiz.dragTitle,
    !!wiz.startMenu,
    !!wiz.desktop,
  ]);
}

function previewBoxHtml() {
  const key = draftPreviewKey();
  if (wiz.previewKey === key && wiz.previewImage) {
    const scenes = previewScenes();
    const scene = scenes.find((s) => s.id === wiz.previewScene) || scenes[0];
    return `<img class="wiz-live-img" alt="Real installer preview: ${esc(scene.label)} screen" src="data:image/png;base64,${wiz.previewImage}">`;
  }
  if (wiz.previewKey === key && wiz.previewError) {
    return `<div class="preview-error" role="alert">${esc(wiz.previewError)}</div>`;
  }
  return `<div class="wiz-live-loading"><div class="spinner" aria-hidden="true"></div><span>Rendering real installer preview...</span></div>`;
}

function updateWizardPreviewDom() {
  const box = document.querySelector('#wizLiveBox');
  if (box) box.innerHTML = previewBoxHtml();
}

function scheduleWizardPreview(delay = 180) {
  clearTimeout(previewTimer);
  const seq = ++previewSeq;
  const key = draftPreviewKey();
  wiz.previewKey = key;
  wiz.previewImage = '';
  wiz.previewError = '';
  updateWizardPreviewDom();
  if (!wiz.appName.trim() || wiz.creating) return;
  previewTimer = setTimeout(async () => {
    if (!document.querySelector('#wizLiveBox')) return;
    try {
      const image = await invoke('preview_wizard', {
        request: wizardRequest(),
        screen: Number(wiz.previewScene),
        dpi: 96,
      });
      if (seq !== previewSeq || key !== draftPreviewKey()) return;
      wiz.previewImage = image;
      wiz.previewError = '';
    } catch (e) {
      if (seq !== previewSeq) return;
      wiz.previewImage = '';
      wiz.previewError = String(e || 'Preview failed');
    }
    updateWizardPreviewDom();
  }, delay);
}

function footerHtml() {
  const last = wiz.step === STEPS.length - 1;
  const ready = canStartStep() && !wiz.creating;
  const next = last
    ? `<button type="button" class="btn primary" data-wiz-create ${ready ? '' : 'disabled'}>${wiz.creating ? 'Creating your project.' : 'Create my installer'}</button>`
    : `<button type="button" class="btn primary" data-wiz-next ${ready ? '' : 'disabled'}>Next: ${esc(stepLabel(wiz.step + 1))} &rarr;</button>`;
  return `<div class="wizard-foot">
    <div class="wizard-foot-left">
      ${wiz.step > 0
        ? `<button type="button" class="btn" data-wiz-back ${wiz.creating ? 'disabled' : ''}>&larr; Back</button>`
        : '<button type="button" class="btn ghost" data-wiz-close>Cancel</button>'}
    </div>
    <div class="wizard-foot-right">
      <span class="wizard-count">Step ${wiz.step + 1} of ${STEPS.length}</span>
      ${wiz.step > 0 ? `<button type="button" class="btn ghost" data-wiz-close ${wiz.creating ? 'disabled' : ''}>Cancel</button>` : ''}
      ${next}
    </div>
  </div>`;
}

function appPane() {
  const name = wiz.appName.trim() || 'Your app';
  return `<div class="wizard-pane" data-pane="app">
    <div class="accent-rule"></div>
    <h2 id="wizardTitle">What are you installing?</h2>
    <p class="wizard-lead">Start with the name people will see in Windows and in your installer. You can change every detail later.</p>
    <div class="wizard-fields">
      <div class="wf">
        <label for="wiz-app-name">App name</label>
        <input id="wiz-app-name" data-wf="appName" data-autofocus type="text" value="${esc(wiz.appName)}" placeholder="Acme Studio" maxlength="64" autocomplete="off" spellcheck="false">
        <span class="hint-line">For example <em>Acme Studio</em> or <em>My Budget Planner</em>.</span>
      </div>
      <div class="wizard-row">
        <div class="wf">
          <label for="wiz-version">Version</label>
          <input id="wiz-version" data-wf="version" type="text" value="${esc(wiz.version)}" placeholder="1.0.0" maxlength="24" autocomplete="off" spellcheck="false">
          <span class="hint-line">Numbers with dots, like 1.0.0.</span>
        </div>
        <div class="wf">
          <label for="wiz-publisher">Publisher <span class="optional">optional</span></label>
          <input id="wiz-publisher" data-wf="publisher" type="text" value="${esc(wiz.publisher)}" placeholder="Your name or company" maxlength="128" autocomplete="off">
          <span class="hint-line">Shown on the welcome screen.</span>
        </div>
      </div>
      <div class="wf">
        <span class="wf-label" id="wizRecipeLabel">What kind of app is it?</span>
        <div class="wiz-recipes" role="group" aria-labelledby="wizRecipeLabel">
          ${recipeList().map((r) => `<button type="button" class="choice-card recipe-card ${wiz.recipe === r.id ? 'active' : ''}" data-wiz-recipe="${esc(r.id)}" aria-pressed="${wiz.recipe === r.id ? 'true' : 'false'}">
            <span class="choice-top"><strong>${esc(r.title)}</strong></span>
            <span class="choice-hint">${esc(r.hint)}</span>
          </button>`).join('')}
        </div>
        <span class="hint-line">A recipe prefills the install scope, shortcuts and style. Every part stays editable.</span>
      </div>
    </div>
    <div class="wiz-preview" id="wizLivePreview" aria-live="polite">
      <div class="wiz-preview-mark" aria-hidden="true">${esc((name[0] || 'A').toUpperCase())}</div>
      <div class="wiz-preview-text">
        <div class="wiz-preview-name" id="wizLiveName">${esc(name)}</div>
        <div class="wiz-preview-sub" id="wizLiveSub">Version ${esc(wiz.version.trim() || '1.0.0')}${wiz.publisher.trim() ? ` &middot; ${esc(wiz.publisher.trim())}` : ''}</div>
      </div>
      <span class="tag accent">Your installer</span>
    </div>
  </div>`;
}

function filesPane() {
  const dir = displayInstallDir();
  const sourceLabel = wiz.payloadSource
    ? `<span class="mono break">${esc(wiz.payloadSource)}</span>`
    : '<span class="faint">No folder chosen yet &mdash; you can add files later.</span>';
  return `<div class="wizard-pane" data-pane="files">
    <div class="accent-rule"></div>
    <h2 id="wizardTitle">Where are your app's files?</h2>
    <p class="wizard-lead">Pick the folder with the files you want to install. We copy them into the new project; your original folder is never moved or changed.</p>
    <div class="wizard-fields">
      <div class="wf">
        <label for="wiz-payload">App files folder <span class="optional">optional</span></label>
        <div class="row">
          <input id="wiz-payload" data-wf="payloadSource" type="text" value="${esc(wiz.payloadSource)}" placeholder="Choose or paste the folder that holds your built app" autocomplete="off" spellcheck="false">
          <button type="button" class="btn" data-wiz-payload-pick>Choose folder.</button>
          ${wiz.payloadSource ? '<button type="button" class="btn ghost" data-wiz-payload-clear>Clear</button>' : ''}
        </div>
        <span class="hint-line" id="wizPayloadHint">${wiz.payloadSource
          ? `Files will be copied from ${esc(wiz.payloadSource)} into a new <span class="mono">payload</span> folder. Your original folder is never changed.`
          : 'Nothing to copy yet? That is fine &mdash; the project gets an empty payload folder.'}</span>
      </div>
      <div class="wf">
        <label for="wiz-launch">Open after install <span class="optional">optional</span></label>
        <input id="wiz-launch" data-wf="launch" type="text" class="mono" value="${esc(wiz.launch)}" placeholder="Auto-detect from my folder" autocomplete="off" spellcheck="false">
        <span class="hint-line">The app file to start when setup finishes, such as <span class="mono">AcmeStudio.exe</span>. Leave empty and we will pick the only <span class="mono">.exe</span> in your folder automatically.</span>
      </div>
      <div class="wf">
        <span class="wf-label" id="wizScopeLabel">Who can install it?</span>
        <div class="wiz-choices" role="group" aria-labelledby="wizScopeLabel">
          ${SCOPE_CARDS.map((s) => `<button type="button" class="choice-card ${wiz.scope === s.id ? 'active' : ''}" data-wiz-scope="${s.id}" aria-pressed="${wiz.scope === s.id ? 'true' : 'false'}">
            <span class="choice-top"><strong>${esc(s.title)}</strong>${s.badge && s.id === 'per-user' ? `<span class="tag accent">${esc(s.badge)}</span>` : ''}</span>
            <span class="choice-hint">${esc(s.hint)}</span>
          </button>`).join('')}
        </div>
      </div>
      <div class="wf">
        <label for="wiz-install-dir">Install folder</label>
        <input id="wiz-install-dir" data-wf="installDir" type="text" class="mono" value="${esc(dir)}" autocomplete="off" spellcheck="false">
        <span class="hint-line">Where the app lands on someone's PC. Keep the <span class="mono">\${LOCALAPPDATA}</span> or <span class="mono">\${PROGRAMFILES}</span> token at the start.</span>
      </div>
      <div class="wf">
        <span class="wf-label">Shortcuts</span>
        <div class="wiz-shortcut-row">
          <label class="toggle"><input type="checkbox" data-wf-check="startMenu" ${wiz.startMenu ? 'checked' : ''}> <span>Start menu shortcut</span></label>
          <label class="toggle"><input type="checkbox" data-wf-check="desktop" ${wiz.desktop ? 'checked' : ''}> <span>Desktop shortcut</span></label>
        </div>
        <span class="hint-line">Shortcuts open the app file above. They are skipped if there is no app to open.</span>
      </div>
    </div>
  </div>`;
}

function lookPane() {
  const all = presetList();
  const active = presetCard(wiz.preset);
  const visible = wiz.showAllPresets ? all : all.slice(0, FEATURED_PRESETS);
  // Keep the chosen style visible if it came from the full gallery.
  if (!visible.some((p) => p.id === active.id)) visible.splice(FEATURED_PRESETS - 1, 1, active);
  return `<div class="wizard-pane" data-pane="look">
    <div class="accent-rule"></div>
    <h2 id="wizardTitle">Pick a look</h2>
    <p class="wizard-lead">Every tile is a real style the installer can wear. Pick one and watch the actual installer redraw beside it &mdash; you can fine-tune everything later.</p>
    <div class="wiz-look-grid">
      <div class="wiz-look-gallery">
        <div class="wiz-presets" role="group" aria-label="Installer style">
          ${visible.map((p) => `<button type="button" class="wiz-preset ${wiz.preset === p.id ? 'active' : ''}" data-wiz-preset="${esc(p.id)}" aria-pressed="${wiz.preset === p.id ? 'true' : 'false'}" style="${presetStyleVars(p)}" title="${esc(p.hint)}">
            ${presetThumbHtml()}
            <span class="wiz-preset-text">
              <span class="wiz-preset-title">${esc(p.title)} <span class="wiz-preset-mode">${p.brightness === 'dark' ? 'Dark' : 'Light'}</span></span>
              <span class="wiz-preset-hint">${esc(p.hint)}</span>
            </span>
            ${wiz.preset === p.id ? '<span class="wiz-preset-check" aria-hidden="true">&#10003;</span>' : ''}
          </button>`).join('')}
        </div>
        ${all.length > FEATURED_PRESETS ? `<div class="wiz-more-row">
          <button type="button" class="btn ghost" data-wiz-more-presets aria-expanded="${wiz.showAllPresets}">${wiz.showAllPresets ? 'Show fewer styles' : `Show all ${all.length} styles`}</button>
          <span class="hint-line">${wiz.showAllPresets ? 'Showing every built-in style.' : `${FEATURED_PRESETS} favorites shown &mdash; the rest are one click away.`}</span>
        </div>` : ''}
      </div>
      <div class="wf">
        <span class="wf-label" id="wizUiStyleLabel">How does installation feel?</span>
        <div class="wiz-recipes" role="group" aria-labelledby="wizUiStyleLabel">
          ${UI_STYLES.map((s) => `<button type="button" class="choice-card recipe-card ${wiz.uiStyle === s.id ? 'active' : ''}" data-wiz-uistyle="${esc(s.id)}" aria-pressed="${wiz.uiStyle === s.id ? 'true' : 'false'}">
            <span class="choice-top"><strong>${esc(s.title)}</strong></span>
            <span class="choice-hint">${esc(s.hint)}</span>
          </button>`).join('')}
        </div>
        ${dragControlsHtml()}
      </div>
      <div class="wiz-look-preview">
        <div class="wiz-live-head">
          <strong>Live preview</strong>
          <span class="tag accent">Real installer</span>
        </div>
        <div class="wiz-live-box" id="wizLiveBox">${previewBoxHtml()}</div>
        <div class="seg wiz-scene-seg" role="group" aria-label="Preview screen">
          ${previewScenes().map((s) => `<button type="button" class="${wiz.previewScene === s.id ? 'active' : ''}" data-wiz-preview-scene="${s.id}" aria-pressed="${wiz.previewScene === s.id ? 'true' : 'false'}">${esc(s.label)}</button>`).join('')}
        </div>
        <span class="hint-line">Rendered by the real xWI installer with your app name, style and accent. Nothing is saved yet.</span>
      </div>
    </div>
    <div class="wiz-accent-row">
      <label for="wiz-accent">Accent color</label>
      <input id="wiz-accent" type="color" value="${esc(wiz.accent || '#0078D4')}" aria-label="Accent color">
      <button type="button" class="btn tiny" data-wiz-accent-clear ${wiz.accent ? '' : 'disabled'}>Use style default</button>
      <span class="hint-line" id="wizAccentNote">${wiz.accent ? `Using <span class="mono">${esc(wiz.accent)}</span>.` : `Following the <strong>${esc(active.title)}</strong> style.`}</span>
    </div>
    <div class="wiz-style-note"><strong>${esc(active.title)}:</strong> ${esc(active.hint)} <span class="faint">Tip: not sure? <em>Clean &amp; light</em> is always a safe pick &mdash; you can switch styles in one click later.</span></div>
  </div>`;
}

function summaryRows() {
  const p = presetCard(wiz.preset);
  const scope = wiz.scope === 'machine' ? 'Everyone on this PC (admin approval)' : 'Just me (no admin prompt)';
  const files = wiz.payloadSource
    ? `Copy files from <span class="mono break">${esc(wiz.payloadSource)}</span>`
    : 'Start with an empty payload folder';
  const launch = wiz.launch.trim()
    ? `Open <span class="mono">${esc(wiz.launch.trim())}</span> after install`
    : 'Auto-detect the app file to open';
  const shortcuts = [wiz.startMenu ? 'Start menu' : '', wiz.desktop ? 'Desktop' : ''].filter(Boolean);
  const shortcutText = shortcuts.length ? shortcuts.join(' + ') : 'None';
  return [
    ['App', `<strong>${esc(wiz.appName.trim() || 'Untitled')}</strong> <span class="faint">v${esc(wiz.version.trim() || '1.0.0')}</span>${wiz.publisher.trim() ? ` &middot; ${esc(wiz.publisher.trim())}` : ''}`],
    ['Recipe', `${esc(recipeMeta(wiz.recipe).title)} <span class="faint">${esc(recipeMeta(wiz.recipe).hint)}</span>`],
    ['Files', `${files}<br>${launch}`],
    ['Install', `${esc(scope)}<br><span class="mono break">${esc(displayInstallDir())}</span><br>Shortcuts: ${esc(shortcutText)}`],
    ['Look', `${esc(p.title)}${wiz.accent ? ` with accent <span class="mono">${esc(wiz.accent)}</span>` : ' with its own accent'}`],
    ['Installation style', wiz.uiStyle === 'drag' ? `Drag to install${wiz.dragIconSize.trim() ? `, icon ${esc(wiz.dragIconSize.trim())} DIP` : ''}${wiz.dragArrow !== 'flow' ? `, ${esc(wiz.dragArrow)} arrow` : ''}${wiz.dragTitle === false ? ', no title' : ''}` : wiz.uiStyle === 'pkg' ? 'Step-by-step (pkg)' : 'Classic wizard'],
  ];
}

function finishPane() {
  const rows = summaryRows();
  return `<div class="wizard-pane" data-pane="finish">
    <div class="accent-rule"></div>
    <h2 id="wizardTitle">Where should we save it?</h2>
    <p class="wizard-lead">Almost there. Pick a home for the new project and we will create it, copy your files and open it in Studio.</p>
    <div class="wizard-fields">
      <div class="wf">
        <label for="wiz-parent">Save in</label>
        <div class="row">
          <input id="wiz-parent" data-wf="parent" type="text" value="${esc(wiz.parent)}" placeholder="Choose a folder, for example Documents" autocomplete="off" spellcheck="false" data-autofocus>
          <button type="button" class="btn" data-wiz-parent-pick>Choose folder.</button>
        </div>
        <span class="hint-line">A brand-new folder will be created inside this location.</span>
      </div>
      <div class="wf">
        <label for="wiz-folder">Project folder name</label>
        <input id="wiz-folder" data-wf="folder" type="text" value="${esc(wiz.folder)}" placeholder="My App" maxlength="80" autocomplete="off" spellcheck="false">
        <span class="hint-line" id="wizPathPreview">${wiz.parent.trim() ? `Will create <span class="mono break">${esc(wiz.parent.trim().replace(/[\\/]+$/, ''))}\\${esc(wiz.folder.trim() || defaultFolder(wiz.appName))}</span>` : 'Studio never overwrites an existing folder.'}</span>
      </div>
    </div>
    <div class="wiz-summary" aria-label="Project summary">
      <div class="wiz-summary-title">Here is what we will create</div>
      ${rows.map(([k, v]) => `<div class="wiz-summary-row"><span class="wiz-summary-key">${esc(k)}</span><span class="wiz-summary-val">${v}</span></div>`).join('')}
    </div>
    ${wiz.error ? `<div class="wizard-error" role="alert">${esc(wiz.error)}</div>` : ''}
  </div>`;
}

function paneHtml() {
  if (wiz.step === 0) return appPane();
  if (wiz.step === 1) return filesPane();
  if (wiz.step === 2) return lookPane();
  return finishPane();
}

function render() {
  const root = $('#modal-root');
  if (!root) return;
  root.innerHTML = `<div class="modal-backdrop" data-modal-backdrop>
    <div class="modal wizard" role="dialog" aria-modal="true" aria-labelledby="wizardTitle">
      <div class="wizard-top">
        <div class="wizard-brand"><span class="mark small" aria-hidden="true">X</span><span>New installer setup</span></div>
        <button type="button" class="wizard-close" data-wiz-close aria-label="Close setup" ${wiz.creating ? 'disabled' : ''}>&times;</button>
      </div>
      <ol class="wizard-steps" aria-label="Setup steps">
        ${STEPS.map((s, i) => `<li class="${i === wiz.step ? 'active' : ''} ${i < wiz.step ? 'done' : ''}" ${i === wiz.step ? 'aria-current="step"' : ''}>
          <span class="ws-dot" aria-hidden="true">${i < wiz.step ? '&#10003;' : i + 1}</span>
          <span class="ws-label">${esc(s.label)}</span>
        </li>`).join('')}
      </ol>
      <div class="wizard-body">${paneHtml()}</div>
      ${footerHtml()}
    </div>
  </div>`;
  root._cancel = closeWizard;
  bind();
  const body = root.querySelector('.wizard-body');
  if (body) body.scrollTop = 0;
  if (wiz.step === 2 && !wiz.creating) {
    const key = draftPreviewKey();
    if (wiz.previewKey !== key || (!wiz.previewImage && !wiz.previewError)) scheduleWizardPreview();
  }
  const focusEl = root.querySelector('[data-autofocus]');
  if (focusEl && !wiz.creating) {
    focusEl.focus({ preventScroll: true });
    if (focusEl.select && focusEl.type === 'text') focusEl.select();
  }
}

function closeWizard() {
  if (wiz.creating) return;
  clearTimeout(previewTimer);
  previewSeq += 1;
  onDoneCb = null;
  closeModal();
}

function refreshFooter() {
  const foot = $('#modal-root .wizard-foot');
  if (!foot) return;
  foot.outerHTML = footerHtml();
  bindFooter();
}

function refreshLivePreview() {
  const nameEl = $('#wizLiveName');
  const subEl = $('#wizLiveSub');
  if (nameEl) nameEl.textContent = wiz.appName.trim() || 'Your app';
  if (subEl) {
    subEl.innerHTML = `Version ${esc(wiz.version.trim() || '1.0.0')}${wiz.publisher.trim() ? ` &middot; ${esc(wiz.publisher.trim())}` : ''}`;
  }
  const payloadHint = $('#wizPayloadHint');
  if (payloadHint) {
    const src = wiz.payloadSource.trim();
    payloadHint.innerHTML = src
      ? `Files will be copied from ${esc(src)} into a new <span class="mono">payload</span> folder. Your original folder is never changed.`
      : 'Nothing to copy yet? That is fine &mdash; the project gets an empty payload folder.';
  }
  const pathEl = $('#wizPathPreview');
  if (pathEl) {
    const base = wiz.parent.trim().replace(/[\\/]+$/, '');
    const leaf = wiz.folder.trim() || defaultFolder(wiz.appName);
    pathEl.innerHTML = base
      ? `Will create <span class="mono break">${esc(base)}\\${esc(leaf)}</span>`
      : 'Studio never overwrites an existing folder.';
  }
}

function syncDefaultDirs() {
  if (!wiz.installDirTouched) wiz.installDir = defaultInstallDir(wiz.scope, wiz.appName);
  if (!wiz.folderTouched) wiz.folder = wiz.appName.trim() ? defaultFolder(wiz.appName) : '';
}

function bindFooter() {
  const root = $('#modal-root');
  if (!root) return;
  root.querySelector('[data-wiz-next]')?.addEventListener('click', () => {
    if (!canStartStep()) return;
    syncDefaultDirs();
    wiz.step = Math.min(STEPS.length - 1, wiz.step + 1);
    wiz.error = '';
    render();
  });
  root.querySelector('[data-wiz-back]')?.addEventListener('click', () => {
    if (wiz.creating) return;
    wiz.step = Math.max(0, wiz.step - 1);
    wiz.error = '';
    render();
  });
  root.querySelector('[data-wiz-create]')?.addEventListener('click', () => { submit(); });
}

function bind() {
  const root = $('#modal-root');
  if (!root) return;
  const backdrop = root.querySelector('[data-modal-backdrop]');
  if (backdrop) {
    backdrop.addEventListener('mousedown', (e) => {
      if (e.target === e.currentTarget) closeWizard();
    });
  }
  root.querySelectorAll('[data-wiz-close]').forEach((b) => b.addEventListener('click', closeWizard));
  bindFooter();

  root.querySelectorAll('[data-wf]').forEach((el) => {
    el.addEventListener('input', () => {
      const key = el.dataset.wf;
      if (key === 'folder') {
        wiz.folder = el.value;
        wiz.folderTouched = true;
      } else if (key === 'installDir') {
        wiz.installDir = el.value;
        wiz.installDirTouched = el.value.trim() !== defaultInstallDir(wiz.scope, wiz.appName);
      } else {
        wiz[key] = el.value;
        if (key === 'appName') {
          syncDefaultDirs();
          const dirInput = root.querySelector('#wiz-install-dir');
          if (dirInput && !wiz.installDirTouched) dirInput.value = wiz.installDir;
          const folderInput = root.querySelector('#wiz-folder');
          if (folderInput && !wiz.folderTouched) folderInput.placeholder = defaultFolder(wiz.appName);
        }
      }
      refreshLivePreview();
      refreshFooter();
    });
  });
  root.querySelectorAll('[data-wf-check]').forEach((el) => {
    el.addEventListener('change', () => {
      if (el.dataset.wfCheck === 'startMenu') wiz.startMenu = el.checked;
      else if (el.dataset.wfCheck === 'desktop') wiz.desktop = el.checked;
    });
  });
  root.querySelectorAll('[data-wiz-scope]').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (wiz.scope === btn.dataset.wizScope) return;
      wiz.scope = btn.dataset.wizScope;
      if (!wiz.installDirTouched) wiz.installDir = defaultInstallDir(wiz.scope, wiz.appName);
      render();
    });
  });
  root.querySelectorAll('[data-wiz-recipe]').forEach((btn) => {
    btn.addEventListener('click', () => applyRecipe(btn.dataset.wizRecipe));
  });
  root.querySelectorAll('[data-wiz-drag]').forEach((el) => {
    const key = el.dataset.wizDrag;
    const apply = () => {
      if (key === 'icon') wiz.dragIconSize = el.value;
      else if (key === 'motion') wiz.dragMotion = el.value;
      else if (key === 'arrow') wiz.dragArrow = el.value;
      else if (key === 'title') wiz.dragTitle = el.checked;
      refreshLivePreview();
      // Drag-feel controls change the real stub preview (draftPreviewKey
      // includes them); without this the image stays stale until a preset or
      // style click happens to call render().
      scheduleWizardPreview();
    };
    el.addEventListener('input', apply);
    el.addEventListener('change', apply);
  });
  root.querySelectorAll('[data-wiz-uistyle]').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (wiz.uiStyle === btn.dataset.wizUistyle) return;
      wiz.uiStyle = btn.dataset.wizUistyle;
      const scenes = previewScenes();
      if (!scenes.some((s) => s.id === wiz.previewScene)) wiz.previewScene = scenes[0].id;
      render();
    });
  });
  root.querySelectorAll('[data-wiz-preset]').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (wiz.preset === btn.dataset.wizPreset) return;
      wiz.preset = btn.dataset.wizPreset;
      render();
    });
  });
  root.querySelectorAll('[data-wiz-preview-scene]').forEach((btn) => {
    btn.addEventListener('click', () => {
      if (wiz.previewScene === btn.dataset.wizPreviewScene) return;
      wiz.previewScene = btn.dataset.wizPreviewScene;
      root.querySelectorAll('[data-wiz-preview-scene]').forEach((b) => {
        const active = b.dataset.wizPreviewScene === wiz.previewScene;
        b.classList.toggle('active', active);
        b.setAttribute('aria-pressed', active ? 'true' : 'false');
      });
      scheduleWizardPreview(80);
    });
  });
  root.querySelector('[data-wiz-more-presets]')?.addEventListener('click', () => {
    wiz.showAllPresets = !wiz.showAllPresets;
    render();
    root.querySelector(wiz.showAllPresets ? '[data-wiz-more-presets]' : '.wiz-preset.active')?.focus({ preventScroll: true });
  });
  const accent = root.querySelector('#wiz-accent');
  if (accent) {
    accent.addEventListener('input', () => {
      const value = String(accent.value || '').toLowerCase();
      if (wiz.accent !== value) {
        wiz.accent = value;
        const note = root.querySelector('#wizAccentNote');
        if (note) note.innerHTML = `Using <span class="mono">${esc(wiz.accent)}</span>.`;
        const clear = root.querySelector('[data-wiz-accent-clear]');
        if (clear) clear.disabled = false;
        scheduleWizardPreview(320);
      }
    });
  }
  root.querySelector('[data-wiz-accent-clear]')?.addEventListener('click', () => {
    wiz.accent = '';
    render();
  });
  root.querySelector('[data-wiz-payload-pick]')?.addEventListener('click', async () => {
    try {
      const picked = await invoke('pick_folder', {
        title: 'Choose your app files folder',
        start: wiz.payloadSource || null,
      });
      if (!picked) return;
      wiz.payloadSource = picked;
      wiz.error = '';
      render();
    } catch (e) {
      wiz.error = String(e);
      render();
    }
  });
  root.querySelector('[data-wiz-payload-clear]')?.addEventListener('click', () => {
    wiz.payloadSource = '';
    render();
  });
  root.querySelector('[data-wiz-parent-pick]')?.addEventListener('click', async () => {
    try {
      const picked = await invoke('pick_folder', {
        title: 'Where should the new project folder live?',
        start: wiz.parent || null,
      });
      if (!picked) return;
      wiz.parent = picked;
      wiz.error = '';
      render();
    } catch (e) {
      wiz.error = String(e);
      render();
    }
  });
}

async function submit() {
  if (!canStartStep() || wiz.creating) return;
  wiz.creating = true;
  wiz.error = '';
  render();
  const request = wizardRequest();
  try {
    const created = await invoke('create_project', { request });
    wiz.creating = false;
    const cb = onDoneCb;
    onDoneCb = null;
    closeModal();
    if (cb) await cb(created);
  } catch (e) {
    wiz.creating = false;
    wiz.error = String(e);
    render();
    const err = document.querySelector('.wizard-error');
    if (err) err.scrollIntoView({ block: 'nearest' });
  }
}

export function openSetupWizard(onDone) {
  clearTimeout(previewTimer);
  previewSeq += 1;
  onDoneCb = typeof onDone === 'function' ? onDone : null;
  Object.assign(wiz, {
    step: 0,
    appName: '',
    version: '1.0.0',
    publisher: '',
    payloadSource: '',
    launch: '',
    scope: 'per-user',
    installDir: '',
    installDirTouched: false,
    startMenu: true,
    desktop: false,
    preset: 'neutral',
    accent: '',
    showAllPresets: false,
    recipe: 'standard',
    uiStyle: 'windows',
    dragIconSize: '',
    dragMotion: '',
    dragArrow: 'flow',
    dragTitle: true,
    previewScene: '1',
    previewKey: '',
    previewImage: '',
    previewError: '',
    parent: '',
    folder: '',
    folderTouched: false,
    creating: false,
    error: '',
  });
  render();
  // Backstop if the wizard opens before the boot-time gallery fetch resolved.
  if (!state.presets?.length || !state.recipes?.length) {
    Promise.all([
      state.presets?.length ? Promise.resolve(null) : invoke('theme_presets').catch(() => null),
      state.recipes?.length ? Promise.resolve(null) : invoke('wizard_recipes').catch(() => null),
    ]).then(([presets, recipes]) => {
      if (Array.isArray(presets) && presets.length) state.presets = presets;
      if (Array.isArray(recipes) && recipes.length) state.recipes = recipes;
      if (document.querySelector('#modal-root .wizard')) render();
    }).catch(() => {});
  }
  // Prefill the save location with Documents so most people can just type a
  // folder name and press Create.
  invoke('default_parent_dir')
    .then((dir) => {
      if (!dir || wiz.parent) return;
      wiz.parent = dir;
      const input = document.querySelector('#wiz-parent');
      if (input) input.value = dir;
      refreshLivePreview();
      refreshFooter();
    })
    .catch(() => {});
}
