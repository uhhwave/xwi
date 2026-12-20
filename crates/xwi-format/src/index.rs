//! Payload index, archive footer, and slice header (see `specs/archive.md`).

use std::collections::HashSet;

use crate::error::{FormatError, Result};
use crate::paths::{collision_key, utf16_len, validate_index_path};
use crate::wire::{Reader, put_bytes, put_str};

pub const CODEC_STORED: u16 = 0;
pub const CODEC_ZSTD: u16 = 1;

pub const ATTR_HIDDEN: u32 = 1 << 0;
pub const ATTR_SYSTEM: u32 = 1 << 1;
pub const ATTR_READONLY: u32 = 1 << 2;

pub const MAX_INDEX_ENTRIES: usize = 1_000_000;

/// One payload file. `file_id` equals the entry's position in the index and
/// entries are sorted by `path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    pub path: String,
    pub file_id: u32,
    pub size: u64,
    /// BLAKE3-256 of the uncompressed bytes.
    pub hash: [u8; 32],
    /// 0 stored, 1 zstd.
    pub codec: u16,
    /// Absolute offset from the start of the setup exe (single) or slice file.
    pub block_offset: u64,
    pub compressed_size: u64,
    pub attrs: u32,
}

impl IndexEntry {
    /// Build an entry with an explicit hash and size.
    pub fn new(path: impl Into<String>, file_id: u32, data: &[u8], codec: u16) -> Self {
        Self {
            path: path.into(),
            file_id,
            size: data.len() as u64,
            hash: *blake3::hash(data).as_bytes(),
            codec,
            block_offset: 0,
            compressed_size: 0,
            attrs: 0,
        }
    }
}

fn put_entry(out: &mut Vec<u8>, entry: &IndexEntry) {
    put_str(out, &entry.path);
    out.extend_from_slice(&entry.file_id.to_le_bytes());
    out.extend_from_slice(&entry.size.to_le_bytes());
    out.extend_from_slice(&entry.hash);
    out.extend_from_slice(&entry.codec.to_le_bytes());
    out.extend_from_slice(&entry.block_offset.to_le_bytes());
    out.extend_from_slice(&entry.compressed_size.to_le_bytes());
    out.extend_from_slice(&entry.attrs.to_le_bytes());
}

fn get_entry<'a>(r: &mut Reader<'a>) -> Result<IndexEntry> {
    let path = r.string()?.to_string();
    let file_id = r.u32()?;
    let size = r.u64()?;
    let hash_slice = r.take(32)?;
    let mut hash = [0u8; 32];
    hash.copy_from_slice(hash_slice);
    let codec = r.u16()?;
    let block_offset = r.u64()?;
    let compressed_size = r.u64()?;
    let attrs = r.u32()?;
    Ok(IndexEntry {
        path,
        file_id,
        size,
        hash,
        codec,
        block_offset,
        compressed_size,
        attrs,
    })
}

/// Encode the shared payload index: `file_count u32` then packed entries.
/// Pure encoder: call [`validate_index`] first when inputs are untrusted.
pub fn encode_index(entries: &[IndexEntry]) -> Vec<u8> {
    let mut out = Vec::new();
    let count = u32::try_from(entries.len()).expect("index entry count exceeds u32");
    out.extend_from_slice(&count.to_le_bytes());
    for entry in entries {
        put_entry(&mut out, entry);
    }
    out
}

/// Decode and validate the archive index: `file_count u32` then packed
/// entries. Rejects duplicates, unsorted entries, `file_id != position`,
/// unknown codecs, and unsafe or colliding paths.
pub fn decode_index(bytes: &[u8]) -> Result<Vec<IndexEntry>> {
    decode_index_impl(bytes, true)
}

/// Decode a slice-local index. Entries keep their global `file_id`s (the
/// slice holds a contiguous run of them), so `file_id == position` does not
/// hold; everything else is validated like [`decode_index`].
pub fn decode_index_slice(bytes: &[u8]) -> Result<Vec<IndexEntry>> {
    decode_index_impl(bytes, false)
}

fn decode_index_impl(bytes: &[u8], require_position: bool) -> Result<Vec<IndexEntry>> {
    let mut r = Reader::new(bytes);
    let count = r.u32()? as usize;
    if count > MAX_INDEX_ENTRIES {
        return Err(FormatError::InvalidValue {
            field: "index.file_count",
            value: count.to_string(),
        });
    }
    // Each entry is at least 4 + 4 + 8 + 32 + 2 + 8 + 8 + 4 = 70 bytes; reject
    // absurd counts before allocating.
    if count > r.remaining() / 70 + 1 {
        return Err(FormatError::Truncated {
            offset: r.pos(),
            needed: count.saturating_mul(70).saturating_sub(r.remaining()),
        });
    }
    let mut entries = Vec::with_capacity(count);
    for position in 0..count {
        let entry = get_entry(&mut r)?;
        if require_position && entry.file_id as usize != position {
            return Err(FormatError::InvalidValue {
                field: "index.file_id",
                value: format!("{} (expected {position})", entry.file_id),
            });
        }
        entries.push(entry);
    }
    if !r.is_empty() {
        return Err(FormatError::TrailingBytes("index"));
    }
    validate_index(&entries)?;
    Ok(entries)
}

