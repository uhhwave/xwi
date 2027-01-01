# xWI

[![License: AGPL-3.0-only](https://img.shields.io/badge/License-AGPL--3.0--only-blue.svg)](LICENSE)

A Windows setup maker: a small native installer runtime with an animated,
skinnable UI, authored from TOML, with signing and (later) delta updates.

- **Runtime UI:** custom Direct2D / DirectWrite / D3D11 engine (no WebView2,
  no `%TEMP%` DLL drops, no packers). One patched native `.exe`, with optional
  custom branding images (WIC-decoded logo and hero backdrop), staggered
  element motion, easing curves, hover/press/progress animations and keyboard
  focus navigation.
- **Maker:** a single Rust binary, `xwi`. It compiles `xwi.toml` + theme +
  locales + payload into a versioned binary **plan** and archive, patches a
  copy of the engine stub, and signs the result.
- **Contract:** the Rust maker writes the formats; the C++ runtime only reads
  them. There is no shared source between the two languages; conformance is
  enforced by golden fixtures, `xwi verify`, and tests.

Full format and CLI contracts live in [`specs/`](specs/README.md).
Contributors and AI agents should start with [`AGENTS.md`](AGENTS.md).

## Status (v1)

Working end to end:

- `xwi new` — starter project (`xwi.toml`, theme, locale, assets, CI)
- `xwi studio` - desktop project workshop (Tauri 2 shell, plain CSS/JS
  frontend, Rust backend reusing `xwi-format`): a plain-language Friendly mode
  with a guided step bar, a four-step new-installer setup wizard that
  scaffolds a validated project (manifest, theme, starter locale, CI workflow,
  optional payload copy), edits manifest, theme tokens,
  locale strings, scenes and shortcuts, imports custom logo/hero branding
  images by picker or drag-and-drop, tunes motion extras and curves, supports
  undo/redo and pointer drag reordering of scene elements, validates in memory
  with the same validators as the CLI, shows a live preview captured from the
  real stub, and runs `xwi build --no-sign`, `xwi test`, `xwi verify` and
  `xwi doctor`
- `xwi dev` — compile the plan and preview it in the real stub against a
  disposable staging copy of the payload directory, with file watching
- `xwi build` — single-exe (up to 2 GiB) and sliced (`Setup-1.bin…`) installers,
  zstd-compressed payload, separate uninstaller, optional signing
- `xwi test` - build an unsigned fixture, install into a sandbox root, assert
  the installed tree, ARP data, sandboxed registry, and shortcuts, uninstall,
  assert a clean tree, then run a reliability suite (cancel/rollback during
  install at every step, preflight rejection before side effects, update
  backup/rollback restoring v1, locked launch/payload files with actionable
  hints and clean rollback, reinstall/update idempotence with ARP
  `EstimatedSize`/`InstallDate`/URLs, cancelled-then-resumed uninstall,
  abrupt-exit journal recovery, and an accessibility probe; exit 10/11 on
  failure)
- `xwi build --update-url <url>` — also emits an `xwi-update-v1` `update.json`
  with the final setup hash, size and version for the Finish check-and-link
- `xwi verify` — re-parse the PE, plan, archive index and every block hash
- `xwi sign` — `command`, `artifact-signing`, and `none` providers from
  `~/.config/xwi/sign.toml` or `XWI_SIGN_COMMAND`
- `xwi theme` — resolve a theme, print its palette, contrast ratios and layout tokens
- `xwi doctor` — toolchain, stub, signing, output dir, long paths, elevation
- `xwi schema` — JSON Schema for `xwi.toml`

Runtime behavior: per-user installs without elevation (or per-machine with
UAC), an optional scrollable license agreement with an acceptance gate
(`/S` implies acceptance), preflight checks (path shape, write access, free space) with inline
Options errors and a live size/free-space line, optional shortcut toggles, existing-install update notice,
journal-before-side-effect WAL in `unins000.dat`, three-step progress with
per-file detail, ETA, explicit Cancel and a disabled rollback state, rollback
on cancel or failure, Finish handoff (version, shared launch preference, Open
folder and Restart now when a prerequisite requested a reboot) and Failure
reassurance with Copy error
details, ARP metadata (`EstimatedSize`, `InstallDate`, optional `url` /
`help_url`), reverse-order uninstall with Cancel/resume and delayed
self-delete, system and user locales (English, German) with Windows-language
auto-selection and a Welcome language switch, light/dark, high
contrast, reduced motion, DPI 100-200% with work-area fit, and sandboxed
install/uninstall via `--root`.

Theme v2: every visual decision is an optional token. Start from one of 13
curated presets (`neutral`, `paper`, `mint`, `ocean`, `blossom`, `sunset`,
`quiet-dark`, `midnight`, `forest`, `ember`, `graphite`, `aurora`, or the
single-palette `vivid`), then override only the primitives, semantic colors,
type sizes, spacing, motion, layout flags or component geometry you care about.
Most presets pair a light and dark palette and follow Windows light/dark mode
automatically. Optional `[branding]` logo/hero images and `[motion]` extras
(hover/press/stagger/progress timings and easing curves) travel in plan tags
36-39 and `unins000.dat`. The writer resolves `{token}` aliases and enforces
WCAG contrast; the runtime receives only resolved values. See
[`specs/manifest.md`](specs/manifest.md).

Studio adds a gallery, wizard recipes, real runtime previews and logo color
matching on top of the same theme files - see
[`studio/README.md`](studio/README.md) and the short
[comparison page](docs/compare.md).

**v1.2 Parity-lite** is included: a minimum Windows build preflight
(`[preflight].min_windows_build`), optional prerequisite commands
(`[[prerequisites]]`, op 9), file associations (`[[associations]]`, op 7),
environment variables (`[[environment]]`, op 8) and a run-after-install command
(`[run_after]`, op 10), all exposed as plain Studio cards on Basics. **v1.3** adds an optional license/EULA screen (`[license]`,
scene 2 with scrollable terms and an acceptance check) and Finish-page update
check-and-link.
Out of scope for v1:
MSI/MSIX authoring, services, COM/ActiveX, SQL/IIS/ODBC, merge modules, a
WebView2/Tauri installer runtime, ARM64 stubs, RTL/CJK shaping and delta
updates. See [`AGENTS.md`](AGENTS.md).

## Quick start

```powershell
cargo build -p xwi --release
# (first time only) build the engine stub into stubs/stub-x64.exe
powershell -ExecutionPolicy Bypass -File scripts/build-stub.ps1

target\release\xwi.exe new MyApp
cd MyApp
..\target\release\xwi.exe dev                 # live preview in the real stub
..\target\release\xwi.exe test --manifest xwi.toml
..\target\release\xwi.exe build --manifest xwi.toml --no-sign
..\target\release\xwi.exe verify dist\MyApp-Setup-1.0.0.exe
```

Installer runtime flags: `/S` (silent), `/D=<dir>`, `/LOG=<file>`,
`/ALLUSERS`, `/CURRENTUSER`, `/NOLAUNCH`, `/NORESTART`; development flags
`--plan <file> --root <dir>` (preview payload from disk) and `--root <dir>`
(sandboxed install with registry/shortcut redirection). Deterministic QA
snapshots accept `--snapshot-dpi <n>`, `--snapshot-size WxH`,
`--snapshot-reduced-motion`, `--snapshot-high-contrast`, `--snapshot-dark` /
`--snapshot-light` and `--snapshot-progress STAGE:PERCENT[:C]`. Runtime flags
also include `--a11y-probe <file>` for the accessibility-tree probe. See
[`specs/cli.md`](specs/cli.md).

## Layout

| Path | What |
|---|---|
| `crates/xwi` | CLI (`new`, `dev`, `build`, `test`, `verify`, `sign`, `schema`, `doctor`) |
| `crates/xwi-format` | Plan/archive/manifest/locale/theme/PE/dat codecs, compiler, verifier |
| `crates/xwi-sign` | Signing profiles and providers |
| `studio/` | Project Studio desktop app (Tauri 2 + vanilla JS frontend; dev shell only, never bundled into installers) |
| `engine/rt` | C++ runtime: plan reader, archive extractor, journal, UI |
| `engine/spike_a` | Spike A performance prototype and its results |
| `engine/third_party/zstd` | Vendored zstd 1.6.0 decoder subset |
| `stubs/` | Prebuilt engine stub shipped next to `xwi` |
| `specs/` | Format, CLI, build/sign and manifest contracts; golden fixtures |
| `scripts/` | Helper scripts (`build-stub.ps1`) |
| `AGENTS.md` | Orientation for contributors/agents: rules, commands, traps, current state |

## Tests

```powershell
cargo test --workspace          # Rust: codecs, hardening/fuzz tests, CLI, golden fixtures, signing
cargo test --release --manifest-path studio\src-tauri\Cargo.toml   # Studio backend
powershell -ExecutionPolicy Bypass -File scripts/build-stub.ps1
cargo test -p xwi --test cli    # includes the real-stub install/uninstall round trip
engine\build-win\Release\xwi_rt.exe --selftest specs\golden
pwsh -NoProfile -File scripts\visual-regression.ps1   # deterministic snapshot pixel diff
pwsh -NoProfile -File scripts\visual-regression.ps1 -Update   # rewrite PNG baselines
```

`crates/xwi-format/fuzz/` holds libFuzzer targets for the plan, archive/index
and `unins000.dat` readers (`cargo +nightly fuzz run plan` from that folder).
The hardening integration tests in `crates/xwi-format/tests/hardening.rs`
cover random/truncated inputs, unsafe paths and `Restore` round trips without a
nightly toolchain. Visual baselines live in `specs/visual/baselines/` (118 PNGs: all 13 presets
across scenes plus 144/192 DPI, minimum size, high contrast, reduced motion,
the built-in uninstaller scenes, the macOS-feel `pkg`/`drag` scenes, and
curated design directions); CI runs the same script on `windows-latest`.

Studio usage, environment variables and its WebView2 carve-out are documented
in [`studio/README.md`](studio/README.md).

## License

xWI is licensed under the **GNU Affero General Public License v3.0 only**
([`LICENSE`](LICENSE)). Rust dependencies are used under their respective
crate licenses; the vendored zstd decoder subset in `engine/third_party/zstd`
is BSD-3-Clause (see its `LICENSE` file).
