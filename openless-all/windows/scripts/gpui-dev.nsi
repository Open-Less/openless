Unicode true
!include "LogicLib.nsh"
!include "x64.nsh"
Name "OpenLess GPUI Dev"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\OpenLess GPUI Dev"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessGpuiDev"
!define IME_HELPER "$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe"
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
  ${IfNot} ${RunningX64}
    Abort
  ${EndIf}
  ; Do not allow /D= to redirect an elevated TSF payload to the release or a user folder.
  StrCpy $INSTDIR "$PROGRAMFILES64\OpenLess GPUI Dev"
  SetRegView 64
  ReadRegStr $0 HKLM "Software\OpenLessGpuiDev" "MsiRoot"
  StrCmp $0 "" 0 conflict
  IfFileExists "$INSTDIR\openless.exe" 0 done
  ReadRegStr $0 HKLM "${UNINSTALL}" "DisplayIcon"
  StrCmp $0 "$INSTDIR\openless.exe" done
  conflict:
    MessageBox MB_ICONSTOP|MB_OK "Remove the existing OpenLess GPUI Dev installation before switching installer formats." /SD IDOK
    Abort
  done:
FunctionEnd

Function un.onInit
  SetRegView 64
  StrCmp $INSTDIR "$PROGRAMFILES64\OpenLess GPUI Dev" 0 conflict
  ReadRegStr $0 HKLM "${UNINSTALL}" "DisplayIcon"
  StrCmp $0 "$INSTDIR\openless.exe" 0 conflict
  ReadRegStr $0 HKLM "Software\OpenLessGpuiDev" "MsiRoot"
  StrCmp $0 "" done
  conflict:
    Abort
  done:
FunctionEnd

!macro InputService OP
  ClearErrors
  ExecWait '"${IME_HELPER}" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File "$INSTDIR\gpui-dev.ime.ps1" -Operation ${OP}' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
    DetailPrint "OpenLess GPUI Dev: optional TSF ${OP} skipped. Check the registered input provider."
  ${EndIf}
!macroend

Section
  SetRegView 64
  SetShellVarContext all
  SetOutPath "$INSTDIR"
  File /r /x windows-ime "${PAYLOAD}\*"
  ; In-use TSF files are immutable and identified by a digest of the DLL pair.
  SetOverwrite off
  SetOutPath "$INSTDIR\windows-ime\x64"
  File "${PAYLOAD}\windows-ime\x64\${IME_FILE}"
  SetOutPath "$INSTDIR\windows-ime\x86"
  File "${PAYLOAD}\windows-ime\x86\${IME_FILE}"
  SetOverwrite on
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\OpenLess GPUI Dev.lnk" "$INSTDIR\openless.exe"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayName" "OpenLess GPUI Dev"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayIcon" "$INSTDIR\openless.exe"
  WriteRegStr HKLM "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  !insertmacro InputService Install
SectionEnd
Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  !insertmacro InputService Remove
  Delete "$SMPROGRAMS\OpenLess GPUI Dev.lnk"
  Delete "$INSTDIR\openless.exe"
  Delete "$INSTDIR\gpui-dev.ime.ps1"
  Delete /REBOOTOK "$INSTDIR\windows-ime\x64\${IME_FILE}"
  Delete /REBOOTOK "$INSTDIR\windows-ime\x86\${IME_FILE}"
  !include "${LICENSE_DELETE}"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\windows-ime\x64"
  RMDir "$INSTDIR\windows-ime\x86"
  RMDir "$INSTDIR\windows-ime"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL}"
SectionEnd
