# Build and signing order

The order below is fixed. Two of these steps are load-bearing:

- The uninstaller is a **separate signed binary**, never a slice of `setup.exe`.
- `setup.exe` is signed **after** the payload overlay is appended, because
  Authenticode hashes the whole file.

## 1. Prepare the uninstaller

`stub-x64.exe` is the engine with no payload. For each app:

1. Copy the stub to a temporary `unins.exe`.
2. Patch resources:
   - mode marker = `uninstall` (read by the engine at startup)
   - app icon (`RT_GROUP_ICON` / `RT_ICON`)
   - version info (`RT_VERSION`): product name, version, publisher
   - embedded application manifest (`RT_MANIFEST`, `asInvoker`)
3. Sign `unins.exe` with the app's signing profile.
4. Verify the signature (`signtool verify /pa /all`).

The uninstaller carries no plan and no payload. Its UI is the engine's built-in
uninstall scene (ID 7). Per-app strings, theme overrides, and the journal live
in `unins000.dat` written at install time, so the signed binary never mutates.

## 2. Build the payload archive

1. Walk the payload directory. Validate every path (see `archive.md`).
2. Add the signed `unins.exe` as a file entry (`unins000.exe`).
3. Compress each file to a zstd frame (level 19 release, 3 dev).
4. Build the index: path, file id, size, BLAKE3, codec, offset, compressed size,
   attributes.
5. Sort entries by path and pin block offsets so the archive is deterministic.
6. If total size exceeds the single-exe budget, emit slices and record their
   names, sizes, and SHA-256 in the plan.

## 3. Finalize the plan

The plan holds no archive index and no index offset/size. Its ops reference
`file_id`s from the sorted file list (payload files plus `unins000.exe`). In
sliced mode it also lists each slice name, byte size, and SHA-256. Compile it
with `xwi-format` and hash it for the build report.

## 4. Patch the setup stub

1. Copy the stub to the output name.
2. Patch resources: icon, version info, application manifest (`asInvoker`),
   and the plan blob (`RT_RCDATA`, id `XWI_PLAN`).
3. Append the payload blocks, index, and footer to the PE overlay.
4. Recompute the PE checksum (the signer also does this, but keep it valid for
   unsigned/dev builds).
5. Do **not** sign yet.

## 5. Sign last

1. Sign `Setup.exe` with SHA-256 and an RFC 3161 timestamp.
2. Verify (`signtool verify /pa /all`).
3. Write `Setup-<version>.sha256`.
4. Optional CI gate: submit to VirusTotal and fail above zero detections.

## What the installer does at runtime

- Does **not** call `WinVerifyTrust` on itself before first paint. Hashing a
  large overlay would stall startup. Payload integrity comes from per-file
  BLAKE3 checks during extraction.
- Optionally verifies its own signature in a background thread *after* the
  first frame and shows a "Signed by …" chip when it succeeds.
- Never extracts an executable to `%TEMP%` and `LoadLibrary`s it. The engine is
  statically linked; the payload is data.

## `unins000.dat`

Written next to `unins000.exe` at install time. Layout:

```
magic "XWIDAT1\0" | version u16 (= 2) | flags u16 | payload_size u32
[ journal: file/registry/shortcut entries + hashes ]
[ arp: display name, version, publisher, icon, install location ]
[ overrides: locale strings, theme tokens, uninstaller window title ]
[ install options: scope, launch path, telemetry choice ]
```

The header `version` is currently `2`; a reader refuses any other value
(`UnsupportedVersion`). Version 2 widened the override theme tokens from tags
`1..=30` to `1..=39`, so the uninstaller can replay the full theme surface
(variant palettes, type sizes, layout flags, component geometry, motion
extras and branding images + hero opacity) from `unins000.dat` without a plan.
Override theme tokens use the plan theme tag numbers and their raw value bytes
(`plan-format.md`); tags 36-39 are optional and omitted when default/empty.
Unknown tags are skipped by readers, duplicate tags are rejected by validation,
and the writer rejects tags outside `1..=39`. Override strings are
`(string_id, text)` pairs keyed by the same BLAKE3-derived IDs as the plan.
Sections are TLV records (`tag u16 | version u16 | length u32 | payload`);
sections with a version newer than the reader supports are skipped, while
unknown *header* versions are fatal.

The journal is append-only during install and fsync'd before the commit step.
Journal entries are tagged by kind: file, shortcut, registry, directory, and
(kind `5`) restore `{ path, backup }`. During an upgrade the runtime copies a
replaced payload file or shortcut aside as `<file>.xwi-bak-<pid>`, journals the
restore entry before overwriting (and backs up the previous `unins000.dat` the
same way before writing the new uncommitted journal), then strips restore
entries and deletes backups on a successful commit. A rolled-back or crashed
update restores the previous files, shortcuts and committed journal, so v1
remains installed and uninstallable. If the uninstaller finds an incomplete
journal, it offers repair/rollback rather than deleting blindly.

## Signing profiles

Secrets never live in the repo. `~/.config/xwi/sign.toml`:

```toml
[profiles.acme]
provider = "command"
command  = 'signtool sign /fd sha256 /tr http://timestamp.digicert.com /td sha256 /f "%CERT%" /p "%PASS%" "%FILE%"'

[profiles.acme-artifact]
provider = "artifact-signing"
endpoint = "https://eus.codesigning.azure.net/"
account  = "acme-signing"
profile  = "acme-release"
```

`xwi sign` expands `%CERT%`, `%PASS%`, `%FILE%` from the environment or an
interactive prompt. Cloud-HSM OV certificates (Certum and similar) are a
first-class path; Azure Artifact Signing (formerly Trusted Signing) is one
provider, not the only one. Signing does not guarantee SmartScreen reputation;
new certificates and CA changes still trigger warnings until reputation builds.
