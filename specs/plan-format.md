# Plan format v2

The plan is the only input the C++ runtime understands. It is produced by
`xwi-format` from `xwi.toml`, theme files, and locale files. The runtime is an
interpreter for it: no TOML, no JSON, no YAML on the C++ side.

## Header (44 bytes)

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | magic: `XWIPLAN\0` |
| 8 | 2 | version (u16), currently 2 |
| 10 | 2 | flags (u16), must be 0; any other value is rejected |
| 12 | 2 | section_count (u16), must equal 6; any other value is rejected |
| 14 | 2 | reserved (u16), must be 0 |
| 16 | 4 | blob_size (u32) |
| 20 | 4 | meta_offset (u32) |
| 24 | 4 | ops_offset (u32) |
| 28 | 4 | scenes_offset (u32) |
| 32 | 4 | theme_offset (u32) |
| 36 | 4 | locales_offset (u32) |
| 40 | 4 | slices_offset (u32) |

Offsets are from the start of the blob. The blob begins with this header and
ends at `blob_size`, which includes the header and every section. Every offset
must be inside `blob_size`. Sections may appear in any order but must not
overlap (and none may overlap the header). A resource holding the blob may be
larger than `blob_size`; bytes after `blob_size` are ignored.

### Section framing

Each of the six section offsets points at one TLV section record:

```
tag u16 | version u16 | length u32 | payload[length]
```

| tag | section | version |
|---|---|---|
| 1 | meta | 1 |
| 2 | ops | 1 |
| 3 | scenes | 1 |
| 4 | theme | 1 |
| 5 | locales | 1 |
| 6 | slices | 1 |

`section_count` is the number of section records the writer emitted and must be
`6` — the reader rejects a plan whose `flags` is non-zero or whose
`section_count` is not 6, rather than silently tolerating missing or duplicate
sections. All six sections are always present; an empty section has a
zero-length payload. Unknown tags inside sections are still skipped using
their length (see TLV encoding). There is no payload index in the plan: the
archive index lives with the payload (see `archive.md`), so the plan can be
compiled before compression and without knowing the final PE size.

All multi-byte fields are little-endian and packed with no implicit padding.
A `bytes` value is `length u32 | data[length]`.

## TLV encoding

Every record is:

```
tag u16 | version u16 | length u32 | payload[length]
```

Nested fields use the same encoding. Unknown tags are skipped using `length`.
A tag with a version greater than the reader supports is skipped, not fatal —
only the header version is fatal.

Strings are `length u32 | bytes` (UTF-8, no NUL). Enums are u16. Colors are
`r u8 | g u8 | b u8 | a u8`.

## Meta section

Required fields:

Each meta payload is a sequence of TLV fields. Tags 1-10 are required and each
appears exactly once; optional tags 11-15 appear at most once, omitted when
empty/zero (older readers skip unknown tags, so emitting them stays within
plan v2).
Types are encoded directly as the tag payload (string as `length u32 | bytes`,
u16 as 2 bytes, u32 as 4 bytes).

| Tag | Name | Type |
|---|---|---|
| 1 | app_id | string (reverse-DNS, e.g. `com.acme.studio`) |
| 2 | name | string |
| 3 | version | string (semver-ish, compared numerically by the updater) |
| 4 | publisher | string |
| 5 | scope | enum: 0 = per-user, 1 = machine, 2 = auto |
| 6 | install_dir | string template (`${LOCALAPPDATA}\Programs\...`) |
| 7 | launch | string, path relative to install dir |
| 8 | icon_resource_id | u16 |
| 9 | flags | u32 (bit 0: unsigned-allowed warning, bit 1: no-arp) |
| 10 | update_manifest | string, may be empty |
| 11 | url | string, optional; omitted when empty (apps & features `URLInfoAbout`) |
| 12 | help_url | string, optional; omitted when empty (apps & features `HelpLink`) |
| 13 | min_windows_build | u32, optional; omitted when 0 (`RtlGetVersion().dwBuildNumber` floor) |
| 14 | license_text | string (UTF-8), optional; omitted when empty; embedded license document shown on scene 2 |
| 15 | install_size | u64, optional; omitted when 0; total uncompressed payload size shown on the Options scene |
| 16 | ui_style | u16, optional; omitted when 0 (windows); 1 = pkg step rail, 2 = drag-to-install. `Plan::validate` requires scene 10 for pkg, scene 11 (and no 1/3/10) for drag, and forbids 10/11 in windows style |

