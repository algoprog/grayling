; Hooks of the NSIS installer (tauri.windows.conf.json, bundle > windows > nsis > installerHooks).
;
; The engine host (grayling.exe, beside the app) keeps running after the app quits: it is one engine per person and computer, shared with
; Hydor and the command line, and it ends by itself after ten idle minutes. A running program cannot be replaced or deleted, so the setup
; and the uninstaller ask it to stop first (`grayling stop`; it does nothing when none runs).
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "$INSTDIR\grayling.exe" 0 +2
    nsExec::Exec '"$INSTDIR\grayling.exe" stop'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  IfFileExists "$INSTDIR\grayling.exe" 0 +2
    nsExec::Exec '"$INSTDIR\grayling.exe" stop'
!macroend
