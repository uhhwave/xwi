# Manifest, theme, and locale files

`xwi.toml` is the single input to `xwi new/build/dev/test`. It is compiled to a
plan (`plan-format.md`) and never shipped. All paths in it are relative to the
manifest's directory unless absolute. Unknown keys are errors, so a typo cannot
silently do nothing. `manifest_version` must be `1`.

## `xwi.toml`

```toml
manifest_version = 1

[app]
id = "com.acme.studio"        # reverse-DNS, required
name = "Acme Studio"          # required, 1..64 chars
version = "1.4.0"             # required, 1..4 numeric parts
publisher = "Acme, Inc."      # required, 1..128 chars
update_manifest = ""          # optional
unsigned_warning = false      # optional -> meta flags bit 0
no_arp = false                # optional -> meta flags bit 1
url = ""                      # optional http(s) URL -> ARP URLInfoAbout
help_url = ""                 # optional http(s) URL -> ARP HelpLink

[install]
scope = "per-user"            # "per-user" | "machine" | "auto"
dir = "${LOCALAPPDATA}\\Programs\\Acme Studio"
launch = "AcmeStudio.exe"     # optional, relative to install dir, "" = none
payload = "payload"           # required, directory to install
icon = "assets/app.ico"       # optional, used to patch stub resources
icon_resource_id = 1          # optional, default 1
output_name = "AcmeStudio-Setup"  # optional, default: name without spaces

[ui]
theme = "theme.toml"          # required
default_locale = "en-US"      # required
locales = "locales"           # optional directory, default "locales"

[archive]
mode = "auto"                 # "auto" | "single" | "sliced"
slice_size = "2G"             # optional, default "2G", range 64M..8G

[signing]
profile = "acme"              # optional default for `xwi build`

[[shortcuts]]                 # optional, 0..16 entries
location = "start-menu"       # "start-menu" | "desktop" | "startup"
name = "Acme Studio"          # 1..64 chars, no path separators
target = "AcmeStudio.exe"     # relative to install dir
args = ""                     # optional
icon = "AcmeStudio.exe,0"     # optional
app_user_model_id = ""        # optional, 1..128 chars if set
optional = false              # show an Options toggle for this shortcut
default_on = true             # initial state of an optional toggle

[preflight]                   # optional
min_windows_build = 19045     # optional, 10240..1000000, checked via RtlGetVersion

[[prerequisites]]             # optional, 0..16 entries
command = '"app\\prereq.exe" --install'
success_codes = [0]           # optional, default [0], at most 16
reboot_code = 3010            # optional, default 0 (none)

[[associations]]              # optional, 0..32 entries
extension = "npad"            # no leading dot
prog_id = "Acme.Npad"

[associations.verbs]          # optional, at most 16 verbs
open = '"${INSTALLDIR}\\AcmeStudio.exe" "%1"'

[run_after]                   # optional
command = '"${INSTALLDIR}\\tools\\first-run.exe"'
args = "--first-run"          # optional; empty = split from command
prompt = false                # optional, ask before running

[[environment]]               # optional, 0..16 entries (op 8)
name = "ACME_HOME"            # 1..=128 name chars, not starting with a digit
value = "${INSTALLDIR}"       # 1..=2048 printable chars
scope = "user"                # "user" (default) | "machine"
append_path = false           # only for name = "PATH", appends instead of replacing

[license]                     # optional, adds scene 2 between welcome and options
file = "LICENSE.txt"          # OR inline `text`, not both; UTF-8, <= 64 KiB
```

### Field rules

- `app.id`: two or more labels separated by `.`, each `[a-z0-9]` or
  `[a-z0-9][a-z0-9-]*[a-z0-9]`, at most 128 chars total.
- `app.version`: one to four dot-separated decimal components, each
  `0..=65535`, no leading zeros. Pre-release tags are not supported in v1.
- `app.publisher`: optional in practice — omitted means `""` and is allowed,
  but the key must be present (write `""`).
