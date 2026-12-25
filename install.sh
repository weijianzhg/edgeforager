#!/usr/bin/env bash
# Install the private analyst. Linux GPU setup can also start a user gateway.
set -euo pipefail
umask 077
# Installation and profile setup are separate.
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64|Linux-aarch64|Linux-arm64|Darwin-arm64) ;;
  *)
    echo "Unsupported platform. Use Linux x64, Linux ARM64 or a native Apple silicon terminal." >&2
    exit 1 ;;
esac

# Check both tools before Cargo opens the edition 2024 manifest. macOS ships
# Bash 3 and BSD sort, so compare the three numeric components directly.
toolchain_ok() {
  local tool version
  for tool in cargo rustc; do
    version="$("$tool" --version 2>/dev/null)" || return 1
    [[ "$version" =~ ^[^[:space:]]+[[:space:]]+([0-9]+)\.([0-9]+)\.([0-9]+) ]] || return 1
    (( BASH_REMATCH[1] > 1 || (BASH_REMATCH[1] == 1 &&
       (BASH_REMATCH[2] > minor || (BASH_REMATCH[2] == minor && BASH_REMATCH[3] >= patch))) )) || return 1
  done
}

select_toolchain() {
  local minor=94 patch=1 stable
  if toolchain_ok; then return; fi
  # Use an installed stable pair for this build only, even with an old override.
  if stable="$(rustup which --toolchain stable cargo 2>/dev/null)" &&
     PATH="${stable%/*}:$PATH" toolchain_ok; then
    export PATH="${stable%/*}:$PATH"
    return
  fi
  echo "Building EdgeForager from source requires Rust and Cargo 1.$minor.$patch or newer (edition 2024)." >&2
  echo "Found $(cargo --version 2>/dev/null || echo 'no Cargo') and $(rustc --version 2>/dev/null || echo 'no rustc')." >&2
  echo "Run 'rustup update stable' (Homebrew Rust: 'brew upgrade rust'), then retry ./install.sh." >&2
  echo "Install Rust from https://rustup.rs/ or use the prebuilt analyst package at https://github.com/weijianzhg/edgeforager/releases/latest." >&2
  exit 1
}

