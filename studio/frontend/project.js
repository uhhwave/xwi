// Project tab: app identity, install layout, UI files, shortcuts, packaging.
import {
  state, $, $$, esc, invoke, toast, markEdited, requestRerender, runValidation,
  isFriendly, LOCATIONS,
} from './lib.js';

const LOCATION_LABELS = {
  'start-menu': 'Start menu',
  desktop: 'Desktop',
  startup: 'Start with Windows',
};
const SCOPE_LABELS = {
  'per-user': 'Just me - no admin prompt',
  machine: 'Everyone on this PC - needs admin',
  auto: 'Choose automatically',
};

function manifestSet(path, value, remove = false) {
  if (!state.data) return;
  const parts = path.split('.');
  let obj = state.data.manifest;
  for (let i = 0; i < parts.length - 1; i++) {
    if (!obj[parts[i]] || typeof obj[parts[i]] !== 'object') obj[parts[i]] = {};
    obj = obj[parts[i]];
  }
  const key = parts[parts.length - 1];
  if (remove) delete obj[key];
  else obj[key] = value;
  if (Array.isArray(obj) && obj.length === 0 && path.startsWith('shortcuts')) delete state.data.manifest.shortcuts;
}

function coerce(el) {
  const kind = el.dataset.mkind || el.dataset.skind || 'string';
  if (kind === 'bool') return el.checked ? { value: true, remove: false } : { value: false, remove: true };
  const raw = el.value;
  if (kind === 'omit-empty') return raw === '' ? { value: '', remove: true } : { value: raw, remove: false };
  if (kind === 'int') {
    const t = raw.trim();
    if (t === '') return { value: 0, remove: true };
    if (/^-?\d+$/.test(t)) return { value: Number(t), remove: false };
    return { value: raw, remove: false };
  }
  if (kind === 'int-list') {
    const parts = raw.split(',').map((s) => s.trim()).filter(Boolean);
    if (parts.length === 0) return { value: [], remove: true };
    if (parts.every((p) => /^\d+$/.test(p))) return { value: parts.map(Number), remove: false };
    return { value: raw, remove: false };
  }
  if (kind === 'verb-map') {
    const out = {};
    for (const line of raw.split(/\r?\n/)) {
      const t = line.trim();
      if (!t) continue;
      const eq = t.indexOf('=');
      if (eq <= 0) return { value: raw, remove: false };
      out[t.slice(0, eq).trim()] = t.slice(eq + 1).trim();
    }
    return Object.keys(out).length ? { value: out, remove: false } : { value: {}, remove: true };
  }
  return { value: raw, remove: false };
}

const TOK = '${INSTALLDIR}';

const WINDOWS_BUILDS = [
  ['', 'Any supported Windows'],
  ['19041', 'Windows 10 2004 or newer (build 19041)'],
  ['19045', 'Windows 10 22H2 or newer (build 19045)'],
  ['22000', 'Windows 11 21H2 or newer (build 22000)'],
  ['22621', 'Windows 11 22H2 or newer (build 22621)'],
  ['22631', 'Windows 11 23H2 or newer (build 22631)'],
  ['26100', 'Windows 11 24H2 or newer (build 26100)'],
];

function listText(v) {
  return Array.isArray(v) ? v.join(', ') : (v ?? '');
}

function verbsText(v) {
  return v && typeof v === 'object'
    ? Object.entries(v).map(([verb, command]) => `${verb} = ${command}`).join('\n')
    : '';
}

