# Dell Digital Jukebox Manager (1st Generation)

A modern, cross-platform music manager for the original Dell Digital Jukebox (Dell DJ 15 / DJ 20).

---

## Features

- **Storage Gauge**: Visual representation of the 15/20 GB HDD
- **Auto-Tagging**: Reads ID3 metadata (Title, Artist, Album, Year, Genre, Track Number, Bitrate) automatically
- **Drag & Drop Upload**: Drag MP3 files directly into the window to transfer them to the jukebox
- **Playlist Editor**: Create, view, and delete playlists stored on the player
- **Owner Name Editor**: Change the owner name stored in the Dell DJ's EEPROM and displayed on the boot screen
- **Folder Auto-Sync**: Sync a local folder of music with one click
- **Copy to Computer**: Back up the player's songs into `Artist/Album/NN - Title` folders, with tags and playlists; stops and resumes where it left off
- **Play on Computer**: Play the player's songs through the computer's speakers (MP3, WAV, and WMA on Windows)

---

## Connecting Your Dell DJ Hardware

The 1st-generation Dell DJ speaks Creative's proprietary PDE protocol over USB so a driver is needed.

---

### 1. Windows 10 & 11 Setup

Original Windows XP drivers from 2003 are 32-bit only. Modern Windows communicates with the Dell DJ via Microsoft's built-in **WinUSB** driver:

- **Installer Integration**: The Windows NSIS installer automatically configures and self-signs the WinUSB driver using the **libwdi** engine.
- **Automatic (In-App)**: The app detects the device and installs the driver with 1-click.
- **Manual (Command Prompt)**: Run with Administrator privileges:
  ```cmd
  drivers\wdi-simple.exe -n "Dell Digital Jukebox 1st Gen (15GB/20GB)" -m "Dell" -v 0x413C -p 0x4500 -t 0
  ```
  *(For Pocket DJ use `-p 0x4501`; for Creative Zen use `-v 0x041E -p 0x4111`)*

---

### 2. Ubuntu / Linux Setup

To allow user-space access without needing `sudo`:

1. Install `libnjb-tools`:
   ```bash
   sudo apt update && sudo apt install -y libnjb-tools
   ```

2. Add the udev rules for Dell DJ:
   ```bash
   echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4500", MODE="0666", GROUP="plugdev"' | sudo tee /etc/udev/rules.d/60-dell-dj.rules
   echo 'SUBSYSTEM=="usb", ATTR{idVendor}=="413c", ATTR{idProduct}=="4501", MODE="0666", GROUP="plugdev"' | sudo tee -a /etc/udev/rules.d/60-dell-dj.rules
   sudo udevadm control --reload-rules && sudo udevadm trigger
   ```

---

## Local Development

Launch the manager:

```bash
cd ~/dell-digital-jukebox-manager
./start.sh
```

Then open [http://localhost:5174](http://localhost:5174) in your web browser.

## Compiling as a Native Desktop App (Tauri)

To package as a native `.deb` / `.exe` desktop window locally:

- On Ubuntu / Debian (requires GTK and WebKit dev packages):
  ```bash
  sudo apt install -y libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev patchelf libfuse2
  npm run tauri build
  ```

- On Windows:
  ```powershell
  npm run tauri build
  ```