## Ops section

The install engine builds a DAG from these records and executes it with a
write-ahead journal. Each op is:

```
op_code u16 | flags u16 | length u32 | fields...
```

Op payload fields are TLV records; the tag numbers below are scoped to their
op. Field types: string = `length u32 | bytes`; bytes = `length u32 | data`;
u8/u16/u32 = 1/2/4 bytes.

Every path in an op is relative to the install directory (`meta.install_dir`),
uses `/` separators, and follows the archive path rules; an absolute path,
drive letter, or `..` component is rejected. The runtime creates the install
directory itself before executing ops.

| Code | Op | Fields |
|---|---|---|
| 1 | CREATE_DIR | 1: path string; 2: attrs u32 |
| 2 | WRITE_FILE | 1: file_id u32; 2: path string; 3: attrs u32; 4: optional component `option_id` u32; 5: optional component label string. Op flags: bit 0 overwrite, bit 1 backup existing, bit 2 component toggle checked by default |
| 3 | DELETE_FILE | 1: path string. Op flags: bit 0 allow missing. The runtime journals a restore entry and renames the target aside (write-ahead), so rollback after a later failure restores the deleted file; committed cleanup removes the backup |
| 4 | REG_SET | 1: hive u16; 2: key string; 3: value name string (empty = default value); 4: type u16; 5: data bytes |
| 5 | REG_DELETE | 1: hive u16; 2: key string; 3: value name string. Op flags: bit 0 delete whole key |
| 6 | SHORTCUT | 1: location u16; 2: name string (no `.lnk`); 3: target string; 4: args string; 5: aumid string; 6: icon string; 7: optional `option_id` u32. Op flags: bit 1 toggle checked by default |
| 7 | ASSOC | 1: extension string; 2: prog_id string; 3: verb string, repeated, each `verb=command` |
| 8 | ENV_SET | 1: scope u16; 2: name string; 3: value string. Op flags: bit 0 append to PATH |
| 9 | PREREQ | 1: command line string; 2: success exit code u32 (repeated); 3: reboot exit code u32 |
| 10 | RUN_ON_FINISH | 1: command string; 2: args string. Op flags: bit 0 prompt |
| 11 | SERVICE | reserved; writer never emits, reader skips with a warning |
| 12 | TASK | reserved; writer never emits, reader skips with a warning |

Enums:

- Hive: 0 HKCU, 1 HKLM, 2 HKCR, 3 HKU.
- Registry type: 0 REG_SZ, 1 REG_EXPAND_SZ, 2 REG_DWORD (4 bytes LE),
  3 REG_QWORD (8 bytes LE), 4 REG_BINARY, 5 REG_MULTI_SZ. String-like types
  store UTF-16LE bytes in `data`.
- Shortcut location: 0 desktop, 1 start menu, 2 startup.
- ENV_SET scope: 0 user, 1 machine.
- A `SHORTCUT` with optional `option_id` (tag 7, omitted when 0) gets an
  Options checkbox; when unchecked the `.lnk` is not created. Flag bit 1 marks
  the toggle checked by default, which silent installs honor.
- A `WRITE_FILE` with a component `option_id` (tag 4) and label (tag 5; both
  present together or both absent) gets a toggle on the pkg Customize scene;
  when off, the file is skipped (bit 2 marks it checked by default, honored
  by silent and drag installs). `default_on = false` is only authorable in
  pkg style. Skipped files are not journaled.

