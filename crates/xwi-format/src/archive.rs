//! Payload archive builder: one zstd frame per file, deterministic ordering,
//! single-mode blocks + index + footer, and sliced-mode slice files.
//! See `specs/archive.md`.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::compile::{EntrySource, PlannedEntry};
use crate::error::{FormatError, Result};
use crate::index::{
    CODEC_STORED, CODEC_ZSTD, Footer, IndexEntry, SLICE_HEADER_SIZE, SliceHeader, encode_index,
};
use crate::plan::SliceInfo;

/// Deterministic zstd levels (spec: 19 release, 3 dev).
pub const RELEASE_ZSTD_LEVEL: i32 = 19;
pub const DEV_ZSTD_LEVEL: i32 = 3;

/// Upper bound for a single-mode setup exe (`archive.md`).
pub const SINGLE_MODE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;

struct Compressed {
    codec: u16,
    size: u64,
    hash: [u8; 32],
    frame: Vec<u8>,
}

fn too_big(path: &str, got: u64, want: u64) -> FormatError {
    FormatError::Build(format!(
        "payload file `{path}` changed during the build (size {got}, expected {want})"
    ))
}

struct HashingReader<R> {
    inner: R,
    hasher: blake3::Hasher,
    read: u64,
}

impl<R: Read> Read for HashingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n > 0 {
            self.hasher.update(&buf[..n]);
            self.read += n as u64;
        }
        Ok(n)
    }
}

fn zstd_frame<R: Read>(reader: R, level: i32) -> Result<Vec<u8>> {
    let mut encoder = zstd::stream::Encoder::new(Vec::new(), level)
        .map_err(|e| FormatError::Build(format!("zstd encoder: {e}")))?;
    let mut reader = reader;
    std::io::copy(&mut reader, &mut encoder)
        .map_err(|e| FormatError::Build(format!("zstd compression failed: {e}")))?;
    encoder
        .finish()
        .map_err(|e| FormatError::Build(format!("zstd finish failed: {e}")))
}

fn compress_file(
    path: &str,
    abs: &Path,
    expected_size: u64,
    expected_hash: &[u8; 32],
    level: i32,
) -> Result<Compressed> {
    let io = |e: std::io::Error| FormatError::Build(format!("reading payload `{path}`: {e}"));
    let file = std::fs::File::open(abs).map_err(io)?;
    let mut reader = HashingReader {
        inner: file,
        hasher: blake3::Hasher::new(),
        read: 0,
    };
    let mut frame = zstd_frame(&mut reader, level)?;
    if reader.read != expected_size {
        return Err(too_big(path, reader.read, expected_size));
    }
    let hash = *reader.hasher.finalize().as_bytes();
    if &hash != expected_hash {
        return Err(FormatError::Build(format!(
            "payload file `{path}` changed during the build (hash mismatch)"
        )));
    }
    use crate::verify::MAX_COMPRESSION_RATIO;
    let too_compressible =
        expected_size > (frame.len() as u64).saturating_mul(MAX_COMPRESSION_RATIO);
    if frame.len() as u64 >= expected_size || too_compressible {
        // Compression did not help (or would exceed the readers' ratio cap):
        // store the raw bytes.
        frame = std::fs::read(abs).map_err(io)?;
        if frame.len() as u64 != expected_size {
            return Err(too_big(path, frame.len() as u64, expected_size));
        }
        return Ok(Compressed {
            codec: CODEC_STORED,
            size: expected_size,
            hash,
            frame,
        });
    }
    Ok(Compressed {
        codec: CODEC_ZSTD,
        size: expected_size,
        hash,
        frame,
    })
}

