!define OPENLESS_IME_BUILD_TAG "${__DATE__}_${__TIME__}"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" ":" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" "/" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" " " "_"
!define OPENLESS_IME_FILENAME "OpenLessIme-${VERSION}-${OPENLESS_IME_BUILD_TAG}.dll"

; Tauri creates $INSTDIR before calling NSIS_HOOK_PREINSTALL. Select the
; Administrators group already present in this elevated process as owner
; before the first SetOutPath, so CREATOR OWNER is not a per-user grant.
; Existing directories and ACLs remain subject to the native path checks.
Section "-OpenLess machine file owner"
  Push $0
  Push $1
  Push $2
  Push $3
  StrCpy $3 0
  System::Call 'kernel32::GetCurrentProcess() p.r0'
  ; TOKEN_ADJUST_DEFAULT only. TOKEN_OWNER contains one pointer to the SID.
  System::Call 'advapi32::OpenProcessToken(p r0, i 0x0080, *p .r1) i.r0'
  ${If} $0 != 0
    System::Call 'advapi32::ConvertStringSidToSidW(w "S-1-5-32-544", *p .r2) i.r0'
    ${If} $0 != 0
      System::Call 'advapi32::SetTokenInformation(p r1, i 4, *p r2, i ${NSIS_PTR_SIZE}) i.r3'
      System::Call 'kernel32::LocalFree(p r2)'
    ${EndIf}
    System::Call 'kernel32::CloseHandle(p r1)'
  ${EndIf}
  ${If} $3 != 1
    DetailPrint "OpenLess could not select a machine owner for new installation files"
    SetErrorLevel 0x40004
    Abort
  ${EndIf}
  Pop $3
  Pop $2
  Pop $1
  Pop $0
SectionEnd

!macro OPENLESS_IME_STAGE_AND_REPLACE PLATFORM_DIR ENV_VAR FAILURE_CODE
  ; Install each build under a new name. TSF client processes can keep an old
  ; DLL mapped for their whole lifetime, so reusing a release path can leave the
  ; installer unable to replace the file or the registry pointing at old code.
  SetOutPath "$INSTDIR\windows-ime\${PLATFORM_DIR}"
  File /oname=${OPENLESS_IME_FILENAME} "$%${ENV_VAR}%"
  ${IfNot} ${FileExists} "$INSTDIR\windows-ime\${PLATFORM_DIR}\${OPENLESS_IME_FILENAME}"
    DetailPrint "OpenLess TSF IME ${PLATFORM_DIR} DLL staging failed"
    SetErrorLevel ${FAILURE_CODE}
    Abort
  ${EndIf}
!macroend

; Both installer and uninstaller carry their own helper. Never execute a
; previous install, a registry path or a file supplied by the installing user.
!macro OPENLESS_IME_APPLY ACTION PHASE
  Push $R8
  Push $R9
  ; Silent installers have no visible DetailPrint output. Preserve the phase
  ; and helper status, including failures before the helper can run.
  StrCpy $R9 65535
  ClearErrors
  GetTempFileName $R8 "$COMMONFILES64"
  ${IfNot} ${Errors}
    StrCpy $R9 65534
    SetOverwrite on
    File /oname=$R8 "$%OPENLESS_IME_SETUP_EXE%"
    SetOverwrite lastused
    ${IfNot} ${Errors}
      ExecWait '"$R8" ${ACTION} "$INSTDIR\." "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}" "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"' $R9
      ${If} ${Errors}
        StrCpy $R9 65533
      ${EndIf}
    ${EndIf}
    Delete "$R8"
  ${EndIf}
  ${If} $R9 != 0
    DetailPrint "OpenLess TSF ${ACTION} failed with exit code $R9"
    ${If} $R9 == 5
      DetailPrint "Choose a local folder managed by administrators, such as Program Files."
    ${EndIf}
    IntOp $R9 $R9 & 0xFFFF
    IntOp $R9 $R9 | ${PHASE}
    SetErrorLevel $R9
    Pop $R9
    Pop $R8
    Abort
  ${EndIf}
  Pop $R9
  Pop $R8
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${IfNot} ${RunningX64}
    DetailPrint "OpenLess requires 64-bit Windows"
    SetErrorLevel 0x40003
    Abort
  ${EndIf}
  !insertmacro OPENLESS_IME_APPLY preflight 0x10000
  !insertmacro OPENLESS_IME_STAGE_AND_REPLACE "x64" "OPENLESS_IME_DLL_X64" 0x40001
  !insertmacro OPENLESS_IME_STAGE_AND_REPLACE "x86" "OPENLESS_IME_DLL_X86" 0x40002
  SetOutPath "$INSTDIR"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !insertmacro OPENLESS_IME_APPLY install 0x20000
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro OPENLESS_IME_APPLY uninstall 0x30000
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Remove this build only. Loaded DLLs are released at reboot.
  Delete /REBOOTOK "$INSTDIR\windows-ime\x64\${OPENLESS_IME_FILENAME}"
  Delete /REBOOTOK "$INSTDIR\windows-ime\x86\${OPENLESS_IME_FILENAME}"
  RMDir /REBOOTOK "$INSTDIR\windows-ime\x64"
  RMDir /REBOOTOK "$INSTDIR\windows-ime\x86"
  RMDir /REBOOTOK "$INSTDIR\windows-ime"
!macroend