v2 executes ops 1-10; ops 11 and 12 are reserved and skipped with a warning.
`PREREQ` (9) runs before any directory, file or registry change, honoring
`success_codes` and treating `reboot_code` as a reboot recommendation;
`ASSOC` (7) registers extensions/ProgIDs/verb commands under
`HKCU\Software\Classes` (per-user) or `HKCR` (machine), journaled for rollback
and uninstall; `RUN_ON_FINISH` (10) collects commands for Finish (op flag bit 0
prompts, ignored in silent mode, `/NOLAUNCH`, sandbox and dev previews). In
`ASSOC`, `PREREQ` and `RUN_ON_FINISH` command strings, `${INSTALLDIR}` expands
to the resolved install directory. No op may name a path that escapes the
install directory.

The uninstaller and Apps & Features registration are runtime behavior driven
by the meta section (journal + `name`, `version`, `publisher`,
`icon_resource_id`, `flags`); they are not ops and do not appear in the DAG.
ARP writes are attributed to the resolved install scope (HKCU for per-user,
HKLM for machine).

`file_id` indexes the archive index described in `archive.md`, which lists the
payload files plus `unins000.exe` sorted by path. At runtime, after reading
the index, a `WRITE_FILE` is invalid unless `file_id` is in range and the index
entry's path equals the op's path. No op may name a file outside the recorded
manifest; uninstall removes only journal entries.

## Scenes section

Pages shown by the UI runtime. Each scene is:

```
scene_id u16 | layout u16 | length u32 | elements[]
```

Built-in scene IDs: 1 welcome, 2 license, 3 options, 4 progress, 5 finish,
6 maintenance, 7 uninstall, 8 failure, 9 update, 10 customize (pkg style
only), 11 drag (drag style only). Scene *order* in the plan is the runtime's
navigation order, so the writer emits the pkg flow as 1, [2,] 3, 10, 4, 5, 8
and the drag flow as 11, [2,] 4, 5, 8.

Layout variants: 0 centered, 1 hero-left, 2 split, 3 compact (update window),
4 rail (pkg style: left step rail + content).

Each element is:

```
kind u16 | flags u16 | length u32 | props TLV...
```

The section payload is a sequence of scene records. Within a scene, elements
appear in child order. Element props are TLV records:

| Prop tag | Name | Type |
|---|---|---|
| 1 | text_id | u32 |
| 2 | bind | u32 |
| 3 | style_id | u16 |
| 4 | icon_id | u16 |
| 5 | flags | u32 |
| 6 | action | u16 (buttons) |

Element header `flags` and prop 5 `flags` are reserved and written as 0 in v2;
the runtime ignores unknown bits. Elements without text omit `text_id`.
`text_id` must resolve in the default locale, except the optional `license.*`
step/title/body/accept/continue keys, which fall back to English in the
runtime so older locale tables remain valid.

`bind` values: 0 none, 1 overall progress (0..1), 2 stage text, 3 percent text,
4 failure detail, 5 install directory path, 6 scrollable license document
(from meta tag 14). Unknown `bind` values are treated
as 0. `style_id` 0 is the theme default, 1 is an eyebrow (step label), 2 is detail
text; other values are reserved. `icon_id` 0 is none. Button
`action`: 0 none, 1 next, 2 back, 3 install, 4 cancel, 5 close, 6 retry,
7 browse (open the runtime folder picker for the install-directory field,
  titled by `options.browse_title`; the chosen folder gets the app folder name
  appended unless its leaf already matches, so picking `D:\Apps` installs into
  `D:\Apps\<AppFolder>`), 8 repair, 9 uninstall-now, 10 goto-uninstall
(actions 8-10 exist only in runtime-built maintenance scenes — scene 6 in
setup `--repair` mode and in the uninstaller — and are never emitted by the
writer into a plan);
unknown actions are treated as 0. No script evaluation occurs anywhere.

