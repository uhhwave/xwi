# xWI Studio

Studio is the project workshop for xWI: a Tauri 2 desktop shell with a plain
HTML/CSS/JS frontend (no bundler, no framework, no external fonts) and a Rust
backend that reuses `xwi-format` to read, validate and write projects.

> **WebView2 carve-out.** Studio is a development tool and uses the system
> WebView2 runtime through Tauri. The installer runtime itself (`engine/rt`,
> `stubs/stub-x64.exe`) stays a native Direct2D/DirectWrite/D3D11 engine with
> no WebView2 dependency and is never bundled with Studio's web assets.

## Build and run

```powershell
# from the repo root
cargo build --release --manifest-path studio\src-tauri\Cargo.toml

# launch against a project (optional; without it use Open project in the UI)
target\release\xwi.exe studio --project specs\golden\sample
# or start the Tauri exe directly with XWI_STUDIO_PROJECT set
studio\src-tauri\target\release\xwi-studio-app.exe
```

`xwi studio [--project <dir>]` looks for `xwi-studio-app.exe` next to the `xwi`
exe (walking up the tree) or under `studio\src-tauri\target\{release,debug}`.
Develop with `npm run dev` from `studio/` (Tauri CLI) if you prefer hot
reload of the frontend assets.

Backend unit tests:

```powershell
cargo test --release --manifest-path studio\src-tauri\Cargo.toml
```

## Environment

| Variable | Purpose |
|---|---|
| `XWI_STUDIO_PROJECT` | Project folder to open on launch (set by `xwi studio --project`, or set `XWI_STUDIO_DEFAULT_PROJECT` in `frontend/config.js`). |
| `XWI_EXE` | Path to the `xwi.exe` CLI used by the Build tab. Default: `xwi.exe` next to/above the Studio executable, then `target\release\xwi.exe` or `target\debug\xwi.exe`, then `PATH`. |
| `XWI_STUB` | Engine stub used by previews and builds. Default: `stubs\stub-x64.exe` found upward from the Studio executable or project folder, or `engine\build-win\Release\xwi_rt.exe`. |

## What it does

Studio opens in **Friendly** mode by default: plain-language navigation
(`Basics`, `Look & feel`, `Text`, `Screens`, `Build & test`), numbered
sidebar steps, a **Guided setup** bar pinned under every page (`Step N of 5`
with Back / Next buttons), short explanations on every tab, and only the
controls most projects need. Switch to **Expert** in the sidebar for technical
labels (`Project`, `Appearance`, `Strings`, `Scenes`, `Build`), raw TOML keys,
advanced packaging/theme/motion fields, custom string keys and raw scene rules.
Both modes edit the same project data and validate with the same rules; the
topbar `?` button lists the keyboard shortcuts.

### New installer setup wizard

The welcome screen leads with **Create a new installer**, a four-step,
plain-language wizard (`Name it` → `Files & place` → `Pick a look` → `Create`)
that scaffolds a complete, valid project and opens it in Studio:

- **Name it** — app name, version (default `1.0.0`), optional publisher, with
  a live title-card preview.
- **Files & place** — optional **App files folder** (browse or paste a path;
  its contents are copied into the new `payload/` folder), optional launch
  file (auto-detects the `<name>.exe` or the only top-level `.exe`), install
  scope (`Just me` per-user, no admin prompt, or `Everyone on this PC`), install
  folder (defaults to `${LOCALAPPDATA}\Programs\<name>` or
  `${PROGRAMFILES}\<name>`), Start menu / Desktop shortcut toggles, and
  **Installation style** (`Step-by-step` / `Drag to install` / `Classic
  wizard`) with optional drag-feel overrides (icon size, motion amount, arrow
  style, big title).
- **Pick a look** - the full style gallery (43 curated design directions in
  six collections — Native, Print, Nordic, Studio dark, Character, Y2K — plus any
  presets you saved under Mine, six
  favorites shown first with **Show all styles**), each card a miniature of the
  real installer look. Beside it, a **Live preview** renders your actual draft
  through the real stub (`preview_wizard`, nothing written to your chosen
  folder) with style-aware scene toggles (Welcome / Options / Finish for
  classic, plus Customize for step-by-step, or the drag poster). An accent color picker
  and **Use style default** sit under the gallery.
