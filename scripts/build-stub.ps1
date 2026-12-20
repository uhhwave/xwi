# Builds the xWI runtime engine and installs it as `stubs/stub-x64.exe`.
#
#   powershell -ExecutionPolicy Bypass -File scripts/build-stub.ps1
#
# Requires CMake >= 3.28 and the MSVC x64 toolchain (Visual Studio with the
# Desktop C++ workload). The engine is static CRT (/MT), so the stub has no
# VC++ redistributable dependency.
param(
  [ValidateSet('Release', 'Debug')]
  [string]$Config = 'Release',
  [string]$BuildDir = '',
  [string]$OutDir = ''
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $BuildDir) { $BuildDir = Join-Path $repo 'engine\build-win' }
if (-not $OutDir) { $OutDir = Join-Path $repo 'stubs' }

cmake -S (Join-Path $repo 'engine') -B $BuildDir -A x64
if ($LASTEXITCODE -ne 0) { throw "cmake configure failed ($LASTEXITCODE)" }

cmake --build $BuildDir --config $Config --target xwi_rt
if ($LASTEXITCODE -ne 0) { throw "cmake build failed ($LASTEXITCODE)" }

New-Item -ItemType Directory -Force $OutDir | Out-Null
$stub = Join-Path $OutDir 'stub-x64.exe'
Copy-Item (Join-Path $BuildDir "$Config\xwi_rt.exe") $stub -Force
Write-Host "Installed $stub"
