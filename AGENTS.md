# AGENTS.md — working in the xWI repo

xWI is a Windows setup maker: a tiny native installer runtime (custom
Direct2D / DirectWrite / D3D11, no WebView2) driven by a binary plan that the
Rust maker `xwi` compiles from `xwi.toml` + theme + locales + payload.

**v1 scope is install + uninstall + signing.** Studio (`studio/`) is the
in-repo project editor: Tauri desktop shell + plain ES-module frontend. The
setup runtime stays tiny native D2D/D3D11 with inbox DLLs only.

**Product plan (2026-12-21) — compete on finished result, not feature count:**
the competitor (Advanced Installer) sells an enterprise tree with 30+ static
themes; we sell a gorgeous installer in four clicks with real runtime
previews. Roadmap, in order:

- **v1.1 Showcase (done):** curated theme gallery in `theme.rs` as data
  (`neutral`, `quiet-dark`, `vivid` + new presets, each validated with
  light/dark variants), live mini-previews + real runtime previews in the
  wizard and Appearance, wizard recipes (Standard app / Game launcher /
  No-admin utility / System-aware app) that prefill plain fields, logo accent
  color extraction, and a short docs comparison page.
- **v1.2 Parity-lite (done):** launch conditions (minimum Windows build
  preflight via `RtlGetVersion`, optional meta tag 13), optional prerequisite
  command (`PREREQ` op 9), run-after-install command (`RUN_ON_FINISH` op 10)
  and file associations (`ASSOC` op 7), all surfaced as plain Studio cards on
  Basics.
- **v1.3 Installer completeness (current):** optional license/EULA screen
  (`[license]` → plan meta tag 14 + scene 2), runtime option toggles, env vars,
  reboot prompt, progress detail, language picker, repair, and the
  `app.update_manifest` check-and-link on Finish.

**Explicit non-goals** (do not start unless asked): MSI/MSIX authoring,
services, COM/ActiveX, SQL/IIS/ODBC, merge modules, a WebView2/Tauri installer
runtime, ARM64 stubs, RTL/CJK shaping. Delta updates stay out of v1; the
update feed is a check-and-link, not a patcher.

## Read first

| Document | What it covers |
|---|---|
| [`README.md`](README.md) | Product summary, commands, layout, tests |
| [`specs/README.md`](specs/README.md) | Ground rules and conformance model |
| [`specs/plan-format.md`](specs/plan-format.md) | Binary plan: header, ops, scenes, theme TLV, locales, actions, binds |
| [`specs/archive.md`](specs/archive.md) | Single overlay and sliced (`Setup-N.bin`) archive formats |
| [`specs/manifest.md`](specs/manifest.md) | `xwi.toml`, theme TOML, locale TOML, built-in scenes, required string keys |
| [`specs/build-and-sign.md`](specs/build-and-sign.md) | Fixed build/sign order, separate signed uninstaller, `unins000.dat`, signing profiles |
| [`specs/cli.md`](specs/cli.md) | Commands, flags, env overrides, exit codes, runtime flags |
| [`engine/spike_a/RESULTS.md`](engine/spike_a/RESULTS.md) | Spike A: first-frame budget and Mica/backdrop measurements |
| [`stubs/README.md`](stubs/README.md) | What the stub is and how to rebuild it |

Update the relevant spec **in the same change** whenever behavior, a format,
the CLI, or a UI string key changes.

## Hard rules

1. **Rust writes, C++ reads.** There is no shared source between `crates/`
   and `engine/rt`. The Rust maker produces every byte of the plan, archive,
   and patched binaries; the C++ runtime only interprets them. Enforce the
   contract with specs + golden fixtures (`specs/golden/`), `xwi verify`, and
   the runtime `--selftest`.
2. **Unknown TOML keys are errors.** Manifest/theme/locale validation exits
   `2` and names the file, TOML key path, and rule. Don't silently ignore
   typos.
3. **Format versioning:** adding a field is a minor bump (older readers skip
   unknown tags); changing an existing field's meaning is a major bump (readers
   refuse). All numbers little-endian, packed, no implicit padding, lengths
   bounds-checked before use.
4. **Never modify a signed binary.** `unins000.exe` is patched and signed as a
   separate binary, then packed into the archive. `setup.exe` is signed
   **last**, after the payload overlay is appended. Build order:
   patch unins → sign unins → verify → pack archive → patch setup stub +
   append overlay → sign setup → verify → write `.sha256`.
5. **No AV-hostile or heavyweight tricks:** no WebView2, no `%TEMP%` DLL
   drops, no UPX/packers, no embedded compressed PE stubs inside another exe.
   The engine is statically linked (`/MT`) and depends only on inbox Windows
   DLLs (d2d1, dwrite, dwmapi, windowscodecs, user32, gdi32, ole32, shell32,
   advapi32, kernel32).
6. **Signatures at startup:** no synchronous `WinVerifyTrust` on the UI
   startup path. Integrity during extraction is BLAKE3/SHA-256 as specified.
7. **No hand edits to golden bytes.** Regenerate with
   `XWI_UPDATE_GOLDENS=1` only for an intentional change and inspect the diff.

## Repo map

