# Spike A results

Measured 2026-12-19 on the development machine.

## Environment

| | |
|---|---|
| OS | Windows 11 build 26300 |
| CPU | Intel Core i5-13420H, 12 logical cores, Balanced power plan, AC |
| GPU | NVIDIA RTX 4050 Laptop + Intel UHD (hybrid) |
| Display scale | 120 DPI (125%); window 960x600 DIP = 1200x750 px |
| Build | MSVC 19.52, `/MT /O1 /GL /LTCG`, Release |
| Exe size | 200,192 bytes (0.2 MB) |

The desktop was in active use by other apps during most runs (45-75% total CPU
from browsers, chat and music). That matters: see "Variance" below.

## Final numbers (final build, 5 runs each, 120 animation frames per run)

| Metric | Software target (default) | Hardware target (`--hardware`) |
|---|---|---|
| first frame, min | 106.4 ms | 174.2 ms |
| first frame, median | 109.8 ms | 185.0 ms |
| first frame, max | 148.9 ms | 277.8 ms |
| animation frame, median | 7.87 ms (~127 fps) | 9.32 ms (~107 fps) |
| animation frame avg, range across runs | 7.57-12.16 ms | 7.94-10.46 ms |
| exe size | 200,192 bytes | same binary |

Typical software breakdown of the ~110 ms first frame (from
`spike-results/sw-*.json`):

| Stage | Time |
|---|---|
| D2D factory + stroke style | 6 ms |
| system state + DirectWrite formats | 11 ms |
| `CreateWindowExW` (WndProc, DWM attributes) | 20 ms |
| `ShowWindow` | 21 ms |
| `CreateHwndRenderTarget` (lazy, in first paint) | ~50 ms |
| first `Render` content + `EndDraw` | ~19 ms |

`CreateHwndRenderTarget` is the single largest cost. Creating it in `WM_CREATE`
or lazily in the first paint makes no difference to the total (tested both).

## Decision

**Default to the D2D software render target (`D2D1_RENDER_TARGET_TYPE_SOFTWARE`)
for the installer UI.** `--hardware` stays as a diagnostic flag only.

Why:

- First frame is 70-80 ms faster than hardware on this hybrid-GPU laptop, both
  in a quiet window and under load.
- Animation cost is acceptable in software: median 7.9 ms per 1200x750 frame
  even while the desktop is busy; 4.5 ms measured in a quieter window.
- No dependence on GPU driver initialization, hybrid-GPU selection, or WARP
  fallback paths. Installers run on machines with every kind of display driver.
- A 960x600 DIP UI is small; there is no 3D or video to accelerate.

Hardware stays compile-time reachable for measurement. If a future scene ever
needs it (large hero art, many simultaneous animations), it can be opted in.

## Variance (read before trusting a single run)

The same binary was measured at different times:

| Desktop state | Software first frame | Hardware first frame |
|---|---|---|
| quiet window, device created in `WM_CREATE`, older ring code | 84.1 / 91.6 / 116.6 ms | 130.5 / 152.8 / 155.3 ms |
| final build, 5 runs | 106.4-148.9 ms | 174.2-277.8 ms |
| desktop at 50-76% CPU from other apps | 157-271 ms, one 425 ms outlier | 174-481 ms |

Under background load the cost lands in `CreateHwndRenderTarget` (55-120 ms
instead of ~50 ms) and occasionally in `CreateWindowExW`; software frame time
degraded to 10-25 ms. First frame still beats hardware in every paired run,
but it can exceed 150 ms on a contended desktop. The gate below was set for a
quiet machine; on this machine it is met in a quiet window and not always met
under heavy background load. That is an environment property, not a renderer
regression, and it should be re-measured on a clean machine before being
treated as final.

## Gate

| Gate | Target | Result |
|---|---|---|
| first frame, warm, quiet desktop | < 150 ms | **pass** on software: 106-149 ms (median 110) at 120% DPI; hardware fails (174-278 ms) |
| first frame under 50-75% background CPU | < 150 ms | **not met**: 157-271 ms |
| exe size | < 2.5 MB | **pass**: 0.2 MB |
| no white flash | required | **pass** in captures: client area clears transparent, backdrop + gradient appear on first frame |
| inactive state is intentional | required | **pass**: `spike-results/spike-inactive.png` shows the opaque fallback with Mica off |
| Mica and solid fallback both look good | required | **pass**: `spike-active.png` (Mica, translucent) vs `spike-inactive.png` (opaque gradient) |
| DPI 100/150/200% crisp | required | **partially verified**: 125% only on this machine; `WM_DPICHANGED` path exists but other scales were not exercised |
| high contrast, reduced motion | required | not exercised in a capture (code paths present; need a manual toggle pass) |

## Bugs the captures caught (fixed)

- Hard-coded `DrawText` character counts truncated `"Version 1.4.0"` and read
  past the body-text literal (rendered trailing garbage). All text now measures
  with `wcslen`.
- The first ring was 96 separate `DrawLine` segments and read as a dashed tick
  ring. It is now a stroked `ID2D1PathGeometry` arc with round caps.
- `ReadSystemState()` ran twice at startup (once in `WinMain`, once in
  `WM_CREATE`). Removed the duplicate.

## Still to check by hand

- Toggle Windows light mode, high contrast, and "Animation effects" while the
  spike is running.
- Move the window between monitors at 100%, 150%, and 200%.
- Confirm no white flash on a slower machine (screenshots cannot prove absence
  of a one-frame flash).
- Re-run `bench.ps1` on an otherwise idle machine for the canonical gate number.

## Reproduce

```powershell
cmake --build engine/build-win --config Release --target spike_a -- /m
pwsh -File engine/spike_a/bench.ps1 -Runs 5 -Frames 120          # sw + hw table
pwsh -File engine/spike_a/bench.ps1 -Modes "" -Runs 5             # sw only, no frames
pwsh -File engine/spike_a/capture.ps1 -Name spike-active
pwsh -File engine/spike_a/capture.ps1 -Name spike-inactive -Inactive
```
