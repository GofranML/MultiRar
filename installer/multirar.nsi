!include "MUI2.nsh"
!include "FileFunc.nsh"

!define APP_NAME "Multi Rar"
!define APP_EXE "MultiRar.exe"
!define APP_VERSION "1.0.0.0"
!define UNINSTALL_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\MultiRar"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\dist\MultiRar-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\MultiRar"
InstallDirRegKey HKCU "Software\MultiRar" "InstallDir"
RequestExecutionLevel user
Unicode true
SetCompressor /SOLID lzma

!define MUI_ICON "..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\src-tauri\icons\icon.ico"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Var NoRegistry

Function .onInit
  StrCpy $NoRegistry "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/NOREGISTRY" $R1
  IfErrors +2 0
    StrCpy $NoRegistry "1"
FunctionEnd

Function un.onInit
  StrCpy $NoRegistry "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/NOREGISTRY" $R1
  IfErrors +2 0
    StrCpy $NoRegistry "1"
FunctionEnd

Section "Multi Rar Core Application (Required)" SecCore
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "..\dist\MultiRar.exe"
  File "..\dist\multirar-cli.exe"
  File "..\dist\multirar_shell_ext.dll"
  File "..\src-tauri\icons\icon.ico"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ${If} $NoRegistry == "0"
    WriteRegStr HKCU "Software\MultiRar" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayName" "${APP_NAME}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "Publisher" "Multi Rar Project"
    WriteRegStr HKCU "${UNINSTALL_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
    WriteRegStr HKCU "${UNINSTALL_KEY}" "DisplayIcon" "$INSTDIR\icon.ico"

    CreateDirectory "$SMPROGRAMS\Multi Rar"
    CreateShortcut "$SMPROGRAMS\Multi Rar\Multi Rar.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico"
    CreateShortcut "$SMPROGRAMS\Multi Rar\Uninstall Multi Rar.lnk" "$INSTDIR\Uninstall.exe"
  ${EndIf}
SectionEnd

Section "Neural OCR Models (Offline RTen Detection & Recognition)" SecOcr
  SetOutPath "$INSTDIR\assets\models"
  File "..\assets\models\text-detection.rten"
  File "..\assets\models\text-recognition.rten"
SectionEnd

Section "Windows 11 File Explorer Integration & .gfn Association" SecShell
  SetOutPath "$INSTDIR\sparse"
  File "sparse\AppxManifest.xml"
  File "sparse\register-shell.ps1"
  File "..\dist\sparse\MultiRarShell.msix"
  File "..\dist\sparse\MultiRarShell.cer"
  SetOutPath "$INSTDIR\sparse\Assets"
  File "Assets\StoreLogo.png"
  File "Assets\Square150x150Logo.png"
  File "Assets\Square44x44Logo.png"

  ${If} $NoRegistry == "0"
    ; Register .gfn file association and cascading context menu under HKCU
    WriteRegStr HKCU "Software\Classes\.gfn" "" "MultiRar.GFN"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN" "" "Multi Rar GFN Archive"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\open\command" "" '"$INSTDIR\${APP_EXE}" --open "%1"'
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\extract_here" "" "Extract Here (Multi Rar)"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\extract_here\command" "" '"$INSTDIR\${APP_EXE}" --extract-here "%1"'
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\test_archive" "" "Test GFN Archive"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\test_archive\command" "" '"$INSTDIR\${APP_EXE}" --test-archive "%1"'

    ; Non-destructive Windows Open-With ProgID for direct PDF opening in Multi Rar PDF Studio
    WriteRegStr HKCU "Software\Classes\.pdf\OpenWithProgids" "MultiRar.PDF" ""
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF" "" "Multi Rar PDF Document"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\DefaultIcon" "" "$INSTDIR\${APP_EXE},0"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\shell\open" "" "Open with Multi Rar PDF Studio"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\shell\open\command" "" '"$INSTDIR\${APP_EXE}" --open "%1"'

    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar" "MUIVerb" "Multi Rar"
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar" "Icon" "$INSTDIR\${APP_EXE},0"
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar" "SubCommands" ""
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar" "ExtendedSubCommandsKey" "*\shell\MultiRar"
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\01_add" "MUIVerb" "Add to GFN Archive..."
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\01_add\command" "" '"$INSTDIR\${APP_EXE}" --compress-dialog "%1"'
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\02_quick" "MUIVerb" "Compress to .gfn"
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\02_quick\command" "" '"$INSTDIR\${APP_EXE}" --quick-gfn "%1"'
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\03_encrypt" "MUIVerb" "Compress and Encrypt..."
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\03_encrypt\command" "" '"$INSTDIR\${APP_EXE}" --encrypt-gfn "%1"'
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\04_convert" "MUIVerb" "Convert File..."
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\04_convert\command" "" '"$INSTDIR\${APP_EXE}" --convert "%1"'
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\05_info" "MUIVerb" "View File Information"
    WriteRegStr HKCU "Software\Classes\*\shell\MultiRar\shell\05_info\command" "" '"$INSTDIR\${APP_EXE}" --info "%1"'

    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar" "MUIVerb" "Multi Rar"
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar" "Icon" "$INSTDIR\${APP_EXE},0"
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar" "SubCommands" ""
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar" "ExtendedSubCommandsKey" "Directory\shell\MultiRar"
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar\shell\01_add" "MUIVerb" "Add to GFN Archive..."
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar\shell\01_add\command" "" '"$INSTDIR\${APP_EXE}" --compress-dialog "%1"'
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar\shell\02_quick" "MUIVerb" "Compress to .gfn"
    WriteRegStr HKCU "Software\Classes\Directory\shell\MultiRar\shell\02_quick\command" "" '"$INSTDIR\${APP_EXE}" --quick-gfn "%1"'

    nsExec::ExecToLog 'powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "$INSTDIR\sparse\register-shell.ps1" -InstDir "$INSTDIR"'
  ${EndIf}