function parityCards(friendly, m) {
  const preflight = m.preflight || {};
  const prereqs = Array.isArray(m.prerequisites) ? m.prerequisites : [];
  const assocs = Array.isArray(m.associations) ? m.associations : [];
  const runAfter = m.run_after || {};
  const floor = preflight.min_windows_build == null ? '' : String(preflight.min_windows_build);
  const buildOptions = [...new Set([...WINDOWS_BUILDS.map(([v]) => v), floor])]
    .filter((v) => WINDOWS_BUILDS.some(([known]) => known === v) || v === floor)
    .map((v) => {
      const entry = WINDOWS_BUILDS.find(([known]) => known === v);
      const label = entry
        ? (friendly ? entry[1] : entry[0] ? `${entry[1].replace(/ or newer \(build \d+\)/, '')} (${v})` : 'any (no floor)')
        : `Windows build ${v}`;
      return `<option value="${esc(v)}" ${floor === v ? 'selected' : ''}>${esc(label)}</option>`;
    }).join('');

  const license = m.license || {};
  const licenseFile = license.file || '';
  const licenseInline = license.text || '';
  const envVars = Array.isArray(m.environment) ? m.environment : [];

  return `
    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'License agreement' : 'License screen (scene 2)'}</h2>
          <div class="hint">${friendly ? 'Optionally show your terms with a scrollable box and an acceptance check before setup continues.' : 'Optional scene 2 and plan meta tag 14. /S implies acceptance.'}</div>
        </div>
        ${(licenseFile || licenseInline) ? '<button type="button" class="btn tiny danger" data-license-clear>Remove</button>' : ''}
      </div>
      <div class="field">
        <label>${friendly ? 'Terms file' : 'License file (project-relative UTF-8)'}</label>
        <div class="control-col">
          <div class="row">
            <input type="text" class="mono" data-mpath="license.file" data-mkind="omit-empty" value="${esc(licenseFile)}" placeholder="LICENSE.txt" spellcheck="false" autocomplete="off" aria-label="License file">
            <button type="button" class="btn tiny" data-pick="license">Choose file…</button>
          </div>
          <div class="hint-line">${friendly ? 'A plain text file inside your project folder, such as LICENSE.txt.' : 'Mutually exclusive with inline text; up to 64 KiB, embedded in the plan.'}</div>
        </div>
      </div>
      <div class="expert-only">
        <div class="field">
          <label for="mp-license-text">Inline license text</label>
          <div class="control-col">
            <textarea id="mp-license-text" class="mono" rows="4" data-mpath="license.text" data-mkind="omit-empty" placeholder="Paste your license terms here…" spellcheck="false">${esc(licenseInline)}</textarea>
            <div class="hint-line">Alternative to <span class="mono">file</span>. Setting one clears the other.</div>
          </div>
        </div>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'Before installing' : 'Preflight &amp; prerequisites'}</h2>
          <div class="hint">${friendly ? 'Check the Windows version and run any setup step your app needs before files are copied.' : 'Minimum Windows build (meta tag 13) and PREREQ ops executed before any file or registry change.'}</div>
        </div>
      </div>
      <div class="field">
        <label for="mp-preflight-build">${friendly ? 'Minimum Windows version' : 'Minimum Windows build'}</label>
        <div class="control">
          <select id="mp-preflight-build" data-mpath="preflight.min_windows_build" data-mkind="int">
            ${buildOptions}
          </select>
        </div>
        <div class="hint-line">${friendly ? 'Setup stops with a clear message on older PCs, before anything is installed.' : 'Checks RtlGetVersion().dwBuildNumber before install; empty means no check.'}</div>
      </div>
      <div class="divider"></div>
      <div class="stack">
        <div class="row"><strong>${friendly ? 'Setup steps before install' : 'Prerequisites'}</strong><span class="spacer"></span><button type="button" class="btn tiny" data-prereq-add ${prereqs.length >= 16 ? 'disabled' : ''}>${friendly ? 'Add step' : 'Add prerequisite'}</button></div>
        ${prereqs.length === 0 ? `<div class="empty-state">${friendly ? '<strong>No setup steps needed</strong>Your app installs straight away.' : 'No PREREQ ops.'}</div>` : prereqs.map((pr, i) => `
          <div class="shortcut-card">
            <div class="shortcut-head"><strong>Step ${i + 1}</strong><span class="spacer"></span><button type="button" class="btn tiny danger" data-prereq-del="${i}" aria-label="Remove prerequisite ${i + 1}">Remove</button></div>
            ${frow({ label: friendly ? 'Command to run' : 'Command line', path: `prerequisites.${i}.command`, value: pr.command ?? '', mono: true, placeholder: '"app\\prereq.exe" --install', hint: friendly ? 'Must finish successfully before files are copied. Use <span class="mono">' + TOK + '</span> for the install folder.' : '' })}
            <div class="expert-only">
              ${frow({ label: 'Success exit codes', path: `prerequisites.${i}.success_codes`, kind: 'int-list', value: listText(pr.success_codes), mono: true, placeholder: '0, 3010' })}
              ${frow({ label: 'Reboot exit code', path: `prerequisites.${i}.reboot_code`, kind: 'int', value: pr.reboot_code ?? '', mono: true, placeholder: '3010' })}
            </div>
          </div>`).join('')}
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'File types' : 'File associations'}</h2>
          <div class="hint">${friendly ? 'Let Windows open your app when someone double-clicks one of its files.' : 'ASSOC ops (registry ProgID, extension and shell verb commands).'}</div>
        </div>
        <button type="button" class="btn tiny" data-assoc-add ${assocs.length >= 32 ? 'disabled' : ''}>${friendly ? 'Add file type' : 'Add association'}</button>
      </div>
      ${assocs.length === 0 ? `<div class="empty-state">${friendly ? '<strong>No file types registered</strong>Add one if your app opens documents or projects.' : 'No ASSOC ops.'}</div>` : assocs.map((as, i) => `
        <div class="shortcut-card">
          <div class="shortcut-head"><strong>File type ${i + 1}</strong><span class="spacer"></span><button type="button" class="btn tiny danger" data-assoc-del="${i}" aria-label="Remove association ${i + 1}">Remove</button></div>
          ${frow({ label: friendly ? 'Extension' : 'Extension (no dot)', path: `associations.${i}.extension`, value: as.extension ?? '', mono: true, placeholder: 'npad' })}
          ${frow({ label: 'ProgID', path: `associations.${i}.prog_id`, value: as.prog_id ?? '', mono: true, placeholder: 'Acme.Npad' })}
          <div class="field">
            <label for="as-${i}-verbs">${friendly ? 'What double-clicking does' : 'Shell verbs'}</label>
            <div class="control-col">
              <textarea id="as-${i}-verbs" class="mono" rows="3" data-mpath="associations.${i}.verbs" data-mkind="verb-map" placeholder="open = &quot;${TOK}\\AcmeStudio.exe&quot; &quot;%1&quot;" spellcheck="false">${esc(verbsText(as.verbs))}</textarea>
              <div class="hint-line">${friendly ? 'One action per line as <span class="mono">verb = command</span>. <span class="mono">%1</span> is the file path.' : 'Lines of <span class="mono">verb=command</span>. <span class="mono">' + TOK + '</span> expands to the install folder.'}</div>
            </div>
          </div>
        </div>`).join('')}
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'System variables' : 'Environment variables'}</h2>
          <div class="hint">${friendly ? 'Optionally add a variable or a folder to PATH so your app is easy to find.' : 'ENV_SET ops (8), journaled and restored on uninstall.'}</div>
        </div>
        <button type="button" class="btn tiny" data-env-add ${envVars.length >= 16 ? 'disabled' : ''}>${friendly ? 'Add variable' : 'Add variable'}</button>
      </div>
      ${envVars.length === 0 ? `<div class="empty-state">${friendly ? '<strong>No variables needed</strong>Most apps do not need to change PATH.' : 'No ENV_SET ops.'}</div>` : envVars.map((ev, i) => `
        <div class="shortcut-card">
          <div class="shortcut-head"><strong>Variable ${i + 1}</strong><span class="spacer"></span><button type="button" class="btn tiny danger" data-env-del="${i}" aria-label="Remove environment variable ${i + 1}">Remove</button></div>
          ${frow({ label: friendly ? 'Name' : 'Variable name', path: `environment.${i}.name`, value: ev.name ?? '', mono: true, placeholder: 'ACME_HOME' })}
          ${frow({ label: friendly ? 'Value' : 'Value', path: `environment.${i}.value`, value: ev.value ?? '', mono: true, placeholder: TOK + '\\bin', hint: friendly ? 'Use <span class="mono">' + TOK + '</span> to point at your install folder.' : '' })}
          <div class="expert-only">
            <div class="field">
              <label for="env-${i}-scope">Scope</label>
              <div class="control">
                <select id="env-${i}-scope" data-mpath="environment.${i}.scope" data-mkind="string">
                  <option value="user" ${(ev.scope || 'user') === 'user' ? 'selected' : ''}>user</option>
                  <option value="machine" ${ev.scope === 'machine' ? 'selected' : ''}>machine</option>
                </select>
              </div>
            </div>
            <label class="toggle"><input type="checkbox" data-mpath="environment.${i}.append_path" data-mkind="bool" ${ev.append_path ? 'checked' : ''}> <span>Append to existing PATH (only for <span class="mono">PATH</span>)</span></label>
          </div>
        </div>`).join('')}
    </div>

    <div class="card">
      <div class="card-head">
        <div>
          <h2>${friendly ? 'After installing' : 'Run after install'}</h2>
          <div class="hint">${friendly ? 'Optionally run a helper command once setup finishes.' : 'RUN_ON_FINISH op (bit 0 = prompt). Ignored in silent mode, /NOLAUNCH and previews.'}</div>
        </div>
      </div>
      ${frow({ label: friendly ? 'Command' : 'Command', path: 'run_after.command', kind: 'omit-empty', value: runAfter.command ?? '', mono: true, placeholder: '"' + TOK + '\\tools\\first-run.exe"', hint: friendly ? 'Use <span class="mono">' + TOK + '</span> to point at a file in your install folder.' : '' })}
      <div class="expert-only">
        ${frow({ label: 'Arguments', path: 'run_after.args', kind: 'omit-empty', value: runAfter.args ?? '', mono: true, placeholder: '--first-run', hint: 'Leave empty to split arguments from the command above.' })}
      </div>
      <label class="toggle"><input type="checkbox" data-mpath="run_after.prompt" data-mkind="bool" ${runAfter.prompt ? 'checked' : ''}> <span>${friendly ? 'Ask before running this step' : 'Prompt before running (op flag bit 0)'}</span></label>
    </div>`;
}

