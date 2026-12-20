//! Signing profiles and command execution for xWI artifacts.
//!
//! Profiles live outside the repo in `~/.config/xwi/sign.toml`
//! (`specs/build-and-sign.md`, `specs/cli.md`). Secrets are never stored in a
//! profile: a `command` template refers to `%CERT%` and `%PASS%`, which are
//! resolved from the environment or prompted for, and `%FILE%`, which is the
//! artifact being signed.
//!
//! Supported providers:
//!
//! - `command` — run a command template (`signtool`, a cloud-HSM tool, ...)
//! - `artifact-signing` — Azure Artifact Signing (formerly Trusted Signing)
//!   through `trusted-signing-cli`
//! - `none` — dry runs; succeeds without touching the file

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum SignError {
    #[error("cannot read signing config `{path}`: {message}")]
    ConfigRead { path: String, message: String },
    #[error("invalid signing config `{path}`: {message}")]
    ConfigParse { path: String, message: String },
    #[error("signing profile `{0}` is not defined in the signing config")]
    UnknownProfile(String),
    #[error("no signing profile selected (pass --profile or set [signing].profile)")]
    NoProfile,
    #[error("`{0}` does not exist or is not a file")]
    MissingFile(String),
    #[error("command template needs `{0}`, which is not set in the environment")]
    MissingVariable(&'static str),
    #[error("could not start signing command: {0}")]
    Spawn(String),
    #[error("{what} failed with exit code {code}")]
    CommandFailed { what: String, code: i32 },
    #[error("signing config `{path}` does not exist")]
    ConfigMissing { path: String },
}

pub type Result<T> = std::result::Result<T, SignError>;

/// `~/.config/xwi/sign.toml`, honouring `XWI_SIGN_CONFIG` for tests and CI.
pub fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("XWI_SIGN_CONFIG") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("xwi").join("sign.toml")
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SignConfig {
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "provider", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Profile {
    /// Run `command` after expanding `%CERT%`, `%PASS%`, `%FILE%`.
    Command { command: String },
    /// Azure Artifact Signing (formerly Trusted Signing) via
    /// `trusted-signing-cli`.
    ArtifactSigning {
        endpoint: String,
        account: String,
        profile: String,
    },
    /// CI dry run: do nothing and report success.
    None,
}

impl Profile {
    pub fn label(&self) -> &'static str {
        match self {
            Profile::Command { .. } => "command",
            Profile::ArtifactSigning { .. } => "artifact-signing",
            Profile::None => "none",
        }
    }

    pub fn is_noop(&self) -> bool {
        matches!(self, Profile::None)
    }
}

impl SignConfig {
    pub fn parse(text: &str, file: &str) -> Result<Self> {
        toml::from_str::<SignConfig>(text).map_err(|e| SignError::ConfigParse {
            path: file.to_string(),
            message: e.to_string(),
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let shown = path.display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SignError::ConfigMissing { path: shown });
            }
            Err(e) => {
                return Err(SignError::ConfigRead {
                    path: shown,
                    message: e.to_string(),
                });
            }
        };
        Self::parse(&text, &shown)
    }

    pub fn load_or_empty(path: &Path) -> Result<Self> {
        match Self::load(path) {
            Err(SignError::ConfigMissing { .. }) => Ok(Self {
                profiles: BTreeMap::new(),
            }),
            other => other,
        }
    }

    pub fn get(&self, name: &str) -> Result<&Profile> {
        self.profiles
            .get(name)
            .ok_or_else(|| SignError::UnknownProfile(name.to_string()))
    }
}

/// A configured signer, already resolved to a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signer {
    pub name: String,
    pub profile: Profile,
}

impl Signer {
    /// One-off override from `XWI_SIGN_COMMAND`, else the named profile from
    /// `config` (`XWI_SIGN_CONFIG` is honoured by the caller loading it).
    pub fn resolve(
        config: &SignConfig,
        profile_name: Option<&str>,
        override_command: Option<&str>,
    ) -> Result<Self> {
        if let Some(command) = override_command.filter(|c| !c.trim().is_empty()) {
            return Ok(Signer {
                name: "XWI_SIGN_COMMAND".to_string(),
                profile: Profile::Command {
                    command: command.to_string(),
                },
            });
        }
        let name = profile_name.ok_or(SignError::NoProfile)?;
        let profile = config.get(name)?.clone();
        Ok(Signer {
            name: name.to_string(),
            profile,
        })
    }
}