SectionEnd

Section /o "Desktop Shortcut" SecDesktop
  ${If} $NoRegistry == "0"
    CreateShortcut "$DESKTOP\Multi Rar.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico"
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "Core Multi Rar desktop application, CLI, and GFN shell COM DLL."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecOcr} "Offline RTen text detection and recognition neural models (~12 MB)."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecShell} "Registers .gfn file association and Windows File Explorer context menus."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Creates a Desktop shortcut for Multi Rar."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ${If} $NoRegistry == "0"
    nsExec::ExecToLog 'powershell -NoProfile -Command "Get-AppxPackage -Name MultiRar.ShellExtension -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue"'

    DeleteRegKey HKCU "Software\Classes\.gfn"
    DeleteRegKey HKCU "Software\Classes\MultiRar.GFN"
    DeleteRegKey HKCU "Software\Classes\MultiRar.PDF"
    DeleteRegValue HKCU "Software\Classes\.pdf\OpenWithProgids" "MultiRar.PDF"
    DeleteRegKey HKCU "Software\Classes\*\shell\MultiRar"
    DeleteRegKey HKCU "Software\Classes\Directory\shell\MultiRar"
    DeleteRegKey HKCU "Software\MultiRar"
    DeleteRegKey HKCU "${UNINSTALL_KEY}"

    Delete "$DESKTOP\Multi Rar.lnk"
    RMDir /r "$SMPROGRAMS\Multi Rar"
    nsExec::ExecToLog 'powershell -NoProfile -NonInteractive -Command "Add-Type -TypeDefinition \"using System; using System.Runtime.InteropServices; public class ShN { [DllImport(\\\"shell32.dll\\\")] public static extern void SHChangeNotify(int w, uint u, IntPtr a, IntPtr b); }\"; [ShN]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)"'
  ${EndIf}
  Delete "$INSTDIR\sparse\register-shell.ps1"
  Delete "$INSTDIR\sparse\MultiRarShell.msix"
  Delete "$INSTDIR\sparse\MultiRarShell.cer"
  RMDir /r "$INSTDIR\assets"
  RMDir /r "$INSTDIR\sparse"
  Delete "$INSTDIR\MultiRar.exe"
  Delete "$INSTDIR\multirar-cli.exe"
  Delete "$INSTDIR\multirar_shell_ext.dll"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
