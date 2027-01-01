# `xwi` command line

The maker is a single Rust binary. It ships next to a `stubs/` directory:

```
xwi.exe
stubs/
  stub-x64.exe
  stub-arm64.exe
```

`stub-*.exe` are the engine, built from `engine/` and versioned with the maker.
`xwi` copies and patches a stub for each build; it does not embed them, so
there is no compressed-PE-inside-a-PE (dropper) pattern and engine work can
swap a stub without rebuilding the CLI. If `--stub` and `XWI_STUB` are unset,
`xwi` finds `stubs/stub-x64.exe` by searching upward from the `xwi` executable
first (the repo layout `target/debug/xwi.exe` finds `<repo>/stubs`), then
upward from the current directory (running from a project subfolder such as
`specs/golden/sample` still finds the repo's `stubs/`).

## Commands

### `xwi new <dir> [--template app] [--detect]`

Creates `xwi.toml`, `assets/`, `locales/en-US.toml`, and a CI workflow.
`--detect` sniffs `src-tauri/target/release`, `dist/`, `target/release`, and
`bin/Release/net*` for a payload directory and pre-fills `[install].payload`.

### `xwi dev [--manifest xwi.toml] [--stub <path>] [--screen <id>] [--no-watch]`

Compiles the plan and spawns the real stub with `--plan <temp>/plan.bin --root
<temp>/root`, where `<temp>/root` is a disposable copy of the payload directory
(dev preview writes its install and shortcuts under `--root`, so the real
payload is never touched). Watches `xwi.toml`, theme, locale, and asset files.
On change, recompiles, refreshes the staging copy, and restarts the stub
(theme-only changes may hot-reload via a named pipe later). No capture, no
browser mirror. The staging root is disposable: when the preview exits or
reloads, `xwi dev` deletes the staged payload tree and removes the preview's
sandbox registry key under `HKCU\Software\xwi-sandbox\<hash>` (pruning the
shared parent when empty).

### `xwi build [--manifest xwi.toml] [--single|--sliced] [--slice-size 2G]`

Flags: `--stub <path>`, `--sign <profile>`, `--no-sign`, `--out <dir>`,
`--zstd-level <n>`, `--update-url <url>`, `--update-manifest <path>`, `--verbose`.

Order is fixed (see `build-and-sign.md`). Output:

```
dist/AcmeStudio-Setup-1.4.0.exe
dist/Setup-1.bin            (sliced only)
dist/AcmeStudio-Setup-1.4.0.sha256
dist/update.json            (only with --update-url)
```

`--update-url` writes an `xwi-update-v1` JSON manifest (`app_id`, `name`,
`version`, `url`, `file_name`, `sha256`, `size`, `min_windows_build`,
`help_url`) so the URL in `[app].update_manifest` can serve as a simple
check-and-link feed; `--update-manifest <path>` overrides the output path.

### `xwi test [--sandbox] [--keep] [--matrix]`

Builds a fixture installer, runs it with `--root <temp> --no-shell` (registry
writes redirected), asserts files/keys/shortcuts, runs the uninstaller, asserts
a clean tree. The registry assertions read only the sandbox key derived from
that test's own `--root` (`HKCU\Software\xwi-sandbox\<hash>`), so unrelated
sandbox entries from other runs do not cause false leftovers. `--matrix` runs
per-user and per-machine variants; per-machine requires an elevated runner.

After the per-user round trip, `xwi test` also runs a reliability suite in
fresh sandbox roots under the same temp workspace:

- cancels a silent install after each progress step (via
  `--cancel-after-progress`) and asserts exit `1602`, no installed files, no
  shortcuts, no sandbox registry key and no `.xwi-tmp-*` files;
- verifies preflight rejects an install path that is an existing file before
  any writes (exit `1603`, log names `preflight`);
- installs twice over the same root and asserts one shortcut set, one ARP
  entry, `EstimatedSize`, an 8-digit `InstallDate`, and optional
  `URLInfoAbout` / `HelpLink` matching `[app] url` / `help_url` (omitted when
  unset), then uninstalls to a clean tree;
- cancels a silent uninstall after 1 and 2 progress steps (exit `1602`),
  asserts the install tree and uninstaller remain, resumes the uninstaller
  and waits for a clean tree and sandbox key removal;
- kills a silent install abruptly after the last payload step
  (`--crash-after-progress`), checks `unins000.dat` is uncommitted with
  journal entries and verifies the uninstaller rolls it back and logs
  `incomplete`;
- upgrades a v1 install with a failing update (`--crash-after-progress` after
  every payload file was replaced), checks the uncommitted journal carries
  restore entries and `.xwi-bak-*` backups, runs the recovery uninstaller and
  asserts v1 files, shortcut, restored committed dat and clean tree, then
  asserts a successful update strips restore entries and backups;
- locks `AcmeStudio.exe` (launch target) and asserts preflight rejects the
  update with exit `1603` and a running-app hint; locks a non-launch payload
  file and asserts the write fails with the in-use hint while rollback leaves
  v1 intact and no temp/backup files;
- runs `--a11y-probe` on the welcome and options scenes and asserts names,
  roles (`43` button, `44` check button), states/values, default actions and
  non-negative bounds without touching the project or sandbox root;
- runs an update-feed check: `--update-url` writes `update.json` with the final
  setup hash and `[app].update_manifest` exposes a Finish check-and-link button;
- runs a language check: the multi-locale fixture exposes the Welcome language
  switch and honors `--snapshot-locale`;
- runs a license-screen check: a licensed variant of the fixture exposes the
  license checkbox in the accessibility probe with the primary action gated
  until acceptance;
- extends the parity-lite suite with environment variables and optional
  shortcuts: `${INSTALLDIR}` expands in the sandbox registry and uninstall
  removes the value; `default_on` is honored for optional shortcut toggles;
- runs a parity-lite suite: a Windows build floor above the current build fails
  before creating the install dir, a prerequisite with an unexpected exit code
  fails before any install dir is created, and a file association is registered
  in the sandbox registry during install and fully removed on uninstall.
- runs a macOS-feel (`mac-modes`) check: `pkg` component gating (silent honors
  `default_on = false`) plus scene 10 accessibility probes, and `drag` silent
  install/uninstall plus scene 11 folder target probes.

### `xwi sign <file> [--profile <name>]`

Signs with the configured provider. Profiles live in
`~/.config/xwi/sign.toml` (never in the repo):

```toml
[profiles.acme]
provider = "command"
command  = 'signtool sign /fd sha256 /tr http://timestamp.digicert.com /td sha256 /f "%CERT%" /p "%PASS%" "%FILE%"'
```

Also supports `provider = "artifact-signing"` (Azure) and `provider = "none"`
for CI dry runs. `XWI_SIGN_COMMAND` overrides for one-off builds.

### `xwi verify <setup.exe>`

Re-parses the PE, resources, plan, archive index, and every block hash (and
every slice file in sliced mode). Exits non-zero on any mismatch. It does not
check Authenticode signatures — use `signtool verify /pa /all` for those. Run
it on every artifact before publishing.

### `xwi schema [--out schema.json]`

Prints the JSON Schema generated from the Rust manifest types (`schemars`), so
editors get completion and validation for `xwi.toml`.

### `xwi studio`

Launches the full project Studio, a Tauri 2 desktop app with a CSS frontend and
a Rust backend. The frontend lives in `studio/frontend/`; the Rust commands in
`studio/src-tauri/src/` reuse `xwi-format` to read and write the project. It
edits `xwi.toml`, the theme (including optional branding images and the motion
extras `hover_ms`/`press_ms`/`stagger_ms`/`progress_ms`/`progress_curve`,
importable by picker or native drag-and-drop), every locale's strings,
built-in scenes and their elements (drag the row number to reorder, besides
the up/down buttons), and shortcuts, with session undo/redo. Edits are
validated in memory with the same
`xwi-format` validators as the CLI before anything is written, and saving is
atomic (a rejected edit never touches disk). The Appearance panel shows a
**render of the real installer runtime**: the backend compiles a plan from the
in-memory project, stages the payload, launches the real stub with
`--snapshot <file.bmp>` (renders one frame of the selected scene offscreen,
creates no window) and decodes the BMP in Rust, cropping the 34-DIP self-drawn
caption and encoding a PNG - no helper script, PowerShell or window capture.
The preview card selects the scenes of the project's presentation style
(windows 1/3/4/5/8, pkg 1/3/10/4/5/8, drag 11/4/5/8, plus 2 when `[license]`
is set) and DPI (96/120/144/192), renders errors inline with a retry button,
and **QA sheet** composes that exact plan scene order at the current DPI into
one PNG contact sheet that can be saved. Basics has a presentation-style
switcher (`[ui] style`), `[ui] drag_window` for drag, and `[[components]]`
editing for pkg. Files changed outside Studio are detected on save: the backend
returns a conflict and the frontend offers Overwrite files or Reload from disk
(clearing the in-memory `disk_hash` forces an overwrite).
The Appearance tab has a **Design your look** card for mixing composition,
material, type voice and readable install pacing, a collection/brightness
filtered gallery of all 37 directions, a taste-constrained randomizer, and
**Save as my preset** (`custom_presets`, `save_custom_preset`,
`delete_custom_preset` in `%APPDATA%\xwi\presets\`). Backend commands:
`preview(data, screen, dpi?)`, `preview_wizard(request)`, `contact_sheet(data, dpi?)`,
`save_contact_sheet(data, dpi?)`, `project_hash(path)`, `create_project(request)`
(scaffolds a new, validated project for the welcome screen's four-step setup
wizard: `xwi.toml`, theme, starter `en-US` locale, CI workflow, `payload/`
optionally copied from a source folder) and `default_parent_dir()`. The welcome
screen offers **Create a new installer** (setup wizard: name, files & place,
look, create) next to **Open an existing project**. It opens in Friendly mode
(plain-language tabs, numbered sidebar steps, a guided step bar with Back/Next
under every page, explanations and only the common controls, with the App ID
auto-derived and hidden); the sidebar switches to Expert mode with raw TOML
keys and every advanced field. Its own UI theme (Midnight, Daylight, Blossom,
Forest) is independent of the installer theme, and both preferences persist in
`localStorage` (`xwi.studio.prefs.v1`). The Build panel runs the real `xwi`
CLI against the saved project — `xwi build --manifest xwi.toml --no-sign
[--out <dir>]`, `xwi test`, `xwi doctor` and `xwi verify <latest build>` —
prompting to save first when the project is dirty.

Build it with:

```powershell
cd studio
npm install
npm run build
```

The `xwi studio` CLI launcher looks for the built Tauri exe in
`studio/src-tauri/target/release/`. WebView2 is used only by this development
tool — the installer runtime itself stays native and WebView-free.

### `xwi theme [--file <theme.toml>]`

Resolves the theme (from `xwi.toml` or `--file`) and prints the final palette
as hex, WCAG contrast ratios for text/muted, the dark variant, type sizes and
the selected layout tokens. Validation failures exit `2` and name the file,
key and rule. Use this to check a customization before building.

### `xwi doctor`

Checks: maker version, stub presence and arch, Windows SDK, signtool, signing
profile, writable output dir, long-path support, and whether the current shell
is elevated. Prints actionable fixes.

### `xwi publish` (P3, stub in v1)

Uploads full + delta packages, signs the update manifest, updates a channel
pointer. Refuses to run without a signing key.

### `xwi keygen` (P3, stub in v1)

Creates an Ed25519 release key pair. Private key is written once and never
overwritten.

## Global flags

`--manifest <path>`, `--verbose`, `--quiet`, `--log <path>`, `--no-color`,
`--version`, `--help`.

## Environment overrides

| Variable | Meaning |
|---|---|
| `XWI_STUB` | stub path (overrides `stubs/`) |
| `XWI_SIGN_COMMAND` | one-off signing command template |
| `XWI_CACHE_DIR` | build cache (default `%LOCALAPPDATA%\xwi\cache`) |
| `XWI_LOG` | log file path |
| `XWI_NO_UPDATE_CHECK` | disable maker update check (P3) |

## Exit codes

| Code | Meaning |
|---|---|
| 0 | success |
| 1 | usage / bad arguments |
| 2 | manifest or theme validation failed |
| 3 | build failed (PE, archive, payload) |
| 4 | signing failed or signature verification failed |
| 5 | verify found a mismatch |
| 6 | stub missing or wrong architecture |
| 10 | `xwi test` assertion failed |
| 11 | `xwi test` left artifacts behind |

## Installer runtime flags

The produced installer accepts:

| Flag | Meaning |
|---|---|
| `/S` | silent (implies acceptance of `[license]` terms) |
| `/D=<dir>` | install directory (must be last, no quotes) |
| `/LOG=<path>` | log file |
| `/NORESTART` | never reboot, return 3010; also hides the Finish "Restart now" button |
| `/ALLUSERS` | force per-machine (elevates) |
| `/CURRENTUSER` | force per-user |
| `/NOLAUNCH` | do not launch the app or `[run_after]` command after install |
| `--plan <path> --root <dir>` | dev/preview mode (internal) |
| `--uninstall` | run uninstall mode (internal) |
| `--repair` | repair an existing install: verify journaled files against the archive and restore missing/corrupt ones (setup only; see plan-format.md) |
| `--screen <id>` | start at a specific scene id (preview, internal) |
| `--no-shell` | skip shortcut/Start menu/ARP shell integration (internal) |
| `--snapshot <file>` | render one steady frame of the selected scene offscreen to a 24-bpp BMP, no window created, then exit (preview, internal); default is 96 DPI at the theme's window size |
| `--snapshot-dpi <n>` | `--snapshot` only: override render DPI (`96..480`, default 96) |
| `--snapshot-size WxH` | `--snapshot` only: override logical window size (`640x480..4096x4096`; matches the theme minimum) |
| `--snapshot-reduced-motion` | `--snapshot` only: force reduced-motion state |
| `--snapshot-high-contrast` | `--snapshot` only: force the high-contrast palette |
| `--snapshot-dark` / `--snapshot-light` | `--snapshot` only: force the host light/dark variant selection (visual baselines pass `--snapshot-dark`) |
| `--snapshot-progress STAGE:PERCENT[:C]` | `--snapshot` only: render the progress scene busy at stage `1..4`, percent `0..100`; trailing `:C` shows the cancelling/rollback state |
| `--snapshot-file <path>` | `--snapshot-progress` only: show a current file label and its percent on the progress page |
| `--snapshot-locale <id>` | force the UI locale id for snapshots / a11y probes |
| `--cancel-after-progress <n>` | test hook: after `n` progress reports report cancellation (silent install/uninstall), used by `xwi test` |
| `--crash-after-progress <n>` | test hook: terminate abruptly after the `n`th progress report (silent install), used to leave an uncommitted journal |
| `--a11y-probe <file>` | UI path test hook: expose the MSAA accessibility tree through `WM_GETOBJECT`, write one `name\|role=N\|state=N\|action=Press[\|value=Checked]\|bounds=WxH` line per element to `<file>`, exit `0`; combines with `--screen`/`--root`/`--plan`; skips the single-instance mutex and never creates/installs anything |
| `--selftest <dir>` | parse fixtures and exit (internal) |

Exit codes follow the Windows installer convention: 0 success, 3010 reboot
required, 1602 user cancel, 1603 fatal error.

### Runtime behavior (install/uninstall UI)

- **Preflight:** before writing anything (and live on the Options scene) the
  runtime checks the install path: length limit, an existing file where a
  folder is needed, write access to the nearest existing ancestor (opened with
  `FILE_ADD_FILE`, no probe file left behind), reparse points, and free disk
  space (payload bytes plus a 64 MiB reserve). Problems appear inline in red
  under the location field and block Install; silent installs exit `1603` with
  `preflight` in the log. Sandbox and dev-preview runs skip user-path checks.
- **Existing installs:** the runtime reads the app's ARP entry
  (`HKCU`/`HKLM\Software\Microsoft\Windows\CurrentVersion\Uninstall\<app.id>`,
  skipped in sandbox/preview) and shows an update notice with the installed
  version; the Options field is prefilled with that install folder.
- **Progress and cancel:** the progress page shows the percent above the track
  (bar style) or inside the ring (ring style), the current stage, a three-step
  indicator (Preparing, Extracting files, Finishing up) and an explicit
  **Cancel** button. Cancel switches the hint to "Cancelling and undoing
  changes...", moves the indicator to the danger-colored Finishing dot and
  disables Cancel; rollback runs to completion, repeats are ignored and the
  window closes only once rollback is done.
- **Launch preference:** `options.launch` and `finish.launch` are one shared
  toggle seeded from `[install].launch`. `[install].launch` runs only on a
  successful non-silent Finish when the toggle is checked; failure/close never
  launches.
- **Finish / failure handoff:** Finish shows the installed app name/version
  and adds **Open folder** next to Close. Failure keeps the reassurance copy
  and adds **Copy error details** (clipboard gets app/version/details/log
  path; a transient status line reports copied/failed) next to Retry/Close.
- **Narrow windows:** the footer product/version label is omitted when a
  narrow window leaves no room for it beside the button row (e.g. 640x480
  Failure with three actions).
- **High DPI:** the runtime fits the theme's logical window into the monitor
  work area (minus 16 px) by uniformly lowering the effective render DPI, so
  100-200% DPI never pushes footer buttons off-screen; `WM_DPICHANGED`
  recomputes and re-centers. Initial placement uses the monitor under the
  cursor (per-monitor DPI via `GetDpiForMonitor`, resolved dynamically from
  `shcore.dll`) and centers on that monitor's work area.
- **Window chrome:** the app icon comes from the patched exe resources
  (`RT_GROUP_ICON` id 1), the title bar requests dark mode when the resolved
  theme is dark, Maximize is disabled in style and blocked in `WM_SYSCOMMAND`
  (the system menu entry is removed/grayed), and the caption buttons are
  self-drawn.
- **Single instance:** a named mutex derived from the lowercased install
  directory (`Local\xwi-setup-<hash prefix>`) keeps two setup copies from
  mutating the same install tree; a second instance logs and exits `0`.
  `--snapshot` and `--a11y-probe` skip the mutex.
- **Progress and ETA:** extraction progress is byte-weighted from archive entry
  sizes (`kOpWriteFile` weight = entry size; other ops = 1 KiB) and the
  progress page appends `~N s left` / `~N min M s left` while busy on the
  extracting stage.
- **Accessibility baseline:** the window answers `WM_GETOBJECT` with a custom
  `IAccessible` (`OBJID_CLIENT`, `LresultFromObject`) over the same element hit
  targets used for input: names, roles (pushbutton/checkbutton/progressbar/
  dialog), states (focused/default/checked/disabled), default action (Press),
  `accLocation` bounds, `accDoDefaultAction`, focus/activate messages and
  `accHitTest`/`accNavigate`. Keyboard Tab/Shift+Tab, Enter/Space and Esc stay
  wired to the same focus model; `--a11y-probe` dumps the tree for tests.
- **Update/version copy:** the Options scene compares the installed version
  with the new one and says update, downgrade or reinstall-in-place; a
  downgrade is explicitly called out.
- **Upgrade safety:** before overwriting an existing payload file or shortcut,
  the runtime journals a `Restore` entry and keeps a
  `<file>.xwi-bak-<pid>` copy; a rolled-back update removes the new file and
  restores the old one, old shortcuts and the previous committed
  `unins000.dat`. A successful update strips restore entries and deletes the
  backups before committing. Pre-existing app-owned directories are
  re-journaled so an update/uninstall leaves no empty directories.
- **Locked files:** preflight checks the launch target with a share-aware open
  and fails with `<leaf> is running. Close it and try again.` (`1603`, logged
  under `preflight`). Write/shortcut/ARP failures map `ERROR_SHARING_VIOLATION`
  and access-denied-on-in-use files to a close-the-app message, disk-full
  errors to a free-space message, and other access denials to a folder/admin
  message; Retry is available on Failure.
- **Failure actions:** besides Copy error details (`failure.copy_details` /
  `failure.copied`), the Failure page shows **Open log**
  (`failure.open_log`, when a log file is open) next to it and opens the log
  via `ShellExecuteW`; launch/Open-folder failures report in a transient
  status line and keep the Finish window open instead of closing.
- **ARP metadata:** besides DisplayName/Version/Publisher/InstallLocation/
  Uninstall strings/DisplayIcon and `ModifyPath` (`"unins000.exe" --repair`,
  opening the maintenance scene), the runtime writes
  `EstimatedSize` (payload KB), `InstallDate` (local `YYYYMMDD`), and
  `URLInfoAbout` / `HelpLink` when `[app] url` / `help_url` are non-empty.
- **Repair:** `setup.exe --repair` shows the maintenance scene (Repair /
  Uninstall / Close); Repair (or silent `--repair /S`, exit 0/1602/1603)
  restores missing or corrupt journaled files from the archive and recreates
  missing shortcuts. The uninstaller's maintenance scene delegates Repair to
  a Setup executable found next to the install.
- **Uninstaller:** the installed `unins000.exe` carries the same theme and
  motion tokens plus rewritten uninstall copy, supports Cancel during removal
  with a disabled-cancelling state, still self-deletes after completion, and
  removes the install tree, shortcuts, ARP values and (in sandbox) the empty
  `HKCU\Software\xwi-sandbox\<hash>` chain including the shared root.
  Reinstalling re-journals existing app folders and re-creates the ARP key so
  uninstall leaves no empty directories or stale values behind.
