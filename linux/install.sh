#!/usr/bin/env bash
# Installs RubyDown for the current user on Ubuntu / Debian / Mint.
# Run from the project folder:  bash linux/install.sh
set -euo pipefail

source_dir="$(cd "$(dirname "$0")/.." && pwd)"
data_dir="${XDG_DATA_HOME:-$HOME/.local/share}"
app_dir="$data_dir/RubyDown/app"
venv_dir="$data_dir/RubyDown/venv"
menu_file="$data_dir/applications/rubydown.desktop"

if [ "$(id -u)" -eq 0 ]; then
    echo "Run without sudo. The script asks for your password only for system packages." >&2
    exit 1
fi

echo "== Installing system packages (needs your password)"
sudo apt-get update
# WebKit2GTK draws the window; the 4.0 name is for older releases
webkit=gir1.2-webkit2-4.1
apt-cache show "$webkit" >/dev/null 2>&1 || webkit=gir1.2-webkit2-4.0
sudo apt-get install -y python3 python3-venv python3-tk python3-gi python3-gi-cairo gir1.2-gtk-3.0 "$webkit" ffmpeg

echo "== Copying RubyDown"
rm -rf "$app_dir"
mkdir -p "$app_dir" "$(dirname "$menu_file")"
cp -r "$source_dir/src/." "$app_dir/"
cp "$source_dir/LICENSE" "$source_dir/requirements.txt" "$app_dir/"

echo "== Installing Python packages"
# --system-site-packages: the GTK bindings come from the system packages above
python3 -m venv --system-site-packages "$venv_dir"
"$venv_dir/bin/pip" install --upgrade pip
"$venv_dir/bin/pip" install -r "$app_dir/requirements.txt"

echo "== Adding RubyDown to the applications menu"
cat > "$menu_file" <<EOF
[Desktop Entry]
Type=Application
Name=RubyDown
Comment=Media downloader
Exec="$venv_dir/bin/python" "$app_dir/main.py"
Icon=$app_dir/static/img/logo.png
Terminal=false
Categories=AudioVideo;Network;
EOF

echo
echo "Done. Open RubyDown from the applications menu, or run:"
echo "  $venv_dir/bin/python $app_dir/main.py"
