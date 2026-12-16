; NSIS Installer Hooks for Dell Digital Jukebox Manager
; Frees files the previous version may still have locked, so updates don't need a reboot

!macro NSIS_HOOK_PREINSTALL
  ; Close the app so its files aren't locked during install/update
  DetailPrint "Stopping existing Dell DJ processes..."
  ; The main binary is named after the Cargo package (dell-dj-manager.exe), not the productName.
  ; It loads binaries\libnjb.dll and binaries\libusb0.dll.
  ExecWait 'cmd.exe /c taskkill /F /T /IM "dell-dj-manager.exe" >nul 2>&1' $0
  ExecWait 'cmd.exe /c taskkill /F /T /IM "Dell Digital Jukebox Manager.exe" >nul 2>&1' $0
  ; Versions before 0.5 ran njb-*.exe helpers instead. /IM does not reliably expand wildcards; the IMAGENAME filter does
  ExecWait 'cmd.exe /c taskkill /F /FI "IMAGENAME eq njb-*" >nul 2>&1' $0
  ExecWait 'cmd.exe /c taskkill /F /IM "wdi-simple.exe" >nul 2>&1' $0

  Sleep 1000

  ; Clear out files moved aside by earlier installs; any still locked stay until they're released or a reboot
  IfFileExists "$INSTDIR\_stale\*.*" 0 +3
    Delete "$INSTDIR\_stale\*.*"
    RMDir "$INSTDIR\_stale"

  ; A process stuck inside a USB driver call (the app, or an older version's njb-*.exe helper) can't
  ; be killed until the device is unplugged, and it keeps its DLLs locked. Windows won't overwrite or
  ; delete a file that's loaded like that, but it will rename it. So delete each old file in binaries\,
  ; and if that fails, move it into _stale\ under a unique name so the new one can be written without
  ; a reboot. (This also clears out the njb-*.exe files older versions installed.)
  ; Never Delete /REBOOTOK a path inside binaries\: that would delete the NEW file at the next reboot.
  StrCpy $2 0
  FindFirst $0 $1 "$INSTDIR\binaries\*.*"
  dj_aside_loop:
    StrCmp $1 "" dj_aside_done
    StrCmp $1 "." dj_aside_next
    StrCmp $1 ".." dj_aside_next
    ClearErrors
    Delete "$INSTDIR\binaries\$1"
    IfErrors 0 dj_aside_next
    CreateDirectory "$INSTDIR\_stale"
    dj_aside_name:
      IntOp $2 $2 + 1
      IfFileExists "$INSTDIR\_stale\$1.$2" dj_aside_name
    ClearErrors
    Rename "$INSTDIR\binaries\$1" "$INSTDIR\_stale\$1.$2"
    IfErrors 0 dj_aside_moved
      DetailPrint "Could not move locked file $1 aside"
      Goto dj_aside_next
    dj_aside_moved:
      DetailPrint "Moved locked file $1 aside"
      ; Safe here: this path is the renamed copy, never a file this installer writes
      Delete /REBOOTOK "$INSTDIR\_stale\$1.$2"
  dj_aside_next:
    FindNext $0 $1
    Goto dj_aside_loop
  dj_aside_done:
  FindClose $0
!macroend

; No driver step here. This per-user installer runs without administrator rights (Tauri's
; "currentUser" mode), and installing a driver needs them: wdi-simple.exe and pnputil would just
; fail. Instead, when a player is plugged in without the libusb-win32 driver, the app shows an
; "Install Driver" banner that runs the install with one administrator prompt (driver_detector.rs).
