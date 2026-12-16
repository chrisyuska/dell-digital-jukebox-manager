# Dell Digital Jukebox Manager

A desktop app for managing the music on a Dell Digital Jukebox, the MP3 player Dell sold in
2003–2005. It runs on Windows and Linux.

Tested with a 1st-generation Dell Digital Jukebox. The 2nd-generation Dell DJ and the Dell Pocket DJ
use the same protocol and are recognized, but haven't been tested yet.

## Features

- **Browse** the player's music by artist, album, playlist or genre, or as one list, with search
- **Play on the computer**: play the player's songs through the computer's speakers (MP3 and WAV;
  WMA too on Windows)
- **Add songs**: add MP3, WMA and WAV songs from the computer, picking files or whole folders.
  Songs the player already has are skipped
- **Copy to the computer**: back the player's songs up into `Artist/Album/NN - Title` folders, with
  tags and `.m3u8` playlists. Stop any time; the next copy picks up where it left off
- **Playlists**: create and delete playlists on the player
- **Delete songs** from the player
- **Owner name**: change the name stored on the player
- **Storage**: see how full the drive is
- **Simulator**: with no player plugged in, the app shows a simulated Dell DJ with demo songs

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
With the AppImage, install `libnjb5` and copy the rule from the app's **USB Setup Guide** yourself.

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

The **Logs / Diagnostics** button shows what the app sent to the player and what came back. Please
include it in bug reports.

## License

MIT, see [LICENSE](LICENSE). The installers also contain libnjb, libusb-win32, libwdi, libusb and the
Inter font, under their own licenses: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

This project isn't affiliated with or endorsed by Dell or Creative Technology. Dell and Dell Digital
Jukebox are trademarks of Dell Inc.; Creative is a trademark of Creative Technology Ltd.
