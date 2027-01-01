// Scenes tab: override built-in scenes (layout + ordered element list).
import {
  state, esc, clone, markEdited, requestRerender, runValidation, toast,
  SCENE_NAMES, SCENE_LAYOUTS, ELEMENT_KINDS, ACTIONS, STYLES, activeSceneIds, activeSceneName,
  openModal, isFriendly, defaultLocaleId,
} from './lib.js';

const BIND_OPTIONS = ['progress', 'stage', 'percent', 'failure', 'install_dir', 'license'];
const KIND_LABELS = {
  text: 'Text', button: 'Button', checkbox: 'Checkbox', progress: 'Progress bar',
  image: 'Image', link: 'Link', card: 'Card', spacer: 'Spacer',
};
const ACTION_LABELS = {
  next: 'Next step', back: 'Go back', install: 'Start installing', cancel: 'Cancel setup',
  close: 'Close setup', retry: 'Try again', browse: 'Choose folder',
};
const BIND_LABELS = {
  none: 'None', progress: 'Live progress', stage: 'Current stage name', percent: 'Percent complete',
  failure: 'Error message', install_dir: 'Install folder path', license: 'License text box',
};
const STYLE_LABELS = { default: 'Normal text', eyebrow: 'Small step label', detail: 'Supporting detail' };
const LAYOUT_LABELS = {
  centered: 'Centered', 'hero-left': 'Large header on the left', split: 'Two columns', compact: 'Compact',
  rail: 'Step rail (pkg)',
};
const NAMES = { ...SCENE_NAMES, 2: 'License' };
const sceneIds = activeSceneIds;

const SCENE_DESCRIPTIONS = {
  1: 'First screen: welcomes people and explains what setup will do.',
  2: 'Shows your license agreement with an acceptance checkbox before options.',
  3: 'Lets people review the install folder and options.',
  4: 'Shows progress while files are installed.',
  5: 'Shown when installation finished successfully.',
  8: 'Shown if installation fails, with a retry option.',
  10: 'Installation Type: choose optional components to include.',
  11: 'DMG-style poster: drag the app icon onto the folder to install.',
};

const SVG_UP = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 10l4-4 4 4"/></svg>';
const SVG_DOWN = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 6l4 4 4-4"/></svg>';
const SVG_X = '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4.5 4.5l7 7M11.5 4.5l-7 7"/></svg>';
const SVG_GRIP = '<svg viewBox="0 0 10 14" aria-hidden="true"><circle cx="3" cy="3" r="1.2"/><circle cx="7" cy="3" r="1.2"/><circle cx="3" cy="7" r="1.2"/><circle cx="7" cy="7" r="1.2"/><circle cx="3" cy="11" r="1.2"/><circle cx="7" cy="11" r="1.2"/></svg>';

function scenes() {
  const m = state.data?.manifest;
  if (!m || !m.scenes || typeof m.scenes !== 'object' || Array.isArray(m.scenes)) return {};
  return m.scenes;
}

function overrideFor(id) {
  const sc = scenes()[id];
  return sc && typeof sc === 'object' && !Array.isArray(sc) ? sc : null;
}

function defaultsFor(id) {
  const d = state.defaults?.[id];
  return d && typeof d === 'object' ? clone(d) : { layout: 'split', elements: [] };
}

function currentOverride() {
  const id = state.editScene;
  const sc = overrideFor(id);
  if (!sc) return { id, sc: null };
  if (!Array.isArray(sc.elements)) sc.elements = [];
  return { id, sc };
}

async function revalidateAndRender() {
  await runValidation();
  requestRerender();
}

function defaultStrings() {
  const id = defaultLocaleId() || Object.keys(state.data?.locales || {})[0] || '';
  return state.data?.locales?.[id]?.strings || {};
}

function previewForKey(key) {
  if (!key) return '';
  const s = defaultStrings()[key];
  return typeof s === 'string' ? s.replace(/\s*\n\s*/g, ' / ').slice(0, 90) : '';
}

