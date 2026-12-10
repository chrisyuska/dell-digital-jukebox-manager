# Dell Digital Jukebox Manager (1st Generation)

A modern, cross-platform manager written in **Rust** and **TypeScript** for the original **1st-Generation Dell Digital Jukebox (Dell DJ 15 / DJ 20)**.

Featuring a simulated, interactive retro blue EL-backlit 160×104 LCD screen and physical roller barrel, paired with a modern music library management interface.

---

## Features

- **Interactive Simulated Dell DJ Hardware**:
  - Faithful reproduction of the classic **blue EL-backlit 160×104 LCD screen** with scanlines, pixel font, and high-contrast inverted highlight bars.
  - Interactive **cylindrical scroll barrel roller**: scroll with your mouse wheel or click/drag to navigate on-screen menus and adjust volume.
  - Tactile physical buttons: **Back**, **Home**, **Play/Pause**, **Prev**, and **Next** with live playback progress and animated graphic equalizer bars.
  - Simulated device mode lets you test, explore, and manage your library immediately while waiting for your mini-USB cable to arrive.
- **Modern Music Library Management**:
  - **Storage Gauge**: Visual representation of the 20 GB HDD (music files vs. system firmware partition vs. free space).
  - **Auto-Tagging**: Reads ID3 metadata (Title, Artist, Album, Year, Genre, Track Number, Bitrate) automatically from your audio files.
  - **Drag & Drop Upload**: Drag MP3, WMA, or WAV files directly into the window to transfer them to the jukebox.
  - **Playlist Editor**: Create, view, and delete playlists stored on the player.
  - **Owner Name Editor**: Change the owner name stored in the Dell DJ's EEPROM and displayed on the boot screen.
  - **Folder Auto-Sync**: Scan a local directory (e.g. `~/Music`) and sync new tracks with one click.
- **Cross-Platform Architecture (Linux & Windows)**:
  - Can run as a standalone desktop application via **Tauri v2** or as a zero-dependency local web app via **Rust HTTP Engine**.

---

## Quick Start (Instant Run)

Launch the manager right now:

```bash
cd /home/yuska/apps/dell-digital-jukebox-manager
./start.sh
```

Then open **[http://localhost:5174](http://localhost:5174)** in your web browser.

---

## Connecting Your Dell DJ Hardware

### Automated Driver Detection & 1-Click Install

The manager automatically detects whether the required USB driver is active:
- **If the driver is already installed**: The app remains silent and green—no alerts or prompts are shown.
- **If the driver is missing**: A banner appears with a **1-Click "Install Driver"** button.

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

## Project Structure

```
dell-digital-jukebox-manager/
├── start.sh                      # Quick launcher script
├── Cargo.toml                    # Rust dependencies & server binary
├── package.json                  # Frontend dependencies (Vite + TypeScript)
├── index.html                    # Main UI entry point
├── src/
│   ├── main.ts                   # UI logic, playback simulation, API bridge
│   └── style.css                 # Retro LCD screen styling & modern dark theme
├── src-tauri/
│   ├── Cargo.toml                # Tauri v2 native desktop crate config
│   ├── tauri.conf.json           # Tauri desktop window configuration
│   └── src/
│       ├── main.rs               # Tauri native desktop entry point
│       ├── server_main.rs        # Rust HTTP API engine & static server
│       ├── models.rs             # Track, Playlist, DeviceStatus data structures
│       ├── commands.rs           # Tauri IPC commands
│       └── protocol/
│           ├── dell_dj.rs        # USB PDE protocol & libnjb hardware driver
│           └── simulator.rs      # High-fidelity simulated Dell DJ
└── dist/                         # Compiled production web bundle
```

---

## Compiling as a Native Desktop App (Tauri)

To package as a native `.deb` / `.exe` desktop window:

- On Ubuntu (requires GTK and WebKit dev packages):
  ```bash
  sudo apt install -y libwebkit2gtk-4.1-dev libgtk-3-dev
  npm run tauri build
  ```

- On Windows:
  ```powershell
  npm run tauri build
  ```
