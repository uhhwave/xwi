//! `xwi dev` — compile the plan without the uninstaller and run the real stub
//! against the payload directory (`--plan <temp> --root <payload>`).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

use xwi_format::compile::{compile, load_project, scan_payload};
use xwi_format::error::FormatError;

use crate::{CliError, CliResult, EXIT_BUILD, EXIT_STUB, EXIT_VALIDATION};

pub(crate) fn map_format(e: FormatError) -> CliError {
    match &e {
        FormatError::Manifest(_) => CliError::new(EXIT_VALIDATION, e.to_string()),
        _ => CliError::new(EXIT_BUILD, e.to_string()),
    }
}

pub(crate) fn resolve_stub(explicit: Option<&Path>) -> CliResult<PathBuf> {
    let path = if let Some(path) = explicit {
        path.to_path_buf()
    } else if let Some(env) = std::env::var_os("XWI_STUB").filter(|v| !v.is_empty()) {
        PathBuf::from(env)
    } else {
        crate::doctor::stubs_dir().join("stub-x64.exe")
    };
    let meta = std::fs::metadata(&path).map_err(|e| {
        CliError::new(
            EXIT_STUB,
            format!(
                "stub `{}` is missing or unreadable: {e} (pass --stub, set XWI_STUB, or build engine stubs into stubs/)",
                path.display()
            ),
        )
    })?;
    if !meta.is_file() {
        return Err(CliError::new(
            EXIT_STUB,
            format!("stub `{}` is not a file", path.display()),
        ));
    }
    Ok(path)
}

