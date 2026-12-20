// Strings tab: locale files (add, copy, delete) and their string tables.
import {
  state, esc, clone, markEdited, requestRerender, toast, openModal,
  LOCALE_TAG, STRING_KEY, defaultLocaleId, ensureLocaleStrings, isFriendly,
} from './lib.js';

const GROUP_LABELS = {
  common: 'Shared text', welcome: 'Welcome screen', options: 'Options screen',
  progress: 'Installing screen', finish: 'Finished screen', failure: 'If installation fails',
  scope: 'Install permission labels',
};
const KEY_LABELS = {
  'common.version': 'Version text',
  'failure.body': 'Error explanation', 'failure.close': 'Close button', 'failure.retry': 'Retry button', 'failure.title': 'Failure heading',
  'finish.body': 'Ready message', 'finish.close': 'Close button', 'finish.launch': 'Launch button', 'finish.title': 'Success heading',
  'options.back': 'Back button', 'options.before_install': 'Reassurance note', 'options.body': 'Intro text', 'options.browse': 'Browse button',
  'options.browse_title': 'Folder picker title', 'options.cancel': 'Cancel button', 'options.dir': 'Install location label',
  'options.install': 'Install button', 'options.launch': 'Launch checkbox', 'options.step': 'Step label', 'options.title': 'Options heading',
  'progress.cancel_hint': 'Cancel hint', 'progress.percent': 'Percent text', 'progress.stage.extracting': 'Stage: extracting',
  'progress.stage.finishing': 'Stage: finishing', 'progress.stage.preparing': 'Stage: preparing', 'progress.stage.rolling_back': 'Stage: rolling back',
  'progress.title': 'Progress heading',
  'scope.machine': 'Label: everyone', 'scope.per_user': 'Label: just me',
  'welcome.body': 'Welcome description', 'welcome.cancel': 'Cancel button', 'welcome.continue': 'Continue button',
  'welcome.details': 'What happens list', 'welcome.step': 'Step label', 'welcome.title': 'Welcome heading',
};

function friendlyKeyLabel(key) {
  if (KEY_LABELS[key]) return KEY_LABELS[key];
  const last = key.includes('.') ? key.slice(key.lastIndexOf('.') + 1) : key;
  const text = last.replace(/_/g, ' ').trim();
  return text ? text.charAt(0).toUpperCase() + text.slice(1) : key;
}

function localeIds() {
  return Object.keys(state.data?.locales || {});
}

function selectedLocale() {
  const ids = localeIds();
  if (!ids.includes(state.localeEdit)) {
    state.localeEdit = defaultLocaleId() || ids[0] || '';
  }
  return state.localeEdit;
}

function requiredKeys() {
  return state.schema.required_keys || [];
}

function missingKeys(id) {
  const strings = state.data?.locales?.[id]?.strings || {};
  return requiredKeys().filter((k) => !(k in strings));
}

function groupKeys(keys) {
  const required = requiredKeys();
  const order = new Map(required.map((k, i) => [k, i]));
  const groups = new Map();
  for (const key of keys) {
    const prefix = key.includes('.') ? key.slice(0, key.indexOf('.')) : key;
    if (!groups.has(prefix)) groups.set(prefix, []);
    groups.get(prefix).push(key);
  }
  for (const list of groups.values()) {
    list.sort((a, b) => {
      const ia = order.has(a) ? order.get(a) : 1e9;
      const ib = order.has(b) ? order.get(b) : 1e9;
      return ia - ib || a.localeCompare(b);
    });
  }
  const reqPrefixes = [];
  for (const k of required) {
    const p = k.includes('.') ? k.slice(0, k.indexOf('.')) : k;
    if (!reqPrefixes.includes(p)) reqPrefixes.push(p);
  }
  return [...groups.entries()].sort(([a], [b]) => {
    const ia = reqPrefixes.indexOf(a);
    const ib = reqPrefixes.indexOf(b);
    return (ia < 0 ? 1e9 : ia) - (ib < 0 ? 1e9 : ib) || a.localeCompare(b);
  });
}