- `app.url` / `app.help_url`: optional in practice — omitted means `""`.
  When non-empty (at most 2048 printable characters) each must start with
  `https://` or `http://` followed by a non-empty host (not starting with
  `/`) and no whitespace or control characters. They compile to optional meta
  tags 11/12 only when non-empty and become the Apps & Features `URLInfoAbout`
  / `HelpLink` values.
- `install.dir`: must start with an allowed environment variable and may
  contain only one. Allowed: `${LOCALAPPDATA}`, `${APPDATA}`, `${USERPROFILE}`,
  `${PROGRAMFILES}`, `${PROGRAMFILES(X86)}`, `${PROGRAMDATA}`, `${SYSTEMDRIVE}`.
  No `..` component, no trailing separator, no `:`, `*`, `?`, `"`, `<`, `>`, `|`
  or control characters. `per-user` requires a user variable, `machine`
  requires a machine variable, `auto` accepts either. `install.dir` is
  compiled verbatim into the meta section (the runtime expands the variable).
- `install.launch`: if non-empty, a relative path inside the install dir; must
  not escape it.
- `install.output_name`: `[A-Za-z0-9._-]+`; output is
  `<output_name>-<version>.exe` (e.g. `AcmeStudio-Setup-1.4.0.exe`).
- `install.icon`: path to a `.ico` file, at most 1 MB.
- `shortcuts[].target`: relative path; `shortcuts[].location` maps to the
  plan's shortcut location enum. `optional = true` adds a checkbox on the
  Options scene (op flag bit 1 = initially checked via `default_on`, default
  `true`); unchecked shortcuts are not created. Silent installs honor
  `default_on`, and optional labels use optional locale keys
  `shortcut.start_menu`, `shortcut.desktop`, `shortcut.startup` with English
  fallbacks.
- `preflight.min_windows_build`: optional Windows build number in
  `10240..=1000000` (e.g. `19045` = Windows 10 22H2, `26100` = Windows 11
  24H2). Checked with `RtlGetVersion` before any file or registry write; a
  lower build fails with the required and actual build numbers.
- `prerequisites[].command`: 1..=1024 printable characters; runs before any
  machine change with `${INSTALLDIR}` expanded to the resolved install
  directory. `success_codes` defaults to `[0]`; `reboot_code` (non-zero) marks
  a reboot recommendation instead of a failure. In silent mode the command is
  started with `CREATE_NO_WINDOW`; cancellation terminates it.
- `associations[].extension`: 1..=32 letters, digits, `_` or `-`, no leading
  dot. `prog_id`: 1..=128 letters, digits, `.`, `_` or `-`. `verbs` maps verb
  names (`[A-Za-z0-9_-]`, at most 16) to command lines (1..=1024 printable
  characters). Registered under `HKCU\Software\Classes` for per-user scope and
  `HKCR` for machine scope, journaled for rollback and uninstall.
- `run_after.command`: 1..=1024 printable characters; `args` at most 2048;
  `prompt` asks for confirmation. Emits `RUN_ON_FINISH` (op flag bit 0 when
  prompting). Ignored in silent mode, `/NOLAUNCH`, sandbox and dev previews.
- `environment[].name`: 1..=128 characters from `[A-Za-z0-9._-]`, starting with
  a letter or `_`. `value`: 1..=2048 printable characters with `${INSTALLDIR}`
  expanded to the resolved install folder and `%VAR%` via
  `GetEnvironmentVariableW`. `scope` is `user` (HKCU `Environment`) or `machine`
  (HKLM `SYSTEM\...\Environment`). `append_path = true` is allowed only for
  `PATH` and appends `value` when absent (avoiding duplicates) instead of
  replacing it. Values are journaled and restored/deleted on rollback and
  uninstall; `WM_SETTINGCHANGE` is broadcast after a change.
- `license.file`: safe project-relative path to a UTF-8 plain-text document,
  at most 64 KiB, no control characters other than newlines and tabs; a UTF-8
  BOM and CRLF endings are normalized away. `license.text` is an inline
  alternative with the same limits. `file` and `text` are mutually exclusive.
  Only one is needed; the resolved text travels in plan meta tag 14 so setup
  never reads a loose license file at install time. `/S` (silent) implies
  acceptance of the license.
