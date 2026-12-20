//! Golden fixtures pin the binary contract with the C++ runtime.
//!
//! `specs/golden/sample/` is a tiny project. `expected.plan`, `expected.index`,
//! `expected.blocks`, and `expected.footer` are the bytes the Rust writer must
//! keep producing. The test decodes and re-encodes the golden plan/index
//! byte-identically and rebuilds the archive from source.
//!
//! Regenerate intentionally (after a format bump) with:
//! `XWI_UPDATE_GOLDENS=1 cargo test -p xwi-format --test goldens`

use std::path::{Path, PathBuf};

use xwi_format::archive::build_single;
use xwi_format::compile::{compile, load_project, scan_payload};
use xwi_format::index::{Footer, decode_index, encode_index};
use xwi_format::plan::Plan;

const UNINSTALLER: &[u8] = b"unins000.exe fixture bytes";
const BLOCKS_OFFSET: u64 = 0x1000;
const ZSTD_LEVEL: i32 = 3;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn golden_dir() -> PathBuf {
    repo_root().join("specs").join("golden")
}

fn update_requested() -> bool {
    std::env::var_os("XWI_UPDATE_GOLDENS").is_some_and(|v| !v.is_empty() && v != "0")
}

fn check_golden(name: &str, actual: &[u8]) {
    let path = golden_dir().join(name);
    if update_requested() {
        std::fs::create_dir_all(golden_dir()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read(&path).unwrap_or_else(|e| {
        panic!(
            "missing golden `{}` ({e}); regenerate with XWI_UPDATE_GOLDENS=1 cargo test -p xwi-format --test goldens",
            path.display()
        )
    });
    assert_eq!(
        expected,
        actual,
        "golden `{name}` changed (expected {} bytes, built {} bytes); if the format change is intentional, regenerate with XWI_UPDATE_GOLDENS=1",
        expected.len(),
        actual.len()
    );
}

#[test]
fn goldens_round_trip_byte_identically() {
    let sample = golden_dir().join("sample");
    let project = load_project(&sample.join("xwi.toml")).unwrap();
    let payload = scan_payload(&project.payload_dir()).unwrap();
    let compiled = compile(&project, &payload, true, Vec::new()).unwrap();

    // Plan: writer output matches golden; decoder re-encodes byte-identically.
    let plan_bytes = compiled.plan.encode();
    check_golden("expected.plan", &plan_bytes);
    let golden_plan = std::fs::read(golden_dir().join("expected.plan")).unwrap();
    let decoded = Plan::decode(&golden_plan).unwrap();
    assert!(decoded.warnings.is_empty());
    assert_eq!(decoded.plan, compiled.plan);
    assert_eq!(decoded.plan.encode(), golden_plan);
    decoded.plan.validate().unwrap();

    // Archive: deterministic blocks, index, footer.
    let archive = build_single(
        &compiled.files,
        Some(UNINSTALLER),
        ZSTD_LEVEL,
        BLOCKS_OFFSET,
    )
    .unwrap();
    let again = build_single(
        &compiled.files,
        Some(UNINSTALLER),
        ZSTD_LEVEL,
        BLOCKS_OFFSET,
    )
    .unwrap();
    assert_eq!(archive.blocks, again.blocks);
    assert_eq!(archive.index, again.index);
    assert_eq!(archive.footer, again.footer);

    check_golden("expected.blocks", &archive.blocks);
    check_golden("expected.index", &archive.index);
    check_golden("expected.footer", &archive.footer);

    // Index: decoder re-encodes the golden byte-identically and lines up with
    // the plan.
    let golden_index = std::fs::read(golden_dir().join("expected.index")).unwrap();
    let entries = decode_index(&golden_index).unwrap();
    assert_eq!(entries, archive.entries);
    assert_eq!(encode_index(&entries), golden_index);
    decoded.plan.validate_with_index(&entries).unwrap();

    // Footer pins the index placement.
    let golden_footer = std::fs::read(golden_dir().join("expected.footer")).unwrap();
    let footer = Footer::decode(&golden_footer).unwrap();
    assert_eq!(footer.encode(), golden_footer.as_slice());
    assert_eq!(
        footer.index_offset,
        BLOCKS_OFFSET + archive.blocks.len() as u64
    );
    assert_eq!(footer.index_size as usize, golden_index.len());
    assert_eq!(footer.block_count as usize, entries.len());
}
