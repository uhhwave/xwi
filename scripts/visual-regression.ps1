# Deterministic visual regression for the installer runtime.
#
# Builds all preset variants of the sample project into temp folders, asks
# the real stub for offscreen `--snapshot` frames across scenes, DPIs,
# minimum size, high contrast, reduced motion and the built-in uninstaller,
# and pixel-diffs the results against the committed PNG baselines under
# `specs/visual/baselines/`.
#
#   pwsh -File scripts/visual-regression.ps1            # compare
#   pwsh -File scripts/visual-regression.ps1 -Update    # rewrite baselines
#
# Snapshots pass `--snapshot-dark` so the resolved palette variant does not
# depend on the host's AppsUseLightTheme setting. Baselines are captured on
# Windows 11 (26200+) at 100% scale; regenerate with -Update when the runner
# image's fonts or rendering environment intentionally changes.
[CmdletBinding()]
param(
    [switch]$Update,
    [switch]$Keep,
    [string]$ArtifactsDir = ''
)

$ErrorActionPreference = 'Stop'

try {
    Add-Type -AssemblyName System.Drawing
} catch {
    Add-Type -AssemblyName System.Drawing.Common
}

Add-Type -TypeDefinition @'
public static class XwiVisualDiff {
    public static int Compare(byte[] a, int strideA, byte[] b, int strideB, int width, int height, int threshold) {
        int diff = 0;
        for (int y = 0; y < height; y++) {
            int ra = y * strideA;
            int rb = y * strideB;
            for (int x = 0; x < width; x++) {
                int ia = ra + x * 4;
                int ib = rb + x * 4;
                int db = System.Math.Abs(a[ia] - b[ib]);
                int dg = System.Math.Abs(a[ia + 1] - b[ib + 1]);
                int dr = System.Math.Abs(a[ia + 2] - b[ib + 2]);
                if (db > threshold || dg > threshold || dr > threshold) diff++;
            }
        }
        return diff;
    }
}
'@

