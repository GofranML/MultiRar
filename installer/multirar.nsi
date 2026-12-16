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
!define MUI_LANGDLL_ALLLANGUAGES
!define MUI_LANGDLL_REGISTRY_ROOT "HKCU"
!define MUI_LANGDLL_REGISTRY_KEY "Software\MultiRar"
!define MUI_LANGDLL_REGISTRY_VALUENAME "InstallerLanguage"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "..\LICENSE"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Bahasa Indonesia sebagai default utama, diikuti bahasa pilihan lainnya
!insertmacro MUI_LANGUAGE "Indonesian"
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Malay"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "Arabic"

!insertmacro MUI_RESERVEFILE_LANGDLL

LangString LANG_CODE ${LANG_INDONESIAN} "id"
LangString LANG_CODE ${LANG_ENGLISH} "en"
LangString LANG_CODE ${LANG_MALAY} "ms"
LangString LANG_CODE ${LANG_JAPANESE} "ja"
LangString LANG_CODE ${LANG_SIMPCHINESE} "zh-CN"
LangString LANG_CODE ${LANG_KOREAN} "ko"
LangString LANG_CODE ${LANG_ARABIC} "ar"

LangString SEC_CORE ${LANG_INDONESIAN} "Aplikasi Utama Multi Rar (Wajib)"
LangString SEC_CORE ${LANG_ENGLISH} "Multi Rar Core Application (Required)"
LangString SEC_CORE ${LANG_MALAY} "Aplikasi Teras Multi Rar (Wajib)"
LangString SEC_CORE ${LANG_JAPANESE} "Multi Rar コアアプリケーション (必須)"
LangString SEC_CORE ${LANG_SIMPCHINESE} "Multi Rar 核心应用程序 (必选)"
LangString SEC_CORE ${LANG_KOREAN} "Multi Rar 핵심 애플리케이션 (필수)"
LangString SEC_CORE ${LANG_ARABIC} "تطبيق Multi Rar الأساسي (مطلوب)"

LangString SEC_OCR ${LANG_INDONESIAN} "Model OCR Neural Offline (Deteksi & Pengenalan Teks)"
LangString SEC_OCR ${LANG_ENGLISH} "Neural OCR Models (Offline RTen Detection & Recognition)"
LangString SEC_OCR ${LANG_MALAY} "Model OCR Neural Luar Talian (Pengesanan & Pengecaman Teks)"
LangString SEC_OCR ${LANG_JAPANESE} "オフライン Neural OCR モデル (RTen 検出・認識)"
LangString SEC_OCR ${LANG_SIMPCHINESE} "离线 Neural OCR 模型 (RTen 检测与识别)"
LangString SEC_OCR ${LANG_KOREAN} "오프라인 Neural OCR 모델 (RTen 감지 및 인식)"
LangString SEC_OCR ${LANG_ARABIC} "نماذج OCR العصبية دون اتصال (RTen)"

LangString SEC_SHELL ${LANG_INDONESIAN} "Integrasi File Explorer Windows 11 & Asosiasi .gfn"
LangString SEC_SHELL ${LANG_ENGLISH} "Windows 11 File Explorer Integration & .gfn Association"
LangString SEC_SHELL ${LANG_MALAY} "Integrasi File Explorer Windows 11 & Perkaitan .gfn"
LangString SEC_SHELL ${LANG_JAPANESE} "Windows 11 エクスプローラー統合および .gfn 関連付け"
LangString SEC_SHELL ${LANG_SIMPCHINESE} "Windows 11 文件资源管理器集成与 .gfn 关联"
LangString SEC_SHELL ${LANG_KOREAN} "Windows 11 파일 탐색기 통합 및 .gfn 연결"
LangString SEC_SHELL ${LANG_ARABIC} "تكامل مستكشف ملفات Windows 11 وربط .gfn"

LangString SEC_DESKTOP ${LANG_INDONESIAN} "Pintasan Desktop"
LangString SEC_DESKTOP ${LANG_ENGLISH} "Desktop Shortcut"
LangString SEC_DESKTOP ${LANG_MALAY} "Pintasan Desktop"
LangString SEC_DESKTOP ${LANG_JAPANESE} "デスクトップショートカット"
LangString SEC_DESKTOP ${LANG_SIMPCHINESE} "桌面快捷方式"
LangString SEC_DESKTOP ${LANG_KOREAN} "바탕 화면 바로 가기"
LangString SEC_DESKTOP ${LANG_ARABIC} "اختصار سطح المكتب"

