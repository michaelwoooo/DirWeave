; Build with build-dirweave.ps1. Keep the per-user install root and uninstall key stable.
Unicode true
RequestExecutionLevel user
ManifestDPIAware true
SetFont "Microsoft YaHei UI" 9
!include MUI2.nsh
!include LogicLib.nsh
!include x64.nsh
!include WinVer.nsh
!include FileFunc.nsh
!include WordFunc.nsh
!insertmacro VersionCompare

!define ICON "..\crates\app\assets\brand\dirweave.ico"
!define UNINSTALLER "Uninstall-DirWeave.exe"
!ifdef QA_ROOT
  ; Regression builds must not touch the real program, shortcuts or Apps entry.
  !define DEST "${QA_ROOT}\Programs\DirWeave"
  !define START_LINK "${QA_ROOT}\Menu\DirWeave.lnk"
  !define DESK_LINK "${QA_ROOT}\Desktop\DirWeave.lnk"
  !define KEY "Software\DirWeave-Test-${QA_ID}"
!else
  !define DEST "$LOCALAPPDATA\Programs\DirWeave"
  !define START_LINK "$SMPROGRAMS\DirWeave.lnk"
  !define DESK_LINK "$DESKTOP\DirWeave.lnk"
  !define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\DirWeave.Desktop"
!endif

Name "DirWeave ${LABEL}"
OutFile "${OUTPUT}"
InstallDir "${DEST}"
SetCompressor /SOLID lzma
SetCompressorDictSize 32
VIProductVersion "${FILE_VERSION}"
VIAddVersionKey /LANG=2052 "ProductName" "DirWeave"
VIAddVersionKey /LANG=2052 "ProductVersion" "${LABEL}"
VIAddVersionKey /LANG=2052 "FileVersion" "${LABEL}"
VIAddVersionKey /LANG=2052 "FileDescription" "DirWeave 安装程序 (x64)"
VIAddVersionKey /LANG=2052 "CompanyName" "Mr.聽風"
VIAddVersionKey /LANG=2052 "LegalCopyright" "DirWeave © 2026 Mr.聽風; Arke © 2026 Koimsurai"
BrandingText "DirWeave  ·  Mr.聽風"
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_WELCOMEFINISHPAGE_BITMAP "dirweave-wizard.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "dirweave-wizard.bmp"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "dirweave-header.bmp"
!define MUI_HEADERIMAGE_UNBITMAP "dirweave-header.bmp"
!define MUI_WELCOMEPAGE_TITLE "安装 DirWeave ${LABEL}"
!define MUI_WELCOMEPAGE_TEXT "适用于 Windows 的双窗格文件管理器。$\r$\n$\r$\n只为当前用户安装，无需管理员权限。$\r$\n不替换 Windows 文件资源管理器。$\r$\n$\r$\n安装到：$\r$\n%LOCALAPPDATA%\Programs\DirWeave$\r$\n$\r$\n升级前请退出 DirWeave。设置和标签页记录会保留。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\DirWeave.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 DirWeave"
!define MUI_FINISHPAGE_TEXT "DirWeave 已安装。首次打开默认使用经典双窗格。$\r$\n$\r$\n默认自动检查并验证正式版更新。可在“设置 → 关于与更新”中管理。"
!insertmacro MUI_PAGE_FINISH
!define MUI_UNCONFIRMPAGE_TEXT_TOP "将删除 DirWeave 程序及其快捷方式。个人设置、标签页记录和收藏夹会保留。卸载前请先退出 DirWeave。"
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_UNPAGE_FINISH
!insertmacro MUI_LANGUAGE "SimpChinese"

Var Stage
Var FirstInstall
Var StartOwned
Var DeskOwned
Var Lock
Var Updating
Var LaunchAfter
Var LaunchArgs

!macro StopWith code text
  MessageBox MB_ICONSTOP|MB_OK "${text}" /SD IDOK
  SetErrorLevel ${code}
  Abort
!macroend

!macro Init
  SetShellVarContext current
  SetRegView 64
  System::Call 'kernel32::CreateMutexW(p 0, i 0, w "Local\DirWeave.Desktop.Setup") p .r0 ?e'
  Pop $1
  StrCpy $Lock $0
  ${If} $Lock == 0
  ${OrIf} $1 == 183
    !insertmacro StopWith 1618 "另一个 DirWeave 安装或卸载程序正在运行。"
  ${EndIf}
!macroend

!macro CheckClosed
  ${If} ${FileExists} "$INSTDIR\DirWeave.exe"
    ClearErrors
    FileOpen $0 "$INSTDIR\DirWeave.exe" a
    ${If} ${Errors}
      !insertmacro StopWith 32 "无法替换程序文件。请关闭所有 DirWeave 窗口，等待退出后重试。"
    ${EndIf}
    FileClose $0
  ${EndIf}
!macroend

