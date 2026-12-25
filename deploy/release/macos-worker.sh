#!/usr/bin/env bash
# Build the matching Linux worker on the Apple silicon runner for CI or release.
set -euo pipefail
test "$(uname -m)" = arm64
rustup target add --toolchain stable aarch64-unknown-linux-gnu
python3 -m venv "$RUNNER_TEMP/worker-tools"
source "$RUNNER_TEMP/worker-tools/bin/activate"
python3 -m pip install cargo-zigbuild==0.25.1 ziglang==0.14.1
export PATH="$(python3 -c 'import ziglang; print(ziglang.__path__[0])'):$PATH"
cargo +stable zigbuild --locked --target aarch64-unknown-linux-gnu --bin edgeforager "$@"
