//! `xwi build` — compile, patch, archive, sign (`specs/build-and-sign.md`).
//!
//! Order is fixed:
//! 1. patch + sign the separate uninstaller (`unins000.exe`)
//! 2. compress payload + uninstaller into the archive
//! 3. compile the plan (with the slice table when sliced)
//! 4. patch the setup stub resources, append the overlay (single mode)
//! 5. verify the unsigned artifact
//! 6. sign the setup exe last, verify the signature, write `.sha256`

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use xwi_format::archive::{RELEASE_ZSTD_LEVEL, SINGLE_MODE_LIMIT, build_single, build_sliced};
use xwi_format::compile::{Compiled, compile, load_project, scan_payload};
use xwi_format::error::FormatError;
use xwi_format::manifest::{
    ArchiveModeName, MAX_SLICE_SIZE, MIN_SLICE_SIZE, default_output_name, parse_slice_size,
};
use xwi_format::pe::{
    self, ResourceSet, VersionInfo, apply_icon, apply_manifest, apply_version_info, clear_plan,
    read_pe_resources, set_mode, set_plan,
};
use xwi_format::verify::{PayloadMode, verify_setup_bytes, verify_setup_file};

use crate::{
    BuildArgs, CliError, CliResult, EXIT_BUILD, EXIT_STUB, EXIT_USAGE, EXIT_VALIDATION, SignSession,
};

const MACHINE_AMD64: u16 = 0x8664;
const MACHINE_ARM64: u16 = 0xAA64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Single,
    Sliced,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Mode::Single => "single",
            Mode::Sliced => "sliced",
        }
    }
}

fn build_err(message: impl Into<String>) -> CliError {
    CliError::new(EXIT_BUILD, message)
}

fn io_err(what: &str, path: &Path, e: std::io::Error) -> CliError {
    build_err(format!("{what} `{}`: {e}", path.display()))
}

fn map_format(e: FormatError) -> CliError {
    match &e {
        FormatError::Manifest(_) => CliError::new(EXIT_VALIDATION, e.to_string()),
        _ => CliError::new(EXIT_BUILD, e.to_string()),
    }
}

fn stub_path(args: &BuildArgs) -> PathBuf {
    if let Some(path) = &args.stub {
        return path.clone();
    }
    if let Some(env) = std::env::var_os("XWI_STUB") {
        if !env.is_empty() {
            return PathBuf::from(env);
        }
    }
    crate::doctor::stubs_dir().join("stub-x64.exe")
}

fn pe_machine_bytes(bytes: &[u8]) -> Option<u16> {
    if bytes.len() < 0x40 || &bytes[0..2] != b"MZ" {
        return None;
    }
    let pe_off = u32::from_le_bytes(bytes[0x3C..0x40].try_into().ok()?) as usize;
    if pe_off.checked_add(6)? > bytes.len() || &bytes[pe_off..pe_off + 4] != b"PE\0\0" {
        return None;
    }
    Some(u16::from_le_bytes([bytes[pe_off + 4], bytes[pe_off + 5]]))
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn is_slice_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("Setup-") else {
        return false;
    };
    let Some(number) = rest.strip_suffix(".bin") else {
        return false;
    };
    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
}

struct AppInfo {
    setup_file_name: String,
    icon: Option<Vec<u8>>,
}

fn version_info<'a>(
    manifest: &'a xwi_format::manifest::Manifest,
    output_name: &'a str,
    file_description: &'a str,
    original_filename: &'a str,
) -> VersionInfo<'a> {
    VersionInfo {
        product_name: &manifest.app.name,
        version: &manifest.app.version,
        publisher: &manifest.app.publisher,
        file_description,
        internal_name: output_name,
        original_filename,
    }
}

