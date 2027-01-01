//! `xwi` — the xWI setup maker command line (`specs/cli.md`).

mod build;
mod devcmd;
mod doctor;
mod newcmd;
mod studio;
mod testcmd;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use clap::{Args, Parser, Subcommand};
use xwi_format::manifest::{Manifest, parse_manifest};
use xwi_sign::{Profile, SignConfig, SignVars, Signer};

const EXIT_OK: i32 = 0;
const EXIT_USAGE: i32 = 1;
const EXIT_VALIDATION: i32 = 2;
const EXIT_BUILD: i32 = 3;
const EXIT_SIGN: i32 = 4;
const EXIT_VERIFY: i32 = 5;
const EXIT_STUB: i32 = 6;
const EXIT_TEST_ASSERT: i32 = 10;
const EXIT_TEST_ARTIFACTS: i32 = 11;

#[derive(Debug)]
struct CliError {
    code: i32,
    message: String,
}

impl CliError {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

type CliResult<T> = std::result::Result<T, CliError>;

#[derive(Debug, Parser)]
#[command(name = "xwi", version, about = "xWI setup maker")]
struct Cli {
    /// Manifest path (defaults to xwi.toml)
    #[arg(long, global = true, default_value = "xwi.toml")]
    manifest: PathBuf,
    /// Print detailed progress
    #[arg(long, global = true)]
    verbose: bool,
    /// Only print errors
    #[arg(long, global = true, conflicts_with = "verbose")]
    quiet: bool,
    /// Append diagnostics to a log file (also XWI_LOG)
    #[arg(long, global = true)]
    log: Option<PathBuf>,
    /// Disable colored output (output is plain text in v1)
    #[arg(long, global = true)]
    no_color: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a starter project (xwi.toml, theme, locale, CI workflow)
    New {
        /// Directory to create
        dir: PathBuf,
        /// Starter template
        #[arg(long, default_value = "app")]
        template: String,
        /// Detect a payload directory and pre-fill install.payload
        #[arg(long)]
        detect: bool,
    },
    /// Compile the plan and run the real stub against the payload
    Dev {
        #[arg(long)]
        stub: Option<PathBuf>,
        #[arg(long)]
        screen: Option<u16>,
        #[arg(long)]
        no_watch: bool,
    },
    /// Build the installer (unsigned with --no-sign)
    Build(BuildArgs),
    /// Build a fixture installer and exercise install + uninstall
    Test {
        #[arg(long)]
        sandbox: bool,
        #[arg(long)]
        keep: bool,
        #[arg(long)]
        matrix: bool,
    },
    /// Sign a file with a configured profile
    Sign {
        /// Artifact to sign
        file: PathBuf,
        /// Profile name from ~/.config/xwi/sign.toml (overrides [signing].profile)
        #[arg(long)]
        profile: Option<String>,
    },
    /// Verify a built setup exe (PE, resources, plan, archive blocks/slices;
    /// Authenticode signatures are checked separately with signtool)
    Verify {
        /// Setup exe to verify
        file: PathBuf,
    },
    /// Open the native Rust studio (full project editor)
    Studio {
        /// Project directory to open
        #[arg(value_name = "DIR")]
        project: Option<PathBuf>,
    },
    /// Resolve a theme and report its palette, contrast and layout tokens
    Theme {
        /// Theme file (defaults to the file named by xwi.toml)
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Print the JSON Schema for xwi.toml
    Schema {
        /// Write to a file instead of stdout
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Check the build and signing environment
    Doctor,
    /// Upload packages and update channels (not available in v1)
    Publish,
    /// Create an Ed25519 release signing key pair (not available in v1)
    Keygen,
}

#[derive(Debug, Args)]
struct BuildArgs {
    /// Stub executable to patch (defaults to stubs/stub-x64.exe or XWI_STUB)
    #[arg(long)]
    stub: Option<PathBuf>,
    /// Signing profile name
    #[arg(long)]
    sign: Option<String>,
    /// Do not sign (unsigned build)
    #[arg(long, conflicts_with = "sign")]
    no_sign: bool,
    /// Force single-exe mode (no slices); fails above the 2 GB budget
    #[arg(long, conflicts_with = "sliced")]
    single: bool,
    /// Force sliced mode (Setup.exe + Setup-N.bin)
    #[arg(long, conflicts_with = "single")]
    sliced: bool,
    /// Slice size such as 64M, 512M, 2G (default from manifest / 2G)
    #[arg(long)]
    slice_size: Option<String>,
    /// Output directory (default dist)
    #[arg(long)]
    out: Option<PathBuf>,
    /// zstd compression level (default 19 for builds)
    #[arg(long)]
    zstd_level: Option<i32>,
    /// Public HTTPS/HTTP download URL for this build; also writes update.json
    #[arg(long)]
    update_url: Option<String>,
    /// Path for the generated update manifest JSON (default <out>/update.json)
    #[arg(long, requires = "update_url")]
    update_manifest: Option<PathBuf>,
}

fn main() {
    let cli = Cli::parse();
    let code = match execute(&cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("xwi: error: {}", err.message);
            err.code
        }
    };
    if let Some(log) = cli.log.clone().or_else(|| {
        std::env::var_os("XWI_LOG")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }) {
        write_log(&log, &cli, code);
    }
    std::process::exit(code);
}

fn write_log(path: &Path, cli: &Cli, code: i32) {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let command = format!("{:?}", cli.command);
        // Keep only the variant name, not the arguments, to avoid secrets.
        let name = command.split([' ', '(', '{']).next().unwrap_or("command");
        let _ = writeln!(
            file,
            "xwi {} command={} exit={} manifest={}",
            env!("CARGO_PKG_VERSION"),
            name,
            code,
            cli.manifest.display()
        );
    }
}

fn execute(cli: &Cli) -> CliResult<i32> {
    match &cli.command {
        Command::New {
            dir,
            template,
            detect,
        } => {
            newcmd::run(dir, template, *detect).map_err(|e| CliError::new(EXIT_USAGE, e))?;
            Ok(EXIT_OK)
        }
        Command::Sign { file, profile } => sign_command(cli, file, profile.as_deref()),
        Command::Studio { project } => {
            studio::run(project.as_deref()).map_err(|e| CliError::new(EXIT_USAGE, e))
        }
        Command::Theme { file } => theme_command(&cli.manifest, file.as_deref()),
        Command::Schema { out } => schema_command(out.as_deref()),
        Command::Doctor => Ok(doctor::run()),
        Command::Dev {
            stub,
            screen,
            no_watch,
        } => devcmd::run(&cli.manifest, stub.as_deref(), *screen, *no_watch),
        Command::Build(args) => build::run(&cli.manifest, args),
        Command::Test {
            sandbox,
            keep,
            matrix,
        } => testcmd::run(&cli.manifest, *sandbox, *keep, *matrix),
        Command::Verify { file } => verify_command(file),
        Command::Publish => Err(CliError::new(
            EXIT_USAGE,
            "`xwi publish` is planned for a later release and is not available in v1",
        )),
        Command::Keygen => Err(CliError::new(
            EXIT_USAGE,
            "`xwi keygen` is planned for a later release and is not available in v1",
        )),
    }
}

fn theme_command(manifest: &Path, file: Option<&Path>) -> CliResult<i32> {
    use xwi_format::plan::Rgba;

    fn hex(c: Rgba) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", c.0[0], c.0[1], c.0[2], c.0[3])
    }
    fn linear(v: u8) -> f32 {
        let c = v as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn luminance(c: Rgba) -> f32 {
        0.2126 * linear(c.0[0]) + 0.7152 * linear(c.0[1]) + 0.0722 * linear(c.0[2])
    }
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        let (hi, lo) = (
            luminance(a).max(luminance(b)),
            luminance(a).min(luminance(b)),
        );
        (hi + 0.05) / (lo + 0.05)
    }

