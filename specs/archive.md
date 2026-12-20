# Payload archive

The archive holds every file the installer writes, plus the signed uninstaller.
Two modes share the same index and block format.

## Modes

| Mode | When | Output |
|---|---|---|
| `single` | payload fits under the PE limit (default up to ~2 GB) | one `Setup.exe` with the payload in the PE overlay |
| `sliced` | large payloads (games, DAWs) | small signed `Setup.exe` + `Setup-1.bin`, `Setup-2.bin`, ... |

A PE file cannot exceed 4 GB because section and data-directory offsets are
32-bit. Authenticode also hashes the entire file, so a multi-gigabyte single
exe is both impossible at the top end and slow to verify. `xwi build --single`
fails with a clear error if the result would exceed 2 GB; `--sliced` is the
default above that.

## Single mode layout

```
[ PE image ......................... ]  signed by Authenticode
[ payload blocks ................... ]
[ index ............................ ]
[ footer (28 bytes) ................ ]
```

Footer at EOF:

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | magic `XWIARC1\0` |
| 8 | 8 | index_offset (u64, from start of file) |
| 16 | 4 | index_size (u32) |
| 20 | 4 | block_count (u32) |
| 24 | 2 | version (u16) = 1 |
| 26 | 2 | reserved (u16) = 0 |

The reader seeks to `file_size - 28`, validates the magic, and reads the index.
Sign **after** appending the overlay; never sign first and truncate later.

## Sliced mode layout

`Setup.exe` has the plan but no blocks and no archive overlay/footer. Each
slice file carries its own blocks and its own copy of the index:

| Offset | Size | Field |
|---|---|---|
| 0 | 8 | magic `XWISLICE` |
| 8 | 2 | version (u16) = 1 |
| 10 | 2 | reserved (u16) |
| 12 | 8 | index_offset (u64) |
| 20 | 4 | index_size (u32) |
| 24 | 4 | reserved (u32) |

Slice files are named `Setup-1.bin`, `Setup-2.bin`, ... and live next to
`Setup.exe`. The plan contains a slice table: file name, byte size, SHA-256.
The installer hashes each slice before reading it and reports the exact missing
or mismatched file. Each slice index lists only the entries stored in that
slice (with their global `file_id`s); entries are assigned to slices in
`file_id` order and entries never cross a slice boundary. Slices are data
files, not PEs, so they are not signed individually; the signed `Setup.exe`
(whose plan pins each slice SHA-256) is the authority.

## Index

```
file_count u32
file_count * entry
```

Entry:

```
path            string   (UTF-8, '/' separators, relative)
file_id         u32      (zero-based position in the full sorted file list;
                          slice indexes keep these global ids)
size            u64      (uncompressed)
hash            [32]     (BLAKE3 of uncompressed bytes)
codec           u16      (0 = stored, 1 = zstd)
block_offset    u64      (absolute file offset, or slice-relative)
compressed_size u64
attrs           u32      (bit 0 hidden, bit 1 system, bit 2 read-only)
```

## Blocks

v1 uses one zstd frame per file. A `codec` value of 2 is reserved for LZMA in a
later version; readers must reject unknown codecs with a clear error rather
than guessing.

Build determinism: fixed zstd level (19 release, 3 dev), no timestamps, entries
sorted by path, no dictionary, no multithreaded frame splitting. Two builds of
the same input must produce identical bytes before signing.

## Path validation

Every index path is checked before extraction. Reject:

- absolute paths, drive letters, UNC (`\\`, `//`)
- any `..` component
- alternate data streams (`:`), control characters, NUL
- reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`,
  `LPT1`..`LPT9`), including with extensions
- trailing dots or spaces
- case-insensitive collisions between entries
- paths longer than 32,767 UTF-16 units after expansion

During extraction, refuse to traverse reparse points (junctions/symlinks) and
open with `FILE_FLAG_OPEN_REPARSE_POINT` where the destination is checked.
Verify the file hash before the commit step, not after.

## Limits

| Limit | Value |
|---|---|
| files per archive | 1,000,000 |
| path length | 32,767 UTF-16 units |
| uncompressed file size | 4 TiB |
| total uncompressed | 16 TiB |
| decompression ratio cap | 1,000:1 per file, configurable down |

The runtime enforces the ratio cap and total budget before allocating.
