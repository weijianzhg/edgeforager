#!/usr/bin/env bash
# Build a native, static Lambda package without contacting AWS.
set -euo pipefail
cd "$(dirname "$0")/launcher"
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) arch=x86_64 ;;
  Linux-aarch64) arch=aarch64 ;;
  *) echo "Build on x86_64 or arm64 Linux with musl-tools." >&2; exit 1 ;;
esac
target="$arch-unknown-linux-musl"
cargo build --locked --target-dir target --release --target "$target"
out="target/$target/release"
install -p -m 755 "$out/edgeforager-launch" "$out/bootstrap"
rm -f target/launcher.zip
zip -Xjq target/launcher.zip "$out/bootstrap"
unzip -tq target/launcher.zip
