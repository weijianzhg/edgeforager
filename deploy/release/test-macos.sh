#!/usr/bin/env bash
# Exercise the default checkout before enabling the analyst with the matching Linux worker.
set -euo pipefail
export CARGO_PROFILE_DEV_DEBUG=0
cargo +stable test --locked --all-targets

export EDGEFORAGER_GUEST_BIN="$PWD/target/aarch64-unknown-linux-gnu/${1:?worker profile required}/edgeforager"
cargo +stable test --locked --features macos-analyst --bin edgeforager \
  --test analyst --test dashboard --test event_moves --test monitor --test collection \
  --test replay --test onboarding --test live --test doctor --test demo --test insights \
  --test templates --test recovery
target/debug/edgeforager alerts pair --help
target/debug/edgeforager alerts test --help