| Path | Contents |
|---|---|
| `crates/xwi-format/src/` | `manifest.rs` (TOML schema + validation), `theme.rs`, `locale.rs`, `plan.rs` (keys, action/bind/theme constants, plan codec), `compile.rs` (manifest → plan; built-in scenes), `archive.rs` (single + sliced), `pe.rs` (pure-Rust PE resource patching), `dat.rs` (`unins000.dat`), `index.rs`, `verify.rs`, `paths.rs`, `wire.rs`, `error.rs` |
| `crates/xwi/src/` | `main.rs` (clap CLI + signing plumbing), `build.rs`, `devcmd.rs`, `newcmd.rs`, `testcmd.rs`, `doctor.rs`, `crates/xwi/tests/cli.rs` |
| `crates/xwi-sign/src/` | Profiles (`command`, `artifact-signing`, `none`), template expansion, verification via signtool |
| `studio/` | Full project Studio: Tauri 2 desktop app, plain ES-module CSS/JS frontend in `frontend/`, Rust commands in `src-tauri/`, in-memory validation, v1.1 showcase (13-preset gallery via `theme_presets`, wizard recipes via `wizard_recipes`, real runtime wizard live preview via `preview_wizard`, logo accent extraction via `branding_image_data_url`), `create_project` new-installer setup wizard (`frontend/setup.js`), branding image import/staging, undo/redo, pointer scene reorder, and offscreen `--snapshot` preview decode/PNG encode in `src-tauri/src/capture.rs` |
| `docs/compare.md` | Short honest comparison vs enterprise installer suites, linked from `README.md` |
| `engine/rt/` | C++23 runtime: `main.cpp` (args, mode dispatch), `ui.cpp`/`ui.h` (almost all UI + Mica + WIC branding + motion/keyboard + folder picker + first-frame timing), `install.cpp` (WAL, extract, rollback, uninstall), `archive.cpp`, `dat.cpp`, `plan.cpp`/`plan.h`, `common.cpp` |
| `engine/spike_a/` | Measurement prototype, `RESULTS.md`, `bench.ps1`, `capture.ps1` |
| `engine/third_party/zstd/` | Vendored zstd 1.6.0 decoder subset |
| `stubs/stub-x64.exe` | Built engine stub that `xwi build` patches (not embedded in `xwi`) |
| `specs/golden/` | Fixture project (`sample/`) and golden bytes (`expected.plan`, `.index`, `.blocks`, `.footer`) |
| `scripts/build-stub.ps1` | Configure + build `xwi_rt` and install it as `stubs/stub-x64.exe` |
| `engine/build-win/` | Local CMake build tree (gitignored; not committed) |
| `dump/`, `xwi-dump.txt`, `dump-repo.ps1` | Snapshot helpers for sharing the repo with other agents; not product code |

## Commands (PowerShell, from repo root)

Git: the repo was initialized on `main` (initial commit 2026-12-21).
`.gitignore` excludes `/target`, `/engine/build-win`, `/dist`, `/artifacts`,
`/dump`, `/xwi-dump.txt`, `/spike-a-result.json`, `studio/node_modules`,
`studio/src-tauri/target` and `studio/src-tauri/gen`. Commit after a verified
change; never commit scratch projects or build output.

### Rust side

```powershell
cargo test --workspace
cargo run -q -p xwi -- test --manifest specs\golden\sample\xwi.toml   # build fixture -> sandbox install/uninstall through the real stub
cargo run -q -p xwi -- dev  --manifest specs\golden\sample\xwi.toml   # live preview (add --no-watch to avoid the watcher)
cargo run -q -p xwi -- build --manifest specs\golden\sample\xwi.toml --no-sign --out $env:TEMP\xwi-out
cargo run -q -p xwi -- verify $env:TEMP\xwi-out\AcmeStudio-Setup-1.4.0.exe
```

