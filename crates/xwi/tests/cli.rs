//! End-to-end CLI tests for `xwi new`, `build`, `verify`, `schema`, and
//! exit-code mapping. The build tests use a synthetic minimal PE stub so they
//! do not depend on the C++ engine build.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use sha2::{Digest, Sha256};

fn xwi() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xwi"));
    cmd.env_remove("XWI_SIGN_COMMAND")
        .env_remove("XWI_STUB")
        .env_remove("XWI_SIGN_CONFIG")
        .env_remove("XWI_LOG");
    cmd
}

fn run(args: &[&str], cwd: &Path) -> Output {
    xwi()
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("spawn xwi")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Minimal PE32+ image with one `.text` section and no resources, with room
/// in the headers for one appended `.xwirsrc` section.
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

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    manifest: PathBuf,
    stub: PathBuf,
    output_name: String,
}

fn project_fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("DemoApp");
    let new_out = run(&["new", root.to_str().unwrap()], tmp.path());
    assert!(
        new_out.status.success(),
        "xwi new failed:\n{}\n{}",
        stdout(&new_out),
        stderr(&new_out)
    );
    let payload = root.join("payload");
    std::fs::create_dir_all(payload.join("bin")).unwrap();
    std::fs::write(payload.join("Demo.exe"), b"demo app bytes").unwrap();
    std::fs::write(payload.join("bin").join("helper.dll"), vec![b'x'; 4096]).unwrap();
    std::fs::write(payload.join("readme.txt"), b"hello xwi\n").unwrap();
    let stub = root.join("stub.exe");
    std::fs::write(&stub, minimal_stub()).unwrap();
    let manifest = root.join("xwi.toml");
    // The generated manifest uses output_name = directory basename if enough
    // characters; read it back by asking the generated project (avoid hardcoding).
    let output_name = "xwi-build-probe".to_string();
    let _ = output_name;
    let text = std::fs::read_to_string(&manifest).unwrap();
    let output_name = text
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("output_name = \"")?
                .strip_suffix('"')
        })
        .unwrap_or("DemoApp")
        .to_string();
    Fixture {
        _tmp: tmp,
        root,
        manifest,
        stub,
        output_name,
    }
}

fn find_setup(dist: &Path) -> PathBuf {
    let mut setups: Vec<PathBuf> = std::fs::read_dir(dist)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        })
        .collect();
    setups.sort();
    assert_eq!(
        setups.len(),
        1,
        "expected exactly one setup exe in {setups:?}"
    );
    setups.pop().unwrap()
}

#[test]
fn new_then_build_and_verify_single() {
    let fx = project_fixture();
    let dist = fx.root.join("dist");
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--no-sign",
            "--out",
            dist.to_str().unwrap(),
        ],
        &fx.root,
    );
    assert!(
        out.status.success(),
        "build failed:\nstdout: {}\nstderr: {}",
        stdout(&out),
        stderr(&out)
    );
    assert!(stdout(&out).contains("(single,"), "{}", stdout(&out));
    assert!(stdout(&out).contains("Built `"), "{}", stdout(&out));

    let setup = find_setup(&dist);
    assert!(
        setup
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with(&format!("{}-Setup-", fx.output_name))
    );
    let sha_path = setup.with_extension("sha256");
    assert!(sha_path.is_file(), "missing {}", sha_path.display());
    let sha_text = std::fs::read_to_string(&sha_path).unwrap();
    let file_bytes = std::fs::read(&setup).unwrap();
    let expected = hex(&Sha256::digest(&file_bytes));
    assert_eq!(
        sha_text,
        format!(
            "{expected}  {}\n",
            setup.file_name().unwrap().to_str().unwrap()
        )
    );

    // `xwi verify` accepts the artifact.
    let verify = run(&["verify", setup.to_str().unwrap()], &fx.root);
    assert!(
        verify.status.success(),
        "verify failed:\n{}\n{}",
        stdout(&verify),
        stderr(&verify)
    );
    assert!(
        stdout(&verify).contains("single mode"),
        "{}",
        stdout(&verify)
    );
    assert!(stdout(&verify).contains("4 file(s)"), "{}", stdout(&verify));

    // A flipped payload byte makes verify exit 5.
    let mut corrupted = file_bytes.clone();
    let last = corrupted.len() - 64;
    corrupted[last] ^= 0xFF;
    let corrupted_path = fx.root.join("corrupt.exe");
    std::fs::write(&corrupted_path, &corrupted).unwrap();
    let verify = run(&["verify", corrupted_path.to_str().unwrap()], &fx.root);
    assert_eq!(verify.status.code(), Some(5), "stderr: {}", stderr(&verify));

    // Truncated file also exits 5.
    let truncated_path = fx.root.join("truncated.exe");
    std::fs::write(&truncated_path, &file_bytes[..file_bytes.len() / 2]).unwrap();
    let verify = run(&["verify", truncated_path.to_str().unwrap()], &fx.root);
    assert_eq!(verify.status.code(), Some(5), "stderr: {}", stderr(&verify));

    // Missing target is exit 5 as well.
    let verify = run(
        &["verify", fx.root.join("nope.exe").to_str().unwrap()],
        &fx.root,
    );
    assert_eq!(verify.status.code(), Some(5));
}

