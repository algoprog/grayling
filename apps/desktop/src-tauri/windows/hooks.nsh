; Hooks of the NSIS installer (tauri.windows.conf.json, bundle > windows > nsis > installerHooks).
;
; The engine host (grayling.exe, beside the app) keeps running after the app quits: it is one engine per person and computer, shared with Hydor and
; the command line, and may be kept alive by Hydor. A running program cannot be replaced or deleted, so before an older copy is installed over and
; before the uninstaller removes anything, the program itself is asked, with two plain calls and no shell and no script:
;   grayling-desktop.exe --quit            the copy that runs ends (it comes back when that has happened, up to 5 s)
;   grayling.exe stop --wait --folder      the host ends (up to 10 s); and, as a last resort, the programs whose file is in this folder (never by name alone)
; (crates/grayling-host/src/cli.rs; docs/notes-windows.md says what the installer starts and why.)
!macro GRAYLING_STOP_RUNNING
  ${If} ${FileExists} "$INSTDIR\grayling-desktop.exe"
    nsExec::Exec '"$INSTDIR\grayling-desktop.exe" --quit'
    Pop $0
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\grayling.exe"
    nsExec::Exec '"$INSTDIR\grayling.exe" stop --wait --folder'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro GRAYLING_STOP_RUNNING
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro GRAYLING_STOP_RUNNING
!macroend

; The template's "Delete the application data" box (or /DELETEAPPDATA) removes the web view's folders of the app (%APPDATA%\com.algoprog.grayling and
; the same under %LOCALAPPDATA%): not what Grayling keeps. When it is ticked, and only then, the data folder %USERPROFILE%\.grayling (settings, the
; sentences it learnt, the models) goes too. Not on an update. A silent uninstall keeps it. Not when the folder is a junction or a symbolic link
; (FILE_ATTRIBUTE_REPARSE_POINT): what it points to is not ours to remove.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    Push $0
    Push $1
    System::Call 'kernel32::GetFileAttributesW(w "$PROFILE\.grayling") i .r0'
    ${If} $0 <> -1
      IntOp $1 $0 & 0x400
      ${If} $1 = 0
        RMDir /r "$PROFILE\.grayling"
      ${Else}
        DetailPrint "$PROFILE\.grayling is a link: not removed"
      ${EndIf}
    ${EndIf}
    Pop $1
    Pop $0
  ${EndIf}
!macroend
