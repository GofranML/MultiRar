param([string]$InstDir = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = "SilentlyContinue"
$cer = Join-Path $PSScriptRoot "MultiRarShell.cer"
$msix = Join-Path $PSScriptRoot "MultiRarShell.msix"

Get-AppxPackage -Name "MultiRar.ShellExtension" | Remove-AppxPackage

if ((Test-Path $cer) -and (Test-Path $msix)) {
    $thumb = (New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($cer)).Thumbprint
    $trusted = Get-ChildItem "Cert:\LocalMachine\TrustedPeople" | Where-Object { $_.Thumbprint -eq $thumb }
    if (-not $trusted) {
        $esc = $cer.Replace("'", "''")
        Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList @(
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Import-Certificate -FilePath '$esc' -CertStoreLocation 'Cert:\LocalMachine\TrustedPeople' | Out-Null"
        )
    }
    Add-AppxPackage -Path $msix -ExternalLocation $InstDir
}

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class MultiRarShellNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@
[MultiRarShellNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
& ie4uinit.exe -show