#[test]
fn sliced_build_and_verify() {
    let fx = project_fixture();
    let dist = fx.root.join("dist");
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--no-sign",
            "--sliced",
            "--slice-size",
            "64M",
            "--out",
            dist.to_str().unwrap(),
        ],
        &fx.root,
    );
    assert!(
        out.status.success(),
        "sliced build failed:\n{}\n{}",
        stdout(&out),
        stderr(&out)
    );
    assert!(stdout(&out).contains("(sliced,"), "{}", stdout(&out));
    let setup = find_setup(&dist);
    let slice1 = dist.join("Setup-1.bin");
    assert!(slice1.is_file(), "missing {}", slice1.display());
    let slice_bytes = std::fs::read(&slice1).unwrap();
    assert_eq!(&slice_bytes[0..8], b"XWISLICE");

    let verify = run(&["verify", setup.to_str().unwrap()], &fx.root);
    assert!(
        verify.status.success(),
        "verify failed:\n{}\n{}",
        stdout(&verify),
        stderr(&verify)
    );
    assert!(
        stdout(&verify).contains("sliced mode"),
        "{}",
        stdout(&verify)
    );

    // Tampering a slice fails verify with exit 5.
    let mut corrupt = slice_bytes.clone();
    let mid = corrupt.len() / 2;
    corrupt[mid] ^= 0x5A;
    std::fs::write(&slice1, &corrupt).unwrap();
    let verify = run(&["verify", setup.to_str().unwrap()], &fx.root);
    assert_eq!(verify.status.code(), Some(5), "{}", stderr(&verify));

    // Missing slice also fails verify with exit 5.
    std::fs::remove_file(&slice1).unwrap();
    let verify = run(&["verify", setup.to_str().unwrap()], &fx.root);
    assert_eq!(verify.status.code(), Some(5), "{}", stderr(&verify));
}

#[test]
fn build_exit_codes_and_diagnostics() {
    let fx = project_fixture();
    let dist = fx.root.join("dist");

    // Missing manifest -> 2 (validation).
    let out = run(
        &[
            "build",
            "--manifest",
            fx.root.join("missing.toml").to_str().unwrap(),
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));

    // Unknown manifest key -> 2, naming file and key.
    let bad_manifest = fx.root.join("bad.toml");
    let text = std::fs::read_to_string(&fx.manifest).unwrap();
    std::fs::write(&bad_manifest, format!("{text}\n[unknown]\nkey = 1\n")).unwrap();
    let out = run(
        &["build", "--manifest", bad_manifest.to_str().unwrap()],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("bad.toml"), "{err}");
    assert!(err.contains("unknown"), "{err}");

    // Missing stub -> 6.
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.root.join("nope.exe").to_str().unwrap(),
            "--no-sign",
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));

    // Not-a-PE stub -> 6.
    let not_pe = fx.root.join("notpe.exe");
    std::fs::write(&not_pe, b"definitely not a PE").unwrap();
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            not_pe.to_str().unwrap(),
            "--no-sign",
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));

    // Invalid zstd level -> 1 (usage).
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--no-sign",
            "--zstd-level",
            "99",
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));

    // Invalid slice size -> 1.
    let out = run(
        &[
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--no-sign",
            "--sliced",
            "--slice-size",
            "16G",
            "--out",
            dist.to_str().unwrap(),
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
}

#[test]
fn build_with_none_signing_profile_and_unknown_profile() {
    let fx = project_fixture();
    let dist = fx.root.join("dist");
    let config = fx.root.join("sign.toml");
    std::fs::write(&config, "[profiles.dry]\nprovider = \"none\"\n").unwrap();
    let out = xwi()
        .args([
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--sign",
            "dry",
            "--out",
            dist.to_str().unwrap(),
        ])
        .current_dir(&fx.root)
        .env("XWI_SIGN_CONFIG", &config)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "build failed:\n{}\n{}",
        stdout(&out),
        stderr(&out)
    );
    assert!(stdout(&out).contains("provider `none`"), "{}", stdout(&out));
    assert!(find_setup(&dist).is_file());

    // Unknown profile -> 4 (signing failed).
    let out = xwi()
        .args([
            "build",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.stub.to_str().unwrap(),
            "--sign",
            "missing",
            "--out",
            fx.root.join("dist2").to_str().unwrap(),
        ])
        .current_dir(&fx.root)
        .env("XWI_SIGN_CONFIG", &config)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", stderr(&out));

    // `xwi sign` with an unknown profile -> 4.
    let artifact = fx.root.join("artifact.exe");
    std::fs::write(&artifact, minimal_stub()).unwrap();
    let out = xwi()
        .args(["sign", artifact.to_str().unwrap(), "--profile", "missing"])
        .current_dir(&fx.root)
        .env("XWI_SIGN_CONFIG", &config)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4), "{}", stderr(&out));
}

