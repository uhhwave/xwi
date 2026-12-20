//! `xwi doctor` — environment checks with actionable fixes (`specs/cli.md`).

use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub level: Level,
    pub detail: String,
    pub fix: Option<String>,
}

impl Check {
    fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            level: Level::Ok,
            detail: detail.into(),
            fix: None,
        }
    }
    fn warn(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            level: Level::Warn,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
    fn fail(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            name,
            level: Level::Fail,
            detail: detail.into(),
            fix: Some(fix.into()),
        }
    }
}

const MACHINE_AMD64: u16 = 0x8664;
const MACHINE_ARM64: u16 = 0xAA64;

/// Read the PE `Machine` field. Returns `None` if the file is not a PE.
pub fn pe_machine(path: &Path) -> Option<u16> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    if pe_off.checked_add(6)? > bytes.len() || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes([bytes[pe_off + 4], bytes[pe_off + 5]]))
}

pub fn arch_name(machine: u16) -> &'static str {
    match machine {
        MACHINE_AMD64 => "x64",
        MACHINE_ARM64 => "arm64",
        _ => "unknown",
    }
}

/// Search `stubs/` upward from the given anchors.
///
/// A directory containing `stub-x64.exe` wins over an existing but empty or
/// wrong-architecture `stubs/` directory. The first pass checks every anchor
/// for a real stub; the second pass remembers an existing `stubs/` directory
/// so diagnostics can still point at a missing or bad stub.
fn discover_stubs_dir(starts: &[&Path]) -> PathBuf {
    for start in starts {
        for anc in start.ancestors() {
            let candidate = anc.join("stubs");
            if candidate.join("stub-x64.exe").is_file() {
                return candidate;
            }
        }
    }
    for start in starts {
        for anc in start.ancestors() {
            let candidate = anc.join("stubs");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    PathBuf::from("stubs")
}

/// Where `stubs/` is expected.
///
/// Search order:
/// 1. `stubs/stub-x64.exe` in the directory of the `xwi` executable or any
///    ancestor (repo dev layout: `target/debug/xwi.exe` finds `<repo>/stubs`).
/// 2. `stubs/stub-x64.exe` in the current directory or any ancestor (running
///    `xwi test` from a project folder such as `specs/golden/sample`).
/// 3. An existing `stubs/` directory along the same ancestor chains, so
///    `xwi doctor` can report a missing or wrong-architecture stub.
/// 4. `stubs` relative to the current directory.
pub fn stubs_dir() -> PathBuf {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    let cwd = std::env::current_dir().ok();
    let mut starts: Vec<&Path> = Vec::new();
    if let Some(dir) = exe_dir {
        starts.push(dir);
    }
    if let Some(dir) = cwd.as_deref() {
        starts.push(dir);
    }
    discover_stubs_dir(&starts)
}

fn find_in_path(names: &[&str]) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn kits_bin_dirs() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(sdk) = std::env::var_os("WindowsSdkDir") {
        if !sdk.is_empty() {
            roots.push(PathBuf::from(sdk));
        }
    }
    for base in [
        std::env::var_os("ProgramFiles(x86)").map(PathBuf::from),
        std::env::var_os("ProgramFiles").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    {
        roots.push(base.join("Windows Kits").join("10"));
    }
    let mut out = Vec::new();
    for root in roots {
        let bin = root.join("bin");
        if let Ok(entries) = std::fs::read_dir(&bin) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            versions.reverse();
            for version in versions {
                let x64 = version.join("x64");
                if x64.is_dir() {
                    out.push(x64);
                }
            }
        }
    }
    out
}

fn check_stub(name: &str, machine: u16, required: bool) -> Check {
    let path = stubs_dir().join(name);
    if !path.is_file() {
        if required {
            return Check::fail(
                "stub",
                format!("`{}` is missing", path.display()),
                "build the engine stubs and place them in `stubs/` next to xwi.exe, in a parent folder of the project, or set XWI_STUB",
            );
        }
        return Check::warn(
            "stub",
            format!("`{}` is missing (optional)", path.display()),
            "arm64 builds are deferred; x64 installers work without it",
        );
    }
    match pe_machine(&path) {
        Some(m) if m == machine => {
            Check::ok("stub", format!("{} ({})", path.display(), arch_name(m)))
        }
        Some(m) => Check::fail(
            "stub",
            format!(
                "`{}` is {} (expected {})",
                path.display(),
                arch_name(m),
                arch_name(machine)
            ),
            "replace the stub with a build for the matching architecture",
        ),
        None => Check::fail(
            "stub",
            format!("`{}` is not a valid PE file", path.display()),
            "rebuild the engine stubs",
        ),
    }
}

fn check_sdk() -> Check {
    let kits = kits_bin_dirs();
    let sdk_bin = kits
        .iter()
        .find(|dir| dir.join("rc.exe").is_file() || dir.join("signtool.exe").is_file());
    match sdk_bin {
        Some(dir) => Check::ok(
            "Windows SDK",
            dir.parent().unwrap_or(dir).display().to_string(),
        ),
        None => Check::warn(
            "Windows SDK",
            "Windows 10/11 SDK was not found",
            "install the Windows SDK (needed to rebuild the C++ engine) or set WindowsSdkDir",
        ),
    }
}

fn check_signtool() -> (Check, Option<PathBuf>) {
    if let Some(tool) = find_in_path(&["signtool.exe", "signtool"]) {
        return (
            Check::ok("signtool", tool.display().to_string()),
            Some(tool),
        );
    }
    for dir in kits_bin_dirs() {
        let tool = dir.join("signtool.exe");
        if tool.is_file() {
            return (
                Check::ok("signtool", tool.display().to_string()),
                Some(tool),
            );
        }
    }
    (
        Check::warn(
            "signtool",
            "signtool was not found on PATH or in the Windows SDK",
            "install the Windows SDK or add signtool.exe to PATH before signing",
        ),
        None,
    )
}

fn check_signing() -> Check {
    let path = xwi_sign::config_path();
    match xwi_sign::SignConfig::load(&path) {
        Ok(cfg) if cfg.profiles.is_empty() => Check::warn(
            "signing",
            format!("`{}` defines no profiles", path.display()),
            "add a [profiles.<name>] entry to sign.toml (or use --no-sign for unsigned builds)",
        ),
        Ok(cfg) => {
            let names: Vec<&str> = cfg.profiles.keys().map(String::as_str).collect();
            Check::ok(
                "signing",
                format!(
                    "`{}`: {} profile(s): {}",
                    path.display(),
                    names.len(),
                    names.join(", ")
                ),
            )
        }
        Err(xwi_sign::SignError::ConfigMissing { path }) => Check::warn(
            "signing",
            format!("`{path}` does not exist"),
            "create ~/.config/xwi/sign.toml when you are ready to sign (or build with --no-sign)",
        ),
        Err(e) => Check::fail(
            "signing",
            e.to_string(),
            "fix the signing config at ~/.config/xwi/sign.toml",
        ),
    }
}

fn check_output_dir() -> Check {
    let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let probe = dir.join(format!(".xwi-doctor-{}.tmp", std::process::id()));
    match std::fs::write(&probe, b"probe") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            Check::ok("output dir", dir.display().to_string())
        }
        Err(e) => Check::warn(
            "output dir",
            format!("`{}` is not writable: {e}", dir.display()),
            "run xwi from a writable directory or pass --out <dir> to build",
        ),
    }
}

