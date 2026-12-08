#requires -Version 5.1
[CmdletBinding()]
param([switch]$BundleTools, [switch]$Offline)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$lockPath = Join-Path $PSScriptRoot 'windows-inputs.json'
$lock = Get-Content -Raw -LiteralPath $lockPath | ConvertFrom-Json
$vendor = Join-Path $repo 'src-tauri\vendor'
$licenses = Join-Path $vendor 'licenses'
$cache = Join-Path $repo '.staging\windows-inputs'
Add-Type -AssemblyName System.IO.Compression.FileSystem

function New-TempDir {
    $path = Join-Path ([IO.Path]::GetTempPath()) ('tgsBoom-' + [guid]::NewGuid())
    (New-Item -Path $path -ItemType Directory).FullName
}

function Assert-Hash($path, $expected) {
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash
    if ($actual -ne $expected) { throw "SHA-256 mismatch: $path`nExpected $expected`nActual   $actual" }
}

function Get-PinnedInput($spec) {
    $dir = Join-Path $cache $spec.sha256
    $name = ([uri]$spec.url).Segments[-1]
    $file = Join-Path $dir $name
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) {
        if ($Offline) { throw "Missing offline input: $file" }
        $temp = New-TempDir
        try {
            $download = Join-Path $temp $name
            Write-Host "Downloading $name"
            & curl.exe --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --connect-timeout 20 --retry 2 --output $download $spec.url
            if ($LASTEXITCODE -ne 0) { throw "Download failed: $($spec.url)" }
            Assert-Hash $download $spec.sha256
            [void][IO.Directory]::CreateDirectory($dir)
            [IO.File]::Copy($download, $file, $false)
        } finally { Remove-Item -LiteralPath $temp -Recurse -Force }
    }
    Assert-Hash $file $spec.sha256
    $file
}

function Copy-UnlessEqual($source, $destination) {
    if ((Test-Path -LiteralPath $destination -PathType Leaf) -and
        (Get-FileHash -LiteralPath $source).Hash -eq (Get-FileHash -LiteralPath $destination).Hash) { return }
    [IO.File]::Copy($source, $destination, $true)
    # Cargo watches resource mtimes, while the codec ZIP deliberately dates its members to 1980.
    [IO.File]::SetLastWriteTimeUtc($destination, [DateTime]::UtcNow)
}

$ff = $lock.ffmpeg
$metadataPath = Join-Path $PSScriptRoot 'codec\codec-release.json'
$codec = Get-Content -Raw -LiteralPath $metadataPath | ConvertFrom-Json
$archive = Join-Path $PSScriptRoot $ff.archive
Assert-Hash $archive $ff.sha256
$temp = New-TempDir
try {
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    $codecNotices = @()
    try {
        foreach ($entry in $zip.Entries) {
            if ($entry.FullName -ceq 'ffmpeg.exe') { $file = Join-Path $temp 'ffmpeg.exe' }
            elseif ($entry.FullName -cmatch '^licenses/([A-Za-z0-9][A-Za-z0-9._-]*\.txt)$') {
                $codecNotices += $Matches[1]
                $file = Join-Path $temp $Matches[1]
            } else { throw "Unexpected codec ZIP member: $($entry.FullName)" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $file)
        }
    } finally { $zip.Dispose() }
    Assert-Hash (Join-Path $temp 'ffmpeg.exe') $codec.binary.sha256
    if ('FFmpeg-LGPL-2.1.txt' -notin $codecNotices) { throw 'Missing FFmpeg license.' }
    [void][IO.Directory]::CreateDirectory($licenses)
    Copy-UnlessEqual (Join-Path $temp 'ffmpeg.exe') (Join-Path $vendor 'ffmpeg.exe')
    Assert-Hash (Join-Path $vendor 'ffmpeg.exe') $codec.binary.sha256
    foreach ($name in $codecNotices) { Copy-UnlessEqual (Join-Path $temp $name) (Join-Path $licenses $name) }
} finally { Remove-Item -LiteralPath $temp -Recurse -Force }

