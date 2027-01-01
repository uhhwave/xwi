param(
    [string]$Root = (Get-Location).Path,
    [string]$OutDir = (Join-Path (Get-Location).Path "dump"),
    [int]$MaxFileBytes = 204800,
    [switch]$IncludeSpikes
)

$ErrorActionPreference = "Stop"
$rootPath = (Resolve-Path $Root).Path.TrimEnd('\', '/')
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$outPath = (Resolve-Path $OutDir).Path.TrimEnd('\', '/')
$outPrefix = $outPath + [System.IO.Path]::DirectorySeparatorChar

$excludeDirRegex = if ($IncludeSpikes) {
    '(^|/)(third_party|target|build|build-[^/]+|\.git|stubs|dump|node_modules|out|dist)(/|$)'
} else {
    '(^|/)(third_party|target|build|build-[^/]+|\.git|stubs|dump|node_modules|out|dist|spike_[^/]+)(/|$)'
}

$excludeFiles = @('Cargo.lock', 'package-lock.json', 'xwi-dump.txt')
$allowedExts = @(
    '.rs', '.cpp', '.cc', '.c', '.h', '.hpp',
    '.toml', '.json', '.md', '.cmake', '.ps1',
    '.cmd', '.bat', '.rc', '.manifest', '.xml',
    '.yml', '.yaml', '.cfg', '.ini', '.sh', '.txt'
)
$allowedNames = @('CMakeLists.txt', 'Makefile', '.gitignore', '.gitattributes')
$skipped = [System.Collections.Generic.List[string]]::new()

$files = @(Get-ChildItem -Path $rootPath -Recurse -File | ForEach-Object {
    if ($_.FullName.StartsWith($outPrefix, [System.StringComparison]::OrdinalIgnoreCase)) { return }
    $rel = $_.FullName.Substring($rootPath.Length).TrimStart('\', '/') -replace '\\', '/'
    $lastSlash = $rel.LastIndexOf('/')
    $relDir = if ($lastSlash -ge 0) { $rel.Substring(0, $lastSlash) } else { '' }

    if ($relDir -match $excludeDirRegex) { return }
    if ($excludeFiles -contains $_.Name -or $_.Name -like 'xwi-dump*.txt') { return }
    if ($_.Extension.ToLowerInvariant() -notin $allowedExts -and $_.Name -notin $allowedNames) { return }
    if ($_.Length -gt $MaxFileBytes) {
        $skipped.Add("$rel ($([math]::Round($_.Length / 1KB, 1)) KB)")
        return
    }

    [pscustomobject]@{
        File = $_
        Rel  = $rel
        Size = $_.Length
    }
} | Sort-Object Rel)

$buckets = [ordered]@{
    '01-engine.txt'        = @($files | Where-Object { $_.Rel -like 'engine/*' })
    '02-crates-format.txt' = @($files | Where-Object { $_.Rel -like 'crates/xwi-format/*' })
    '03-crates-other.txt'  = @($files | Where-Object { $_.Rel -like 'crates/*' -and $_.Rel -notlike 'crates/xwi-format/*' })
    '04-specs-scripts.txt' = @($files | Where-Object { $_.Rel -notlike 'engine/*' -and $_.Rel -notlike 'crates/*' })
}

$utf8NoBom = [System.Text.UTF8Encoding]::new($false)

foreach ($name in $buckets.Keys) {
    $list = $buckets[$name]
    if ($list.Count -eq 0) { continue }

    $sb = [System.Text.StringBuilder]::new()
    $bytes = 0L
    foreach ($entry in $list) {
        $bytes += $entry.Size
        [void]$sb.AppendLine("===== FILE: $($entry.Rel) ($($entry.Size) bytes) =====")
        [void]$sb.AppendLine([System.IO.File]::ReadAllText($entry.File.FullName))
        [void]$sb.AppendLine("")
    }

    $dest = Join-Path $outPath $name
    [System.IO.File]::WriteAllText($dest, $sb.ToString(), $utf8NoBom)
    $kb = [math]::Round($bytes / 1KB, 1)
    $tokK = [math]::Round($bytes / 4000, 0)
    Write-Output ("{0,7:N1} KB  (~{1,4}k tok)  {2,3} files  {3}" -f $kb, $tokK, $list.Count, $name)
}

Write-Output ""
Write-Output "Top 10 largest included files:"
$files | Sort-Object Size -Descending | Select-Object -First 10 | ForEach-Object {
    Write-Output ("{0,9:N1} KB  {1}" -f ($_.Size / 1KB), $_.Rel)
}

if ($skipped.Count -gt 0) {
    Write-Output ""
    Write-Output "Skipped (> $MaxFileBytes bytes):"
    $skipped | ForEach-Object { Write-Output "  $_" }
}