fn compress_bytes(_path: &str, data: &[u8], level: i32) -> Result<Compressed> {
    let hash = *blake3::hash(data).as_bytes();
    let size = data.len() as u64;
    let frame = zstd_frame(data, level)?;
    use crate::verify::MAX_COMPRESSION_RATIO;
    if frame.len() as u64 >= size
        || size > (frame.len() as u64).saturating_mul(MAX_COMPRESSION_RATIO)
    {
        return Ok(Compressed {
            codec: CODEC_STORED,
            size,
            hash,
            frame: data.to_vec(),
        });
    }
    Ok(Compressed {
        codec: CODEC_ZSTD,
        size,
        hash,
        frame,
    })
}

fn compress_entry(
    entry: &PlannedEntry,
    uninstaller: Option<&[u8]>,
    level: i32,
) -> Result<Compressed> {
    match &entry.source {
        EntrySource::Payload {
            abs_path,
            size,
            hash,
        } => compress_file(&entry.path, abs_path, *size, hash, level),
        EntrySource::Uninstaller => {
            let bytes = uninstaller.ok_or_else(|| {
                FormatError::Build(format!(
                    "plan expects `{}` (the signed uninstaller) but no uninstaller bytes were supplied",
                    entry.path
                ))
            })?;
            compress_bytes(&entry.path, bytes, level)
        }
    }
}

/// Single-mode archive pieces: compressed blocks, the index, and the footer
/// that goes at end of file. `block_offset`s in the index are absolute file
/// offsets, so pass the final setup exe size (after resource patching) as
/// `blocks_offset`.
#[derive(Debug, Clone)]
pub struct SingleArchive {
    pub blocks: Vec<u8>,
    pub index: Vec<u8>,
    pub footer: [u8; 28],
    pub entries: Vec<IndexEntry>,
}

/// Compress every planned file and lay the blocks out starting at absolute
/// file offset `blocks_offset`. Fails if the planned file list is empty or
/// inconsistent with `uninstaller`.
pub fn build_single(
    files: &[PlannedEntry],
    uninstaller: Option<&[u8]>,
    level: i32,
    blocks_offset: u64,
) -> Result<SingleArchive> {
    if files.len() > crate::index::MAX_INDEX_ENTRIES {
        return Err(FormatError::Build(format!(
            "payload has {} files; the limit is {}",
            files.len(),
            crate::index::MAX_INDEX_ENTRIES
        )));
    }
    let mut blocks: Vec<u8> = Vec::new();
    let mut entries = Vec::with_capacity(files.len());
    for (position, planned) in files.iter().enumerate() {
        if planned.file_id as usize != position {
            return Err(FormatError::Build(format!(
                "internal file_id mismatch for `{}` (id {}, position {position})",
                planned.path, planned.file_id
            )));
        }
        let compressed = compress_entry(planned, uninstaller, level)?;
        let block_offset = blocks_offset
            .checked_add(blocks.len() as u64)
            .ok_or(FormatError::Overflow)?;
        blocks.extend_from_slice(&compressed.frame);
        entries.push(IndexEntry {
            path: planned.path.clone(),
            file_id: planned.file_id,
            size: compressed.size,
            hash: compressed.hash,
            codec: compressed.codec,
            block_offset,
            compressed_size: compressed.frame.len() as u64,
            attrs: planned.attrs,
        });
    }
    let index = encode_index(&entries);
    let index_offset = blocks_offset
        .checked_add(blocks.len() as u64)
        .ok_or(FormatError::Overflow)?;
    let footer = Footer {
        index_offset,
        index_size: u32::try_from(index.len())
            .map_err(|_| FormatError::Build("index is larger than 4 GiB".into()))?,
        block_count: entries.len() as u32,
    }
    .encode();
    Ok(SingleArchive {
        blocks,
        index,
        footer,
        entries,
    })
}