fn apply_common_resources(
    resources: &mut ResourceSet,
    manifest: &xwi_format::manifest::Manifest,
    icon: Option<&[u8]>,
    file_description: &str,
    original_filename: &str,
) -> CliResult<()> {
    if let Some(ico) = icon {
        apply_icon(resources, ico, manifest.install.icon_resource_id).map_err(map_format)?;
    }
    let output_name = manifest
        .install
        .output_name
        .clone()
        .unwrap_or_else(|| default_output_name(&manifest.app.name));
    let info = version_info(manifest, &output_name, file_description, original_filename);
    apply_version_info(resources, &info).map_err(map_format)?;
    apply_manifest(resources);
    Ok(())
}

fn prepare_uninstaller(
    stub: &[u8],
    manifest: &xwi_format::manifest::Manifest,
    icon: Option<&[u8]>,
    content_session: Option<&SignSession>,
    out_dir: &Path,
) -> CliResult<Vec<u8>> {
    let mut resources = read_pe_resources(stub).map_err(map_format)?;
    set_mode(&mut resources, true);
    clear_plan(&mut resources);
    let description = format!("{} Uninstaller", manifest.app.name);
    apply_common_resources(&mut resources, manifest, icon, &description, "unins000.exe")?;
    let mut unsigned = pe::patch_pe_resources(stub, &resources).map_err(map_format)?;
    pe::recompute_pe_checksum(&mut unsigned).map_err(map_format)?;

    let needs_signing = content_session.is_some_and(|s| !s.signer.profile.is_noop());
    if !needs_signing {
        return Ok(unsigned);
    }
    let session = content_session.expect("checked above");
    let temp = out_dir.join(format!(".xwi-{}-unins000.exe", std::process::id()));
    std::fs::write(&temp, &unsigned).map_err(|e| io_err("writing", &temp, e))?;
    let signed = crate::apply_signing(session, &temp);
    let bytes = std::fs::read(&temp).map_err(|e| io_err("reading", &temp, e));
    let _ = std::fs::remove_file(&temp);
    let _ = signed?;
    let bytes = bytes?;
    println!(
        "Signed `unins000.exe` with profile `{}` ({})",
        session.signer.name,
        session.signer.profile.label()
    );
    Ok(bytes)
}

fn setup_plan_patched(
    stub: &[u8],
    manifest: &xwi_format::manifest::Manifest,
    icon: Option<&[u8]>,
    plan_bytes: &[u8],
    original_filename: &str,
) -> CliResult<Vec<u8>> {
    let mut resources = read_pe_resources(stub).map_err(map_format)?;
    set_mode(&mut resources, false);
    set_plan(&mut resources, plan_bytes);
    let description = format!("{} Setup", manifest.app.name);
    apply_common_resources(
        &mut resources,
        manifest,
        icon,
        &description,
        original_filename,
    )?;
    pe::patch_pe_resources(stub, &resources).map_err(map_format)
}

fn sign_output(session: Option<&SignSession>, path: &Path) -> CliResult<bool> {
    let Some(session) = session else {
        return Ok(false);
    };
    if session.signer.profile.is_noop() {
        return Ok(false);
    }
    let signed = crate::apply_signing(session, path)?;
    if signed {
        println!(
            "Signed `{}` with profile `{}` ({})",
            path.display(),
            session.signer.name,
            session.signer.profile.label()
        );
    }
    Ok(signed)
}

fn write_sha256_file(
    out_dir: &Path,
    setup_file_name: &str,
    setup_bytes: &[u8],
) -> CliResult<PathBuf> {
    let digest = Sha256::digest(setup_bytes);
    let base = setup_file_name
        .strip_suffix(".exe")
        .unwrap_or(setup_file_name);
    let path = out_dir.join(format!("{base}.sha256"));
    let text = format!("{}  {}\n", hex(&digest), setup_file_name);
    std::fs::write(&path, text).map_err(|e| io_err("writing", &path, e))?;
    Ok(path)
}

