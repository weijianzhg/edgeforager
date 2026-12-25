#!/usr/bin/env bash
# The release build pins the repository, tag and SHA-256 of each executable.
(
set -euo pipefail
umask 077
if (( $# != 0 )); then
  echo "Usage: bash install.sh" >&2
  exit 2
fi
repo='@REPO@'
tag='@TAG@'
os_name="$(uname -s)"
arch_name="$(uname -m)"
case "$os_name-$arch_name" in
  Linux-x86_64)  platform="Linux (x64)"; asset=edgeforager-linux-x64; expected=@edgeforager-linux-x64@ ;;
  Linux-aarch64|Linux-arm64) platform="Linux (arm64)"; asset=edgeforager-linux-arm64; expected=@edgeforager-linux-arm64@ ;;
  Darwin-arm64)  platform="macOS (arm64)"; asset=edgeforager-macos-arm64; expected=@edgeforager-macos-arm64@ ;;
  Darwin-x86_64)
    echo "EdgeForager requires Apple silicon and a native arm64 terminal. Intel Macs are unsupported." >&2
    exit 1 ;;
  *)
    echo "Unsupported platform: $os_name $arch_name. Use Linux x64, Linux ARM64 or macOS on Apple silicon." >&2
    exit 1 ;;
esac
echo "Detected $platform - installing $asset ($tag)..."

dir="$HOME/.local/share/edgeforager"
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
# A downloaded release archive can be installed offline. Piped installers
# always fetch the pinned asset. Both paths check the same digest below.
local_asset=""
if [[ -n "${BASH_SOURCE[0]:-}" ]]; then
  local_asset="$(dirname "${BASH_SOURCE[0]}")/$asset"
fi
if [[ -f "$local_asset" && ! -L "$local_asset" ]]; then
  cat "$local_asset" > "$tmp"
elif command -v gh >/dev/null && gh auth status --hostname github.com >/dev/null 2>&1; then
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
# Validate the private workflow before replacing a working installation.
"$tmp" alerts pair --help >/dev/null
"$tmp" dashboard --help >/dev/null
# Keep existing sign-in entries and scripts pointing to the same executable.
migrate=0
if [[ ! -e "$dir/edgeforager" && ! -L "${legacy%/*}" && ! -L "$legacy" && -f "$legacy" && -x "$legacy" &&
      "$("$legacy" --version 2>/dev/null)" == "edgeforager "* ]]; then
  migrate=1
fi
mv -f "$tmp" "$dir/edgeforager"
if (( migrate )); then ln -sf ../edgeforager/edgeforager "$legacy"; fi
echo "EdgeForager $tag private analyst installed for $platform."
echo "Live scans require a connected OpenShell gateway."
if [[ "$os_name" == Darwin ]] && ! command -v gtimeout >/dev/null; then
  echo "Before scanning, install gtimeout with: brew install coreutils"
fi
echo "Run in this terminal:"
echo '  export PATH="$HOME/.local/share/edgeforager:$PATH"'
echo '  edgeforager setup'
echo '  edgeforager dashboard'
)
