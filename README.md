# Dell Digital Jukebox Manager

A modern desktop app for managing the music on a Dell Digital Jukebox, the MP3 player Dell sold in
2003–2005. It runs on Windows and Linux.

Tested with a 1st-generation Dell Digital Jukebox. The 2nd-generation Dell DJ and the Dell Pocket DJ
use the same protocol and are recognized, but haven't been tested yet.

## Why?

Because I found my old jukebox recently and wanted to revive it. The original management software
only runs on Windows XP so here we are.

If you're reviving one, you might want to replace the battery too. They're available online for
less than $20.

## Features

![Dell Digital Jukebox Manager browsing a library and playing a song on the simulated player](docs/ddjm-v0.8.0-demo.gif)

- **Browse**: View the player's music by artist, album, playlist, or genre - with search
- **Playback**: Play the player's songs through the computer's speakers
- **Manage**: Add songs or playlists to your player - or delete them. FLAC, M4A, OGG and AIFF songs are converted to MP3
- **Backup**: Back the player's songs and playlists up into organized folders on your computer
- **Fix titles**: Clean up and edit song titles, artists and albums
- **Emulator**: Don't have a Dell DJ? Play around with a simulated Dell DJ with demo songs

## Install

Download the latest version from the
[Releases page](https://github.com/chrisyuska/dell-digital-jukebox-manager/releases).

### Windows 10 and 11

Run the `-setup.exe` installer. It includes everything the app needs.

The player needs the **libusb-win32** USB driver. The first time you plug it in, the app offers to
install it: click **Install Driver** and approve the administrator prompt, then unplug the player and
plug it back in.

### Debian and Ubuntu

```bash
sudo apt install ./Dell.Digital.Jukebox.Manager_*_amd64.deb
```

The `.deb` package installs libnjb and a udev rule that lets you use the player without `sudo`.
With the AppImage, install `libnjb5` and copy the rule from **USB Setup Guide** in the app's menu yourself.

## Development

You need [Node.js](https://nodejs.org/) 20 or later, [Rust](https://rustup.rs/), and Tauri's
[system dependencies](https://tauri.app/start/prerequisites/) for your platform.

```bash
npm ci
npm run tauri dev     # run the app
npm test              # Rust and TypeScript tests
npm run tauri build   # build installers for this platform
```

On Windows, the app also needs `libnjb.dll` and `wdi-simple.exe`. Build them from an
"x64 Native Tools Command Prompt for VS":

```powershell
pwsh -File drivers\build-libnjb.ps1   # libnjb.dll and libusb0.dll -> src-tauri\binaries
pwsh -File drivers\build-libwdi.ps1   # wdi-simple.exe -> drivers
```

On Linux, `sudo apt install libnjb5`.

Please include logs from **Logs / Diagnostics** in the app's menu in bug reports.

## License

MIT, see [LICENSE](LICENSE). The installers also contain libnjb, libusb-win32, libwdi, libusb, LAME,
Symphonia and the Inter and Jersey 15 fonts, under their own licenses: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

This project isn't affiliated with or endorsed by Dell or Creative Technology. Dell and Dell Digital
Jukebox are trademarks of Dell Inc.; Creative is a trademark of Creative Technology Ltd.
