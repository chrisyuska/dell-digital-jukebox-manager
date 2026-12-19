# Third-party software

Dell Digital Jukebox Manager is MIT-licensed (see `LICENSE`). The app and its installers also
contain the software below, each under its own license.

## libnjb 2.2.7 (Windows installer)

`libnjb.dll`, which talks to the player, is built from the unmodified 2.2.7 source except for a
build fix (MSVC `snprintf`); see `drivers/build-libnjb.ps1`. On Linux the app uses the
distribution's libnjb package instead.

- Source: https://sourceforge.net/projects/libnjb/files/libnjb/2.2.7/
- License: BSD 3-clause. Copyright (c) 2001, John Mechalas, and the libnjb contributors.

> Redistribution and use in source and binary forms, with or without modification, are permitted
> provided that the following conditions are met: Redistributions of source code must retain the
> above copyright notice, this list of conditions and the following disclaimer. Redistributions in
> binary form must reproduce the above copyright notice, this list of conditions and the following
> disclaimer in the documentation and/or other materials provided with the distribution. Neither
> John Mechalas nor the names of this product's contributors may be used to endorse or promote
> products derived from this software without specific prior written permission.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
> IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
> FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE REGENTS OR CONTRIBUTORS BE
> LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
> (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
> PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
> CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF
> THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## libusb-win32 1.2.7.3 (Windows installer)

`libusb0.dll` (used by libnjb.dll) and the libusb-win32 driver (`libusb0.sys`, installed by
`wdi-simple.exe`).

- Source: https://github.com/mcuee/libusb-win32 (binaries from
  https://sourceforge.net/projects/libusb-win32/files/libusb-win32-releases/1.2.7.3/)
- License: the library and installer are under the GNU Lesser General Public License (LGPL); the
  driver is under the GNU General Public License (GPL) version 3.
  Copyright (c) 2002-2004 Stephan Meyer, (c) 2000-2004 Johannes Erdfelt, (c) 2000-2004 Thomas
  Sailer, (c) 2010 Travis Robinson.

## libwdi (Windows installer)

`wdi-simple.exe`, which installs the libusb-win32 driver, is built from libwdi commit
`30df0c0e051b0132c4b9ebed8c054bc8eb3aaaec` (see `drivers/build-libwdi.ps1`).

- Source: https://github.com/pbatard/libwdi/tree/30df0c0e051b0132c4b9ebed8c054bc8eb3aaaec
- License: GNU Lesser General Public License version 3 or later. Copyright (c) Pete Batard and the
  libwdi contributors.

## libusb 1.0.27 (all platforms)

Compiled into the app (statically linked by the `rusb` crate's `vendored` feature) to detect the
player. You may modify libusb and rebuild the app with it from this repository's source.

- Source: https://github.com/libusb/libusb (as packaged in the `libusb1-sys` 0.7.0 crate)
- License: GNU Lesser General Public License version 2.1 or later. Copyright (c) the libusb
  contributors.

## LAME (all platforms)

Compiled into the app (statically linked by the `mp3lame-sys` crate) to convert songs the player
can't play to MP3. You may modify LAME and rebuild the app with it from this repository's source.

- Source: https://lame.sourceforge.io/ (as packaged in the `mp3lame-sys` 0.2.1 crate)
- License: GNU Library General Public License version 2 or later. Copyright (c) 1999 Mark Taylor
  and the LAME developers.

## Symphonia (all platforms)

Compiled into the app to read FLAC, M4A, OGG, AIFF and MP2 songs for converting to MP3.

- Source: https://github.com/pdeljanov/Symphonia (`symphonia` 0.6.1 crates)
- License: Mozilla Public License 2.0. Copyright (c) the Project Symphonia Developers.

## Inter (all platforms)

The interface font, bundled through `@fontsource-variable/inter`.

- Source: https://github.com/rsms/inter
- License: SIL Open Font License 1.1. Copyright (c) 2016 The Inter Project Authors.

## Jersey 15 (all platforms)

The pixel font on the player's screen, bundled through `@fontsource/jersey-15`.

- Source: https://github.com/scfried/soft-type-jersey
- License: SIL Open Font License 1.1. Copyright 2023 The Soft Type Project Authors.

## Rust and JavaScript libraries

The app is built with Tauri and other Rust crates and npm packages, listed in
`src-tauri/Cargo.lock` and `package-lock.json`. They are distributed under their own licenses,
mostly MIT and/or Apache-2.0.

Full texts of the GPL, LGPL, MPL and OFL: https://www.gnu.org/licenses/,
https://www.mozilla.org/MPL/2.0/ and https://openfontlicense.org/
