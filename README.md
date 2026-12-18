# RubyDown

A Windows and Linux desktop media downloader and precision trimmer, built on
[yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org/).

- Video (MP4) in any available resolution, audio only (MP3, WAV, FLAC, M4A), or the thumbnail image
- Trim a section by time before downloading (`1:30` means 1 minute 30 seconds)
- Global hotkey (Ctrl+Alt+R) that opens the app and pastes the copied link
- Tray icon, optional start with Windows
- A **Play** button after a download; yt-dlp and FFmpeg that the app downloaded are kept up to date quietly in the background
- Interface in Hebrew, English and Russian
- Phone access: scan a QR code once and download to your Android or iPhone, using your own PC

## Phone access

Off until you turn it on (**Settings → Connect phone** in the app). Your PC must be on with RubyDown
running. It uses three free services, none of which needs an account:

- A [Cloudflare Quick Tunnel](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/)
  carries the traffic between phone and PC. The app downloads `cloudflared` on first use.
  Cloudflare offers these tunnels without any uptime guarantee.
- [ntfy.sh](https://ntfy.sh/) passes the PC's current tunnel address to the phone, encrypted.
- GitHub Pages hosts the phone page (the [docs](docs) folder), at <https://rubydown-app.github.io/>.

The QR code alone is not enough: a new phone works only after you type into it the six digit
code that appears on the PC once the phone has scanned, and the code is accepted only while the phone settings are open there.
The same screen lists the connected phones and lets you rename or disconnect them; **New code**
disconnects all of them. Ad blocking DNS services may block `trycloudflare.com`; allow it
if the app reports that your network blocks the connection.

## Download

**Windows:** [RubyDown.exe](https://github.com/sagiv1011/RubyDown/releases/latest/download/RubyDown.exe)
(all versions are on the [releases page](https://github.com/sagiv1011/RubyDown/releases)).
Run it once: it copies itself to `%LOCALAPPDATA%\RubyDown`, adds a Start menu shortcut and starts.
Updates come from inside the app and replace that one file. `RubyDown.exe --uninstall` removes it.

**Linux:** [RubyDown-linux.zip](https://github.com/sagiv1011/RubyDown/releases/latest/download/RubyDown-linux.zip),
unzip it and run `./install.sh`. Not there yet on Linux: the tray icon and the global hotkey.

The program is not code-signed, so Windows SmartScreen may ask you to confirm:
choose **More info**, then **Run anyway**.

From version 2.0 RubyDown is written in Rust (one program of about 5 MB, no Python, no installer).
The Python version (up to 1.5.3) is in the history of this repository (tag `v1.5.3`); its users
are offered 2.0 as a normal update and keep their settings and phone pairing.

## Build from source

Needs [Rust](https://rustup.rs). `yt-dlp`, `ffmpeg` and `cloudflared` are fetched by the app when missing.

```
cargo test
cargo build --release
```

The result is `target/release/rubydown` (`rubydown.exe` on Windows). The screen is the HTML in `assets/`,
served by a small local web server (port 5001, `RUBYDOWN_PORT` changes it); the window is an Edge
or Chrome app window. Linux package: `linux/build.sh`. Flags: `--background`, `--browser`.

## Responsible use

Download only content you own or have permission to download, and follow the terms of the
site it comes from.

## License

Copyright (C) 2026 sagiv1011

This program is free software: you can redistribute it and/or modify it under the terms of
the GNU General Public License as published by the Free Software Foundation, either
version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
See the [LICENSE](LICENSE) file for details.

SPDX-License-Identifier: `GPL-3.0-or-later`
