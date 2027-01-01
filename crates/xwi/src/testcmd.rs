//! `xwi test` — build an unsigned fixture installer, install it into a
//! sandboxed root, assert the installed tree and journal, uninstall it, and
//! assert the tree is clean (`specs/cli.md`).

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use xwi_format::compile::{PayloadScan, compile, load_project, scan_payload};
use xwi_format::dat::UninstallData;
use xwi_format::manifest::LocationName;

use crate::devcmd::{map_format, resolve_stub};
use crate::{
    BuildArgs, CliError, CliResult, EXIT_BUILD, EXIT_TEST_ARTIFACTS, EXIT_TEST_ASSERT,
    EXIT_VALIDATION,
};

const SELF_DELETE_WAIT: Duration = Duration::from_secs(12);

fn assert_fail(message: impl Into<String>) -> CliError {
    CliError::new(EXIT_TEST_ASSERT, message)
}

fn artifacts_fail(message: impl Into<String>) -> CliError {
    CliError::new(EXIT_TEST_ARTIFACTS, message)
}

fn location_dir(location: LocationName) -> &'static str {
    match location {
        LocationName::Desktop => "desktop",
        LocationName::StartMenu => "start-menu",
        LocationName::Startup => "startup",
    }
}

/// Query only this test's sandbox subtree. A dev preview or another sandbox
/// run using a different `--root` has a different key and must never make the
/// test think its uninstaller left something behind.
fn sandbox_registry(root: &Path, app_id: &str) -> Option<String> {
    let key = crate::devcmd::sandbox_registry_key(root);
    let full = format!(r"HKCU\Software\xwi-sandbox\{key}");
    let output = Command::new("reg.exe")
        .args(["query", &full, "/s"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.contains(app_id).then(|| text.into_owned())
}

fn read_log_preview(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let tail: Vec<&str> = text.lines().rev().take(12).collect();
    tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
}

fn run_case(
    label: &str,
    setup: &Path,
    manifest: &xwi_format::manifest::Manifest,
    payload: &PayloadScan,
    all_users: bool,
    temp: &Path,
) -> CliResult<()> {
    let root = temp.join(format!("root-{label}"));
    std::fs::create_dir_all(&root)
        .map_err(|e| assert_fail(format!("{label}: creating `{}`: {e}", root.display())))?;
    let log = temp.join(format!("{label}.log"));

    // ---- Install silently into the sandbox -------------------------------
    let mut install_cmd = Command::new(setup);
    install_cmd
        .arg("/S")
        .arg("--root")
        .arg(&root)
        .arg(format!("/LOG={}", log.display()));
    if all_users {
        install_cmd.arg("/ALLUSERS");
    }
    let output = install_cmd
        .output()
        .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
    if !output.status.success() {
        return Err(assert_fail(format!(
            "{label}: install exited with {:?}\nlog: {}",
            output.status.code(),
            read_log_preview(&log)
        )));
    }

    let install_dir = root.join("install");
    for file in &payload.files {
        let dest = install_dir.join(file.path.replace('/', "\\"));
        let installed = std::fs::read(&dest).map_err(|e| {
            assert_fail(format!(
                "{label}: installed file `{}` missing: {e}",
                file.path
            ))
        })?;
        let expected = std::fs::read(&file.abs_path)
            .map_err(|e| assert_fail(format!("{label}: reading payload `{}`: {e}", file.path)))?;
        if installed != expected {
            return Err(assert_fail(format!(
                "{label}: installed file `{}` differs from payload",
                file.path
            )));
        }
    }
    for required in ["unins000.exe", "unins000.dat"] {
        if !install_dir.join(required).is_file() {
            return Err(assert_fail(format!(
                "{label}: `{required}` was not installed"
            )));
        }
    }

    let dat_bytes = std::fs::read(install_dir.join("unins000.dat"))
        .map_err(|e| assert_fail(format!("{label}: reading unins000.dat: {e}")))?;
    let dat = UninstallData::decode(&dat_bytes)
        .map_err(|e| assert_fail(format!("{label}: unins000.dat does not decode: {e}")))?;
    if !dat.committed {
        return Err(assert_fail(format!(
            "{label}: unins000.dat is not committed"
        )));
    }
    if dat.journal.entries.is_empty() {
        return Err(assert_fail(format!(
            "{label}: unins000.dat journal is empty; nothing could be uninstalled"
        )));
    }
    let expected_scope = if all_users {
        xwi_format::plan::Scope::Machine
    } else {
        xwi_format::plan::Scope::PerUser
    };
    if dat.options.scope != expected_scope {
        return Err(assert_fail(format!(
            "{label}: journal scope {:?}, expected {:?}",
            dat.options.scope, expected_scope
        )));
    }
    let expected_location = install_dir.to_string_lossy();
    if dat.arp.install_location.to_lowercase() != expected_location.to_lowercase() {
        return Err(assert_fail(format!(
            "{label}: ARP InstallLocation `{}` != `{}`",
            dat.arp.install_location, expected_location
        )));
    }
    if dat.arp.display_name != manifest.app.name || dat.arp.version != manifest.app.version {
        return Err(assert_fail(format!(
            "{label}: ARP metadata mismatch ({} {})",
            dat.arp.display_name, dat.arp.version
        )));
    }
    if dat.overrides.theme_tokens.is_empty() || dat.overrides.strings.is_empty() {
        return Err(assert_fail(format!(
            "{label}: uninstaller overrides (theme/strings) were not recorded"
        )));
    }
    // Uninstaller labels must be present and the table sorted: the runtime
    // looks strings up with a binary search, so unsorted appended keys are
    // silently invisible.
    let ids: Vec<u32> = dat.overrides.strings.iter().map(|(id, _)| *id).collect();
    let mut sorted_ids = ids.clone();
    sorted_ids.sort_unstable();
    if ids != sorted_ids {
        return Err(assert_fail(format!(
            "{label}: uninstaller override strings are not sorted by id"
        )));
    }
    let lookup = |key: &str| -> Option<&str> {
        let id = xwi_format::plan::string_id(key);
        dat.overrides
            .strings
            .binary_search_by_key(&id, |(i, _)| *i)
            .ok()
            .map(|i| dat.overrides.strings[i].1.as_str())
    };
    for key in [
        "uninstall.title",
        "uninstall.body",
        "uninstall.confirm",
        "uninstall.incomplete",
        "uninstall.progress",
        "uninstall.done.title",
        "uninstall.done.body",
        "failure.title",
        "failure.body",
        "failure.retry",
        "failure.close",
        "progress.stage.preparing",
        "progress.stage.extracting",
        "progress.stage.finishing",
        "progress.stage.rolling_back",
        "progress.percent",
    ] {
        let Some(text) = lookup(key) else {
            return Err(assert_fail(format!(
                "{label}: uninstaller string `{key}` is missing from unins000.dat"
            )));
        };
        if text.trim().is_empty() {
            return Err(assert_fail(format!(
                "{label}: uninstaller string `{key}` is empty"
            )));
        }
    }
    // v2 required theme tokens (light/dark variants, type sizes, layout,
    // components) must reach the uninstaller alongside the v1 palette tokens.
    // Tags 36-39 are optional motion/branding extras and are omitted here
    // because the fixture theme uses the defaults.
    for tag in 1..=35u16 {
        if !dat.overrides.theme_tokens.iter().any(|(t, _)| *t == tag) {
            return Err(assert_fail(format!(
                "{label}: theme token tag {tag} is missing from unins000.dat"
            )));
        }
    }

    for shortcut in &manifest.shortcuts {
        let path = root
            .join("shortcuts")
            .join(location_dir(shortcut.location))
            .join(format!("{}.lnk", shortcut.name));
        if !path.is_file() {
            return Err(assert_fail(format!(
                "{label}: shortcut `{}` was not created",
                path.display()
            )));
        }
    }

    if sandbox_registry(&root, &manifest.app.id).is_none() {
        return Err(assert_fail(format!(
            "{label}: sandboxed ARP entry for `{}` not found under HKCU\\Software\\xwi-sandbox\\{}",
            manifest.app.id,
            crate::devcmd::sandbox_registry_key(&root)
        )));
    }

    // ---- Repair silently: damage files, then --repair must restore them --
    if !payload.files.is_empty() {
        let first = &payload.files[0];
        let first_dest = install_dir.join(first.path.replace('/', "\\"));
        std::fs::remove_file(&first_dest).map_err(|e| {
            assert_fail(format!("{label}: cannot damage {} for repair check: {e}", first.path))
        })?;
        let mut damaged: Vec<String> = vec![first.path.clone()];
        if let Some(second) = payload.files.get(1) {
            let second_dest = install_dir.join(second.path.replace('/', "\\"));
            std::fs::write(&second_dest, b"corrupted-bytes")
                .map_err(|e| assert_fail(format!("{label}: cannot corrupt {}: {e}", second.path)))?;
            damaged.push(second.path.clone());
        }
        let repair_log = temp.join(format!("{label}-repair.log"));
        let mut repair_cmd = Command::new(setup);
        repair_cmd.arg("--repair").arg("/S").arg("--root").arg(&root);
        if all_users {
            repair_cmd.arg("/ALLUSERS");
        }
        repair_cmd.arg(format!("/LOG={}", repair_log.display()));
        let repair_out = repair_cmd
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start repair: {e}")))?;
        if !repair_out.status.success() {
            return Err(assert_fail(format!(
                "{label}: repair exited with {:?}\nlog: {}",
                repair_out.status.code(),
                read_log_preview(&repair_log)
            )));
        }
        for path in &damaged {
            let dest = install_dir.join(path.replace('/', "\\"));
            let restored = std::fs::read(&dest).map_err(|e| {
                assert_fail(format!("{label}: repaired file `{path}` missing: {e}"))
            })?;
            let expected = std::fs::read(
                &payload
                    .files
                    .iter()
                    .find(|f| &f.path == path)
                    .expect("damaged path is a payload file")
                    .abs_path,
            )
            .map_err(|e| assert_fail(format!("{label}: reading payload `{path}`: {e}")))?;
            if restored != expected {
                return Err(assert_fail(format!(
                    "{label}: repair did not restore `{path}`"
                )));
            }
        }
        fn has_backup(dir: &Path) -> bool {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return false;
            };
            entries.flatten().any(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.contains(".xwi-bak-")
                    || (e.path().is_dir() && has_backup(&e.path()))
            })
        }
        if has_backup(&install_dir) {
            return Err(artifacts_fail(format!(
                "{label}: repair left .xwi-bak backups behind"
            )));
        }
    }

    // ---- Uninstall silently from the sandbox ------------------------------
    let uninstaller = install_dir.join("unins000.exe");
    let mut uninstall_cmd = Command::new(&uninstaller);
    uninstall_cmd
        .arg("/S")
        .arg("--root")
        .arg(&root)
        .arg("--no-shell");
    let output = uninstall_cmd
        .output()
        .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
    if !output.status.success() {
        return Err(assert_fail(format!(
            "{label}: uninstall exited with {:?}\nlog: {}",
            output.status.code(),
            read_log_preview(&log)
        )));
    }

    // The uninstaller removes itself asynchronously after exiting.
    let deadline = Instant::now() + SELF_DELETE_WAIT;
    let clean = || {
        !root.join("install").exists()
            && !root.join("shortcuts").exists()
            && sandbox_registry(&root, &manifest.app.id).is_none()
    };
    while !clean() {
        if Instant::now() >= deadline {
            let mut leftovers = Vec::new();
            if root.join("install").exists() {
                leftovers.push("install/".to_string());
                if let Ok(entries) = std::fs::read_dir(root.join("install")) {
                    for entry in entries.flatten() {
                        leftovers.push(format!("install/{}", entry.file_name().to_string_lossy()));
                    }
                }
            }
            if root.join("shortcuts").exists() {
                leftovers.push("shortcuts/".to_string());
            }
            if sandbox_registry(&root, &manifest.app.id).is_some() {
                leftovers.push(format!(
                    "HKCU\\Software\\xwi-sandbox\\{}",
                    crate::devcmd::sandbox_registry_key(&root)
                ));
            }
            return Err(artifacts_fail(format!(
                "{label}: uninstall left artifacts behind: {}",
                leftovers.join(", ")
            )));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(())
}

fn sandbox_key(root: &Path) -> String {
    format!(
        r"HKCU\Software\xwi-sandbox\{}",
        crate::devcmd::sandbox_registry_key(root)
    )
}

fn registry_dump(root: &Path) -> Option<String> {
    let output = Command::new("reg.exe")
        .args(["query", &sandbox_key(root), "/s"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn count_files_with_ext(dir: &Path, ext: &str) -> usize {
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_files_with_ext(&path, ext);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
            {
                count += 1;
            }
        }
    }
    count
}

fn temp_leftovers(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                found.extend(temp_leftovers(&path));
            } else if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains(".xwi-tmp-") || n.contains(".xwi-bak-"))
            {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

fn wait_clean(root: &Path, manifest: &xwi_format::manifest::Manifest, label: &str) -> CliResult<()> {
    let deadline = Instant::now() + SELF_DELETE_WAIT;
    loop {
        let clean = !root.join("install").exists()
            && !root.join("shortcuts").exists()
            && sandbox_registry(root, &manifest.app.id).is_none();
        if clean {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let mut leftovers = Vec::new();
            if root.join("install").exists() {
                leftovers.push("install/".to_string());
            }
            if root.join("shortcuts").exists() {
                leftovers.push("shortcuts/".to_string());
            }
            if sandbox_registry(root, &manifest.app.id).is_some() {
                leftovers.push(sandbox_key(root));
            }
            return Err(artifacts_fail(format!(
                "{label}: uninstall left artifacts behind: {}",
                leftovers.join(", ")
            )));
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn verify_installed_tree(
    label: &str,
    install_dir: &Path,
    payload: &PayloadScan,
) -> CliResult<()> {
    for file in &payload.files {
        let dest = install_dir.join(file.path.replace('/', "\\"));
        let installed = std::fs::read(&dest)
            .map_err(|e| assert_fail(format!("{label}: installed file `{}` missing: {e}", file.path)))?;
        let expected = std::fs::read(&file.abs_path)
            .map_err(|e| assert_fail(format!("{label}: reading payload `{}`: {e}", file.path)))?;
        if installed != expected {
            return Err(assert_fail(format!(
                "{label}: installed file `{}` differs from payload",
                file.path
            )));
        }
    }
    for required in ["unins000.exe", "unins000.dat"] {
        if !install_dir.join(required).is_file() {
            return Err(assert_fail(format!(
                "{label}: `{required}` was not installed"
            )));
        }
    }
    Ok(())
}

/// Cancel/rollback, preflight, reinstall/update, uninstall cancel/resume and
/// incomplete-journal recovery checks driven through the real stub in sandbox
/// mode (`--root`). Each case asserts both the filesystem and the sandbox
/// registry, and every root is under `temp` so nothing touches the real system.
fn reliability_tests(
    setup: &Path,
    manifest: &xwi_format::manifest::Manifest,
    payload: &PayloadScan,
    ops_count: usize,
    temp: &Path,
) -> CliResult<()> {
    let app_id = manifest.app.id.as_str();
    let setup_args = |root: &Path, log: &Path, extra: &[String]| -> Vec<String> {
        let mut args = vec![
            "/S".to_string(),
            "--root".to_string(),
            root.display().to_string(),
            format!("/LOG={}", log.display()),
        ];
        args.extend(extra.iter().cloned());
        args
    };

    // ---- 1. Cancel at each progress step: rollback leaves nothing behind ----
    let max_cancel = ops_count.clamp(1, 9);
    for n in 1..=max_cancel {
        let label = format!("reliability: cancel install after step {n}");
        let root = temp.join(format!("rel-cancel-{n}"));
        let log = temp.join(format!("rel-cancel-{n}.log"));
        let out = Command::new(setup)
            .args(setup_args(
                &root,
                &log,
                &["--cancel-after-progress".to_string(), n.to_string()],
            ))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.code() != Some(1602) {
            return Err(assert_fail(format!(
                "{label}: exited with {:?}, expected 1602\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        if root.join("install").exists()
            || root.join("shortcuts").exists()
            || sandbox_registry(&root, app_id).is_some()
        {
            return Err(assert_fail(format!(
                "{label}: rollback left files, shortcuts or the sandbox registry key behind"
            )));
        }
        let stray = temp_leftovers(&root);
        if !stray.is_empty() {
            return Err(assert_fail(format!(
                "{label}: rollback left temporary files: {}",
                stray.join(", ")
            )));
        }
    }

    // ---- 2. Preflight rejects a path that is a file before any writes ------
    {
        let label = "reliability: preflight conflict";
        let root = temp.join("rel-preflight");
        std::fs::create_dir_all(&root)
            .map_err(|e| assert_fail(format!("{label}: creating `{}`: {e}", root.display())))?;
        std::fs::write(root.join("install"), b"not a folder")
            .map_err(|e| assert_fail(format!("{label}: creating conflicting file: {e}")))?;
        let log = temp.join("rel-preflight.log");
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.code() != Some(1603) {
            return Err(assert_fail(format!(
                "{label}: exited with {:?}, expected 1603\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("preflight") {
            return Err(assert_fail(format!(
                "{label}: log does not mention preflight:\n{}",
                read_log_preview(&log)
            )));
        }
        if !root.join("install").is_file()
            || root.join("shortcuts").exists()
            || sandbox_registry(&root, app_id).is_some()
        {
            return Err(assert_fail(format!(
                "{label}: rejection modified the conflicting path or wrote registry/shortcuts"
            )));
        }
    }

    // ---- 3. Reinstall/update twice: one shortcut set, one ARP entry, URLs ----
    {
        let label = "reliability: reinstall";
        let root = temp.join("rel-reinstall");
        let log = temp.join("rel-reinstall.log");
        for pass in 1..=2 {
            let out = Command::new(setup)
                .args(setup_args(&root, &log, &[]))
                .output()
                .map_err(|e| assert_fail(format!("{label} pass {pass}: cannot start setup: {e}")))?;
            if !out.status.success() {
                return Err(assert_fail(format!(
                    "{label} pass {pass}: exited with {:?}\nlog: {}",
                    out.status.code(),
                    read_log_preview(&log)
                )));
            }
            verify_installed_tree(label, &root.join("install"), payload)?;
        }
        for shortcut in &manifest.shortcuts {
            let path = root
                .join("shortcuts")
                .join(location_dir(shortcut.location))
                .join(format!("{}.lnk", shortcut.name));
            if !path.is_file() {
                return Err(assert_fail(format!(
                    "{label}: shortcut `{}` is missing after the second install",
                    path.display()
                )));
            }
        }
        let lnk_count = count_files_with_ext(&root.join("shortcuts"), "lnk");
        if lnk_count != manifest.shortcuts.len() {
            return Err(assert_fail(format!(
                "{label}: expected {} shortcut(s), found {lnk_count} after reinstalling",
                manifest.shortcuts.len()
            )));
        }
        let dump = registry_dump(&root)
            .ok_or_else(|| assert_fail(format!("{label}: sandbox ARP registry key is missing")))?;
        if dump.matches("DisplayName").count() != 1 {
            return Err(assert_fail(format!(
                "{label}: expected one ARP entry, registry dump:\n{dump}"
            )));
        }
        for value in ["EstimatedSize", "InstallDate"] {
            if !dump.lines().any(|l| l.trim_start().starts_with(value)) {
                return Err(assert_fail(format!(
                    "{label}: ARP value `{value}` is missing:\n{dump}"
                )));
            }
        }
        let install_date = dump
            .lines()
            .find(|l| l.trim_start().starts_with("InstallDate"))
            .and_then(|l| l.split_whitespace().last())
            .unwrap_or("");
        if install_date.len() != 8 || !install_date.bytes().all(|b| b.is_ascii_digit()) {
            return Err(assert_fail(format!(
                "{label}: InstallDate `{install_date}` is not YYYYMMDD"
            )));
        }
        for (value, url, expected) in [
            ("URLInfoAbout", manifest.app.url.as_str(), "URLInfoAbout"),
            ("HelpLink", manifest.app.help_url.as_str(), "HelpLink"),
        ] {
            let line = dump.lines().find(|l| l.trim_start().starts_with(value));
            match (url.is_empty(), line) {
                (true, None) => {}
                (true, Some(_)) => {
                    return Err(assert_fail(format!(
                        "{label}: ARP `{expected}` should be omitted when unset"
                    )));
                }
                (false, Some(line)) if line.contains(url) => {}
                _ => {
                    return Err(assert_fail(format!(
                        "{label}: ARP `{expected}` does not contain `{url}`:\n{dump}"
                    )));
                }
            }
        }

        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: uninstall exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        wait_clean(&root, manifest, label)?;
    }

    // ---- 4. Cancel uninstall, then resume and finish cleanly -----------------
    for n in [1usize, 2] {
        let label = format!("reliability: cancel uninstall after step {n}");
        let root = temp.join(format!("rel-un-cancel-{n}"));
        let log = temp.join(format!("rel-un-cancel-{n}.log"));
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: install exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .arg("--cancel-after-progress")
            .arg(n.to_string())
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
        if out.status.code() != Some(1602) {
            return Err(assert_fail(format!(
                "{label}: exited with {:?}, expected 1602\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        if !root.join("install").exists() {
            return Err(assert_fail(format!(
                "{label}: cancelled uninstall removed the install tree unexpectedly"
            )));
        }
        if !uninstaller.is_file() {
            return Err(assert_fail(format!(
                "{label}: uninstaller disappeared after cancelling"
            )));
        }
        // Resuming the uninstaller must tolerate already-removed entries and
        // finish the job, including the sandbox registry cleanup.
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot resume uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: resume exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        wait_clean(&root, manifest, &label)?;
    }

    // ---- 5. Abrupt exit leaves an uncommitted journal; uninstaller rolls back ----
    {
        let label = "reliability: incomplete journal rollback";
        let root = temp.join("rel-incomplete");
        let log = temp.join("rel-incomplete.log");
        // Progress reports: 1 preparing + one per op + 1 finishing. Crashing on
        // the finishing report leaves every op applied but ARP/commit pending.
        let limit = ops_count + 2;
        let out = Command::new(setup)
            .args(setup_args(
                &root,
                &log,
                &["--crash-after-progress".to_string(), limit.to_string()],
            ))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.success() {
            return Err(assert_fail(format!(
                "{label}: crash hook exited successfully"
            )));
        }
        let install_dir = root.join("install");
        let dat_path = install_dir.join("unins000.dat");
        let bytes = std::fs::read(&dat_path)
            .map_err(|e| assert_fail(format!("{label}: uncommitted unins000.dat missing: {e}")))?;
        let dat = UninstallData::decode(&bytes)
            .map_err(|e| assert_fail(format!("{label}: unins000.dat does not decode: {e}")))?;
        if dat.committed {
            return Err(assert_fail(format!(
                "{label}: journal was committed before the crash"
            )));
        }
        if dat.journal.entries.is_empty() {
            return Err(assert_fail(format!(
                "{label}: uncommitted journal is empty; nothing to roll back"
            )));
        }
        let uninstaller = install_dir.join("unins000.exe");
        if !uninstaller.is_file() {
            return Err(assert_fail(format!(
                "{label}: unins000.exe was not on disk for the recovery run"
            )));
        }
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: recovery uninstall exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("incomplete") {
            return Err(assert_fail(format!(
                "{label}: log does not mention the incomplete journal:\n{}",
                read_log_preview(&log)
            )));
        }
        wait_clean(&root, manifest, label)?;
    }

    // ---- 6. Upgrade backs up replaced files and restores them on rollback ----
    {
        let label = "reliability: upgrade rollback restores v1";
        let root = temp.join("rel-upgrade");
        let log = temp.join("rel-upgrade.log");
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: v1 install exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let install_dir = root.join("install");
        let app = install_dir.join("AcmeStudio.exe");
        let marker = b"previous-version-marker\n".repeat(64);
        std::fs::write(&app, &marker)
            .map_err(|e| assert_fail(format!("{label}: writing marker: {e}")))?;

        // Crash on the finishing report: every payload file was replaced and
        // the journal still carries the restore entries and backups.
        let limit = ops_count + 2;
        let out = Command::new(setup)
            .args(setup_args(
                &root,
                &log,
                &["--crash-after-progress".to_string(), limit.to_string()],
            ))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.success() {
            return Err(assert_fail(format!(
                "{label}: crash hook exited successfully"
            )));
        }
        let dat_path = install_dir.join("unins000.dat");
        let bytes = std::fs::read(&dat_path)
            .map_err(|e| assert_fail(format!("{label}: uncommitted dat missing: {e}")))?;
        let dat = UninstallData::decode(&bytes)
            .map_err(|e| assert_fail(format!("{label}: dat does not decode: {e}")))?;
        if dat.committed {
            return Err(assert_fail(format!("{label}: dat committed before crash")));
        }
        let restore = dat.journal.entries.iter().find_map(|e| match e {
            xwi_format::dat::JournalEntry::Restore { path, backup }
                if path.to_lowercase().ends_with("acmestudio.exe") =>
            {
                Some(backup.clone())
            }
            _ => None,
        });
        let Some(backup) = restore else {
            return Err(assert_fail(format!(
                "{label}: journal has no restore entry for AcmeStudio.exe"
            )));
        };
        if !std::path::Path::new(&backup).is_file() {
            return Err(assert_fail(format!(
                "{label}: backup file `{backup}` was not kept while uncommitted"
            )));
        }

        let uninstaller = install_dir.join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start recovery uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: recovery exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let restored = std::fs::read(&app)
            .map_err(|e| assert_fail(format!("{label}: restored app missing: {e}")))?;
        if restored != marker {
            return Err(assert_fail(format!(
                "{label}: AcmeStudio.exe was not restored to the previous contents"
            )));
        }
        for file in &payload.files {
            if file.path == "AcmeStudio.exe" {
                continue;
            }
            let dest = install_dir.join(file.path.replace('/', "\\"));
            let expected = std::fs::read(&file.abs_path).unwrap_or_default();
            if std::fs::read(&dest).unwrap_or_default() != expected {
                return Err(assert_fail(format!(
                    "{label}: v1 file `{}` is not intact after rollback",
                    file.path
                )));
            }
        }
        let restored_dat = std::fs::read(&dat_path)
            .map_err(|e| assert_fail(format!("{label}: old dat was not restored: {e}")))?;
        let restored_dat = UninstallData::decode(&restored_dat)
            .map_err(|e| assert_fail(format!("{label}: restored dat does not decode: {e}")))?;
        if !restored_dat.committed {
            return Err(assert_fail(format!(
                "{label}: restored dat is not the committed v1 journal"
            )));
        }
        for shortcut in &manifest.shortcuts {
            let path = root
                .join("shortcuts")
                .join(location_dir(shortcut.location))
                .join(format!("{}.lnk", shortcut.name));
            if !path.is_file() {
                return Err(assert_fail(format!(
                    "{label}: v1 shortcut `{}` was not restored",
                    path.display()
                )));
            }
        }
        let stray = temp_leftovers(&root);
        if !stray.is_empty() {
            return Err(assert_fail(format!(
                "{label}: rollback left backups or temp files: {}",
                stray.join(", ")
            )));
        }
        // v1 must still uninstall cleanly through its restored dat.
        let uninstaller = install_dir.join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start v1 uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: v1 uninstall after rollback exited with {:?}",
                out.status.code()
            )));
        }
        wait_clean(&root, manifest, label)?;

        // A successful update must remove the backups and restore entries.
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!("{label}: reinstall after cleanup failed")));
        }
        std::fs::write(&install_dir.join("AcmeStudio.exe"), &marker)
            .map_err(|e| assert_fail(format!("{label}: writing marker: {e}")))?;
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start update: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: update exited with {:?}\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        verify_installed_tree(label, &install_dir, payload)?;
        let stray = temp_leftovers(&root);
        if !stray.is_empty() {
            return Err(assert_fail(format!(
                "{label}: successful update left backups behind: {}",
                stray.join(", ")
            )));
        }
        let bytes = std::fs::read(&dat_path)
            .map_err(|e| assert_fail(format!("{label}: committed dat missing: {e}")))?;
        let dat = UninstallData::decode(&bytes)
            .map_err(|e| assert_fail(format!("{label}: committed dat does not decode: {e}")))?;
        if dat
            .journal
            .entries
            .iter()
            .any(|e| matches!(e, xwi_format::dat::JournalEntry::Restore { .. }))
        {
            return Err(assert_fail(format!(
                "{label}: committed journal still contains restore entries"
            )));
        }
        let uninstaller = install_dir.join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!("{label}: uninstall failed")));
        }
        wait_clean(&root, manifest, label)?;
    }

    // ---- 7. Locked targets: actionable preflight and rollback ---------------
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 0x1;

        // 7a. The launched app is open: preflight catches it before any writes.
        let label = "reliability: file in use preflight";
        let root = temp.join("rel-inuse-preflight");
        let log = temp.join("rel-inuse-preflight.log");
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!("{label}: install failed")));
        }
        let install_dir = root.join("install");
        let app = install_dir.join("AcmeStudio.exe");
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&app)
            .map_err(|e| assert_fail(format!("{label}: locking app: {e}")))?;
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.code() != Some(1603) {
            return Err(assert_fail(format!(
                "{label}: exited with {:?}, expected 1603\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("preflight") || !text.contains("is running") {
            return Err(assert_fail(format!(
                "{label}: log lacks the running-app hint:\n{}",
                read_log_preview(&log)
            )));
        }
        drop(hold);
        verify_installed_tree(label, &install_dir, payload)?;

        // 7b. A non-launch payload file is open: the write fails with the
        // in-use hint, rollback restores every earlier file and leaves v1.
        let label = "reliability: file in use rollback";
        let locked = install_dir.join("docs").join("readme.txt");
        let hold = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&locked)
            .map_err(|e| assert_fail(format!("{label}: locking payload file: {e}")))?;
        let out = Command::new(setup)
            .args(setup_args(&root, &log, &[]))
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
        if out.status.code() != Some(1603) {
            return Err(assert_fail(format!(
                "{label}: exited with {:?}, expected 1603\nlog: {}",
                out.status.code(),
                read_log_preview(&log)
            )));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("in use by another program") {
            return Err(assert_fail(format!(
                "{label}: log lacks the in-use hint:\n{}",
                read_log_preview(&log)
            )));
        }
        drop(hold);
        verify_installed_tree(label, &install_dir, payload)?;
        let stray = temp_leftovers(&root);
        if !stray.is_empty() {
            return Err(assert_fail(format!(
                "{label}: rollback left backups or temp files: {}",
                stray.join(", ")
            )));
        }
        let uninstaller = install_dir.join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("{label}: cannot start uninstaller: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "{label}: v1 uninstall after rollback exited with {:?}",
                out.status.code()
            )));
        }
        wait_clean(&root, manifest, label)?;
    }

    // ---- 8. Accessibility probe: controls expose names, roles, states ------
    {
        let label = "reliability: accessibility probe";
        let root = temp.join("rel-a11y-root");
        let probe = temp.join("rel-a11y-probe.txt");
        for (screen, expected) in [
            ("1", "Continue|role=43"),
            ("3", "Install now|role=43"),
        ] {
            let out = Command::new(setup)
                .arg("--root")
                .arg(&root)
                .args(["--screen", screen, "--a11y-probe"])
                .arg(&probe)
                .output()
                .map_err(|e| assert_fail(format!("{label}: cannot start setup: {e}")))?;
            if !out.status.success() {
                return Err(assert_fail(format!(
                    "{label}: screen {screen} probe exited with {:?}",
                    out.status.code()
                )));
            }
            let text = std::fs::read_to_string(&probe).unwrap_or_default();
            if !text.contains(expected)
                || !text.contains("action=Press")
                || !text.contains("bounds=")
                || text.contains("bounds=-")
            {
                return Err(assert_fail(format!(
                    "{label}: screen {screen} probe output is unexpected:\n{text}"
                )));
            }
            if screen == "3"
                && !(text.contains("role=44") && text.contains("value=Checked"))
            {
                return Err(assert_fail(format!(
                    "{label}: options checkbox is not exposed with role/state:\n{text}"
                )));
            }
        }
        if root.exists() {
            return Err(assert_fail(format!(
                "{label}: probes must not create the sandbox root"
            )));
        }
    }

    Ok(())
}

/// v1.2 Parity-lite checks: min-build preflight, failing PREREQ, and ASSOC
/// journaling/cleanup, all through the real stub in a sandbox.
fn parity_lite_tests(manifest_path: &Path, stub: &Path, temp: &Path) -> CliResult<()> {
    let fixture_dir = manifest_path
        .parent()
        .ok_or_else(|| assert_fail("manifest has no parent directory"))?;
    let base_toml = std::fs::read_to_string(manifest_path)
        .map_err(|e| assert_fail(format!("parity: reading manifest: {e}")))?;
    let app_id = load_project(manifest_path).map_err(map_format)?.manifest.app.id;

    let build_variant = |label: &str, extra: &str| -> CliResult<std::path::PathBuf> {
        let dir = temp.join(format!("parity-{label}"));
        std::fs::create_dir_all(&dir)
            .map_err(|e| assert_fail(format!("parity {label}: creating dir: {e}")))?;
        for entry in std::fs::read_dir(fixture_dir)
            .map_err(|e| assert_fail(format!("parity {label}: reading fixture: {e}")))?
            .flatten()
        {
            let name = entry.file_name();
            if name == "payload" || name == "xwi.toml" {
                continue;
            }
            let dest = dir.join(&name);
            let meta = entry
                .metadata()
                .map_err(|e| assert_fail(format!("parity {label}: metadata: {e}")))?;
            if meta.is_dir() {
                let _ = copy_dir_recursive(&entry.path(), &dest);
            } else {
                let _ = std::fs::copy(entry.path(), dest);
            }
        }
        let _ = copy_dir_recursive(&fixture_dir.join("payload"), &dir.join("payload"));
        std::fs::write(dir.join("xwi.toml"), format!("{base_toml}\n{extra}\n"))
            .map_err(|e| assert_fail(format!("parity {label}: writing manifest: {e}")))?;
        let out = dir.join("out");
        let args = BuildArgs {
            stub: Some(stub.to_path_buf()),
            sign: None,
            no_sign: true,
            single: true,
            sliced: false,
            slice_size: None,
            out: Some(out.clone()),
            zstd_level: Some(3),
        update_url: None,
        update_manifest: None,
        };
        crate::build::run(&dir.join("xwi.toml"), &args)
            .map_err(|e| assert_fail(format!("parity {label}: build failed: {}", e.message)))?;
        std::fs::read_dir(&out)
            .map_err(|e| assert_fail(format!("parity {label}: reading out: {e}")))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|e| e == "exe"))
            .ok_or_else(|| assert_fail(format!("parity {label}: no setup exe")))
    };

    // 1. Build floor blocks before any install directory is created.
    {
        let exe = build_variant("floor", "[preflight]\nmin_windows_build = 99999")?;
        let root = temp.join("parity-root-floor");
        let log = temp.join("parity-floor.log");
        let out = Command::new(&exe)
            .args(["/S", "--root"])
            .arg(&root)
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("parity floor: launch: {e}")))?;
        if out.status.success() || root.join("install").exists() {
            return Err(assert_fail(
                "parity floor: setup should have refused the Windows build floor",
            ));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("needs Windows build") {
            return Err(assert_fail(format!(
                "parity floor: build message missing: {}",
                read_log_preview(&log)
            )));
        }
    }

    // 2. Failing prerequisite aborts before any install directory is created.
    {
        let exe = build_variant(
            "prereq",
            "[[prerequisites]]\ncommand = \"cmd /c exit 7\"\nsuccess_codes = [0]\n",
        )?;
        let root = temp.join("parity-root-prereq");
        let log = temp.join("parity-prereq.log");
        let out = Command::new(&exe)
            .args(["/S", "--root"])
            .arg(&root)
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("parity prereq: launch: {e}")))?;
        if out.status.success() || root.join("install").exists() {
            return Err(assert_fail(
                "parity prereq: setup should have refused a failed prerequisite",
            ));
        }
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        if !text.contains("Prerequisite failed") {
            return Err(assert_fail(format!(
                "parity prereq: failure message missing: {}",
                read_log_preview(&log)
            )));
        }
    }

    // 3. File association is journaled and removed on uninstall.
    {
        let exe = build_variant(
            "assoc",
            "[[associations]]\nextension = \"xwitst\"\nprog_id = \"XwiTest.Parity\"\n\n[associations.verbs]\nopen = '\"${INSTALLDIR}\\AcmeStudio.exe\" \"%1\"'\n",
        )?;
        let root = temp.join("parity-root-assoc");
        let install_log = temp.join("parity-assoc.log");
        let out = Command::new(&exe)
            .args(["/S", "--root"])
            .arg(&root)
            .arg(format!("/LOG={}", install_log.display()))
            .output()
            .map_err(|e| assert_fail(format!("parity assoc: launch: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "parity assoc: install failed: {}",
                read_log_preview(&install_log)
            )));
        }
        let key = format!(r"HKCU\Software\xwi-sandbox\{}", crate::devcmd::sandbox_registry_key(&root));
        let reg_out = Command::new("reg.exe")
            .args(["query", &key, "/s"])
            .output()
            .map_err(|e| assert_fail(format!("parity assoc: reg query: {e}")))?;
        let reg_text = String::from_utf8_lossy(&reg_out.stdout);
        if !reg_out.status.success() || !reg_text.contains("XwiTest.Parity") {
            return Err(assert_fail(format!(
                "parity assoc: ProgID not registered in the sandbox registry: {reg_text}"
            )));
        }
        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("parity assoc: uninstall: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail("parity assoc: uninstall failed"));
        }
        let deadline = Instant::now() + SELF_DELETE_WAIT;
        let key_gone = || {
            Command::new("reg.exe")
                .args(["query", &key])
                .output()
                .is_ok_and(|o| !o.status.success())
        };
        let clean = || {
            key_gone()
                && !root.join("install").exists()
                && sandbox_registry(&root, &app_id).is_none()
        };
        while !clean() {
            if Instant::now() >= deadline {
                return Err(assert_fail(format!(
                    "parity assoc: uninstall left artifacts behind (registry {key}, install tree {})",
                    root.join("install").display()
                )));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    // 4. Environment variables expand `${INSTALLDIR}` and are journaled.
    {
        let exe = build_variant(
            "env",
            "[[environment]]\nname = \"XWI_TEST_HOME\"\nvalue = \"${INSTALLDIR}\"\n",
        )?;
        let root = temp.join("parity-root-env");
        let install_log = temp.join("parity-env.log");
        let out = Command::new(&exe)
            .args(["/S", "--root"])
            .arg(&root)
            .arg(format!("/LOG={}", install_log.display()))
            .output()
            .map_err(|e| assert_fail(format!("parity env: launch: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "parity env: install failed: {}",
                read_log_preview(&install_log)
            )));
        }
        let key = format!(
            r"HKCU\Software\xwi-sandbox\{}\0\Environment",
            crate::devcmd::sandbox_registry_key(&root)
        );
        let reg_out = Command::new("reg.exe")
            .args(["query", &key, "/v", "XWI_TEST_HOME"])
            .output()
            .map_err(|e| assert_fail(format!("parity env: reg query: {e}")))?;
        let reg_text = String::from_utf8_lossy(&reg_out.stdout);
        let expected = root.join("install");
        if !reg_out.status.success() || !reg_text.contains(&expected.to_string_lossy().to_string()) {
            return Err(assert_fail(format!(
                "parity env: variable not set to install dir: {reg_text}"
            )));
        }
        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("parity env: uninstall: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail("parity env: uninstall failed"));
        }
        let deadline = Instant::now() + SELF_DELETE_WAIT;
        let key_gone = || {
            Command::new("reg.exe")
                .args(["query", &key])
                .output()
                .is_ok_and(|o| !o.status.success())
        };
        while !key_gone() {
            if Instant::now() >= deadline {
                return Err(assert_fail("parity env: uninstall left registry value behind"));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    // 5. Optional shortcuts honor default_on (including silent installs).
    {
        let exe = build_variant(
            "opt-shortcut",
            "[[shortcuts]]\nlocation = \"desktop\"\nname = \"XwiDefaultOn\"\ntarget = \"AcmeStudio.exe\"\noptional = true\n\n[[shortcuts]]\nlocation = \"desktop\"\nname = \"XwiDefaultOff\"\ntarget = \"AcmeStudio.exe\"\noptional = true\ndefault_on = false\n",
        )?;
        let root = temp.join("parity-root-opt-shortcut");
        let install_log = temp.join("parity-opt-shortcut.log");
        let out = Command::new(&exe)
            .args(["/S", "--root"])
            .arg(&root)
            .arg(format!("/LOG={}", install_log.display()))
            .output()
            .map_err(|e| assert_fail(format!("parity opt-shortcut: launch: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "parity opt-shortcut: install failed: {}",
                read_log_preview(&install_log)
            )));
        }
        let desktop = root.join("shortcuts").join("desktop");
        if !desktop.join("XwiDefaultOn.lnk").is_file() || desktop.join("XwiDefaultOff.lnk").exists() {
            return Err(assert_fail("parity opt-shortcut: default_on was not honored"));
        }
        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(&root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("parity opt-shortcut: uninstall: {e}")))?;
        if !out.status.success() || desktop.join("XwiDefaultOn.lnk").exists() {
            return Err(assert_fail("parity opt-shortcut: uninstall did not remove shortcut"));
        }
    }
    Ok(())
}

/// v1.3 license screen check: a licensed build adds scene 2 with a checkbox
/// and gates the primary action until the terms are accepted.
fn license_tests(manifest_path: &Path, stub: &Path, temp: &Path) -> CliResult<()> {
    let fixture_dir = manifest_path
        .parent()
        .ok_or_else(|| assert_fail("license: manifest has no parent directory"))?;
    let base_toml = std::fs::read_to_string(manifest_path)
        .map_err(|e| assert_fail(format!("license: reading manifest: {e}")))?;
    let dir = temp.join("license-proj");
    copy_dir_recursive(fixture_dir, &dir)
        .map_err(|e| assert_fail(format!("license: copying fixture: {e}")))?;
    std::fs::write(
        dir.join("LICENSE.txt"),
        "ACME LICENSE\n\n1. Terms of use.\n2. No warranty.\n",
    )
    .map_err(|e| assert_fail(format!("license: writing LICENSE.txt: {e}")))?;
    std::fs::write(
        dir.join("xwi.toml"),
        format!("{base_toml}\n[license]\nfile = \"LICENSE.txt\"\n"),
    )
    .map_err(|e| assert_fail(format!("license: writing manifest: {e}")))?;

    let out = dir.join("out");
    let args = BuildArgs {
        stub: Some(stub.to_path_buf()),
        sign: None,
        no_sign: true,
        single: true,
        sliced: false,
        slice_size: None,
        out: Some(out.clone()),
        zstd_level: Some(3),
        update_url: None,
        update_manifest: None,
    };
    crate::build::run(&dir.join("xwi.toml"), &args)?;
    let setup = std::fs::read_dir(&out)
        .map_err(|e| assert_fail(format!("license: reading build output: {e}")))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".exe") && n.contains("-Setup-"))
        })
        .ok_or_else(|| assert_fail("license: build produced no setup exe"))?;
    let probe = temp.join("license-a11y.txt");
    let result = Command::new(&setup)
        .args(["--screen", "2", "--a11y-probe"])
        .arg(&probe)
        .output()
        .map_err(|e| assert_fail(format!("license: a11y probe: {e}")))?;
    if !result.status.success() {
        return Err(assert_fail("license: a11y probe exited with failure"));
    }
    let text = std::fs::read_to_string(&probe)
        .map_err(|e| assert_fail(format!("license: reading probe: {e}")))?;
    if !text.contains("I have read and accept the license terms|role=44")
        || !text.contains("value=Not checked")
        || text.contains("Accept & continue")
    {
        return Err(assert_fail(format!(
            "license: scene 2 accessibility state unexpected:\n{text}"
        )));
    }
    Ok(())
}