- **Create** - save location (prefilled with Documents, editable or browsable)
  and project folder name, with a plain-language summary of everything that
  will be created (including the chosen recipe).
- **Recipes** - on step one, four one-click starting points from
  `wizard_recipes`: **Standard app** (neutral, Start menu), **Game launcher**
  (aurora, desktop shortcut), **No-admin utility** (graphite, per-user), and
  **System-aware app** (ocean light/dark, follows Windows). Choosing a recipe
  fills the editable scope, shortcuts, style and accent fields; the recipe id
  is sent with `create_project` and validated there.

The `create_project` backend command validates the scaffolded manifest, theme
and starter `en-US` locale in memory with the real `xwi-format` validators
before writing anything, then writes `xwi.toml`, `assets/theme.toml`,
`locales/en-US.toml` (all required keys plus the optional runtime strings),
`.github/workflows/build.yml`, creates `payload/` (copying the chosen source
tree, skipping symlinks) and re-reads the finished folder through `load_project`.
It refuses existing target folders, unsafe/reserved folder names, a payload
source that contains the new project folder, bad versions/accents/presets/
recipes, and rolls the new folder back on any failure. In Friendly mode the
raw App ID is hidden and auto-derived (`com.example.<slug>`) from the app name.

Studio's own look is independent of the installer theme: the **App look**
swatches in the sidebar switch between four Studio themes — `Midnight`,
`Daylight`, `Blossom` and `Forest`. Mode and Studio theme are saved in
`localStorage` under `xwi.studio.prefs.v1` (`{ "friendly": true,
"studioTheme": "midnight" }`) and restored on launch.

- **Basics (Project)** — `xwi.toml` manifest, install layout, payload folder,
  icon, shortcuts (with optional user toggles), **License agreement** (optional text file or inline terms,
  shown as a real scene 2 preview), **Before installing** (minimum Windows build + prerequisite
  commands), **File types** (associations with `verb = command` lines),
  **System variables** (environment variables and PATH append) and
  **After installing** (run-after command with optional prompt), **How setup
  looks** (presentation style switcher, `[ui] drag_window` for drag style),
  and **Optional parts** / **Components** (`[[components]]` file groups behind
  Customize toggles in pkg style), plus archive mode/slice size and signing
  profile. Payload/icon pickers are native
  folder/file dialogs; paths are stored project-relative. Command fields accept
  `${INSTALLDIR}` for the resolved install folder.
  Friendly mode keeps name, publisher, install scope/folder, app files and
  shortcuts in view, shows a project summary card with **Where to next?**
  quick tiles into the other tabs, and auto-derives the hidden App ID from the
  app name (`com.example.<slug>`); Expert adds raw keys, app ID, archive
  mode/slice size, signing profile, icon resource id and output name.