fn check_long_paths() -> Check {
    if cfg!(not(windows)) {
        return Check::ok("long paths", "not applicable on this host");
    }
    let output = Command::new("reg")
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem",
            "/v",
            "LongPathsEnabled",
        ])
        .output();
    let enabled = output.ok().is_some_and(|o| {
        let text = String::from_utf8_lossy(&o.stdout);
        text.lines().any(|line| {
            line.contains("LongPathsEnabled") && line.split_whitespace().last() == Some("0x1")
        })
    });
    if enabled {
        Check::ok("long paths", "LongPathsEnabled = 1")
    } else {
        Check::warn(
            "long paths",
            "Win32 long paths are disabled (install paths are limited to 260 characters unless the engine uses \\\\?\\)",
            "enable LongPathsEnabled in HKLM\\SYSTEM\\CurrentControlSet\\Control\\FileSystem or group policy",
        )
    }
}

fn check_elevated() -> Check {
    if cfg!(not(windows)) {
        return Check::ok("elevation", "not applicable on this host");
    }
    let elevated = Command::new("whoami")
        .args(["/groups"])
        .output()
        .ok()
        .is_some_and(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            text.contains("S-1-16-12288") || text.contains("S-1-16-16384")
        });
    if elevated {
        Check::ok(
            "elevation",
            "shell is elevated (per-machine installs and machine-wide registry writes are available)",
        )
    } else {
        Check::ok(
            "elevation",
            "shell is not elevated (per-user installs work; per-machine builds need elevation)",
        )
    }
}

