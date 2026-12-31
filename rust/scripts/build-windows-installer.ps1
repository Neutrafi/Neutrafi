<#
.SYNOPSIS
    Builds the Windows installer: the effect DLL, the UI, then the NSIS installer.

.DESCRIPTION
    Run on Windows from any folder, with Rust, Node.js (dependencies already
    installed in rust/ui) and the Tauri prerequisites. Steps:
      1. cargo build -p nf-windows-effect --release  (produces NeutrafiEffect.dll)
      2. copy the DLL to rust/apps/desktop/effect/NeutrafiEffect.dll (gitignored)
      3. npm run build in rust/ui
      4. tauri build with tauri.windows.installer.conf.json (NSIS only)

    Every program file is signed when sign-windows.ps1 has a certificate:
    the effect DLL, the app, the uninstaller and the installer. -Release also
    puts the licence texts into the app (needs cargo-about, see
    scripts/licences.py) and, with TAURI_SIGNING_PRIVATE_KEY set, signs the
    installer for the updater. -Stage splits compiling from bundling, so a
    release can give the signing secrets to the second step only.

    Plain `cargo check` and CI do not run this script, so they compile without the DLL.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1
#>
param(
    [switch]$Release,
    [ValidateSet('all', 'build', 'bundle')][string]$Stage = 'all'
)
$ErrorActionPreference = 'Stop'

$rust = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $rust 'apps\desktop'
$ui = Join-Path $rust 'ui'
$dllSource = Join-Path $rust 'target\release\NeutrafiEffect.dll'
$dllStaged = Join-Path $desktop 'effect\NeutrafiEffect.dll'
$sign = Join-Path $PSScriptRoot 'sign-windows.ps1'

function Invoke-Checked([string]$what, [scriptblock]$command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "$what failed with exit code $LASTEXITCODE" }
}

$config = @('--config', 'tauri.windows.installer.conf.json')
if ($Release) { $config += @('--config', 'tauri.release.conf.json') }
$overrides = @{}
if ($env:WINDOWS_CERTIFICATE_THUMBPRINT) {
    $overrides.windows = @{ signCommand = @{
        cmd  = 'powershell'
        args = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $sign, '%1')
    } }
}
if ($Release -and $env:TAURI_SIGNING_PRIVATE_KEY) { $overrides.createUpdaterArtifacts = $true }
if ($overrides.Count) {
    # A file, because Windows PowerShell drops the quotes of JSON in an argument.
    $file = Join-Path ([IO.Path]::GetTempPath()) 'neutrafi-release.conf.json'
    [IO.File]::WriteAllText($file, (@{ bundle = $overrides } | ConvertTo-Json -Depth 5))
    $config += @('--config', $file)
}
$tauri = Join-Path $ui 'node_modules\.bin\tauri.cmd'
if (-not (Test-Path $tauri)) { throw "Tauri CLI not found at $tauri; run npm ci in rust/ui first." }

if ($Stage -ne 'bundle') {
    # A crash report on Windows holds offsets, and the PDB names them. The
    # installer does not carry it; release.py packs it beside the release.
    $env:CARGO_PROFILE_RELEASE_STRIP = 'none'
    $env:CARGO_PROFILE_RELEASE_DEBUG = 'line-tables-only'

    Push-Location $rust
    try {
        Invoke-Checked 'cargo build -p nf-windows-effect' { cargo build -p nf-windows-effect --release --locked }
        if (-not (Test-Path $dllSource)) {
            throw "cargo built nf-windows-effect but $dllSource is missing; the crate must set its lib name to NeutrafiEffect."
        }
        if ($Release) {
            $target = (rustc -vV | Select-String '^host: (.+)$').Matches.Groups[1].Value
            Invoke-Checked 'licences.py' {
                python -I scripts\licences.py --target $target --out apps\desktop\licences\licences.txt
            }
        }
    } finally {
        Pop-Location
    }

    New-Item -ItemType Directory -Force -Path (Split-Path $dllStaged) | Out-Null
    Copy-Item -Force -Path $dllSource -Destination $dllStaged
}

Push-Location $desktop
try {
    if ($Stage -ne 'bundle') {
        # tauri build runs `npm run build` in rust/ui first.
        Invoke-Checked 'tauri build' { & $tauri build --no-bundle @config }
    }
    if ($Stage -ne 'build') {
        & $sign $dllStaged
        Invoke-Checked 'tauri bundle' { & $tauri bundle --bundles nsis @config }
    }
} finally {
    Pop-Location
}

if ($Stage -ne 'build') { Write-Host "Installer written under $(Join-Path $rust 'target\release\bundle\nsis')" }