/// Structural validation of an index. Does not require `file_id == position`
/// so callers can validate hand-built lists before sorting/renumbering.
pub fn validate_index(entries: &[IndexEntry]) -> Result<()> {
    if entries.len() > MAX_INDEX_ENTRIES {
        return Err(FormatError::InvalidValue {
            field: "index.file_count",
            value: entries.len().to_string(),
        });
    }
    let mut seen_ids = HashSet::new();
    let mut seen_paths = HashSet::new();
    let mut previous: Option<&str> = None;
    for (position, entry) in entries.iter().enumerate() {
        validate_index_path(&entry.path)?;
        if !seen_ids.insert(entry.file_id) {
            return Err(FormatError::Duplicate {
                what: "file_id",
                value: entry.file_id.to_string(),
            });
        }
        if !seen_paths.insert(collision_key(&entry.path)) {
            return Err(FormatError::Duplicate {
                what: "path (case-insensitive)",
                value: entry.path.clone(),
            });
        }
        if let Some(prev) = previous {
            if prev.as_bytes() >= entry.path.as_bytes() {
                return Err(FormatError::NotSorted { what: "index.path" });
            }
        }
        previous = Some(&entry.path);
        if entry.codec != CODEC_STORED && entry.codec != CODEC_ZSTD {
            return Err(FormatError::InvalidValue {
                field: "index.codec",
                value: entry.codec.to_string(),
            });
        }
        if entry.attrs & !(ATTR_HIDDEN | ATTR_SYSTEM | ATTR_READONLY) != 0 {
            return Err(FormatError::InvalidValue {
                field: "index.attrs",
                value: entry.attrs.to_string(),
            });
        }
        let _ = position;
    }
    Ok(())
}

/// Sort by path and assign `file_id = position`. Call after collecting files.
pub fn sort_and_number(entries: &mut [IndexEntry]) {
    entries.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    for (position, entry) in entries.iter_mut().enumerate() {
        entry.file_id = position as u32;
    }
}

// ---------------------------------------------------------------------------
// Single-mode archive footer
// ---------------------------------------------------------------------------

pub const FOOTER_MAGIC: &[u8; 8] = b"XWIARC1\0";
pub const FOOTER_SIZE: usize = 28;
pub const FOOTER_VERSION: u16 = 1;

/// Last 28 bytes of a single-mode `Setup.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footer {
    pub index_offset: u64,
    pub index_size: u32,
    pub block_count: u32,
}

impl Footer {
    pub fn encode(&self) -> [u8; FOOTER_SIZE] {
        let mut out = [0u8; FOOTER_SIZE];
        out[0..8].copy_from_slice(FOOTER_MAGIC);
        out[8..16].copy_from_slice(&self.index_offset.to_le_bytes());
        out[16..20].copy_from_slice(&self.index_size.to_le_bytes());
        out[20..24].copy_from_slice(&self.block_count.to_le_bytes());
        out[24..26].copy_from_slice(&FOOTER_VERSION.to_le_bytes());
        // bytes 26..28 reserved, stay zero
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != FOOTER_SIZE {
            return Err(FormatError::FieldSize {
                field: "footer",
                expected: FOOTER_SIZE,
                actual: bytes.len(),
            });
        }
        if &bytes[0..8] != FOOTER_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = u16::from_le_bytes([bytes[24], bytes[25]]);
        if version != FOOTER_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        if bytes[26] != 0 || bytes[27] != 0 {
            return Err(FormatError::ReservedNotZero);
        }
        Ok(Self {
            index_offset: u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
            index_size: u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
            block_count: u32::from_le_bytes(bytes[20..24].try_into().unwrap()),
        })
    }
}

// ---------------------------------------------------------------------------
// Sliced-mode slice header
// ---------------------------------------------------------------------------

pub const SLICE_MAGIC: &[u8; 8] = b"XWISLICE";
pub const SLICE_HEADER_SIZE: usize = 28;
pub const SLICE_VERSION: u16 = 1;

/// First 28 bytes of every `Setup-N.bin` slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceHeader {
    pub index_offset: u64,
    pub index_size: u32,
}

