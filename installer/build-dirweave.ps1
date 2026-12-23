[CmdletBinding()]
param([string]$MakeNsis, [string]$OutputDir, [switch]$Release)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (!$MakeNsis) {
    $cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue
    $MakeNsis = @($cmd.Source, "$env:LOCALAPPDATA\tauri\NSIS\makensis.exe", "${env:ProgramFiles(x86)}\NSIS\makensis.exe", "$env:ProgramFiles\NSIS\makensis.exe") |
        Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
}
if (!$MakeNsis) { throw 'Provide the path to NSIS 3 makensis.exe using -MakeNsis.' }
if (!$OutputDir) { $OutputDir = Join-Path $root 'target' }
$OutputDir = [IO.Directory]::CreateDirectory($OutputDir).FullName
$oldVersion = $env:ARKE_VERSION
$oldChannel = $env:ARKE_CHANNEL
$oldBundle = $env:DIRWEAVE_WINMERGE
Push-Location $root
try {
    $manifest = Get-Content crates/app/Cargo.toml -Raw -Encoding UTF8
    if ($manifest -notmatch '(?m)^version = "(\d+\.\d+\.\d+)(?:-beta\.(\d+))?"') { throw 'Expected an explicit DirWeave stable or beta version.' }
    $base = $Matches[1]
    $beta = $Matches[2]
    $version = $label = $base
    $fileVersion = "$base.0"
    # Stable sorts above every beta of the same triple, and below the next patch.
    $order = "$base.65535"
    $env:ARKE_CHANNEL = 'stable'
    if ($beta) {
        if ([int]$beta -notin 1..65534) { throw 'Invalid beta number.' }
        $version = "$base-beta.$beta"
        $label = "$base Beta $beta"
        $fileVersion = $order = "$base.$beta"
        $env:ARKE_CHANNEL = 'beta'
    }
    if ($Release -and ($beta -or !(Test-Path "$PSScriptRoot\dirweave.pub" -PathType Leaf))) { throw 'Stable publishing requires installer/dirweave.pub and a stable version.' }
    if ($Release -and (Get-ChildItem -LiteralPath $OutputDir -Force)) { throw 'Release output directory must be empty.' }
    $env:ARKE_VERSION = $version
    $setup = Join-Path $OutputDir "DirWeave-$version-x64-Setup.exe"
    $portable = Join-Path $OutputDir "DirWeave-$version-x64-Portable.exe"
    if ((Test-Path -LiteralPath $setup) -or (Test-Path -LiteralPath $portable)) { throw 'Output already exists; use a new -OutputDir.' }
    python -I -X utf8 "$PSScriptRoot\winmerge.py"
    if ($LASTEXITCODE) { throw 'Verified WinMerge binary and matching sources are required.' }
    $env:DIRWEAVE_WINMERGE = '1'
    $buildDir = Join-Path $root 'target/dirweave-dev'
    if ($Release) {
        $buildDir = Join-Path $root "target/dirweave-dist-$version"
        # Never replace a previous candidate or a running portable executable.
        New-Item -ItemType Directory -Path $buildDir -ErrorAction Stop | Out-Null
    }
    cargo build --locked --offline --target-dir $buildDir --profile release-fast -p arke-app --features standalone --bin arke -j 5
    if ($LASTEXITCODE) { throw 'DirWeave build failed.' }
    $exe = Get-Item (Join-Path $buildDir 'release-fast/arke.exe')
    python -I -X utf8 "$PSScriptRoot\winmerge.py" --verify-payload $exe.FullName
    if ($LASTEXITCODE) { throw 'Missing WinMerge payload; packaging stopped before signing.' }
    $info = $exe.VersionInfo
    if ($info.ProductName -ne 'DirWeave' -or $info.ProductVersion -ne $label -or $info.FileVersion -ne $label -or $info.FilePrivatePart -ne [int]$fileVersion.Split('.')[-1]) { throw 'App metadata does not match this release.' }
    $kb = [math]::Ceiling($exe.Length / 1KB) + 256
    $tmp = Join-Path $OutputDir ([guid]::NewGuid().ToString() + '.exe')
    & $MakeNsis /V3 /INPUTCHARSET UTF8 "/DLABEL=$label" "/DFILE_VERSION=$fileVersion" "/DORDER=$order" "/DSIZE_KB=$kb" "/DPAYLOAD=$($exe.FullName)" "/DOUTPUT=$tmp" "$PSScriptRoot\dirweave.nsi"
    if ($LASTEXITCODE) { throw 'NSIS build failed.' }
    [IO.File]::Copy($exe.FullName, $portable, $false)
    [IO.File]::Move($tmp, $setup)
    if ($Release) {
        python -I -X utf8 "$PSScriptRoot\release-files.py" $version $OutputDir
        if ($LASTEXITCODE) { throw 'Release metadata or source archive failed.' }
        cargo run --locked --offline -p xtask --example dirweave_sign -- sign $version $OutputDir
        if ($LASTEXITCODE) { throw 'Signing failed. Do not publish this directory.' }
        $oldTestDir = $env:ARKE_TEST_RELEASE_DIR
        $oldTestVersion = $env:ARKE_TEST_RELEASE_VERSION
        try {
            $env:ARKE_TEST_RELEASE_DIR = $OutputDir
            $env:ARKE_TEST_RELEASE_VERSION = $version
            $verified = cargo test --locked --offline -p arke-app --features standalone --lib -j 5 -- --ignored --exact update_sig::tests::live_release_is_signed
            $verified | Write-Output
            if ($LASTEXITCODE -or !($verified -match '^test result: ok\. 1 passed; 0 failed;')) { throw 'Release verification failed or did not run. Do not publish.' }
        } finally {
            $env:ARKE_TEST_RELEASE_DIR = $oldTestDir
            $env:ARKE_TEST_RELEASE_VERSION = $oldTestVersion
        }
        python -I -X utf8 "$PSScriptRoot\winmerge.py" $OutputDir
        if ($LASTEXITCODE) { throw 'Missing matching WinMerge source package.' }
        if (@(Get-ChildItem -LiteralPath $OutputDir -File).Count -ne 15) { throw 'Unexpected release contents.' }
    }
    Get-FileHash -Algorithm SHA256 -LiteralPath $setup, $portable | Format-List
} finally {
    Pop-Location
    $env:ARKE_VERSION = $oldVersion
    $env:DIRWEAVE_WINMERGE = $oldBundle
    $env:ARKE_CHANNEL = $oldChannel
}