**Repair:** `setup.exe --repair` (optionally `/S`) verifies the committed
`unins000.dat` journal against the setup archive: every journaled file must
exist with the recorded BLAKE3/size, missing or corrupt files are
re-extracted, missing shortcuts are recreated, and the journal is rewritten
(replaced entries are journaled fresh; intermediate `.xwi-bak` backups are
removed before commit). Registry, association, and environment drift is
intentionally not repaired. The uninstaller carries no archive, so its
maintenance Repair button delegates to a Setup executable found next to the
install; silent `unins000.exe --repair /S` exits 3 with guidance instead.

## Theme section

Design tokens only — this is what keeps skins from turning into 2003.

The theme payload is a sequence of TLV tokens. Tags 1-30 and 33-35 are required
and each appears exactly once; 31 and 32 are optional variant palettes; 36-39
are optional motion extras and branding and are emitted only when used or
non-default (so themes without them keep the v2 byte layout). Colors are four
bytes `r u8 | g u8 | b u8 | a u8` (non-premultiplied). f32 is IEEE-754
little-endian. Unknown tags are skipped.

| Tag | Token | Type |
|---|---|---|
| 1 | colors.bg | color |
| 2 | colors.surface | color |
| 3 | colors.surface_alt | color |
| 4 | colors.text | color |
| 5 | colors.muted | color |
| 6 | colors.accent | color; `00 00 00 00` means "use the system accent" |
| 7 | colors.border | color |
| 8 | colors.success | color |
| 9 | colors.danger | color |
| 10 | colors.on_accent | color |
| 11 | radii.control | f32 |
| 12 | radii.card | f32 |
| 13 | spacing.base | f32 |
| 14 | spacing.scale | f32 |
| 15 | type.family | string (UTF-8; empty = system UI font) |
| 16 | type.display_scale | f32 |
| 17 | type.body_scale | f32 |
| 18 | type.caption_scale | f32 |
| 19 | type.weight_display | u16 (100-999) |
| 20 | type.weight_body | u16 (100-999) |
| 21 | motion.enter_ms | u16 |
| 22 | motion.exit_ms | u16 |
| 23 | motion.curve_id | u16 (0 ease-out, 1 spring, 2 ease-in, 3 ease-in-out, 4 linear) |
| 24 | motion.spring_stiffness | f32 |
| 25 | motion.spring_damping | f32 |
| 26 | chrome.backdrop | u16 (0 solid, 1 gradient, 2 mica, 3 acrylic) |
| 27 | chrome.corner | u16 (0 square, 1 round) |
| 28 | assets.logo_file_id | u32 (0 = none) |
| 29 | assets.hero_file_id | u32 (0 = none) |
| 30 | assets.icon_set_id | u16 (0 = default) |
| 31 | light palette | 10 colors in the order of tags 1–10 (optional) |
| 32 | dark palette | 10 colors in the order of tags 1–10 (optional) |
| 33 | type sizes | 7 f32: title, heading, body, caption, button, percent, logo (DIP) |
| 34 | layout | u16 density (0 compact, 1 cozy, 2 relaxed), u16 progress style (0 ring, 1 bar), four u8 booleans (brand, medallion, scope, publisher), u16 button align (0 trailing, 1 centered), u16 window width, u16 window height |
| 35 | component geometry | 5 f32: card border, control border, ring stroke, ring radius, button height (DIP) |
| 36 | motion extras | 5 u16: hover_ms, press_ms, stagger_ms, progress_ms, progress_curve (same enum as tag 23). Optional; omitted when all equal defaults 110 / 70 / 45 / 420 / 1 (spring). |
| 37 | branding logo | Raw encoded image bytes (PNG, JPEG, BMP or GIF magic; at most 1 MiB). Optional; omitted when empty. |
| 38 | branding hero | Raw encoded image bytes (same formats; at most 4 MiB). Optional; omitted when empty. |
| 39 | branding hero_opacity | f32 in 0..=1 (default 0.35). Optional; omitted at the default. |
| 40 | drag feel | u16 icon_size (0 or 48..=320 DIP), 8 f32 (follow stiffness 1..=4000, follow damping 0..=400, lift scale 0..=0.5, tilt degrees 0..=30, magnet radius 0..=2, magnet strength 0..=1, pulse 0..=0.5, motion amount 0..=3), u16 arrow style (0 curved, 1 straight, 2 flow, 3 none), u8 show title. Optional; omitted when all fields equal defaults. |
| 41 | design axes & pacing | 5 u16 (10 bytes): composition (0 auto, 1 editorial, 2 floating-card, 3 band, 4 luna-rail, 5 aqua-sheet, 6 candy-shell), material (0 auto, 1 flat, 2 mica, 3 paper, 4 frosted, 5 ink, 6 soft-card, 7 aqua, 8 luna, 9 candy, 10 chrome, 11 cyber, 12 sticker), type_voice (0 system-ui, 1 editorial-serif, 2 mono, 3 condensed, 4 humanist), min_install_ms (0..=10000 or 0xFFFF = default 1400), min_stage_ms (0..=10000 or 0xFFFF = default 300). Optional; omitted when all fields equal defaults. |