Function .onInit
  !insertmacro Init
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
  ${OrIf} ${AtMostBuild} 17762
    !insertmacro StopWith 1633 "需要 64 位 Windows 10 1809 或更高版本。"
  ${EndIf}
  ; Do not let /D redirect an upgrade or its uninstall record into an unrelated directory.
  StrCpy $INSTDIR "${DEST}"
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  StrCpy $FirstInstall 1
  StrCpy $Updating 0
  StrCpy $LaunchAfter 0
  ${GetParameters} $2
  ClearErrors
  ${GetOptions} $2 "/UPDATE" $3
  ${IfNot} ${Errors}
    ${If} $0 != "$INSTDIR"
    ${OrIfNot} ${FileExists} "$INSTDIR\DirWeave.exe"
    ${OrIfNot} ${FileExists} "$INSTDIR\${UNINSTALLER}"
      !insertmacro StopWith 1605 "自动更新只能用于已有的 DirWeave 安装。"
    ${EndIf}
    StrCpy $Updating 1
    ClearErrors
    ${GetOptions} $2 "/LAUNCH" $3
    ${IfNot} ${Errors}
      StrCpy $LaunchAfter 1
      ; NSIS runs as the current user. Wait for this installer, not the Inno Setup
      ; shell handoff reserved for --after-update 0.
      System::Call 'kernel32::GetCurrentProcessId() i .r4'
      StrCpy $LaunchArgs "--after-update $4"
      ClearErrors
      ${GetOptions} $2 "/BACKGROUND" $3
      ${IfNot} ${Errors}
        StrCpy $LaunchArgs "$LaunchArgs --background"
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ${If} $0 == "$INSTDIR"
    StrCpy $FirstInstall 0
    ReadRegStr $R1 HKCU "${KEY}" "DisplayVersion"
    ReadRegDWORD $R2 HKCU "${KEY}" "EstimatedSize"
    ReadRegStr $1 HKCU "${KEY}" "VersionOrder"
    ${If} $1 == ""
      !insertmacro StopWith 13 "无法确认现有版本，请先检查安装记录。"
    ${EndIf}
    StrCpy $R3 $1
    ${VersionCompare} "$1" "${ORDER}" $2
    ${If} $2 == 1
      !insertmacro StopWith 1638 "已安装较新的 DirWeave，已阻止降级。"
    ${EndIf}
  ${ElseIf} $0 != ""
  ${OrIf} ${FileExists} "$INSTDIR\DirWeave.exe"
  ${OrIf} ${FileExists} "$INSTDIR\${UNINSTALLER}"
  ${OrIf} ${FileExists} "$INSTDIR\LICENSE.txt"
  ${OrIf} ${FileExists} "$INSTDIR\NOTICE.txt"
    !insertmacro StopWith 80 "安装位置已被其他文件占用，请先检查 $INSTDIR。"
  ${EndIf}
FunctionEnd

; All new files are extracted before any existing file is moved. Only installer-owned
; filenames are touched. Keep the previous files until registration succeeds.
!macro Replace name
  ${If} ${FileExists} "$INSTDIR\${name}"
    Rename "$INSTDIR\${name}" "$Stage\${name}.prev"
    IfErrors rollback
  ${EndIf}
  Rename "$Stage\${name}" "$INSTDIR\${name}"
  IfErrors rollback
!macroend
!macro Restore name
  ${If} ${FileExists} "$Stage\${name}.prev"
    Delete "$INSTDIR\${name}"
    Rename "$Stage\${name}.prev" "$INSTDIR\${name}"
  ${ElseIfNot} ${FileExists} "$Stage\${name}"
    Delete "$INSTDIR\${name}"
  ${EndIf}
!macroend
!macro CleanStage
  Delete "$Stage\DirWeave.exe"
  Delete "$Stage\${UNINSTALLER}"
  Delete "$Stage\LICENSE.txt"
  Delete "$Stage\NOTICE.txt"
  RMDir "$Stage"
!macroend

