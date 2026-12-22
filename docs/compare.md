# xWI vs. enterprise installer suites

xWI is a focused Windows setup maker: one small native runtime, one Rust
builder, and Studio to compose the project. Enterprise suites (Advanced
Installer, InstallShield, WiX toolset) cover far more ground. This page says
plainly where xWI fits and where it does not.

## At a glance

| | xWI (v1) | Typical enterprise suite |
|---|---|---|
| Installer runtime | Custom Direct2D / DirectWrite / D3D11 engine, inbox Windows DLLs only, no WebView2 | MSI/EXE bootstrappers, MSI engine, or WebView-based UI |
| Runtime payload | ~0.7 MB engine stub + your files (sample project builds ~1 MB unsigned, single exe) | Usually several MB of runtime and prerequisites |
| Authoring model | `xwi.toml` + theme + locales + payload, compiled to a versioned binary plan | Project tree with dozens of views (files, registry, services, SQL, IIS, custom actions, ...) |
| Look & feel | 13 curated theme presets as data, each paired light/dark or single-palette, `{token}` overrides, WCAG contrast gate | Many static skins/templates, often per-dialog customization |
| Live preview | Studio renders the in-progress theme through the real stub via `preview_wizard` / `preview` (offscreen snapshot, no window) | Designer preview, usually not the real runtime |
| Signing | Signed uninstaller first, setup signed last, verify after signing, never modify a signed binary | Full signing integration |
| Install / uninstall | Per-user (no UAC) or per-machine, WAL journal with rollback, cancel/resume uninstall, ARP metadata, single-instance mutex | Broad coverage plus enterprise deployment features |
| Parity-lite extras | Minimum Windows build preflight, prerequisite commands, file associations, run-after-install command | Broader launch conditions, custom actions and prerequisite bundles |
| Scoped out of v1 | MSI/MSIX, services, COM/ActiveX, SQL/IIS/ODBC, merge modules, ARM64 stubs, RTL/CJK shaping, delta updates | Core features |

## Why the runtime is small

- No WebView2, no `%TEMP%` DLL drops, no packers, no compressed PE stubs.
- The engine is statically linked (`/MT`) and imports only inbox Windows DLLs.
- The Rust maker writes every byte of the plan, archive and patched binaries;
  the C++ runtime only reads them. Golden fixtures, `xwi verify` and the
  runtime `--selftest` keep the contract honest.

Measured on this repo's development machine (Windows 11 x64, 125% DPI): the
engine stub is ~0.7 MB; a fresh sample project builds a single exe around
1 MB unsigned. Offscreen deterministic snapshots render the same frames through
the real runtime for visual regression (`specs/visual/baselines/`). On a quiet
desktop the first frame presented was measured around 77 ms plain / 141 ms
branded; on a heavily loaded desktop it was 1.2-2.0 s. Re-measure before
quoting any number for your hardware.

## Editing vs. authoring

Studio opens in **Friendly** mode with five plain-language pages (Basics, Look
& feel, Text, Screens, Build & test), guided steps, and a four-step setup
wizard with one-click recipes (Standard app, Game launcher, No-admin utility,
System-aware app). Expert mode reveals raw TOML keys, advanced packaging and
motion fields, custom string keys and raw scene rules. Every edit is validated
in memory with the same `xwi-format` validators `xwi build` uses, and saving is
atomic with on-disk conflict detection.

## What is intentionally not here yet

Shipped as **v1.2 Parity-lite**: launch conditions (minimum Windows build),
optional prerequisite command, run-after-install command and file associations,
each a plain Studio card on Basics.

The plan in [`AGENTS.md`](../AGENTS.md) puts this next:

- **v1.3:** an app update feed check-and-link.

Out of scope for v1: MSI/MSIX authoring, services, COM/ActiveX, SQL/IIS/ODBC,
merge modules, a WebView2/Tauri installer runtime, ARM64 stubs, RTL/CJK
shaping, delta updates.

## When to choose which

Pick xWI when you want a small, fast, native-looking per-user or per-machine
setup for a desktop app, a curated style that is edited as data, signing in a
fixed order, and a maker that can be scripted from `xwi.toml` and CI.

Pick an enterprise suite when you need MSI/MSIX packaging, Windows Installer
transforms and patching, services and COM registration, database or IIS
prerequisites, or the deployment tooling your IT department already manages.

## Docs

- [`README.md`](../README.md) - product summary and quick start
- [`specs/`](../specs/README.md) - plan, archive, manifest, CLI and build/sign contracts
- [`studio/README.md`](../studio/README.md) - Studio UI, shortcuts and backend commands
