<#
.SYNOPSIS
    Signs one Windows program file, or does nothing when signing is not set up.

.DESCRIPTION
    Every signed file of a release goes through this script. It needs
    WINDOWS_CERTIFICATE_THUMBPRINT, the SHA-1 thumbprint of a code signing
    certificate in the current user's store, and signtool from the Windows SDK.
    A cloud certificate such as Certum's appears in the store once SimplySign
    Desktop is logged in. Without the variable the script changes nothing.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File rust\scripts\sign-windows.ps1 app.exe
#>
param([Parameter(Mandatory = $true)][string]$Path)
$ErrorActionPreference = 'Stop'

$thumbprint = $env:WINDOWS_CERTIFICATE_THUMBPRINT
if (-not $thumbprint) { exit 0 }

$signtool = (Get-Command signtool.exe -ErrorAction SilentlyContinue).Source
if (-not $signtool) {
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin\10.*\x64\signtool.exe'
    $signtool = Get-ChildItem $kits -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } |
        Select-Object -Last 1 -ExpandProperty FullName
}
if (-not $signtool) { throw 'signtool.exe was not found; install the Windows SDK.' }

# The timestamp keeps the signature valid after the certificate expires.
& $signtool sign /sha1 $thumbprint /fd sha256 /tr http://time.certum.pl /td sha256 /d Neutrafi $Path
if ($LASTEXITCODE -ne 0) { throw "signtool failed with exit code $LASTEXITCODE for $Path" }
