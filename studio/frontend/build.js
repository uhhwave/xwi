// Build tab: run the real xwi CLI against the saved project and stream the console.
import { state, esc, invoke, toast, openModal, saveProject, isFriendly } from './lib.js';

const OUTDIR_KEY = 'xwi.studio.outDir';

function getOutDir() {
  try { return localStorage.getItem(OUTDIR_KEY) || ''; } catch { return ''; }
}

function setOutDir(value) {
  try { localStorage.setItem(OUTDIR_KEY, value); } catch { /* ignore */ }
}

function resolveProjectPath(p) {
  const raw = String(p || '');
  if (/^[A-Za-z]:[\\/]/.test(raw) || /^\\\\/.test(raw)) return raw;
  const base = String(state.data?.path || '').replace(/[\\/]+$/, '');
  return `${base}\\${raw.replace(/[\\/]+/g, '\\')}`;
}

function argsFor(kind) {
  switch (kind) {
    case 'build': {
      const args = ['build', '--manifest', 'xwi.toml', '--no-sign'];
      const out = getOutDir().trim();
      if (out) args.push('--out', out);
      return args;
    }
    case 'test': return ['test', '--manifest', 'xwi.toml'];
    case 'doctor': return ['doctor'];
    case 'verify': return ['verify', state.lastBuildExe];
    default: return [];
  }
}

const ICONS = {
  build: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3l8 4v6c0 4-3.4 7-8 8-4.6-1-8-4-8-8V7z"/><path d="M9 12l2 2 4-5"/></svg>',
  test: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 4h6M10 4v6l-5 8a2 2 0 0 0 1.7 3h10.6a2 2 0 0 0 1.7-3l-5-8V4"/><path d="M8 15h8"/></svg>',
  doctor: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 8v5M12 16.5v.5"/></svg>',
  verify: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h9"/><path d="M17 15l2 2 4-4"/></svg>',
};

const TILES = [
  { kind: 'build', title: 'Build installer', friendlyTitle: 'Make the installer',
    desc: 'xwi build --manifest xwi.toml --no-sign. Patches the stub, appends the archive, writes .sha256.',
    friendlyDesc: 'Creates a ready-to-share setup .exe in your output folder. This build is unsigned - sign it when you are ready to ship.' },
  { kind: 'test', title: 'Test round-trip', friendlyTitle: 'Try a full install & uninstall',
    desc: 'xwi test — builds a sandbox installer and exercises silent install + uninstall.',
    friendlyDesc: 'Builds a temporary copy and silently installs then uninstalls it in a safe sandbox. Your real folders and registry stay untouched.' },
  { kind: 'doctor', title: 'Check environment', friendlyTitle: 'Check my setup',
    desc: 'xwi doctor — verifies stub, Rust toolchain and signing setup.',
    friendlyDesc: 'Confirms the installer stub, Rust tools and signing configuration are found and look healthy.' },
  { kind: 'verify', title: 'Verify latest build', friendlyTitle: 'Check the last build',
    desc: 'xwi verify — PE, resources, plan, archive blocks and slice hashes.',
    friendlyDesc: 'Re-reads the last setup .exe and checks its structure, archive blocks and hashes for damage.' },
];

const statusTag = (html) => `<span id="buildStatus">${html}</span>`;
const statusLabelIdle = (friendly) => friendly ? 'not run yet' : 'idle';
const statusLabelRunning = (friendly) => friendly ? 'working…' : 'running…';
const statusLabelExit = (friendly, exit) => friendly
  ? (exit === 0 ? 'all good' : `stopped (code ${exit})`)
  : `exit ${exit}`;