LangString DESC_CORE ${LANG_INDONESIAN} "Aplikasi desktop utama Multi Rar, CLI, dan DLL integrasi shell GFN."
LangString DESC_CORE ${LANG_ENGLISH} "Core Multi Rar desktop application, CLI, and GFN shell COM DLL."
LangString DESC_CORE ${LANG_MALAY} "Aplikasi desktop teras Multi Rar, CLI, dan DLL integrasi shell GFN."
LangString DESC_CORE ${LANG_JAPANESE} "Multi Rar デスクトップ本体、CLI、および GFN シェル COM DLL。"
LangString DESC_CORE ${LANG_SIMPCHINESE} "Multi Rar 核心桌面程序、命令行工具及 GFN 外壳 COM DLL。"
LangString DESC_CORE ${LANG_KOREAN} "Multi Rar 핵심 데스크톱 앱, CLI 및 GFN 셸 COM DLL."
LangString DESC_CORE ${LANG_ARABIC} "تطبيق Multi Rar الأساسي لسطح المكتب وأداة CLI ومكتبة GFN."

LangString DESC_OCR ${LANG_INDONESIAN} "Model neural deteksi dan pengenalan teks RTen offline (~12 MB)."
LangString DESC_OCR ${LANG_ENGLISH} "Offline RTen text detection and recognition neural models (~12 MB)."
LangString DESC_OCR ${LANG_MALAY} "Model neural pengesanan dan pengecaman teks RTen luar talian (~12 MB)."
LangString DESC_OCR ${LANG_JAPANESE} "オフライン RTen 文字検出・認識ニューラルモデル (~12 MB)。"
LangString DESC_OCR ${LANG_SIMPCHINESE} "离线 RTen 文本检测与识别神经网络模型 (~12 MB)。"
LangString DESC_OCR ${LANG_KOREAN} "오프라인 RTen 텍스트 감지 및 인식 신경망 모델 (~12 MB)."
LangString DESC_OCR ${LANG_ARABIC} "نماذج RTen العصبية لاكتشاف والتعرف على النصوص دون اتصال (~12 ميجابايت)."

LangString DESC_SHELL ${LANG_INDONESIAN} "Mendaftarkan asosiasi file .gfn dan menu konteks File Explorer Windows."
LangString DESC_SHELL ${LANG_ENGLISH} "Registers .gfn file association and Windows File Explorer context menus."
LangString DESC_SHELL ${LANG_MALAY} "Mendaftarkan perkaitan fail .gfn dan menu konteks File Explorer Windows."
LangString DESC_SHELL ${LANG_JAPANESE} ".gfn ファイル関連付けと Windows エクスプローラーの右クリックメニューを登録します。"
LangString DESC_SHELL ${LANG_SIMPCHINESE} "注册 .gfn 文件关联与 Windows 资源管理器右键菜单。"
LangString DESC_SHELL ${LANG_KOREAN} ".gfn 파일 연결 및 Windows 파일 탐색기 컨텍스트 메뉴를 등록합니다."
LangString DESC_SHELL ${LANG_ARABIC} "تسجيل ربط ملفات .gfn وقوائم السياق في مستكشف Windows."

LangString DESC_DESKTOP ${LANG_INDONESIAN} "Membuat pintasan Multi Rar di Desktop."
LangString DESC_DESKTOP ${LANG_ENGLISH} "Creates a Desktop shortcut for Multi Rar."
LangString DESC_DESKTOP ${LANG_MALAY} "Mencipta pintasan Desktop untuk Multi Rar."
LangString DESC_DESKTOP ${LANG_JAPANESE} "デスクトップに Multi Rar のショートカットを作成します。"
LangString DESC_DESKTOP ${LANG_SIMPCHINESE} "在桌面创建 Multi Rar 快捷方式。"
LangString DESC_DESKTOP ${LANG_KOREAN} "바탕 화면에 Multi Rar 바로 가기를 만듭니다."
LangString DESC_DESKTOP ${LANG_ARABIC} "إنشاء اختصار Multi Rar على سطح المكتب."