$notices = [ordered]@{
    'tgsBoom-MIT.txt' = (Join-Path $repo 'LICENSE')
    'THIRD_PARTY_NOTICES.md' = (Join-Path $repo 'THIRD_PARTY_NOTICES.md')
    'windows-inputs.json' = $lockPath
    'codec-release.json' = $metadataPath
    'lottie-LICENSE.txt' = (Join-Path $repo 'ui\vendor\lottie-LICENSE.txt')
    'Geologica-OFL.txt' = (Join-Path $repo 'ui\assets\Geologica-OFL.txt')
}
foreach ($name in @('Tauri-MIT.txt', 'NSIS-COPYING.txt', 'nsis-tauri-utils-MIT.txt', 'Rust-NOTICES.zip')) {
    $notices[$name] = Join-Path $PSScriptRoot "licenses\$name"
}
foreach ($name in $notices.Keys) { Copy-UnlessEqual $notices[$name] (Join-Path $licenses $name) }
$allowed = @($notices.Keys) + $codecNotices
foreach ($file in (Get-ChildItem -LiteralPath $licenses -Force)) {
    if ($file.PSIsContainer -or $file.Name -notin $allowed) { throw "Unexpected installer license resource: $($file.FullName)" }
}

$exe = Join-Path $vendor 'ffmpeg.exe'
$list = (& $exe -nostdin -hide_banner -encoders) -join "`n"
if ($LASTEXITCODE -ne 0) { throw 'FFmpeg encoder probe failed.' }
foreach ($encoder in $ff.encoders) {
    if ($list -notmatch ('(?m)^\s*V\S{5}\s+' + [regex]::Escape($encoder) + '\s')) { throw "Missing FFmpeg encoder: $encoder" }
}
Write-Host "Staged FFmpeg $($codec.binary.version) ($($codec.binary.license)): $($ff.encoders -join ', '); SHA-256 $($codec.binary.sha256)"
if (!$BundleTools) { return }

$tools = Join-Path $repo 'src-tauri\target\.tauri'
[void][IO.Directory]::CreateDirectory($tools)
$nsisZip = Get-PinnedInput $lock.nsis
$plugin = Get-PinnedInput $lock.nsisPlugin
$bootstrapper = Get-PinnedInput $lock.webview2
$temp = New-TempDir
try {
    [IO.Compression.ZipFile]::ExtractToDirectory($nsisZip, $temp)
    $source = Join-Path $temp "nsis-$($lock.nsis.version)"
    $pluginDir = Join-Path $source 'Plugins\x86-unicode\additional'
    [void][IO.Directory]::CreateDirectory($pluginDir)
    [IO.File]::Copy($plugin, (Join-Path $pluginDir 'nsis_tauri_utils.dll'))
    $nsis = Join-Path $tools 'NSIS'
    if (Test-Path -LiteralPath $nsis) {
        $expected = @(Get-ChildItem -LiteralPath $source -File -Recurse -Force)
        if (@(Get-ChildItem -LiteralPath $nsis -File -Recurse -Force).Count -ne $expected.Count) {
            throw "Unexpected files in the generated NSIS cache. Remove $nsis and rerun."
        }
        foreach ($file in $expected) {
            Assert-Hash (Join-Path $nsis $file.FullName.Substring($source.Length + 1)) (Get-FileHash -LiteralPath $file.FullName).Hash
        }
    } else { Copy-Item -LiteralPath $source -Destination $nsis -Recurse }
    Copy-UnlessEqual $bootstrapper (Join-Path $tools 'MicrosoftEdgeWebview2Setup.exe')
    Assert-Hash (Join-Path $tools 'MicrosoftEdgeWebview2Setup.exe') $lock.webview2.sha256
} finally { Remove-Item -LiteralPath $temp -Recurse -Force }
Write-Host "Prepared NSIS $($lock.nsis.version) and WebView2 bootstrapper $($lock.webview2.version) in $tools"
