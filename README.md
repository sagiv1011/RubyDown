# RubyDown

A Windows desktop media downloader and precision trimmer, built on
[yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org/).

- Video (MP4) in any available resolution, audio only (MP3, WAV, FLAC, M4A), or the thumbnail image
- Trim a section by time before downloading
- Global hotkey (Ctrl+Alt+R) that opens the app and pastes the copied link
- Tray icon, optional start with Windows
- Interface in Hebrew, English and Russian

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

## Tests

```powershell
python -m unittest discover -s tests -v
```

The tests run headless in a temporary profile. The download tests need yt-dlp and FFmpeg
on the PATH and use media generated on your machine.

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
