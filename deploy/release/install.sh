#!/usr/bin/env bash
# The release build pins the repository, tag and SHA-256 of each executable.
(
set -euo pipefail
umask 077
repo='@REPO@'
tag='@TAG@'
os_name="$(uname -s)"
arch_name="$(uname -m)"
case "$os_name-$arch_name" in
  Linux-x86_64)  platform="Linux (x64)"; asset=edgeforager-linux-x64; expected=@edgeforager-linux-x64@ ;;
  Linux-aarch64|Linux-arm64) platform="Linux (arm64)"; asset=edgeforager-linux-arm64; expected=@edgeforager-linux-arm64@ ;;
  Darwin-arm64)  platform="macOS (arm64)"; asset=edgeforager-macos; expected=@edgeforager-macos@ ;;
  Darwin-x86_64) platform="macOS (x64)"; asset=edgeforager-macos; expected=@edgeforager-macos@ ;;
  MINGW*-*|MSYS*-*|CYGWIN*-*)
    echo "Windows detected ($os_name $arch_name). Run the PowerShell installer instead:" >&2
    echo "  Invoke-RestMethod https://github.com/$repo/releases/latest/download/install.ps1 | Invoke-Expression" >&2
    exit 1 ;;
  *)
    echo "No prebuilt EdgeForager package for $os_name $arch_name. See docs/desktop.md to build from source." >&2
    exit 1 ;;
esac
case "$#:${1:-}" in
  0:) slot=edgeforager-analyst
      if [[ "$os_name-$arch_name" == Darwin-x86_64 ]]; then slot=edgeforager; fi ;;
  1:--desktop) slot=edgeforager ;;
  1:--analyst)
    if [[ "$os_name-$arch_name" == Darwin-x86_64 ]]; then
      echo "The Mac analyst requires Apple silicon and a native arm64 terminal." >&2
      exit 1
    fi
    slot=edgeforager-analyst ;;
  *) echo "Usage: bash install.sh [--desktop | --analyst]" >&2; exit 2 ;;
esac
echo "Detected $platform - installing $asset ($tag)..."

dir="$HOME/.local/share/$slot"
legacy="$HOME/.local/share/edgeforager-live/edgeforager"
if [[ -L "$dir" || -L "$dir/edgeforager" || -d "$dir/edgeforager" ]]; then
  echo "Refusing to install over a link or directory at $dir/edgeforager." >&2
  exit 1
fi
if [[ -e "$dir/edgeforager" ]]; then
  if [[ ! -f "$dir/edgeforager" || ! -x "$dir/edgeforager" ]] ||
     ! version="$("$dir/edgeforager" --version 2>/dev/null)" ||
     [[ ! "$version" =~ ^edgeforager[[:space:]][0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Cannot identify $dir/edgeforager as EdgeForager. Leaving it in place." >&2
    exit 1
  fi
fi
mkdir -p "$dir"
tmp=$(mktemp "$dir/.download.XXXXXXXX")
trap 'rm -f "$tmp"' EXIT
if command -v gh >/dev/null && gh auth status --hostname github.com >/dev/null 2>&1; then
  gh release download "$tag" -R "github.com/$repo" -p "$asset" -O - > "$tmp"
else
  curl -fsSL --proto '=https' "https://github.com/$repo/releases/download/$tag/$asset" -o "$tmp"
fi
if command -v sha256sum >/dev/null; then
  actual=$(sha256sum < "$tmp")
else
  actual=$(shasum -a 256 < "$tmp")
fi
if [[ ${actual%% *} != "$expected" ]]; then
  echo "Invalid SHA-256 for $asset. Installation cancelled." >&2
  exit 1
fi
chmod 700 "$tmp"
if [[ "$slot" == edgeforager-analyst ]]; then
  "$tmp" alerts pair --help >/dev/null
else
  "$tmp" live --help >/dev/null
fi
# Keep existing sign-in entries and scripts pointing to the same executable.
migrate=0
if [[ "$slot" == edgeforager && ! -e "$dir/edgeforager" && ! -L "${legacy%/*}" && ! -L "$legacy" && -f "$legacy" && -x "$legacy" &&
      "$("$legacy" --version 2>/dev/null)" == "edgeforager "* ]]; then
  migrate=1
fi
mv -f "$tmp" "$dir/edgeforager"
if (( migrate )); then ln -sf ../edgeforager/edgeforager "$legacy"; fi
echo "EdgeForager $tag installed for $platform."
if [[ "$slot" == edgeforager-analyst ]]; then
  echo "Private analyst installed. Live scans require OpenShell."
  if [[ "$os_name" == Darwin ]] && ! command -v gtimeout >/dev/null; then
    echo "Before scanning, install gtimeout with: brew install coreutils"
  fi
else
  echo "Desktop dashboard installed."
fi
echo "To use this installation in the current terminal, run:"
printf '  export PATH="$HOME/.local/share/%s:$PATH"\n' "$slot"
echo '  edgeforager setup'
)
