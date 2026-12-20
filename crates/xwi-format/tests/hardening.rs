//! Parser hardening: malformed/truncated/randomized plan, index, footer,
//! slice-header and dat inputs must return `Err`, never panic or silently
//! accept unsafe paths.

use xwi_format::dat::{JournalEntry, UninstallData};
use xwi_format::index::{Footer, SliceHeader, decode_index, decode_index_slice};
use xwi_format::plan::Plan;

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn byte(&mut self) -> u8 {
        (self.next() >> 24) as u8
    }
}

#[test]
fn random_and_truncated_inputs_never_panic() {
    let mut rng = Rng(0x9E37_79B9);
    for len in [0usize, 1, 2, 4, 8, 16, 32, 44, 64, 128, 512, 2048] {
        for _ in 0..64 {
            let mut bytes = vec![0u8; len];
            for b in &mut bytes {
                *b = rng.byte();
            }
            let _ = Plan::decode(&bytes);
            let _ = decode_index(&bytes);
            let _ = decode_index_slice(&bytes);
            let _ = Footer::decode(&bytes);
            let _ = SliceHeader::decode(&bytes);
            let _ = UninstallData::decode(&bytes);
        }
    }
    // Valid-looking magic headers with random bodies exercise the section
    // walkers past the header check.
    for magic in [b"XWIPLAN\0", b"XWIIDX\0\0", b"XWIDAT\0\0", b"XWIFOOT\0", b"XWISLIC\0"] {
        for _ in 0..128 {
            let len = 8 + (rng.next() as usize % 512);
            let mut bytes = vec![0u8; len];
            bytes[..8].copy_from_slice(magic);
            for b in &mut bytes[8..] {
                *b = rng.byte();
            }
            let _ = Plan::decode(&bytes);
            let _ = decode_index(&bytes);
            let _ = Footer::decode(&bytes);
            let _ = SliceHeader::decode(&bytes);
            let _ = UninstallData::decode(&bytes);
        }
    }
}

#[test]
fn dat_restore_entry_round_trips_and_rejects_empty_backup() {
    let mut data = UninstallData::decode(&base_dat()).unwrap();
    data.journal.entries.push(JournalEntry::Restore {
        path: r"C:\Apps\Acme\AcmeStudio.exe".into(),
        backup: r"C:\Apps\Acme\AcmeStudio.exe.xwi-bak-4242".into(),
    });
    data.validate().unwrap();
    let bytes = data.encode();
    let decoded = UninstallData::decode(&bytes).unwrap();
    assert_eq!(decoded, data);

    let mut bad = data.clone();
    match bad.journal.entries.last_mut().unwrap() {
        JournalEntry::Restore { backup, .. } => backup.clear(),
        other => panic!("unexpected entry {other:?}"),
    }
    let err = bad.validate().unwrap_err().to_string();
    assert!(err.contains("journal.restore.backup"), "{err}");
}

fn base_dat() -> Vec<u8> {
    let mut data = UninstallData::new(Default::default(), Default::default());
    data.committed = true;
    data.journal.entries.push(JournalEntry::File {
        path: r"C:\Apps\Acme\AcmeStudio.exe".into(),
        size: 4,
        hash: *blake3::hash(b"data").as_bytes(),
    });
    data.encode()
}

#[test]
fn plan_rejects_traversal_absolute_and_reserved_paths() {
    // A valid plan is needed first: build one with no ops, then inject an op
    // through the public encoder/decoder surface.
    let manifest = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../specs/golden/sample/xwi.toml"
    );
    let project = xwi_format::compile::load_project(std::path::Path::new(manifest))
        .expect("fixture project loads");
    let payload = xwi_format::compile::scan_payload(&project.payload_dir()).unwrap();
    let compiled = xwi_format::compile::compile(&project, &payload, true, Vec::new()).unwrap();
    let good = compiled.plan.encode();
    Plan::decode(&good).unwrap().plan.validate().unwrap();

    for bad in [
        "../evil.txt",
        "docs/../../evil.txt",
        "docs/../evil.txt",
        "/abs.txt",
        "C:/abs.txt",
        r"docs\readme.txt",
        "docs/./readme.txt",
        "docs//readme.txt",
        "docs/readme.txt.",
        "docs/con.txt",
        "docs/a<b",
        "docs/a?b",
        "docs/a*b",
    ] {
        let mut plan = compiled.plan.clone();
        let mut changed = false;
        for op in &mut plan.ops {
            if let xwi_format::plan::OpKind::WriteFile { path, .. } = &mut op.kind {
                *path = bad.to_string();
                changed = true;
                break;
            }
        }
        assert!(changed, "fixture has a WriteFile op");
        assert!(
            plan.validate().is_err(),
            "plan must reject unsafe path {bad:?}"
        );
    }
}