function elementPreview(el) {
  if (el.kind === 'progress') return el.bind && BIND_LABELS[el.bind] ? `Progress bar (${BIND_LABELS[el.bind]})` : 'Progress bar';
  if (el.kind === 'spacer') return 'Empty space';
  if (el.kind === 'image') return el.key ? `Image: ${previewForKey(el.key) || el.key}` : 'Image';
  if (el.key) return previewForKey(el.key) || el.key;
  if (el.bind && BIND_LABELS[el.bind]) return `Live value: ${BIND_LABELS[el.bind]}`;
  return 'Nothing shown';
}

function behaviorLabel(el) {
  if (el.action) return ACTION_LABELS[el.action] || el.action;
  if (el.bind && el.bind !== 'none' && BIND_LABELS[el.bind]) return BIND_LABELS[el.bind];
  if (el.kind === 'checkbox') return 'Option toggle';
  return '';
}

function selectHtml({ attrs, options, value, ariaLabel }) {
  return `<select ${attrs} aria-label="${esc(ariaLabel)}">${options.map((o) => {
    const v = typeof o === 'string' ? o : o.value;
    const label = typeof o === 'string' ? o : o.label;
    return `<option value="${esc(v)}" ${String(value ?? '') === String(v) ? 'selected' : ''}>${esc(label)}</option>`;
  }).join('')}</select>`;
}

function moveButtons(index, total) {
  return `<span class="el-actions">
    <button type="button" class="btn tiny icon-btn" data-el-move="-1" data-el-index="${index}" aria-label="Move element ${index + 1} up" title="Move up" ${index === 0 ? 'disabled' : ''}>${SVG_UP}</button>
    <button type="button" class="btn tiny icon-btn" data-el-move="1" data-el-index="${index}" aria-label="Move element ${index + 1} down" title="Move down" ${index === total - 1 ? 'disabled' : ''}>${SVG_DOWN}</button>
    <button type="button" class="btn tiny icon-btn danger" data-el-del data-el-index="${index}" aria-label="Delete element ${index + 1}" title="Delete element">${SVG_X}</button>
  </span>`;
}

function elementRow(el, index, total) {
  const kindOptions = ELEMENT_KINDS.includes(el.kind) ? ELEMENT_KINDS : [...ELEMENT_KINDS, el.kind];
  const bindValue = el.bind === 'none' ? '' : (el.bind ?? '');
  const bindOptions = [{ value: '', label: '(none)' }, ...BIND_OPTIONS];
  if (el.bind && el.bind !== 'none' && !BIND_OPTIONS.includes(el.bind)) bindOptions.push({ value: el.bind, label: el.bind });
  const actionOptions = [{ value: '', label: '(none)' }, ...ACTIONS];
  if (el.action && !ACTIONS.includes(el.action)) actionOptions.push({ value: el.action, label: el.action });
  const styleValue = el.style === 'default' ? '' : (el.style ?? '');
  const styleOptions = [{ value: '', label: '(default)' }, ...STYLES.filter((s) => s !== 'default')];
  return `<div class="scene-el" data-el-index="${index}">
    <span class="idx el-grip" draggable="false" data-el-grip="${index}" title="Drag to reorder" aria-label="Drag element ${index + 1} to reorder">${SVG_GRIP}</span>
    ${selectHtml({ attrs: `data-scene-el="kind" data-el-index="${index}"`, options: kindOptions, value: el.kind || 'text', ariaLabel: `Element ${index + 1} kind` })}
    <input type="text" class="mono" list="sceneKeyList" data-scene-el="key" data-el-index="${index}" value="${esc(el.key ?? '')}" placeholder="locale key" aria-label="Element ${index + 1} locale key" spellcheck="false" autocomplete="off">
    ${selectHtml({ attrs: `data-scene-el="bind" data-el-index="${index}"`, options: bindOptions, value: bindValue, ariaLabel: `Element ${index + 1} runtime binding` })}
    ${selectHtml({ attrs: `data-scene-el="action" data-el-index="${index}"`, options: actionOptions, value: el.action ?? '', ariaLabel: `Element ${index + 1} button action` })}
    ${selectHtml({ attrs: `data-scene-el="style" data-el-index="${index}"`, options: styleOptions, value: styleValue, ariaLabel: `Element ${index + 1} text style` })}
    ${moveButtons(index, total)}
  </div>`;
}