/// Hex sandbox key the runtime derives from `--root` (first 4 bytes of the
/// BLAKE3 hash of the lowercased root path, matching `sandbox_prefix` in
/// `engine/rt/install.cpp`).
pub(crate) fn sandbox_registry_key(root: &Path) -> String {
    let root = root.to_string_lossy().to_lowercase();
    let hash = blake3::hash(root.as_bytes());
    let d = hash.as_bytes();
    format!("{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3])
}

/// Remove the sandbox registry subtree a dev preview may have written for
/// `staging_root`. Previews are disposable: when the window closes, the temp
/// payload mirror is deleted and any HKCU sandbox entries go with it.
pub(crate) fn cleanup_preview_sandbox(staging_root: &Path) {
    let key = sandbox_registry_key(staging_root);
    let full = format!(r"HKCU\Software\xwi-sandbox\{key}");
    let _ = Command::new("reg.exe")
        .args(["delete", &full, "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    // Prune the shared parent when it is empty; fails harmlessly if other
    // sandbox entries still exist.
    let _ = Command::new("reg.exe")
        .args(["delete", r"HKCU\Software\xwi-sandbox", "/f"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct PlanBuild {
    bytes: Vec<u8>,
    payload_dir: PathBuf,
    theme_path: PathBuf,
    locales_dir: PathBuf,
    icon_path: Option<PathBuf>,
    manifest_path: PathBuf,
}

fn build_plan(manifest_path: &Path) -> CliResult<PlanBuild> {
    let project = load_project(manifest_path).map_err(map_format)?;
    let payload = scan_payload(&project.payload_dir()).map_err(map_format)?;
    let compiled = compile(&project, &payload, false, Vec::new()).map_err(map_format)?;
    Ok(PlanBuild {
        bytes: compiled.plan.encode(),
        payload_dir: project.payload_dir(),
        theme_path: project.base_dir.join(&project.manifest.ui.theme),
        locales_dir: project.base_dir.join(&project.manifest.ui.locales),
        icon_path: project.icon_path(),
        manifest_path: manifest_path.to_path_buf(),
    })
}

fn mix(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash ^= u64::from(byte);
        *hash = hash.wrapping_mul(0x100_0000_01b3);
    }
}

fn add_path(hash: &mut u64, path: &Path) {
    mix(hash, path.to_string_lossy().as_bytes());
    if let Ok(meta) = std::fs::metadata(path) {
        mix(hash, &meta.len().to_le_bytes());
        if let Ok(modified) = meta.modified() {
            if let Ok(since) = modified.duration_since(SystemTime::UNIX_EPOCH) {
                mix(hash, &since.as_nanos().to_le_bytes());
            }
        }
    }
}

fn walk(hash: &mut u64, dir: &Path, depth: u32) {
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        add_path(hash, &path);
        if path.is_dir() {
            walk(hash, &path, depth + 1);
        }
    }
}

fn fingerprint(planar: &PlanBuild) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    add_path(&mut hash, &planar.manifest_path);
    add_path(&mut hash, &planar.theme_path);
    if let Some(icon) = &planar.icon_path {
        add_path(&mut hash, icon);
    }
    walk(&mut hash, &planar.locales_dir, 0);
    walk(&mut hash, &planar.payload_dir, 0);
    hash
}

/// Copies the payload tree into a throwaway directory. Dev preview installs
/// into `<root>\.xwi-dev-install` and writes shortcuts under `<root>\shortcuts`,
/// so pointing the stub straight at the real payload directory would pollute
/// the project (and feed the next compile its own install output).
fn mirror_payload(from: &Path, to: &Path) -> CliResult<()> {
    let io_err = |what: &str, path: &Path, e: std::io::Error| {
        CliError::new(EXIT_BUILD, format!("{what} `{}`: {e}", path.display()))
    };
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).map_err(|e| io_err("creating", to, e))?;
    let mut stack = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((src_dir, dst_dir)) = stack.pop() {
        let entries = std::fs::read_dir(&src_dir).map_err(|e| io_err("reading", &src_dir, e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_err("reading", &src_dir, e))?;
            let src = entry.path();
            let dst = dst_dir.join(entry.file_name());
            let meta = std::fs::symlink_metadata(&src).map_err(|e| io_err("reading", &src, e))?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                std::fs::create_dir_all(&dst).map_err(|e| io_err("creating", &dst, e))?;
                stack.push((src, dst));
            } else if meta.is_file() {
                std::fs::copy(&src, &dst).map_err(|e| io_err("copying", &src, e))?;
            }
        }
    }
    Ok(())
}

fn spawn_stub(
    stub: &Path,
    plan_path: &Path,
    payload_dir: &Path,
    root: &Path,
    screen: Option<u16>,
) -> CliResult<Child> {
    mirror_payload(payload_dir, root)?;
    let mut command = Command::new(stub);
    command
        .arg("--plan")
        .arg(plan_path)
        .arg("--root")
        .arg(root)
        .stdin(Stdio::null());
    if let Some(id) = screen {
        command.arg("--screen").arg(id.to_string());
    }
    command.spawn().map_err(|e| {
        CliError::new(
            EXIT_STUB,
            format!("cannot start stub `{}`: {e}", stub.display()),
        )
    })
}

pub fn run(
    manifest_path: &Path,
    stub: Option<&Path>,
    screen: Option<u16>,
    no_watch: bool,
) -> CliResult<i32> {
    if !manifest_path.is_file() {
        return Err(CliError::new(
            EXIT_VALIDATION,
            format!("manifest `{}` does not exist", manifest_path.display()),
        ));
    }
    let stub = resolve_stub(stub)?;
    let mut planar = build_plan(manifest_path)?;
    let temp_dir = std::env::temp_dir().join(format!("xwi-dev-{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir).map_err(|e| {
        CliError::new(
            EXIT_BUILD,
            format!("creating `{}`: {e}", temp_dir.display()),
        )
    })?;
    let plan_path = temp_dir.join("plan.bin");
    std::fs::write(&plan_path, &planar.bytes).map_err(|e| {
        CliError::new(
            EXIT_BUILD,
            format!("writing `{}`: {e}", plan_path.display()),
        )
    })?;

    let staging_root = temp_dir.join("root");
    let cleanup = |staging: &Path| {
        cleanup_preview_sandbox(staging);
        let _ = std::fs::remove_dir_all(&temp_dir);
    };
    let mut child = spawn_stub(
        &stub,
        &plan_path,
        &planar.payload_dir,
        &staging_root,
        screen,
    )?;
    println!(
        "Previewing `{}` with `{}` (plan {} bytes, payload `{}`)",
        manifest_path.display(),
        stub.display(),
        planar.bytes.len(),
        planar.payload_dir.display()
    );

    if no_watch {
        let status = child
            .wait()
            .map_err(|e| CliError::new(EXIT_BUILD, format!("waiting for stub: {e}")))?;
        cleanup(&staging_root);
        return Ok(status.code().unwrap_or(EXIT_BUILD));
    }

    println!("Watching manifest, theme, locales, and payload for changes (Ctrl+C to stop)");
    let mut state = fingerprint(&planar);
    loop {
        std::thread::sleep(Duration::from_millis(200));
        match child.try_wait() {
            Ok(Some(status)) => {
                cleanup(&staging_root);
                return Ok(status.code().unwrap_or(0));
            }
            Ok(None) => {}
            Err(e) => {
                let _ = child.kill();
                cleanup(&staging_root);
                return Err(CliError::new(EXIT_BUILD, format!("waiting for stub: {e}")));
            }
        }
        let next_state = fingerprint(&planar);
        if next_state == state {
            continue;
        }
        state = next_state;
        match build_plan(manifest_path) {
            Ok(next) => {
                if let Err(e) = std::fs::write(&plan_path, &next.bytes) {
                    eprintln!("xwi: error: writing `{}`: {e}", plan_path.display());
                    continue;
                }
                let _ = child.kill();
                let _ = child.wait();
                cleanup_preview_sandbox(&staging_root);
                let _ = std::fs::remove_dir_all(&staging_root);
                planar = next;
                match spawn_stub(
                    &stub,
                    &plan_path,
                    &planar.payload_dir,
                    &staging_root,
                    screen,
                ) {
                    Ok(next_child) => {
                        child = next_child;
                        state = fingerprint(&planar);
                        println!("Reloaded plan ({} bytes)", planar.bytes.len());
                    }
                    Err(e) => {
                        eprintln!("xwi: error: {}", e.message);
                        cleanup(&staging_root);
                        return Err(e);
                    }
                }
            }
            Err(e) => eprintln!("xwi: error: {}", e.message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_key_matches_runtime_prefix() {
        // Cross-language contract: engine/rt/install.cpp `sandbox_prefix`
        // produced this key for `--root` = the probe path below.
        let probe = Path::new(r"C:\Users\wave\AppData\Local\Temp\xwi-dev-26240\root");
        assert_eq!(sandbox_registry_key(probe), "856c2f68");
    }
}
