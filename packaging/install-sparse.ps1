<#
.SYNOPSIS
    Build, sign, and register the Orca Drop Windows Sparse Package (ShareTarget).
.DESCRIPTION
    Automatically locates MakeAppx.exe and SignTool.exe from the newest installed
    Windows 10/11 SDK, creates or reuses a local self-signed code-signing certificate,
    packs the Sparse MSIX from packaging\AppxManifest.xml + Assets, signs it, and
    registers it with Add-AppxPackage -ExternalLocation.
.PARAMETER ExternalLocation
    Directory containing the compiled orca-drop.exe (defaults to ..\target\release).
.PARAMETER OutputDir
    Directory where the generated .msix and exported .cer are written (defaults to ..\dist).
.PARAMETER CertSubject
    Certificate subject matching AppxManifest.xml Publisher (default: CN=OrcaDropDev).
.PARAMETER DryRun
    Validate tools, paths, and manifest without modifying the certificate store or Appx registration.
#>
[CmdletBinding()]
param(
    [string]$ExternalLocation = "",
    [string]$OutputDir = "",
    [string]$CertSubject = "CN=OrcaDropDev",
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir

if ([string]::IsNullOrWhiteSpace($ExternalLocation)) {
    $ExternalLocation = Join-Path $repoRoot "target\release"
}
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $repoRoot "dist"
}

function Find-WindowsSdkTool {
    param([Parameter(Mandatory = $true)][string]$ToolName)

    $kitBins = @(
        "${env:ProgramFiles(x86)}\Windows Kits\10\bin",
        "${env:ProgramFiles}\Windows Kits\10\bin"
    )

    foreach ($kitBin in $kitBins) {
        if (-not (Test-Path $kitBin)) { continue }
        $candidates = Get-ChildItem -Path $kitBin -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
            Sort-Object { [version]$_.Name } -Descending

        foreach ($verDir in $candidates) {
            $toolPath = Join-Path $verDir.FullName "x64\$ToolName"
            if (Test-Path $toolPath) {
                return $toolPath
            }
        }
    }

    $fromPath = Get-Command $ToolName -ErrorAction SilentlyContinue
    if ($fromPath) {
        return $fromPath.Source
    }

    throw "Unable to locate $ToolName. Please install Windows 10/11 SDK (10.0.19041.0 or newer)."
}

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

$makeAppx = Find-WindowsSdkTool -ToolName "makeappx.exe"
$signTool = Find-WindowsSdkTool -ToolName "signtool.exe"
$manifestPath = Join-Path $scriptDir "AppxManifest.xml"
$assetsDir = Join-Path $scriptDir "Assets"
$exePath = Join-Path $ExternalLocation "orca-drop.exe"

if (-not (Test-Path $manifestPath)) {
    throw "Missing manifest: $manifestPath"
}
if (-not (Test-Path $assetsDir)) {
    throw "Missing assets directory: $assetsDir"
}

[xml]$manifestXml = Get-Content -Path $manifestPath -Encoding UTF8
$manifestPublisher = $manifestXml.Package.Identity.Publisher
$manifestDisplayName = $manifestXml.Package.Properties.DisplayName

if ($manifestPublisher -ne $CertSubject) {
    throw "CertSubject '$CertSubject' does not match AppxManifest.xml Publisher '$manifestPublisher'."
}

Write-Host "Orca Drop Sparse Package Installer"
Write-Host "  DisplayName      : $manifestDisplayName"
Write-Host "  Publisher        : $manifestPublisher"
Write-Host "  MakeAppx         : $makeAppx"
Write-Host "  SignTool         : $signTool"
Write-Host "  ExternalLocation : $ExternalLocation"
Write-Host "  OutputDir        : $OutputDir"

if (-not (Test-Path $exePath)) {
    $msg = "Compiled binary not found at '$exePath'. Run 'cargo build --release' first."
    if ($DryRun) {
        Write-Warning $msg
    } else {
        throw $msg
    }
}

$msixPath = Join-Path $OutputDir "OrcaDrop.msix"
$cerPath = Join-Path $OutputDir "OrcaDropDev.cer"

