param(
  [string[]]$Modes = @("", "--hardware"),
  [int]$Runs = 5,
  [int]$Frames = 0,
  [string]$OutDir = "spike-results"
)

# Runs spike_a --smoke N times per mode, storing each raw result, then prints
# per-run lines and min/median/max summary. Timing on this machine swings a lot
# with background load, so always read the summary, not a single run.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$exe = Join-Path $root "engine\build-win\Release\spike_a.exe"
if (-not (Test-Path $exe)) { throw "spike_a.exe not built: $exe" }
New-Item -ItemType Directory -Force -Path (Join-Path $root $OutDir) | Out-Null

function Get-Median([double[]]$values) {
  $sorted = $values | Sort-Object
  $n = $sorted.Count
  if ($n -eq 0) { return 0 }
  if ($n % 2 -eq 1) { return $sorted[($n - 1) / 2] }
  return ($sorted[$n / 2 - 1] + $sorted[$n / 2]) / 2
}

# One throwaway warmup so file caches are warm before the measured runs.
Start-Process -FilePath $exe -ArgumentList "--smoke" -WorkingDirectory $root -Wait | Out-Null

$written = @()
foreach ($mode in $Modes) {
  $label = if ($mode -eq "") { "sw" } elseif ($mode -eq "--hardware") { "hw" } else { $mode.TrimStart("-") }
  for ($i = 1; $i -le $Runs; $i++) {
    $launchArgs = @("--smoke")
    if ($mode -ne "") { $launchArgs += $mode }
    if ($Frames -gt 0) { $launchArgs += @("--frames", "$Frames") }
    $p = Start-Process -FilePath $exe -ArgumentList $launchArgs -WorkingDirectory $root -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "spike_a exited $($p.ExitCode) ($label run $i)" }
    Copy-Item (Join-Path $root "spike-a-result.json") (Join-Path $root "$OutDir\$label-$i.json") -Force
    $written += "$label-$i"
  }
}

$rows = Get-ChildItem (Join-Path $root $OutDir) -Filter *.json |
  Where-Object { $written -contains $_.BaseName } |
  Sort-Object Name |
  ForEach-Object {
    $j = Get-Content $_.FullName -Raw | ConvertFrom-Json
    [pscustomobject]@{
      Label     = $_.BaseName
      Group     = $_.BaseName.Split('-')[0]
      FirstFrame = [double]$j.first_frame_ms
      Factory   = [double]$j.factory_ms
      Formats   = [double]$j.formats_ms
      Window    = [double]$j.window_ms
      State     = [double]$j.state_ms
      Device    = [double]$j.device_ms
      Show      = [double]$j.show_ms
      Render    = [double]($j.render_end_ms - $j.render_begin_ms)
      FrameAvg  = [double]$j.frame_avg_ms
      FrameWorst = [double]$j.frame_worst_ms
      Frames    = [int]$j.bench_frames
      Dpi       = [int]$j.dpi
      Px        = "$($j.window_px[0])x$($j.window_px[1])"
      Bytes     = [long]$j.exe_bytes
    }
  }

$rows | ForEach-Object {
  "{0,-6} ff={1,6:N1} fac={2,4:N1} fmt={3,4:N1} win={4,5:N1} dev={5,5:N1} show={6,5:N1} rnd={7,5:N1} frame_avg={8,5:N2} worst={9,5:N1} frames={10} dpi={11} {12} bytes={13}" -f `
    $_.Label, $_.FirstFrame, $_.Factory, $_.Formats, $_.Window, $_.Device, $_.Show, $_.Render, `
    $_.FrameAvg, $_.FrameWorst, $_.Frames, $_.Dpi, $_.Px, $_.Bytes
}

""
$rows | Group-Object Group | ForEach-Object {
  $ff = @($_.Group | ForEach-Object { $_.FirstFrame })
  $fa = @($_.Group | Where-Object { $_.Frames -gt 0 } | ForEach-Object { $_.FrameAvg })
  $summary = "{0} n={1} first_frame min={2:N1} median={3:N1} max={4:N1}" -f `
    $_.Name, $_.Count, ($ff | Measure-Object -Minimum).Minimum, (Get-Median $ff), ($ff | Measure-Object -Maximum).Maximum
  if ($fa.Count -gt 0) {
    $summary += " | frame_avg min={0:N2} median={1:N2} max={2:N2}" -f `
      ($fa | Measure-Object -Minimum).Minimum, (Get-Median $fa), ($fa | Measure-Object -Maximum).Maximum
  }
  $summary
}
