# Windows 11 File Explorer Integration

Implemented in `crates/multirar-shell-ext/src/lib.rs`, `installer/sparse/AppxManifest.xml`, and `installer/multirar.nsi`.

## 1. Architecture
Multi Rar provides a dual-layer Windows 11 Explorer integration:
1. **Modern Windows 11 `IExplorerCommand` COM Server (`multirar_shell_ext.dll`)**:
   - Native x64 Rust `cdylib` implementing `IClassFactory`, `IExplorerCommand`, `IEnumExplorerCommand`, and `IObjectWithSite` under CLSID `{8F4E9A21-6C3D-4B8E-9A12-5D7E3F21C4B0}`.
   - Exports `DllGetClassObject` and `DllCanUnloadNow` via `multirar_shell_ext.def`.
   - `GetTitle`, `GetIcon`, `GetState`, and `EnumSubCommands` return immediately without disk compression or archive scanning so Explorer never hangs.
   - `Invoke` launches `MultiRar.exe` asynchronously with intent flags (`--open`, `--extract-here`, `--extract-folder`, `--compress-dialog`, `--quick-gfn`, `--encrypt-gfn`, `--test-archive`, `--convert`, `--info`). Module resolution uses `GetModuleHandleExW` / `GetModuleFileNameW` on `multirar_shell_ext.dll` (and `HKCU\Software\MultiRar\InstallDir` fallback) so `dllhost.exe` COM surrogates locate `MultiRar.exe` reliably.
   - Packaged via `scripts/build-msix.ps1` into a signed MSIX Sparse Package (`sparse\MultiRarShell.msix` + `sparse\MultiRarShell.cer`, `<uap10:AllowExternalContent>true</uap10:AllowExternalContent>`) so Windows 11 displays **Multi Rar >** directly in the top-level modern context menu alongside WinRAR even when Developer Mode is off (after trusting `MultiRarShell.cer` in `LocalMachine\TrustedPeople` via one-time UAC confirmation).
2. **Per-User (`HKCU`) Cascading Context Menu & `.gfn` Association**:
   - Registers `.gfn` -> `MultiRar.GFN` (icon, open, extract here, test archive) and cascading `Multi Rar` submenus under `HKCU\Software\Classes\*\shell\MultiRar` and `HKCU\Software\Classes\Directory\shell\MultiRar`.
   - Works without administrator elevation and cleans up 100% during uninstall or via Settings -> Windows Integration -> Unregister.
