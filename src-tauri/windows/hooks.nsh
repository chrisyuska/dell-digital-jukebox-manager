; NSIS Installer Hooks for Dell Digital Jukebox Manager
; Uses libwdi (wdi-simple.exe) to self-sign, stage, and install the WinUSB/libusb0 driver during installation

!macro NSIS_HOOK_PREINSTALL
  ; Close any running instances of the app or njb helper processes so files aren't locked during install/update
  DetailPrint "Stopping existing Dell DJ processes..."
  ; The main binary is named after the Cargo package (dell-dj-manager.exe), not the productName.
  ; Kill it first: it polls the device every 5s and keeps spawning njb-*.exe helpers that load binaries\libusb0.dll.
  ExecWait 'cmd.exe /c taskkill /F /T /IM "dell-dj-manager.exe" >nul 2>&1' $0
  ExecWait 'cmd.exe /c taskkill /F /T /IM "Dell Digital Jukebox Manager.exe" >nul 2>&1' $0
  ExecWait 'cmd.exe /c taskkill /F /T /IM "dell-dj-server.exe" >nul 2>&1' $0
  ; /IM does not reliably expand wildcards; the IMAGENAME filter does
  ExecWait 'cmd.exe /c taskkill /F /FI "IMAGENAME eq njb-*" >nul 2>&1' $0
  ExecWait 'cmd.exe /c taskkill /F /IM "wdi-simple.exe" >nul 2>&1' $0

  Sleep 1000

  ; Clear out files moved aside by earlier installs; any still locked stay until they're released or a reboot
  IfFileExists "$INSTDIR\_stale\*.*" 0 +3
    Delete "$INSTDIR\_stale\*.*"
    RMDir "$INSTDIR\_stale"

  ; An njb-*.exe helper stuck inside a USB driver call can't be killed until the device is unplugged,
  ; and it keeps its own .exe and libusb0.dll locked. Windows won't overwrite or delete a file that's
  ; loaded like that, but it will rename it. So delete each old helper file, and if that fails, move it
  ; into _stale\ under a unique name so the new one can be written without a reboot.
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

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Configuring Dell Digital Jukebox WinUSB driver (libwdi)..."

  StrCpy $1 ""
  IfFileExists "$INSTDIR\drivers\wdi-simple.exe" 0 check_up_dir
    StrCpy $1 "$INSTDIR\drivers\wdi-simple.exe"
    Goto run_driver_install

check_up_dir:
  IfFileExists "$INSTDIR\_up_\drivers\wdi-simple.exe" 0 check_res_dir
    StrCpy $1 "$INSTDIR\_up_\drivers\wdi-simple.exe"
    Goto run_driver_install

check_res_dir:
  IfFileExists "$INSTDIR\resources\drivers\wdi-simple.exe" 0 skip_driver_install
    StrCpy $1 "$INSTDIR\resources\drivers\wdi-simple.exe"

run_driver_install:
  ; 1. Pre-stage driver packages into Windows Driver Store using libwdi extract (-x) and pnputil (type 1 = libusb0)
  DetailPrint "Pre-staging Dell DJ libusb0 driver packages into Windows Driver Store..."
  CreateDirectory "$TEMP\dell_dj_driver_stage\4500"
  ExecWait '"$1" -n "Dell Digital Jukebox" -m "Dell" -v 0x413C -p 0x4500 -t 1 -f "dell_dj_1520.inf" -x -d "$TEMP\dell_dj_driver_stage\4500"' $0
  ExecWait 'pnputil /add-driver "$TEMP\dell_dj_driver_stage\4500\dell_dj_1520.inf" /install' $0

  CreateDirectory "$TEMP\dell_dj_driver_stage\4501"
  ExecWait '"$1" -n "Dell Pocket DJ" -m "Dell" -v 0x413C -p 0x4501 -t 1 -f "dell_dj_pocket.inf" -x -d "$TEMP\dell_dj_driver_stage\4501"' $0
  ExecWait 'pnputil /add-driver "$TEMP\dell_dj_driver_stage\4501\dell_dj_pocket.inf" /install' $0

  CreateDirectory "$TEMP\dell_dj_driver_stage\4111"
  ExecWait '"$1" -n "Dell Digital Jukebox" -m "Creative" -v 0x041E -p 0x4111 -t 1 -f "dell_dj_oem.inf" -x -d "$TEMP\dell_dj_driver_stage\4111"' $0
  ExecWait 'pnputil /add-driver "$TEMP\dell_dj_driver_stage\4111\dell_dj_oem.inf" /install' $0

  ; 2. Also attempt direct install if device is already connected during installation
  DetailPrint "Checking connected Dell DJ hardware..."
  ExecWait '"$1" -n "Dell Digital Jukebox" -m "Dell" -v 0x413C -p 0x4500 -t 1' $0
  ExecWait '"$1" -n "Dell Pocket DJ" -m "Dell" -v 0x413C -p 0x4501 -t 1' $0
  ExecWait '"$1" -n "Dell Digital Jukebox" -m "Creative" -v 0x041E -p 0x4111 -t 1' $0

  RMDir /r "$TEMP\dell_dj_driver_stage"

skip_driver_install:
!macroend