function stringRowsHtml() {
  const friendly = isFriendly();
  const sel = selectedLocale();
  const strings = state.data?.locales?.[sel]?.strings || {};
  const required = new Set(requiredKeys());
  const filter = state.stringFilter.trim().toLowerCase();
  const keys = Object.keys(strings).filter((k) => !filter || k.toLowerCase().includes(filter) || String(strings[k]).toLowerCase().includes(filter));
  const missing = missingKeys(sel);
  const missingSet = new Set(missing);

  let html = '';
  if (missing.length) {
    html += `<div class="missing-box">
      <div class="missing-head">
        <div><strong>${friendly ? `${missing.length} piece${missing.length === 1 ? '' : 's'} of text still missing` : `${missing.length} required key${missing.length === 1 ? '' : 's'} missing`}</strong>
        <div class="hint-line">${friendly
          ? `These lines are needed by the installer screens and are not translated in ${esc(sel)} yet.`
          : `These keys are required by the runtime scenes and are not defined in ${esc(sel)}.`}</div></div>
        <button type="button" class="btn tiny primary" data-add-missing-all>${friendly ? 'Add all' : 'Add missing keys'}</button>
      </div>
      <div class="row wrap">
        ${missing.map((k) => `<button type="button" class="tag bad add-missing" data-add-missing="${esc(k)}" title="${friendly ? `Add ${esc(k)} using the default language value` : `Add ${esc(k)} using the default locale value`}">+ ${esc(friendly ? friendlyKeyLabel(k) : k)}</button>`).join('')}
      </div>
    </div>`;
  }

  if (keys.length === 0 && !missing.length) {
    html += `<div class="empty-state">${filter ? `No text matches "${esc(state.stringFilter)}".` : 'No text in this language yet.'}</div>`;
  }

  for (const [prefix, list] of groupKeys(keys)) {
    const groupTitle = friendly ? (GROUP_LABELS[prefix] || friendlyKeyLabel(prefix)) : prefix;
    html += `<div class="string-group-title">${esc(groupTitle)} <span class="tag">${list.length}</span></div>`;
    for (const key of list) {
      const id = 'str-' + key.replace(/[^a-z0-9]+/gi, '-');
      const value = strings[key] ?? '';
      const label = friendly
        ? `<span class="str-friendly">${esc(friendlyKeyLabel(key))}</span>`
        : `<span class="mono">${esc(key)}</span>`;
      const placeholder = friendly ? 'Type the text here…' : 'Missing translation';
      const field = value.includes('\n')
        ? `<textarea id="${id}" rows="${Math.min(6, Math.max(2, value.split('\n').length))}" data-string-key="${esc(key)}" spellcheck="false" placeholder="${placeholder}">${esc(value)}</textarea>`
        : `<input id="${id}" type="text" data-string-key="${esc(key)}" value="${esc(value)}" spellcheck="false" autocomplete="off" placeholder="${placeholder}">`;
      html += `<div class="string-row ${missingSet.has(key) ? 'missing' : ''}">
        <label for="${id}" title="${esc(key)}">${label} ${required.has(key) || friendly ? '' : '<span class="tag">custom</span>'}</label>
        ${field}
        ${required.has(key) ? '<span></span>' : `<button type="button" class="btn tiny danger expert-only" data-string-del="${esc(key)}" aria-label="Remove custom key ${esc(key)}">Remove</button>`}
      </div>`;
    }
  }
  return html;
}

function refreshStringList() {
  const box = document.querySelector('#stringsList');
  if (box) box.innerHTML = stringRowsHtml();
}

