# RubyDown

A Windows desktop media downloader and precision trimmer, built on
[yt-dlp](https://github.com/yt-dlp/yt-dlp) and [FFmpeg](https://ffmpeg.org/).

- Video (MP4) in any available resolution, audio only (MP3, WAV, FLAC, M4A), or the thumbnail image
- Trim a section by time before downloading
- Global hotkey (Ctrl+Alt+R) that opens the app and pastes the copied link
- Tray icon, optional start with Windows
- Interface in Hebrew, English and Russian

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

## Build the installer

Requires PyInstaller and [Inno Setup 7](https://jrsoftware.org/isinfo.php). Download the
[WebView2 bootstrapper](https://go.microsoft.com/fwlink/p/?LinkId=2124703) to
`tools\MicrosoftEdgeWebview2Setup.exe`, then:

```powershell
.\Build_Installer.bat
```

The installer is written to `Output\RubyDown-Setup.exe`.

## Responsible use

Download only content you own or have permission to download, and follow the terms of the
site it comes from.
