$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot "env.ps1")
Set-Location $Root

function Promote-BlaHardened {
    param(
        [string]$BaseDir
    )
    $Mirror = Join-Path $BaseDir ".bla-hardened"
    if (-not (Test-Path $Mirror)) {
        throw "Expected BLA hardened output directory not found: $Mirror"
    }
    Get-ChildItem -Path $Mirror -Recurse -File | ForEach-Object {
        $rel = $_.FullName.Substring($Mirror.Length).TrimStart('\', '/')
        $dest = Join-Path $BaseDir $rel
        $destParent = Split-Path -Parent $dest
        if (-not (Test-Path $destParent)) {
            New-Item -ItemType Directory -Force -Path $destParent | Out-Null
        }
        Copy-Item -Path $_.FullName -Destination $dest -Force
    }
    Remove-Item -Path $Mirror -Recurse -Force
}

Write-Host "1. Building Frontend Production Bundle..."
& "C:\Program Files\nodejs\npm.cmd" --prefix frontend run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$FrontendDist = Join-Path $Root "frontend\dist"
$FrontendMirror = Join-Path $FrontendDist ".bla-hardened"
if (Test-Path $FrontendMirror) { Remove-Item $FrontendMirror -Recurse -Force }

Write-Host "1b. Linting Frontend Bundle with BLA..."
$lintOut = & bla.cmd lint $FrontendDist --json | Out-String
if ($LASTEXITCODE -ne 0) {
    Write-Host $lintOut
    exit $LASTEXITCODE
}
$lintJson = $lintOut.Substring($lintOut.IndexOf('{')) | ConvertFrom-Json
if ($lintJson.shouldRefuseBankrupt) {
    Write-Error "BLA lint refused bankrupt harden on frontend/dist: $($lintJson.oneLineAdvice)"
}

Write-Host "1c. Hardening Frontend Bundle with BLA (bankrupt + weave-decoys)..."
$feHardenOut = & bla.cmd harden $FrontendDist --intensity bankrupt --weave-decoys --json | Out-String
if ($LASTEXITCODE -ne 0) {
    Write-Host $feHardenOut
    exit $LASTEXITCODE
}
$feHardenJson = $feHardenOut.Substring($feHardenOut.IndexOf('{')) | ConvertFrom-Json

$needExcludePdfWorker = $false
foreach ($art in $feHardenJson.artifacts) {
    if (-not $art.success) {
        if ($art.relativePath -like "*pdf.worker.min-*.mjs") {
            $needExcludePdfWorker = $true
        } else {
            Write-Error "BLA harden failed on frontend artifact $($art.relativePath): $($art.error)"
        }
    } elseif ($art.relativePath -like "*pdf.worker.min-*.mjs") {
        $outBytes = (Get-Item $art.outputPath).Length
        if ($outBytes -gt 10485760) {
            Write-Host "    pdf.worker exceeded 10MB ($outBytes bytes); re-hardening with pdf.worker excluded..."
            $needExcludePdfWorker = $true
        }
    }
}

if ($needExcludePdfWorker) {
    if (Test-Path $FrontendMirror) { Remove-Item $FrontendMirror -Recurse -Force }
    $feHardenOut = & bla.cmd harden $FrontendDist --intensity bankrupt --weave-decoys --exclude "assets/pdf.worker.min-*.mjs" --json | Out-String
    if ($LASTEXITCODE -ne 0) {
        Write-Host $feHardenOut
        exit $LASTEXITCODE
    }
    $feHardenJson = $feHardenOut.Substring($feHardenOut.IndexOf('{')) | ConvertFrom-Json
}

if (-not $feHardenJson.overallSuccess) {
    Write-Error "BLA frontend harden did not succeed overall."
}
Write-Host ("    Frontend hardened: {0} artifact(s), excluded: {1}" -f $feHardenJson.hardenedCount, (($feHardenJson.excluded -join ", ") -replace '^$', 'none'))
Promote-BlaHardened -BaseDir $FrontendDist

Write-Host "2. Building Rust Release Binaries (MultiRar, multirar_shell_ext, multirar-cli)..."
cargo build --workspace --release --offline
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "3. Staging Artifacts in dist\..."
$Dist = Join-Path $Root "dist"
$DistMirror = Join-Path $Dist ".bla-hardened"
if (Test-Path $DistMirror) { Remove-Item $DistMirror -Recurse -Force }
Remove-Item (Join-Path $Dist "MultiRar-Setup.exe") -Force -ErrorAction SilentlyContinue
Remove-Item (Join-Path $Dist "MultiRar-Portable-x64.zip") -Force -ErrorAction SilentlyContinue

New-Item -ItemType Directory -Force -Path $Dist, (Join-Path $Dist "assets\models"), (Join-Path $Dist "sparse\Assets") | Out-Null
Copy-Item "$Root\target\release\MultiRar.exe" "$Dist\MultiRar.exe" -Force
Copy-Item "$Root\target\release\multirar_shell_ext.dll" "$Dist\multirar_shell_ext.dll" -Force
Copy-Item "$Root\target\release\multirar-cli.exe" "$Dist\multirar-cli.exe" -Force
Copy-Item "$Root\src-tauri\icons\icon.ico" "$Dist\icon.ico" -Force
Copy-Item "$Root\src-tauri\icons\gfn_file_icon.ico" "$Dist\gfn_file_icon.ico" -Force
Copy-Item "$Root\assets\models\*.rten" "$Dist\assets\models\" -Force
Copy-Item "$Root\installer\sparse\AppxManifest.xml" "$Dist\sparse\AppxManifest.xml" -Force
Copy-Item "$Root\installer\Assets\*.png" "$Dist\sparse\Assets\" -Force

Write-Host "3a. Hardening Staged Native PE Binaries in dist\ with BLA (bankrupt)..."
$peHardenOut = & bla.cmd harden $Dist --intensity bankrupt --exclude "sparse/**" --exclude "assets/**" --exclude "*.ico" --exclude "MultiRar-Setup.exe" --exclude "MultiRar-Portable-x64.zip" --json | Out-String
if ($LASTEXITCODE -ne 0) {
    Write-Host $peHardenOut
    exit $LASTEXITCODE
}
$peHardenJson = $peHardenOut.Substring($peHardenOut.IndexOf('{')) | ConvertFrom-Json
if (-not $peHardenJson.overallSuccess) {
    Write-Error "BLA native PE harden did not succeed overall."
}
Write-Host ("    Native PE hardened: {0} artifact(s)" -f $peHardenJson.hardenedCount)
Promote-BlaHardened -BaseDir $Dist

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

Write-Host "Hardened build completed successfully:"
Get-ChildItem $Dist -File | Select-Object Name, Length