if ($DryRun) {
    Write-Host ""
    Write-Host "[DryRun] Planned steps (no system changes performed):"
    Write-Host "  1. Stage AppxManifest.xml + Assets and run: `"$makeAppx`" pack /d <staging> /p `"$msixPath`" /nv /o"
    Write-Host "  2. Find or create self-signed cert '$CertSubject' in Cert:\CurrentUser\My"
    Write-Host "  3. Trust cert in Cert:\LocalMachine\TrustedPeople (requires Administrator if not already trusted)"
    Write-Host "  4. Sign package: `"$signTool`" sign /fd SHA256 /sha1 <thumbprint> `"$msixPath`""
    Write-Host "  5. Register Sparse Package: Add-AppxPackage -Path `"$msixPath`" -ExternalLocation `"$ExternalLocation`""
    exit 0
}

New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

# 1. Stage manifest + Assets cleanly for MakeAppx
$stagingDir = Join-Path ([System.IO.Path]::GetTempPath()) ("orca-drop-sparse-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null
try {
    Copy-Item -Path $manifestPath -Destination (Join-Path $stagingDir "AppxManifest.xml") -Force
    Copy-Item -Path $assetsDir -Destination (Join-Path $stagingDir "Assets") -Recurse -Force

    Write-Host "Packing Sparse MSIX..."
    & $makeAppx pack /d $stagingDir /p $msixPath /nv /o
    if ($LASTEXITCODE -ne 0) {
        throw "MakeAppx pack failed with exit code $LASTEXITCODE"
    }
} finally {
    Remove-Item -Path $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
}

# 2. Reuse or create local self-signed code signing certificate
$cert = Get-ChildItem -Path "Cert:\CurrentUser\My" |
    Where-Object { $_.Subject -eq $CertSubject -and $_.HasPrivateKey -and $_.NotAfter -gt (Get-Date).AddDays(7) } |
    Sort-Object NotAfter -Descending |
    Select-Object -First 1

if (-not $cert) {
    Write-Host "Creating local self-signed code-signing certificate ($CertSubject)..."
    $cert = New-SelfSignedCertificate `
        -Type Custom `
        -Subject $CertSubject `
        -KeyUsage DigitalSignature `
        -FriendlyName "Orca Drop Local Dev Signing" `
        -CertStoreLocation "Cert:\CurrentUser\My" `
        -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
}

Export-Certificate -Cert $cert -FilePath $cerPath -Force | Out-Null

# 3. Ensure certificate is trusted in LocalMachine\TrustedPeople
$alreadyTrusted = Get-ChildItem -Path "Cert:\LocalMachine\TrustedPeople" -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $cert.Thumbprint }

if (-not $alreadyTrusted) {
    if (-not (Test-IsAdministrator)) {
        throw @"
The local signing certificate ($($cert.Thumbprint)) is not yet trusted in Cert:\LocalMachine\TrustedPeople.
Please re-run this script in an elevated (Administrator) PowerShell once so Windows allows Add-AppxPackage:
  Import-Certificate -FilePath "$cerPath" -CertStoreLocation Cert:\LocalMachine\TrustedPeople
"@
    }
    Write-Host "Trusting self-signed certificate in Cert:\LocalMachine\TrustedPeople..."
    Import-Certificate -FilePath $cerPath -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" | Out-Null
}

# 4. Sign MSIX
Write-Host "Signing Sparse MSIX with SHA256..."
& $signTool sign /fd SHA256 /sha1 $cert.Thumbprint $msixPath
if ($LASTEXITCODE -ne 0) {
    throw "SignTool sign failed with exit code $LASTEXITCODE"
}

# 5. Register Sparse Package
Write-Host "Registering Sparse Package..."
$existing = Get-AppxPackage -Name "OrcaDrop" -ErrorAction SilentlyContinue
if ($existing) {
    Write-Host "Removing previous OrcaDrop package registration..."
    $existing | Remove-AppxPackage
}

Add-AppxPackage -Path $msixPath -ExternalLocation $ExternalLocation
Write-Host "Installed Orca Drop Sparse Package successfully."