Golden fixtures (only after an intentional format change; confirm
`expected.blocks/index/footer` didn't change when only the plan should move):

```powershell
$env:XWI_UPDATE_GOLDENS='1'; cargo test -p xwi-format --test goldens; Remove-Item Env:\XWI_UPDATE_GOLDENS
```

### Studio (`studio/`)

Studio is a separate Cargo workspace (edition 2024) with a plain ES-module
frontend (no bundler, no external fonts, strict CSP). Its backend stages the
in-memory project in a temp dir, validates with the real `xwi-format`
validators before any disk write, and previews by running the real stub with
`--snapshot <file.bmp>` (offscreen Direct2D DC render target, no window created
or shown; optional `--snapshot-dpi` selected by the frontend at
96/120/144/192), then decoding the BMP in Rust, cropping the 34-DIP self-drawn
caption and encoding a PNG (using the compiled theme width, so drag's
640x480 default crops correctly). `contact_sheet`/`save_contact_sheet` render
every scene in the compiled plan's order (windows/pkg/drag, plus license) into
one PNG; Basics switches `[ui] style`, `[ui] drag_window` and
`[[components]]`; `write_project` rejects saves when the on-disk TOML
fingerprint (`disk_hash`) changed outside Studio unless the frontend clears it
for **Overwrite files**. Every child process is spawned with
`CREATE_NO_WINDOW`; no PowerShell or capture helper is used. `studio/README.md`
documents the tabs, keyboard shortcuts, backend commands and env vars
(`XWI_STUDIO_PROJECT`, `XWI_STUDIO_DEFAULT_PROJECT`, `XWI_STUDIO_DEFAULT_TAB`,
`XWI_STUB`, `XWI_EXE`). Preview staging copies referenced `[branding]` images
into the temp staging tree and never writes the real project; the frontend
also provides topbar undo/redo and pointer-based scene element reordering.
Studio opens in **Friendly** mode (`state.friendly` default true): plain
labels (`Basics`, `Look & feel`, `Text`, `Screens`, `Build & test`), guidance
copy, numbered sidebar steps, a guided setup bar under every tab (`Step N of 5`
with Back / Next buttons), **Where to next?** quick tiles on Basics, and
primary controls only; **Expert** switches labels back
(`Project`/`Appearance`/`Strings`/`Scenes`/`Build`) and reveals `.expert-only`
raw TOML keys and advanced fields. Friendly mode hides the raw App ID and
auto-derives `com.example.<slug>` from the app name. The welcome screen leads
with **Create a new installer**, a four-step wizard (`Name it`, `Files &
place`, `Pick a look`, `Create` in `frontend/setup.js`) that calls the
`create_project` backend command: it scaffolds `xwi.toml`,
`assets/theme.toml`, a starter `en-US` locale (every `keys::REQUIRED` key plus
the optional runtime strings), `.github/workflows/build.yml` and `payload/`
(copying an optional source folder, skipping symlinks), validates the scaffold
in memory with `serialize_and_validate` and `load_project` before/after
writing, rejects existing target folders, unsafe/reserved folder names, a
payload source containing the target and bad version/accent/preset, and rolls
the new folder back on failure. `default_parent_dir` prefills the wizard's save
location with Documents. **v1.1 Showcase:** the wizard's step 1 has four recipe
cards (`standard`, `game`, `utility`, `system-aware`) that prefill scope,
shortcuts, style and accent (backend validates the recipe id only; recipe
scaffolding stays `standard`), step 3 shows the 13-style gallery beside a
**real-stub live preview** (`preview_wizard`, temp dir, never writes the chosen
location) with Welcome/Options/Finish toggles, a debounced re-render on
preset/accent change, six featured styles plus "Show all 13 styles", the
Appearance tab groups all 13 resolved presets into Light/Dark styles from
`theme_presets`, and the logo zone has **Match accent to logo** which samples
the logo on canvas, picks the dominant saturated hue, sets contrast-safe
`color.accent`/`on_accent` plus light/dark variants, refreshes the preview and
shows a toast (monochrome logos get a notice). `branding_image_data_url`
returns the staged logo/hero as a data URL for sampling. Studio's own UI
themes (`midnight`, `daylight`,
`blossom`, `forest`, applied via
`document.documentElement.dataset.studioTheme`) are independent of the
installer theme; both prefs live in `localStorage` under
`xwi.studio.prefs.v1`. Keep new controls marked friendly/expert and themed
with CSS variables.

```powershell
cargo test --release --manifest-path studio\src-tauri\Cargo.toml
cargo build --release --manifest-path studio\src-tauri\Cargo.toml
```

### C++ engine / stub

```powershell
# Incremental target build (fastest once engine/build-win is configured), then install the stub:
cmake --build engine/build-win --config Release --target xwi_rt
Copy-Item engine\build-win\Release\xwi_rt.exe stubs\stub-x64.exe -Force

# Full reconfigure + build + copy:
powershell -ExecutionPolicy Bypass -File scripts/build-stub.ps1
```

A clean or full build can take several minutes. Do not start a second build
while one is running, and always confirm the build finished before copying or
testing the stub. Runtime fixture selftest:

```powershell
engine\build-win\Release\xwi_rt.exe --selftest specs\golden
```

### Manual runtime checks that matter

- `xwi dev` compiles to `<temp>\plan.bin` and stages a **mirror** of the
  payload under `<temp>\root`, so the real `specs/golden/sample/payload` is
  never written. Never point dev preview or scripted clicks at the real
  payload; copy the project to `$env:TEMP` for install/uninstall experiments.
- Sandbox installs (`--root <dir>` without `--plan`) write the install tree
  to `<root>\install`, redirect registry to
  `HKCU\Software\xwi-sandbox\<hash>\...`, and put shortcuts under
  `<root>\shortcuts`. A clean uninstall removes the install tree, the
  sandbox registry key chain (including the empty shared
  `HKCU\Software\xwi-sandbox` root), and (after a short delay) itself. Check
  that no `HKCU\Software\xwi-sandbox` keys remain after uninstall tests.
- `HKCU\Software\xwi-sandbox\<hash>` uses the first 4 bytes of BLAKE3 over the lowercased
  `--root` path (`devcmd::sandbox_registry_key` matches
  `engine/rt/install.cpp` `sandbox_prefix`). `xwi dev` previews delete their
  staging tree and preview sandbox key on exit/reload; `xwi test` queries only
  the key for its own temp root, so an unrelated dev-preview key cannot make a
  test look dirty (or be masked by one).
- Runtime diagnostics: set `XWI_RT_LOG=<file>` or pass `/LOG=<file>`. The
  first-frame metric is logged as
  `ui: first frame presented <n> ms after entry` (measured from `wWinMain`
  entry via `ui_mark_entry()` to the first successful `EndDraw`). Do not add
  work before `ui_mark_entry()`.
- Built-in scene IDs: `1` welcome, `2` license (only when `[license]` is set),
  `3` options, `4` progress, `5` finish, `8` failure. `7` is the runtime-built
  uninstall scene. `--screen <id>` previews a scene.
- macOS-feel presentation styles (`[ui] style`, meta tag 16): `pkg` restyles
  scenes 1-4 with layout `4` (rail: left step rail + content), turns Options
  into the Destination page, and inserts scene `10` customize (component
  toggles derived from WRITE_FILE ops); `drag` replaces Welcome+Options with
  scene `11` (DMG poster canvas: full-bleed hero art or the accent
  spotlight, large title, app icon left, folder with alias badge right,
  curved artwork arrow, labels beneath, no wizard furniture or footer
  buttons; dropping the dragged icon
  on the folder — or clicking/activating it — installs, close/Esc cancels;
  live drag is pointer-only, unverified captively). Drag windows default to
  640x480 (preset-default 900x560 only) unless the theme sets
  `[layout] window` or `[ui] drag_window = [w, h]` overrides; the drag icon
  scales with theme `type.logo` (30pt = 128 DIP, clamped 72..180) or `[drag] icon_size`.
  The chase is a stiff sub-stepped spring clamped below the caption;
  magnetism/pulse/lift/tilt and arrow style come from `[drag]` tokens
  (tag 40, Studio exposes them all). `[[components]]` files carry WRITE_FILE tags 4/5
  (option_id + label, flag bit 2 = default on); off components are skipped
  unjournaled in install and repair, and silent installs honor `default_on`.
  Scene order in the plan is the runtime's navigation order. Studio's wizard
  has a style picker (backend validates `ui_style`; scaffold writes it only
  when non-windows) with style-aware live-preview scenes.
- `xwi verify` checks the PE, resources, plan, archive index, every block
  hash/size, and every slice file next to the exe (in sliced mode). It does
  **not** check Authenticode signatures — use
  `signtool verify /pa /all <file>` for that.

Runtime flags: `/S` silent, `/D=<dir>` install dir (last, unquoted),
`/LOG=<path>`, `/ALLUSERS`, `/CURRENTUSER`, `/NOLAUNCH`, `/NORESTART`;
internal/preview: `--plan <file> --root <dir>` (dev preview), `--root <dir>`
(sandbox), `--uninstall`, `--repair` (verify journaled files against the
archive and restore missing/corrupt ones; setup only — the uninstaller's
`--repair` opens the maintenance scene and delegates to a nearby Setup,
silent uninstaller `--repair /S` exits 3), `--no-shell` (skips optional
shell integration only; uninstaller self-delete still runs), `--screen <id>`,
`--snapshot <file.bmp>` (render one offscreen frame at 96 DPI, no window,
then exit), `--selftest <dir>`.

**Design system & pacing:** 43 curated presets live in `theme.rs`
(`PRESET_NAMES` + `CURATED_PRESETS`); the 30 newer directions are standalone
TOML files in `crates/xwi-format/src/presets/` (one file + one id adds a
direction, all contrast-validated), including the `Y2K` collection (`aqua`,
`luna`, `bondi`, `chrome-y2k`, `cyber-y2k`, `millennium`) built on Aqua
pinstripe/sampled Safari ramps, XP Luna gradient rail, Bondi candy halo,
brushed chrome, cyber grid/scanlines and holographic sticker materials.
`[design]` (theme tag 41)
carries orthogonal `composition` / `material` / `type_voice` axes plus
`min_install_ms` (default 1400) and `min_stage_ms` (default 300) readable
install pacing — cancellable pre-commit waits in `install.cpp`, skipped by
`/S`. Studio's Appearance tab mixes axes, filters collections, saves custom
presets in `%APPDATA%\xwi\presets\`, and offers a taste-constrained randomizer.

## When you change something

### A UI string key (built-in scene)

Required keys live in several places and must stay in lockstep:

1. `crates/xwi-format/src/plan.rs`: add a `keys::*` constant and put it in
   `keys::REQUIRED` (ID is derived from the key name via BLAKE3; never hand
   assign IDs).
2. `crates/xwi-format/src/compile.rs`: reference it in `build_scenes()` if a
   built-in scene uses it.
3. `specs/golden/sample/locales/en-US.toml` and `de-DE.toml`: every locale
   must define the **same key set**.
4. `crates/xwi/src/newcmd.rs`: `locale_strings()` so `xwi new` projects
   validate.
5. `specs/manifest.md` (scene table + required key list) and, if the wire
   behavior changes, `specs/plan-format.md`.
6. `engine/rt/plan.h` `namespace keys` + `engine/rt/ui.cpp` if the runtime
   looks the key up (include an English fallback so older plans still show
   text).
7. Regenerate goldens (expected.plan changes) and run all tests below.
8. Rebuild `stubs/stub-x64.exe` if runtime code changed.

The picker title is `options.browse_title` (runtime `lookup_key`, English
fallback). The Browse button is `options.browse` rendered inside the
install-location field; the footer order is Back / Cancel / Install.

### Runtime UI (`engine/rt/ui.cpp`)

- `App` state: `installDir` is what the location field shows and what gets
  installed. In Browse, the picked folder gets `installFolderName` (the leaf
  of the default install dir) appended unless its leaf already matches
  case-insensitively (`D:\Apps` → `D:\Apps\Acme Studio`; `D:\` →
  `D:\Acme Studio`; `D:\Apps\Acme Studio` stays as-is).
- `accent = "system"` compiles to the sentinel `Rgba(0,0,0,0)`; runtime
  `build_palette()` resolves it with forced alpha 1.0, `#0078D4` fallback,
  luminance-picked `onAccent`, and re-resolves on `WM_SETTINGCHANGE` /
  `WM_THEMECHANGED`.
- Mica: `useMica && active` only; `DwmSetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)`
  + `DwmExtendFrameIntoClientArea(-1)` in `apply_dwm()`. Inactive and
  non-Mica/high-contrast cases draw the opaque solid fallback. Logs include
  `ui: dwm build=... supported=... useMica=... active=... theme.backdrop=...
  requested=... hr=...`.
- Caption buttons, folder icon, and Finish/Failure medallions are vector
  strokes/shapes; don't reintroduce icon-font glyph dependencies for them.
- Branding images (`[branding]` -> plan tags 37-39): `load_branding_images()`
  creates a WIC factory (`windowscodecs`) and decodes raw PNG/JPEG/BMP/GIF
  bytes via `decode_wic_bitmap()` into premultiplied `logoBitmap` /
  `heroBitmap`. The hero is cover-fitted across the window and multiplied by
  `hero_opacity` (skipped in high contrast); the logo aspect-fits into the
  brand slot in place of the vector letter mark. Decode failure logs
  `branding ... failed` and leaves the vector fallback. `discard_device()`
  resets `g.wic` and the bitmaps; always call it before `CoUninitialize()`
  (snapshot returns and after the message loop) or the global `g` destructor
  tears WIC down after COM uninit and crashes/hangs on exit.
- Motion extras (tag 36): `hover_ms`/`press_ms` smooth hover and press,
  `stagger_ms` delays each element's entrance (`0` disables), and
  `progress_ms`/`progress_curve` drive progress when the curve is not `spring`
  (spring keeps the ODE using tags 24-25). `curve_ease()` handles all five
  curve IDs. Keyboard `Tab`/`Shift+Tab` moves focus (skips tooltip anchors),
  `Enter`/`Space` activates, `Esc` closes. Reduced motion snaps animations to
  final state; `--snapshot` forces `sceneT=1` and renders the steady frame.
- `build-single`/`xwi build` tests never touch the repo payload; the only
  files that should be in `specs/golden/sample/payload` are
  `AcmeStudio.exe`, `bin/tool.dll`, `docs/readme.txt`, `docs/deep/notes.txt`.

### Adding signing behavior

Profiles live in `~/.config/xwi/sign.toml` (`XWI_SIGN_CONFIG` overrides the
path). `XWI_SIGN_COMMAND` is a one-off `command` template (`%FILE%`, `%CERT%`,
`%PASS%`); `XWI_SIGNTOOL` selects the signtool binary used for verification.
After signing, `xwi` always runs `signtool verify /pa /all`; a signature that
doesn't verify fails the build with exit `4`.

For a self-signed test, the cert must be trusted in Current User → Trusted
Root **before** building. In a non-interactive shell,
`Import-Certificate -CertStoreLocation Cert:\CurrentUser\Root` fails with
`UI is not allowed in this operation` (and writing the Root registry key by
hand is not honored), so do that step interactively or use a real cert.
Always remove the test certs and trust entries afterwards.

```powershell
$env:XWI_SIGNTOOL = '<path>\signtool.exe'
$env:XWI_SIGN_COMMAND = '"<path>\signtool.exe" sign /fd sha256 /sha1 <thumbprint> "%FILE%"'
cargo run -q -p xwi -- build --manifest specs\golden\sample\xwi.toml --out $env:TEMP\xwi-sign-check
```

`xwi build` signs the patched uninstaller first and `setup.exe` last; confirm
the extracted `<root>\install\unins000.exe` still passes
`signtool verify /pa /all` after a sandbox install.

### Sliced mode

`--sliced` or payloads over 2 GiB emit `Setup-1.bin`, `Setup-2.bin`, … next
to the exe. `--slice-size` minimum is `64M` (suffix `M`/`G`; `64K` is
rejected). `xwi verify` requires the sibling slice files. For a quick
multi-slice test, copy the sample project to a temp dir, add a ~70 MiB
incompressible random file under `payload/`, and build with
`--sliced --slice-size 64M`. Missing/corrupt slices must fail before any
install side effects: `xwi verify` exits `5`, silent runtime exits `3` with
the missing path in the log and no install dir created.

## Known state and traps

Last verified **2026-12-22** (local Windows 11 x64, 125% DPI, heavily loaded
desktop):

- `cargo test --workspace` green; `xwi test --manifest
  specs\golden\sample\xwi.toml` PASS for `per-user`, `reliability`,
  `parity-lite` and `license` with no leftover sandbox key; `xwi_rt.exe
  --selftest specs\golden` PASS (`expected.plan`, 9 ops, 5 scenes); fresh
  sample `xwi build --no-sign` + `xwi verify` PASS (stub 781,824);
  `stubs/stub-x64.exe` = **795,648 bytes** (inbox DLLs only, no VC
  runtime imports; rebuilt for v1.3 license + A2/A3/A6/B1 polish + repair
  + mac pkg/drag styles).
  Studio backend tests green (14
  tests, including gallery resolution, recipes, logo data URL and save
  conflict); frontend JS syntax-checked. Visual regression PASS for all 106
  committed baselines in `specs/visual/baselines/` (all 13 presets ×
  welcome/options/progress/finish/failure/maintenance, plus neutral extras,
  uninstaller scenes, neutral pkg/drag style scenes, and six curated
  design directions;
  `scripts/visual-regression.ps1`, also wired as a CI workflow). Parser hardening tests (random/truncated inputs, unsafe
  paths, `Restore` round trip) and libFuzzer targets under
  `crates/xwi-format/fuzz/` (plan, index, dat, pe) are in place.
  **Repair (2026-12-24):** `setup --repair` (silent or maintenance scene 6)
  verifies journaled files by BLAKE3 and re-extracts missing/corrupt ones,
  recreates missing shortcuts, and drops repair-time backups before commit;
  ARP now writes `ModifyPath` instead of `NoModify`/`NoRepair`; `xwi test`
  damages two files per case and asserts silent repair restores them.
  `xwi verify` now streams block/slice hashing without whole-file buffers,
  and `xwi doctor` warns/fails on signing-certificate expiry (<45 days /
  expired) for thumbprint profiles.
  **macOS-feel styles (2026-12-24):** `[ui] style = "pkg"` (rail layout,
  destination + customize scenes, `[[components]]` toggles) and `"drag"`
  (drag-the-icon scene 11, Install fallback) compile to meta tag 16 and
  scene order; `xwi test mac-modes` passes (pkg `default_on = false`
  component skipped silently, drag silent install/uninstall clean, scenes
  10/11 a11y probes); Studio wizard style picker + style-aware previews;
  `expected.plan` regenerated for the 14 new required keys (index/blocks/
  footer unchanged). Live pointer drag and the Studio wizard were not
  exercised captively (snapshot/a11y/silent paths are).
- **v1.1 Showcase (2026-12-21):** theme gallery, recipes, live wizard preview,
  logo accent matching. CDP E2E against the release Studio exe passed 17/17:
  four recipe cards; `game` recipe prefills `per-user`, Start menu off, desktop
  on; step 3 live preview is a real-stub 900x526 PNG (welcome -> Options scene
  toggle changes image); "Show all 13 styles"; Paper preset and accent
  `#7c3aed` re-render the preview; finish summary shows the recipe row; a taken
  folder shows the inline "already exists" error with the wizard still open;
  creating `Nebula Pad` opens the project with `preset = "paper"` and
  desktop-only shortcut; Appearance shows 13 grouped cards (LIGHT STYLES /
  DARK STYLES) and the 900x526 preview; typing a logo path enables **Match
  accent to logo**; clicking it turns accent `#7c3aed` into `#7028eb` with
  `on_accent = #FFFFFF`, toast "Accent matched to your logo", project still
  valid; Ctrl+S writes the logo and new accent to `assets/theme.toml`.
  Screenshots inspected: recipe step (`v11-01`), live look step with Aurora
  (`v11-02`), Paper + Options preview (`v11-05`), Appearance gallery
  (`v11-08`), logo accent result (`v11-09`) under the temp opencode dir; all
  look clean with no layer collisions. Not visually inspected: the remaining
  preset cards below the fold in Appearance, the monochrome-logo toast, every
  new preset rendered through the real runtime, live animation frame-by-frame,
  and dark-OS variant switching for the 10 new presets. `v11` scratch project
  was deleted after the run; no Studio process or sandbox key left behind.
- **v1.3 B1 Update feed (2026-12-22):** `xwi build --update-url <url>` writes
  `update.json` (`xwi-update-v1`: app_id, name, version, url, file_name,
  sha256, size, min_windows_build, help_url); `--update-manifest <path>`
  overrides the output. Finish adds a **Check for updates** button when
  `app.update_manifest` is set (short **Updates** label below 700 DIP), opening
  the URL via `ShellExecuteW` (check-and-link, no runtime updater). `--a11y-probe`
  now mirrors Finish/Failure steady state so contextual buttons are exposed.
  `xwi test update-feed` gates both; snapshots inspected at 900x560 and
  640x480; 25/25 visual regression PASS.
- **v1.3 A6 Language picker (2026-12-22):** multi-locale plans now select the
  locale matching `GetUserDefaultLocaleName` (exact tag, then primary language
  subtag) and render Language pills on Welcome (optional `common.language` key,
  English fallback), switching `g.locale` for all subsequent text; `--a11y-probe`
  prefixes `locale=<id>` and `xwi test language` gates the switch.
  `--snapshot-locale <id>` forces a locale; added `neutral-welcome-de` baseline
  (25 total) and updated the five Welcome baselines. Snapshots inspected in
  English/German at 900x560, 640x480 and high contrast.
- **v1.3 A3b Optional shortcut toggles (2026-12-22):** `[[shortcuts]]` gains
  `optional` and `default_on` (default `true`); SHORTCUT op 6 carries optional
  TLV tag 7 (`option_id`) and flag bit 1 (checked by default). Options shows
  checkboxes with optional `shortcut.start_menu` / `desktop` / `startup` labels
  (English fallbacks), the header summary counts only checked shortcuts, and
  unchecked shortcuts are skipped during install (silent installs honor
  `default_on`). Compact Options spacing at short window heights avoids
  overlap with the footer. Studio exposes both toggles; `xwi test parity-lite`
  verifies both default states and uninstall cleanup. Snapshots inspected at
  900x560 and 640x480, plus accessibility probe; CDP E2E 4/4 passed.
- **v1.3 A3a Environment variables (2026-12-22):** `[[environment]]`
  (name, value, `user`/`machine` scope, `append_path` for PATH, <= 16 entries)
  compiles to existing `ENV_SET` op 8 after files/shortcuts/associations and
  before `RUN_ON_FINISH`; `${INSTALLDIR}` expands in values. Journaled through
  `reg_set_journaled` so rollback/uninstall restore or delete values. Studio
  adds a System variables card (Friendly + Expert); `xwi test parity-lite`
  verifies expansion and removal in the sandbox registry. CDP E2E 4/4 passed
  with screenshots inspected in both modes; goldens and visual baselines
  unchanged.
- **v1.3 A2 Installer polish (2026-12-22):** optional meta tag 15 (`install_size`
  u64, emitted only when non-zero; `expected.plan` regenerated by +16 bytes,
  index/blocks/footer unchanged) drives a live "Needs X · Y free" line on
  Options; the extract loop reports per-file progress to the UI (current path +
  file percent above the cancel hint, overall ETA unchanged); a Finish
  **Restart now** button appears when a prerequisite returned its reboot code
  (suppressed by `/NORESTART`, sandbox and previews). Added `--snapshot-file`
  for deterministic progress-file snapshots. Five Options baselines updated;
  24/24 visual regression PASS; 900x560 and 640x480 snapshots inspected.
- **v1.3 License screen (2026-12-22):** `[license]` (`file` or inline `text`,
  mutually exclusive, UTF-8 ≤ 64 KiB, BOM/CRLF normalized) compiles to optional
  plan meta tag 14 plus scene 2 (bind `license`, optional `license.*` locale
  keys with English fallbacks so old locale files and goldens stay valid).
  The runtime renders clipped scrollable text with a proportional thumb (wheel,
  drag, Page Up/Down, arrows), an unchecked acceptance checkbox gating the
  primary "Accept & continue" button, `/S` implies acceptance, and the document
  is exposed in the MSAA description. Studio adds a License card on Basics (file
  picker or Expert inline text), scene 2 in Screens/Appearance previews and QA
  sheet, and stages the license file for live previews. `xwi test license`
  checks the accessibility gate; snapshots inspected at 900x560 and 640x480
  (fixed checkbox label wrapping at minimum size); CDP E2E passed 12/12 in
  Friendly and Expert with real-stub scene 2 PNG preview, and caught/fixed a
  duplicate Welcome pill in the scene/appearance pickers.
- **v1.2 Parity-lite (2026-12-22):** `[preflight].min_windows_build` (meta tag
  13, `RtlGetVersion`), `[[prerequisites]]` (op 9, preflight before any machine
  change), `[[associations]]` (op 7, HKCU\Software\Classes per-user / HKCR
  machine, journaled) and `[run_after]` (op 10, Finish with optional prompt);
  `${INSTALLDIR}` expands in command strings. `xwi test parity-lite` passes
  build-floor rejection, failing-prerequisite rejection, and association
  registration/removal. CDP E2E of the new Basics cards passed 8/8 in both
  Friendly and Expert: minimum Windows build select, add prerequisite with
  exit codes and reboot code, add association with `verb = command` lines,
  run-after command + prompt, validation "Valid"/"All good", Ctrl+S persisted
  all four sections to `xwi.toml`. Screenshots `v12-01`/`v12-02` inspected;
  fixed two real UX bugs found here (`reboot_code` string vs u32, overlapping
  Extension/ProgID fields). `run_after` prompt uses a native MessageBoxW and
  is skipped in silent mode, `/NOLAUNCH`, sandbox and dev previews.
- Studio preview verified earlier via CDP for the base flow: stub renders a
  900x560 BMP offscreen, Studio crops the caption to 900x526 and shows it as a
  PNG; the preview DPI buttons, QA contact sheet dialog, inline Try-again error
  panel and save-conflict dialog are exercised by backend tests only.
- Plan format is **v2** (clean break; v1 readers refuse it). Theme section adds
  tags 31-35 for variants, type sizes, layout flags and component geometry,
  plus optional tags 36-39 for motion extras and branding images/opacity
  (emitted only when non-default/non-empty, so themes without them keep the
  exact v2 byte layout; tag 40 carries the optional `[drag]` feel). `unins000.dat` v2 accepts override tags `1..=40`.
  `type.family` is now a string. Writer-side `PRESET_NAMES` in
  `crates/xwi-format/src/theme.rs` has 13 presets: `neutral`, `paper`, `mint`,
  `ocean`, `blossom`, `sunset` (light base, `[dark]` variant), `quiet-dark`,
  `midnight`, `forest`, `ember`, `graphite`, `aurora` (dark base, `[light]`
  variant) and single-palette `vivid`; `{token}` aliases and WCAG contrast
  checks live there too (each preset resolves and validates in
  `all_presets_resolve_and_pass_contrast`). The runtime consumes every token;
  the old gradient blooms, glossy button/tile and fixed type sizes are gone.
  Optional meta tags 11/12 carry `app.url` / `app.help_url` (emitted only when
  non-empty, so all goldens stay unchanged); optional tag 13 carries
  `preflight.min_windows_build` (emitted only when non-zero). `${INSTALLDIR}`
  expands in `ASSOC`, `PREREQ` and `RUN_ON_FINISH` command strings. Palette
  variants are opt-in per theme file (`has_light`/`has_dark` reset in `Theme::from_tokens` and
  `parse_theme`), so a single-palette theme such as light `vivid` keeps its
  palette on a dark-mode OS instead of borrowing a preset's dark variant.
- Installer/M1 UI + reliability state: preflight (path shape/write access/free
  space + inline Options errors), existing-install ARP detection/update
  notice, three-step progress with percent above the bar (or inside the ring)
  and explicit Cancel -> disabled "Cancelling and undoing changes..." rollback,
  Finish handoff (version, shared launch preference, Open folder), Failure
  Copy error details, ARP `EstimatedSize`/`InstallDate`/`URLInfoAbout`/
  `HelpLink`, DPI work-area fit, async branding decode/fade (snapshot decodes
  synchronously), snapshot QA flags (`--snapshot-dpi`, `--snapshot-size`
  640x480..4096x4096, `--snapshot-reduced-motion`, `--snapshot-high-contrast`,
  `--snapshot-progress STAGE:PERCENT[:C]`) and test hooks
  (`--cancel-after-progress`, `--crash-after-progress`). Reinstall/update
  fixes in `install.cpp`: pre-existing app-owned directories are re-journaled
  (install tree, payload parents, sandbox shortcut dirs) and the app ARP key
  is deleted/re-created so uninstall leaves no empty dirs or stale values.
  Newer additions: upgrade `Restore` journal entries (`.xwi-bak-<pid>` backups
  of replaced files/shortcuts and the previous `unins000.dat`) restored on
  rollback/committed cleanup; file-in-use preflight and actionable locked/
  disk-full/access-denied hints; byte-weighted progress with ETA; single-
  instance mutex; MSAA `IAccessible`/`WM_GETOBJECT` baseline with
  `--a11y-probe`; Failure **Open log**; version-aware update/downgrade copy;
  launch/Open-folder failure status; monitor-under-cursor placement and
  per-monitor DPI; Maximize blocked/removed; `--snapshot-dark`/`--snapshot-light`.
  `xwi test` reliability suite covers cancel at every install step, preflight
  conflict, install twice, uninstall cancel+resume, abrupt-exit journal
  recovery, upgrade backup/rollback restoring v1, locked launch/payload files,
  and the accessibility probe; URL/ARP values were also verified end-to-end
  from a temp project.
- Sample with the current stub builds at ~1.05 MB single-exe (1,052,185 bytes
  unsigned); `xwi test` fixture build was 1,102,550 bytes. Not a gate, just a
  sanity check. Stub gate: `< 2.5 MB`.
- **Unverified / open:**
  - v1.3 A6 gap: clicking a language pill in a live window was not exercised
    captively (auto-selection, forced locale, a11y probe and snapshots are).
  - v1.3 A2 gaps: the live per-file progress callback during a real UI
    extract and the Finish "Restart now" button (including actual reboot)
    were not exercised captively; their rendering is verified by deterministic
    snapshots (`--snapshot-file` / `--snapshot-progress`).
  - v1.3 license gaps: live checkbox click, mouse-wheel/drag scrolling and the
    `/S` acceptance path were not exercised captively (compile, snapshot,
    accessibility gate and Studio previews are verified).
  - v1.2 UI/runtime gaps: the `[run_after]` native confirmation dialog, actual
    extra-command launch on Finish, reboot-recommendation status hint, and
    Explorer double-click behavior of a registered file association were not
    visually/captively exercised (format, journal and rejection paths are
    gated by `xwi test parity-lite`).
  - v1.1 visual gaps (see the v1.1 bullet above): all 13 presets now have
    committed baselines; the logo accent matcher's monochrome-logo notice
    was not captured live (tiny-logo size tag now shows `152 B embedded`,
    confirmed in the final CDP run).
  - Repair gaps: clicking Repair/Uninstall on the live maintenance scene and
    the uninstaller's delegate-to-Setup search were not exercised captively
    (silent repair, scene-6 snapshots for all presets, and a11y-generic
    buttons are verified); registry/association/environment drift is
    intentionally not repaired.
  - Self-signed end-to-end build/extract verification is blocked on trusting
    the cert interactively (see above). Signing a file and the untrusted
    failure path were exercised; no test certs or trust keys are left behind.
  - Live DWM Mica looks opaque in screen captures on this machine right now —
    for both `xwi_rt` and the original `spike_a.exe` — even though
    `useMica=1`, `active=1`, `requested=2`, `hr=0`. `spike_a` previously
    captured real translucency (`spike-results/spike-active.png`). Treat
    Windows Transparency Effects / power state / capture method as possible
    causes; don't "fix" the code based on an opaque capture alone. The opaque
    fallback path is what currently shows visually and looks intentional.
  - First-frame time on this loaded desktop measured **1.23-1.95 s**
    (same-session `spike_a.exe` baseline 1.10-1.76 s; documented quiet-desktop
    spike numbers are 106-149 ms). Later quiet-desktop runs measured 77 ms
    (plain) and 140.6 ms (branded) after entry. Re-measure before optimizing;
    breakdown lines (`ui: formats ready`, `window created`, `shown`,
    `device ready`, `first frame presented`) come from `XWI_RT_LOG`.
  - **Visual QA (deterministic snapshots, 2026-12-20):** rendered and inspected
  scenes 1/3/4/5/8 across `neutral`, `quiet-dark`, `vivid`; 640x480 minimum
  and 660x400 stress sizes; 144/192 DPI renders; high contrast; reduced motion;
  progress, rollback, finish and failure states. Fixed after inspection: the
  percent label overlapped the linear progress bar (now sits above it via
  `percent_text_rect`), and at 640x480 Failure the footer product label ran
  under the three buttons (now omitted when `row_left - 16 - kMargin` cannot
  fit it). The rollback dot is danger-colored and Cancel is disabled.
  Also inspected the uninstaller welcome snapshot (`--uninstall --snapshot`
  from a sandbox install): copy is clear and the summary now counts journal
  files/shortcuts ("5 files \u00b7 1 shortcut") instead of 0. Not verified
  visually: live animation transitions frame-by-frame, live keyboard focus
  ring, real-mouse Browse click, truncated-path tooltip, branded logo/hero
  snapshots after these layout changes, uninstaller progress/finish/failure
  snapshots, and live DWM/Mica translucency.
- **QA trap:** full-window screenshots at 900x560 hide small layer collisions
  (e.g. percent text over the progress fill). Crop/zoom the panel region at 2x
  when checking text-over-fill layouts; do not call a scene verified from a
  single full-window glance. `--snapshot-size` is clamped to 640x480 minimum
  (the theme window validation minimum); sub-minimum stress renders are out of
  contract and can overlap.
- **First-frame speed:** async branding keeps image decode off the first-frame
  path; no fresh timing gate was measured in this pass.
- **Doc drift:** the doc comment above `Verify` in `crates/xwi/src/main.rs`
  mentions signatures, but `xwi verify` does not check Authenticode.
- **Optional runtime strings:** `progress.cancel`, `progress.cancelling`,
  `uninstall.cancel_hint`, `finish.open_folder`, `failure.copy_details`,
  `failure.copied` use English fallbacks when absent; `xwi new` now writes
  them into its starter locale. Fixture locales/goldens were left untouched.
- **Avoid GUI automation rabbit holes.** Posting synthetic clicks into
  `IFileOpenDialog` and capturing live DWM/Mica via screen copy are unreliable
  here (focus stealing, non-interactive shells, capture timing) and have
  burned far more time than they saved. `PrintWindow` is fine for checking
  layout and text but cannot show the DWM backdrop. For picker/Mica/DPI
  truth, ask a human for a 30-second check and move on.
- **Shell quirks in this environment:** long commands are moved to the
  background automatically; wait for the completion notice before copying or
  testing build output. A trailing `Get-Process ...` with no matches can make
  the whole PowerShell command report exit code 1 even when everything
  passed. `cmake --build` may take minutes.
- **Never save `specs/golden/sample` through Studio during UI tests.** A Studio
  Save rewrites the fixture's TOML (`xwi.toml`, `theme.toml`, locale files) in
  serialized form; one stray save drifted `theme.toml` to `vivid` and broke the
  golden plan test. Run save/undo/preview experiments on a temp copy, and keep
  the fixture theme at `preset = "neutral"` (matches `expected.plan`).
- **Temp experiments** belong under `$env:TEMP` (e.g.
  `$env:TEMP\xwi-out`, `$env:TEMP\xwi-slice-check`), never in `dist/` or the
  sample payload. The generated `dump/`, `xwi-dump.txt` are snapshots for
  handing context to other agents; regenerate with `dump-repo.ps1` if asked.

## Definition of done for a change

- Spec and docs updated (README/specs/AGENTS.md if they describe it), with
  docs matching the actual behavior.
- `cargo test --workspace` green; golden regenerated only if the plan/archive
  output intentionally changed; `xwi test` round-trip PASS; runtime
  `--selftest` PASS.
- `stubs/stub-x64.exe` rebuilt from current `engine/rt` source when C++ changed;
  report its byte size.
- `xwi verify` on a fresh sample build; clean payload dir; no stray
  `HKCU\Software\xwi-sandbox` keys or running installer processes.
- UI changes: inspect actual rendered screenshots (not just process exit 0),
  and state honestly what was verified visually vs. only in code.