- **Look & feel (Appearance)** - full theme surface: a **Design your look**
  card mixing composition (`editorial`, `floating-card`, `band`, `luna-rail`, `aqua-sheet`, `candy-shell`), material
  (`mica`, `paper`, `frosted`, `ink`, `soft-card`, `flat`, `aqua`, `luna`, `candy`,
  `chrome`, `cyber`, `sticker`), type voice
  (`system-ui`, `editorial-serif`, `mono`, `condensed`, `humanist`) and
  readable install pacing (`min_install_ms`, default 1400 ms), plus a
  taste-constrained **Surprise me** and **Save this look as my preset**
  (`%APPDATA%\xwi\presets\`), the collection/brightness filtered style gallery
  (43 directions grouped into Light and Dark styles, resolved with the
  real theme engine via the `theme_presets` / `custom_presets` commands, so
  palette swatches and miniature thumbnails cannot drift from what the
  runtime draws), semantic
  colors with pickers and `{palette.name}` / `system` tokens, named palette,
  light/dark variant overrides, typography, spacing, shape, motion (including
  `hover_ms`, `press_ms`, `stagger_ms`, `progress_ms` and `progress_curve`,
  with all five curve names), components, window chrome and layout flags.
  **Branding images** accepts a logo (≤ 1 MiB) and hero backdrop (≤ 4 MiB):
  edit the theme-relative path, click **Import** / **Choose logo…** to copy a
  PNG/JPEG/BMP/GIF into `<theme dir>/assets/` and set the field, or drop an
  image file from Explorer directly onto the Logo or Hero zone (native Tauri
  drag-drop highlights the zone under the pointer). With a logo set, **Match
  accent to logo** (`Use logo color` in Expert) samples the decoded image on a
  canvas (`branding_image_data_url`), picks the dominant saturated hue, sets
  `color.accent` / `color.on_accent` (plus the light/dark variant accents when
  the theme has them) with a contrast-safe foreground, and refreshes the
  preview; monochrome logos get a plain-language notice instead. A slider and
  numeric field control `hero_opacity`. Effective values come from the real
  resolver; overridden fields are marked and can be reset to the preset
  default. The **Drag feel** card exposes every `[drag]` token once the
  project uses drag style. Friendly mode shows visual preset cards, the four main colors,
  branding and the finishing-touch toggles; Expert adds the full token matrix. A sticky **Live preview** card captures the selected scene
  of the active style (windows 1/3/4/5/8, pkg 1/3/10/4/5/8, drag 11/4/5/8,
  plus 2 with a license) at 96/120/144/192 DPI from the real stub with the in-memory
  theme and staged branding images. Preview failures show inline in the card
  with a **Try again** button. **QA sheet** renders every plan scene at the
  current DPI into one PNG contact sheet in a wide dialog, with **Save PNG...**
  to write it to disk (`contact_sheet` / `save_contact_sheet` backend commands).
- **Text (Strings)** - locale files under `ui.locales`, add/remove locales
  (copying the default locale so key sets match), missing-required-key
  shortcuts, prefix-grouped string rows, filter, and custom dotted keys.
  Friendly mode labels each string in plain language and hides raw keys in
  tooltips; Expert shows the raw key, add-custom-key and remove controls.
- **Screens (Scenes)** - per-scene tabs for the five overridable built-in
  scenes (`1` welcome, `3` options, `4` progress, `5` finish, `8` failure).
  View the built-in definition, **Customize scene** to copy it into
  `xwi.toml`, then edit layout and ordered elements (kind, locale key, bind,
  action, style). Reorder with the row grip (pointer-based, so it coexists with
  native file drops) or with the up/down buttons. Friendly mode shows each
  element as type / text shown (previewed) / when clicked; Expert exposes
  bind, style, raw keys and raw scene rules.
- **Build & test (Build)** — runs the real CLI against the saved project and
  captures output and exit code: `xwi build --manifest xwi.toml --no-sign
  [--out <dir>]`, `xwi test`, `xwi doctor`, `xwi verify <latest build>`. The
  output folder is remembered in `localStorage`. **Reveal build** opens
  Explorer at the exe. Friendly mode presents these as plain-language action
  tiles with a short guide; Expert keeps the command-line descriptions.

## Validation and saving

Every edit is validated in memory by serializing the `ProjectData` (with TOML
float/integer normalization) and running the same `xwi-format` manifest,
theme and locale validators as `xwi build`. Problems show in the topbar pill,
the validation banner and on the affected fields before saving; a failing
project cannot be saved. Saving is atomic: files are written to temporary
siblings and renamed, and stale `<locale>.toml` files for removed locales are
deleted. Unsafe relative `ui.theme` / `ui.locales` paths are rejected. Save
conflicts are detected with a fingerprint of the on-disk TOML files
(`disk_hash`, refreshed by `project_hash` after each save): if another editor
changed the project, Studio shows a dialog offering **Overwrite files** or
**Reload from disk** instead of clobbering the other changes. Saving twice in a
row from the same in-memory state still succeeds.

All child processes (the stub preview and `xwi` CLI runs in the Build tab) are
spawned with `CREATE_NO_WINDOW`, so no console windows flash. Preview capture
creates no window at all: the stub runs with `--snapshot <file.bmp>`, renders
one offscreen frame of the selected scene through a Direct2D DC render target
into a DIB, and exits; the Studio process decodes the BMP, crops the 34-DIP
self-drawn caption and encodes a PNG in Rust. No PowerShell script, capture
helper or window automation is involved; the only child process is the stub.

The frontend keeps an in-memory snapshot history: **Undo** / **Redo** in the
topbar (up to 80 steps, typing bursts folded into one step). Saving or opening
a project resets the baseline.

## Shortcuts

| Keys | Action |
|---|---|
| `Ctrl+1` … `Ctrl+5` | Switch tab (Basics, Look & feel, Text, Screens, Build & test; Expert shows them as Project, Appearance, Strings, Scenes, Build) |
| `Ctrl+S` | Save and validate |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / redo the last project edit |
| `Ctrl+O` | Open another project (dirty guard prompts to save/discard) |
| `F5` | Refresh preview (Look & feel / Appearance) or re-validate (other tabs) |
| `Esc` | Close the active dialog |

The topbar `?` button opens a shortcut help dialog.

Closing the window with unsaved edits emits `xwi://close-requested` from the
Rust side and the UI asks to save, discard or cancel; the window is only
closed through the `confirm_close` command.

## Backend commands

`studio\src-tauri\src\lib.rs` exposes: `initial_project`, `studio_schema`,
`scene_defaults`, `theme_presets`, `wizard_recipes`, `read_project`,
`create_project`, `preview_wizard`, `validate_project`, `write_project`,
`project_hash`, `theme_summary`, `branding_image_data_url`,
`import_branding_image`, `run_xwi`, `preview`, `contact_sheet`,
`save_contact_sheet`, `pick_folder`, `default_parent_dir`, `pick_file`,
`open_path`, `set_dirty`, `confirm_close`.
`theme_presets` resolves every shipped preset through `xwi-format` for the
gallery (`id`, `title`, `hint`, `brightness`, resolved `colors`).
`wizard_recipes` returns the four wizard starting points (scope, preset and
shortcut defaults). `create_project` and `preview_wizard` share one validator
(`prepare_project`) for the wizard draft; `preview_wizard` renders that draft
through the real stub in a temp folder without touching the chosen save
location. `branding_image_data_url` returns the embedded logo/hero as a data
URL for canvas color sampling. `default_parent_dir` returns the user's
Documents folder (falling back to the home folder) to prefill the setup
wizard's save location. Preview staging copies referenced branding files into
the temp staging tree and leaves the real project untouched;
`import_branding_image` validates size and magic bytes and writes into
`<theme dir>/assets/` with a sanitized file name. Preview staging,
`--snapshot` BMP decoding and caption crop/PNG encoding live in
`src\capture.rs`; the staged copy is always a temp directory and the real
project payload is never written.

The CSP in `tauri.conf.json` is strict (`default-src 'self'`, scripts only
from self, `connect-src 'self' ipc: http://ipc.localhost`); `withGlobalTauri`
is enabled so the frontend uses `window.__TAURI__` globals.

## Limits

- Signing needs a real certificate/profile; the unsigned build path is the
  default in Studio (`--no-sign`).
- Native Tauri file drops require `dragDropEnabled` to stay at its default
  `true`; WebView2 then does not deliver HTML5 drag-and-drop, which is why
  scene element reordering uses pointer events on the row handle instead.
- Preview needs `stubs\stub-x64.exe` (or `XWI_STUB` pointing at a built
  `xwi_rt.exe` with `--snapshot` support) and runs the real stub as a
  short-lived child process in offscreen snapshot mode; no window is created or
  shown. The rendered frame is opaque (the DWM/Mica backdrop is not visible
  offscreen), resolved at 96 DPI, and captures the steady frame: motion
  animations are a runtime-only effect not represented in preview BMPs.
  Branding images do appear in previews (WIC-decoded by the stub).
- Hiding Studio cannot hide the engine's own pending human visual checks —
  see `AGENTS.md`.
