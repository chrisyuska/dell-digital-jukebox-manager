; NSIS Installer Hooks for Dell Digital Jukebox Manager
; Uses libwdi (wdi-simple.exe) to self-sign and install the WinUSB driver during installation

!macro NSIS_HOOK_POSTINSTALL
  DetailPrint "Configuring Dell Digital Jukebox WinUSB driver (libwdi)..."

  StrCpy $1 ""
  IfFileExists "$INSTDIR\drivers\wdi-simple.exe" 0 check_up_dir
    StrCpy $1 "$INSTDIR\drivers\wdi-simple.exe"
    Goto run_driver_install

check_up_dir:
  IfFileExists "$INSTDIR\_up_\drivers\wdi-simple.exe" 0 skip_driver_install
    StrCpy $1 "$INSTDIR\_up_\drivers\wdi-simple.exe"

run_driver_install:
  DetailPrint "Installing WinUSB driver for Dell Digital Jukebox (0x413C:0x4500)..."
  ExecWait '"$1" -n "Dell Digital Jukebox 1st Gen (15GB/20GB)" -m "Dell" -v 0x413C -p 0x4500 -t 0' $0
  DetailPrint "libwdi exit code for Dell DJ 15/20: $0"

  DetailPrint "Installing WinUSB driver for Dell Pocket DJ (0x413C:0x4501)..."
  ExecWait '"$1" -n "Dell Pocket DJ" -m "Dell" -v 0x413C -p 0x4501 -t 0' $0
  DetailPrint "libwdi exit code for Dell Pocket DJ: $0"

  DetailPrint "Installing WinUSB driver for Creative Nomad Jukebox Zen (0x041E:0x4111)..."
  ExecWait '"$1" -n "Creative Nomad Jukebox Zen (PDE)" -m "Creative" -v 0x041E -p 0x4111 -t 0' $0
  DetailPrint "libwdi exit code for Creative Zen: $0"

skip_driver_install:
!macroend