/// Writes a small update-manifest JSON when `--update-url` is set, so the
/// `app.update_manifest` URL shipped in the plan can point at a real feed.
fn write_update_manifest(
    args: &BuildArgs,
    setup_path: &Path,
    setup_bytes: &[u8],
    project: &xwi_format::compile::LoadedProject,
) -> CliResult<Option<PathBuf>> {
    let Some(url) = &args.update_url else {
        return Ok(None);
    };
    let valid = (url.starts_with("https://") || url.starts_with("http://"))
        && url[url.find("://").unwrap() + 3..]
            .split('/')
            .next()
            .is_some_and(|h| !h.is_empty() && !h.bytes().any(|b| b.is_ascii_whitespace()));
    if !valid {
        return Err(build_err("--update-url must be an http:// or https:// URL"));
    }
    let path = args
        .update_manifest
        .clone()
        .unwrap_or_else(|| setup_path.with_file_name("update.json"));
    let json = serde_json::json!({
        "schema": "xwi-update-v1",
        "app_id": project.manifest.app.id,
        "name": project.manifest.app.name,
        "version": project.manifest.app.version,
        "url": url,
        "file_name": setup_path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
        "sha256": hex(&Sha256::digest(setup_bytes)),
        "size": setup_bytes.len(),
        "min_windows_build": project.manifest.preflight.min_windows_build.unwrap_or(0),
        "help_url": project.manifest.app.help_url,
    });
    std::fs::write(&path, serde_json::to_string_pretty(&json).unwrap() + "\n")
        .map_err(|e| io_err("writing update manifest", &path, e))?;
    Ok(Some(path))
}