Var NoRegistry

Function .onInit
  StrCpy $NoRegistry "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/NOREGISTRY" $R1
  IfErrors +2 0
    StrCpy $NoRegistry "1"
  StrCpy $LANGUAGE ${LANG_INDONESIAN}
  !insertmacro MUI_LANGDLL_DISPLAY
FunctionEnd

Function un.onInit
  StrCpy $NoRegistry "0"
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/NOREGISTRY" $R1
  IfErrors +2 0
    StrCpy $NoRegistry "1"
  !insertmacro MUI_UNGETLANGUAGE
FunctionEnd

Section "$(SEC_CORE)" SecCore
  SectionIn RO
  SetOutPath "$INSTDIR"
  File "..\dist\MultiRar.exe"
  File "..\dist\multirar-cli.exe"
  File "..\dist\multirar_shell_ext.dll"
  File "..\src-tauri\icons\icon.ico"
  File "..\src-tauri\icons\gfn_file_icon.ico"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  ${If} $NoRegistry == "0"
    WriteRegStr HKCU "Software\MultiRar" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "Software\MultiRar" "Language" "$(LANG_CODE)"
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

Section "$(SEC_OCR)" SecOcr
  SetOutPath "$INSTDIR\assets\models"
  File "..\assets\models\text-detection.rten"
  File "..\assets\models\text-recognition.rten"
SectionEnd

Section "$(SEC_SHELL)" SecShell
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
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\DefaultIcon" "" "$INSTDIR\gfn_file_icon.ico,0"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\open\command" "" '"$INSTDIR\${APP_EXE}" --open "%1"'
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\extract_here" "" "Extract Here (Multi Rar)"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\extract_here\command" "" '"$INSTDIR\${APP_EXE}" --extract-here "%1"'
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\test_archive" "" "Test GFN Archive"
    WriteRegStr HKCU "Software\Classes\MultiRar.GFN\shell\test_archive\command" "" '"$INSTDIR\${APP_EXE}" --test-archive "%1"'

    ; Non-destructive Windows Open-With ProgID for direct PDF opening in Multi Rar PDF Studio
    WriteRegStr HKCU "Software\Classes\.pdf\OpenWithProgids" "MultiRar.PDF" ""
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF" "" "Multi Rar PDF Document"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\DefaultIcon" "" "$INSTDIR\gfn_file_icon.ico,0"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\shell\open" "" "Open with Multi Rar PDF Studio"
    WriteRegStr HKCU "Software\Classes\MultiRar.PDF\shell\open\command" "" '"$INSTDIR\${APP_EXE}" --open "%1"'

    ; Ensure Windows 11 Open-With / Applications\MultiRar.exe uses the SABLE file emblem
    WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}" "FriendlyAppName" "${APP_NAME}"
    WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\DefaultIcon" "" "$INSTDIR\gfn_file_icon.ico,0"
    WriteRegStr HKCU "Software\Classes\Applications\${APP_EXE}\shell\open\command" "" '"$INSTDIR\${APP_EXE}" --open "%1"'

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

Section /o "$(SEC_DESKTOP)" SecDesktop
  ${If} $NoRegistry == "0"
    CreateShortcut "$DESKTOP\Multi Rar.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\icon.ico"
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "$(DESC_CORE)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecOcr} "$(DESC_OCR)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecShell} "$(DESC_SHELL)"
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "$(DESC_DESKTOP)"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ${If} $NoRegistry == "0"
    nsExec::ExecToLog 'powershell -NoProfile -Command "Get-AppxPackage -Name MultiRar.ShellExtension -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue"'

    DeleteRegKey HKCU "Software\Classes\.gfn"
    DeleteRegKey HKCU "Software\Classes\MultiRar.GFN"
    DeleteRegKey HKCU "Software\Classes\MultiRar.PDF"
    DeleteRegKey HKCU "Software\Classes\Applications\${APP_EXE}"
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
  Delete "$INSTDIR\gfn_file_icon.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