function toProjectRelative(abs) {
  const base = String(state.data?.path || '').replace(/[\\/]+$/, '').toLowerCase() + '\\';
  const norm = String(abs).replace(/\//g, '\\');
  if (norm.toLowerCase().startsWith(base)) return norm.slice(base.length).replace(/\\/g, '/');
  return norm;
}

function frow({ label, path, kind = 'string', value, mono = false, hint = '', placeholder = '', browse = null, type = 'text', cls = '' }) {
  const id = 'mp-' + path.replace(/[^a-z0-9]+/gi, '-');
  return `<div class="field ${cls}">
    <label for="${id}">${esc(label)}</label>
    <div class="control-col">
      <div class="row">
        <input id="${id}" type="${type}" class="${mono ? 'mono' : ''}" data-mpath="${esc(path)}" data-mkind="${esc(kind)}" value="${esc(value ?? '')}" placeholder="${esc(placeholder)}" spellcheck="false" autocomplete="off">
        ${browse ? `<button type="button" class="btn tiny" data-pick="${esc(browse)}">${browse === 'payload' ? 'Choose folder…' : 'Choose file…'}</button>` : ''}
      </div>
      ${hint ? `<div class="hint-line">${hint}</div>` : ''}
    </div>
  </div>`;
}

function srowField(id, label, spath, value, placeholder, mono = false, kind = 'string', cls = '') {
  return `<div class="field ${cls}">
    <label for="${id}">${esc(label)}</label>
    <div class="control">
      <input id="${id}" type="text" class="${mono ? 'mono' : ''}" data-spath="${esc(spath)}" data-skind="${esc(kind)}" value="${esc(value)}" placeholder="${esc(placeholder)}" spellcheck="false" autocomplete="off">
    </div>
  </div>`;
}

export function renderProject() {
  const data = state.data;
  if (!data) return '';
  const friendly = isFriendly();
  const m = data.manifest || {};
  const app = m.app || {};
  const install = m.install || {};
  const ui = m.ui || {};
  const archive = m.archive || {};
  const signing = m.signing || {};
  const shortcuts = Array.isArray(m.shortcuts) ? m.shortcuts : [];
  const localeIds = Object.keys(data.locales || {});
  const defaultLocale = ui.default_locale || '';
  const localeOptions = [...new Set([...localeIds, ...(defaultLocale ? [defaultLocale] : [])])];
  const themeFile = ui.theme || 'theme.toml';
  const localesDir = ui.locales || 'locales';
  const scopeValue = install.scope || 'per-user';
  const scopeValues = [...new Set([scopeValue, 'per-user', 'machine', 'auto'])];
  const customScenes = Object.keys(m.scenes || {}).length;

  const scopeOptions = scopeValues.map((s) => `<option value="${esc(s)}" ${scopeValue === s ? 'selected' : ''}>${esc(friendly ? (SCOPE_LABELS[s] || s) : s)}</option>`).join('');

  return `<div class="hero">
      <div>
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Project basics' : 'Project'}</h1>
        <p>${friendly
          ? `Set up the name, install folder and shortcuts for <strong>${esc(app.name || 'your app')}</strong>. Technical packaging options are hidden in Friendly mode.`
          : `Manifest, install layout, shortcuts and packaging for <strong>${esc(app.name || 'this project')}</strong>.`}</p>
      </div>
      <div class="hero-actions">
        <button type="button" class="btn" data-action="validate-now">${friendly ? 'Check project' : 'Validate now'}</button>
      </div>
    </div>

    <div class="grid two">
      <div>
        <div class="card">
          <div class="card-head">
            <div>
              <h2>${friendly ? 'App identity' : 'Application identity'}</h2>
              <div class="hint">${friendly ? 'How your app is named in the installer, in Windows and in the output file name.' : 'Shown in the installer, Apps &amp; Features and the output file name.'}</div>
            </div>
          </div>
          ${frow({ label: friendly ? 'App name' : 'App name', path: 'app.name', value: app.name ?? '', placeholder: 'Acme Studio', hint: friendly ? '' : '' })}
          <div class="expert-only">
            ${frow({ label: friendly ? 'App ID' : 'App id', path: 'app.id', value: app.id ?? '', mono: true, placeholder: 'com.acme.studio', hint: friendly ? 'A unique dotted identifier, usually your website reversed, like com.acme.studio.' : 'Reverse-DNS identifier, lowercase segments.' })}
          </div>
          ${frow({ label: 'Version', path: 'app.version', value: app.version ?? '', mono: true, placeholder: '1.4.0', hint: friendly ? 'Numbers separated by dots, such as 1.4.0.' : 'One to four dot-separated numbers.' })}
          ${frow({ label: friendly ? 'Publisher (optional)' : 'Publisher', path: 'app.publisher', value: app.publisher ?? '', placeholder: 'Acme, Inc.' })}
          <div class="expert-only">
            ${frow({ label: 'Update manifest URL', path: 'app.update_manifest', kind: 'omit-empty', value: app.update_manifest ?? '', mono: true, placeholder: 'https://example.com/update.json', hint: 'Adds a "Check for updates" button on Finish. Generate update.json with xwi build --update-url <url>.' })}
            <div class="divider"></div>
            <label class="toggle"><input type="checkbox" data-mpath="app.unsigned_warning" data-mkind="bool" ${app.unsigned_warning ? 'checked' : ''}> <span>Show the unsigned-build warning in the installer</span></label>
            <label class="toggle"><input type="checkbox" data-mpath="app.no_arp" data-mkind="bool" ${app.no_arp ? 'checked' : ''}> <span>Do not register in Apps &amp; Features</span></label>
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <div>
              <h2>${friendly ? 'Install location' : 'Install layout'}</h2>
              <div class="hint">${friendly ? 'Choose who can install the app, where files go and what opens when setup finishes.' : 'Where files go, what gets installed and what launches afterwards.'}</div>
            </div>
          </div>
          <div class="field">
            <label for="mp-install-scope">${friendly ? 'Who can install it' : 'Scope'}</label>
            <div class="control-col">
              <div class="row">
                <select id="mp-install-scope" data-mpath="install.scope" data-mkind="string">
                  ${scopeOptions}
                </select>
              </div>
              <div class="hint-line">${friendly
                ? '<span class="mono">Just me</span> installs without an admin prompt. <span class="mono">Everyone</span> needs administrator approval.'
                : '<span class="mono">per-user</span> needs no UAC and installs under the user profile; <span class="mono">machine</span> requires elevation.'}</div>
            </div>
          </div>
          ${frow({ label: friendly ? 'Install folder' : 'Install directory', path: 'install.dir', value: install.dir ?? '', mono: true, placeholder: '${LOCALAPPDATA}\\Programs\\Acme Studio', hint: friendly ? 'Start with a folder token such as <span class="mono">${LOCALAPPDATA}</span> or <span class="mono">${PROGRAMFILES}</span>, keeping the braces.' : 'Must start with an allowed environment variable such as <span class="mono">${LOCALAPPDATA}</span> or <span class="mono">${PROGRAMFILES}</span>.' })}
          ${frow({ label: friendly ? 'App files folder' : 'Payload folder', path: 'install.payload', value: install.payload ?? '', mono: true, browse: 'payload', hint: friendly ? 'The folder that holds everything you want to install.' : 'Folder whose contents are packaged and extracted.' })}
          ${frow({ label: friendly ? 'Open after install' : 'Launch after install', path: 'install.launch', kind: 'omit-empty', value: install.launch ?? '', mono: true, placeholder: 'AcmeStudio.exe', hint: friendly ? 'Optional. Leave empty if setup should not start anything.' : 'Relative to the install directory; empty means no auto-launch.' })}
          <div class="expert-only">
            ${frow({ label: 'Icon file', path: 'install.icon', kind: 'omit-empty', value: install.icon ?? '', mono: true, browse: 'icon', placeholder: 'app.ico', hint: 'Optional .ico up to 1 MB used to patch installer resources.' })}
            ${frow({ label: 'Icon resource id', path: 'install.icon_resource_id', kind: 'int', value: install.icon_resource_id ?? 1, mono: true, hint: 'Resource id in the patched stub (default 1).' })}
            ${frow({ label: 'Output base name', path: 'install.output_name', kind: 'omit-empty', value: install.output_name ?? '', mono: true, placeholder: 'AcmeStudio', hint: 'Defaults to the app name without spaces; letters, digits, <span class="mono">._-</span> only.' })}
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <div>
              <h2>${friendly ? 'Language' : 'Interface files'}</h2>
              <div class="hint">${friendly ? 'The main language your installer starts in. Add more languages on the Text tab.' : 'Relative paths inside the project folder.'}</div>
            </div>
          </div>
          <div class="field">
            <label for="mp-ui-default-locale">${friendly ? 'Main language' : 'Default locale'}</label>
            <div class="control-col">
              <div class="row">
                <select id="mp-ui-default-locale" data-mpath="ui.default_locale" data-mkind="string">
                  ${localeOptions.map((id) => `<option value="${esc(id)}" ${id === defaultLocale ? 'selected' : ''}>${esc(id)}</option>`).join('')}
                </select>
              </div>
              <div class="hint-line">${friendly ? 'Used as the fallback and copied when you add a new language.' : 'Fallback locale and the source for new locale files.'}</div>
            </div>
          </div>
          <div class="expert-only">
            ${frow({ label: 'Theme file', path: 'ui.theme', value: themeFile, mono: true, hint: 'Edited on the <strong>Appearance</strong> tab.' })}
            ${frow({ label: 'Locales folder', path: 'ui.locales', value: localesDir, mono: true, hint: 'Directory holding <span class="mono">&lt;locale&gt;.toml</span> files.' })}
          </div>
        </div>

        <div class="card">
          <div class="card-head">
            <div>
              <h2>Shortcuts</h2>
              <div class="hint">${friendly ? 'Places where setup adds a shortcut so people can find your app.' : 'Start menu, desktop and startup shortcuts (.lnk) created by the installer.'}</div>
            </div>
            <button type="button" class="btn tiny" data-shortcut-add ${shortcuts.length >= 16 ? 'disabled' : ''}>Add shortcut</button>
          </div>
          ${shortcuts.length === 0 ? `<div class="empty-state">
            ${friendly ? '<strong>No shortcuts yet</strong>Add one to the Start menu, the desktop, or the Startup folder.' : 'No shortcuts yet. The installer will not create any .lnk files.'}
          </div>` : shortcuts.map((sc, i) => `
            <div class="shortcut-card">
              <div class="shortcut-head">
                <strong>Shortcut ${i + 1}</strong>
                <span class="tag">${esc(sc.name || 'unnamed')}</span>
                <span class="spacer"></span>
                <button type="button" class="btn tiny danger" data-shortcut-del="${i}" aria-label="Remove shortcut ${i + 1}">Remove</button>
              </div>
              <div class="field">
                <label for="sc-${i}-loc">${friendly ? 'Where' : 'Location'}</label>
                <div class="control">
                  <select id="sc-${i}-loc" data-spath="${i}.location" data-skind="string">
                    ${LOCATIONS.map((l) => `<option value="${l}" ${(sc.location || 'start-menu') === l ? 'selected' : ''}>${esc(friendly ? (LOCATION_LABELS[l] || l) : l)}</option>`).join('')}
                  </select>
                </div>
              </div>
              ${srowField(`sc-${i}-name`, friendly ? 'Shortcut name' : 'Name', `${i}.name`, sc.name ?? '', 'Acme Studio')}
              ${srowField(`sc-${i}-target`, friendly ? 'Opens' : 'Target', `${i}.target`, sc.target ?? '', install.launch || 'AcmeStudio.exe', true)}
              ${friendly ? '<div class="hint-line">Opens this app file from the install folder. It usually matches “Open after install”.</div>' : ''}
              <label class="toggle"><input type="checkbox" data-spath="${i}.optional" data-skind="bool" ${sc.optional ? 'checked' : ''}> <span>${friendly ? 'Let people choose whether to add this shortcut' : 'Optional (adds an Options toggle)'}</span></label>
              <label class="toggle expert-only"><input type="checkbox" data-spath="${i}.default_on" data-skind="bool" ${sc.default_on !== false ? 'checked' : ''}> <span>Optional toggle on by default</span></label>
              <div class="expert-only">
                ${srowField(`sc-${i}-args`, 'Arguments', `${i}.args`, sc.args ?? '', '--open', true, 'omit-empty')}
                ${srowField(`sc-${i}-icon`, 'Icon', `${i}.icon`, sc.icon ?? '', 'AcmeStudio.exe,0', true, 'omit-empty')}
                ${srowField(`sc-${i}-aumid`, 'AppUserModelID', `${i}.app_user_model_id`, sc.app_user_model_id ?? '', 'reserved', true, 'omit-empty')}
              </div>
            </div>
          `).join('')}
        </div>
        ${parityCards(friendly, m)}
      </div>

      <div>
        ${friendly ? `<div class="card">
          <div class="card-head"><div><h2>Project at a glance</h2><div class="hint">A quick summary of what you have set up so far.</div></div></div>
          <div class="stack">
            <div class="row"><span class="faint" style="min-width:88px">Folder</span><span class="mono break">${esc(data.path).replace(/([\\/])/g, '$1<wbr>')}</span></div>
            <div class="row"><span class="faint" style="min-width:88px">Main language</span><span class="mono">${esc(defaultLocale || 'not set')}</span></div>
            <div class="row"><span class="faint" style="min-width:88px">Languages</span><span>${localeIds.length} ${localeIds.length === 1 ? 'language' : 'languages'}</span></div>
            <div class="row"><span class="faint" style="min-width:88px">Shortcuts</span><span>${shortcuts.length} ${shortcuts.length === 1 ? 'shortcut' : 'shortcuts'}</span></div>
            <div class="row"><span class="faint" style="min-width:88px">Custom screens</span><span>${customScenes} of 5</span></div>
            <div class="divider"></div>
            <div class="hint-line">Edits stay in memory until you press <kbd>Ctrl+S</kbd> (Save). Saving checks everything with the same rules the builder uses and will not write a broken project.</div>
          </div>
        </div>
        <div class="card">
          <div class="card-head"><div><h2>Where to next?</h2><div class="hint">Jump ahead whenever you are ready - the step bar at the bottom of every page guides you too.</div></div></div>
          <div class="next-grid">
            <button type="button" class="next-tile" data-action="guide-tab" data-tab="appearance">
              <span class="nt-ico" aria-hidden="true"><svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/><path d="M12 4v16M4 12h16"/></svg></span>
              <span class="nt-copy"><strong>Choose a look</strong><span>Style, colors, logo and a live preview.</span></span>
            </button>
            <button type="button" class="next-tile" data-action="guide-tab" data-tab="strings">
              <span class="nt-ico" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M5 18l4-12 4 12M6.5 14h5M15 18v-8m3 8V6"/></svg></span>
              <span class="nt-copy"><strong>Edit the words</strong><span>Rewrite every screen and add languages.</span></span>
            </button>
            <button type="button" class="next-tile" data-action="guide-tab" data-tab="build">
              <span class="nt-ico" aria-hidden="true"><svg viewBox="0 0 24 24"><path d="M5 7l5 5-5 5M12 17h7"/></svg></span>
              <span class="nt-copy"><strong>Build the installer</strong><span>Make the setup exe and try it safely.</span></span>
            </button>
          </div>
          <div class="hint-line" style="margin-top:10px">Tip: press <kbd>F5</kbd> on any page to check your project.</div>
        </div>` : `
        <div class="card">
          <div class="card-head"><div><h2>Packaging</h2><div class="hint">Archive layout and signing defaults read by <span class="mono">xwi build</span>.</div></div></div>
          <div class="field">
            <label for="mp-archive-mode">Archive mode</label>
            <div class="control">
              <select id="mp-archive-mode" data-mpath="archive.mode" data-mkind="string">
                ${['auto', 'single', 'sliced'].map((v) => `<option value="${v}" ${(archive.mode ?? 'auto') === v ? 'selected' : ''}>${v}</option>`).join('')}
              </select>
            </div>
          </div>
          ${frow({ label: 'Slice size', path: 'archive.slice_size', kind: 'omit-empty', value: archive.slice_size ?? '2G', mono: true, placeholder: '2G', hint: 'Integer with <span class="mono">M</span> or <span class="mono">G</span>, from 64M to 8G.' })}
          ${frow({ label: 'Signing profile', path: 'signing.profile', kind: 'omit-empty', value: signing.profile ?? '', mono: true, placeholder: 'from ~/.config/xwi/sign.toml', hint: 'Used when building without <span class="mono">--no-sign</span>.' })}
        </div>
        <div class="card">
          <div class="card-head"><div><h2>Project files</h2></div></div>
          <div class="stack">
            <div class="row"><span class="faint" style="min-width:74px">Folder</span><span class="mono break">${esc(data.path)}</span></div>
            <div class="row"><span class="faint" style="min-width:74px">Manifest</span><span class="mono">xwi.toml</span></div>
            <div class="row"><span class="faint" style="min-width:74px">Theme</span><span class="mono">${esc(themeFile)}</span></div>
            <div class="row"><span class="faint" style="min-width:74px">Locales</span><span class="mono">${esc(localesDir)}/${localeIds.length ? `{${localeIds.map(esc).join(', ')}}` : '.'}.toml</span></div>
            <div class="row"><span class="faint" style="min-width:74px">Payload</span><span class="mono break">${esc(install.payload || '-')}</span></div>
            <div class="divider"></div>
            <div class="hint-line">Edits stay in memory until <kbd>Ctrl+S</kbd>. Saving validates the project with the same checks <span class="mono">xwi build</span> uses and refuses to write a broken project.</div>
          </div>
        </div>`}
      </div>
    </div>`;
}

// ---------- Delegated events ----------
function deriveAppId(name) {
  let out = '';
  for (const ch of String(name || '')) {
    if (/[a-z0-9]/i.test(ch)) out += ch.toLowerCase();
    else if (out && !out.endsWith('-')) out += '-';
  }
  out = out.replace(/^-+|-+$/g, '');
  return `com.example.${out || 'app'}`;
}

function applyManifestInput(el) {
  if (!state.data || !el.dataset.mpath) return;
  const { value, remove } = coerce(el);
  manifestSet(el.dataset.mpath, value, remove);
  // License file and inline text are mutually exclusive.
  if (!remove && el.dataset.mpath === 'license.file' && value) {
    manifestSet('license.text', '', true);
  } else if (!remove && el.dataset.mpath === 'license.text' && value) {
    manifestSet('license.file', '', true);
  }
  // In Friendly mode the technical app id is hidden. Keep the generated
  // com.example.* id following the app name so new projects stay tidy.
  if (isFriendly() && el.dataset.mpath === 'app.name') {
    const current = String(state.data.manifest?.app?.id || '');
    if (!current || current.startsWith('com.example.')) manifestSet('app.id', deriveAppId(value));
  }
  markEdited();
}

function applyShortcutInput(el) {
  if (!state.data || !el.dataset.spath) return;
  const [idx, key] = el.dataset.spath.split('.');
  const list = state.data.manifest.shortcuts;
  if (!Array.isArray(list) || !list[Number(idx)]) return;
  const { value, remove } = coerce(el);
  // `default_on` defaults to true in the Rust schema, so unchecking it must
  // serialize `false` explicitly rather than deleting the key.
  if (key === 'default_on') list[Number(idx)].default_on = el.checked;
  else if (remove) delete list[Number(idx)][key];
  else list[Number(idx)][key] = value;
  markEdited();
}

document.addEventListener('input', (e) => {
  const el = e.target;
  if (el.dataset && el.dataset.mpath && el.type !== 'checkbox' && !el.tagName.startsWith('SELECT')) applyManifestInput(el);
  if (el.dataset && el.dataset.spath && el.tagName === 'INPUT') applyShortcutInput(el);
});

document.addEventListener('change', (e) => {
  const el = e.target;
  if (el.dataset && el.dataset.mpath && (el.type === 'checkbox' || el.tagName === 'SELECT')) applyManifestInput(el);
  if (el.dataset && el.dataset.spath && (el.type === 'checkbox' || el.tagName === 'SELECT')) {
    applyShortcutInput(el);
  }
});

document.addEventListener('click', async (e) => {
  const btn = e.target.closest('button');
  if (!btn || !state.data) return;

  if (btn.dataset.action === 'validate-now') {
    await runValidation();
    if (state.validation.ok) {
      if (isFriendly()) toast('Everything looks good', 'Your project passed all checks and is ready to save or build.', 'ok');
      else toast('Project is valid', 'Manifest, theme and locales passed xwi-format validation.', 'ok');
    } else {
      toast(isFriendly() ? 'Some things need attention' : 'Validation failed', state.validation.lines.join('\n'), 'error');
    }
    return;
  }

  if (btn.dataset.pick) {
    const kind = btn.dataset.pick;
    const m = state.data.manifest || {};
    const install = m.install || {};
    const absOf = (p) => (p && /^[A-Za-z]:[\\/]/.test(p) ? p : `${state.data.path}\\${p || ''}`);
    if (kind === 'payload') {
      const picked = await invoke('pick_folder', { title: 'Choose app files folder', start: absOf(install.payload) });
      if (!picked) return;
      manifestSet('install.payload', toProjectRelative(picked));
      markEdited();
      requestRerender();
    } else if (kind === 'icon') {
      const picked = await invoke('pick_file', { title: 'Choose icon file', start: absOf(install.icon), extensions: ['ico'] });
      if (!picked) return;
      manifestSet('install.icon', toProjectRelative(picked));
      markEdited();
      requestRerender();
    } else if (kind === 'license') {
      const picked = await invoke('pick_file', { title: 'Choose license text file', start: absOf(m.license?.file), extensions: ['txt', 'md'] });
      if (!picked) return;
      const rel = toProjectRelative(picked);
      if (rel.startsWith('..') || /^[A-Za-z]:/.test(rel)) {
        toast('License file must be in your project', 'Copy the license text file into the project folder and choose it again.', 'error');
        return;
      }
      manifestSet('license.file', rel);
      manifestSet('license.text', '', true);
      markEdited();
      requestRerender();
    }
    return;
  }

  if (btn.hasAttribute('data-license-clear')) {
    delete state.data.manifest.license;
    markEdited();
    requestRerender();
    return;
  }

  if (btn.hasAttribute('data-shortcut-add')) {
    const m = state.data.manifest;
    if (!Array.isArray(m.shortcuts)) m.shortcuts = [];
    const app = m.app || {};
    const install = m.install || {};
    m.shortcuts.push({ location: 'start-menu', name: app.name || 'App', target: install.launch || 'app.exe' });
    markEdited();
    requestRerender();
    return;
  }

  if (btn.dataset.shortcutDel !== undefined && btn.dataset.shortcutDel !== '') {
    const list = state.data.manifest.shortcuts;
    const idx = Number(btn.dataset.shortcutDel);
    if (Array.isArray(list) && list[idx]) {
      list.splice(idx, 1);
      if (list.length === 0) delete state.data.manifest.shortcuts;
      markEdited();
      requestRerender();
    }
    return;
  }

  if (btn.hasAttribute('data-prereq-add')) {
    const m = state.data.manifest;
    if (!Array.isArray(m.prerequisites)) m.prerequisites = [];
    m.prerequisites.push({ command: '' });
    markEdited();
    requestRerender();
    return;
  }
  if (btn.dataset.prereqDel !== undefined && btn.dataset.prereqDel !== '') {
    const list = state.data.manifest.prerequisites;
    const idx = Number(btn.dataset.prereqDel);
    if (Array.isArray(list) && list[idx]) {
      list.splice(idx, 1);
      if (list.length === 0) delete state.data.manifest.prerequisites;
      markEdited();
      requestRerender();
    }
    return;
  }
  if (btn.hasAttribute('data-assoc-add')) {
    const m = state.data.manifest;
    if (!Array.isArray(m.associations)) m.associations = [];
    m.associations.push({ extension: '', prog_id: '', verbs: {} });
    markEdited();
    requestRerender();
    return;
  }
  if (btn.dataset.assocDel !== undefined && btn.dataset.assocDel !== '') {
    const list = state.data.manifest.associations;
    const idx = Number(btn.dataset.assocDel);
    if (Array.isArray(list) && list[idx]) {
      list.splice(idx, 1);
      if (list.length === 0) delete state.data.manifest.associations;
      markEdited();
      requestRerender();
    }
    return;
  }
  if (btn.hasAttribute('data-env-add')) {
    const m = state.data.manifest;
    if (!Array.isArray(m.environment)) m.environment = [];
    m.environment.push({ name: '', value: '', scope: 'user' });
    markEdited();
    requestRerender();
    return;
  }
  if (btn.dataset.envDel !== undefined && btn.dataset.envDel !== '') {
    const list = state.data.manifest.environment;
    const idx = Number(btn.dataset.envDel);
    if (Array.isArray(list) && list[idx]) {
      list.splice(idx, 1);
      if (list.length === 0) delete state.data.manifest.environment;
      markEdited();
      requestRerender();
    }
  }
});