pub fn run(manifest_path: &Path, args: &BuildArgs) -> CliResult<i32> {
    if !manifest_path.is_file() {
        return Err(CliError::new(
            EXIT_VALIDATION,
            format!("manifest `{}` does not exist", manifest_path.display()),
        ));
    }
    let project = load_project(manifest_path).map_err(map_format)?;
    let manifest = &project.manifest;

    // Compression level: explicit flag, else release level 19.
    let level = args.zstd_level.unwrap_or(RELEASE_ZSTD_LEVEL);
    if !(1..=22).contains(&level) {
        return Err(CliError::new(
            EXIT_USAGE,
            format!("--zstd-level must be between 1 and 22 (got {level})"),
        ));
    }
    // Slice size: CLI overrides manifest.
    let slice_text = args
        .slice_size
        .clone()
        .unwrap_or_else(|| manifest.archive.slice_size.clone());
    let Some(slice_size) = parse_slice_size(&slice_text) else {
        return Err(CliError::new(
            EXIT_USAGE,
            format!("invalid slice size `{slice_text}` (examples: 64M, 512M, 2G)"),
        ));
    };
    if !(MIN_SLICE_SIZE..=MAX_SLICE_SIZE).contains(&slice_size) {
        return Err(CliError::new(
            EXIT_USAGE,
            format!(
                "slice size {slice_size} is outside {}..={}",
                MIN_SLICE_SIZE, MAX_SLICE_SIZE
            ),
        ));
    }

    // Requested archive mode.
    let forced_mode = match (args.single, args.sliced) {
        (true, _) => Some(Mode::Single),
        (_, true) => Some(Mode::Sliced),
        _ => match project.archive_mode() {
            ArchiveModeName::Single => Some(Mode::Single),
            ArchiveModeName::Sliced => Some(Mode::Sliced),
            ArchiveModeName::Auto => None,
        },
    };

    // Stub.
    let stub_path = stub_path(args);
    let stub_meta = std::fs::metadata(&stub_path).map_err(|e| {
        CliError::new(
            EXIT_STUB,
            format!(
                "stub `{}` is missing or unreadable: {e} (pass --stub, set XWI_STUB, or build engine stubs into stubs/)",
                stub_path.display()
            ),
        )
    })?;
    if !stub_meta.is_file() {
        return Err(CliError::new(
            EXIT_STUB,
            format!("stub `{}` is not a file", stub_path.display()),
        ));
    }
    let stub = std::fs::read(&stub_path).map_err(|e| {
        CliError::new(
            EXIT_STUB,
            format!("cannot read stub `{}`: {e}", stub_path.display()),
        )
    })?;
    match pe_machine_bytes(&stub) {
        Some(MACHINE_AMD64) | Some(MACHINE_ARM64) => {}
        Some(other) => {
            return Err(CliError::new(
                EXIT_STUB,
                format!(
                    "stub `{}` has unsupported machine {other:#x} (expected x64 or arm64)",
                    stub_path.display()
                ),
            ));
        }
        None => {
            return Err(CliError::new(
                EXIT_STUB,
                format!(
                    "stub `{}` is not a valid PE executable",
                    stub_path.display()
                ),
            ));
        }
    }

    // Output info.
    let output_name = manifest
        .install
        .output_name
        .clone()
        .unwrap_or_else(|| default_output_name(&manifest.app.name));
    let setup_file_name = format!("{output_name}-Setup-{}.exe", manifest.app.version);
    let out_dir = args.out.clone().unwrap_or_else(|| PathBuf::from("dist"));
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| io_err("creating output directory", &out_dir, e))?;
    let icon = match project.icon_path() {
        Some(path) => Some(std::fs::read(&path).map_err(|e| io_err("reading icon", &path, e))?),
        None => None,
    };
    let app = AppInfo {
        setup_file_name,
        icon,
    };

    // Signing session: --no-sign wins; otherwise --sign, manifest profile, or
    // XWI_SIGN_COMMAND; none configured = unsigned build.
    let signing = if args.no_sign {
        None
    } else {
        let profile = args
            .sign
            .clone()
            .or_else(|| manifest.signing.profile.clone());
        crate::prepare_signing(profile.as_deref(), true)?
    };
    if let Some(session) = &signing {
        if session.signer.profile.is_noop() {
            println!(
                "Profile `{}` uses provider `none`: building unsigned",
                session.signer.name
            );
        }
    }

    // Scan payload. Include the synthetic uninstaller entry.
    let payload = scan_payload(&project.payload_dir()).map_err(map_format)?;
    let compiled_base = compile(&project, &payload, true, Vec::new()).map_err(map_format)?;

    // Uninstaller: patched + signed before it goes into the archive.
    let uninstaller = prepare_uninstaller(
        &stub,
        manifest,
        app.icon.as_deref(),
        signing.as_ref(),
        &out_dir,
    )?;

    // Decide single vs sliced for auto mode using uncompressed size plus the
    // stub as a safe estimate; single mode also re-checks the final exe size.
    let payload_bytes: u64 = payload.files.iter().map(|f| f.size).sum();
    let estimated = payload_bytes
        .saturating_add(stub.len() as u64)
        .saturating_add(uninstaller.len() as u64)
        .saturating_add(1024 * 1024);
    let mut mode = match forced_mode {
        Some(Mode::Single) => Mode::Single,
        Some(Mode::Sliced) => Mode::Sliced,
        None => {
            if estimated > SINGLE_MODE_LIMIT {
                Mode::Sliced
            } else {
                Mode::Single
            }
        }
    };

    let single_attempt = if mode == Mode::Single {
        Some(build_single_setup(
            &stub,
            manifest,
            app.icon.as_deref(),
            &compiled_base,
            &app.setup_file_name,
            &uninstaller,
            level,
        )?)
    } else {
        None
    };

    if let Some((bytes, blocks_offset)) = single_attempt {
        if bytes.len() as u64 > SINGLE_MODE_LIMIT {
            if forced_mode == Some(Mode::Single) {
                return Err(build_err(format!(
                    "single-exe output is {} bytes, above the {} byte (2 GiB) limit; rebuild with --sliced",
                    bytes.len(),
                    SINGLE_MODE_LIMIT
                )));
            }
            mode = Mode::Sliced;
        } else {
            // Single mode: write, verify, sign last, hash.
            let setup_path = out_dir.join(&app.setup_file_name);
            std::fs::write(&setup_path, &bytes).map_err(|e| io_err("writing", &setup_path, e))?;
            let report = verify_setup_bytes(&bytes, &setup_path).map_err(|e| {
                let _ = std::fs::remove_file(&setup_path);
                build_err(format!("internal verification failed: {e}"))
            })?;
            debug_assert_eq!(report.mode, PayloadMode::Single);
            sign_output(signing.as_ref(), &setup_path)?;
            let final_bytes =
                std::fs::read(&setup_path).map_err(|e| io_err("reading", &setup_path, e))?;
            let sha_path = write_sha256_file(&out_dir, &app.setup_file_name, &final_bytes)?;
            println!(
                "Built `{}` ({}, {} files, {} bytes, stub {}, blocks at {})",
                setup_path.display(),
                mode.as_str(),
                compiled_base.files.len(),
                final_bytes.len(),
                stub_path.display(),
                blocks_offset
            );
            println!("Wrote `{}`", sha_path.display());
            if let Some(upd) = write_update_manifest(args, &setup_path, &final_bytes, &project)? {
                println!("Wrote `{}`", upd.display());
            }
            return Ok(0);
        }
    }

    // Sliced mode.
    debug_assert_eq!(mode, Mode::Sliced);
    let sliced = build_sliced(&compiled_base.files, Some(&uninstaller), level, slice_size)
        .map_err(map_format)?;
    let slice_infos: Vec<_> = sliced.slices.iter().map(|s| s.info.clone()).collect();
    let compiled = compile(&project, &payload, true, slice_infos).map_err(map_format)?;
    debug_assert_eq!(compiled.files.len(), compiled_base.files.len());
    let plan_blob = compiled.plan.encode();
    let mut setup_bytes = setup_plan_patched(
        &stub,
        manifest,
        app.icon.as_deref(),
        &plan_blob,
        &app.setup_file_name,
    )?;
    pe::recompute_pe_checksum(&mut setup_bytes).map_err(map_format)?;

    // Remove stale slices from earlier builds so dist only holds this build's
    // files. Only names matching `Setup-<digits>.bin` are touched.
    let new_names: Vec<&str> = sliced.slices.iter().map(|s| s.info.name.as_str()).collect();
    if let Ok(entries) = std::fs::read_dir(&out_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if is_slice_name(name) && !new_names.contains(&name) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    for slice in &sliced.slices {
        let path = out_dir.join(&slice.info.name);
        std::fs::write(&path, &slice.bytes).map_err(|e| io_err("writing", &path, e))?;
    }
    let setup_path = out_dir.join(&app.setup_file_name);
    std::fs::write(&setup_path, &setup_bytes).map_err(|e| io_err("writing", &setup_path, e))?;
    verify_setup_file(&setup_path)
        .map_err(|e| build_err(format!("internal verification failed: {e}")))?;
    sign_output(signing.as_ref(), &setup_path)?;
    let final_bytes = std::fs::read(&setup_path).map_err(|e| io_err("reading", &setup_path, e))?;
    let sha_path = write_sha256_file(&out_dir, &app.setup_file_name, &final_bytes)?;
    println!(
        "Built `{}` ({}, {} files, {} bytes, {} slices, stub {})",
        setup_path.display(),
        mode.as_str(),
        compiled.files.len(),
        final_bytes.len(),
        sliced.slices.len(),
        stub_path.display()
    );
    println!("Wrote `{}`", sha_path.display());
    if let Some(upd) = write_update_manifest(args, &setup_path, &final_bytes, &project)? {
        println!("Wrote `{}`", upd.display());
    }
    Ok(0)
}

fn build_single_setup(
    stub: &[u8],
    manifest: &xwi_format::manifest::Manifest,
    icon: Option<&[u8]>,
    compiled: &Compiled,
    setup_file_name: &str,
    uninstaller: &[u8],
    level: i32,
) -> CliResult<(Vec<u8>, u64)> {
    let plan_blob = compiled.plan.encode();
    let patched = setup_plan_patched(stub, manifest, icon, &plan_blob, setup_file_name)?;
    let blocks_offset = patched.len() as u64;
    let archive = build_single(&compiled.files, Some(uninstaller), level, blocks_offset)
        .map_err(map_format)?;
    let mut bytes = patched;
    bytes.extend_from_slice(&archive.blocks);
    bytes.extend_from_slice(&archive.index);
    bytes.extend_from_slice(&archive.footer);
    pe::recompute_pe_checksum(&mut bytes).map_err(map_format)?;
    Ok((bytes, blocks_offset))
}
