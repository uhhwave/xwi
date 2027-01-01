//! Verification of a built installer: PE resources, embedded plan, archive
//! index, every compressed block, and (in sliced mode) every slice file.
//!
//! Used by `xwi verify`; pure Rust so CI can run it anywhere.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::error::{FormatError, Result};
use crate::index::{
    CODEC_STORED, CODEC_ZSTD, FOOTER_SIZE, Footer, IndexEntry, SLICE_HEADER_SIZE, SliceHeader,
    decode_index, decode_index_slice, validate_index,
};
use crate::paths::validate_index_path;
use crate::pe;
use crate::plan::Plan;

/// 4 TiB.
pub const MAX_FILE_SIZE: u64 = 4 * 1024 * 1024 * 1024 * 1024;
/// 16 TiB.
pub const MAX_TOTAL_SIZE: u64 = 16 * 1024 * 1024 * 1024 * 1024;
/// Default decompression ratio cap (`specs/archive.md`).
pub const MAX_COMPRESSION_RATIO: u64 = 1000;

fn fail(message: impl Into<String>) -> FormatError {
    FormatError::Verify(message.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayloadMode {
    Single,
    Sliced,
}

impl PayloadMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PayloadMode::Single => "single",
            PayloadMode::Sliced => "sliced",
        }
    }
}

#[derive(Debug, Clone)]
pub struct VerifyReport {
    pub mode: PayloadMode,
    pub plan: Plan,
    pub entries: Vec<IndexEntry>,
    pub files_verified: usize,
    pub slices_verified: usize,
    pub warnings: Vec<String>,
}

/// Stream one block from `reader` (exactly the compressed bytes) into a
/// BLAKE3 hasher without materializing the decompressed file: a hostile or
/// merely huge payload (up to the 4 TiB limit) must not force a matching
/// allocation. The decompressed byte count is capped at `entry.size + 1`.
fn verify_block_reader(
    entry: &IndexEntry,
    reader: &mut dyn Read,
    frame_len: u64,
    total: &mut u64,
) -> Result<()> {
    let label = format!("block for `{}`", entry.path);
    if frame_len != entry.compressed_size {
        return Err(fail(format!(
            "{label}: compressed size is {}, index says {}",
            frame_len,
            entry.compressed_size
        )));
    }
    if entry.size > MAX_FILE_SIZE {
        return Err(fail(format!(
            "{label}: uncompressed size {} exceeds the 4 TiB limit",
            entry.size
        )));
    }
    *total = total
        .checked_add(entry.size)
        .ok_or_else(|| fail("total uncompressed size overflows"))?;
    if *total > MAX_TOTAL_SIZE {
        return Err(fail(format!(
            "total uncompressed size exceeds the 16 TiB limit ({total} bytes)"
        )));
    }
    if entry.size > 0 {
        if entry.compressed_size == 0 {
            return Err(fail(format!(
                "{label}: empty block for {} uncompressed bytes",
                entry.size
            )));
        }
        let max_ratio = MAX_COMPRESSION_RATIO;
        if entry.size > entry.compressed_size.saturating_mul(max_ratio) {
            return Err(fail(format!(
                "{label}: compression ratio {}:1 exceeds the {max_ratio}:1 cap",
                entry.size / entry.compressed_size.max(1)
            )));
        }
    }
    let mut hasher = blake3::Hasher::new();
    let mut produced: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let read_fail = |e: std::io::Error| fail(format!("{label}: cannot read block: {e}"));
    match entry.codec {
        CODEC_STORED => {
            if frame_len != entry.size {
                return Err(fail(format!(
                    "{label}: stored size is {}, index says {}",
                    frame_len,
                    entry.size
                )));
            }
            let mut limited = reader.take(frame_len);
            loop {
                let n = limited.read(&mut buf).map_err(read_fail)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                produced += n as u64;
            }
        }
        CODEC_ZSTD => {
            if entry.size == 0 && frame_len != 0 {
                return Err(fail(format!(
                    "{label}: empty file has a non-empty zstd block"
                )));
            }
            let decoder = zstd::stream::read::Decoder::new(reader.take(frame_len))
                .map_err(|e| fail(format!("{label}: cannot start zstd decoder: {e}")))?;
            let limit = entry.size.saturating_add(1);
            let mut limited = decoder.take(limit);
            loop {
                let n = limited
                    .read(&mut buf)
                    .map_err(|e| fail(format!("{label}: zstd decompression failed: {e}")))?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                produced += n as u64;
            }
        }
        other => {
            return Err(fail(format!(
                "{label}: unsupported codec {other} (known: 0 stored, 1 zstd)"
            )));
        }
    }
    if produced != entry.size {
        return Err(fail(format!(
            "{label}: decompressed size is {}, index says {}",
            produced, entry.size
        )));
    }
    let hash = *hasher.finalize().as_bytes();
    if hash != entry.hash {
        return Err(fail(format!(
            "{label}: BLAKE3 mismatch (index {}, actual {})",
            hex(&entry.hash),
            hex(&hash)
        )));
    }
    Ok(())
}

