# Dell Digital Jukebox Manager

A desktop app for managing the music on a Dell Digital Jukebox, the hard-drive MP3 player Dell sold
in 2003–2005. It runs on Windows, Linux and macOS.

Tested with a 1st-generation Dell Digital Jukebox. The 2nd-generation Dell DJ and the Dell Pocket DJ
use the same protocol and are recognized, but haven't been tested yet: reports are welcome.

## Features

- **Browse** the player's music by artist, album, playlist or genre, or as one list, with search
- **Play on the computer**: play the player's songs through the computer's speakers (MP3 and WAV;
  WMA too on Windows)
- **Copy to the computer**: back the player's songs up into `Artist/Album/NN - Title` folders, with
  tags and `.m3u8` playlists. Stop any time; the next copy picks up where it left off
- **Playlists**: create and delete playlists on the player
- **Delete songs** from the player
- **Owner name**: change the name stored on the player
- **Storage**: see how full the drive is
- **Simulator**: with no player plugged in, the app shows a simulated Dell DJ with demo songs

Adding songs to the player isn't available yet.

## Install

Download the latest version from the
[Releases page](https://github.com/chrisyuska/dell-digital-jukebox-manager/releases).

### Windows 10 and 11

Run the `-setup.exe` installer. It includes everything the app needs.

The player needs the **libusb-win32** USB driver. The first time you plug it in, the app offers to
install it: click **Install Driver** and approve the administrator prompt, then unplug the player and
plug it back in. You don't need Zadig. If Zadig already gave the player a different driver (WinUSB
or libusbK), the app offers to switch it, because the tools it uses only work with libusb-win32.

Windows may warn that the installer is from an unknown publisher: it isn't code-signed yet.

### Debian and Ubuntu

```bash
sudo apt install ./Dell.Digital.Jukebox.Manager_*_amd64.deb libnjb-tools
```

The `.deb` package installs a udev rule that lets you use the player without `sudo`. With the
AppImage, install `libnjb-tools` and copy the rule from the app's **USB Setup Guide** yourself.

### macOS

The app talks to the player through libnjb's command-line tools, and there's no ready-made macOS
package of them. Build [libnjb 2.2.7](https://sourceforge.net/projects/libnjb/files/libnjb/2.2.7/)
from source (it needs `libusb-compat`) and copy its sample programs (`njb-tracks`, `njb-gettr`,
`njb-pl`, …) to `/usr/local/bin` or `/opt/homebrew/bin`.

## How it works

Dell's jukeboxes were made by Creative and speak Creative's PDE protocol over USB (USB IDs
`041E:4111`, `041E:4126` and `041E:4127`). The app runs the sample programs from
[libnjb](https://libnjb.sourceforge.net/) to read and change what's on the player, and uses libusb to
notice when one is plugged in. On Windows, the installer includes libnjb's tools built against
libusb-win32, and [libwdi](https://github.com/pbatard/libwdi) to install the driver.

## Development

You need [Node.js](https://nodejs.org/) 20 or later, [Rust](https://rustup.rs/), and Tauri's
[system dependencies](https://tauri.app/start/prerequisites/) for your platform.

```bash
npm ci
npm run tauri dev     # run the app
npm test              # Rust and TypeScript tests
npm run tauri build   # build installers for this platform
```

The page doesn't work in a plain browser: it needs the app around it.

On Windows, the app also needs libnjb's tools and `wdi-simple.exe`. Build them from an
"x64 Native Tools Command Prompt for VS":

```powershell
pwsh -File drivers\build-libnjb.ps1   # njb-*.exe and libusb0.dll -> src-tauri\binaries
pwsh -File drivers\build-libwdi.ps1   # wdi-simple.exe -> drivers
```

On Linux, `sudo apt install libnjb-tools`; on macOS, see above.

The **Logs / Diagnostics** button shows what the app sent to the player and what came back. Please
include it in bug reports.

## License

MIT, see [LICENSE](LICENSE). The installers also contain libnjb, libusb-win32, libwdi, libusb and the
Inter font, under their own licenses: see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

This project isn't affiliated with or endorsed by Dell or Creative Technology. Dell and Dell Digital
Jukebox are trademarks of Dell Inc.; Creative is a trademark of Creative Technology Ltd.
