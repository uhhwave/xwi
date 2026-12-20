param(
  [string[]]$ExtraArgs = @(),
  [string]$Name = "spike-active",
  [double]$DelayMs = 1200,
  [switch]$Inactive,
  [string]$OutDir = "spike-results"
)

# Captures the spike window from the composited desktop (so Mica, rounded
# corners and the drop shadow are included). Try -Inactive to capture the
# out-of-focus state.

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$exe = Join-Path $root "engine\build-win\Release\spike_a.exe"
if (-not (Test-Path $exe)) { throw "spike_a.exe not built: $exe" }
New-Item -ItemType Directory -Force -Path (Join-Path $root $OutDir) | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class NativeCapture {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out RECT rect, int size);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
  public static readonly IntPtr HWND_TOPMOST = new IntPtr(-1);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hwnd, int cmd);
  [DllImport("user32.dll")] public static extern IntPtr GetShellWindow();
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  // SetForegroundWindow is refused unless the caller owns the foreground.
  // Attaching to the current foreground thread's input queue lifts that lock.
  public static bool ForceForeground(IntPtr hwnd) {
    IntPtr fg = GetForegroundWindow();
    uint pid;
    uint fgThread = GetWindowThreadProcessId(fg, out pid);
    uint me = GetCurrentThreadId();
    AttachThreadInput(me, fgThread, true);
    bool ok = SetForegroundWindow(hwnd);
    AttachThreadInput(me, fgThread, false);
    return ok;
  }
}
"@

$prevForeground = [NativeCapture]::GetForegroundWindow()
$launchArgs = @()
if ($ExtraArgs.Count -gt 0) { $launchArgs += $ExtraArgs }
$proc = Start-Process -FilePath $exe -ArgumentList $launchArgs -WorkingDirectory $root -PassThru
try {
  $deadline = (Get-Date).AddSeconds(5)
  while ($proc.MainWindowHandle -eq 0 -and (Get-Date) -lt $deadline) {
    Start-Sleep -Milliseconds 50
    $proc.Refresh()
  }
  if ($proc.MainWindowHandle -eq 0) { throw "window never appeared" }
  $hwnd = $proc.MainWindowHandle
  Start-Sleep -Milliseconds 400

  if ($Inactive) {
    # Hand foreground back to whatever had it before, or the shell window.
    $target = if ($prevForeground -ne [IntPtr]::Zero) { $prevForeground } else { [NativeCapture]::GetShellWindow() }
    if (-not [NativeCapture]::ForceForeground($target)) { [void][NativeCapture]::ShowWindow($target, 9) }
    Start-Sleep -Milliseconds 500
    # The window that got foreground may cover the same screen area. Raise the
    # spike to the top of the z-order WITHOUT activating it, so it can be
    # captured on screen while still in its inactive state.
    [void][NativeCapture]::SetWindowPos($hwnd, [NativeCapture]::HWND_TOPMOST, 0, 0, 0, 0, 0x0013)  # NOSIZE|NOMOVE|NOACTIVATE
    Start-Sleep -Milliseconds 400
  } else {
    [void][NativeCapture]::ShowWindow($hwnd, 5)
    [void][NativeCapture]::ForceForeground($hwnd)
    Start-Sleep -Milliseconds 300
    if ([NativeCapture]::GetForegroundWindow() -ne $hwnd) {
      $shell = New-Object -ComObject WScript.Shell
      [void]$shell.AppActivate($proc.Id)
      Start-Sleep -Milliseconds 300
    }
  }
  Start-Sleep -Milliseconds ([int]$DelayMs - 300)

  # DWMWA_EXTENDED_FRAME_BOUNDS (9) excludes the invisible resize border DWM
  # adds around rounded windows; the shadow renders outside this rect.
  $rect = New-Object NativeCapture+RECT
  $hr = [NativeCapture]::DwmGetWindowAttribute($hwnd, 9, [ref]$rect, [System.Runtime.InteropServices.Marshal]::SizeOf($rect))
  if ($hr -ne 0) { [void][NativeCapture]::GetWindowRect($hwnd, [ref]$rect) }

  $pad = 24
  $x = [Math]::Max(0, $rect.Left - $pad)
  $y = [Math]::Max(0, $rect.Top - $pad)
  $w = ($rect.Right - $rect.Left) + 2 * $pad
  $h = ($rect.Bottom - $rect.Top) + 2 * $pad

  $active = [NativeCapture]::GetForegroundWindow() -eq $hwnd
  $bitmap = New-Object System.Drawing.Bitmap($w, $h)
  $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
  $graphics.CopyFromScreen($x, $y, 0, 0, (New-Object System.Drawing.Size($w, $h)))
  $graphics.Dispose()
  $out = Join-Path $root "$OutDir\$Name.png"
  $bitmap.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
  $bitmap.Dispose()
  "saved=$out rect=$($rect.Left),$($rect.Top) $($rect.Right - $rect.Left)x$($rect.Bottom - $rect.Top) active=$active extra=[$($ExtraArgs -join ' ')]"
}
finally {
  if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
}