export function renderBuild() {
  if (!state.data) return '';
  const friendly = isFriendly();
  const outDir = getOutDir();
  const running = state.buildRunning;
  const exit = state.lastBuildExit;
  const status = exit === null || exit === undefined
    ? `<span class="tag" id="buildStatus">${statusLabelIdle(friendly)}</span>`
    : exit === 0
      ? `<span class="tag ok" id="buildStatus">${statusLabelExit(friendly, 0)}</span>`
      : `<span class="tag bad" id="buildStatus">${statusLabelExit(friendly, exit)}</span>`;
  const appName = state.data.manifest?.app?.name || (friendly ? 'this project' : 'this project');
  return `<div class="hero">
      <div>
        <div class="accent-rule"></div>
        <h1>${friendly ? 'Build &amp; test' : 'Build'}</h1>
        <p>${friendly
          ? `Create a setup .exe for <strong>${esc(appName)}</strong> and test it safely. Commands always read the saved project files on disk.`
          : `Run the real <span class="mono">xwi</span> CLI against <strong>${esc(appName)}</strong>. Commands always read the saved files on disk.`}</p>
      </div>
      <div class="hero-actions">
        <button type="button" class="btn" data-action="validate-now">${friendly ? 'Check project' : 'Validate in memory'}</button>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <div><h2>${friendly ? 'What would you like to do?' : 'Commands'}</h2><div class="hint">${friendly
          ? 'Pick an action below. Its output appears in the console underneath, along with the exit code.'
          : 'Output is captured from the child process (stdout + stderr) with its exit code.'}</div></div>
        <div id="buildStatusWrap">${status}</div>
      </div>
      <div class="build-actions">
        ${TILES.map((t) => {
          const title = friendly ? t.friendlyTitle : t.title;
          const desc = friendly ? t.friendlyDesc : t.desc;
          const needsBuild = t.kind === 'verify' && !state.lastBuildExe;
          return `<button type="button" class="action-tile" data-run="${t.kind}" ${running || needsBuild ? 'disabled' : ''} title="${needsBuild ? (friendly ? 'Build the installer first' : 'Build the installer first') : esc(t.kind === 'verify' ? `xwi verify` : t.desc)}">
            <span class="at-top"><span class="at-icon">${ICONS[t.kind]}</span><span class="at-title">${esc(title)}</span></span>
            <span class="at-desc">${esc(desc)}${needsBuild && friendly ? ' Build the installer first to unlock this.' : ''}</span>
          </button>`;
        }).join('')}
      </div>
      <div class="row wrap" style="margin-top:14px">
        <label class="faint" for="buildOutDir">${friendly ? 'Where to save the installer' : 'Output folder <span class="mono">--out</span>'}</label>
        <input id="buildOutDir" type="text" class="mono" data-outdir value="${esc(outDir)}" placeholder="${friendly ? 'leave empty for the project dist folder' : 'default: dist'}" spellcheck="false" autocomplete="off" ${running ? 'disabled' : ''}>
        <span class="hint-line">${friendly
          ? 'A folder relative to your project (or a full path). Leave empty to use <span class="mono">dist</span>.'
          : 'Relative to the project folder, or an absolute path. Leave empty to use <span class="mono">dist</span>.'}</span>
      </div>
    </div>

    <div class="card">
      <div class="card-head">
        <div><h2>${friendly ? 'Output' : 'Console'}</h2><div class="hint">${friendly
          ? 'Unsaved edits are never included - Studio offers to save before each action.'
          : 'Unsaved edits are never included: save first (the app offers to save before running).'}</div></div>
        <div class="row">
          <button type="button" class="btn tiny" data-console-copy ${state.buildOutput ? '' : 'disabled'}>Copy</button>
          <button type="button" class="btn tiny" id="openOutputBtn" data-console-open ${state.lastBuildExe ? '' : 'disabled'}>${friendly ? 'Show in Explorer' : 'Reveal build →'}</button>
        </div>
      </div>
      <pre class="console" id="console" tabindex="0" aria-label="Command output">${esc(state.buildOutput)}</pre>
      <div class="row wrap" style="margin-top:10px">
        <button type="button" class="btn tiny" data-run="build" ${running ? 'disabled' : ''}>${friendly ? 'Build now' : 'Run build'}</button>
        <button type="button" class="btn tiny" data-run="test" ${running ? 'disabled' : ''}>${friendly ? 'Run test' : 'Run test'}</button>
        <span class="hint-line" id="lastBuildInfo">${state.lastBuildExe ? `${friendly ? 'Last build' : 'Last build'}: <span class="mono">${esc(state.lastBuildExe)}</span>` : (friendly ? 'No build yet in this session.' : 'No build in this session yet.')}</span>
      </div>
    </div>

    <div class="card${friendly ? '' : ' expert-only'}">
      <div class="card-head"><div><h2>${friendly ? 'Good to know' : 'Build notes'}</h2></div></div>
      <ul class="build-tips">
        <li><strong>Unsigned by default in Studio.</strong> The build tile runs <span class="mono">xwi build --no-sign</span>. Sign the finished setup exe with your own certificate before sharing it widely.</li>
        <li><strong>Test safely.</strong> <span class="mono">xwi test</span> builds a sandboxed copy, runs a silent install and uninstall, and checks that the sandbox registry entry is gone afterwards.</li>
        <li><strong>Preview cleanup.</strong> <span class="mono">xwi dev</span> stages a mirror under your temp folder and removes its sandbox registry key when you close the preview.</li>
        <li><strong>Integrity file.</strong> Each build writes a <span class="mono">.sha256</span> next to the exe; <span class="mono">xwi verify</span> re-checks the PE, resources, plan, archive blocks and hashes.</li>
      </ul>
    </div>`;
}