- `${INSTALLDIR}` in prerequisite, association verb and run-after command
  strings expands to the resolved install directory. Other `%VAR%` tokens are
  expanded with `GetEnvironmentVariableW`; `%1` in association commands is
  untouched.
- `archive.slice_size`: integer followed by `M` or `G` (binary multiples).
  Ignored unless mode resolves to `sliced`.
- `ui.theme`: relative path to a theme TOML file.
- `ui.locales`: directory containing `<locale>.toml` files. Every `*.toml` in
  it is loaded, sorted by locale id. `ui.default_locale` must be present.

## What the builder derives from it

The compiler (`xwi-format`) turns the manifest plus its inputs into a plan and
an archive index without any other user input:

1. **Meta**: from `[app]` and `[install].dir` / `launch` /
   `icon_resource_id`, plus `[preflight].min_windows_build` (optional meta tag
   13), the resolved `[license]` text (optional meta tag 14) and the total
   uncompressed payload size (optional meta tag 15).
2. **Ops**, in order:
   - `PREREQ` for each `[[prerequisites]]` entry, first in the op list; the
     runtime executes them before any machine change.
   - `CREATE_DIR` for every payload subdirectory (relative to the install dir),
     sorted by path, parents before children. The runtime creates the install
     directory itself before executing any op.
   - `WRITE_FILE` for every payload file, sorted by path, flags `overwrite`.
     `file_id` is the position in the index.
   - `SHORTCUT` for each `[[shortcuts]]` entry, in manifest order.
   - `ASSOC` for each `[[associations]]` entry, in manifest order (verbs sorted
     by name).
   - `ENV_SET` for each `[[environment]]` entry, in manifest order (op flag bit
     0 = append PATH).
   - `RUN_ON_FINISH` for `[run_after]` when `command` is set.
   ARP/uninstall registration is runtime behavior (see `plan-format.md`).
3. **Scenes**: the built-in v1 scenes below, using the string keys listed.
   Scene 2 (license) is included only when `[license]` is configured; its
   `text` element carries bind `license`. The uninstall scene (7) lives in the
   engine, not in the plan.
4. **Theme**: resolved color tokens and numbers from the theme file.
5. **Locales**: every locale file compiled; default locale first; string IDs
   derived from keys as described in `plan-format.md`.
6. **Index**: payload files plus the signed `unins000.exe`, which the builder
   adds at the synthetic install path `unins000.exe` and which must not collide
   with a payload file. Entries are sorted by path, and `file_id` is the
   zero-based position in that sorted list. The plan stores only `file_id`
   references; the archive index carries the hashes, codecs, and offsets.

## Built-in scenes and string keys

| Scene | Layout | Elements (kind, text key, action/bind/style) |
|---|---|---|
| 1 welcome | split | TEXT `welcome.step` (style `eyebrow`); TEXT `welcome.title`; TEXT `welcome.body`; TEXT `welcome.details` (style `detail`); BUTTON `welcome.continue` action next; BUTTON `welcome.cancel` action cancel |
| 2 license (only with `[license]`) | split | TEXT `license.step` (style `eyebrow`); TEXT `license.title`; TEXT `license.body`; TEXT bind `license` (scrollable document from meta tag 14); CHECKBOX `license.accept`; BUTTON `options.back` action back; BUTTON `options.cancel` action cancel; BUTTON `license.continue` action next |
| 3 options | split | TEXT `options.step` (style `eyebrow`); TEXT `options.title`; TEXT `options.body`; TEXT `options.dir` (bind `install_dir`, shows the expanded install path); BUTTON `options.browse` action browse (drawn inside the location field; opens the folder picker titled `options.browse_title`); CHECKBOX `options.launch`; TEXT `options.before_install` (style `detail`); BUTTON `options.back` action back; BUTTON `options.cancel` action cancel; BUTTON `options.install` action install |
| 4 progress | split | TEXT `progress.title`; PROGRESS bind `progress`; TEXT bind `stage`; TEXT bind `percent` |
| 5 finish | centered | TEXT `finish.title`; TEXT `finish.body`; CHECKBOX `finish.launch`; BUTTON `finish.close` action close |
| 8 failure | centered | TEXT `failure.title`; TEXT bind `failure`; TEXT `failure.body`; BUTTON `failure.retry` action retry; BUTTON `failure.close` action close |

