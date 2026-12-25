#!/bin/sh
set -eu
export PATH="$HOME/.local/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
exe="$HOME/.local/share/edgeforager/edgeforager"
if [ ! -e "$exe" ]; then
    exe="$HOME/.local/share/edgeforager-live/edgeforager"
fi
if [ ! -x "$exe" ]; then
    echo "Run ./install.sh first." >&2
    exit 1
fi
exec "$exe" live --setup
