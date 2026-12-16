; NSIS Installer Hooks for Dell Digital Jukebox Manager
; Uses libwdi (wdi-simple.exe) to self-sign, stage, and install the WinUSB/libusb0 driver during installation

!macro NSIS_HOOK_PREINSTALL
  ; Close any running instances of the app or njb helper processes so files aren't locked during install/update
  DetailPrint "Checking for running instances..."
  nsExec::Exec 'taskkill /F /IM "Dell Digital Jukebox Manager.exe" /T'
  nsExec::Exec 'taskkill /F /IM "dell-dj-server.exe" /T'
  nsExec::Exec 'taskkill /F /IM "njb-handshake.exe" /T'
  nsExec::Exec 'taskkill /F /IM "njb-getowner.exe" /T'
  nsExec::Exec 'taskkill /F /IM "njb-getusage.exe" /T'
  nsExec::Exec 'taskkill /F /IM "njb-tracks.exe" /T'
  nsExec::Exec 'taskkill /F /IM "njb-playlists.exe" /T'
  Sleep 1000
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
