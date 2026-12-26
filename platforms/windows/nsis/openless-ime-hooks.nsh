!define OPENLESS_IME_BUILD_TAG "${__DATE__}_${__TIME__}"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" ":" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" "/" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" " " "_"
!define OPENLESS_IME_FILENAME "OpenLessIme-${VERSION}-${OPENLESS_IME_BUILD_TAG}.dll"

!define OPENLESS_IME_DIAGNOSTIC_FILE "$TEMP\openless-ime-install-diagnostic.ndjson"

; Diagnostic writes are best-effort and never change the installer outcome.
!macro OPENLESS_IME_DIAGNOSTIC_EVENT STAGE
  Push $0
  Push $R9
  StrCpy $R9 $0
  ClearErrors
  FileOpen $0 "${OPENLESS_IME_DIAGNOSTIC_FILE}" a
  ${IfNot} ${Errors}
    FileWrite $0 "{$\"schema$\":$\"openless.windows-installer.v1$\",$\"probe_id$\":$\"P4$\",$\"stage$\":$\"${STAGE}$\",$\"code$\":$\"$R9$\"}$\r$\n"
    FileClose $0
  ${EndIf}
  Pop $R9
  Pop $0
!macroend

!macro OPENLESS_IME_ABORT_IF_FAILED EXIT_CODE LABEL
  ${If} ${EXIT_CODE} != 0
    DetailPrint "OpenLess TSF IME ${LABEL} failed with exit code ${EXIT_CODE}"
    Abort
  ${EndIf}
!macroend

!macro OPENLESS_IME_REGISTER_X64
  ${If} ${RunningX64}
    DetailPrint "Registering OpenLess x64 TSF IME"
    StrCpy $0 -1
    ${If} ${FileExists} "$WINDIR\Sysnative\regsvr32.exe"
      ExecWait '"$WINDIR\Sysnative\regsvr32.exe" /s "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"' $0
    ${Else}
      ${DisableX64FSRedirection}
      ExecWait '"$WINDIR\System32\regsvr32.exe" /s "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"' $0
      ${EnableX64FSRedirection}
    ${EndIf}
    !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT register_x64_result
    !insertmacro OPENLESS_IME_ABORT_IF_FAILED $0 "x64 registration"
  ${EndIf}
!macroend

; Only run the DLL embedded by this installer. The DLL checks the current
; COM owner before removing its registration and the shared speech profile.
!macro OPENLESS_IME_UNREGISTER_X64
  ${If} ${RunningX64}
  ${AndIf} ${FileExists} "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"
    StrCpy $0 -1
    ${If} ${FileExists} "$WINDIR\Sysnative\regsvr32.exe"
      ExecWait '"$WINDIR\Sysnative\regsvr32.exe" /s /u "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"' $0
    ${Else}
      ${DisableX64FSRedirection}
      ExecWait '"$WINDIR\System32\regsvr32.exe" /s /u "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"' $0
      ${EnableX64FSRedirection}
    ${EndIf}
    !insertmacro OPENLESS_IME_ABORT_IF_FAILED $0 "x64 unregistration"
  ${EndIf}
!macroend

!macro OPENLESS_IME_UNREGISTER_X86
  ${If} ${FileExists} "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"
    StrCpy $0 -1
    ${If} ${RunningX64}
      ExecWait '"$WINDIR\SysWOW64\regsvr32.exe" /s /u "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"' $0
    ${Else}
      ExecWait '"$WINDIR\System32\regsvr32.exe" /s /u "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"' $0
    ${EndIf}
    !insertmacro OPENLESS_IME_ABORT_IF_FAILED $0 "x86 unregistration"
  ${EndIf}
!macroend

!macro OPENLESS_IME_REGISTER_X86
  DetailPrint "Registering OpenLess x86 TSF IME"
  StrCpy $0 -1
  ${If} ${RunningX64}
    ExecWait '"$WINDIR\SysWOW64\regsvr32.exe" /s "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"' $0
  ${Else}
    ExecWait '"$WINDIR\System32\regsvr32.exe" /s "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"' $0
  ${EndIf}
  ${If} $0 != 0
    StrCpy $1 $0
    !insertmacro OPENLESS_IME_UNREGISTER_X64
    StrCpy $0 $1
  ${EndIf}
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT register_x86_result
  !insertmacro OPENLESS_IME_ABORT_IF_FAILED $0 "x86 registration"
!macroend

!macro OPENLESS_IME_DELETE_LEGACY PLATFORM_DIR
  Delete /REBOOTOK "$INSTDIR\windows-ime\${PLATFORM_DIR}\OpenLessIme.dll"
  ${If} ${FileExists} "$INSTDIR\windows-ime\${PLATFORM_DIR}\OpenLessIme.dll"
    !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT legacy_${PLATFORM_DIR}_pending_reboot
    DetailPrint "OpenLess TSF IME ${PLATFORM_DIR} legacy DLL deletion deferred until reboot"
    SetRebootFlag true
  ${EndIf}
!macroend

!macro OPENLESS_IME_STAGE_AND_REPLACE PLATFORM_DIR ENV_VAR
  ; Install each build under a new name. TSF client processes can keep an old
  ; DLL mapped for their whole lifetime, so reusing a release path can leave the
  ; installer unable to replace the file or the registry pointing at old code.
  SetOutPath "$INSTDIR\windows-ime\${PLATFORM_DIR}"
  File /oname=${OPENLESS_IME_FILENAME} "$%${ENV_VAR}%"
  ${IfNot} ${FileExists} "$INSTDIR\windows-ime\${PLATFORM_DIR}\${OPENLESS_IME_FILENAME}"
    !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT stage_${PLATFORM_DIR}_missing
    DetailPrint "OpenLess TSF IME ${PLATFORM_DIR} DLL staging failed"
    Abort
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  ; RegisterComServer replaces each old path only after both new DLLs are staged.
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT preinstall_begin
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT stage_x64_begin
  !insertmacro OPENLESS_IME_STAGE_AND_REPLACE "x64" "OPENLESS_IME_DLL_X64"
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT stage_x64_complete
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT stage_x86_begin
  !insertmacro OPENLESS_IME_STAGE_AND_REPLACE "x86" "OPENLESS_IME_DLL_X86"
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT stage_x86_complete

  SetOutPath "$INSTDIR"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro OPENLESS_IME_DIAGNOSTIC_EVENT postinstall_begin
  !insertmacro OPENLESS_IME_REGISTER_X64
  !insertmacro OPENLESS_IME_REGISTER_X86
  !insertmacro OPENLESS_IME_DELETE_LEGACY "x64"
  !insertmacro OPENLESS_IME_DELETE_LEGACY "x86"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro OPENLESS_IME_UNREGISTER_X86
  !insertmacro OPENLESS_IME_UNREGISTER_X64
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Running TSF clients may still keep an OpenLessIme DLL mapped during uninstall.
  ; /REBOOTOK removes unlocked files immediately and defers locked ones until reboot.
  Delete /REBOOTOK "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"
  Delete /REBOOTOK "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"
  RMDir /REBOOTOK "$INSTDIR\windows-ime\x64"
  RMDir /REBOOTOK "$INSTDIR\windows-ime\x86"
  RMDir /REBOOTOK "$INSTDIR\windows-ime"
!macroend
