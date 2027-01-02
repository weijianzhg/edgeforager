# Private research on Apple silicon

Run EdgeForager and Telegram alerts on the Mac itself. The analyst runs as a native ARM64 process. OpenShell runs the Linux collector, OpenClaw analyst and verifier inside local sandboxes. No separate Linux computer or SSH connection is needed. Intel Macs are unsupported.

## Install the private analyst

Use a native terminal on an Apple silicon Mac. Run `uname -m` and check for `arm64`. If you see `x86_64` on Apple silicon, reopen Terminal without Rosetta before installing.

Follow the [standard installation steps](../README.md#install-and-get-started). The package includes the matching Linux worker, sandbox policies, model catalog and replay data. See [upgrade and uninstall](desktop.md#upgrade-or-uninstall) for existing installations.

## Prepare for local scans

Install [Homebrew](https://brew.sh/) and run `brew install coreutils` for `gtimeout`. Follow the [OpenShell for macOS guide](https://docs.nvidia.com/openshell/latest/about/installation) to start a local gateway. OpenShell needs permission to pull the [sandbox images](getting-started.md#prepare-for-analyst-scans).

Run `openshell status -o json`. Check for `connected` and an HTTPS server on `localhost`, `127.0.0.1` or `[::1]`. Live scans reject remote endpoints. A connected gateway can still fail to start a sandbox.

From a source checkout, run `./install.sh --check`. It starts a temporary sandbox with the collector image and policy, runs `/bin/true` and requests deletion. The first run may download images. It needs no model, provider credentials or research profile.

With the installed analyst, [check your setup](getting-started.md#check-your-setup) and run `edgeforager doctor --sandbox`. This also checks the collector policy, uploads the bundled Linux worker and verifies its version before cleanup.

If your build lacks `doctor`, after confirming the local endpoint above, test the runtime with a disposable sandbox using OpenShell's default policy. Wait for a successful exit before you [start research](#start-research).

```bash
openshell sandbox create --from docker.io/library/debian:trixie-slim \
  --no-auto-providers --no-keep --no-tty -- /bin/true
```

### If the local gateway cannot start a sandbox

Keep a working Docker, Podman or other runtime. The following steps apply only to the OpenShell VM driver on Apple silicon.

- **No suitable driver detected.** Some Homebrew installations, including OpenShell 0.1.12, need explicit VM selection. On a Mac with virtualization available, set `OPENSHELL_COMPUTE_DRIVER=vm` in the gateway service's `${XDG_CONFIG_HOME:-$HOME/.config}/openshell/gateway.env`. Create the directory and file if needed, preserving other settings. Run `brew services restart openshell` when no scans are active. Setting the variable in the client terminal alone does not configure the service.
- **Missing or inaccessible `mke2fs`, `mkfs.ext4` or `debugfs`.** Run `brew install e2fsprogs`. The gateway service must be able to use the tools in `$(brew --prefix e2fsprogs)/sbin`. If already installed, check the service's permissions and search path. Restart the service after changing its environment.

Repeat the connection and sandbox checks. If provisioning still fails, inspect the gateway logs and verify image registry access.

## Install the analyst from source

The default Rust checkout can run the offline demo and replay without a Linux worker. The following source build adds the private analyst and live scans.

For development or source builds, use Xcode Command Line Tools, Homebrew, Python 3 and [rustup](https://rustup.rs/). Use stable Rust 1.94.1 or newer.

From the root of a trusted checkout, build the Linux worker and the Mac host together. The Python environment supplies build tools only.

```bash
brew install coreutils cmake
rustup update stable
rustup target add aarch64-unknown-linux-gnu
python3 -m venv target/worker-tools
source target/worker-tools/bin/activate
python3 -m pip install cargo-zigbuild==0.25.1 ziglang==0.14.1
export PATH="$(python3 -c 'import ziglang; print(ziglang.__path__[0])'):$PATH"
./install.sh
./install.sh --check
export PATH="$HOME/.local/share/edgeforager:$PATH"
command -v edgeforager
```

The installed executable embeds the matching sandbox worker, model catalog, policies and replay data. You can move the checkout after installation. To update from source, reactivate the build environment, repeat the Zig PATH line and run `./install.sh --upgrade`.

## Start research

Run [`edgeforager setup`](desktop.md#run-setup), accept both starter watches and choose a chat model for Market Insights. Press **s** to leave it paused and run only the model-free Polymarket and Kalshi watch. Setup preserves existing profiles. To keep a trial separate, set `EDGEFORAGER_HOME` to the same new directory in every terminal before setup.

For model-backed private research, choose a [loopback model endpoint](private-model.md#set-up-an-operator-endpoint) or a tool-capable GGUF with a Metal-enabled llama.cpp server.

After selecting an endpoint, run `edgeforager resources`. On a 16 GiB Mac at normal memory pressure, EdgeForager requires more than 3 GiB available to start and more than 2 GiB while running. The startup allowance leaves room for sandbox workers. Close memory-heavy apps if the check fails. The endpoint stays running if EdgeForager stops. An endpoint can forward private data off the Mac, so check where it sends requests before using it.

For a managed GGUF, run these commands before profile setup, substituting your model path.

```bash
brew install llama.cpp
edgeforager models gpu --verify -- "$HOME/Models/your-model.gguf"
edgeforager resources
```

Run `edgeforager setup --no-starter` and select `local-gguf` at the model step. For an existing profile, use `edgeforager models use local-gguf` after verification. Pick the markets and question you want to research. Review the public requests before starting.

```bash
edgeforager collect --dry-run
edgeforager dashboard
```

Open [Activity](http://127.0.0.1:18895/#/system) and select **Start research**. Or use `edgeforager watch --cycles 1` in another terminal for a single scan. The first prediction scan establishes a baseline. Keep the Mac awake and the gateway running. Linux systemd timers and automatic spare-capacity studies are unavailable on macOS.

## Pair a private Telegram chat

Follow the [bot setup instructions](telegram.md) in a private terminal. A dedicated bot uses a hidden token prompt and a one-time verification code. The credentials stay in an owner-only file in the local profile. Pairing and sending a test do not require a running OpenShell gateway.

```bash
edgeforager alerts pair
edgeforager alerts test
edgeforager alerts status
```

Pairing sends a code. The test sends one real message. Use **Profile settings → Alerts** to choose delivery preferences. For QR pairing, use `edgeforager alerts pair --qr` instead of the first command.
