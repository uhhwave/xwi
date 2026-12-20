# Spike A — window, chrome, motion

This is the go/no-go spike for the runtime's look and feel. It is intentionally
throwaway code: one file, no engine abstractions, no plan parser.

**Outcome: proceed with D2D + DirectWrite, using the software render target by
default.** Measured results, gate status, and the caveats are in
[RESULTS.md](RESULTS.md).

## What it proves

- Frameless window with `WM_NCCALCSIZE`, DWM rounded corners, and Mica on
  Windows 11 (`DWMWA_SYSTEMBACKDROP_TYPE`), solid gradient fallback on Windows 10.
- Custom caption buttons with hover, drag area, minimize and close.
- D2D + DirectWrite with premultiplied alpha, grayscale text AA.
- Per-monitor DPI v2 and `WM_DPICHANGED`.
- Dark/light from the registry, system accent from `DwmGetColorizationColor`.
- High contrast maps to system colors and disables Mica.
- Reduced motion (`SPI_GETCLIENTAREAANIMATION`) snaps the spring.
- Inactive window state: Mica drops to none, the tint becomes opaque.
- A spring-animated progress ring (stroked arc geometry, round caps).

## Build

```powershell
cmake -S engine -B engine/build-win -G "Visual Studio 18 2026" -A x64
cmake --build engine/build-win --config Release --target spike_a
```

## Run

```powershell
engine\build-win\Release\spike_a.exe
engine\build-win\Release\spike_a.exe --hardware   # diagnostic: D2D hw target
```

Visual checks:

1. Window has rounded corners and a shadow; no white flash on open.
2. Mica is visible behind the tint (move the window over a colourful wallpaper).
3. Title bar area drags the window; minimize and close work; hover states show.
4. Switch Windows to light mode while it runs: colors update live.
5. Toggle high contrast: colors switch to system palette and Mica turns off.
6. Focus another window: the backdrop goes flat and the tint becomes opaque.
7. Move it between monitors with different scaling: text stays crisp and the
   window does not jump size.
8. Turn off "Animation effects" in Settings: the ring snaps instead of springing.

## Measure

```powershell
# 5 smoke runs per mode, 120 animation frames each, with min/median/max summary
pwsh -File engine/spike_a/bench.ps1 -Runs 5 -Frames 120

# screenshots of the active (Mica) and inactive (opaque) states
pwsh -File engine/spike_a/capture.ps1 -Name spike-active
pwsh -File engine/spike_a/capture.ps1 -Name spike-inactive -Inactive
```

Raw runs land in `spike-results/`. The desktop's background load swings
first-frame times by 2-3x on the dev machine; read the summary in RESULTS.md,
not a single run.

`spike_a.exe --smoke` writes `spike-a-result.json` in the working directory:
first-frame total plus stage timings (`factory_ms`, `formats_ms`, `window_ms`,
`device_ms`, `target_ms`, `render_begin_ms`, `render_end_ms`), OS build, DPI,
dark/Mica/HC/reduced-motion flags, optional `--frames N` animation cost
(`frame_avg_ms`, `frame_worst_ms`), window size in DIP and pixels, and the exe
size in bytes.

## Gate

| Metric | Target |
|---|---|
| first frame (warm, quiet desktop) | < 150 ms |
| exe size (Release, /MT, LTCG) | < 2.5 MB |
| no white flash | required |
| inactive state looks intentional | required |
| DPI 100/150/200 crisp | required |
| Mica and solid fallback both look good | required |
