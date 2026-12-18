#!/bin/sh
# Installs RubyDown for the current user (run from the unzipped RubyDown folder): ./install.sh
# yt-dlp and cloudflared are fetched by the app itself; ffmpeg is taken from the system or fetched.
set -e
here="$(cd "$(dirname "$0")" && pwd)"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
dir="$data/RubyDown/app"
mkdir -p "$dir" "$data/applications"
cp "$here/src/rubydown" "$here/src/main.py" "$dir/"
chmod +x "$dir/rubydown"
cat > "$data/applications/rubydown.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=RubyDown
Exec="$dir/rubydown"
Terminal=false
Categories=Network;AudioVideo;
DESKTOP
echo "Installed. Start RubyDown from the applications menu, or run: $dir/rubydown"
