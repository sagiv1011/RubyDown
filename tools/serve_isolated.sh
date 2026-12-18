#!/usr/bin/env bash
# Runs the RubyDown test build with an isolated profile (nothing touches the real settings).
# Usage: tools/serve_isolated.sh [port] [extra args]   - stop it by killing the printed PID.
set -e
cd "$(dirname "$0")/.."
PORT="${1:-5099}"; shift || true
T="$(pwd)/target/test-profile"
mkdir -p "$T/appdata" "$T/localappdata" "$T/home"
export APPDATA="$(cygpath -w "$T/appdata")" LOCALAPPDATA="$(cygpath -w "$T/localappdata")" USERPROFILE="$(cygpath -w "$T/home")" HOME="$T/home"
export RUBYDOWN_PORT="$PORT"
exec ./target/debug/rubydown.exe --serve-only "$@"
