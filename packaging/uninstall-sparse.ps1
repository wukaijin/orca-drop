<#
.SYNOPSIS
    Unregister the Orca Drop Windows Sparse Package (ShareTarget).
.PARAMETER PackageName
    Appx package name defined in AppxManifest.xml Identity (default: OrcaDrop).
.PARAMETER InstallDir
    Deployed binary directory to remove when -RemoveFiles is specified (defaults to %LOCALAPPDATA%\OrcaDrop\app).
.PARAMETER CertSubject
    Certificate subject to clean up when -RemoveCert is specified (default: CN=OrcaDropDev).
.PARAMETER RemoveFiles
    Also remove deployed binary/assets in InstallDir (inbox history in %LOCALAPPDATA%\OrcaDrop\inbox is preserved).
.PARAMETER RemoveCert
    Also remove matching local self-signed development certificates.
.PARAMETER DryRun
    Show what would be removed without modifying Appx registrations, files, or certificate stores.
#>
[CmdletBinding()]
param(
    [string]$PackageName = "OrcaDrop",
    [string]$InstallDir = "",
    [string]$CertSubject = "CN=OrcaDropDev",
    [switch]$RemoveFiles,
    [switch]$RemoveCert,
    [switch]$DryRun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $InstallDir = Join-Path $env:LOCALAPPDATA "OrcaDrop\app"
}

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

$packages = @(Get-AppxPackage -Name $PackageName -ErrorAction SilentlyContinue)

if ($packages.Count -eq 0) {
    Write-Host "No installed Appx package found matching '$PackageName'."
} else {
    foreach ($pkg in $packages) {
        if ($DryRun) {
            Write-Host "[DryRun] Would remove Appx package: $($pkg.PackageFullName)"
        } else {
            Write-Host "Removing Appx package: $($pkg.PackageFullName)"
            Remove-AppxPackage -Package $pkg.PackageFullName
        }
    }
}

if ($RemoveFiles) {
    if (Test-Path $InstallDir) {
        if ($DryRun) {
            Write-Host "[DryRun] Would remove deployed directory: $InstallDir"
        } else {
            Write-Host "Removing deployed directory: $InstallDir"
            Remove-Item -Path $InstallDir -Recurse -Force
        }
    } else {
        Write-Host "Deployed directory not found: $InstallDir"
    }
}

if ($RemoveCert) {
    $userCerts = @(Get-ChildItem -Path "Cert:\CurrentUser\My" -ErrorAction SilentlyContinue |
        Where-Object { $_.Subject -eq $CertSubject })
    foreach ($c in $userCerts) {
        if ($DryRun) {
            Write-Host "[DryRun] Would remove Cert:\CurrentUser\My\$($c.Thumbprint)"
        } else {
            Write-Host "Removing Cert:\CurrentUser\My\$($c.Thumbprint)"
            Remove-Item -Path "Cert:\CurrentUser\My\$($c.Thumbprint)" -Force
        }
    }

    $trustedCerts = @(Get-ChildItem -Path "Cert:\LocalMachine\TrustedPeople" -ErrorAction SilentlyContinue |
        Where-Object { $_.Subject -eq $CertSubject })
    if ($trustedCerts.Count -gt 0) {
        if ($DryRun) {
            foreach ($c in $trustedCerts) {
                Write-Host "[DryRun] Would remove Cert:\LocalMachine\TrustedPeople\$($c.Thumbprint)"
            }
        } else {
            if (-not (Test-IsAdministrator)) {
                throw "Removing certificates from Cert:\LocalMachine\TrustedPeople requires an elevated (Administrator) PowerShell."
            }
            foreach ($c in $trustedCerts) {
                Write-Host "Removing Cert:\LocalMachine\TrustedPeople\$($c.Thumbprint)"
                Remove-Item -Path "Cert:\LocalMachine\TrustedPeople\$($c.Thumbprint)" -Force
            }
        }
    }
}

Write-Host "Done."
