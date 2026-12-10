# RubyDown

A Windows desktop media downloader and precision trimmer, built on
[yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org/).

- Video (MP4) in any available resolution, audio only (MP3, WAV, FLAC, M4A), or the thumbnail image
- Trim a section by time before downloading
- Global hotkey (Ctrl+Alt+R) that opens the app and pastes the copied link
- Tray icon, optional start with Windows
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

**[Download RubyDown-Setup.exe](https://github.com/sagiv1011/RubyDown/releases/latest/download/RubyDown-Setup.exe)**
(all versions are on the [releases page](https://github.com/sagiv1011/RubyDown/releases))

The installer is not code-signed, so Windows SmartScreen may ask you to confirm:
choose **More info**, then **Run anyway**.

## Run from source

Requires Windows, Python 3.12 and the Microsoft Edge WebView2 runtime.
Missing copies of yt-dlp and FFmpeg are installed by the app on first start.

```powershell
pip install -r requirements.txt
```

```powershell
python src\main.py
```

Add `--browser` to use your default browser instead of the app window.

## Linux (early version)

For Ubuntu, Debian and Linux Mint. From the project folder:

```bash
bash linux/install.sh
```

Updates install from inside the app (Settings).

Not there yet on Linux: the tray icon, the global hotkey and start with the computer. Closing the window quits the app, so phone access works only while the window is open.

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