impl SliceHeader {
    pub fn encode(&self) -> [u8; SLICE_HEADER_SIZE] {
        let mut out = [0u8; SLICE_HEADER_SIZE];
        out[0..8].copy_from_slice(SLICE_MAGIC);
        out[8..10].copy_from_slice(&SLICE_VERSION.to_le_bytes());
        // 10..12 reserved u16
        out[12..20].copy_from_slice(&self.index_offset.to_le_bytes());
        out[20..24].copy_from_slice(&self.index_size.to_le_bytes());
        // 24..28 reserved u32
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < SLICE_HEADER_SIZE {
            return Err(FormatError::FieldSize {
                field: "slice header",
                expected: SLICE_HEADER_SIZE,
                actual: bytes.len(),
            });
        }
        if &bytes[0..8] != SLICE_MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if version != SLICE_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        if bytes[10] != 0 || bytes[11] != 0 || bytes[24..28] != [0, 0, 0, 0] {
            return Err(FormatError::ReservedNotZero);
        }
        Ok(Self {
            index_offset: u64::from_le_bytes(bytes[12..20].try_into().unwrap()),
            index_size: u32::from_le_bytes(bytes[20..24].try_into().unwrap()),
        })
    }
}

/// UTF-16 length helper re-exported for callers checking path budgets.
pub fn path_utf16_len(path: &str) -> usize {
    utf16_len(path)
}

/// Serialise a string the way the index does (kept public for tests/tools).
pub fn put_index_path(out: &mut Vec<u8>, path: &str) {
    put_bytes(out, path.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<IndexEntry> {
        let mut entries = vec![
            IndexEntry::new("unins000.exe", 0, b"uninstaller", CODEC_ZSTD),
            IndexEntry::new("bin/app.exe", 0, b"app-bytes", CODEC_STORED),
            IndexEntry::new("readme.txt", 0, b"hello", CODEC_ZSTD),
        ];
        sort_and_number(&mut entries);
        entries[0].block_offset = 4096;
        entries[0].compressed_size = 12;
        entries[2].attrs = ATTR_HIDDEN | ATTR_READONLY;
        entries
    }

    #[test]
    fn index_round_trip() {
        let entries = sample_entries();
        assert_eq!(entries[0].path, "bin/app.exe");
        assert_eq!(entries[1].path, "readme.txt");
        assert_eq!(entries[2].path, "unins000.exe");
        let bytes = encode_index(&entries);
        let decoded = decode_index(&bytes).unwrap();
        assert_eq!(decoded, entries);
        assert_eq!(encode_index(&decoded), bytes);
    }

    #[test]
    fn index_rejects_unsorted_entries() {
        let mut entries = sample_entries();
        entries.swap(0, 1);
        // Keep file_ids sequential so the sort check is what triggers.
        entries[0].file_id = 0;
        entries[1].file_id = 1;
        assert!(matches!(
            decode_index(&encode_index(&entries)),
            Err(FormatError::NotSorted { .. })
        ));
    }

    #[test]
    fn index_rejects_file_id_mismatch() {
        let mut bytes = encode_index(&sample_entries());
        // First entry's file_id sits right after its path string.
        let offset = 4 + 4 + "bin/app.exe".len();
        bytes[offset..offset + 4].copy_from_slice(&7u32.to_le_bytes());
        assert!(matches!(
            decode_index(&bytes),
            Err(FormatError::InvalidValue {
                field: "index.file_id",
                ..
            })
        ));
    }

    #[test]
    fn index_rejects_case_collisions() {
        let mut entries = sample_entries();
        entries[1].path = "BIN/APP.EXE".to_string();
        assert!(matches!(
            validate_index(&entries),
            Err(FormatError::Duplicate { .. })
        ));
    }

    #[test]
    fn index_rejects_trailing_and_truncated() {
        let mut bytes = encode_index(&sample_entries());
        assert!(matches!(
            decode_index(&bytes[..bytes.len() - 1]),
            Err(FormatError::Truncated { .. })
        ));
        bytes.push(0);
        assert!(matches!(
            decode_index(&bytes),
            Err(FormatError::TrailingBytes("index"))
        ));
    }

    #[test]
    fn footer_round_trip() {
        let footer = Footer {
            index_offset: 123_456,
            index_size: 789,
            block_count: 3,
        };
        let bytes = footer.encode();
        assert_eq!(Footer::decode(&bytes).unwrap(), footer);
        let mut bad = bytes;
        bad[0] = b'Y';
        assert!(matches!(Footer::decode(&bad), Err(FormatError::BadMagic)));
    }

    #[test]
    fn slice_header_round_trip() {
        let header = SliceHeader {
            index_offset: 28,
            index_size: 512,
        };
        let bytes = header.encode();
        assert_eq!(SliceHeader::decode(&bytes).unwrap(), header);
        let mut bad = bytes;
        bad[26] = 1;
        assert!(matches!(
            SliceHeader::decode(&bad),
            Err(FormatError::ReservedNotZero)
        ));
    }
}
