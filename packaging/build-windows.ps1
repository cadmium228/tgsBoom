#requires -Version 5.1
[CmdletBinding()]
param([switch]$Offline, [switch]$CollectOnly)

$ErrorActionPreference = 'Stop'

function Get-NsisGuiHash($path) {
    # The pinned Tauri CLI patches only the first bundle token, then restores the original PE.
    $bytes = [IO.File]::ReadAllBytes($path)
    $ascii = [Text.Encoding]::ASCII
    $offset = $ascii.GetString($bytes).IndexOf('__TAURI_BUNDLE_TYPE_VAR_UNK', [StringComparison]::Ordinal)
    if ($offset -lt 0) { throw "Missing Tauri bundle marker in $path" }
    $ascii.GetBytes('__TAURI_BUNDLE_TYPE_VAR_NSS').CopyTo($bytes, $offset)
    $sha256 = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($sha256.ComputeHash($bytes)).Replace('-', '') }
    finally { $sha256.Dispose() }
}

$repo = Split-Path -Parent $PSScriptRoot
$target = Join-Path $repo 'src-tauri\target'
$release = Join-Path $target 'release'
$vendor = Join-Path $repo 'src-tauri\vendor'
$lock = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'windows-inputs.json') | ConvertFrom-Json
$codec = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'codec\codec-release.json') | ConvertFrom-Json
$dist = Join-Path $repo 'dist'
$sourceZip = Join-Path $dist $codec.source_zip
$config = Get-Content -Raw -LiteralPath (Join-Path $repo 'src-tauri\tauri.conf.json') | ConvertFrom-Json
if ($config.version -ne '3.1.0' -or $config.productName -ne 'tgsBoom' -or
    $config.bundle.windows.nsis.installMode -ne 'currentUser' -or $config.bundle.windows.webviewInstallMode.type -ne 'embedBootstrapper') {
    throw 'Expected tgsBoom 3.1.0 with per-user NSIS and embedded WebView2 bootstrapper.'
}
$seven = (Get-Command 7z.exe -ErrorAction SilentlyContinue).Source
if (!$seven) { $seven = Join-Path $env:ProgramFiles '7-Zip\7z.exe' }
if (!(Test-Path -LiteralPath $seven -PathType Leaf)) { throw '7-Zip is required to verify the NSIS payload without installing it.' }
$hostInfo = @(& rustc.exe -vV)
if ($LASTEXITCODE -ne 0 -or $hostInfo -notcontains 'host: x86_64-pc-windows-msvc') { throw 'Use a native x86_64-pc-windows-msvc Rust toolchain.' }
if ($env:CARGO_BUILD_TARGET) { throw 'Unset CARGO_BUILD_TARGET: this script builds for the native x64 MSVC host.' }
$bundle = Join-Path $release 'bundle\nsis\tgsBoom_3.1.0_x64-setup.exe'
$cli = Join-Path $repo 'node_modules\.bin\tauri.cmd'
$previousTarget = $env:CARGO_TARGET_DIR
Push-Location -LiteralPath $repo
try {
    $env:CARGO_TARGET_DIR = $target
    if (!(Test-Path -LiteralPath $cli)) {
        $npmArgs = @('ci', '--ignore-scripts', '--include=dev', '--include=optional', '--no-audit', '--no-fund')
        if ($Offline) { $npmArgs += '--offline' } else { $npmArgs += '--prefer-offline' }
        & npm.cmd @npmArgs
        if ($LASTEXITCODE -ne 0) { throw 'npm ci failed; keep the checked-in package-lock.json.' }
    }
    $cliVersion = & $cli --version
    if ($LASTEXITCODE -ne 0 -or $cliVersion -ne 'tauri-cli 2.12.4') { throw 'Expected local tauri-cli 2.12.4. Restore it with npm ci --ignore-scripts.' }
    & (Join-Path $PSScriptRoot 'prepare-windows.ps1') -Offline:$Offline -BundleTools
    $expectedSource = $lock.ffmpeg.sourceSha256
    if ($expectedSource -notmatch '^[0-9a-f]{64}$') { throw 'Missing SHA-256 pin for the corresponding FFmpeg source ZIP.' }
    [void][IO.Directory]::CreateDirectory($dist)
    if (!(Test-Path -LiteralPath $sourceZip -PathType Leaf)) {
        if ($Offline) { throw "Offline build requires the matching source ZIP: $sourceZip" }
        $work = Join-Path ([IO.Path]::GetTempPath()) ('tgsBoom-source-' + [guid]::NewGuid())
        try {
            & python.exe -I (Join-Path $PSScriptRoot 'codec\make-source.py') $work
            if ($LASTEXITCODE -ne 0) { throw 'Could not assemble the corresponding FFmpeg source.' }
            $generated = Join-Path $work $codec.source_zip
            if ((Get-FileHash -LiteralPath $generated).Hash -ne $expectedSource) { throw 'Generated FFmpeg source ZIP failed SHA-256 verification.' }
            [IO.File]::Copy($generated, $sourceZip, $false)
        } finally { if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force } }
    }
    if ((Get-FileHash -LiteralPath $sourceZip).Hash -ne $expectedSource) { throw "Wrong corresponding source ZIP: $sourceZip" }
    if (!$CollectOnly) {
        $argsBuild = @('build', '--bundles', 'nsis', '--config', (Join-Path $PSScriptRoot 'windows-bundle.json'), '--', '--locked')
        if ($Offline) { $argsBuild += '--offline' }
        $started = [DateTime]::UtcNow
        & $cli @argsBuild
        if ($LASTEXITCODE -ne 0) { throw "Tauri build failed ($LASTEXITCODE); no artifact collected." }
        if ((Get-Item -LiteralPath $bundle).LastWriteTimeUtc -lt $started.AddSeconds(-2)) { throw 'Tauri did not produce a new native x64 NSIS installer.' }
    }
    if (!(Test-Path -LiteralPath $bundle -PathType Leaf)) { throw "Missing native x64 NSIS installer: $bundle" }

    $members = [ordered]@{
        'tgsBoom.exe' = (Join-Path $release 'tgsBoom.exe')
        'tgsBoom-CLI.exe' = (Join-Path $release 'tgsBoom-CLI.exe')
        'tools\ffmpeg.exe' = (Join-Path $vendor 'ffmpeg.exe')
    }
    foreach ($file in (Get-ChildItem -LiteralPath (Join-Path $vendor 'licenses') -File)) { $members["licenses\$($file.Name)"] = $file.FullName }
    $hashes = [ordered]@{}
    $cliName = 'tgsBoom-3.1.0-windows-x64-cli.zip'
    $cliOut = Join-Path $dist $cliName
    $inspect = Join-Path ([IO.Path]::GetTempPath()) ('tgsBoom-inspect-' + [guid]::NewGuid())
    [void](New-Item -ItemType Directory -Path $inspect)
    try {
        & $seven x -y -bso0 -bsp0 "-o$inspect" -- $bundle
        if ($LASTEXITCODE -ne 0) { throw '7-Zip could not inspect the installer.' }
        foreach ($member in $members.Keys) {
            $actual = (Get-FileHash -LiteralPath (Join-Path $inspect $member)).Hash.ToLowerInvariant()
            $expected = if ($member -eq 'tgsBoom.exe') { Get-NsisGuiHash $members[$member] } else { (Get-FileHash -LiteralPath $members[$member]).Hash }
            if ($actual -ne $expected) { throw "Installer payload differs from the build input: $member" }
            $hashes[$member] = $actual
        }
        $bootstrap = @(Get-ChildItem -LiteralPath $inspect -Recurse -File -Filter MicrosoftEdgeWebview2Setup.exe)
        if ($bootstrap.Count -ne 1 -or (Get-FileHash -LiteralPath $bootstrap[0].FullName).Hash -ne $lock.webview2.sha256) { throw 'Installer does not contain the pinned WebView2 bootstrapper.' }

        $cliFiles = [ordered]@{
            'README.txt' = (Join-Path $PSScriptRoot 'cli-readme.txt')
            'MicrosoftEdgeWebview2Setup.exe' = $bootstrap[0].FullName
        }
        foreach ($member in $members.Keys) {
            if ($member -ne 'tgsBoom.exe') { $cliFiles[$member.Replace('\', '/')] = Join-Path $inspect $member }
        }
        $packed = Join-Path $inspect $cliName
        $zip = [IO.Compression.ZipFile]::Open($packed, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($nameInZip in $cliFiles.Keys) {
                $entry = $zip.CreateEntry($nameInZip, [IO.Compression.CompressionLevel]::Optimal)
                $entry.LastWriteTime = [DateTimeOffset]'1980-01-01T00:00:00+00:00'
                $entryStream = $entry.Open()
                try {
                    $file = [IO.File]::OpenRead($cliFiles[$nameInZip])
                    try { $file.CopyTo($entryStream) } finally { $file.Dispose() }
                } finally { $entryStream.Dispose() }
            }
        } finally { $zip.Dispose() }
        [IO.File]::Copy($packed, $cliOut, $true)
    } finally { Remove-Item -LiteralPath $inspect -Recurse -Force }

    $name = 'tgsBoom-3.1.0-windows-x64-setup.exe'
    $out = Join-Path $dist $name
    [IO.File]::Copy($bundle, $out, $true)
    $sha = (Get-FileHash -LiteralPath $out).Hash.ToLowerInvariant()
    if ($sha -ne (Get-FileHash -LiteralPath $bundle).Hash) { throw 'Installer copy failed verification.' }
    $cliSha = (Get-FileHash -LiteralPath $cliOut).Hash.ToLowerInvariant()
    [IO.File]::WriteAllText("$out.sha256", "$sha  $name`n")
    [IO.File]::WriteAllText("$cliOut.sha256", "$cliSha  $cliName`n")
    [IO.File]::WriteAllText("$sourceZip.sha256", "$expectedSource  $($codec.source_zip)`n")
    $inputs = [ordered]@{}
    foreach ($path in @('package-lock.json', 'src-tauri/Cargo.lock', 'src-tauri/tauri.conf.json', 'packaging/windows-bundle.json', 'packaging/windows-inputs.json', 'packaging/codec/codec-release.json')) {
        $inputs[$path] = (Get-FileHash -LiteralPath (Join-Path $repo $path)).Hash.ToLowerInvariant()
    }
    $report = [ordered]@{
        installer = $name; bytes = (Get-Item -LiteralPath $out).Length; sha256 = $sha
        portableCli = [ordered]@{ file = $cliName; bytes = (Get-Item -LiteralPath $cliOut).Length; sha256 = $cliSha }
        target = 'x86_64-pc-windows-msvc'; collectOnly = [bool]$CollectOnly
        rustc = $hostInfo[0]; node = (& node.exe --version); npm = (& npm.cmd --version); tauriCli = $cliVersion
        nsis = $lock.nsis.version; webview2Bootstrapper = $lock.webview2; ffmpeg = $codec.binary
        ffmpegSource = [ordered]@{ file = $codec.source_zip; sha256 = $expectedSource; bytes = (Get-Item -LiteralPath $sourceZip).Length }
        buildInputSha256 = $inputs; installedPayloadSha256 = $hashes
    }
    [IO.File]::WriteAllText((Join-Path $dist 'tgsBoom-3.1.0-windows-x64-build.json'), ($report | ConvertTo-Json -Depth 5) + "`n")
    Write-Host "$out`nSHA-256 $sha`nFFmpeg corresponding source: $sourceZip`nSHA-256 $expectedSource"
} finally {
    $env:CARGO_TARGET_DIR = $previousTarget
    Pop-Location
}