function syncBuildDom() {
  const friendly = isFriendly();
  const running = state.buildRunning;
  const exit = state.lastBuildExit;
  const wrap = document.querySelector('#buildStatusWrap');
  if (wrap) {
    wrap.innerHTML = running
      ? `<span class="tag warn" id="buildStatus">${statusLabelRunning(friendly)}</span>`
      : exit === null || exit === undefined
        ? `<span class="tag" id="buildStatus">${statusLabelIdle(friendly)}</span>`
        : exit === 0
          ? `<span class="tag ok" id="buildStatus">${statusLabelExit(friendly, 0)}</span>`
          : `<span class="tag bad" id="buildStatus">${statusLabelExit(friendly, exit)}</span>`;
  }
  document.querySelectorAll('[data-run]').forEach((btn) => {
    const kind = btn.dataset.run;
    const disabled = running || (kind === 'verify' && !state.lastBuildExe);
    btn.disabled = disabled;
  });
  const outInput = document.querySelector('[data-outdir]');
  if (outInput) outInput.disabled = running;
  const openBtn = document.querySelector('#openOutputBtn');
  if (openBtn) openBtn.disabled = !state.lastBuildExe;
  const info = document.querySelector('#lastBuildInfo');
  if (info) info.innerHTML = state.lastBuildExe
    ? `Last build: <span class="mono">${esc(state.lastBuildExe)}</span>`
    : (friendly ? 'No build yet in this session.' : 'No build in this session yet.');
  const pre = document.querySelector('#console');
  if (pre) {
    pre.textContent = state.buildOutput;
    pre.scrollTop = pre.scrollHeight;
  }
}

async function runCommand(kind) {
  if (!state.data || state.buildRunning) return;
  const args = argsFor(kind);
  state.buildRunning = true;
  state.lastBuildExit = null;
  syncBuildDom();
  let result;
  try {
    result = await invoke('run_xwi', { path: state.data.path, args });
  } catch (e) {
    result = { exit_code: -1, output: `$ xwi ${args.join(' ')}\n${String(e)}\n` };
  }
  const output = result.output || '';
  state.buildRunning = false;
  state.lastBuildExit = result.exit_code;
  const sep = state.buildOutput ? '\n' : '';
  state.buildOutput += `${sep}${output}${output.endsWith('\n') ? '' : '\n'}`;
  if (kind === 'build' && result.exit_code === 0) {
    const match = output.match(/Built `([^`]+)`/);
    if (match) state.lastBuildExe = resolveProjectPath(match[1]);
  }
  syncBuildDom();
  const friendly = isFriendly();
  if (result.exit_code === 0) {
    toast(friendly ? 'All done' : 'Command finished', friendly
      ? `xwi ${kind} completed successfully.`
      : `xwi ${kind} exited 0.`, 'ok');
  } else {
    toast(friendly ? 'That did not work' : 'Command failed', friendly
      ? `xwi ${kind} stopped with code ${result.exit_code}. See the output above for details.`
      : `xwi ${kind} exited ${result.exit_code}. See the console for details.`, 'error');
  }
}

async function requestRun(kind) {
  if (!state.data || state.buildRunning) return;
  if (state.dirty) {
    openModal({
      title: isFriendly() ? 'Save your changes first?' : 'Save before running?',
      text: isFriendly()
        ? 'xwi works from the files on disk, so unsaved edits would not be included. Save now and run this action?'
        : 'xwi reads files from disk, so unsaved edits are not included. Save now and run the command?',
      buttons: [
        { label: isFriendly() ? 'Save & run' : 'Save & run', kind: 'primary', onClick: async () => {
          const ok = await saveProject();
          if (!ok) return false;
          await runCommand(kind);
        } },
        { label: 'Cancel', cancel: true },
      ],
    });
    return;
  }
  await runCommand(kind);
}

document.addEventListener('input', (e) => {
  const el = e.target;
  if (el.dataset && el.hasAttribute && el.hasAttribute('data-outdir')) setOutDir(el.value);
});

document.addEventListener('click', async (e) => {
  const btn = e.target.closest('button');
  if (!btn || !state.data) return;

  if (btn.dataset.run) {
    await requestRun(btn.dataset.run);
    return;
  }

  if (btn.hasAttribute('data-console-open')) {
    if (!state.lastBuildExe) return;
    try {
      await invoke('open_path', { path: state.lastBuildExe, reveal: true });
    } catch (err) {
      toast(isFriendly() ? 'Could not open the folder' : 'Could not reveal build', String(err), 'error');
    }
    return;
  }

  if (btn.hasAttribute('data-console-copy')) {
    if (!state.buildOutput) return;
    try {
      await navigator.clipboard.writeText(state.buildOutput);
      toast('Copied', isFriendly() ? 'Output copied to the clipboard.' : 'Console output copied to the clipboard.', 'ok');
    } catch {
      toast(isFriendly() ? 'Copy failed' : 'Copy failed', isFriendly()
        ? 'Select the output text and copy it manually.'
        : 'Select the console text and copy it manually.', 'warn');
    }
  }
});
