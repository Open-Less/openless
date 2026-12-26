!define OPENLESS_IME_BUILD_TAG "${__DATE__}_${__TIME__}"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" ":" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" "/" "-"
!searchreplace OPENLESS_IME_BUILD_TAG "${OPENLESS_IME_BUILD_TAG}" " " "_"
!define OPENLESS_IME_FILENAME "OpenLessIme-${VERSION}-${OPENLESS_IME_BUILD_TAG}.dll"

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