The runtime picks the light or dark palette from the OS setting, overrides
`bg`/`surface` from the high-contrast palette, and disables Mica/acrylic when
high contrast is active. Palette variants are opt-in: tag 31 / tag 32 is
emitted only when the theme file defines a light / dark variant palette, and a
theme that defines only `[color]` keeps that palette in either OS mode rather
than inheriting a built-in variant. The runtime maps accent to the system
accent when tag 6 is all-zero. Tags 28-29 are always 0; UI asset references are
deferred. Every numeric token (33-40) is consumed by the runtime - none are
decorative

Motion extras (tag 36): `hover_ms` smooths hover fades, `press_ms` smooths
press feedback, `stagger_ms` delays each scene element's entrance
(`0` disables staggering), and `progress_ms` / `progress_curve` drive the
progress element. When `progress_curve` is spring (`1`) the progress value uses
the spring model (tags 24-25); other curves use the time-based `progress_ms`
transition. Curve `1` (spring) uses tags 24-25; the other curves are fixed
shapes (`ease-out`, `ease-in`, `ease-in-out`, linear). Reduced motion snaps
animation layers to their final state.

Branding (tags 37-39): the runtime decodes logo and hero with WIC into
premultiplied BGRA bitmaps. The hero is cover-fitted across the window with
multiplied `hero_opacity` and is skipped in high contrast; the logo is
aspect-fitted into the brand slot (replacing the vector letter mark when
`show_brand` is active). Decoding happens off the first-frame path: the window
presents the steady vector palette first and fades decoded images in when ready.
A decode failure is logged and falls back to the vector mark; empty branding
leaves the built-in look. `--snapshot` renders the steady, deterministic frame
(no animation layers) and decodes branding synchronously before writing.

Design axes (tag 41): `composition` overrides scene layout geometry
(editorial hairline column, centered floating card, top hero band),
`material` overrides DWM backdrop and surface framing, and `type_voice`
selects an inbox Windows font for every text role. `min_install_ms` /
`min_stage_ms` add cancellable pre-commit pacing at stage boundaries so
short installs remain readable; `0` disables pacing and `0xFFFF` means the
runtime default (1400 / 300 ms). Silent installs never pace.

Drag feel (tag 40): the held icon follows the pointer 1:1, clamped inside the
client area below the caption strip; `follow_stiffness` / `follow_damping`
smooth only the velocity signal feeding `lift_scale`/`tilt_degrees`; magnet
radius/strength pull it toward the folder, `pulse_amount`
breathes the folder while magnetised, and `motion_amount` scales idle motion
(0 = calm still poster, also frozen under reduced motion). `arrow_style`
selects the artwork arrow (curved bezier, straight, animated dash flow toward
the folder, or none); `icon_size` 0 follows `type.logo`. Older readers skip
tag 40/41 and use built-in defaults.