/// macOS-feel styles: pkg component gating (silent honors default_on) and
/// drag-style silent install/uninstall, plus a11y probes for scenes 10/11.
fn mac_modes_tests(manifest_path: &Path, stub: &Path, temp: &Path) -> CliResult<()> {
    let fixture_dir = manifest_path
        .parent()
        .ok_or_else(|| assert_fail("mac-modes: manifest has no parent directory"))?;
    let base_toml = std::fs::read_to_string(manifest_path)
        .map_err(|e| assert_fail(format!("mac-modes: reading manifest: {e}")))?;
    let app_id = load_project(manifest_path).map_err(map_format)?.manifest.app.id;

    let build_variant = |label: &str, style: &str, extra: &str| -> CliResult<std::path::PathBuf> {
        let dir = temp.join(format!("mac-{label}-proj"));
        copy_dir_recursive(fixture_dir, &dir)
            .map_err(|e| assert_fail(format!("mac {label}: copying fixture: {e}")))?;
        // The fixture's per-scene overrides target the windows scene set
        // (scenes 1/3 do not exist in drag style); strip them for mac builds.
        let stripped = match (base_toml.find("\n[scenes."), base_toml.find("\n[[shortcuts]]")) {
            (Some(start), Some(end)) if start < end => {
                format!("{}{}", &base_toml[..start], &base_toml[end..])
            }
            _ => base_toml.clone(),
        };
        let toml = stripped.replace("[ui]", &format!("[ui]\nstyle = \"{style}\""));
        std::fs::write(dir.join("xwi.toml"), format!("{toml}\n{extra}\n"))
            .map_err(|e| assert_fail(format!("mac {label}: writing manifest: {e}")))?;
        let out = dir.join("out");
        let args = BuildArgs {
            stub: Some(stub.to_path_buf()),
            sign: None,
            no_sign: true,
            single: true,
            sliced: false,
            slice_size: None,
            out: Some(out.clone()),
            zstd_level: Some(3),
            update_url: None,
            update_manifest: None,
        };
        crate::build::run(&dir.join("xwi.toml"), &args)
            .map_err(|e| assert_fail(format!("mac {label}: build failed: {}", e.message)))?;
        std::fs::read_dir(&out)
            .map_err(|e| assert_fail(format!("mac {label}: reading out: {e}")))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().is_some_and(|e| e == "exe"))
            .ok_or_else(|| assert_fail(format!("mac {label}: no setup exe")))
    };

    let silent_install = |label: &str, setup: &Path, root: &Path| -> CliResult<()> {
        std::fs::create_dir_all(root)
            .map_err(|e| assert_fail(format!("mac {label}: creating root: {e}")))?;
        let log = temp.join(format!("mac-{label}.log"));
        let out = Command::new(setup)
            .args(["/S", "--root"])
            .arg(root)
            .arg(format!("/LOG={}", log.display()))
            .output()
            .map_err(|e| assert_fail(format!("mac {label}: install launch: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!(
                "mac {label}: silent install failed: {}\nlog: {}",
                out.status.code().map(|c| c.to_string()).unwrap_or_default(),
                read_log_preview(&log)
            )));
        }
        Ok(())
    };

    let silent_uninstall = |label: &str, root: &Path| -> CliResult<()> {
        let uninstaller = root.join("install").join("unins000.exe");
        let out = Command::new(&uninstaller)
            .args(["/S", "--root"])
            .arg(root)
            .arg("--no-shell")
            .output()
            .map_err(|e| assert_fail(format!("mac {label}: uninstall launch: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail(format!("mac {label}: uninstall failed")));
        }
        let deadline = Instant::now() + SELF_DELETE_WAIT;
        while root.join("install").exists() || sandbox_registry(root, &app_id).is_some() {
            if Instant::now() >= deadline {
                return Err(assert_fail(format!(
                    "mac {label}: uninstall left artifacts behind"
                )));
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Ok(())
    };

    // pkg: component with default_on = false installs nothing from docs/,
    // everything else installs; the Customize scene exposes the toggle.
    {
        let setup = build_variant(
            "pkg",
            "pkg",
            "[[components]]\nid = \"extras\"\nname = \"Extras & docs\"\nfiles = [\"docs/readme.txt\", \"docs/deep/notes.txt\"]\ndefault_on = false\n",
        )?;
        let probe = temp.join("mac-pkg-a11y.txt");
        let out = Command::new(&setup)
            .args(["--screen", "10", "--a11y-probe"])
            .arg(&probe)
            .output()
            .map_err(|e| assert_fail(format!("mac pkg: a11y probe: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail("mac pkg: a11y probe exited with failure"));
        }
        let text = std::fs::read_to_string(&probe)
            .map_err(|e| assert_fail(format!("mac pkg: reading probe: {e}")))?;
        if !text.contains("Extras & docs") {
            return Err(assert_fail(format!(
                "mac pkg: Customize scene is missing the component toggle:\n{text}"
            )));
        }
        let root = temp.join("mac-root-pkg");
        silent_install("pkg", &setup, &root)?;
        let install = root.join("install");
        for present in ["AcmeStudio.exe", "bin/tool.dll", "unins000.exe"] {
            if !install.join(present.replace('/', "\\")).is_file() {
                return Err(assert_fail(format!(
                    "mac pkg: `{present}` was not installed"
                )));
            }
        }
        for absent in ["docs/readme.txt", "docs/deep/notes.txt"] {
            if install.join(absent.replace('/', "\\")).exists() {
                return Err(assert_fail(format!(
                    "mac pkg: component file `{absent}` installed despite default_on = false"
                )));
            }
        }
        silent_uninstall("pkg", &root)?;
    }

    // drag: silent install is a normal full install; scene 11 exposes the
    // folder target and the Install fallback to the accessibility probe.
    {
        let setup = build_variant("drag", "drag", "")?;
        let probe = temp.join("mac-drag-a11y.txt");
        let out = Command::new(&setup)
            .args(["--screen", "11", "--a11y-probe"])
            .arg(&probe)
            .output()
            .map_err(|e| assert_fail(format!("mac drag: a11y probe: {e}")))?;
        if !out.status.success() {
            return Err(assert_fail("mac drag: a11y probe exited with failure"));
        }
        let text = std::fs::read_to_string(&probe)
            .map_err(|e| assert_fail(format!("mac drag: reading probe: {e}")))?;
        if !text.contains("Drag here to install") {
            return Err(assert_fail(format!(
                "mac drag: drag scene is missing the folder target:\n{text}"
            )));
        }
        let root = temp.join("mac-root-drag");
        silent_install("drag", &setup, &root)?;
        let install = root.join("install");
        for present in [
            "AcmeStudio.exe",
            "bin/tool.dll",
            "docs/readme.txt",
            "docs/deep/notes.txt",
        ] {
            if !install.join(present.replace('/', "\\")).is_file() {
                return Err(assert_fail(format!(
                    "mac drag: `{present}` was not installed"
                )));
            }
        }
        silent_uninstall("drag", &root)?;
    }
    Ok(())
}

/// v1.3 B1 check: update.json generation and the Finish check-and-link button.
fn update_feed_tests(manifest_path: &Path, stub: &Path, temp: &Path) -> CliResult<()> {
    let fixture_dir = manifest_path
        .parent()
        .ok_or_else(|| assert_fail("update: manifest has no parent directory"))?;
    let base_toml = std::fs::read_to_string(manifest_path)
        .map_err(|e| assert_fail(format!("update: reading manifest: {e}")))?;
    let dir = temp.join("update-proj");
    copy_dir_recursive(fixture_dir, &dir)
        .map_err(|e| assert_fail(format!("update: copying fixture: {e}")))?;
    let feed = "https://example.invalid/update.json";
    let download = "https://example.invalid/AcmeStudio-Setup-1.4.0.exe";
    // Insert app.update_manifest into the existing [app] section.
    let patched = base_toml.replacen(
        "publisher = \"Acme, Inc.\"",
        &format!("publisher = \"Acme, Inc.\"\nupdate_manifest = \"{feed}\""),
        1,
    );
    if patched == base_toml {
        return Err(assert_fail("update: could not patch fixture [app] section"));
    }
    std::fs::write(dir.join("xwi.toml"), patched)
        .map_err(|e| assert_fail(format!("update: writing manifest: {e}")))?;

    let out = dir.join("out");
    let args = BuildArgs {
        stub: Some(stub.to_path_buf()),
        sign: None,
        no_sign: true,
        single: true,
        sliced: false,
        slice_size: None,
        out: Some(out.clone()),
        zstd_level: Some(3),
        update_url: Some(download.to_string()),
        update_manifest: None,
    };
    crate::build::run(&dir.join("xwi.toml"), &args)?;
    let setup = std::fs::read_dir(&out)
        .map_err(|e| assert_fail(format!("update: reading build output: {e}")))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".exe") && n.contains("-Setup-"))
        })
        .ok_or_else(|| assert_fail("update: build produced no setup exe"))?;
    let json = std::fs::read_to_string(out.join("update.json"))
        .map_err(|e| assert_fail(format!("update: reading update.json: {e}")))?;
    if !json.contains(download) || !json.contains("\"version\": \"1.4.0\"") || !json.contains("\"sha256\": \"") {
        return Err(assert_fail(format!("update.json unexpected:\n{json}")));
    }
    let probe = temp.join("update-a11y.txt");
    let probe_out = Command::new(&setup)
        .args(["--screen", "5", "--a11y-probe"])
        .arg(&probe)
        .output()
        .map_err(|e| assert_fail(format!("update: a11y probe: {e}")))?;
    if !probe_out.status.success() {
        return Err(assert_fail("update: a11y probe exited with failure"));
    }
    let text = std::fs::read_to_string(&probe)
        .map_err(|e| assert_fail(format!("update: reading probe: {e}")))?;
    if !text.contains("Check for updates|role=43") {
        return Err(assert_fail(format!("update: Finish button missing:\n{text}")));
    }
    Ok(())
}

/// v1.3 language check: multi-locale plans expose a language switch and honor
/// `--snapshot-locale` for deterministic captures.
fn language_tests(setup: &Path, temp: &Path) -> CliResult<()> {
    let probe = temp.join("lang-a11y.txt");
    let out = Command::new(setup)
        .args(["--screen", "1", "--snapshot-locale", "de-DE", "--a11y-probe"])
        .arg(&probe)
        .output()
        .map_err(|e| assert_fail(format!("language: a11y probe: {e}")))?;
    if !out.status.success() {
        return Err(assert_fail("language: a11y probe exited with failure"));
    }
    let text = std::fs::read_to_string(&probe)
        .map_err(|e| assert_fail(format!("language: reading probe: {e}")))?;
    if !text.contains("locale=de-DE")
        || !text.contains("Language: de-DE (current)")
        || !text.contains("Language: en-US")
    {
        return Err(assert_fail(format!("language: probe unexpected:\n{text}")));
    }
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let dest = dst.join(entry.file_name());
        if entry.metadata()?.is_dir() {
            copy_dir_recursive(&entry.path(), &dest)?;
        } else {
            std::fs::copy(entry.path(), dest)?;
        }
    }
    Ok(())
}