export function renderStrings() {
  if (!state.data) return '';
  const friendly = isFriendly();
  const locales = state.data.locales || {};
  const ids = Object.keys(locales);
  const sel = selectedLocale();
  const defaultId = state.data.manifest?.ui?.default_locale || '';
  const defaultExists = !!locales[defaultId];
  const canRemove = ids.length > 1 && sel !== defaultId;
  const strings = locales[sel]?.strings || {};
  const total = Object.keys(strings).length;
  const missing = missingKeys(sel);

  return `<div class="hero">
      <div>
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Text' : 'Strings'}</h1>
        <p>${friendly
          ? 'Edit the words shown on each installer screen and add languages for other regions.'
          : `Locale files and translations. Every locale must define the same ${requiredKeys().length} key set as the default locale.`}</p>
      </div>
      <div class="hero-actions">
        <button type="button" class="btn" data-locale-add>${friendly ? 'Add a language…' : 'Add locale…'}</button>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'Languages' : 'Locales'}</h2>
          <div class="hint">${friendly
            ? `Main language: <span class="mono">${esc(defaultId || '—')}</span>${defaultExists ? '' : ' <span class="tag bad">missing</span>'}. Each language is saved as its own <span class="mono">.toml</span> file.`
            : `Default locale: <span class="mono">${esc(defaultId || '—')}</span>${defaultExists ? '' : ' <span class="tag bad">missing</span>'}. Locale files live under <span class="mono">${esc(state.data.manifest?.ui?.locales || 'locales')}/&lt;locale&gt;.toml</span>.`}</div>
        </div>
        <div class="row">
          ${sel ? `<button type="button" class="btn tiny danger" data-locale-del ${canRemove ? '' : 'disabled'} title="${canRemove ? `Remove ${esc(sel)}` : 'The main language cannot be removed'}" aria-label="Remove language ${esc(sel)}">${friendly ? 'Remove language' : `Remove ${esc(sel)}`}</button>` : ''}
        </div>
      </div>
      <div class="locale-bar" role="group" aria-label="Languages">
        ${ids.map((id) => {
          const count = Object.keys(locales[id]?.strings || {}).length;
          const miss = missingKeys(id).length;
          return `<button type="button" class="pill ${id === sel ? 'active' : ''}" data-locale="${esc(id)}" aria-pressed="${id === sel}">
            ${esc(id)} <span class="tag">${count}</span>${id === defaultId ? ` <span class="tag ok">${friendly ? 'main' : 'default'}</span>` : ''}${miss ? ` <span class="tag bad">${miss} missing</span>` : ''}
          </button>`;
        }).join('')}
      </div>
      ${state.addingLocale ? `<div class="add-inline locale-add-row">
        <input id="newLocaleInput" type="text" class="mono" data-new-locale value="${esc(state.newLocale)}" placeholder="${friendly ? 'Language code, e.g. fr-FR' : 'de-DE'}" aria-label="New language code" spellcheck="false" autocomplete="off">
        <button type="button" class="btn tiny primary" data-locale-add-confirm>${friendly ? `Add copy of ${esc(defaultExists ? defaultId : sel || 'empty')}` : `Add copy of ${esc(defaultExists ? defaultId : sel || 'empty')}`}</button>
        <button type="button" class="btn tiny" data-locale-add-cancel>Cancel</button>
        <span class="hint-line">${friendly
          ? 'Use a code like <span class="mono">fr</span> or <span class="mono">pt-BR</span>. Every existing line is copied so nothing is missing - translate it afterwards.'
          : 'Tag pattern: <span class="mono">aa</span> or <span class="mono">aa-XX</span>; copies the source strings so the key sets match.'}</span>
      </div>` : ''}
      <div class="hint-line">${friendly
        ? 'Adding a language writes its file when you save. Removing one deletes that language file on save.'
        : `Adding a locale writes its file when you save. Removing one deletes <span class="mono">${esc((state.data.manifest?.ui?.locales || 'locales'))}/${esc(sel || '<locale>')}.toml</span> on save.`}</div>
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? `Edit text · <span class="mono">${esc(sel)}</span>` : `Strings · <span class="mono">${esc(sel)}</span>`}</h2>
          <div class="hint">${friendly
            ? `${total} lines · ${requiredKeys().length} required · ${missing.length} missing. Keep placeholders such as <span class="mono">{name}</span>, <span class="mono">{version}</span> and <span class="mono">{0}</span> exactly as they are.`
            : `${total} defined · ${requiredKeys().length} required · ${missing.length} missing. Placeholders use <span class="mono">{name}</span>, <span class="mono">{version}</span> or <span class="mono">{0}</span>; escape literal braces as <span class="mono">{{</span> / <span class="mono">}}</span>.`}</div>
        </div>
        <div class="row">
          <input id="stringFilter" type="search" value="${esc(state.stringFilter)}" placeholder="${friendly ? 'Search text…' : 'Filter keys or text…'}" aria-label="Search text" spellcheck="false" autocomplete="off">
        </div>
      </div>
      <div id="stringsList">${stringRowsHtml()}</div>
      <div class="expert-only">
        <div class="divider"></div>
        <div class="add-inline">
          <input type="text" class="mono" id="newStringKey" data-new-key value="${esc(state.newKey)}" placeholder="group.key" aria-label="New string key" spellcheck="false" autocomplete="off">
          <button type="button" class="btn tiny" data-string-add>Add custom key</button>
          <span class="hint-line">Custom keys may only use lowercase letters, digits, <span class="mono">_</span> and dots; every locale must define them.</span>
        </div>
      </div>
    </div>`;
}