    // Effective window for drag style is decided at compile time; report the
    // same value the installer will actually use, not the raw theme default.
    let mut style = xwi_format::manifest::UiStyleName::Windows;
    let mut drag_window: Vec<u16> = Vec::new();
    let mut theme_window_explicit = false;
    let theme = match file {
        Some(path) => xwi_format::theme::load_theme(path),
        None => xwi_format::compile::load_project(manifest).map(|p| {
            style = p.manifest.ui.style;
            drag_window = p.manifest.ui.drag_window.clone();
            theme_window_explicit = p.theme_window_explicit;
            p.theme
        }),
    }
    .map_err(|e| CliError::new(EXIT_VALIDATION, e.to_string()))?;
    let mut effective_width = theme.layout.window_width;
    let mut effective_height = theme.layout.window_height;
    if style == xwi_format::manifest::UiStyleName::Drag {
        if drag_window.len() == 2 {
            effective_width = drag_window[0];
            effective_height = drag_window[1];
        } else if !theme_window_explicit && effective_width == 900 && effective_height == 560 {
            effective_width = 640;
            effective_height = 480;
        }
    }
    theme
        .validate()
        .map_err(|e| CliError::new(EXIT_VALIDATION, e.to_string()))?;

    for (label, color) in [
        ("bg", theme.colors.bg),
        ("surface", theme.colors.surface),
        ("surface_alt", theme.colors.surface_alt),
        ("text", theme.colors.text),
        ("muted", theme.colors.muted),
        ("accent", theme.colors.accent),
        ("border", theme.colors.border),
        ("success", theme.colors.success),
        ("danger", theme.colors.danger),
        ("on_accent", theme.colors.on_accent),
    ] {
        println!("{label:<12} {}", hex(color));
    }
    if !theme.colors.accent.is_system_accent() {
        println!(
            "text/surface contrast {:>5.2}:1 (AA needs 4.5:1)",
            contrast(theme.colors.text, theme.colors.surface)
        );
        println!(
            "muted/surface contrast {:>5.2}:1 (AA needs 4.5:1)",
            contrast(theme.colors.muted, theme.colors.surface)
        );
    }
    if let Some(light) = theme.light {
        println!("light palette  {}", hex(light.bg));
        println!(
            "light text/surface contrast {:>5.2}:1 (AA needs 4.5:1)",
            contrast(light.text, light.surface)
        );
    }
    if let Some(dark) = theme.dark {
        println!("dark palette   {}", hex(dark.bg));
        println!(
            "dark text/surface contrast {:>5.2}:1 (AA needs 4.5:1)",
            contrast(dark.text, dark.surface)
        );
    }
    println!(
        "type           title {:.0} / body {:.0} / caption {:.0} DIP",
        theme.type_sizes.title, theme.type_sizes.body, theme.type_sizes.caption
    );
    println!(
        "layout         {} window, {} progress, brand={} medallion={}",
        format!("{}x{}", effective_width, effective_height),
        if theme.layout.progress_style == 1 {
            "bar"
        } else {
            "ring"
        },
        theme.layout.show_brand,
        theme.layout.show_medallion
    );
    println!(
        "layout         density {}, align {}, scope={}, publisher={}",
        ["compact", "cozy", "relaxed"]
            .get(theme.layout.density as usize)
            .copied()
            .unwrap_or("?"),
        if theme.layout.button_align == 1 {
            "center"
        } else {
            "trailing"
        },
        theme.layout.show_scope,
        theme.layout.show_publisher
    );
    if !theme.design.is_default() {
        let d = &theme.design;
        println!(
            "design         composition={}, material={}, voice={}, min_install={}, min_stage={}",
            ["auto", "editorial", "floating-card", "band", "luna-rail", "aqua-sheet",
             "candy-shell"]
                .get(d.composition as usize).copied().unwrap_or("?"),
            ["auto", "flat", "mica", "paper", "frosted", "ink", "soft-card",
             "aqua", "luna", "candy", "chrome", "cyber", "sticker"]
                .get(d.material as usize).copied().unwrap_or("?"),
            ["system-ui", "editorial-serif", "mono", "condensed", "humanist"]
                .get(d.type_voice as usize).copied().unwrap_or("?"),
            d.min_install_ms.unwrap_or(xwi_format::plan::Design::DEFAULT_MIN_INSTALL_MS),
            d.min_stage_ms.unwrap_or(xwi_format::plan::Design::DEFAULT_MIN_STAGE_MS)
        );
    }
    if style == xwi_format::manifest::UiStyleName::Drag {
        let d = &theme.drag;
        println!(
            "drag           icon {}, arrow {}, title={}, motion {:.2}, magnet {:.2}/{:.2}, tilt {:.1} deg",
            if d.icon_size == 0 { "type.logo".into() } else { format!("{} DIP", d.icon_size) },
            ["curved", "straight", "flow", "none"]
                .get(d.arrow_style as usize)
                .copied()
                .unwrap_or("?"),
            d.show_title,
            d.motion_amount,
            d.magnet_radius,
            d.magnet_strength,
            d.tilt_degrees
        );
    }
    println!(
        "components     ring stroke {:.0} r{:.0}, button h{:.0}, borders card {:.0} control {:.0}",
        theme.components.ring_stroke,
        theme.components.ring_radius,
        theme.components.button_height,
        theme.components.card_border,
        theme.components.control_border
    );
    Ok(EXIT_OK)
}