if (( $# == 1 )) && [[ "$1" == --help || "$1" == -h ]]; then
  echo 'Install the private analyst: ./install.sh [--upgrade | --uninstall]'
  echo '  --upgrade    Replace the analyst from this checkout or package.'
  echo '  --uninstall  Remove the analyst and sign-in entry, keeping your data.'
fi
if [[ "$(uname -s)" == Darwin && "$#" == 1 && "${1:-}" == --analyst ]]; then set --; fi
if (( $# == 0 )) || { (( $# == 1 )) && [[ "$1" == --upgrade || "$1" == --uninstall ]]; }; then
  cd "$(dirname "${BASH_SOURCE[0]}")"
  # Preserve a working toolchain selected by the caller (including Homebrew).
  export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin"
  dest="$HOME/.local/share/edgeforager"
  installed="$dest/edgeforager"
  legacy="$HOME/.local/share/edgeforager-live/edgeforager"
  current="$installed"
  if [[ ! -e "$installed" && ! -L "${legacy%/*}" && ! -L "$legacy" && -f "$legacy" && -x "$legacy" ]]; then
    current="$legacy"
  fi
  if [[ -L "$dest" || -L "$installed" || -d "$installed" ]]; then
    echo "Expected an installed executable at $installed. Refusing to manage a link or directory." >&2
    exit 1
  fi
  if [[ -e "$current" ]]; then
    # A successful "live stop" alone does not identify an EdgeForager install.
    if [[ ! -f "$current" || ! -x "$current" ]] ||
       ! version="$("$current" --version 2>/dev/null)" ||
       [[ ! "$version" =~ ^edgeforager[[:space:]][0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "Cannot identify $current as EdgeForager. Leaving it in place." >&2
      exit 1
    fi
  fi
  if [[ "${1:-}" == --uninstall ]]; then
    if [[ ! -e "$current" ]]; then echo "EdgeForager is not installed."; exit 0; fi
    if "$current" uninstall --help >/dev/null 2>&1; then exec "$current" uninstall; fi
    # Earlier desktop releases expose only the live management commands.
    "$current" live stop
    "$current" live autostart off
    rm -f "$current"
    echo "EdgeForager uninstalled. Your settings and data have been kept."
    exit 0
  fi
  os_label="$(uname -s)"
  if [[ "$os_label" == Darwin ]]; then os_label="macOS"; fi
  arch_label="$(uname -m)"
  case "$arch_label" in
    x86_64) arch_label="x64" ;;
    aarch64|arm64) arch_label="arm64" ;;
  esac
  binary=./edgeforager
  if [[ -f Cargo.toml ]]; then
    if [[ "$os_label" == macOS ]]; then
      select_toolchain
      bash deploy/macos-analyst.sh --analyst
      binary=target/macos-analyst/release/edgeforager
    else
      binary=target/release/edgeforager
      if [[ ! -x "$binary" || -e .git ]]; then
        select_toolchain
        cargo build --release --locked --target-dir target --bin edgeforager
      fi
    fi
  fi
  if ! "$binary" alerts pair --help >/dev/null; then
    echo "Cannot run this build. Choose the EdgeForager package for $os_label ($arch_label)." >&2
    exit 1
  fi
  mkdir -p "$dest"
  tmp="$(mktemp "$dest/.install.XXXXXXXX")"
  trap 'rm -f "$tmp"' EXIT
  install -m 700 "$binary" "$tmp"
  if [[ "${1:-}" == --upgrade && -x "$current" ]]; then
    "$current" live stop
  fi
  mv -f "$tmp" "$installed"
  # Keep existing sign-in entries and scripts pointing to the same executable.
  if [[ "$current" == "$legacy" ]]; then
    ln -sf ../edgeforager/edgeforager "$legacy"
  fi
  if [[ "${1:-}" == --upgrade ]]; then
    echo "EdgeForager upgraded. Restart any running scans to use it."
    exit 0
  fi
  echo "EdgeForager installed for $os_label ($arch_label). Run ./setup.sh or use these commands in this terminal:"
  echo '  export PATH="$HOME/.local/share/edgeforager:$PATH"'
  echo '  edgeforager setup'
  echo '  edgeforager dashboard'
  exit 0
fi

if [[ "$(uname -s)" == Darwin && -f "$(dirname "${BASH_SOURCE[0]}")/deploy/macos-analyst.sh" ]]; then
  if [[ "$1" == --help || "$1" == -h ]]; then
    echo 'Apple silicon: ./install.sh --check (see docs/macos.md)'
    exit 0
  fi
  exec bash "$(dirname "${BASH_SOURCE[0]}")/deploy/macos-analyst.sh" "$@"
fi

# The systemd and deployment options below are Linux-only.
if [[ "$(uname -s)" != Linux ]]; then
  echo "Use ./install.sh to install EdgeForager, then ./setup.sh to configure it."
  [[ "$1" == --help || "$1" == -h ]] && exit 0
  exit 2
fi
root="$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")"
caller=$PWD
cd "$root"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.local/bin:$PATH"
gpu=0 gpu_args=() setup_args=()
check=0 replay=0 bedrock=0 preview=0 port=18895
model=bedrock-oss-20b
for option in "$@"; do
  case "$option" in
    --analyst) ;;
    --no-starter) setup_args=(--no-starter) ;;
    --check) check=1 ;;
    --gpu) gpu=1 preview=1 ;;
    --gpu=?*)
      gpu=1 preview=1
      selected="${option#*=}"
      if [[ "$selected" == *.gguf && "$selected" != /* && "$selected" != '~/'* ]]; then
        selected="$caller/$selected"
      fi
      gpu_args=("$selected") ;;
    --replay) replay=1 ;;
    --bedrock) bedrock=1 ;;
    --ergo) bedrock=1 model=bedrock-ergo ;;
    --preview) preview=1 ;;
    --preview=*) preview=1 port="${option#*=}" ;;
    --help|-h)
      echo 'Run ./install.sh to install EdgeForager, then ./setup.sh to configure it.'
      echo 'Linux options for the full analyst and deployment workflows'
      echo '  --analyst  Build and set up the OpenShell analyst.'
      echo '  --no-starter  Skip the Polymarket and Kalshi example on first analyst setup.'
      echo '  --check    Check build and runtime tools without building or installing.'
      echo '  --replay   Build for offline use. Skip OpenClaw, OpenShell and profile setup.'
      echo '  --bedrock  Check AWS CLI v2 and select GPT-OSS 20B for a new live profile.'
      echo '  --ergo     Select Amazon Ergo 1.0 (global Bedrock routing) for a new profile.'
      echo '  --gpu      Verify a local GPU model and preview live quotes. Optional =MODEL_ID or =/path/to/chat.gguf.'
      echo '  --preview  Open public quotes without a wizard, AWS or an AI model. Optional =PORT.'
      exit 0 ;;
    *) echo "Unknown option $option. See ./install.sh --help" >&2; exit 2 ;;
  esac
done

if ! [[ "$port" =~ ^[1-9][0-9]{0,4}$ ]] || (( port > 65535 )); then
  echo "Choose a dashboard port from 1 to 65535." >&2
  exit 2
fi
if (( gpu && (bedrock || replay) )); then
  echo "--gpu uses a local model. Omit --ergo, --bedrock and --replay." >&2
  exit 2
fi
if (( replay && (bedrock || preview) )); then
  echo "--replay is offline. Omit it for hosted setup or a live preview." >&2
  exit 2
fi
require_tool() {
  command -v "$1" >/dev/null || {
    if [[ "$1" == openshell ]] && (( gpu )); then
      echo "OpenShell is missing. Run the same GPU command without --check for user installation on Ubuntu 24.04 with KVM. See docs/linux-gpu.md." >&2
    elif [[ "$1" == openshell ]] && (( lightweight )); then
      echo "A public preview needs a connected OpenShell gateway. See docs/getting-started.md#prepare-for-analyst-scans." >&2
    else
      echo "Missing $1. See docs/rust-install.md." >&2
    fi
    exit 1
  }
}
# Match the launcher freshness check so --check catches outdated builds too.
lightweight=0
if (( preview && ! bedrock )); then lightweight=1; fi
binary=target/release/edgeforager
needs_build=0
if [[ ! -x "$binary" ]] ||
   [[ -n "$(find rust src/assets Cargo.toml Cargo.lock config/replay -type f -newer "$binary" -print -quit)" ]]; then
  needs_build=1
fi
if (( ! lightweight || needs_build )); then
  if (( lightweight )) && ! command -v cargo >/dev/null; then
    echo "This checkout needs a build. Use the prebuilt Ubuntu package for your architecture or ask the host owner to build it. See docs/ec2-developer.md." >&2
    exit 1
  fi
  select_toolchain
  for tool in cc ar cmake; do require_tool "$tool"; done
  cargo --version
fi
if (( gpu )); then
  if (( check && needs_build )); then
    echo "GPU checks need a current CLI. Run ./install.sh --gpu to build or use a prebuilt package." >&2
    exit 1
  fi
  # Fail before provisioning a gateway if the machine cannot run the model.
  if ! report=$(./edgeforager models gpu -- "${gpu_args[@]}" 2>&1 >/dev/null); then
    echo "$report" >&2
    exit 1
  fi
  if (( check )); then
    echo "$report" >&2
  else
    ./deploy/openshell.sh
  fi
fi
if (( ! replay )); then
  for tool in timeout openshell; do require_tool "$tool"; done
  if (( ! lightweight )); then
    require_tool openclaw
    openclaw --version
  fi
  if (( ! lightweight )) && [[ ! -x /usr/bin/systemd-ask-password ]]; then
    echo "Optional Telegram pairing needs systemd-ask-password on this host." >&2
  fi
  openshell --version
  # OpenShell 0.1.12 also returns success when no gateway is registered.
  if ! timeout 15 openshell status -o json | grep -Eq '"status"[[:space:]]*:[[:space:]]*"connected"'; then
    echo "OpenShell is not connected. Check openshell status or use --replay." >&2
    echo "For a new local gateway, run systemctl --user start openshell-gateway then register it once:" >&2
    echo "openshell gateway add --name openshell --local https://127.0.0.1:17670" >&2
    exit 1
  fi
  if (( bedrock )); then
    require_tool aws
    [[ "$(aws --version 2>&1)" == aws-cli/2.* ]] || { echo "Install AWS CLI v2 for Bedrock." >&2; exit 1; }
    if ! AWS_PAGER="" timeout 15 aws sts get-caller-identity >/dev/null 2>&1; then
      echo "Cannot verify AWS identity. Check the instance role or AWS_PROFILE. For SSO, run aws sso login --profile YOUR_PROFILE." >&2
      if (( check )); then exit 1; fi
      echo "Continuing with public data only. Hosted analysis will need AWS access." >&2
    else
      echo "AWS identity verified. Model access still requires a billable probe."
    fi
  fi
fi
if (( check )); then
  if (( gpu )); then
    echo "GPU and gateway detected. Start with ./install.sh --gpu using the same model option to verify a local tool call."
  elif (( lightweight )); then
    echo "OpenShell connected. No AWS or model access needed. Start with ./install.sh --preview"
  else
    echo "Tool checks passed. Model files and inference were not tested."
  fi
  exit 0
fi

data="${EDGEFORAGER_HOME:-$HOME/.edgeforager}"
if [[ "$data" == '~/'* ]]; then data="$HOME/${data:2}"; fi
start_preview() {
  echo "Open http://127.0.0.1:$port/ on this host. Stop with Ctrl+C."
  echo "Over SSH, forward the dashboard port with -L 127.0.0.1:$port:127.0.0.1:$port"
  exec ./edgeforager dashboard --preview --port "$port"
}
if (( gpu )); then
  model=$(./edgeforager models gpu --verify -- "${gpu_args[@]}")
  if [[ ! -e "$data/profile.json" && ! -L "$data/profile.json" ]]; then
    feeds=()
    if (( ${#setup_args[@]} )) && [[ ! -e "$data/collection.json" ]]; then
      feeds=(--markets stocks --stocks NVDA --hacker-news false --rss "")
    fi
    ./edgeforager setup --non-interactive --model "$model" --no-decision-model "${setup_args[@]}" "${feeds[@]}"
  fi
  echo "Local GPU model ready · $model. Select Start research on the dashboard when ready."
  start_preview
fi
if (( lightweight )); then
  echo "Public preview · no profile setup, AWS sign-in or model requests."
  start_preview
fi

cargo build --release --locked --target-dir "$root/target" --bin edgeforager
mkdir -p "$HOME/.local/bin"
dest="$HOME/.local/bin/edgeforager"
if [[ -L "$dest" || -e "$dest" ]]; then
  if [[ ! "$dest" -ef "$root/edgeforager" ]]; then
    echo "Keeping existing $dest. Use $root/edgeforager to run this checkout."
  fi
else
  ln -sT "$root/edgeforager" "$dest"
fi
if (( ! replay )); then
  ./edgeforager models list
  if [[ -e "$data/profile.json" || -L "$data/profile.json" ]]; then
    echo "Existing profile preserved at $data/profile.json"
    if (( bedrock )); then echo "To change the saved model, run ./edgeforager models use $model"; fi
  elif (( bedrock )); then
    ./edgeforager setup --non-interactive --model "$model" --no-decision-model "${setup_args[@]}"
  else
    ./edgeforager setup "${setup_args[@]}"
  fi
fi
if (( preview )); then
  echo "For phone alerts, run ./edgeforager alerts pair --qr in another terminal with the same profile."
  start_preview
fi
if (( replay )); then
  echo "Ready for offline replay. See docs/rust-install.md."
else
  echo "First look without inference: ./install.sh --preview"
fi