function addLocale() {
  const tag = state.newLocale.trim();
  if (!LOCALE_TAG.test(tag)) {
    toast('Invalid locale tag', 'Use a tag such as de-DE, fr, or pt-BR.', 'warn');
    document.querySelector('#newLocaleInput')?.focus();
    return;
  }
  if (state.data.locales[tag]) {
    toast('Locale already exists', `"${tag}" is already in this project.`, 'warn');
    return;
  }
  const defaultId = state.data.manifest?.ui?.default_locale || '';
  const ids = localeIds();
  const sourceId = state.data.locales[defaultId] ? defaultId : (state.data.locales[selectedLocale()] ? selectedLocale() : ids[0]);
  const copy = {};
  const required = requiredKeys();
  const srcStrings = sourceId ? state.data.locales[sourceId].strings || {} : {};
  for (const k of required) copy[k] = typeof srcStrings[k] === 'string' ? srcStrings[k] : '';
  for (const [k, v] of Object.entries(srcStrings)) if (!(k in copy)) copy[k] = v;
  const base = sourceId ? clone(state.data.locales[sourceId]) : { rtl: false };
  base.locale = tag;
  base.strings = copy;
  if (base.rtl === undefined) base.rtl = false;
  state.data.locales[tag] = base;
  state.localeEdit = tag;
  state.addingLocale = false;
  state.newLocale = '';
  state.stringFilter = '';
  markEdited();
  requestRerender();
  toast('Locale added', `Copied ${sourceId || 'empty defaults'} into ${tag}. Save to write locales/${tag}.toml.`, 'ok');
}

function addMissing(keys) {
  const sel = selectedLocale();
  const strings = ensureLocaleStrings(sel);
  const defaultId = state.data.manifest?.ui?.default_locale || '';
  const source = state.data.locales[defaultId]?.strings || state.data.locales[sel]?.strings || {};
  let added = 0;
  for (const key of keys) {
    if (key in strings) continue;
    strings[key] = typeof source[key] === 'string' ? source[key] : '';
    added += 1;
  }
  if (added) {
    markEdited();
    requestRerender();
    toast('Keys added', `${added} key${added === 1 ? '' : 's'} added to ${sel} using the default locale values.`, 'ok');
  }
}