function friendlyElementRow(el, index, total) {
  const kindList = ELEMENT_KINDS.includes(el.kind) ? ELEMENT_KINDS : [...ELEMENT_KINDS, el.kind];
  const kindOptions = kindList.map((k) => ({ value: k, label: KIND_LABELS[k] || k }));
  const keySet = new Set([...(state.schema.required_keys || []), ...Object.keys(defaultStrings())]);
  if (el.key) keySet.add(el.key);
  const keyOptions = [{ value: '', label: 'Nothing / live value only' }];
  for (const k of keySet) {
    const preview = previewForKey(k);
    const label = preview ? `"${preview}"` : 'Not written yet';
    keyOptions.push({ value: k, label });
  }
  const actionOptions = [{ value: '', label: 'Nothing' }, ...ACTIONS.map((a) => ({ value: a, label: ACTION_LABELS[a] || a }))];
  if (el.action && !ACTIONS.includes(el.action)) actionOptions.push({ value: el.action, label: el.action });
  const bindTag = el.bind && el.bind !== 'none'
    ? `<span class="tag">Shows: ${esc(BIND_LABELS[el.bind] || el.bind)}</span>`
    : '';
  const styleTag = el.style && el.style !== 'default'
    ? `<span class="tag">${esc(STYLE_LABELS[el.style] || el.style)}</span>`
    : '';
  const clickable = el.kind === 'button' || el.kind === 'link';
  return `<div class="scene-el scene-el-friendly" data-el-index="${index}">
    <span class="idx el-grip" draggable="false" data-el-grip="${index}" title="Drag to reorder" aria-label="Drag element ${index + 1} to reorder">${SVG_GRIP}</span>
    <div class="el-friendly-main">
      <div class="el-friendly-row">
        <label class="el-mini-label">Type
          ${selectHtml({ attrs: `data-scene-el="kind" data-el-index="${index}"`, options: kindOptions, value: el.kind || 'text', ariaLabel: `Element ${index + 1} type` })}
        </label>
        <label class="el-mini-label">Text shown
          ${selectHtml({ attrs: `data-scene-el="key" data-el-index="${index}"`, options: keyOptions, value: el.key ?? '', ariaLabel: `Element ${index + 1} text` })}
        </label>
        ${clickable
          ? `<label class="el-mini-label">When clicked
              ${selectHtml({ attrs: `data-scene-el="action" data-el-index="${index}"`, options: actionOptions, value: el.action ?? '', ariaLabel: `Element ${index + 1} action` })}
            </label>`
          : '<div class="el-mini-label">When clicked <span class="el-static">Not clickable - display only</span></div>'}
      </div>
      ${(bindTag || styleTag) ? `<div class="el-extra">${bindTag}${styleTag}</div>` : ''}
    </div>
    ${moveButtons(index, total)}
  </div>`;
}