fn verify_command(file: &Path) -> CliResult<i32> {
    if !file.is_file() {
        return Err(CliError::new(
            EXIT_VERIFY,
            format!("`{}` does not exist or is not a file", file.display()),
        ));
    }
    let report = xwi_format::verify::verify_setup_file(file)
        .map_err(|e| CliError::new(EXIT_VERIFY, e.to_string()))?;
    println!(
        "Verified `{}`: {} mode, {} file(s), {} slice(s), `{}` {}",
        file.display(),
        report.mode.as_str(),
        report.files_verified,
        report.slices_verified,
        report.plan.meta.name,
        report.plan.meta.version
    );
    for warning in &report.warnings {
        eprintln!("warning: {warning}");
    }
    Ok(EXIT_OK)
}

fn schema_command(out: Option<&Path>) -> CliResult<i32> {
    let schema = schemars::schema_for!(Manifest);
    let mut text = serde_json::to_string_pretty(&schema)
        .map_err(|e| CliError::new(EXIT_USAGE, format!("serializing schema: {e}")))?;
    text.push('\n');
    match out {
        Some(path) => {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(|e| {
                    CliError::new(EXIT_USAGE, format!("creating `{}`: {e}", parent.display()))
                })?;
            }
            std::fs::write(path, &text).map_err(|e| {
                CliError::new(EXIT_USAGE, format!("writing `{}`: {e}", path.display()))
            })?;
        }
        None => print!("{text}"),
    }
    Ok(EXIT_OK)
}