function addCustomKey() {
  const sel = selectedLocale();
  const key = state.newKey.trim();
  if (!STRING_KEY.test(key)) {
    toast('Invalid string key', 'Use dotted lowercase segments such as options.extra_hint.', 'warn');
    document.querySelector('#newStringKey')?.focus();
    return;
  }
  const strings = ensureLocaleStrings(sel);
  if (key in strings) {
    toast('Key already exists', `"${key}" is already defined in ${sel}.`, 'warn');
    return;
  }
  strings[key] = '';
  state.newKey = '';
  markEdited();
  requestRerender();
  toast('Custom key added', `Add it to every locale so the key sets stay identical.`, 'info');
}

document.addEventListener('input', (e) => {
  const el = e.target;
  if (!state.data || !el.dataset) return;
  if (el.hasAttribute('data-new-locale')) {
    state.newLocale = el.value;
  } else if (el.hasAttribute('data-new-key')) {
    state.newKey = el.value;
  } else if (el.id === 'stringFilter') {
    state.stringFilter = el.value;
    refreshStringList();
  } else if (el.dataset.stringKey !== undefined) {
    const sel = selectedLocale();
    const strings = ensureLocaleStrings(sel);
    strings[el.dataset.stringKey] = el.value;
    markEdited();
  }
});

document.addEventListener('change', (e) => {
  const el = e.target;
  if (el.id === 'stringFilter') {
    state.stringFilter = el.value;
    refreshStringList();
  }
});

document.addEventListener('keydown', (e) => {
  if (e.key !== 'Enter' || !state.data) return;
  const el = e.target;
  if (!el.dataset) return;
  if (el.hasAttribute('data-new-locale') && state.addingLocale) {
    e.preventDefault();
    addLocale();
  } else if (el.hasAttribute('data-new-key')) {
    e.preventDefault();
    addCustomKey();
  }
});

document.addEventListener('click', (e) => {
  const btn = e.target.closest('button');
  if (!btn || !state.data) return;

  if (btn.dataset.locale) {
    state.localeEdit = btn.dataset.locale;
    state.stringFilter = '';
    requestRerender();
    return;
  }

  if (btn.hasAttribute('data-locale-add')) {
    state.addingLocale = true;
    state.newLocale = '';
    requestRerender();
    setTimeout(() => document.querySelector('#newLocaleInput')?.focus(), 0);
    return;
  }

  if (btn.hasAttribute('data-locale-add-cancel')) {
    state.addingLocale = false;
    state.newLocale = '';
    requestRerender();
    return;
  }

  if (btn.hasAttribute('data-locale-add-confirm')) {
    addLocale();
    return;
  }

  if (btn.hasAttribute('data-locale-del')) {
    const id = selectedLocale();
    const defaultId = state.data.manifest?.ui?.default_locale || '';
    if (!id || id === defaultId) return;
    openModal({
      title: `Remove locale ${id}?`,
      text: `The ${id} strings are removed from the project and locales/${id}.toml is deleted when you save.`,
      buttons: [
        { label: `Remove ${id}`, kind: 'danger', onClick: () => {
          delete state.data.locales[id];
          state.localeEdit = defaultLocaleId() || localeIds()[0] || '';
          state.stringFilter = '';
          markEdited();
          requestRerender();
          toast('Locale removed', `Save to delete locales/${id}.toml from disk.`, 'info');
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
    return;
  }

  if (btn.hasAttribute('data-add-missing-all')) {
    addMissing(missingKeys(selectedLocale()));
    return;
  }

  if (btn.dataset.addMissing) {
    addMissing([btn.dataset.addMissing]);
    return;
  }

  if (btn.hasAttribute('data-string-add')) {
    addCustomKey();
    return;
  }

  if (btn.dataset.stringDel !== undefined) {
    const key = btn.dataset.stringDel;
    const sel = selectedLocale();
    const strings = state.data.locales?.[sel]?.strings;
    if (strings && key in strings) {
      delete strings[key];
      markEdited();
      requestRerender();
    }
  }
});