function readonlyScene(id, friendly) {
  const def = defaultsFor(id);
  const elements = Array.isArray(def.elements) ? def.elements : [];
  if (friendly) {
    return `<div class="scene-builtin">
      <div class="scene-ro-head">
        <span class="tag accent">${esc(LAYOUT_LABELS[def.layout] || 'Built-in design')}</span>
        <span class="faint">${esc(SCENE_DESCRIPTIONS[id] || '')}</span>
        <span class="spacer"></span>
        <button type="button" class="btn primary tiny" data-scene-customize="${esc(id)}">Customize this screen</button>
      </div>
      <div class="scene-ro">
        ${elements.length ? elements.map((el, i) => `<div class="scene-ro-row friendly">
          <span class="idx">${i + 1}</span>
          <span class="el-kind-chip">${esc(KIND_LABELS[el.kind] || el.kind)}</span>
          <span class="el-preview-text" title="${esc(el.key || '')}">${esc(elementPreview(el))}</span>
          <span class="el-behavior">${behaviorLabel(el) ? `<span class="tag">${esc(behaviorLabel(el))}</span>` : ''}</span>
        </div>`).join('') : '<div class="empty-state">This screen has no items.</div>'}
      </div>
    </div>`;
  }
  return `<div class="scene-builtin">
    <div class="row wrap" style="margin-bottom:10px">
      <span class="tag accent">layout: ${esc(def.layout || 'built-in')}</span>
      <span class="faint">This scene uses the compiler's built-in definition.</span>
      <span class="spacer"></span>
      <button type="button" class="btn" data-scene-customize="${esc(id)}">Customize scene</button>
    </div>
    <div class="scene-ro">
      ${elements.map((el, i) => `<div class="scene-ro-row">
        <span class="idx">${i + 1}</span>
        <span class="tag">${esc(el.kind)}</span>
        <span class="mono">${esc(el.key || (el.bind ? `bind:${el.bind}` : '-'))}</span>
        <span class="faint">${[el.action ? `action: ${el.action}` : '', el.bind && el.bind !== 'none' ? `bind: ${el.bind}` : '', el.style && el.style !== 'default' ? `style: ${el.style}` : ''].filter(Boolean).join(' · ')}</span>
      </div>`).join('')}
    </div>
  </div>`;
}

function overrideEditor(id, sc, friendly) {
  const def = defaultsFor(id);
  const elements = sc.elements;
  if (friendly) {
    const layoutOptions = [{ value: '', label: `Recommended (${LAYOUT_LABELS[def.layout] || 'built-in'})` }, ...SCENE_LAYOUTS.map((l) => ({ value: l, label: LAYOUT_LABELS[l] || l }))];
    if (sc.layout && !SCENE_LAYOUTS.includes(sc.layout)) layoutOptions.push({ value: sc.layout, label: sc.layout });
    return `<div class="scene-editor">
      <div class="row wrap scene-toolbar">
        <label class="faint" for="sceneLayout">Screen style</label>
        ${selectHtml({ attrs: 'id="sceneLayout" data-scene-layout', options: layoutOptions, value: sc.layout ?? '', ariaLabel: 'Screen layout' })}
        <span class="hint-line">Recommended keeps the original arrangement.</span>
        <span class="spacer"></span>
        <button type="button" class="btn tiny danger" data-scene-reset="${esc(id)}">Use built-in screen</button>
      </div>
      <div class="scene-el-list">
        ${elements.length ? elements.map((el, i) => friendlyElementRow(el, i, elements.length)).join('') : '<div class="empty-state"><strong>No items on this screen</strong>Add an item below or use the built-in screen.</div>'}
      </div>
      <div class="row wrap" style="margin-top:10px">
        <button type="button" class="btn tiny primary" data-el-add>+ Add item</button>
        <span class="hint-line">Drag the handle or use the arrows to change the order. Switch to Expert mode for runtime values and text styles.</span>
      </div>
    </div>`;
  }
  const layoutValue = sc.layout ?? '';
  const layoutOptions = [{ value: '', label: `(built-in: ${def.layout || 'split'})` }, ...SCENE_LAYOUTS];
  if (sc.layout && !SCENE_LAYOUTS.includes(sc.layout)) layoutOptions.push({ value: sc.layout, label: sc.layout });
  return `<div class="scene-editor">
    <div class="row wrap scene-toolbar">
      <label class="faint" for="sceneLayout">Layout</label>
      ${selectHtml({ attrs: 'id="sceneLayout" data-scene-layout', options: layoutOptions, value: layoutValue, ariaLabel: 'Scene layout override' })}
      <span class="hint-line">Leave layout on built-in to keep the default arrangement.</span>
      <span class="spacer"></span>
      <button type="button" class="btn tiny danger" data-scene-reset="${esc(id)}">Reset to built-in</button>
    </div>
    <div class="scene-el-head" aria-hidden="true">
      <span>#</span><span>Kind</span><span>Locale key</span><span>Bind</span><span>Action</span><span>Style</span><span>Actions</span>
    </div>
    <div class="scene-el-list">
      ${elements.length ? elements.map((el, i) => elementRow(el, i, elements.length)).join('') : '<div class="empty-state">No elements. Add one below or reset to the built-in scene.</div>'}
    </div>
    <div class="row wrap" style="margin-top:10px">
      <button type="button" class="btn tiny" data-el-add>+ Add element</button>
      <span class="hint-line">Buttons need an action and a locale key; checkboxes need a locale key; text shows its key or runtime bind.</span>
    </div>
    <div class="hint-line">The override replaces the built-in scene's elements (and layout when set). Every frame above is validated before saving.</div>
  </div>`;
}