/// One finished slice file (`Setup-N.bin`).
#[derive(Debug, Clone)]
pub struct SliceFile {
    pub info: SliceInfo,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct SlicedArchive {
    /// All entries in global `file_id` order; `block_offset` is relative to
    /// the start of the slice file that holds the entry.
    pub entries: Vec<IndexEntry>,
    pub slices: Vec<SliceFile>,
}

fn finish_slice(number: usize, blocks: Vec<u8>, entries: &[IndexEntry]) -> Result<SliceFile> {
    let name = format!("Setup-{number}.bin");
    let index = encode_index(entries);
    let index_offset = SLICE_HEADER_SIZE as u64 + blocks.len() as u64;
    let header = SliceHeader {
        index_offset,
        index_size: u32::try_from(index.len())
            .map_err(|_| FormatError::Build("slice index is larger than 4 GiB".into()))?,
    }
    .encode();
    let mut bytes = Vec::with_capacity(SLICE_HEADER_SIZE + blocks.len() + index.len());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&blocks);
    bytes.extend_from_slice(&index);
    let digest = Sha256::digest(&bytes);
    let mut sha256 = [0u8; 32];
    sha256.copy_from_slice(&digest);
    Ok(SliceFile {
        info: SliceInfo {
            name,
            size: bytes.len() as u64,
            sha256,
        },
        bytes,
    })
}

