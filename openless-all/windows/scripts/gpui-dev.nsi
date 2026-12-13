Unicode true
Name "OpenLess GPUI Dev"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\OpenLess GPUI Dev"
RequestExecutionLevel admin
SetCompressor /SOLID lzma
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessGpuiDev"
Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles
Section
  SetRegView 64
  SetShellVarContext all
  SetOutPath "$INSTDIR"
  File /r "${PAYLOAD}\*"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\OpenLess GPUI Dev.lnk" "$INSTDIR\openless.exe"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayName" "OpenLess GPUI Dev"
  WriteRegStr HKLM "${UNINSTALL}" "DisplayIcon" "$INSTDIR\openless.exe"
  WriteRegStr HKLM "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
SectionEnd
Section "Uninstall"
  SetRegView 64
  SetShellVarContext all
  Delete "$SMPROGRAMS\OpenLess GPUI Dev.lnk"
  Delete "$INSTDIR\openless.exe"
  Delete "$INSTDIR\windows-ime\x64\OpenLessIme-*.dll"
  Delete "$INSTDIR\windows-ime\x86\OpenLessIme-*.dll"
  Delete "$INSTDIR\licenses\LICENSE*"
  Delete "$INSTDIR\licenses\icons-LICENSE"
  Delete "$INSTDIR\licenses\UPSTREAM.md"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\windows-ime\x64"
  RMDir "$INSTDIR\windows-ime\x86"
  RMDir "$INSTDIR\windows-ime"
  RMDir "$INSTDIR\licenses"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTALL}"
SectionEnd
