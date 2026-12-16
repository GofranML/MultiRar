//! Multi Rar Windows 11 File Explorer COM Shell Extension (`IExplorerCommand`)
//! and Per-User / Sparse-Package Integration Registrar.
//!
//! IMPORTANT: Shell registration ONLY runs when explicitly invoked by the installer
//! or by the user in Settings -> Windows Integration. It never runs silently during tests.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windows::core::{implement, w, Error, IUnknown, Interface, Result as WinResult, GUID, PWSTR};
use windows::Win32::Foundation::{CLASS_E_CLASSNOTAVAILABLE, E_NOINTERFACE, E_NOTIMPL, E_POINTER, S_FALSE, S_OK};
use windows::Win32::System::Com::{CoTaskMemAlloc, IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::Shell::{
    IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl,
    IShellItemArray, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, SIGDN_FILESYSPATH,
};

/// Unique CLSID for Multi Rar Root Explorer Command: {8F4E9A21-6C3D-4B8E-9A12-5D7E3F21C4B0}
pub const CLSID_MULTIRAR_EXPLORER_CMD: GUID =
    GUID::from_u128(0x8F4E9A21_6C3D_4B8E_9A12_5D7E3F21C4B0);

static ACTIVE_OBJECTS: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExplorerAction {
    RootMenu,
    AddToGfn,
    CompressToGfn,
    CompressAndEncrypt,
    ExtractHere,
    ExtractToFolder,
    OpenWithMultiRar,
    ConvertFile,
    ViewFileInfo,
    TestArchive,
}

impl ExplorerAction {
    pub fn title(&self) -> &'static str {
        match self {
            Self::RootMenu => "Multi Rar",
            Self::AddToGfn => "Add to GFN Archive...",
            Self::CompressToGfn => "Compress to .gfn",
            Self::CompressAndEncrypt => "Compress and Encrypt...",
            Self::ExtractHere => "Extract Here",
            Self::ExtractToFolder => "Extract to Folder...",
            Self::OpenWithMultiRar => "Open with Multi Rar",
            Self::ConvertFile => "Convert File...",
            Self::ViewFileInfo => "View File Information",
            Self::TestArchive => "Test Archive",
        }
    }

    pub fn cli_flag(&self) -> &'static str {
        match self {
            Self::RootMenu => "--open",
            Self::AddToGfn => "--compress-dialog",
            Self::CompressToGfn => "--quick-gfn",
            Self::CompressAndEncrypt => "--encrypt-gfn",
            Self::ExtractHere => "--extract-here",
            Self::ExtractToFolder => "--extract-folder",
            Self::OpenWithMultiRar => "--open",
            Self::ConvertFile => "--convert",
            Self::ViewFileInfo => "--info",
            Self::TestArchive => "--test-archive",
        }
    }

    pub fn canonical_guid(&self) -> GUID {
        let base = 0x8F4E9A21_6C3D_4B8E_9A12_5D7E3F21C4B0u128;
        GUID::from_u128(base + (*self as u128))
    }
}

fn alloc_pwstr(text: &str) -> WinResult<PWSTR> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        let ptr = CoTaskMemAlloc(byte_len) as *mut u16;
        if ptr.is_null() {
            return Err(Error::from(E_POINTER));
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        Ok(PWSTR(ptr))
    }
}

fn resolve_module_dir() -> Option<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleExW(
            dw_flags: u32,
            lp_module_name: *const u16,
            ph_module: *mut *mut c_void,
        ) -> i32;
        fn GetModuleFileNameW(
            h_module: *mut c_void,
            lp_filename: *mut u16,
            n_size: u32,
        ) -> u32;
    }

    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;

    let mut hmod: *mut c_void = std::ptr::null_mut();
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            resolve_module_dir as *const () as *const u16,
            &mut hmod,
        )
    };
    if ok == 0 || hmod.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    p.parent().map(Path::to_path_buf)
}

fn read_hkcu_string(subkey: &str, value_name: &str) -> Option<String> {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
    };
    let sub_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
    let val_w: Vec<u16> = value_name.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hkey = Default::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(sub_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
    } {
        return None;
    }
    let mut buf = [0u16; 512];
    let mut sz = (buf.len() * 2) as u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            windows::core::PCWSTR(val_w.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut sz),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }
    if res.is_ok() && sz >= 2 {
        let count = (sz as usize / 2).saturating_sub(1);
        Some(String::from_utf16_lossy(&buf[..count]))
    } else {
        None
    }
}