fn read_prompt(prompt: &str) -> Option<String> {
    eprint!("{prompt}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let stdin = std::io::stdin();
    let read = stdin.lock().read_line(&mut line).ok()?;
    if read == 0 {
        return None;
    }
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    Some(line)
}

pub(crate) struct SignSession {
    pub signer: Signer,
    pub vars: SignVars,
}

/// Resolve a signer and collect the secret variables its command template
/// needs, prompting on stdin for missing `XWI_SIGN_CERT` / `XWI_SIGN_PASS`.
///
/// With `allow_unconfigured` set, no profile and no `XWI_SIGN_COMMAND` returns
/// `Ok(None)` so `xwi build` can produce an unsigned installer by default.
pub(crate) fn prepare_signing(
    profile_name: Option<&str>,
    allow_unconfigured: bool,
) -> CliResult<Option<SignSession>> {
    let override_command = std::env::var("XWI_SIGN_COMMAND")
        .ok()
        .filter(|c| !c.trim().is_empty());
    if profile_name.is_none() && override_command.is_none() {
        if allow_unconfigured {
            return Ok(None);
        }
        return Err(CliError::new(
            EXIT_SIGN,
            "no signing profile configured (pass --profile, set [signing].profile, or set XWI_SIGN_COMMAND)",
        ));
    }
    let config = if override_command.is_some() {
        SignConfig {
            profiles: Default::default(),
        }
    } else {
        let path = xwi_sign::config_path();
        SignConfig::load_or_empty(&path).map_err(|e| CliError::new(EXIT_SIGN, e.to_string()))?
    };
    let signer = Signer::resolve(&config, profile_name, override_command.as_deref())
        .map_err(|e| CliError::new(EXIT_SIGN, e.to_string()))?;

    let mut vars = SignVars::from_env();
    if let Profile::Command { command } = &signer.profile {
        for var in xwi_sign::template_needs(command) {
            let missing = match var {
                "CERT" => vars.cert.is_none(),
                "PASS" => vars.pass.is_none(),
                _ => false,
            };
            if missing {
                let prompt = match var {
                    "CERT" => "Certificate path or token (XWI_SIGN_CERT): ",
                    "PASS" => "Certificate password (XWI_SIGN_PASS; visible while typing): ",
                    _ => "",
                };
                let value = read_prompt(prompt).ok_or_else(|| {
                    CliError::new(
                        EXIT_SIGN,
                        "stdin closed while reading a signing secret; set XWI_SIGN_CERT / XWI_SIGN_PASS",
                    )
                })?;
                match var {
                    "CERT" => vars.cert = Some(value),
                    "PASS" => vars.pass = Some(value),
                    _ => {}
                }
            }
        }
    }
    Ok(Some(SignSession { signer, vars }))
}

/// Run the signer on `file` and verify the result. Returns false when the
/// profile uses provider `none` (nothing was signed).
pub(crate) fn apply_signing(session: &SignSession, file: &Path) -> CliResult<bool> {
    let outcome = xwi_sign::sign(&session.signer, file, &session.vars)
        .map_err(|e| CliError::new(EXIT_SIGN, e.to_string()))?;
    if !outcome.signed {
        return Ok(false);
    }
    xwi_sign::verify_signature(file).map_err(|e| {
        CliError::new(
            EXIT_SIGN,
            format!(
                "signed with profile `{}` ({}) but verification failed: {e}",
                session.signer.name, outcome.provider
            ),
        )
    })?;
    Ok(true)
}

fn sign_command(cli: &Cli, file: &Path, profile_arg: Option<&str>) -> CliResult<i32> {
    if !file.is_file() {
        return Err(CliError::new(
            EXIT_SIGN,
            format!("`{}` does not exist or is not a file", file.display()),
        ));
    }
    // Profile precedence: --profile, then manifest [signing].profile, then
    // XWI_SIGN_COMMAND.
    let mut profile_name = profile_arg.map(str::to_string);
    if profile_name.is_none() && cli.manifest.is_file() {
        let text = std::fs::read_to_string(&cli.manifest).map_err(|e| {
            CliError::new(
                EXIT_VALIDATION,
                format!("{}: cannot read manifest: {e}", cli.manifest.display()),
            )
        })?;
        let manifest = parse_manifest(&text, &cli.manifest.display().to_string())
            .map_err(|e| CliError::new(EXIT_VALIDATION, e.to_string()))?;
        profile_name = manifest.signing.profile;
    }
    let session = prepare_signing(profile_name.as_deref(), false)?
        .expect("a required signing session is always returned");
    let signed = apply_signing(&session, file)?;
    if !signed {
        println!(
            "Profile `{}` uses provider `none`: no signature was applied to `{}`",
            session.signer.name,
            file.display()
        );
        return Ok(EXIT_OK);
    }
    println!(
        "Signed `{}` with profile `{}` ({}) and verified the signature",
        file.display(),
        session.signer.name,
        session.signer.profile.label()
    );
    Ok(EXIT_OK)
}

// Keep the exit code table close to the command dispatcher so the values do
// not drift from specs/cli.md.
#[allow(dead_code)]
const EXIT_STUB_CODE: i32 = EXIT_STUB;

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_build_flags() {
        let cli = Cli::try_parse_from([
            "xwi",
            "build",
            "--manifest",
            "proj/xwi.toml",
            "--sliced",
            "--slice-size",
            "512M",
            "--out",
            "dist",
            "--no-sign",
            "--zstd-level",
            "3",
        ])
        .unwrap();
        assert_eq!(cli.manifest, PathBuf::from("proj/xwi.toml"));
        match cli.command {
            Command::Build(args) => {
                assert!(args.sliced);
                assert!(!args.single);
                assert_eq!(args.slice_size.as_deref(), Some("512M"));
                assert_eq!(args.out, Some(PathBuf::from("dist")));
                assert!(args.no_sign);
                assert_eq!(args.zstd_level, Some(3));
            }
            other => panic!("unexpected command: {other:?}"),
        }
        assert!(Cli::try_parse_from(["xwi", "build", "--single", "--sliced"]).is_err());
        assert!(Cli::try_parse_from(["xwi", "build", "--sign", "a", "--no-sign"]).is_err());
    }

    #[test]
    fn schema_contains_manifest_definition_and_rejects_unknown_fields() {
        let schema = schemars::schema_for!(Manifest);
        let text = serde_json::to_string(&schema).unwrap();
        assert!(text.contains("additionalProperties"), "{text}");
        assert!(text.contains("manifest_version"), "{text}");
        assert!(text.contains("slice_size"), "{text}");
    }

    #[test]
    fn sign_uses_none_provider_via_cli_args() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("artifact.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let config = tmp.path().join("sign.toml");
        std::fs::write(&config, "[profiles.dry]\nprovider = \"none\"\n").unwrap();
        let cli = Cli::try_parse_from(["xwi", "sign", file.to_str().unwrap(), "--profile", "dry"])
            .unwrap();
        // Point the config lookup at the temp config without touching the
        // real user config. This test is single-threaded-safe because only
        // this test mutates XWI_SIGN_CONFIG.
        let previous = std::env::var_os("XWI_SIGN_CONFIG");
        // SAFETY: tests in this crate are the only users of this variable.
        unsafe {
            std::env::set_var("XWI_SIGN_CONFIG", &config);
        }
        let result = sign_command(&cli, &file, Some("dry"));
        match previous {
            Some(v) => unsafe { std::env::set_var("XWI_SIGN_CONFIG", v) },
            None => unsafe { std::env::remove_var("XWI_SIGN_CONFIG") },
        }
        assert_eq!(result.unwrap(), EXIT_OK);
    }
}