Section "主程序及开始菜单" Main
  SectionIn RO
  ; The old process initiates the update during shutdown. Never force it or a
  ; second window to exit. A busy installation can retry on the next exit.
  ${If} $Updating == 1
    StrCpy $1 150
    ${DoWhile} $1 > 0
      ClearErrors
      FileOpen $0 "$INSTDIR\DirWeave.exe" a
      ${IfNot} ${Errors}
        FileClose $0
        ${ExitDo}
      ${EndIf}
      Sleep 200
      IntOp $1 $1 - 1
    ${Loop}
  ${EndIf}
  !insertmacro CheckClosed
  ClearErrors
  CreateDirectory "$INSTDIR"
  IfErrors failed
  GetTempFileName $Stage "$INSTDIR"
  IfErrors failed
  Delete "$Stage"
  CreateDirectory "$Stage"
  IfErrors failed
  SetOutPath "$Stage"
  IfErrors extract_failed
  SetOverwrite on
  File /oname=DirWeave.exe "${PAYLOAD}"
  File /oname=LICENSE.txt "..\LICENSE"
  File /oname=NOTICE.txt "..\NOTICE"
  WriteUninstaller "$Stage\${UNINSTALLER}"
  IfErrors extract_failed
  SetOutPath "$INSTDIR"
  !insertmacro Replace "LICENSE.txt"
  !insertmacro Replace "NOTICE.txt"
  !insertmacro Replace "${UNINSTALLER}"
  !insertmacro Replace "DirWeave.exe"
  ClearErrors
  ExecWait '"$INSTDIR\DirWeave.exe" --version' $0
  IfErrors rollback
  IntCmp $0 0 +1 rollback rollback
  WriteRegStr HKCU "${KEY}" "DisplayName" "DirWeave"
  WriteRegStr HKCU "${KEY}" "Publisher" "Mr.聽風"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" '"$INSTDIR\DirWeave.exe",0'
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\${UNINSTALLER}"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\${UNINSTALLER}" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
  WriteRegDWORD HKCU "${KEY}" "EstimatedSize" ${SIZE_KB}
  IfErrors rollback
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${LABEL}"
  WriteRegStr HKCU "${KEY}" "VersionOrder" "${ORDER}"
  IfErrors rollback
  ${If} $LaunchAfter == 1
    ClearErrors
    Exec '"$INSTDIR\DirWeave.exe" $LaunchArgs'
    IfErrors rollback
  ${EndIf}
  Delete "$Stage\DirWeave.exe.prev"
  Delete "$Stage\${UNINSTALLER}.prev"
  Delete "$Stage\LICENSE.txt.prev"
  Delete "$Stage\NOTICE.txt.prev"
  RMDir "$Stage"
  ${IfNot} ${FileExists} "${START_LINK}"
    ClearErrors
    CreateShortcut "${START_LINK}" "$INSTDIR\DirWeave.exe"
    ${IfNot} ${Errors}
      WriteRegDWORD HKCU "${KEY}" "StartLink" 1
    ${EndIf}
  ${EndIf}
  Goto done
rollback:
  !insertmacro Restore "DirWeave.exe"
  !insertmacro Restore "${UNINSTALLER}"
  !insertmacro Restore "NOTICE.txt"
  !insertmacro Restore "LICENSE.txt"
  ${If} $FirstInstall == 1
    DeleteRegKey HKCU "${KEY}"
  ${Else}
    WriteRegStr HKCU "${KEY}" "DisplayVersion" "$R1"
    WriteRegDWORD HKCU "${KEY}" "EstimatedSize" $R2
    WriteRegStr HKCU "${KEY}" "VersionOrder" "$R3"
  ${EndIf}
extract_failed:
  SetOutPath "$INSTDIR"
  !insertmacro CleanStage
failed:
  ${If} $Updating == 1
    ${If} ${FileExists} "$EXEPATH.minisig"
      Rename "$EXEPATH.minisig" "$EXEPATH.failed"
    ${EndIf}
    ${If} $LaunchAfter == 1
    ${AndIf} ${FileExists} "$INSTDIR\DirWeave.exe"
      Exec '"$INSTDIR\DirWeave.exe" $LaunchArgs'
    ${EndIf}
  ${EndIf}
  !insertmacro StopWith 1603 "无法完成安装，请检查可用空间、目录权限和程序是否已经退出。"
done:
SectionEnd

Section /o "创建桌面快捷方式" Desktop
  ${IfNot} ${FileExists} "${DESK_LINK}"
    ClearErrors
    CreateShortcut "${DESK_LINK}" "$INSTDIR\DirWeave.exe"
    ${IfNot} ${Errors}
      WriteRegDWORD HKCU "${KEY}" "DesktopLink" 1
    ${EndIf}
  ${EndIf}
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${Main} "安装应用和许可文件。不会接管系统文件夹，也不会改动 Arke 或便携版的配置。"
  !insertmacro MUI_DESCRIPTION_TEXT ${Desktop} "在当前用户的桌面创建 DirWeave 快捷方式。升级会保留已有快捷方式。"
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function un.onInit
  !insertmacro Init
  ReadRegStr $0 HKCU "${KEY}" "InstallLocation"
  ${If} $INSTDIR != "${DEST}"
  ${OrIf} $INSTDIR != $0
    !insertmacro StopWith 1605 "安装位置与记录不一致，已停止卸载。"
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro CheckClosed
  ClearErrors
  ${If} ${FileExists} "$INSTDIR\DirWeave.exe"
    Delete "$INSTDIR\DirWeave.exe"
    ${If} ${Errors}
      !insertmacro StopWith 32 "请完全退出 DirWeave 后再卸载。"
    ${EndIf}
  ${EndIf}
  ReadRegDWORD $StartOwned HKCU "${KEY}" "StartLink"
  ReadRegDWORD $DeskOwned HKCU "${KEY}" "DesktopLink"
  ${If} $StartOwned == 1
    Delete "${START_LINK}"
  ${EndIf}
  ${If} $DeskOwned == 1
    Delete "${DESK_LINK}"
  ${EndIf}
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\NOTICE.txt"
  Delete "$INSTDIR\${UNINSTALLER}"
  DeleteRegKey HKCU "${KEY}"
  RMDir "$INSTDIR"
SectionEnd