## Locales section

The section payload is a sequence of locale TLV records (tag 1, version 1).
Each record payload is:

```
locale_id string | rtl u8 | string_count u32 | entries[]
entry: string_id u32 | text string
```

The first locale record is the default locale. Entries are sorted by
`string_id` (unsigned ascending); duplicate `string_id`s in one locale are
rejected.

The builder derives string IDs from the string key:

```
string_id = u32::from_le_bytes(BLAKE3("xwi.string:" || key)[0..4]) & 0x7FFF_FFFF
```

A `string_id` collision between two keys is a build error. Because the ID
depends only on the key, adding strings never renumbers existing ones. All
locales must define the same key set (the builder enforces this; readers only
require that every `text_id` referenced by a scene exists in the default
locale).

The runtime locates the few strings it formats itself — `progress.percent` and
the `progress.stage.*` keys — by computing the same ID from the key with the
formula above. Locale tables must contain them; the runtime falls back to
English text if a key is missing.

Placeholders are `{0}`, `{1}` and `{name}` with a simple formatter in the
runtime. Plural forms are separate keys (`<key>.one`, `<key>.other`) chosen by
the runtime. Text must not be assumed to fit: all layout is measured and wraps.

## Slices section

The section payload is a sequence of slice TLV records (tag 1, version 1).
Each record payload is:

```
name string | size u64 | sha256[32]
```

`name` is a bare file name (`Setup-1.bin`, `Setup-2.bin`, ...) in numeric
order, `size` is the exact byte length of the slice file, and `sha256` is the
SHA-256 of its bytes. An empty payload means single mode (blocks live in the
`Setup.exe` overlay). When slices are listed the archive index is empty in
single-exe terms: `Setup.exe` carries no blocks, and each slice carries blocks
plus its own index (see `archive.md`).

## Payload index (archive, not in the plan)

The index is shared with the archive (`archive.md`). In single mode it is
written after the payload blocks in the setup exe overlay (`index_offset` in
the archive footer); in sliced mode each slice carries its own copy. Its first
field is `file_count u32`, followed by `file_count` entries:

```
path string | file_id u32 | size u64 | hash[32] | codec u16 | block_offset u64 | compressed_size u64 | attrs u32
```

Entries are sorted by `path` (UTF-8 byte order), and `file_id` equals the
entry's zero-based position. `path` uses `/` separators and must pass the path
validation rules in `archive.md`; duplicate paths and case-insensitive
collisions are rejected. `hash` is BLAKE3-256 of the uncompressed bytes.
`codec` is 0 (stored) or 1 (zstd); other values are rejected. In single mode
`block_offset` is absolute from the start of `Setup.exe`; in a slice it is
relative to the start of that slice file's blocks region (byte 0 of the slice).
Sliced mode assigns consecutive entries (in `file_id` order) to slices: slice
1 holds the first entries, slice 2 the next, and so on, and each slice's index
lists exactly the entries stored in it.

## Runtime invariants

1. Reject `blob_size` larger than the containing resource.
2. Reject any section whose offset+length overflows or exceeds the blob, and
   reject sections that overlap each other or the header.
3. Reject duplicate `scene_id`, duplicate meta/theme tokens, duplicate slice
   names, and unresolvable `text_id` references. After loading the archive
   index, reject duplicate `file_id`s and every `WRITE_FILE` whose `file_id` is
   out of range or whose path differs from the index entry.
4. Unknown ops/elements and unknown TLV tags are skipped with a warning in the
   log, never executed. Unknown enum values are rejected at the point of use.
5. Every slice name must be a bare file name passing the archive path rules.
6. Every count and length is bounds-checked against the containing buffer
   before it is used; a truncated record is an error, never a partial read.