pub fn notify_shell_change() {
    #[link(name = "shell32")]
    extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const c_void,
            dw_item2: *const c_void,
        );
    }
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, 0, std::ptr::null(), std::ptr::null());
    }
    let _ = run_hidden("ie4uinit.exe", &["-show"], &[]);
}

pub fn resolve_file_icon_location(install_dir: &Path) -> String {
    let direct = install_dir.join("gfn_file_icon.ico");
    if direct.is_file() {
        return format!("{},0", direct.display());
    }
    if let Some(dev_ico) = install_dir
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("src-tauri").join("icons").join("gfn_file_icon.ico"))
    {
        if dev_ico.is_file() {
            return format!("{},0", dev_ico.display());
        }
    }
    format!("{},0", install_dir.join("MultiRar.exe").display())
}

fn resolve_exe_path() -> PathBuf {
    // 1. Inside COM surrogate (`dllhost.exe`), `current_exe()` points to `dllhost.exe`,
    //    so resolve relative to `multirar_shell_ext.dll`'s own module handle first.
    if let Some(dir) = resolve_module_dir() {
        let cand = dir.join("MultiRar.exe");
        if cand.exists() {
            return cand;
        }
    }
    // 2. Installed location stored in HKCU\Software\MultiRar\InstallDir.
    if let Some(dir) = read_hkcu_string(r"Software\MultiRar", "InstallDir") {
        let cand = PathBuf::from(dir).join("MultiRar.exe");
        if cand.exists() {
            return cand;
        }
    }
    // 3. Direct executable fallback.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("MultiRar.exe");
            if cand.exists() {
                return cand;
            }
        }
    }
    PathBuf::from("MultiRar.exe")
}