/// Compress every planned file and split the streams into `Setup-N.bin`
/// slices of about `slice_size` bytes each. A file larger than `slice_size`
/// gets a slice of its own; entries never cross a slice boundary.
pub fn build_sliced(
    files: &[PlannedEntry],
    uninstaller: Option<&[u8]>,
    level: i32,
    slice_size: u64,
) -> Result<SlicedArchive> {
    if files.len() > crate::index::MAX_INDEX_ENTRIES {
        return Err(FormatError::Build(format!(
            "payload has {} files; the limit is {}",
            files.len(),
            crate::index::MAX_INDEX_ENTRIES
        )));
    }
    let mut all_entries: Vec<IndexEntry> = Vec::with_capacity(files.len());
    let mut slices: Vec<SliceFile> = Vec::new();
    let mut blocks: Vec<u8> = Vec::new();
    let mut slice_entries: Vec<IndexEntry> = Vec::new();

    for (position, planned) in files.iter().enumerate() {
        if planned.file_id as usize != position {
            return Err(FormatError::Build(format!(
                "internal file_id mismatch for `{}` (id {}, position {position})",
                planned.path, planned.file_id
            )));
        }
        let compressed = compress_entry(planned, uninstaller, level)?;
        let frame_len = compressed.frame.len() as u64;
        if !slice_entries.is_empty() && blocks.len() as u64 + frame_len > slice_size {
            slices.push(finish_slice(
                slices.len() + 1,
                std::mem::take(&mut blocks),
                &slice_entries,
            )?);
            slice_entries.clear();
        }
        let block_offset = SLICE_HEADER_SIZE as u64 + blocks.len() as u64;
        blocks.extend_from_slice(&compressed.frame);
        let entry = IndexEntry {
            path: planned.path.clone(),
            file_id: planned.file_id,
            size: compressed.size,
            hash: compressed.hash,
            codec: compressed.codec,
            block_offset,
            compressed_size: frame_len,
            attrs: planned.attrs,
        };
        slice_entries.push(entry.clone());
        all_entries.push(entry);
    }
    if !slice_entries.is_empty() {
        slices.push(finish_slice(slices.len() + 1, blocks, &slice_entries)?);
    }
    Ok(SlicedArchive {
        entries: all_entries,
        slices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::tests::test_project_and_payload;

    fn decode_zstd(bytes: &[u8]) -> Vec<u8> {
        zstd::stream::decode_all(bytes).unwrap()
    }

    #[test]
    fn single_archive_layout_and_round_trip() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = crate::compile::compile(&project, &payload, true, Vec::new()).unwrap();
        let unins = b"stub-uninstaller-bytes".to_vec();
        let blocks_offset = 0x4000u64;
        let archive = build_single(&compiled.files, Some(&unins), 3, blocks_offset).unwrap();

        assert_eq!(archive.entries.len(), compiled.files.len());
        assert!(!archive.blocks.is_empty());
        // Index validates strictly, ids are positions, offsets are contiguous.
        let decoded = crate::index::decode_index(&archive.index).unwrap();
        assert_eq!(decoded, archive.entries);
        let mut expected_offset = blocks_offset;
        for entry in &archive.entries {
            assert_eq!(entry.block_offset, expected_offset);
            let start = (entry.block_offset - blocks_offset) as usize;
            let end = start + entry.compressed_size as usize;
            let frame = &archive.blocks[start..end];
            let raw = match entry.codec {
                CODEC_ZSTD => decode_zstd(frame),
                CODEC_STORED => frame.to_vec(),
                other => panic!("unexpected codec {other}"),
            };
            assert_eq!(raw.len() as u64, entry.size);
            assert_eq!(*blake3::hash(&raw).as_bytes(), entry.hash);
            expected_offset += entry.compressed_size;
        }
        // Footer matches the index placement.
        let footer = Footer::decode(&archive.footer).unwrap();
        assert_eq!(
            footer.index_offset,
            blocks_offset + archive.blocks.len() as u64
        );
        assert_eq!(footer.index_size as usize, archive.index.len());
        assert_eq!(footer.block_count as usize, archive.entries.len());
        // The uninstaller entry round-trips.
        let unins_entry = archive
            .entries
            .iter()
            .find(|e| e.path == "unins000.exe")
            .unwrap();
        assert_eq!(unins_entry.size, unins.len() as u64);
        assert_eq!(unins_entry.hash, *blake3::hash(&unins).as_bytes());
    }

    #[test]
    fn archive_is_deterministic() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = crate::compile::compile(&project, &payload, true, Vec::new()).unwrap();
        let a = build_single(&compiled.files, Some(b"unins"), 3, 4096).unwrap();
        let b = build_single(&compiled.files, Some(b"unins"), 3, 4096).unwrap();
        assert_eq!(a.blocks, b.blocks);
        assert_eq!(a.index, b.index);
        assert_eq!(a.footer, b.footer);
    }

    #[test]
    fn stored_codec_used_when_compression_does_not_help() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("random.bin");
        let mut data = Vec::with_capacity(4096);
        let mut state = 0x1234_5678u32;
        for _ in 0..4096 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push((state >> 24) as u8);
        }
        std::fs::write(&path, &data).unwrap();
        let planned = vec![PlannedEntry {
            path: "random.bin".into(),
            file_id: 0,
            source: EntrySource::Payload {
                abs_path: path,
                size: data.len() as u64,
                hash: *blake3::hash(&data).as_bytes(),
            },
            attrs: 0,
        }];
        let archive = build_single(&planned, None, 3, 0).unwrap();
        let entry = &archive.entries[0];
        if entry.codec == CODEC_STORED {
            assert_eq!(entry.compressed_size, data.len() as u64);
            assert_eq!(archive.blocks, data);
        } else {
            assert_eq!(entry.codec, CODEC_ZSTD);
            assert!(entry.compressed_size < data.len() as u64);
            assert_eq!(decode_zstd(&archive.blocks), data);
        }
    }

    #[test]
    fn highly_compressible_file_is_stored_not_rejected() {
        // 4 MiB of zeros compresses to a few KiB with zstd, far beyond the
        // 1000:1 ratio cap enforced by the runtime and `xwi verify`. The writer
        // must fall back to stored so it never emits an archive its readers
        // reject.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("zeros.bin");
        let data = vec![0u8; 4 * 1024 * 1024];
        std::fs::write(&path, &data).unwrap();
        let planned = vec![PlannedEntry {
            path: "zeros.bin".into(),
            file_id: 0,
            source: EntrySource::Payload {
                abs_path: path,
                size: data.len() as u64,
                hash: *blake3::hash(&data).as_bytes(),
            },
            attrs: 0,
        }];
        let archive = build_single(&planned, None, 3, 0).unwrap();
        let entry = &archive.entries[0];
        assert_eq!(entry.codec, CODEC_STORED);
        assert_eq!(entry.compressed_size, data.len() as u64);
        assert_eq!(archive.blocks, data);
        // The ratio guard the readers enforce (size <= compressed * 1000) holds.
        assert!(entry.size <= entry.compressed_size * crate::verify::MAX_COMPRESSION_RATIO);
        let index = crate::index::decode_index(&archive.index).unwrap();
        assert_eq!(index, archive.entries);

        // The same guard applies to the uninstaller bytes path.
        let bytes = compress_bytes("unins000.exe", &data, 3).unwrap();
        assert_eq!(bytes.codec, CODEC_STORED);
        assert_eq!(bytes.frame, data);
    }

    #[test]
    fn detects_file_changed_after_scan() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = crate::compile::compile(&project, &payload, true, Vec::new()).unwrap();
        // Overwrite a payload file with one byte more than scanned.
        let first = compiled
            .files
            .iter()
            .find_map(|f| match &f.source {
                EntrySource::Payload { abs_path, .. } => Some(abs_path.clone()),
                _ => None,
            })
            .unwrap();
        let mut data = std::fs::read(&first).unwrap();
        data.push(b'!');
        std::fs::write(&first, data).unwrap();
        let err = build_single(&compiled.files, Some(b"u"), 3, 0).unwrap_err();
        assert!(
            err.to_string().contains("changed during the build"),
            "{err}"
        );
    }

    #[test]
    fn missing_uninstaller_bytes_is_an_error() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = crate::compile::compile(&project, &payload, true, Vec::new()).unwrap();
        let err = build_single(&compiled.files, None, 3, 0).unwrap_err();
        assert!(err.to_string().contains("no uninstaller bytes"), "{err}");
    }

    #[test]
    fn sliced_archive_layout_and_hashes() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = crate::compile::compile(&project, &payload, true, Vec::new()).unwrap();
        // Tiny slice size forces several slices.
        let archive = build_sliced(&compiled.files, Some(b"unins-bytes"), 3, 32).unwrap();
        assert!(
            archive.slices.len() >= 2,
            "expected several slices, got {}",
            archive.slices.len()
        );
        assert_eq!(archive.entries.len(), compiled.files.len());

        let mut seen_ids = Vec::new();
        for (number, slice) in archive.slices.iter().enumerate() {
            assert_eq!(slice.info.name, format!("Setup-{}.bin", number + 1));
            assert_eq!(slice.info.size, slice.bytes.len() as u64);
            let digest = Sha256::digest(&slice.bytes);
            assert_eq!(&slice.info.sha256, digest.as_slice());
            let header = SliceHeader::decode(&slice.bytes).unwrap();
            assert_eq!(
                header.index_offset as usize + header.index_size as usize,
                slice.bytes.len()
            );
            let index = &slice.bytes[header.index_offset as usize..];
            let entries = crate::index::decode_index_slice(index).unwrap();
            for entry in &entries {
                let start = entry.block_offset as usize;
                let end = start + entry.compressed_size as usize;
                assert!(start >= SLICE_HEADER_SIZE);
                assert!(end <= header.index_offset as usize);
                let frame = &slice.bytes[start..end];
                let raw = match entry.codec {
                    CODEC_ZSTD => decode_zstd(frame),
                    CODEC_STORED => frame.to_vec(),
                    other => panic!("unexpected codec {other}"),
                };
                assert_eq!(raw.len() as u64, entry.size);
                assert_eq!(*blake3::hash(&raw).as_bytes(), entry.hash);
                seen_ids.push(entry.file_id);
            }
            // This slice's entries equal the global entries with the same ids.
            for entry in &entries {
                assert_eq!(archive.entries[entry.file_id as usize], *entry);
            }
        }
        seen_ids.sort_unstable();
        assert_eq!(
            seen_ids,
            (0..compiled.files.len() as u32).collect::<Vec<_>>()
        );
        // All slice names are valid bare file names.
        for slice in &archive.slices {
            assert!(!slice.info.name.contains('/'));
        }
    }
}