$root = Split-Path -Parent $PSScriptRoot
$baselineDir = Join-Path $root 'specs\visual\baselines'
if (-not $ArtifactsDir) { $ArtifactsDir = Join-Path $root 'artifacts\visual' }
$stamp = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$work = Join-Path ([IO.Path]::GetTempPath()) ("xwi-visual-{0}-{1}" -f $PID, $stamp)
New-Item -ItemType Directory -Force -Path $work, $baselineDir | Out-Null
if (Test-Path $ArtifactsDir) { Remove-Item -Path $ArtifactsDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $ArtifactsDir | Out-Null

# A small C# helper does the per-pixel diff; these PowerShell helpers decode a
# PNG/BMP into a top-down BGRA buffer and convert snapshots to PNG baselines.
function Format-ArgumentList([string[]]$items) {
    $parts = foreach ($item in $items) {
        if ($item -match '[\s"]') { '"' + ($item -replace '"', '\"') + '"' } else { $item }
    }
    return ($parts -join ' ')
}

function Invoke-Process([string]$exe, [string[]]$arguments, [string]$label) {
    $p = Start-Process -FilePath $exe -ArgumentList (Format-ArgumentList $arguments) -Wait -PassThru -WindowStyle Hidden
    if ($p.ExitCode -ne 0) { throw "$label exited with $($p.ExitCode) ($exe)" }
}

function Load-Pixels([string]$path) {
    $src = [System.Drawing.Bitmap]::FromFile($path)
    try {
        $w = $src.Width
        $h = $src.Height
        $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        try {
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            try { $g.DrawImageUnscaled($src, 0, 0) } finally { $g.Dispose() }
            $rect = New-Object System.Drawing.Rectangle(0, 0, $w, $h)
            $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly,
                                  [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
            try {
                $stride = $data.Stride
                $bytes = New-Object byte[] ($stride * $h)
                [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
            } finally {
                $bmp.UnlockBits($data)
            }
        } finally {
            $bmp.Dispose()
        }
        return @{ Width = $w; Height = $h; Stride = $stride; Bytes = $bytes }
    } finally {
        $src.Dispose()
    }
}

function Convert-BmpToPng([string]$bmpPath, [string]$pngPath) {
    $img = [System.Drawing.Bitmap]::FromFile($bmpPath)
    try {
        $dir = Split-Path -Parent $pngPath
        if (-not (Test-Path $dir)) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }
        $img.Save($pngPath, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $img.Dispose()
    }
}

$cases = New-Object System.Collections.ArrayList
function Add-Case([string]$preset, [string]$name, [string[]]$arguments, [string]$exe) {
    [void]$cases.Add(@{ Preset = $preset; Name = $name; Args = $arguments; Exe = $exe })
}

$commonCases = @(
    @{ Name = 'welcome'; Args = @('--screen', '1') },
    @{ Name = 'options'; Args = @('--screen', '3') },
    @{ Name = 'progress'; Args = @('--screen', '4', '--snapshot-progress', '2:62') },
    @{ Name = 'finish'; Args = @('--screen', '5') },
    @{ Name = 'failure'; Args = @('--screen', '8') },
    @{ Name = 'maintenance'; Args = @('--repair', '--screen', '6') }
)

# Every shipped preset (mirrors PRESET_NAMES in crates/xwi-format/src/theme.rs).
$allPresets = @('neutral', 'paper', 'mint', 'ocean', 'blossom', 'sunset', 'quiet-dark', 'midnight', 'forest', 'ember', 'graphite', 'aurora', 'vivid')
# Y2K collection: representative scenes that exercise each material grammar.
$y2kPresets = @('aqua', 'luna', 'bondi', 'chrome-y2k', 'cyber-y2k', 'millennium')
$y2kCases = @($commonCases[0], $commonCases[1])
$neutralExtra = @(
    @{ Name = 'welcome-144dpi'; Args = @('--screen', '1', '--snapshot-dpi', '144') },
    @{ Name = 'options-192dpi'; Args = @('--screen', '3', '--snapshot-dpi', '192') },
    @{ Name = 'failure-min'; Args = @('--screen', '8', '--snapshot-size', '640x480') },
    @{ Name = 'welcome-high-contrast'; Args = @('--screen', '1', '--snapshot-high-contrast') },
    @{ Name = 'welcome-de'; Args = @('--screen', '1', '--snapshot-locale', 'de-DE') },
    @{ Name = 'options-reduced-motion'; Args = @('--screen', '3', '--snapshot-reduced-motion') }
)

$failures = 0
$checked = 0

function Test-Snapshot([string]$preset, [string]$name, [string]$bmpPath) {
    $script:checked++
    $label = "$preset-$name"
    $baseline = Join-Path $baselineDir "$label.png"
    if ($Update) {
        Convert-BmpToPng $bmpPath $baseline
        Write-Host "UPDATED $label"
        return
    }
    if (-not (Test-Path $baseline)) {
        Write-Host "FAIL    $label (missing baseline; run with -Update)"
        $script:failures++
        return
    }
    $expected = Load-Pixels $baseline
    $actual = Load-Pixels $bmpPath
    if ($expected.Width -ne $actual.Width -or $expected.Height -ne $actual.Height) {
        Write-Host "FAIL    $label (size $($actual.Width)x$($actual.Height), baseline $($expected.Width)x$($expected.Height))"
        Convert-BmpToPng $bmpPath (Join-Path $ArtifactsDir "$label.actual.png")
        $script:failures++
        return
    }
    $diff = [XwiVisualDiff]::Compare($actual.Bytes, $actual.Stride, $expected.Bytes, $expected.Stride,
                                     $actual.Width, $actual.Height, 8)
    $total = $actual.Width * $actual.Height
    $allowed = [Math]::Max(1, [int]($total * 0.0005))
    if ($diff -gt $allowed) {
        $pct = [Math]::Round(100.0 * $diff / $total, 3)
        Write-Host "FAIL    $label ($diff pixels differ, $pct%)"
        Convert-BmpToPng $bmpPath (Join-Path $ArtifactsDir "$label.actual.png")
        $script:failures++
    } else {
        Write-Host "PASS    $label ($diff pixels within tolerance)"
    }
}

try {
    Push-Location $root
    try {
        $setups = @{}
        foreach ($preset in ($allPresets + $y2kPresets)) {
            $proj = Join-Path $work "proj-$preset"
            Copy-Item -Path (Join-Path $root 'specs\golden\sample') -Destination $proj -Recurse
            $themePath = Join-Path $proj 'theme.toml'
            $theme = [IO.File]::ReadAllText($themePath)
            $theme = [regex]::Replace($theme, '(?m)^preset\s*=\s*"[^"]*"', "preset = `"$preset`"")
            [IO.File]::WriteAllText($themePath, $theme, (New-Object System.Text.UTF8Encoding($false)))
            $dist = Join-Path $work "dist-$preset"
            & cargo run -q -p xwi -- build --manifest (Join-Path $proj 'xwi.toml') --no-sign --out $dist | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "xwi build failed for preset $preset" }
            $exe = Get-ChildItem -Path $dist -Filter '*-Setup-*.exe' | Select-Object -First 1
            if (-not $exe) { throw "no setup exe built for preset $preset" }
            $setups[$preset] = $exe.FullName
        }

        # macOS-feel styles on the neutral preset: pkg flow (rail + customize
        # with one component) and the drag scene.
        $macSetups = @{}
        foreach ($style in @('pkg', 'drag')) {
            $proj = Join-Path $work "proj-mac-$style"
            Copy-Item -Path (Join-Path $root 'specs\golden\sample') -Destination $proj -Recurse
            $manifestPath = Join-Path $proj 'xwi.toml'
            $manifest = [IO.File]::ReadAllText($manifestPath)
            $manifest = $manifest.Replace('[ui]', "[ui]`nstyle = `"$style`"")
            # The sample's per-scene overrides target the windows scene set
            # (scene 1/3 do not exist in drag style); drop them for mac builds.
            $manifest = [regex]::Replace($manifest, '(?ms)^\[scenes.*?^(?=\[\[shortcuts\])', '')
            if ($style -eq 'pkg') {
                $manifest += "`n[[components]]`nid = `"extras`"`nname = `"Extras & docs`"`nfiles = [`"docs/readme.txt`", `"docs/deep/notes.txt`"]`n"
            }
            [IO.File]::WriteAllText($manifestPath, $manifest, (New-Object System.Text.UTF8Encoding($false)))
            $dist = Join-Path $work "dist-mac-$style"
            & cargo run -q -p xwi -- build --manifest $manifestPath --no-sign --out $dist | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "xwi build failed for mac style $style" }
            $exe = Get-ChildItem -Path $dist -Filter '*-Setup-*.exe' | Select-Object -First 1
            if (-not $exe) { throw "no setup exe built for mac style $style" }
            $macSetups[$style] = $exe.FullName
        }

        # Build the case list and render every snapshot to a temp BMP.
        foreach ($preset in $allPresets) {
            $exe = $setups[$preset]
            foreach ($case in $commonCases) {
                $bmp = Join-Path $work "$preset-$($case.Name).bmp"
                $snapArgs = @('--snapshot', $bmp, '--snapshot-dark') + $case.Args
                Invoke-Process $exe $snapArgs "$preset $($case.Name) snapshot"
                Test-Snapshot $preset $case.Name $bmp
            }
            if ($preset -eq 'neutral') {
                foreach ($case in $neutralExtra) {
                    $bmp = Join-Path $work "$preset-$($case.Name).bmp"
                    $snapArgs = @('--snapshot', $bmp, '--snapshot-dark') + $case.Args
                    Invoke-Process $exe $snapArgs "$preset $($case.Name) snapshot"
                    Test-Snapshot $preset $case.Name $bmp
                }
            }
        }

        foreach ($preset in $y2kPresets) {
            $exe = $setups[$preset]
            foreach ($case in $y2kCases) {
                $bmp = Join-Path $work "$preset-$($case.Name).bmp"
                $snapArgs = @('--snapshot', $bmp, '--snapshot-dark') + $case.Args
                Invoke-Process $exe $snapArgs "$preset $($case.Name) snapshot"
                Test-Snapshot $preset $case.Name $bmp
            }
        }

        $macCases = @{
            pkg = @(
                @{ Name = 'pkg-welcome'; Args = @('--screen', '1') },
                @{ Name = 'pkg-destination'; Args = @('--screen', '3') },
                @{ Name = 'pkg-customize'; Args = @('--screen', '10') },
                @{ Name = 'pkg-progress'; Args = @('--screen', '4', '--snapshot-progress', '2:62') }
            )
            drag = @(
                @{ Name = 'drag-install'; Args = @('--screen', '11') },
                @{ Name = 'drag-min'; Args = @('--screen', '11', '--snapshot-size', '640x480') }
            )
        }
        foreach ($style in @('pkg', 'drag')) {
            foreach ($case in $macCases[$style]) {
                $bmp = Join-Path $work "neutral-$($case.Name).bmp"
                $snapArgs = @('--snapshot', $bmp, '--snapshot-dark') + $case.Args
                Invoke-Process $macSetups[$style] $snapArgs "mac $style $($case.Name) snapshot"
                Test-Snapshot 'neutral' $case.Name $bmp
            }
        }

        # Curated design directions: one representative per composition/material
        # family (editorial paper, band frosted, ink, mono, floating-card mica).
        $designDirections = @('win11', 'broadsheet', 'folio', 'noir', 'terminal', 'fjord')
        foreach ($direction in $designDirections) {
            $proj = Join-Path $work "proj-design-$direction"
            Copy-Item -Path (Join-Path $root 'specs\golden\sample') -Destination $proj -Recurse
            $themePath = Join-Path $proj 'theme.toml'
            $themeText = [IO.File]::ReadAllText($themePath)
            $themeText = [regex]::Replace($themeText, '(?m)^preset\s*=\s*"[^"]*"', "preset = `"$direction`"")
            [IO.File]::WriteAllText($themePath, $themeText, (New-Object System.Text.UTF8Encoding($false)))
            $dist = Join-Path $work "dist-design-$direction"
            & cargo run -q -p xwi -- build --manifest (Join-Path $proj 'xwi.toml') --no-sign --out $dist | Out-Host
            if ($LASTEXITCODE -ne 0) { throw "xwi build failed for design direction $direction" }
            $exe = Get-ChildItem -Path $dist -Filter '*-Setup-*.exe' | Select-Object -First 1
            foreach ($scene in @(1, 3)) {
                $label = if ($scene -eq 1) { 'welcome' } else { 'options' }
                $bmp = Join-Path $work "$direction-$label.bmp"
                Invoke-Process $exe.FullName @('--snapshot', $bmp, '--snapshot-dark', '--screen', "$scene") "design $direction $label snapshot"
                Test-Snapshot $direction $label $bmp
            }
        }

        # Built-in uninstaller snapshots: install neutral into a sandbox root,
        # render confirm/progress/finish/failure with the real unins000.exe,
        # then silently uninstall and wait for the temporary workspace cleanup.
        $unRoot = Join-Path $work 'uninstall-root'
        $unLog = Join-Path $work 'uninstall.log'
        Invoke-Process $setups['neutral'] @('/S', '--root', $unRoot, "/LOG=$unLog") 'sandbox install for uninstaller snapshots'
        $unDir = Join-Path $unRoot 'install'
        $unins = Join-Path $unDir 'unins000.exe'
        if (-not (Test-Path $unins)) { throw 'sandbox install did not produce unins000.exe' }
        $uninstallCases = @(
            @{ Name = 'uninstall-welcome'; Args = @('--screen', '7') },
            @{ Name = 'uninstall-progress'; Args = @('--screen', '4', '--snapshot-progress', '2:50') },
            @{ Name = 'uninstall-finish'; Args = @('--screen', '5') },
            @{ Name = 'uninstall-failure'; Args = @('--screen', '8') }
        )
        foreach ($case in $uninstallCases) {
            $bmp = Join-Path $work "neutral-$($case.Name).bmp"
            $snapArgs = @('--root', $unRoot, '--snapshot', $bmp, '--snapshot-dark') + $case.Args
            Invoke-Process $unins $snapArgs "uninstaller $($case.Name) snapshot"
            Test-Snapshot 'neutral' $case.Name $bmp
        }
        Invoke-Process $unins @('/S', '--root', $unRoot, '--no-shell', "/LOG=$unLog") 'sandbox uninstall cleanup'
        $deadline = [DateTime]::UtcNow.AddSeconds(15)
        while ((Test-Path $unDir) -and ([DateTime]::UtcNow -lt $deadline)) { Start-Sleep -Milliseconds 150 }
        if (Test-Path $unDir) { throw "sandbox uninstall left $unDir behind" }
    } finally {
        Pop-Location
    }
} finally {
    if (-not $Keep) {
        if (Test-Path $work) { Remove-Item -Path $work -Recurse -Force -ErrorAction SilentlyContinue }
    } else {
        Write-Host "Kept snapshot workspace: $work"
    }
}

if ($Update) {
    Write-Host "Updated $checked baseline PNG(s) in $baselineDir"
    exit 0
}
if ($failures -gt 0) {
    Write-Host "$failures of $checked visual check(s) failed; actual images are in $ArtifactsDir"
    exit 1
}
Write-Host "PASS    visual regression ($checked snapshot(s) matched)"
if ((Test-Path $ArtifactsDir) -and -not (Get-ChildItem -Path $ArtifactsDir -ErrorAction SilentlyContinue)) {
    Remove-Item -Path $ArtifactsDir -Force -ErrorAction SilentlyContinue
}
exit 0
