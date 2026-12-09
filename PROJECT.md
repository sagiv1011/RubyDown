# RubyDown

Windows media downloader: Flask UI inside a pywebview window, using yt-dlp and FFmpeg.
Setup, tests and build: [README.md](README.md). Repository: `sagiv1011/RubyDown` (private).

## Status (2026-12-09)

Version 1.0.1 source with bug and security fixes, not yet released.

- `TESTED (auto)`: 29 unit/integration tests, including real downloads from a local server.
- `TESTED (auto)`: 9 headless browser checks, including YouTube metadata.
- `TESTED (auto)`: PyInstaller and Inno Setup builds succeed.
- Not tested: the native window, tray icon, global hotkey, folder dialog, installer run.

## Fixed

- A link starting with `-` was passed to yt-dlp as a command option.
- Other websites open in a browser could call the local API (quit, change settings, download).
- Choosing a general folder could rename the user's own `Music` / `Images` folders.
- A successful WinGet install of yt-dlp crashed the dependency installer.
- Merged or converted downloads reported a temporary file name.
- `%` in a title broke the download; an invalid trim time left the job stuck.
- Cancel could wait for the whole download; stream preview route was missing when running `app.py`.
- History list rendered file names as HTML; update check flagged older releases as new.

## Open

- The old 1.0.1 installer in `Output/` still has the bugs above. Release a new version after a manual test.
- The in-app update check needs a public repository with a published release.
- No license file yet.
- `MM:SS` style trim input is read as seconds and hundredths; the UI format is `HH:MM:SS:MS`.
- Idea under consideration: run as a private website on an always-on home machine.
