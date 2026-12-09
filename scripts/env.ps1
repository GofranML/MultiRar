$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Toolchain = Join-Path $Root ".toolchain"
$Msvc = Join-Path $Toolchain "msvc"
$VcVer = "14.44.35207"
$SdkVer = "10.0.26100.0"

$env:RUSTUP_HOME = Join-Path $Toolchain "rustup"
$env:CARGO_HOME = Join-Path $Toolchain "cargo"
$env:VSCMD_ARG_HOST_ARCH = "x64"
$env:VSCMD_ARG_TGT_ARCH = "x64"
$env:VCToolsVersion = $VcVer
$env:WindowsSDKVersion = "$SdkVer\"
$env:VCToolsInstallDir = "$Msvc\VC\Tools\MSVC\$VcVer\"
$env:VCINSTALLDIR = "$Msvc\VC\"
$env:WindowsSdkDir = "$Msvc\Windows Kits\10\"
$env:WindowsSdkBinPath = "$Msvc\Windows Kits\10\bin\"
$env:CC = "cl.exe"
$env:CXX = "cl.exe"
$env:AR = "lib.exe"

$env:INCLUDE = @(
    "$Msvc\VC\Tools\MSVC\$VcVer\include",
    "$Msvc\Windows Kits\10\Include\$SdkVer\ucrt",
    "$Msvc\Windows Kits\10\Include\$SdkVer\shared",
    "$Msvc\Windows Kits\10\Include\$SdkVer\um",
    "$Msvc\Windows Kits\10\Include\$SdkVer\winrt",
    "$Msvc\Windows Kits\10\Include\$SdkVer\cppwinrt"
) -join ";"

$env:LIB = @(
    "$Msvc\VC\Tools\MSVC\$VcVer\lib\x64",
    "$Msvc\Windows Kits\10\Lib\$SdkVer\ucrt\x64",
    "$Msvc\Windows Kits\10\Lib\$SdkVer\um\x64"
) -join ";"

$ExtraPaths = @(
    "$Toolchain\cargo\bin",
    "$Msvc\VC\Tools\MSVC\$VcVer\bin\Hostx64\x64",
    "$Msvc\Windows Kits\10\bin\$SdkVer\x64",
    "$Msvc\Windows Kits\10\bin\$SdkVer\x64\ucrt",
    "$Toolchain\nsis",
    "$Toolchain\7zip",
    "C:\Program Files\nodejs"
)

$env:PATH = ($ExtraPaths -join ";") + ";" + $env:PATH
