#!/usr/bin/env bash
# Build both halves locally. The Mac runs the host and OpenShell runs the ELF guest.
set -euo pipefail
umask 077
cd "$(dirname "${BASH_SOURCE[0]}")/.."
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin:/opt/homebrew/bin:$HOME/.local/bin"

if [[ "$(uname -s)" != Darwin || "$(uname -m)" != arm64 ]]; then
  echo "The macOS analyst requires Apple silicon and a native arm64 terminal." >&2
  exit 1
fi
case "$*" in
  --analyst) ;;
  --check|"--check --analyst"|"--analyst --check")
    command -v gtimeout >/dev/null || { echo "Install Homebrew coreutils for gtimeout." >&2; exit 1; }
    status="$(gtimeout 15 openshell status -o json)"
    field() { /usr/bin/plutil -extract "$1" raw -o - - <<< "$status"; }
    if [[ "$(field status)" != connected || ! "$(field server)" =~ ^https://(localhost|127\.0\.0\.1|\[::1\])(:[0-9]+)?/?$ ]]; then
      echo "Connect to a local HTTPS OpenShell gateway. See docs/macos.md." >&2
      exit 1
    fi
    echo "OpenShell connected to a local HTTPS gateway."
    exit 0 ;;
  *) echo "Use ./install.sh or ./install.sh --check on Apple silicon." >&2; exit 2 ;;
esac

for tool in cargo cargo-zigbuild gtimeout greadlink cmake; do
  command -v "$tool" >/dev/null || { echo "Missing $tool. See docs/macos.md." >&2; exit 1; }
done
guest=aarch64-unknown-linux-gnu
cargo zigbuild --locked --release --target "$guest" --target-dir target --bin edgeforager
export EDGEFORAGER_GUEST_BIN="$PWD/target/$guest/release/edgeforager"
cargo build --locked --release --features macos-analyst --target-dir target/macos-analyst --bin edgeforager