export function renderScenes() {
  if (!state.data) return '';
  const friendly = isFriendly();
  if (!sceneIds().includes(state.editScene)) state.editScene = sceneIds()[0];
  const { id, sc } = currentOverride();
  const required = state.schema.required_keys || [];
  return `<div class="hero">
      <div>
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Screens' : 'Scenes'}</h1>
        <p>${friendly
          ? `Your installer has ${sceneIds().length} ready-made screens. See what each one shows, or customize a screen - the wording lives on the Text tab.`
          : 'Customize the built-in installer scenes by overriding their layout and element order. Uncustomized scenes stay built-in.'}</p>
      </div>
    </div>

    <div class="card">
      <div class="scene-pick-row" role="tablist" aria-label="Installer scenes">
        ${sceneIds().map((sid) => {
          const custom = !!overrideFor(sid);
          return `<button type="button" class="pill ${sid === id ? 'active' : ''}" role="tab" aria-selected="${sid === id}" data-scene-pick="${sid}">
            ${esc(nameOf(sid))}${custom ? ' <span class="tag accent">custom</span>' : ''}
          </button>`;
        }).join('')}
      </div>
      ${friendly ? `<p class="scene-desc">${esc(SCENE_DESCRIPTIONS[id] || '')}</p>` : ''}
      <div class="divider"></div>
      ${sc ? overrideEditor(id, sc, friendly) : readonlyScene(id, friendly)}
    </div>

    <div class="card expert-only">
      <div class="card-head"><div><h2>Scene rules</h2><div class="hint">Enforced by <span class="mono">xwi-format</span> validation (exit 2 on build).</div></div></div>
      <div class="two-col">
        <ul class="rule-list">
          <li>Scene ids are <span class="mono">1</span>, <span class="mono">3</span>, <span class="mono">4</span>, <span class="mono">5</span> and <span class="mono">8</span> (<span class="mono">2</span> when <span class="mono">[license]</span> is set); layouts are <span class="mono">centered</span>, <span class="mono">hero-left</span>, <span class="mono">split</span> or <span class="mono">compact</span>.</li>
          <li>Element kinds: ${ELEMENT_KINDS.map((k) => `<span class="mono">${k}</span>`).join(', ')}.</li>
          <li>Button actions: ${ACTIONS.map((k) => `<span class="mono">${k}</span>`).join(', ')}.</li>
        </ul>
        <ul class="rule-list">
          <li>Runtime binds: <span class="mono">progress</span>, <span class="mono">stage</span>, <span class="mono">percent</span>, <span class="mono">failure</span>, <span class="mono">install_dir</span>.</li>
          <li>Text styles: <span class="mono">default</span>, <span class="mono">eyebrow</span> (step label), <span class="mono">detail</span> (supporting list).</li>
          <li>Every locale key referenced here must be defined in every locale file.</li>
        </ul>
      </div>
    </div>

    <div class="card friendly-only">
      <div class="card-head"><div><h2>How screens work</h2></div></div>
      <ul class="build-tips">
        <li>Each screen already has a polished built-in design. You only need to customize one if you want different items or order.</li>
        <li><strong>Customize this screen</strong> copies the built-in design so you can change it without touching the others.</li>
        <li>To change the words on a screen, use the <strong>Text</strong> tab. To change colors, logo or motion, use <strong>Look &amp; feel</strong>.</li>
        <li>Switch to <strong>Expert</strong> mode in the sidebar to edit runtime values, actions and text styles.</li>
      </ul>
    </div>

    <datalist id="sceneKeyList">
      ${required.map((k) => `<option value="${esc(k)}"></option>`).join('')}
    </datalist>`;
}