/// Values for secrets referenced by a command template.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignVars {
    pub cert: Option<String>,
    pub pass: Option<String>,
}

impl SignVars {
    /// Environment names: `XWI_SIGN_CERT`, `XWI_SIGN_PASS`.
    pub fn from_env() -> Self {
        let get = |key: &str| {
            std::env::var(key)
                .ok()
                .filter(|v| !v.is_empty() || key == "XWI_SIGN_PASS")
        };
        Self {
            cert: get("XWI_SIGN_CERT"),
            pass: std::env::var("XWI_SIGN_PASS").ok(),
        }
    }
}

/// Which secret variables a template references, in first-use order.
pub fn template_needs(template: &str) -> Vec<&'static str> {
    let mut needs = Vec::new();
    for var in ["CERT", "PASS"] {
        if template.contains(&format!("%{var}%")) && !needs.contains(&var) {
            needs.push(var);
        }
    }
    needs
}

/// Expand `%CERT%`, `%PASS%`, and `%FILE%` in a command template.
pub fn expand_template(template: &str, file: &Path, vars: &SignVars) -> Result<String> {
    let missing = |name: &'static str| SignError::MissingVariable(name);
    let mut out = String::with_capacity(template.len() + file.as_os_str().len());
    let mut rest = template;
    loop {
        // Find the next known token; percents that are not part of one are
        // ordinary text (so `100% %FILE%` and `%OTHER%` behave as written).
        let next = ["%CERT%", "%PASS%", "%FILE%"]
            .iter()
            .filter_map(|token| rest.find(token).map(|at| (at, *token)))
            .min_by_key(|(at, token)| (*at, token.len()));
        let Some((at, token)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..at]);
        match token {
            "%CERT%" => out.push_str(vars.cert.as_deref().ok_or_else(|| missing("CERT"))?),
            "%PASS%" => out.push_str(vars.pass.as_deref().ok_or_else(|| missing("PASS"))?),
            "%FILE%" => out.push_str(&file.to_string_lossy()),
            _ => unreachable!(),
        }
        rest = &rest[at + token.len()..];
    }
    Ok(out)
}

fn shell_command(line: &str) -> Command {
    if cfg!(windows) {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new("cmd");
        cmd.args(["/D", "/S", "/C"]);
        // Pass the command line verbatim; MSVC argument quoting would escape
        // the quotes inside the user's own command template.
        cmd.raw_arg(format!("\"{line}\""));
        cmd
    } else {
        let mut cmd = Command::new("sh");
        cmd.arg("-c").arg(line);
        cmd
    }
}

