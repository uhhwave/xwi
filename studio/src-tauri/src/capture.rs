//! Real-runtime preview: stage the *in-memory* project (so unsaved edits are
//! reflected), compile it with `xwi-format`, ask the actual stub to render one
//! offscreen frame with `--snapshot <file.bmp>` (no window is ever created or
//! shown), crop the 34-DIP caption and return the page as a PNG (base64). No
//! PowerShell, capture helper or window automation is involved; the only
//! child process is the stub itself.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::ProjectData;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CAPTION_DIP: f64 = 34.0;

struct Frame {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

/// Decodes the uncompressed 24/32-bpp BMP written by the runtime's
/// `--snapshot` mode into top-down RGB rows.
fn decode_bmp(data: &[u8]) -> Result<Frame, String> {
    if data.len() < 54 || &data[0..2] != b"BM" {
        return Err("snapshot is not a BMP file".into());
    }
    let u16_at = |off: usize| u16::from_le_bytes([data[off], data[off + 1]]);
    let u32_at =
        |off: usize| u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
    let i32_at = |off: usize| i32::from_le_bytes(data[off..off + 4].try_into().unwrap());
    let offset = u32_at(10) as usize;
    let header = u32_at(14) as usize;
    if header < 40 || offset < 14 + header || offset > data.len() {
        return Err("snapshot BMP has an unsupported header".into());
    }
    let width = i32_at(18);
    let raw_height = i32_at(22);
    let planes = u16_at(26);
    let bpp = u16_at(28);
    let compression = u32_at(30);
    if width <= 0 || raw_height == 0 || planes != 1 || compression != 0 {
        return Err("snapshot BMP has an unsupported format".into());
    }
    if bpp != 24 && bpp != 32 {
        return Err(format!("snapshot BMP has unsupported {bpp}-bpp pixels"));
    }
    let bottom_up = raw_height > 0;
    let height = raw_height.unsigned_abs();
    let stride = ((width as u64 * bpp as u64 + 31) / 32 * 4) as usize;
    let needed = offset
        .checked_add(
            stride
                .checked_mul(height as usize)
                .ok_or("snapshot BMP is too large")?,
        )
        .ok_or("snapshot BMP is too large")?;
    if needed > data.len() {
        return Err("snapshot BMP is truncated".into());
    }

    let bytes_per_pixel = (bpp / 8) as usize;
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height as usize {
        let row = if bottom_up {
            height as usize - 1 - y
        } else {
            y
        };
        let start = offset + row * stride;
        for x in 0..width as usize {
            let p = start + x * bytes_per_pixel;
            rgb.push(data[p + 2]);
            rgb.push(data[p + 1]);
            rgb.push(data[p]);
        }
    }
    Ok(Frame {
        width: width as u32,
        height,
        rgb,
    })
}

/// Removes the runtime's self-drawn 34-DIP caption so the Studio shows the
/// page. The offscreen snapshot is rendered at 96 DPI (1 DIP = 1 px), but
/// derive the scale from the theme width so a future DPI change still crops
/// correctly.
fn crop_caption(frame: Frame, theme_width: u16) -> Frame {
    if theme_width == 0 {
        return frame;
    }
    let scale = frame.width as f64 / theme_width as f64;
    let mut caption = (CAPTION_DIP * scale).round() as u32;
    if caption >= frame.height {
        caption = 0;
    }
    if caption == 0 {
        return frame;
    }
    let out_h = frame.height - caption;
    let row_bytes = frame.width as usize * 3;
    let rgb = frame.rgb[caption as usize * row_bytes..].to_vec();
    Frame {
        width: frame.width,
        height: out_h,
        rgb,
    }
}

/// Rejects an all-flat frame (e.g. a blank surface) by sampling a 6x6 grid
/// and requiring at least two distinct pixels.
fn has_content(frame: &Frame) -> bool {
    let mut seen: Vec<[u8; 3]> = Vec::with_capacity(36);
    for i in 1..=6u32 {
        for j in 1..=6u32 {
            let x = (frame.width as u64 * i as u64 / 7).min(frame.width as u64 - 1) as usize;
            let y = (frame.height as u64 * j as u64 / 7).min(frame.height as u64 - 1) as usize;
            let off = (y * frame.width as usize + x) * 3;
            let pixel = [frame.rgb[off], frame.rgb[off + 1], frame.rgb[off + 2]];
            if !seen.contains(&pixel) {
                seen.push(pixel);
                if seen.len() >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

fn encode_png(frame: &Frame) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, frame.width, frame.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&frame.rgb).ok()?;
    }
    Some(out)
}

// ---- Stub discovery / process handling -------------------------------------

fn find_up(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?;
    for _ in 0..8 {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
        dir = dir.parent()?;
    }
    let cwd = std::env::current_dir().ok()?;
    let candidate = cwd.join(name);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

fn stub_path() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("XWI_STUB") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    find_up("stubs/stub-x64.exe")
}

/// Kills and reaps a child even if capture returns early.
struct ChildGuard(Option<Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn tail(log: &str) -> String {
    log.lines()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

fn run_snapshot(
    stub: &std::path::Path,
    plan: &std::path::Path,
    root: &std::path::Path,
    screen: u16,
    dpi: Option<u32>,
    bmp: &std::path::Path,
    log: &std::path::Path,
) -> Result<Frame, String> {
    let mut command = Command::new(stub);
    command
        .arg("--plan")
        .arg(plan)
        .arg("--root")
        .arg(root)
        .arg("--screen")
        .arg(screen.to_string());
    if let Some(dpi) = dpi.filter(|d| *d > 0) {
        command.arg("--snapshot-dpi").arg(dpi.to_string());
    }
    command
        .arg("--snapshot")
        .arg(bmp)
        .env("XWI_RT_LOG", log)
        .creation_flags(CREATE_NO_WINDOW);
    let child = command
        .spawn()
        .map_err(|e| format!("starting stub: {e}"))?;
    let mut stub_guard = ChildGuard(Some(child));

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut stub_status = None;
    loop {
        if let Some(guard) = stub_guard.0.as_mut() {
            if let Ok(Some(status)) = guard.try_wait() {
                stub_status = Some(status);
                stub_guard.0 = None;
                break;
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    drop(stub_guard);

    let log_text = fs::read_to_string(log).unwrap_or_default();
    let detail = tail(&log_text);
    let fail = |status: String| {
        if detail.is_empty() {
            format!("preview {status}")
        } else {
            format!("preview {status}: {detail}")
        }
    };

    let Some(status) = stub_status else {
        return Err(fail("snapshot timed out".into()));
    };
    if !status.success() {
        return Err(fail(format!("stub exited early ({status})")));
    }
    let bytes = fs::read(bmp).map_err(|_| fail("snapshot file was not written".into()))?;
    let full = decode_bmp(&bytes).map_err(|e| fail(e))?;
    if !has_content(&full) {
        return Err(fail("snapshot frame is blank".into()));
    }
    Ok(full)
}

struct Captured {
    frames: Vec<Frame>,
    theme_width: u16,
}

fn capture_frames(
    data: &ProjectData,
    screens: &[u16],
    dpi: Option<u32>,
) -> Result<Captured, String> {
    if screens.is_empty() {
        return Err("no screens requested".into());
    }
    // Fail with the same validation messages Save shows, before spawning a
    // runtime process for an invalid plan.
    crate::validate_in_memory(data)?;

    let temp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let staged = temp.path().join("project");
    fs::create_dir_all(&staged).map_err(|e| e.to_string())?;
    for (path, text) in crate::project_files_for_staging(data, &staged)? {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&path, text).map_err(|e| e.to_string())?;
    }
    // Preview stages TOML only; copy branding images so relative theme asset
    // paths resolve exactly as they do in the real project.
    for (src, dst) in crate::theme_asset_copies(data, &staged)? {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&src, &dst)
            .map_err(|e| format!("copying branding asset {}: {e}", src.display()))?;
    }
    for (src, dst) in crate::license_asset_copies(data, &staged)? {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&src, &dst)
            .map_err(|e| format!("copying license file {}: {e}", src.display()))?;
    }

    let manifest = staged.join("xwi.toml");
    let loaded = xwi_format::compile::load_project(&manifest).map_err(|e| e.to_string())?;
    let payload =
        xwi_format::compile::scan_payload(&loaded.payload_dir()).map_err(|e| e.to_string())?;
    let compiled = xwi_format::compile::compile(&loaded, &payload, false, Vec::new())
        .map_err(|e| e.to_string())?;

    let plan = temp.path().join("plan.bin");
    fs::write(&plan, compiled.plan.encode()).map_err(|e| e.to_string())?;
    let root = temp.path().join("root");
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    let stub = stub_path()
        .ok_or("stub-x64.exe not found (build it with scripts/build-stub.ps1 or set XWI_STUB)")?;

    // Use the COMPILED theme width: drag style shrinks the preset default to
    // 640x480 (or [ui] drag_window), so cropping from `loaded.theme` would
    // leave caption residue or clip content.
    let theme_width = compiled.plan.theme.layout.window_width;
    // An empty list means "every scene in the compiled plan", which keeps
    // the QA contact sheet in sync with pkg/drag/license scene order.
    let screens: Vec<u16> = if screens.is_empty() {
        compiled.plan.scenes.iter().map(|s| s.id).collect()
    } else {
        screens.to_vec()
    };
    let mut frames = Vec::with_capacity(screens.len());
    for (index, &screen) in screens.iter().enumerate() {
        let log = temp.path().join(format!("rt-{index}.log"));
        let bmp = temp.path().join(format!("snapshot-{index}.bmp"));
        let full = run_snapshot(&stub, &plan, &root, screen, dpi, &bmp, &log)?;
        frames.push(crop_caption(full, theme_width));
    }
    Ok(Captured {
        frames,
        theme_width,
    })
}

pub fn capture_preview(
    data: &ProjectData,
    screen: u16,
    dpi: Option<u32>,
) -> Result<String, String> {
    let captured = capture_frames(data, &[screen], dpi)?;
    let png = encode_png(&captured.frames[0]).ok_or("PNG encoding failed")?;
    use base64::Engine;
    Ok(base64::engine::general_purpose::STANDARD.encode(png))
}

/// Contact-sheet scenes come from the compiled plan (windows, pkg or drag
/// order, including scene 2 when `[license]` is set).

/// Composes rendered frames into a single 3-column contact sheet (dark
/// padding, empty cells left as background) and encodes it as PNG.
fn compose_contact_sheet(frames: &[Frame]) -> Result<Vec<u8>, String> {
    const COLS: usize = 3;
    const PAD: usize = 14;
    const GAP: usize = 12;
    if frames.is_empty() {
        return Err("no frames to compose".into());
    }
    let rows = frames.len().div_ceil(COLS);
    let cell_w = frames.iter().map(|f| f.width as usize).max().unwrap_or(1);
    let cell_h = frames.iter().map(|f| f.height as usize).max().unwrap_or(1);
    let out_w = PAD * 2 + COLS * cell_w + (COLS - 1) * GAP;
    let out_h = PAD * 2 + rows * cell_h + (rows - 1) * GAP;
    let mut rgb = vec![0u8; out_w * out_h * 3];
    for pixel in rgb.chunks_exact_mut(3) {
        pixel.copy_from_slice(&[15, 18, 24]);
    }
    for (index, frame) in frames.iter().enumerate() {
        let col = index % COLS;
        let row = index / COLS;
        let ox = PAD + col * (cell_w + GAP);
        let oy = PAD + row * (cell_h + GAP);
        let row_bytes = frame.width as usize * 3;
        for y in 0..frame.height as usize {
            let src = y * row_bytes;
            let dst = ((oy + y) * out_w + ox) * 3;
            rgb[dst..dst + row_bytes].copy_from_slice(&frame.rgb[src..src + row_bytes]);
        }
    }
    let sheet = Frame {
        width: out_w as u32,
        height: out_h as u32,
        rgb,
    };
    encode_png(&sheet).ok_or_else(|| "PNG encoding failed".into())
}

pub fn capture_contact_sheet(data: &ProjectData, dpi: Option<u32>) -> Result<Vec<u8>, String> {
    let captured = capture_frames(data, &[], dpi)?;
    let _ = captured.theme_width;
    compose_contact_sheet(&captured.frames)
}

pub fn save_contact_sheet(data: &ProjectData, dpi: Option<u32>) -> Result<Option<String>, String> {
    crate::validate_in_memory(data)?;
    let Some(path) = rfd::FileDialog::new()
        .set_title("Save QA contact sheet")
        .add_filter("PNG image", &["png"])
        .set_file_name("xwi-contact-sheet.png")
        .save_file()
    else {
        return Ok(None);
    };
    let path = if path.extension().is_none() {
        path.with_extension("png")
    } else {
        path
    };
    let png = capture_contact_sheet(data, dpi)?;
    fs::write(&path, png).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(Some(path.display().to_string()))
}
