<#
.SYNOPSIS
    Deploy, sign, and register the Orca Drop Windows Sparse Package (ShareTarget).
.DESCRIPTION
    Copies the compiled release binary (orca-drop.exe) and Assets/ into a stable local
    install directory (default: %LOCALAPPDATA%\OrcaDrop\app), locates MakeAppx.exe and
    SignTool.exe from the newest installed Windows 10/11 SDK, creates or reuses a local
    self-signed code-signing certificate, trusts it in LocalMachine\TrustedPeople,
    packs and signs the Sparse MSIX, and registers it with Add-AppxPackage -ExternalLocation.
.PARAMETER SourceExe
    Path to the compiled release binary (defaults to ..\target\release\orca-drop.exe).
.PARAMETER InstallDir
    Stable local deployment directory used as ExternalLocation (defaults to %LOCALAPPDATA%\OrcaDrop\app).
.PARAMETER OutputDir
    Directory where OrcaDrop.msix and OrcaDropDev.cer are generated (defaults to ..\dist).
.PARAMETER CertSubject
    Certificate subject matching AppxManifest.xml Publisher (default: CN=OrcaDropDev).
.PARAMETER DryRun
    Validate tools, manifest, and paths without copying files or modifying certificates/Appx registrations.
#>
[CmdletBinding()]
param(
    [string]$SourceExe = "",
    [string]$InstallDir = "",
    [string]$OutputDir = "",
    [string]$CertSubject = "CN=OrcaDropDev",
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot = Split-Path -Parent $scriptDir

if ([string]::IsNullOrWhiteSpace($SourceExe)) {
    $SourceExe = Join-Path $repoRoot "target\release\orca-drop.exe"
}
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $InstallDir = Join-Path $env:LOCALAPPDATA "OrcaDrop\app"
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

if (-not (Test-Path $manifestPath)) {
    throw "Missing manifest: $manifestPath"
}
if (-not (Test-Path $assetsDir)) {
    throw "Missing assets directory: $assetsDir"
}

[xml]$manifestXml = Get-Content -Path $manifestPath -Encoding UTF8
$manifestPublisher = $manifestXml.Package.Identity.Publisher
$manifestDisplayName = $manifestXml.Package.Properties.DisplayName
$manifestPackageName = $manifestXml.Package.Identity.Name

if ($manifestPublisher -ne $CertSubject) {
    throw "CertSubject '$CertSubject' does not match AppxManifest.xml Publisher '$manifestPublisher'."
}

Write-Host "Orca Drop Sparse Package Installer"
Write-Host "  PackageName : $manifestPackageName"
Write-Host "  DisplayName : $manifestDisplayName"
Write-Host "  Publisher   : $manifestPublisher"
Write-Host "  MakeAppx    : $makeAppx"
Write-Host "  SignTool    : $signTool"
Write-Host "  SourceExe   : $SourceExe"
Write-Host "  InstallDir  : $InstallDir"
Write-Host "  OutputDir   : $OutputDir"

if (-not (Test-Path $SourceExe)) {
    $msg = "Compiled binary not found at '$SourceExe'. Run 'cargo build --release' first."
    if ($DryRun) {
        Write-Warning $msg
    } else {
        throw $msg
    }
}

$msixPath = Join-Path $OutputDir "OrcaDrop.msix"
$cerPath = Join-Path $OutputDir "OrcaDropDev.cer"

if ($DryRun) {
    $installed = @(Get-AppxPackage -Name $manifestPackageName -ErrorAction SilentlyContinue)
    Write-Host ""
    Write-Host "[DryRun] Planned steps (no files or system stores modified):"
    Write-Host "  1. Deploy '$SourceExe' and '$assetsDir' -> '$InstallDir'"
    Write-Host "  2. Stage AppxManifest.xml + Assets and run: `"$makeAppx`" pack /d <staging> /p `"$msixPath`" /nv /o"
    Write-Host "  3. Find or create self-signed cert '$CertSubject' in Cert:\CurrentUser\My"
    Write-Host "  4. Ensure cert is trusted in Cert:\LocalMachine\TrustedPeople (requires Administrator once)"
    Write-Host "  5. Sign package: `"$signTool`" sign /fd SHA256 /sha1 <thumbprint> `"$msixPath`""
    if ($installed.Count -gt 0) {
        Write-Host "  6. Upgrade existing registration ($($installed[0].PackageFullName)) -> Add-AppxPackage -ExternalLocation `"$InstallDir`""
    } else {
        Write-Host "  6. Register Sparse Package: Add-AppxPackage -Path `"$msixPath`" -ExternalLocation `"$InstallDir`""
    }
    exit 0
}

# 1. Deploy release binary + Assets into fixed InstallDir
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

$deployedExe = Join-Path $InstallDir "orca-drop.exe"
$deployedAssets = Join-Path $InstallDir "Assets"
Write-Host "Deploying binary and assets to '$InstallDir'..."
Copy-Item -Path $SourceExe -Destination $deployedExe -Force
if (Test-Path $deployedAssets) {
    Remove-Item -Path $deployedAssets -Recurse -Force
}
Copy-Item -Path $assetsDir -Destination $deployedAssets -Recurse -Force

# 2. Stage manifest + Assets cleanly for MakeAppx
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

# 3. Reuse or create local self-signed code-signing certificate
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

# 4. Ensure certificate is trusted in LocalMachine\TrustedPeople
$alreadyTrusted = Get-ChildItem -Path "Cert:\LocalMachine\TrustedPeople" -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $cert.Thumbprint }

if (-not $alreadyTrusted) {
    if (-not (Test-IsAdministrator)) {
        throw @"
The local signing certificate ($($cert.Thumbprint)) is not yet trusted in Cert:\LocalMachine\TrustedPeople.
Please re-run this script in an elevated (Administrator) PowerShell once so Windows allows Add-AppxPackage:
  powershell -ExecutionPolicy Bypass -File "$PSCommandPath"
"@
    }
    Write-Host "Trusting self-signed certificate in Cert:\LocalMachine\TrustedPeople..."
    Import-Certificate -FilePath $cerPath -CertStoreLocation "Cert:\LocalMachine\TrustedPeople" | Out-Null
}

# 5. Sign MSIX
Write-Host "Signing Sparse MSIX with SHA256..."
& $signTool sign /fd SHA256 /sha1 $cert.Thumbprint $msixPath
if ($LASTEXITCODE -ne 0) {
    throw "SignTool sign failed with exit code $LASTEXITCODE"
}

# 6. Register or upgrade Sparse Package
$existing = @(Get-AppxPackage -Name $manifestPackageName -ErrorAction SilentlyContinue)
if ($existing.Count -gt 0) {
    foreach ($pkg in $existing) {
        Write-Host "Removing previous registration: $($pkg.PackageFullName)"
        Remove-AppxPackage -Package $pkg.PackageFullName
    }
}

Write-Host "Registering Sparse Package with ExternalLocation '$InstallDir'..."
Add-AppxPackage -Path $msixPath -ExternalLocation $InstallDir
Write-Host "Installed Orca Drop Sparse Package successfully."