/// Run all checks, print them, and return the process exit code.
pub fn run() -> i32 {
    let mut checks = vec![Check::ok(
        "maker",
        format!("xwi {}", env!("CARGO_PKG_VERSION")),
    )];
    checks.push(check_stub("stub-x64.exe", MACHINE_AMD64, true));
    checks.push(check_stub("stub-arm64.exe", MACHINE_ARM64, false));
    checks.push(check_sdk());
    checks.push(check_signtool().0);
    checks.push(check_signing());
    checks.push(check_output_dir());
    checks.push(check_long_paths());
    checks.push(check_elevated());

    let mut stub_failed = false;
    for check in &checks {
        let tag = match check.level {
            Level::Ok => "[ok]  ",
            Level::Warn => "[warn]",
            Level::Fail => "[fail]",
        };
        println!("{tag} {}: {}", check.name, check.detail);
        if let Some(fix) = &check.fix {
            println!("       fix: {fix}");
        }
        if check.name == "stub" && check.level == Level::Fail {
            stub_failed = true;
        }
    }
    if stub_failed { 6 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_arm64_stub_machine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stub-arm64.exe");
        // Minimal DOS header + PE header + machine field.
        let mut bytes = vec![0u8; 0x80];
        bytes[0..2].copy_from_slice(b"MZ");
        bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
        bytes[0x44..0x46].copy_from_slice(&MACHINE_ARM64.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(pe_machine(&path), Some(MACHINE_ARM64));
        assert_eq!(arch_name(pe_machine(&path).unwrap()), "arm64");

        std::fs::write(&path, b"not a pe").unwrap();
        assert_eq!(pe_machine(&path), None);
        assert_eq!(pe_machine(&dir.path().join("missing")), None);
    }

    #[test]
    fn finds_stub_from_nested_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let stub = repo.join("stubs").join("stub-x64.exe");
        std::fs::create_dir_all(stub.parent().unwrap()).unwrap();
        std::fs::write(&stub, b"stub").unwrap();
        let exe_dir = repo.join("target").join("debug");
        let project = repo.join("specs").join("golden").join("sample");
        std::fs::create_dir_all(&exe_dir).unwrap();
        std::fs::create_dir_all(&project).unwrap();

        let found = discover_stubs_dir(&[&exe_dir, &project]);
        assert_eq!(found, repo.join("stubs"));

        // Running from the nested project folder alone must also work.
        let found = discover_stubs_dir(&[&project]);
        assert_eq!(found, repo.join("stubs"));
    }

    #[test]
    fn prefers_a_real_stub_over_an_empty_stubs_dir() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("stubs")).unwrap();
        let project = dir.path().join("project");
        let project_stub = project.join("stubs").join("stub-x64.exe");
        std::fs::create_dir_all(project_stub.parent().unwrap()).unwrap();
        std::fs::write(&project_stub, b"stub").unwrap();
        let exe_dir = elsewhere.join("bin");
        std::fs::create_dir_all(&exe_dir).unwrap();

        let found = discover_stubs_dir(&[&exe_dir, &project]);
        assert_eq!(found, project.join("stubs"));
    }

    #[test]
    fn reports_empty_stub_folder_and_relative_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let empty = work.join("stubs");
        std::fs::create_dir_all(&empty).unwrap();
        let nested = work.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();

        let found = discover_stubs_dir(&[&nested]);
        assert_eq!(found, empty);

        let bare = dir.path().join("bare");
        std::fs::create_dir_all(&bare).unwrap();
        let found = discover_stubs_dir(&[&bare]);
        assert_eq!(found, PathBuf::from("stubs"));
    }
}