Button actions (element prop 6, u16): 0 none, 1 next, 2 back, 3 install,
4 cancel, 5 close, 6 retry, 7 browse. `bind` values are listed in `plan-format.md`.
Checkbox `options.launch` and `finish.launch` are runtime state toggles
("launch after install"); their initial state follows `[install].launch`.

Folder picker: the target shown in the location field is always the folder the
app is installed into. When the chosen folder's leaf name already matches the
default install folder name (case-insensitive), it is used as-is; otherwise the
default folder name is appended (picking `D:\Apps` installs to
`D:\Apps\<AppFolder>`, and a drive root `D:\` becomes `D:\<AppFolder>`). The
picker title comes from `options.browse_title`. Browse is disabled in sandbox
and dev-preview modes, where the install target is fixed.

### Scene overrides

Any built-in scene can be customized in `xwi.toml`. Omitted fields keep the
built-in value; a non-empty `elements` list replaces the whole element list in
display order. Scene ids are strings: `1` welcome, `2` license (only when
`[license]` is set), `3` options, `4` progress, `5` finish, `8` failure.

```toml
[scenes."1"]
layout = "centered"          # centered | hero-left | split | compact
elements = [
  { kind = "text",   key = "welcome.step",    style = "eyebrow" },
  { kind = "text",   key = "welcome.title" },
  { kind = "text",   key = "welcome.body" },
  { kind = "text",   key = "welcome.details", style = "detail" },
  { kind = "button", key = "welcome.continue", action = "next" },
  { kind = "button", key = "welcome.cancel",   action = "cancel" },
]
```

`kind` is one of `text`, `button`, `checkbox`, `progress`, `image`, `link`,
`card`, `spacer`. `button` and `checkbox` require a `key`; any `key` that is
present must be one of the required locale keys below. `action` is `next`,
`back`, `install`, `cancel`, `close`, `retry` or `browse`. `bind` is
`none`, `progress`, `stage`, `percent`, `failure`, `install_dir` or `license`. `style` is
`default`, `eyebrow` (small step label above the title) or `detail` (supporting
list below the body).

Overrides are validated during manifest validation (exit `2`), and every
problem names the full TOML path, e.g.
`xwi.toml: scenes.1.elements[2].action: ...`:

- scene id is one of `1`, `3`, `4`, `5`, `8` written as a plain decimal
  number (`"01"`, `"license"` are rejected); `2` is accepted only when
  `[license]` is configured;
- `layout` must be `centered`, `hero-left`, `split` or `compact`;
- `kind`, `action`, `bind`, `style` and `key` must be in the sets above, and a
  `button` or `checkbox` without `key` is rejected;
- `layout` and non-empty `elements` replace the built-in value; an omitted
  `elements` list keeps the built-in elements.

The built-in flow is deliberately staged: the welcome button is **Continue**
(`next`) and only moves to options; **Install now** on the options page is the
single commit point. This avoids three buttons that all say "Install".

Every locale file must define all of these keys:

```
welcome.title        welcome.body         welcome.cancel       welcome.continue
welcome.step         welcome.details
options.title        options.body         options.dir          options.launch
options.browse       options.browse_title options.back         options.cancel
options.install      options.step         options.before_install
progress.title       progress.stage.preparing    progress.stage.extracting
progress.stage.finishing    progress.stage.rolling_back    progress.percent
finish.title         finish.body          finish.launch        finish.close
failure.title        failure.body         failure.retry        failure.close
scope.per_user       scope.machine        common.version       progress.cancel_hint
```

`{name}`, `{version}`, `{publisher}` and `{dir}` expand to the app's metadata
in any string; `{0}`, `{1}` are positional. `progress.percent` is formatted
with `{0}` = integer percent. A literal brace is written `{{` / `}}`.

The runtime also reads these optional keys; when absent it uses an English
fallback, so they are not required in every locale and fixture locales omit
them. `xwi new` includes them in its generated starter locale:

```
progress.cancel          progress.cancelling   uninstall.cancel_hint
finish.open_folder       failure.copy_details  failure.copied
failure.open_log         finish.restart
finish.update            finish.update_short
shortcut.start_menu      shortcut.desktop      shortcut.startup
license.step             license.title         license.body
license.accept           license.continue      license.required
common.language
```

When a plan ships more than one locale, the runtime selects the locale matching
the Windows UI language (exact tag first, then primary language subtag) and
shows a small **Language** pill switch on the Welcome scene; the chosen language
applies to every scene. `--snapshot-locale <id>` forces a locale for QA.

The license screen uses those optional keys with English fallbacks; its
acceptance checkbox is unchecked initially and gates the primary **Accept &
continue** button until checked. The document scrolls with the mouse wheel,
drag, Page Up/Down and arrow keys, and is exposed through the accessibility
description.

Built-in runtime behavior layered over the scenes: the Options page shows the
embedded payload size and free space on the target drive (meta tag 15, or the
archive index size when no plan meta is present); the progress page shows a
three-step indicator (Preparing, Extracting files, Finishing up), the current
file with its percent and an overall ETA, plus an explicit Cancel button;
cancelling switches to a "Rolling back" state and disables Cancel until
rollback finishes. The Finish page adds **Open folder**, a **Check for updates**
button when `app.update_manifest` is set (opens the URL in the browser — a
check-and-link, not an in-process updater; short label **Updates** below 700
DIP), a **Restart now** button when a prerequisite requested a reboot
(suppressed by `/NORESTART`, sandbox and previews), and the Failure page adds
**Copy error details** and,
when a log file is open, **Open log**; they are drawn in the footer next to the
plan's buttons. The footer product/version label is omitted when
a narrow window leaves no room for it beside the button row. The checked state
of `options.launch` and `finish.launch` is one shared "launch after install"
preference seeded from `[install].launch`.

## Theme TOML

Every key is optional. A `preset` supplies all defaults; the file overrides
only what differs. Shipped presets (gallery order in
`crates/xwi-format/src/theme.rs`, `PRESET_NAMES`):

| Base | Presets | Variant |
|---|---|---|
| Light styles | `neutral` (default), `paper`, `mint`, `ocean`, `blossom`, `sunset` | `[dark]`; follows the OS light/dark mode |
| Dark styles | `quiet-dark`, `midnight`, `forest`, `ember`, `graphite`, `aurora` | `[light]`; follows the OS light/dark mode |
| Single palette | `vivid` | none; always its own light palette |

Each preset is TOML data, not code. A preset with an opposite-mode variant
follows Windows light or dark mode at runtime; `vivid` stays on one palette.
An unknown preset is an error listing every valid name. All presets resolve
and pass the contrast gate below (`all_presets_resolve_and_pass_contrast`).

```toml
preset = "neutral"

[palette]                 # primitives; referenced as {palette.name}
brand = "#5B4BD6"

[color]                   # semantic tokens; literal colors or {token.path}
accent = "{palette.brand}"
text = "#111827"

[type]
family = "Segoe UI Variable Display"   # empty = system UI font
title = 26.0                            # absolute sizes in DIP
heading = 20.0
body = 14.0
caption = 11.0
button = 14.0
percent = 22.0
logo = 30.0
display_scale = 1.0
body_scale = 1.0
caption_scale = 1.0
weight_display = 600
weight_body = 400

[space]
base = 8.0
scale = 1.0

[shape]
control = 4.0
card = 8.0

[components]
card_border = 1.0
control_border = 1.0
ring_stroke = 6.0
ring_radius = 56.0
button_height = 36.0

[motion]
enter_ms = 160
exit_ms = 100
curve = "ease-out"          # "ease-out" | "spring" | "ease-in" | "ease-in-out" | "linear"
spring_stiffness = 160.0
spring_damping = 26.0
# Added motion extras (all optional; defaults shown):
hover_ms = 110
press_ms = 70
stagger_ms = 45             # per-element entrance delay; 0 disables stagger
progress_ms = 420           # used when progress_curve is not "spring"
progress_curve = "spring"   # same curve names as `curve`

[branding]                  # optional custom images, relative to the theme file
logo = "assets/logo.png"    # PNG/JPEG/BMP/GIF, <= 1 MiB
hero = "assets/hero.jpg"    # PNG/JPEG/BMP/GIF, <= 4 MiB
hero_opacity = 0.35         # 0..=1

[chrome]
backdrop = "mica"           # "solid" | "gradient" | "mica" | "acrylic"
corner = "round"            # "square" | "round"

[layout]
density = "cozy"            # "compact" | "cozy" | "relaxed"
progress = "bar"            # "bar" | "ring"
show_brand = false
show_medallion = false
show_scope = true
show_publisher = true
button_align = "trailing"   # "trailing" | "center"
window = [960, 600]         # DIP, minimum 640x480

[dark]                      # optional variant overrides, same keys as [color]
surface = "#151B26"
```

Palette variants are opt-in: `[light]` and `[dark]` are used only when the
theme file defines them. A theme without `[dark]` keeps its resolved `[color]`
palette when the OS is in dark mode instead of borrowing a preset's dark
palette (and vice versa for `[light]`).

Colors are `#RRGGBB` or `#RRGGBBAA`; `accent = "system"` compiles to the
all-zero sentinel. Aliases in `[color]`, `[light]` and `[dark]` use
`{palette.name}` or `{color.name}` and are resolved by the writer with cycle
detection. Scales and sizes have bounded ranges; validation reports every
problem with file, key and rule. Body text must reach 4.5:1 contrast against
its surface (3:1 for large text/UI components); low contrast is a build error.
The runtime consumes every token - typography, spacing, layout and component
geometry are no longer hard-coded in the UI.

Curves: `curve` (scene entrance/exit and stagger) and `progress_curve` accept
`ease-out`, `spring`, `ease-in`, `ease-in-out` and `linear`. `stagger_ms`
delays each element's entrance (`0` disables stagger). `progress_curve =
"spring"` uses `spring_stiffness`/`spring_damping`; other progress curves use
`progress_ms`. Hover and press feedback use `hover_ms` and `press_ms`.
Animation times (`enter_ms`, `exit_ms`, `hover_ms`, `press_ms`, `stagger_ms`,
`progress_ms`) are at most 10000 ms; reduced-motion mode snaps to final state.

Branding: `[branding]` `logo` and `hero` are relative paths inside the project
(resolved against the directory containing the theme file; `..`, drive
prefixes and absolute paths are rejected). Each file must be a non-empty
PNG, JPEG, BMP or GIF (checked by magic bytes): logo at most 1 MiB, hero at
most 4 MiB; `hero_opacity` is 0..=1. Raw image bytes are embedded in the plan
(theme tags 37-39), so missing or invalid images fail validation with file,
key and rule. At runtime the hero is cover-fitted with the opacity (skipped in
high contrast) and the logo aspect-fits into the brand slot; decode failure
logs and falls back to the vector mark. Studio's Import buttons copy picked
images into `<theme dir>/assets/`.

## Locale TOML

```toml
locale = "en-US"
rtl = false

[strings]
"welcome.title" = "Welcome to {name}"
"progress.percent" = "{0}%"
```

The file name (without `.toml`) must equal `locale`. `locale` is a BCP-47-ish
tag: `[A-Za-z]{2,3}(-[A-Za-z0-9]{2,8})*`. `rtl` defaults to `false`. `[strings]`
is required and non-empty; keys are dotted lowercase identifiers
(`[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*`), values are at most 4096 chars.
Placeholders are `{0}`-style positional numbers or dotted lowercase
identifiers such as `{name}`, `{version}`, `{publisher}` and `{dir}`; literal
braces are escaped as `{{` / `}}`. Unclosed braces, single `}`, nested `{`
and non-identifier/non-positional placeholders are validation errors. Unknown
top-level keys are errors.

Every required key listed above must be present in every locale, and every
locale must define the same key set as the default locale (extra custom keys
are allowed as long as all locales carry them). Locale files live in the
folder named by `ui.locales` (default `locales`).

## Errors

Manifest, theme, or locale validation failures exit with code 2 and name the
file, the TOML key path, and the rule that failed (see `cli.md`).
