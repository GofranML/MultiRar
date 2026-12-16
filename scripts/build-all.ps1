$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "env.ps1")
Set-Location $Root

Write-Host "1. Building Frontend Production Bundle..."
& "C:\Program Files\nodejs\npm.cmd" --prefix frontend run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "2. Building Rust Release Binaries (MultiRar, multirar_shell_ext, multirar-cli)..."
cargo build --workspace --release --offline
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "3. Staging Artifacts in dist\..."
$Dist = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $Dist, (Join-Path $Dist "assets\models"), (Join-Path $Dist "sparse\Assets") | Out-Null
Copy-Item "$Root\target\release\MultiRar.exe" "$Dist\MultiRar.exe" -Force
Copy-Item "$Root\target\release\multirar_shell_ext.dll" "$Dist\multirar_shell_ext.dll" -Force
Copy-Item "$Root\target\release\multirar-cli.exe" "$Dist\multirar-cli.exe" -Force
Copy-Item "$Root\src-tauri\icons\icon.ico" "$Dist\icon.ico" -Force
Copy-Item "$Root\src-tauri\icons\gfn_file_icon.ico" "$Dist\gfn_file_icon.ico" -Force
Copy-Item "$Root\assets\models\*.rten" "$Dist\assets\models\" -Force
Copy-Item "$Root\installer\sparse\AppxManifest.xml" "$Dist\sparse\AppxManifest.xml" -Force
Copy-Item "$Root\installer\Assets\*.png" "$Dist\sparse\Assets\" -Force

Write-Host "3b. Building & Signing Windows 11 Sparse MSIX (dist\sparse\MultiRarShell.msix)..."
& powershell -NoProfile -ExecutionPolicy Bypass -File "$Root\scripts\build-msix.ps1"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "4. Compiling NSIS Installer (dist\MultiRar-Setup.exe)..."
& makensis.exe "$Root\installer\multirar.nsi"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "5. Packaging Portable Archive (dist\MultiRar-Portable-x64.zip)..."
$PortableStaging = Join-Path $Root "target\portable_staging\MultiRar-Portable-x64"
if (Test-Path (Split-Path -Parent $PortableStaging)) {
    Remove-Item (Split-Path -Parent $PortableStaging) -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $PortableStaging, (Join-Path $PortableStaging "assets\models"), (Join-Path $PortableStaging "sparse\Assets") | Out-Null
Copy-Item "$Dist\MultiRar.exe" "$PortableStaging\MultiRar.exe" -Force
Copy-Item "$Dist\multirar_shell_ext.dll" "$PortableStaging\multirar_shell_ext.dll" -Force
Copy-Item "$Dist\multirar-cli.exe" "$PortableStaging\multirar-cli.exe" -Force
Copy-Item "$Dist\icon.ico" "$PortableStaging\icon.ico" -Force
Copy-Item "$Dist\gfn_file_icon.ico" "$PortableStaging\gfn_file_icon.ico" -Force
Copy-Item "$Dist\assets\models\*.rten" "$PortableStaging\assets\models\" -Force
Copy-Item "$Dist\sparse\AppxManifest.xml" "$PortableStaging\sparse\AppxManifest.xml" -Force
Copy-Item "$Dist\sparse\MultiRarShell.msix" "$PortableStaging\sparse\MultiRarShell.msix" -Force
Copy-Item "$Dist\sparse\MultiRarShell.cer" "$PortableStaging\sparse\MultiRarShell.cer" -Force
Copy-Item "$Dist\sparse\Assets\*.png" "$PortableStaging\sparse\Assets\" -Force

$PortableZip = Join-Path $Dist "MultiRar-Portable-x64.zip"
if (Test-Path $PortableZip) { Remove-Item $PortableZip -Force }
$SevenZa = Join-Path $Root ".toolchain\7zip\7za.exe"
if (Test-Path $SevenZa) {
    & $SevenZa a -tzip $PortableZip $PortableStaging | Out-Null
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
} else {
    Compress-Archive -Path $PortableStaging -DestinationPath $PortableZip -Force
}
Remove-Item (Split-Path -Parent $PortableStaging) -Recurse -Force

Write-Host "Build completed successfully:"
Get-ChildItem $Dist -File | Select-Object Name, Length
