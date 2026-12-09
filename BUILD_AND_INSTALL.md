# Build & Installation Guide

## 1. Prerequisites & Self-Contained Workspace Toolchain
Multi Rar builds natively on **Windows 11 64-bit (`x86_64-pc-windows-msvc`)** using a workspace-local portable toolchain in `.toolchain/` without altering global system `PATH` or Registry:
- Rust `1.100.0` (`stable-x86_64-pc-windows-msvc`) in `.toolchain/rustup` and `.toolchain/cargo`
- Portable MSVC `14.44.35207` + Windows 11 SDK `10.0.26100.0` in `.toolchain/msvc`
- NSIS `3.10` (`makensis.exe`) in `.toolchain/nsis`
- Node.js `>= 20` (`npm.cmd`) for Vite + TypeScript frontend bundling
- Windows Edge WebView2 Runtime (pre-installed on Windows 11)

## 2. Build Commands
```powershell
# Run full automated Rust test suite
powershell -ExecutionPolicy Bypass -File scripts\run-with-env.ps1 "cargo test --workspace --offline"

# Build frontend, release binaries (MultiRar.exe, multirar_shell_ext.dll, multirar-cli.exe), portable ZIP, and NSIS setup
powershell -ExecutionPolicy Bypass -File scripts\build-all.ps1

# Note: custom-protocol is enabled by default on multirar-desktop so MultiRar.exe embeds frontend/dist.
# When developing against Vite (http://localhost:1420), build/run with --no-default-features.
```

## 3. Installer & Portable Package
- **Installer**: `dist\MultiRar-Setup.exe`
  - Installs `MultiRar.exe`, `multirar-cli.exe`, `multirar_shell_ext.dll`, signed `sparse\MultiRarShell.msix` + `MultiRarShell.cer` (for Windows 11 top-level modern File Explorer context menu), optional offline OCR models (`assets\models\*.rten`), optional Desktop shortcut, Start Menu shortcut, `.gfn` association, and File Explorer cascading context menu.
  - Supports silent staging test mode: `MultiRar-Setup.exe /S /NOREGISTRY /D=<dir>`.
- **Portable Package**: `dist\MultiRar-Portable-x64.zip` (and `dist\MultiRar.exe`)
  - Self-contained portable folder containing `MultiRar.exe` (with embedded frontend assets via Tauri `custom-protocol`), `multirar-cli.exe`, `multirar_shell_ext.dll`, `icon.ico`, `assets\models\*.rten`, and `sparse\`.
- **Uninstaller**: `Uninstall.exe` removes all installed files, Start Menu/Desktop shortcuts, `HKCU` registry keys, and Sparse Package registration.
- **Code Signing Notice**: Release binaries built locally in this workspace are **unsigned** (no commercial EV/OV code-signing certificate is provisioned). Windows SmartScreen or MSIX Sparse Package registration may require clicking "More info -> Run anyway" or enabling Windows Developer Mode for unsigned sparse manifests.