pub fn run(manifest_path: &Path, _sandbox: bool, keep: bool, matrix: bool) -> CliResult<i32> {
    if !manifest_path.is_file() {
        return Err(CliError::new(
            EXIT_VALIDATION,
            format!("manifest `{}` does not exist", manifest_path.display()),
        ));
    }
    let stub = resolve_stub(None)?;
    let project = load_project(manifest_path).map_err(map_format)?;
    let payload = scan_payload(&project.payload_dir()).map_err(map_format)?;
    // Compile once up front so compile errors surface before the build.
    let compiled = compile(&project, &payload, true, Vec::new()).map_err(map_format)?;
    let ops_count = compiled.plan.ops.len();

    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = std::env::temp_dir().join(format!("xwi-test-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&temp)
        .map_err(|e| CliError::new(EXIT_BUILD, format!("creating `{}`: {e}", temp.display())))?;
    let dist = temp.join("dist");

    let args = BuildArgs {
        stub: Some(stub.clone()),
        sign: None,
        no_sign: true,
        single: true,
        sliced: false,
        slice_size: None,
        out: Some(dist.clone()),
        zstd_level: Some(3),
        update_url: None,
        update_manifest: None,
    };
    if let Err(e) = crate::build::run(manifest_path, &args) {
        if keep {
            eprintln!("Kept test workspace `{}`", temp.display());
        } else {
            let _ = std::fs::remove_dir_all(&temp);
        }
        return Err(e);
    }
    let setup = std::fs::read_dir(&dist)
        .map_err(|e| CliError::new(EXIT_BUILD, format!("reading `{}`: {e}", dist.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".exe") && n.contains("-Setup-"))
        })
        .ok_or_else(|| CliError::new(EXIT_BUILD, "build produced no setup exe"))?;

    let cases: &[(&str, bool)] = if matrix {
        &[("per-user", false), ("per-machine", true)]
    } else {
        &[("per-user", false)]
    };

    let mut code = 0;
    for (label, all_users) in cases {
        match run_case(
            label,
            &setup,
            &project.manifest,
            &payload,
            *all_users,
            &temp,
        ) {
            Ok(()) => println!("PASS  xwi test {label}"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
                break;
            }
        }
    }

    if code == 0 {
        match reliability_tests(
            &setup,
            &project.manifest,
            &payload,
            ops_count,
            &temp,
        ) {
            Ok(()) => println!("PASS  xwi test reliability"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if code == 0 {
        match parity_lite_tests(manifest_path, &stub, &temp) {
            Ok(()) => println!("PASS  xwi test parity-lite"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if code == 0 {
        match license_tests(manifest_path, &stub, &temp) {
            Ok(()) => println!("PASS  xwi test license"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if code == 0 {
        match mac_modes_tests(manifest_path, &stub, &temp) {
            Ok(()) => println!("PASS  xwi test mac-modes"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if code == 0 {
        match update_feed_tests(manifest_path, &stub, &temp) {
            Ok(()) => println!("PASS  xwi test update-feed"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if code == 0 {
        match language_tests(&setup, &temp) {
            Ok(()) => println!("PASS  xwi test language"),
            Err(e) => {
                eprintln!("xwi: error: {}", e.message);
                code = e.code;
            }
        }
    }

    if keep {
        println!("Kept test workspace `{}`", temp.display());
    } else {
        let _ = std::fs::remove_dir_all(&temp);
    }
    Ok(code)
}