fn verify_block(entry: &IndexEntry, frame: &[u8], total: &mut u64) -> Result<()> {
    let mut cursor = Cursor::new(frame);
    verify_block_reader(entry, &mut cursor, frame.len() as u64, total)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn block_range_checked(
    entry: &IndexEntry,
    region_start: usize,
    region_end: usize,
    label: &str,
) -> Result<(usize, usize)> {
    let start = usize::try_from(entry.block_offset)
        .map_err(|_| fail(format!("{label}: block offset does not fit memory")))?;
    let len = usize::try_from(entry.compressed_size)
        .map_err(|_| fail(format!("{label}: compressed size does not fit memory")))?;
    let end = start
        .checked_add(len)
        .ok_or_else(|| fail(format!("{label}: block range overflows")))?;
    if start < region_start || end > region_end {
        return Err(fail(format!(
            "{label}: block range [{start:#x}, {end:#x}) lies outside the data region [{region_start:#x}, {region_end:#x})"
        )));
    }
    Ok((start, end))
}

fn verify_single(bytes: &[u8], plan: &Plan) -> Result<(Vec<IndexEntry>, usize)> {
    if bytes.len() < FOOTER_SIZE {
        return Err(fail("setup exe is too small to hold an archive footer"));
    }
    let footer = Footer::decode(&bytes[bytes.len() - FOOTER_SIZE..])
        .map_err(|e| fail(format!("archive footer: {e}")))?;
    let index_offset = usize::try_from(footer.index_offset)
        .map_err(|_| fail("footer index_offset does not fit memory"))?;
    let index_size = footer.index_size as usize;
    let index_end = index_offset
        .checked_add(index_size)
        .ok_or_else(|| fail("footer index range overflows"))?;
    let expected_index_end = bytes.len() - FOOTER_SIZE;
    if index_end != expected_index_end {
        return Err(fail(format!(
            "index ends at {index_end:#x} but the footer starts at {expected_index_end:#x}"
        )));
    }
    let index = decode_index(&bytes[index_offset..index_end])
        .map_err(|e| fail(format!("archive index: {e}")))?;
    if footer.block_count as usize != index.len() {
        return Err(fail(format!(
            "footer block_count is {} but the index has {} entries",
            footer.block_count,
            index.len()
        )));
    }
    plan.validate_with_index(&index)
        .map_err(|e| fail(format!("plan does not match archive index: {e}")))?;

    let mut total = 0u64;
    for entry in &index {
        let label = format!("`{}`", entry.path);
        let (start, end) = block_range_checked(entry, 0, index_offset, &format!("block {label}"))?;
        verify_block(entry, &bytes[start..end], &mut total)?;
    }
    Ok((index, 0))
}

fn verify_slices(bytes: &[u8], plan: &Plan, setup_path: &Path) -> Result<(Vec<IndexEntry>, usize)> {
    let base_dir = setup_path.parent().unwrap_or_else(|| Path::new("."));
    let slice_count = plan.slices.len();
    let mut slots: Vec<Option<(IndexEntry, usize)>> = Vec::new();
    let mut total = 0u64;

    for (position, info) in plan.slices.iter().enumerate() {
        let expected_name = format!("Setup-{}.bin", position + 1);
        if info.name != expected_name {
            return Err(fail(format!(
                "slice table entry {} is named `{}` (expected `{expected_name}`)",
                position + 1,
                info.name
            )));
        }
        validate_index_path(&info.name)
            .map_err(|e| fail(format!("slice name `{}`: {e}", info.name)))?;
        if info.name.contains('/') {
            return Err(fail(format!(
                "slice name `{}` must be a bare file name",
                info.name
            )));
        }
        let path = base_dir.join(&info.name);
        let read_err = |e: std::io::Error| {
            fail(format!(
                "slice `{}` ({}): cannot read: {e}",
                info.name,
                path.display()
            ))
        };
        let mut slice = File::open(&path).map_err(read_err)?;
        let slice_len = slice.metadata().map_err(read_err)?.len();
        if slice_len != info.size {
            return Err(fail(format!(
                "slice `{}`: size is {} bytes, plan says {}",
                info.name, slice_len, info.size
            )));
        }
        let digest = {
            let mut hasher = Sha256::new();
            slice.seek(SeekFrom::Start(0)).map_err(read_err)?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                let n = slice.read(&mut buf).map_err(read_err)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
            hasher.finalize()
        };
        if digest.as_slice() != &info.sha256[..] {
            return Err(fail(format!(
                "slice `{}`: SHA-256 mismatch (plan {}, actual {})",
                info.name,
                hex(&info.sha256),
                hex(&digest)
            )));
        }
        let mut header_bytes = [0u8; SLICE_HEADER_SIZE];
        slice
            .seek(SeekFrom::Start(0))
            .and_then(|_| slice.read_exact(&mut header_bytes))
            .map_err(read_err)?;
        let header = SliceHeader::decode(&header_bytes)
            .map_err(|e| fail(format!("slice `{}` header: {e}", info.name)))?;
        let index_offset = usize::try_from(header.index_offset).map_err(|_| {
            fail(format!(
                "slice `{}`: index_offset does not fit memory",
                info.name
            ))
        })?;
        let index_size = header.index_size as usize;
        let index_end = index_offset
            .checked_add(index_size)
            .ok_or_else(|| fail(format!("slice `{}`: index range overflows", info.name)))?;
        if index_offset < SLICE_HEADER_SIZE || index_end as u64 != slice_len {
            return Err(fail(format!(
                "slice `{}`: index range [{index_offset:#x}, {index_end:#x}) does not end at EOF ({:#x}) or overlaps the header",
                info.name, slice_len
            )));
        }
        let mut index_bytes = vec![0u8; index_size];
        slice
            .seek(SeekFrom::Start(index_offset as u64))
            .and_then(|_| slice.read_exact(&mut index_bytes))
            .map_err(read_err)?;
        let entries = decode_index_slice(&index_bytes)
            .map_err(|e| fail(format!("slice `{}` index: {e}", info.name)))?;
        if entries.is_empty() {
            return Err(fail(format!("slice `{}` contains no entries", info.name)));
        }
        for entry in &entries {
            let label = format!("`{}` (slice `{}`)", entry.path, info.name);
            let (start, end) = block_range_checked(
                entry,
                SLICE_HEADER_SIZE,
                index_offset,
                &format!("block {label}"),
            )?;
            slice
                .seek(SeekFrom::Start(start as u64))
                .map_err(read_err)?;
            let mut limited = (&mut slice).take((end - start) as u64);
            verify_block_reader(entry, &mut limited, (end - start) as u64, &mut total)?;

            let id = entry.file_id as usize;
            if id >= 1_000_000 {
                return Err(fail(format!(
                    "{label}: file_id {id} exceeds the archive entry limit"
                )));
            }
            if slots.len() <= id {
                slots.resize(id + 1, None);
            }
            if slots[id].is_some() {
                return Err(fail(format!(
                    "{label}: file_id {id} appears in more than one slice"
                )));
            }
            slots[id] = Some((entry.clone(), position + 1));
        }
    }

    let mut entries = Vec::with_capacity(slots.len());
    for (id, slot) in slots.into_iter().enumerate() {
        let Some((entry, slice_number)) = slot else {
            return Err(fail(format!(
                "file_id {id} is not present in any of the {slice_count} slices"
            )));
        };
        if entry.file_id as usize != id {
            return Err(fail(format!(
                "internal file_id mismatch while assembling slice {slice_number}"
            )));
        }
        entries.push(entry);
    }
    validate_index(&entries)
        .map_err(|e| fail(format!("combined archive index is invalid: {e}")))?;
    plan.validate_with_index(&entries)
        .map_err(|e| fail(format!("plan does not match combined slice index: {e}")))?;
    // Ensure the setup exe itself carries no single-mode overlay footer.
    if bytes.len() >= FOOTER_SIZE && Footer::decode(&bytes[bytes.len() - FOOTER_SIZE..]).is_ok() {
        return Err(fail(
            "sliced setup exe unexpectedly ends with a single-mode archive footer",
        ));
    }
    Ok((entries, slice_count))
}

/// Verify an in-memory setup exe. In sliced mode `setup_path` locates the
/// `Setup-N.bin` files next to it.
pub fn verify_setup_bytes(bytes: &[u8], setup_path: &Path) -> Result<VerifyReport> {
    let resources =
        pe::read_pe_resources(bytes).map_err(|e| fail(format!("reading PE resources: {e}")))?;
    match resources.is_uninstaller_mode() {
        Some(false) => {}
        Some(true) => {
            return Err(fail(
                "`XWI_MODE` marks this binary as the uninstaller, not a setup exe",
            ));
        }
        None => {
            return Err(fail(
                "PE resource `RCDATA \"XWI_MODE\"` is missing or invalid",
            ));
        }
    }
    let plan_blob = resources
        .plan_blob()
        .ok_or_else(|| fail("PE resource `RCDATA \"XWI_PLAN\"` is missing"))?;
    let decoded = Plan::decode(plan_blob).map_err(|e| fail(format!("embedded plan: {e}")))?;
    let plan = decoded.plan;
    plan.validate()
        .map_err(|e| fail(format!("embedded plan: {e}")))?;
    let warnings = decoded
        .warnings
        .into_iter()
        .map(|w| format!("{w:?}"))
        .collect::<Vec<_>>();

    let (mode, entries, slices_verified) = if plan.slices.is_empty() {
        let (entries, slices) = verify_single(bytes, &plan)?;
        (PayloadMode::Single, entries, slices)
    } else {
        let (entries, slices) = verify_slices(bytes, &plan, setup_path)?;
        (PayloadMode::Sliced, entries, slices)
    };
    let files_verified = entries.len();
    Ok(VerifyReport {
        mode,
        plan,
        entries,
        files_verified,
        slices_verified,
        warnings,
    })
}

/// Read and verify a setup exe from disk.
pub fn verify_setup_file(path: &Path) -> Result<VerifyReport> {
    let bytes = std::fs::read(path).map_err(|e| FormatError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    verify_setup_bytes(&bytes, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{build_single, build_sliced};
    use crate::compile::compile;
    use crate::compile::tests::test_project_and_payload;
    use crate::pe::{
        self, LANGUAGE_EN_US, RT_RCDATA, ResourceKey, apply_manifest, set_mode, set_plan,
    };
    use crate::plan::{OpKind, Plan, SliceInfo};

    fn minimal_stub() -> Vec<u8> {
        let mut bytes = vec![0u8; 0x400];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        let pe = 0x80usize;
        bytes[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let coff = pe + 4;
        bytes[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes());
        bytes[coff + 2..coff + 4].copy_from_slice(&1u16.to_le_bytes());
        let opt_size = 240u16;
        bytes[coff + 16..coff + 18].copy_from_slice(&opt_size.to_le_bytes());
        bytes[coff + 18..coff + 20].copy_from_slice(&0x0022u16.to_le_bytes());
        let opt = coff + 20;
        bytes[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        bytes[opt + 8..opt + 12].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[opt + 16..opt + 20].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[opt + 32..opt + 36].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[opt + 36..opt + 40].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes());
        bytes[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
        let sec = opt + opt_size as usize;
        bytes[sec..sec + 6].copy_from_slice(b".text\0");
        bytes[sec + 8..sec + 12].copy_from_slice(&0x100u32.to_le_bytes());
        bytes[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        bytes[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes());
        bytes[sec + 20..sec + 24].copy_from_slice(&0x400u32.to_le_bytes());
        bytes[sec + 36..sec + 40].copy_from_slice(&0x6000_0020u32.to_le_bytes());
        bytes.resize(0x600, 0);
        bytes
    }

    fn patch_setup(plan: &Plan) -> Vec<u8> {
        let stub = minimal_stub();
        let mut resources = pe::read_pe_resources(&stub).unwrap();
        set_mode(&mut resources, false);
        set_plan(&mut resources, &plan.encode());
        apply_manifest(&mut resources);
        pe::patch_pe_resources(&stub, &resources).unwrap()
    }

    const UNINS: &[u8] = b"stub-uninstaller-bytes";

    fn single_setup() -> (Vec<u8>, Plan) {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let stub_patched = patch_setup(&compiled.plan);
        let blocks_offset = stub_patched.len() as u64;
        let archive = build_single(&compiled.files, Some(UNINS), 3, blocks_offset).unwrap();
        let mut bytes = stub_patched;
        bytes.extend_from_slice(&archive.blocks);
        bytes.extend_from_slice(&archive.index);
        bytes.extend_from_slice(&archive.footer);
        pe::recompute_pe_checksum(&mut bytes).unwrap();
        let plan = Plan::decode(pe::read_pe_resources(&bytes).unwrap().plan_blob().unwrap())
            .unwrap()
            .plan;
        (bytes, plan)
    }

    #[test]
    fn single_mode_round_trip() {
        let (bytes, plan) = single_setup();
        let report = verify_setup_bytes(&bytes, Path::new("setup.exe")).unwrap();
        assert_eq!(report.mode, PayloadMode::Single);
        let writes = plan
            .ops
            .iter()
            .filter(|op| matches!(&op.kind, OpKind::WriteFile { .. }))
            .count();
        assert_eq!(report.files_verified, writes);
        assert_eq!(report.slices_verified, 0);
        assert_eq!(report.entries.len(), report.files_verified);
        assert!(report.warnings.is_empty());
        // Block offsets are absolute within the exe and contiguous.
        let mut cursor = report.entries[0].block_offset;
        for entry in &report.entries {
            assert_eq!(entry.block_offset, cursor);
            cursor += entry.compressed_size;
        }
        // Footer ends the file and covers the index.
        let footer = Footer::decode(&bytes[bytes.len() - FOOTER_SIZE..]).unwrap();
        assert_eq!(
            footer.index_offset + footer.index_size as u64 + FOOTER_SIZE as u64,
            bytes.len() as u64
        );
    }

    #[test]
    fn single_mode_detects_payload_and_header_tampering() {
        let (bytes, _plan) = single_setup();
        let report = verify_setup_bytes(&bytes, Path::new("setup.exe")).unwrap();
        let first = &report.entries[0];

        // Flip a byte inside a block: zstd/BLAKE3 must fail.
        let mut corrupt = bytes.clone();
        let at = first.block_offset as usize + first.compressed_size as usize / 2;
        corrupt[at] ^= 0x01;
        assert!(verify_setup_bytes(&corrupt, Path::new("setup.exe")).is_err());

        // Flip a byte in the index: header/anchor mismatch.
        let footer = Footer::decode(&bytes[bytes.len() - FOOTER_SIZE..]).unwrap();
        let mut corrupt = bytes.clone();
        corrupt[footer.index_offset as usize + 8] ^= 0x55;
        assert!(verify_setup_bytes(&corrupt, Path::new("setup.exe")).is_err());

        // Truncate the footer.
        let mut short = bytes.clone();
        short.truncate(bytes.len() - 4);
        let err = verify_setup_bytes(&short, Path::new("setup.exe")).unwrap_err();
        assert!(err.to_string().contains("footer"), "{err}");

        // Garbage embedded plan.
        let mut resources = pe::read_pe_resources(&bytes).unwrap();
        resources.set(
            ResourceKey::Id(RT_RCDATA),
            ResourceKey::Name(pe::PLAN_RESOURCE_NAME.into()),
            LANGUAGE_EN_US,
            0,
            b"not a plan".to_vec(),
        );
        let bad = pe::patch_pe_resources(&minimal_stub(), &resources).unwrap();
        let err = verify_setup_bytes(&bad, Path::new("setup.exe")).unwrap_err();
        assert!(err.to_string().contains("embedded plan"), "{err}");

        // An exe marked uninstaller is rejected before anything else.
        let mut resources = pe::read_pe_resources(&bytes).unwrap();
        set_mode(&mut resources, true);
        let marked_uninstaller = pe::patch_pe_resources(&minimal_stub(), &resources).unwrap();
        let err = verify_setup_bytes(&marked_uninstaller, Path::new("setup.exe")).unwrap_err();
        assert!(err.to_string().contains("uninstaller"), "{err}");
    }

    #[test]
    fn sliced_mode_round_trip_and_detects_tampering() {
        let (_tmp, project, payload) = test_project_and_payload();
        let compiled = compile(&project, &payload, true, Vec::new()).unwrap();
        let provisional = build_sliced(&compiled.files, Some(UNINS), 3, 32).unwrap();
        assert!(provisional.slices.len() >= 2);
        let slice_infos: Vec<SliceInfo> =
            provisional.slices.iter().map(|s| s.info.clone()).collect();
        let compiled = compile(&project, &payload, true, slice_infos).unwrap();
        assert_eq!(compiled.files.len(), provisional.entries.len());
        let setup_bytes = patch_setup(&compiled.plan);

        let out = tempfile::tempdir().unwrap();
        let setup_path = out.path().join("Setup.exe");
        std::fs::write(&setup_path, &setup_bytes).unwrap();
        for slice in &provisional.slices {
            std::fs::write(out.path().join(&slice.info.name), &slice.bytes).unwrap();
        }
        let report = verify_setup_file(&setup_path).unwrap();
        assert_eq!(report.mode, PayloadMode::Sliced);
        assert_eq!(report.files_verified, compiled.files.len());
        assert_eq!(report.slices_verified, provisional.slices.len());
        assert!(report.warnings.is_empty());

        // Tamper with a slice payload: SHA-256 mismatch.
        let victim = &provisional.slices[0];
        let victim_path = out.path().join(&victim.info.name);
        let mut corrupt = victim.bytes.clone();
        corrupt[SLICE_HEADER_SIZE + 1] ^= 0xFF;
        std::fs::write(&victim_path, &corrupt).unwrap();
        let err = verify_setup_file(&setup_path).unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");

        // One byte longer: size mismatch.
        let mut longer = victim.bytes.clone();
        longer.push(0);
        std::fs::write(&victim_path, &longer).unwrap();
        let err = verify_setup_file(&setup_path).unwrap_err();
        assert!(err.to_string().contains("size is"), "{err}");

        // Missing slice file.
        std::fs::remove_file(&victim_path).unwrap();
        let err = verify_setup_file(&setup_path).unwrap_err();
        assert!(err.to_string().contains("cannot read"), "{err}");

        // Restore the slice, then test the hash pinned in the plan.
        std::fs::write(&victim_path, &victim.bytes).unwrap();
        let mut bogus_plan = report.plan.clone();
        bogus_plan.slices[0].sha256[0] ^= 0xAA;
        std::fs::write(&setup_path, patch_setup(&bogus_plan)).unwrap();
        let err = verify_setup_file(&setup_path).unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"), "{err}");
    }
}