function setElField(index, field, rawValue) {
  const { sc } = currentOverride();
  if (!sc || !Array.isArray(sc.elements) || !sc.elements[index]) return;
  const el = sc.elements[index];
  const value = String(rawValue ?? '');
  if (value === '') {
    delete el[field];
  } else {
    el[field] = value;
  }
  markEdited();
}

document.addEventListener('input', (e) => {
  const el = e.target;
  if (!state.data || !el.dataset) return;
  if (el.dataset.sceneEl === 'key' && el.tagName === 'INPUT') {
    setElField(Number(el.dataset.elIndex), 'key', el.value.trim() === '' ? '' : el.value);
  }
});

document.addEventListener('change', (e) => {
  const el = e.target;
  if (!state.data || !el.dataset) return;
  if (el.dataset.sceneEl && el.tagName === 'SELECT') {
    setElField(Number(el.dataset.elIndex), el.dataset.sceneEl, el.value);
    requestRerender();
    return;
  }
  if (el.hasAttribute('data-scene-layout')) {
    const { sc } = currentOverride();
    if (!sc) return;
    if (el.value === '') delete sc.layout;
    else sc.layout = el.value;
    markEdited();
    requestRerender();
  }
});

document.addEventListener('click', async (e) => {
  const btn = e.target.closest('button');
  if (!btn || !state.data) return;

  if (btn.dataset.scenePick) {
    state.editScene = btn.dataset.scenePick;
    requestRerender();
    return;
  }

  if (btn.dataset.sceneCustomize) {
    const id = btn.dataset.sceneCustomize;
    const m = state.data.manifest;
    if (!m.scenes || typeof m.scenes !== 'object' || Array.isArray(m.scenes)) m.scenes = {};
    m.scenes[id] = defaultsFor(id);
    state.editScene = id;
    markEdited();
    await revalidateAndRender();
    toast(`Screen ${nameOf(id) || id} customized`, 'The built-in design was copied into your project; edit it freely.', 'ok');
    return;
  }

  if (btn.dataset.sceneReset) {
    const id = btn.dataset.sceneReset;
    const m = state.data.manifest;
    const friendly = isFriendly();
    openModal({
      title: `Reset ${nameOf(id) || 'screen'} to the built-in design?`,
      text: friendly
        ? `Your custom items for this screen are removed when you save, restoring the original ${nameOf(id) || id} screen.`
        : `The [scenes.${id}] override is removed when you save, restoring the compiler's built-in ${nameOf(id) || id} scene.`,
      buttons: [
        { label: friendly ? 'Use built-in screen' : 'Reset to built-in', kind: 'danger', onClick: async () => {
          if (m.scenes && typeof m.scenes === 'object') {
            delete m.scenes[id];
            if (Object.keys(m.scenes).length === 0) delete m.scenes;
          }
          markEdited();
          await revalidateAndRender();
          toast(`${nameOf(id) || 'Screen'} reset`, 'Now uses the built-in design.', 'info');
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
    return;
  }

  if (btn.hasAttribute('data-el-add')) {
    const { sc } = currentOverride();
    if (!sc) return;
    const keys = state.schema.required_keys || [];
    sc.elements.push({ kind: 'text', key: keys.includes('welcome.title') ? 'welcome.title' : (keys[0] || '') });
    markEdited();
    await revalidateAndRender();
    return;
  }

  if (btn.dataset.elMove) {
    const { sc } = currentOverride();
    if (!sc) return;
    const idx = Number(btn.dataset.elIndex);
    const dir = Number(btn.dataset.elMove);
    const target = idx + dir;
    if (target < 0 || target >= sc.elements.length) return;
    const [item] = sc.elements.splice(idx, 1);
    sc.elements.splice(target, 0, item);
    markEdited();
    await revalidateAndRender();
    return;
  }

  if (btn.hasAttribute('data-el-del')) {
    const { sc } = currentOverride();
    if (!sc) return;
    const idx = Number(btn.dataset.elIndex);
    if (!sc.elements[idx]) return;
    sc.elements.splice(idx, 1);
    markEdited();
    await revalidateAndRender();
  }
});

// ---------- Pointer drag-to-reorder scene elements ----------
// Uses pointer events (not HTML5 drag-and-drop): Tauri keeps native file
// drops enabled on Windows, which disables the webview's HTML5 DnD.
let dragElIndex = -1;
let dragPointerId = -1;

function clearElDropMarks() {
  document.querySelectorAll('.scene-el.dragging, .scene-el.drop-before, .scene-el.drop-after')
    .forEach((n) => n.classList.remove('dragging', 'drop-before', 'drop-after'));
}

function elRowAt(clientX, clientY) {
  const hit = document.elementFromPoint(clientX, clientY);
  return hit && hit.closest ? hit.closest('.scene-el') : null;
}

function markElDrop(row, clientY) {
  if (!row) return false;
  const rect = row.getBoundingClientRect();
  const before = clientY < rect.top + rect.height / 2;
  document.querySelectorAll('.scene-el.drop-before, .scene-el.drop-after').forEach((n) => {
    if (n !== row) n.classList.remove('drop-before', 'drop-after');
  });
  row.classList.toggle('drop-before', before);
  row.classList.toggle('drop-after', !before);
  return before;
}

document.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || !state.data) return;
  const grip = e.target?.closest?.('[data-el-grip]');
  if (!grip) return;
  e.preventDefault();
  dragElIndex = Number(grip.dataset.elGrip);
  dragPointerId = e.pointerId;
  try { grip.setPointerCapture(e.pointerId); } catch {}
  grip.closest('.scene-el')?.classList.add('dragging');
});

document.addEventListener('pointermove', (e) => {
  if (dragElIndex < 0 || e.pointerId !== dragPointerId) return;
  markElDrop(elRowAt(e.clientX, e.clientY), e.clientY);
});

async function finishElDrag(e, cancelled) {
  if (dragElIndex < 0 || e.pointerId !== dragPointerId) return;
  const from = dragElIndex;
  const row = cancelled ? null : elRowAt(e.clientX, e.clientY);
  const before = row ? markElDrop(row, e.clientY) : false;
  dragElIndex = -1;
  dragPointerId = -1;
  clearElDropMarks();
  if (!row) return;
  const target = Number(row.dataset.elIndex);
  const { sc } = currentOverride();
  if (!sc || !Array.isArray(sc.elements) || !sc.elements[from]) return;
  let insert = before ? target : target + 1;
  if (from < insert) insert -= 1;
  if (insert === from) return;
  const [item] = sc.elements.splice(from, 1);
  sc.elements.splice(insert, 0, item);
  markEdited();
  await revalidateAndRender();
  toast('Item moved', `Now at position ${insert + 1}.`, 'info');
}

document.addEventListener('pointerup', (e) => { finishElDrag(e, false); });
document.addEventListener('pointercancel', (e) => { finishElDrag(e, true); });
