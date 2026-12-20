//! `xwi studio` — launch the Tauri project studio.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run(project: Option<&Path>) -> Result<i32, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(mut dir) = exe.parent() {
            for _ in 0..6 {
                candidates.push(
                    dir.join("studio")
                        .join("src-tauri")
                        .join("target")
                        .join("release")
                        .join("xwi-studio-app.exe"),
                );
                candidates.push(
                    dir.join("studio")
                        .join("src-tauri")
                        .join("target")
                        .join("debug")
                        .join("xwi-studio-app.exe"),
                );
                if let Some(parent) = dir.parent() {
                    dir = parent;
                } else {
                    break;
                }
            }
        }
    }
    candidates.push(
        PathBuf::from("studio")
            .join("src-tauri")
            .join("target")
            .join("release")
            .join("xwi-studio-app.exe"),
    );

    let found = candidates
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "Studio not found; build it with `cd studio && npm run build`".to_string()
        })?;

    let mut cmd = Command::new(&found);
    if let Some(project) = project {
        cmd.env("XWI_STUDIO_PROJECT", project);
    }
    cmd.spawn()
        .map_err(|e| format!("launching `{}`: {e}", found.display()))?;
    println!("Launched `{}`", found.display());
    Ok(crate::EXIT_OK)
}
