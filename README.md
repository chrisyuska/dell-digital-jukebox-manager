# Dell Digital Jukebox Manager (1st Generation)

A modern, cross-platform manager for the original **1st-Generation Dell Digital Jukebox (Dell DJ 15 / DJ 20)**.

---

## Features

- **Storage Gauge**: Visual representation of the 20 GB HDD (music files vs. system firmware partition vs. free space).
- **Auto-Tagging**: Reads ID3 metadata (Title, Artist, Album, Year, Genre, Track Number, Bitrate) automatically from your audio files.
- **Drag & Drop Upload**: Drag MP3, WMA, or WAV files directly into the window to transfer them to the jukebox.
- **Playlist Editor**: Create, view, and delete playlists stored on the player.
- **Owner Name Editor**: Change the owner name stored in the Dell DJ's EEPROM and displayed on the boot screen.
- **Folder Auto-Sync**: Scan a local directory (e.g. `~/Music`) and sync new tracks with one click.

---

## Connecting Your Dell DJ Hardware

### Automated Driver Detection & 1-Click Install

The manager automatically detects whether the required USB driver is active and a banner appears with a **1-Click "Install Driver"** button if missing.

---

### 1. Windows 10 & 11 Setup

Original Windows XP drivers from 2003 are 32-bit only. Modern Windows communicates with the Dell DJ via Microsoft's built-in **WinUSB** driver:

- **Automatic (In-App)**: The app detects the device and installs the included `drivers/dell_dj_winusb.inf` with one click. No third-party downloads are required.
- **Manual (Command Prompt)**: Run in an Administrator Command Prompt:
  ```cmd
  pnputil /add-driver drivers\dell_dj_winusb.inf /install
  ```

---

### 2. Ubuntu / Linux Setup

The 1st-generation Dell DJ speaks Creative's proprietary PDE protocol over USB (Vendor ID `0x413c`, Product ID `0x4500`).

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

3. Connect your Dell DJ with the mini-USB cable. The manager will detect it automatically!

---

## Local Development

Launch the manager:

```bash
cd ~/dell-digital-jukebox-manager
./start.sh
```

Then open **[http://localhost:5174](http://localhost:5174)** in your web browser.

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

