# Private research on Apple silicon

Run EdgeForager and Telegram alerts on the Mac itself. The analyst runs as a native ARM64 process. OpenShell runs the Linux collector, OpenClaw analyst and verifier inside local sandboxes. No separate Linux computer or SSH connection is needed. Intel Macs can use the [browser dashboard](desktop.md).

## Install the private analyst

Use a native terminal on an Apple silicon Mac. Run `uname -m` and check for `arm64`. A terminal running under Rosetta will select the Intel desktop.

**In releases after v0.3.0**, the standard installer includes the analyst, its matching Linux worker, sandbox policies, model catalog and replay data. It needs no Rust, Zig, Python or source checkout. The v0.3.0 installer still installs the desktop only.

```bash
curl -fsSL https://github.com/weijianzhg/edgeforager/releases/latest/download/install.sh | bash
export PATH="$HOME/.local/share/edgeforager-analyst:$PATH"
command -v edgeforager
edgeforager models list
```

Repeat the PATH line in new terminals. Use `edgeforager upgrade` to update this installation or `edgeforager uninstall` to remove it. Stop running scans first. Both commands keep your research, profile and any [separate desktop installation](desktop.md).

## Prepare for local scans

Install [Homebrew](https://brew.sh/) and run `brew install coreutils` for `gtimeout`. Follow the [OpenShell for macOS guide](https://docs.nvidia.com/openshell/latest/about/installation) to start a local gateway. Check `openshell status -o json` for a connected HTTPS gateway on `localhost`, `127.0.0.1` or `[::1]`. Live scans reject remote endpoints. OpenShell needs permission to pull the [sandbox images](getting-started.md#prepare-for-analyst-scans). Continue to [Start research](#start-research).

## Install the analyst from source

For development or before the next release, use Xcode Command Line Tools, Homebrew, Python 3 and [rustup](https://rustup.rs/). Use stable Rust 1.94.1 or newer.

From the root of a trusted checkout, build the Linux worker and the Mac host together. The Python environment supplies build tools only.

```bash
brew install coreutils cmake
rustup update stable
rustup target add aarch64-unknown-linux-gnu
python3 -m venv target/worker-tools
source target/worker-tools/bin/activate
python3 -m pip install cargo-zigbuild==0.25.1 ziglang==0.14.1
export PATH="$(python3 -c 'import ziglang; print(ziglang.__path__[0])'):$PATH"
./install.sh --analyst
./install.sh --check --analyst
export PATH="$HOME/.local/bin:$PATH"
command -v edgeforager
```

Keep the checkout in place. The installer links the analyst launcher into `~/.local/bin` if the name is free. If another installation owns the name, use `./edgeforager` in this checkout. After updating the checkout, reactivate the build environment, repeat the Zig PATH line and rerun `./install.sh --analyst`. The host embeds the worker built from that checkout.

## Start research

For a price-only watch, run `edgeforager setup`, accept the starter watch and choose local notifications. A new watch can run without model weights. Setup preserves existing profiles. To keep a trial separate, set `EDGEFORAGER_HOME` to the same new directory in every terminal before setup.

For model-backed private research, use a [loopback model endpoint](private-model.md#set-up-an-operator-endpoint) or a tool-capable GGUF with a Metal-enabled llama.cpp server. For the latter, run these commands before profile setup, substituting your model path.

```bash
brew install llama.cpp
edgeforager models gpu --verify -- "$HOME/Models/your-model.gguf"
edgeforager resources
```

Select `local-gguf` during setup. For an existing profile, use `edgeforager models use local-gguf` after verification. Pick the markets and question you want to research. Review the public requests before starting.

```bash
edgeforager collect --dry-run
edgeforager dashboard
```

Open [Findings](http://127.0.0.1:18895/) and select **Start research**. Or use `edgeforager watch --cycles 1` in another terminal for a single scan. The first prediction scan establishes a baseline. Keep the Mac awake and the gateway running. Linux systemd timers and automatic spare-capacity studies are unavailable on macOS.

## Pair a private Telegram chat

Follow the [bot setup instructions](telegram.md) in a private terminal. A dedicated bot uses a hidden token prompt and a one-time verification code. The credentials stay in an owner-only file in the local profile. Pairing and sending a test do not require a running OpenShell gateway.

```bash
edgeforager alerts pair
edgeforager alerts test
edgeforager alerts status
```

Pairing sends a code. The test sends one real message. Use **Settings → Alerts** to choose delivery preferences. For QR pairing, use `edgeforager alerts pair --qr` instead of the first command.