fn run_line(line: &str, what: &str) -> Result<()> {
    let status = shell_command(line)
        .status()
        .map_err(|e| SignError::Spawn(e.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(SignError::CommandFailed {
            what: what.to_string(),
            code: status.code().unwrap_or(-1),
        })
    }
}

fn quote_arg(value: &str) -> String {
    // Windows command-line quoting for one argument.
    let mut out = String::from('"');
    let mut backslashes = 0usize;
    for ch in value.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                backslashes = 0;
                out.push(ch);
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

/// The command line for an artifact-signing profile. Installed separately:
/// `dotnet tool install --global trusted-signing-cli`.
pub fn artifact_signing_command(
    endpoint: &str,
    account: &str,
    profile: &str,
    description: &str,
    file: &Path,
) -> String {
    format!(
        "trusted-signing-cli -e {} -a {} -c {} -d {} {}",
        quote_arg(endpoint),
        quote_arg(account),
        quote_arg(profile),
        quote_arg(description),
        quote_arg(&file.to_string_lossy())
    )
}

fn description_for(file: &Path) -> String {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "xWI artifact".to_string());
    format!("xWI: {name}")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignOutcome {
    /// False for the `none` provider.
    pub signed: bool,
    pub provider: &'static str,
}

/// Run the signer for `file`. Does not verify; call [`verify_signature`].
pub fn sign(signer: &Signer, file: &Path, vars: &SignVars) -> Result<SignOutcome> {
    if !file.is_file() {
        return Err(SignError::MissingFile(file.display().to_string()));
    }
    match &signer.profile {
        Profile::None => Ok(SignOutcome {
            signed: false,
            provider: "none",
        }),
        Profile::Command { command } => {
            let expanded = expand_template(command, file, vars)?;
            run_line(&expanded, "signing command")?;
            Ok(SignOutcome {
                signed: true,
                provider: "command",
            })
        }
        Profile::ArtifactSigning {
            endpoint,
            account,
            profile,
        } => {
            let line =
                artifact_signing_command(endpoint, account, profile, &description_for(file), file);
            run_line(&line, "artifact signing")?;
            Ok(SignOutcome {
                signed: true,
                provider: "artifact-signing",
            })
        }
    }
}

/// `signtool verify /pa /all <file>`. Set `XWI_SIGNTOOL` to point at a
/// non-default `signtool.exe`.
pub fn verify_signature(file: &Path) -> Result<()> {
    if !file.is_file() {
        return Err(SignError::MissingFile(file.display().to_string()));
    }
    let tool = std::env::var("XWI_SIGNTOOL")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "signtool".to_string());
    let status = Command::new(&tool)
        .args(["verify", "/pa", "/all"])
        .arg(file)
        .status()
        .map_err(|e| SignError::Spawn(format!("`{tool}`: {e}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(SignError::CommandFailed {
            what: "signature verification (signtool verify /pa /all)".to_string(),
            code: status.code().unwrap_or(-1),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
[profiles.acme]
provider = "command"
command = 'fake-sign /f "%CERT%" /p "%PASS%" "%FILE%"'

[profiles.acme-artifact]
provider = "artifact-signing"
endpoint = "https://eus.codesigning.azure.net/"
account = "acme-signing"
profile = "acme-release"

[profiles.dry]
provider = "none"
"#;

    #[test]
    fn parses_all_providers() {
        let cfg = SignConfig::parse(CONFIG, "sign.toml").unwrap();
        assert_eq!(cfg.profiles.len(), 3);
        assert_eq!(cfg.get("acme").unwrap().label(), "command");
        assert_eq!(
            cfg.get("acme-artifact").unwrap().label(),
            "artifact-signing"
        );
        assert!(cfg.get("dry").unwrap().is_noop());
        assert!(matches!(cfg.get("nope"), Err(SignError::UnknownProfile(_))));
    }

    #[test]
    fn rejects_unknown_keys_and_providers() {
        let bad = "[profiles.a]\nprovider = \"command\"\ncommand = \"x\"\nsecret = \"oops\"\n";
        let err = SignConfig::parse(bad, "sign.toml").unwrap_err().to_string();
        assert!(err.contains("sign.toml"), "{err}");
        assert!(err.contains("secret"), "{err}");
        let bad = "[profiles.a]\nprovider = \"magic\"\n";
        assert!(SignConfig::parse(bad, "sign.toml").is_err());
        let bad = "[profiles.a]\nprovider = \"artifact-signing\"\nendpoint = \"e\"\n";
        assert!(SignConfig::parse(bad, "sign.toml").is_err());
    }

    #[test]
    fn template_expansion_and_missing_vars() {
        let vars = SignVars {
            cert: Some("C:\\keys\\acme.pfx".into()),
            pass: Some("s3cret".into()),
        };
        let out = expand_template(
            r#"sign /f "%CERT%" /p "%PASS%" "%FILE%" %OTHER%"#,
            Path::new("C:\\out\\App.exe"),
            &vars,
        )
        .unwrap();
        assert_eq!(
            out,
            r#"sign /f "C:\keys\acme.pfx" /p "s3cret" "C:\out\App.exe" %OTHER%"#
        );
        assert_eq!(
            template_needs(r#""%CERT%" "%PASS%" "%FILE%""#),
            vec!["CERT", "PASS"]
        );
        assert_eq!(template_needs("signtool sign %FILE%"), Vec::<&str>::new());

        let err =
            expand_template("%CERT% %FILE%", Path::new("a.exe"), &SignVars::default()).unwrap_err();
        assert!(matches!(err, SignError::MissingVariable("CERT")), "{err}");
        let err =
            expand_template("%PASS% %FILE%", Path::new("a.exe"), &SignVars::default()).unwrap_err();
        assert!(matches!(err, SignError::MissingVariable("PASS")), "{err}");
        // A lone trailing percent is copied verbatim.
        assert_eq!(
            expand_template("100% %FILE%", Path::new("a.exe"), &SignVars::default()).unwrap(),
            "100% a.exe"
        );
    }

    #[test]
    fn resolve_prefers_override_then_profile() {
        let cfg = SignConfig::parse(CONFIG, "sign.toml").unwrap();
        let s = Signer::resolve(&cfg, Some("dry"), Some("echo hi")).unwrap();
        assert_eq!(s.name, "XWI_SIGN_COMMAND");
        assert_eq!(
            s.profile,
            Profile::Command {
                command: "echo hi".into()
            }
        );
        let s = Signer::resolve(&cfg, Some("dry"), Some("  ")).unwrap();
        assert_eq!(s.profile, Profile::None);
        assert!(matches!(
            Signer::resolve(&cfg, None, None),
            Err(SignError::NoProfile)
        ));
        assert!(matches!(
            Signer::resolve(&cfg, Some("missing"), None),
            Err(SignError::UnknownProfile(_))
        ));
    }

    #[test]
    fn load_reports_missing_and_bad_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sign.toml");
        assert!(matches!(
            SignConfig::load(&path),
            Err(SignError::ConfigMissing { .. })
        ));
        assert!(
            SignConfig::load_or_empty(&path)
                .unwrap()
                .profiles
                .is_empty()
        );
        std::fs::write(&path, "[profiles.a]\nprovider = \"nope\"\n").unwrap();
        let err = SignConfig::load(&path).unwrap_err().to_string();
        assert!(err.contains("sign.toml"), "{err}");
        std::fs::write(&path, CONFIG).unwrap();
        assert_eq!(SignConfig::load(&path).unwrap().profiles.len(), 3);
    }

    #[test]
    fn none_provider_requires_no_command_or_signature() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let signer = Signer {
            name: "dry".into(),
            profile: Profile::None,
        };
        let outcome = sign(&signer, &file, &SignVars::default()).unwrap();
        assert!(!outcome.signed);
        assert_eq!(outcome.provider, "none");

        let missing = Signer {
            name: "dry".into(),
            profile: Profile::None,
        };
        assert!(matches!(
            sign(&missing, &dir.path().join("nope.exe"), &SignVars::default()),
            Err(SignError::MissingFile(_))
        ));
    }

    #[test]
    fn artifact_signing_command_quotes_arguments() {
        let line = artifact_signing_command(
            "https://eus.codesigning.azure.net/",
            "acme-signing",
            "acme-release",
            "xWI: App.exe",
            Path::new(r"C:\out\App Setup.exe"),
        );
        assert_eq!(
            line,
            r#"trusted-signing-cli -e "https://eus.codesigning.azure.net/" -a "acme-signing" -c "acme-release" -d "xWI: App.exe" "C:\out\App Setup.exe""#
        );
        assert_eq!(quote_arg("a\"b"), r#""a\"b""#);
        assert_eq!(quote_arg(r"a\"), r#""a\\""#);
    }

    #[cfg(windows)]
    #[test]
    fn command_provider_runs_and_expands_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("my app.exe");
        std::fs::write(&file, b"MZ").unwrap();
        let marker = dir.path().join("ran.txt");
        let command = format!(
            "echo %CERT% %PASS% \"%FILE%\"> {}",
            quote_arg(&marker.to_string_lossy())
        );
        let signer = Signer {
            name: "test".into(),
            profile: Profile::Command { command },
        };
        let vars = SignVars {
            cert: Some("cert-path".into()),
            pass: Some("pw".into()),
        };
        let outcome = sign(&signer, &file, &vars).unwrap();
        assert!(outcome.signed);
        let text = std::fs::read_to_string(&marker).unwrap();
        assert!(text.contains("cert-path pw"), "{text}");
        assert!(text.contains("my app.exe"), "{text}");

        // A failing command surfaces its exit code.
        let failing = Signer {
            name: "bad".into(),
            profile: Profile::Command {
                command: "exit 7".into(),
            },
        };
        assert!(matches!(
            sign(&failing, &file, &vars),
            Err(SignError::CommandFailed { code: 7, .. })
        ));
    }
}