#[test]
fn schema_prints_json() {
    let tmp = tempfile::tempdir().unwrap();
    let out = run(&["schema"], tmp.path());
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(parsed.get("properties").is_some(), "{text}");
    let schema_path = tmp.path().join("nested").join("schema.json");
    let out = run(
        &["schema", "--out", schema_path.to_str().unwrap()],
        tmp.path(),
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(schema_path.is_file());
}

#[test]
fn dev_test_and_doctor_preflight_checks() {
    let fx = project_fixture();

    // `xwi dev` with a missing manifest -> 2.
    let out = run(
        &[
            "dev",
            "--manifest",
            fx.root.join("missing.toml").to_str().unwrap(),
            "--no-watch",
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));

    // `xwi dev` with a valid manifest but missing stub -> 6.
    let out = run(
        &[
            "dev",
            "--manifest",
            fx.manifest.to_str().unwrap(),
            "--stub",
            fx.root.join("nope.exe").to_str().unwrap(),
            "--no-watch",
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));

    // `xwi test` with a missing manifest -> 2.
    let out = run(
        &[
            "test",
            "--manifest",
            fx.root.join("missing.toml").to_str().unwrap(),
        ],
        &fx.root,
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));

    // `xwi doctor` always prints the check list; exit is 0 or 6 (missing stub).
    let out = run(&["doctor"], &fx.root);
    let text = stdout(&out);
    assert!(text.contains("maker: xwi "), "{text}");
    assert!(text.contains("stub: "), "{text}");
    assert!(text.contains("elevation: "), "{text}");
    assert!(
        matches!(out.status.code(), Some(0) | Some(6)),
        "code {:?}\n{text}",
        out.status.code()
    );
    if out.status.code() == Some(0) {
        assert!(!text.contains("[fail]"), "{text}");
    } else {
        assert!(text.contains("[fail] stub:"), "{text}");
    }
}

/// Full runtime round trip through the real engine stub, skipped when the
/// stubs have not been built (`stubs/stub-x64.exe`). `xwi test` builds an
/// unsigned fixture installer, installs it into a sandbox root, checks the
/// installed tree, registry redirect and shortcuts, then uninstalls it and
/// waits for the uninstaller's delayed self-delete.
#[test]
fn test_command_round_trips_with_real_stub() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let stub = repo.join("stubs").join("stub-x64.exe");
    let manifest = repo
        .join("specs")
        .join("golden")
        .join("sample")
        .join("xwi.toml");
    if !stub.is_file() || !manifest.is_file() {
        eprintln!("skipping `xwi test` round trip: stubs/stub-x64.exe or sample fixture missing");
        return;
    }
    let out = run(&["test", "--manifest", manifest.to_str().unwrap()], &repo);
    assert!(
        out.status.success(),
        "`xwi test` failed (code {:?}):\nstdout: {}\nstderr: {}",
        out.status.code(),
        stdout(&out),
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("PASS  xwi test per-user"),
        "{}",
        stdout(&out)
    );
}