fn collect_selected_paths(items: Option<&IShellItemArray>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(arr) = items else {
        return out;
    };
    unsafe {
        if let Ok(count) = arr.GetCount() {
            for i in 0..count {
                if let Ok(item) = arr.GetItemAt(i) {
                    if let Ok(pw) = item.GetDisplayName(SIGDN_FILESYSPATH) {
                        if let Ok(s) = pw.to_string() {
                            out.push(s);
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn build_subcommands_for_paths(paths: &[String]) -> Vec<ExplorerAction> {
    let all_gfn = !paths.is_empty()
        && paths
            .iter()
            .all(|p| p.to_ascii_lowercase().ends_with(".gfn"));
    let any_archive = paths.iter().any(|p| {
        let l = p.to_ascii_lowercase();
        l.ends_with(".gfn") || l.ends_with(".zip") || l.ends_with(".7z") || l.ends_with(".rar")
    });

    if all_gfn {
        vec![
            ExplorerAction::OpenWithMultiRar,
            ExplorerAction::ExtractHere,
            ExplorerAction::ExtractToFolder,
            ExplorerAction::TestArchive,
            ExplorerAction::ViewFileInfo,
        ]
    } else if any_archive {
        vec![
            ExplorerAction::OpenWithMultiRar,
            ExplorerAction::ExtractHere,
            ExplorerAction::ExtractToFolder,
            ExplorerAction::AddToGfn,
            ExplorerAction::ConvertFile,
            ExplorerAction::ViewFileInfo,
        ]
    } else {
        vec![
            ExplorerAction::AddToGfn,
            ExplorerAction::CompressToGfn,
            ExplorerAction::CompressAndEncrypt,
            ExplorerAction::OpenWithMultiRar,
            ExplorerAction::ConvertFile,
            ExplorerAction::ViewFileInfo,
        ]
    }
}

#[implement(IExplorerCommand)]
pub struct MultiRarExplorerCommand {
    action: ExplorerAction,
    selected_paths: Mutex<Vec<String>>,
}

impl MultiRarExplorerCommand {
    pub fn new(action: ExplorerAction) -> Self {
        Self::with_paths(action, Vec::new())
    }

    pub fn with_paths(action: ExplorerAction, paths: Vec<String>) -> Self {
        ACTIVE_OBJECTS.fetch_add(1, Ordering::Relaxed);
        Self {
            action,
            selected_paths: Mutex::new(paths),
        }
    }

    fn cache_paths(&self, psiitemarray: Option<&IShellItemArray>) {
        if psiitemarray.is_some() {
            let paths = collect_selected_paths(psiitemarray);
            if !paths.is_empty() {
                if let Ok(mut guard) = self.selected_paths.lock() {
                    *guard = paths;
                }
            }
        }
    }
}

impl Drop for MultiRarExplorerCommand {
    fn drop(&mut self) {
        ACTIVE_OBJECTS.fetch_sub(1, Ordering::Relaxed);
    }
}

#[allow(non_snake_case)]
impl IExplorerCommand_Impl for MultiRarExplorerCommand_Impl {
    fn GetTitle(&self, psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
        self.cache_paths(psiitemarray);
        alloc_pwstr(self.action.title())
    }

    fn GetIcon(&self, psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
        self.cache_paths(psiitemarray);
        let exe = resolve_exe_path();
        alloc_pwstr(&format!("{},0", exe.display()))
    }

    fn GetToolTip(&self, _psiitemarray: Option<&IShellItemArray>) -> WinResult<PWSTR> {
        alloc_pwstr("Multi Rar GFN Archive, Converter & Document Suite")
    }

    fn GetCanonicalName(&self) -> WinResult<GUID> {
        Ok(self.action.canonical_guid())
    }

    fn GetState(
        &self,
        psiitemarray: Option<&IShellItemArray>,
        _foktoselect: windows::Win32::Foundation::BOOL,
    ) -> WinResult<u32> {
        // Lightweight non-blocking selection capture + enabled state; never blocks Explorer UI thread
        self.cache_paths(psiitemarray);
        Ok(ECS_ENABLED.0 as u32)
    }

    fn Invoke(
        &self,
        psiitemarray: Option<&IShellItemArray>,
        _pbc: Option<&windows::Win32::System::Com::IBindCtx>,
    ) -> WinResult<()> {
        let mut paths = collect_selected_paths(psiitemarray);
        if paths.is_empty() {
            if let Ok(guard) = self.selected_paths.lock() {
                paths = guard.clone();
            }
        }
        let exe = resolve_exe_path();
        let mut cmd = Command::new(&exe);
        cmd.arg(self.action.cli_flag());
        for p in paths {
            cmd.arg(p);
        }
        // Spawn asynchronously so File Explorer never freezes
        let _ = cmd.spawn();
        Ok(())
    }

    fn GetFlags(&self) -> WinResult<u32> {
        if self.action == ExplorerAction::RootMenu {
            Ok(ECF_HASSUBCOMMANDS.0 as u32)
        } else {
            Ok(ECF_DEFAULT.0 as u32)
        }
    }

    fn EnumSubCommands(&self) -> WinResult<IEnumExplorerCommand> {
        if self.action != ExplorerAction::RootMenu {
            return Err(Error::from(E_NOTIMPL));
        }
        let paths = self
            .selected_paths
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let cmds: Vec<IExplorerCommand> = build_subcommands_for_paths(&paths)
            .into_iter()
            .map(|act| MultiRarExplorerCommand::with_paths(act, paths.clone()).into())
            .collect();
        let enumerator: IEnumExplorerCommand = MultiRarEnumCommands::new(cmds).into();
        Ok(enumerator)
    }
}

#[implement(IEnumExplorerCommand)]
struct MultiRarEnumCommands {
    commands: Vec<IExplorerCommand>,
    cursor: Mutex<usize>,
}

impl MultiRarEnumCommands {
    fn new(commands: Vec<IExplorerCommand>) -> Self {
        Self {
            commands,
            cursor: Mutex::new(0),
        }
    }
}

#[allow(non_snake_case)]
impl IEnumExplorerCommand_Impl for MultiRarEnumCommands_Impl {
    fn Next(
        &self,
        celt: u32,
        pUelt: *mut Option<IExplorerCommand>,
        pceltfetched: *mut u32,
    ) -> windows::core::HRESULT {
        if pUelt.is_null() {
            return E_POINTER;
        }
        let mut cur = self.cursor.lock().unwrap();
        let mut fetched = 0u32;
        while fetched < celt && *cur < self.commands.len() {
            unsafe {
                std::ptr::write(pUelt.add(fetched as usize), Some(self.commands[*cur].clone()));
            }
            *cur += 1;
            fetched += 1;
        }
        if !pceltfetched.is_null() {
            unsafe { *pceltfetched = fetched };
        }
        if fetched == celt {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Skip(&self, celt: u32) -> WinResult<()> {
        let mut cur = self.cursor.lock().unwrap();
        *cur = (*cur + celt as usize).min(self.commands.len());
        Ok(())
    }

    fn Reset(&self) -> WinResult<()> {
        let mut cur = self.cursor.lock().unwrap();
        *cur = 0;
        Ok(())
    }

    fn Clone(&self) -> WinResult<IEnumExplorerCommand> {
        let cur = *self.cursor.lock().unwrap();
        let cloned = MultiRarEnumCommands {
            commands: self.commands.clone(),
            cursor: Mutex::new(cur),
        };
        Ok(cloned.into())
    }
}

#[implement(IClassFactory)]
struct MultiRarClassFactory;

#[allow(non_snake_case)]
impl IClassFactory_Impl for MultiRarClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> WinResult<()> {
        if punkouter.is_some() {
            return Err(Error::from(E_NOINTERFACE));
        }
        let cmd: IExplorerCommand = MultiRarExplorerCommand::new(ExplorerAction::RootMenu).into();
        unsafe { cmd.query(riid, ppvobject).ok() }
    }

    fn LockServer(&self, _flock: windows::Win32::Foundation::BOOL) -> WinResult<()> {
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> windows::core::HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    if *rclsid != CLSID_MULTIRAR_EXPLORER_CMD {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = MultiRarClassFactory.into();
    factory.query(riid, ppv)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> windows::core::HRESULT {
    if ACTIVE_OBJECTS.load(Ordering::Relaxed) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

// ============================================================================
// SAFE PER-USER SHELL REGISTRATION & STATUS INSPECTION
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShellIntegrationStatus {
    pub gfn_associated: bool,
    pub pdf_open_with_registered: bool,
    pub classic_context_menu_registered: bool,
    pub sparse_package_registered: bool,
    pub registered_exe_path: Option<String>,
}

pub fn query_shell_integration_status() -> ShellIntegrationStatus {
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY_CURRENT_USER, KEY_READ,
    };

    let key_exists = |subkey: &str| -> bool {
        let wide: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = Default::default();
        let ok = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                windows::core::PCWSTR(wide.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
            .is_ok()
        };
        if ok {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
        }
        ok
    };

    let gfn_associated = key_exists(r"Software\Classes\.gfn") && key_exists(r"Software\Classes\MultiRar.GFN\shell\open\command");
    let pdf_open_with_registered = key_exists(r"Software\Classes\MultiRar.PDF\shell\open\command");
    let classic_context_menu_registered = key_exists(r"Software\Classes\*\shell\MultiRar");

    let mut registered_exe_path = None;
    let wide: Vec<u16> = r"Software\Classes\MultiRar.GFN\shell\open\command"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let mut hkey = Default::default();
    if unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            windows::core::PCWSTR(wide.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_ok()
    } {
        let mut buf = [0u16; 512];
        let mut sz = (buf.len() * 2) as u32;
        if unsafe {
            RegQueryValueExW(
                hkey,
                w!(""),
                None,
                None,
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut sz),
            )
            .is_ok()
        } {
            let count = (sz as usize / 2).saturating_sub(1);
            registered_exe_path = Some(String::from_utf16_lossy(&buf[..count]));
        }
        unsafe {
            let _ = RegCloseKey(hkey);
        }
    }

    let sparse_package_registered = run_hidden(
        "powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "if (Get-AppxPackage -Name 'MultiRar.ShellExtension' -ErrorAction SilentlyContinue) { 'YES' } else { 'NO' }",
        ],
        &[],
    )
    .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "YES")
    .unwrap_or(false);
    ShellIntegrationStatus {
        gfn_associated,
        pdf_open_with_registered,
        classic_context_menu_registered,
        sparse_package_registered,
        registered_exe_path,
    }
}

/// Runs a child process without a console window and without inheriting stdin.
/// Arguments are passed as an argv vector (never through `cmd /C`), so paths containing
/// `&`, `(`, `)` or quotes cannot be reinterpreted by a shell.
fn run_hidden(
    program: &str,
    args: &[&str],
    envs: &[(&str, &std::ffi::OsStr)],
) -> std::io::Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .creation_flags(0x0800_0000);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output()
}

fn reg_add(key: &str, value_name: Option<&str>, data: &str) -> std::io::Result<()> {
    let mut args: Vec<&str> = vec!["add", key];
    match value_name {
        Some(n) => {
            args.push("/v");
            args.push(n);
        }
        None => args.push("/ve"),
    }
    args.extend(["/d", data, "/f"]);
    run_hidden("reg", &args, &[])?;
    Ok(())
}

/// Registers `.gfn` association, cascading HKCU File Explorer context menus, and (if Sparse manifest exists)
/// registers the Windows 11 modern context menu Sparse Package.
pub fn register_shell_integration(install_dir: &Path) -> Result<String, std::io::Error> {
    let exe = install_dir.join("MultiRar.exe");
    let exe_str = exe.display().to_string();
    let install_str = install_dir.display().to_string();
    let icon_str = format!("{exe_str},0");
    let file_icon_str = resolve_file_icon_location(install_dir);
    let cmd = |flag: &str| format!("\"{exe_str}\" {flag} \"%1\"");
    let star = r"HKCU\Software\Classes\*\shell\MultiRar";
    let dir = r"HKCU\Software\Classes\Directory\shell\MultiRar";
    let gfn = r"HKCU\Software\Classes\MultiRar.GFN";
    let pdf = r"HKCU\Software\Classes\MultiRar.PDF";
    let app = r"HKCU\Software\Classes\Applications\MultiRar.exe";

    // Per-user HKCU registry keys (never requires elevation, cleanly reversible)
    let mut entries: Vec<(String, Option<&str>, String)> = vec![
        (r"HKCU\Software\MultiRar".into(), Some("InstallDir"), install_str),
        (r"HKCU\Software\Classes\.gfn".into(), None, "MultiRar.GFN".into()),
        (gfn.into(), None, "Multi Rar GFN Archive".into()),
        (format!(r"{gfn}\DefaultIcon"), None, file_icon_str.clone()),
        (format!(r"{gfn}\shell\open\command"), None, cmd("--open")),
        (format!(r"{gfn}\shell\extract_here"), None, "Extract Here (Multi Rar)".into()),
        (format!(r"{gfn}\shell\extract_here\command"), None, cmd("--extract-here")),
        (format!(r"{gfn}\shell\test_archive"), None, "Test GFN Archive".into()),
        (format!(r"{gfn}\shell\test_archive\command"), None, cmd("--test-archive")),
        // Non-destructive OpenWithProgids PDF handler so double-clicking / Open-With opens Multi Rar PDF Reader directly
        (r"HKCU\Software\Classes\.pdf\OpenWithProgids".into(), Some("MultiRar.PDF"), String::new()),
        (pdf.into(), None, "Multi Rar PDF Document".into()),
        (format!(r"{pdf}\DefaultIcon"), None, file_icon_str.clone()),
        (format!(r"{pdf}\shell\open"), None, "Open with Multi Rar PDF Studio".into()),
        (format!(r"{pdf}\shell\open\command"), None, cmd("--open")),
        // Ensure Windows 11 Open-With / Applications\MultiRar.exe uses the SABLE file emblem
        (app.into(), Some("FriendlyAppName"), "Multi Rar".into()),
        (format!(r"{app}\DefaultIcon"), None, file_icon_str.clone()),
        (format!(r"{app}\shell\open\command"), None, cmd("--open")),
    ];
    if let Some(existing_pdf_cmd) = read_hkcu_string(r"Software\Classes\pdf_auto_file\shell\open\command", "") {
        if existing_pdf_cmd.to_ascii_lowercase().contains("multirar.exe") {
            entries.push((
                r"HKCU\Software\Classes\pdf_auto_file\DefaultIcon".into(),
                None,
                file_icon_str.clone(),
            ));
        }
    }
    for (root, subkey_ref) in [(star, r"*\shell\MultiRar"), (dir, r"Directory\shell\MultiRar")] {
        entries.push((root.into(), Some("MUIVerb"), "Multi Rar".into()));
        entries.push((root.into(), Some("Icon"), icon_str.clone()));
        entries.push((root.into(), Some("SubCommands"), String::new()));
        entries.push((root.into(), Some("ExtendedSubCommandsKey"), subkey_ref.into()));
        entries.push((format!(r"{root}\shell\01_add"), Some("MUIVerb"), "Add to GFN Archive...".into()));
        entries.push((format!(r"{root}\shell\01_add\command"), None, cmd("--compress-dialog")));
        entries.push((format!(r"{root}\shell\02_quick"), Some("MUIVerb"), "Compress to .gfn".into()));
        entries.push((format!(r"{root}\shell\02_quick\command"), None, cmd("--quick-gfn")));
    }
    for (verb, label, flag) in [
        ("03_encrypt", "Compress and Encrypt...", "--encrypt-gfn"),
        ("04_convert", "Convert File...", "--convert"),
        ("05_info", "View File Information", "--info"),
    ] {
        entries.push((format!(r"{star}\shell\{verb}"), Some("MUIVerb"), label.into()));
        entries.push((format!(r"{star}\shell\{verb}\command"), None, cmd(flag)));
    }

    for (key, name, data) in &entries {
        reg_add(key, *name, data)?;
    }

    // Attempt signed MSIX Sparse Package registration first so Windows 11 shows "Multi Rar >"
    // directly in the top-level modern context menu alongside WinRAR.
    let sparse_dir = install_dir.join("sparse");
    let sparse_msix = sparse_dir.join("MultiRarShell.msix");
    let sparse_cer = sparse_dir.join("MultiRarShell.cer");
    let sparse_manifest = sparse_dir.join("AppxManifest.xml");
    let mut sparse_note = String::from("HKCU File Explorer associations and cascading context menu registered.");

    if sparse_msix.exists() {
        let mut res = run_hidden(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-AppxPackage -Name 'MultiRar.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue; Add-AppxPackage -Path $env:MR_MSIX -ExternalLocation $env:MR_INSTALL_DIR -ErrorAction Stop",
            ],
            &[
                ("MR_MSIX", sparse_msix.as_os_str()),
                ("MR_INSTALL_DIR", install_dir.as_os_str()),
            ],
        )?;
        if !res.status.success() && sparse_cer.exists() {
            // Trust the local code-signing certificate in LocalMachine\TrustedPeople (triggers standard Windows UAC prompt).
            let _ = run_hidden(
                "powershell",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Start-Process powershell -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList @('-NoProfile','-NonInteractive','-Command',\"Import-Certificate -FilePath $env:MR_CER -CertStoreLocation 'Cert:\\LocalMachine\\TrustedPeople' | Out-Null\")",
                ],
                &[("MR_CER", sparse_cer.as_os_str())],
            );
            res = run_hidden(
                "powershell",
                &[
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "Add-AppxPackage -Path $env:MR_MSIX -ExternalLocation $env:MR_INSTALL_DIR -ErrorAction Stop",
                ],
                &[
                    ("MR_MSIX", sparse_msix.as_os_str()),
                    ("MR_INSTALL_DIR", install_dir.as_os_str()),
                ],
            )?;
        }
        if res.status.success() {
            sparse_note.push_str(" Windows 11 Modern Context Menu (MultiRarShell.msix) registered.");
        } else {
            sparse_note.push_str(&format!(
                " Modern menu registration did not complete ({}). Classic menu under 'Show more options' is active.",
                String::from_utf8_lossy(&res.stderr).trim()
            ));
        }
    } else if sparse_manifest.exists() {
        let res = run_hidden(
            "powershell",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Add-AppxPackage -Register $env:MR_SPARSE_MANIFEST -ExternalLocation $env:MR_INSTALL_DIR -ErrorAction Stop",
            ],
            &[
                ("MR_SPARSE_MANIFEST", sparse_manifest.as_os_str()),
                ("MR_INSTALL_DIR", install_dir.as_os_str()),
            ],
        )?;
        if res.status.success() {
            sparse_note.push_str(" Windows 11 Sparse Package IExplorerCommand registered.");
        } else {
            sparse_note.push_str(&format!(
                " Note: Loose manifest requires Developer Mode ({}).",
                String::from_utf8_lossy(&res.stderr).trim()
            ));
        }
    }

    notify_shell_change();
    Ok(sparse_note)
}

pub fn unregister_shell_integration() -> Result<String, std::io::Error> {
    for key in [
        r"HKCU\Software\Classes\.gfn",
        r"HKCU\Software\Classes\MultiRar.GFN",
        r"HKCU\Software\Classes\MultiRar.PDF",
        r"HKCU\Software\Classes\Applications\MultiRar.exe",
        r"HKCU\Software\Classes\*\shell\MultiRar",
        r"HKCU\Software\Classes\Directory\shell\MultiRar",
    ] {
        let _ = run_hidden("reg", &["delete", key, "/f"], &[]);
    }
    if let Some(pdf_auto_icon) = read_hkcu_string(r"Software\Classes\pdf_auto_file\DefaultIcon", "") {
        let lower = pdf_auto_icon.to_ascii_lowercase();
        if lower.contains("multirar") || lower.contains("gfn_file_icon.ico") {
            let _ = run_hidden("reg", &["delete", r"HKCU\Software\Classes\pdf_auto_file\DefaultIcon", "/f"], &[]);
        }
    }
    let _ = run_hidden(
        "reg",
        &["delete", r"HKCU\Software\Classes\.pdf\OpenWithProgids", "/v", "MultiRar.PDF", "/f"],
        &[],
    );
    let _ = run_hidden(
        "powershell",
        &[
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-AppxPackage -Name 'MultiRar.ShellExtension' -ErrorAction SilentlyContinue | Remove-AppxPackage",
        ],
        &[],
    );
    notify_shell_change();
    Ok("All Multi Rar Windows shell registrations removed cleanly.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_file_icon_prefers_gfn_file_icon_ico() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("multirar_icon_test_{}_{}", std::process::id(), stamp));
        let empty_dir = root.join("empty").join("bin");
        let installed_dir = root.join("installed");
        std::fs::create_dir_all(&empty_dir).unwrap();
        std::fs::create_dir_all(&installed_dir).unwrap();

        let fallback = resolve_file_icon_location(&empty_dir);
        assert_eq!(fallback, format!("{},0", empty_dir.join("MultiRar.exe").display()));

        let ico_path = installed_dir.join("gfn_file_icon.ico");
        std::fs::write(&ico_path, b"ico").unwrap();
        let resolved = resolve_file_icon_location(&installed_dir);
        assert_eq!(resolved, format!("{},0", ico_path.display()));
        assert!(!resolved.starts_with(r"\\?\"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn subcommands_adapt_to_gfn_vs_regular_files() {
        let gfn_cmds = build_subcommands_for_paths(&["vault.gfn".into()]);
        assert!(gfn_cmds.contains(&ExplorerAction::TestArchive));
        assert!(gfn_cmds.contains(&ExplorerAction::ExtractHere));

        let doc_cmds = build_subcommands_for_paths(&["report.pdf".into()]);
        assert!(doc_cmds.contains(&ExplorerAction::CompressAndEncrypt));
        assert!(doc_cmds.contains(&ExplorerAction::ConvertFile));
    }

    #[test]
    fn com_class_factory_and_explorer_command_vtable_work() {
        use windows::Win32::System::Com::CoTaskMemFree;

        unsafe {
            let mut factory_ptr: *mut c_void = std::ptr::null_mut();
            let hr = DllGetClassObject(
                &CLSID_MULTIRAR_EXPLORER_CMD,
                &IClassFactory::IID,
                &mut factory_ptr,
            );
            assert_eq!(hr, S_OK);
            assert!(!factory_ptr.is_null());

            let factory: IClassFactory = IClassFactory::from_raw(factory_ptr);
            let root_cmd: IExplorerCommand = factory.CreateInstance(None).expect("CreateInstance");

            let title_pw = root_cmd.GetTitle(None).expect("GetTitle");
            assert_eq!(title_pw.to_string().unwrap(), "Multi Rar");
            CoTaskMemFree(Some(title_pw.0 as *const c_void));

            let flags = root_cmd.GetFlags().expect("GetFlags");
            assert_ne!(flags & (ECF_HASSUBCOMMANDS.0 as u32), 0);

            let enum_cmd = root_cmd.EnumSubCommands().expect("EnumSubCommands");
            let mut sub_slots: [Option<IExplorerCommand>; 8] = Default::default();
            let mut fetched = 0u32;
            let next_hr = enum_cmd.Next(&mut sub_slots, Some(&mut fetched));
            assert!(next_hr == S_OK || next_hr == S_FALSE);
            assert!(fetched >= 4);

            let first_sub_title = sub_slots[0].as_ref().unwrap().GetTitle(None).unwrap();
            assert!(!first_sub_title.to_string().unwrap().is_empty());
            CoTaskMemFree(Some(first_sub_title.0 as *const c_void));

            drop(sub_slots);
            drop(enum_cmd);
            drop(root_cmd);
            drop(factory);
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }
}
