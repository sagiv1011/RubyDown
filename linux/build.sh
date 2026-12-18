#!/bin/sh
# Builds RubyDown on Linux (run inside the Linux machine, in the rust folder): ./linux/build.sh
# Needs: gcc, zip, and Rust (https://rustup.rs). Result: dist/RubyDown-linux.zip
#
# One package for both kinds of updater:
#  - the Rust updater takes the file named `rubydown` anywhere in the zip;
#  - the old Python updater (1.5.x) needs RubyDown/src/main.py, requirements.txt and LICENSE.
set -e
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || { echo "Install Rust first: curl https://sh.rustup.rs -sSf | sh"; exit 1; }
command -v zip >/dev/null || { echo "Install zip first: sudo apt install zip"; exit 1; }
cargo test --release
cargo build --release
pkg=dist/linux-package
rm -rf "$pkg"
mkdir -p "$pkg/RubyDown/src"
cp target/release/rubydown "$pkg/RubyDown/src/rubydown"
cp linux/main.py "$pkg/RubyDown/src/main.py"
cp linux/requirements.txt "$pkg/RubyDown/requirements.txt"
cp LICENSE "$pkg/RubyDown/LICENSE"
cp linux/install.sh "$pkg/RubyDown/install.sh"
chmod +x "$pkg/RubyDown/src/rubydown" "$pkg/RubyDown/install.sh"
rm -f dist/RubyDown-linux.zip
(cd "$pkg" && zip -q -r ../RubyDown-linux.zip RubyDown)
echo "Done: dist/RubyDown-linux.zip"
