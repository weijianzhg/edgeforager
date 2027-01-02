# Try EdgeForager on Windows with WSL 2

## Install on Windows 11

1. Download **`edgeforager-windows.cmd`** from a [release](https://github.com/weijianzhg/edgeforager/releases) that includes it and double-click the file. It verifies the matching Linux executable and skips the Rust build. If you prefer to build from source, download a source ZIP that includes `Install.cmd`, extract it and double-click `Install.cmd` in the root folder. Keep the folder together. The source installer builds EdgeForager inside Ubuntu.
2. Approve the Windows prompt if WSL needs enabling. If Windows requests a restart, restart and double-click the same file again. Keep the laptop awake and connected during installation. The first run downloads Ubuntu and several container images and can take several minutes.
3. Wait for **Sandbox check passed**. The installer opens [the dashboard](http://127.0.0.1:18895/) in your Windows browser. Keep its terminal open while working. Press Ctrl+C to stop the dashboard. To return, open **EdgeForager** from the Windows Start menu.

The installer creates a separate WSL 2 distribution called `EdgeForager` with Ubuntu 24.04, systemd, Docker Engine, OpenShell and an `edgeforager` user. Docker Desktop is unnecessary. The [Docker group grants root-level access](https://docs.docker.com/engine/install/linux-postinstall/) inside Ubuntu. OpenShell runs Docker sandboxes sharing the WSL kernel. They provide a different isolation boundary from the Linux microVMs. Use a trusted single-user PC.

The first profile includes Polymarket and Kalshi price alerts. Market Insights is also installed and stays paused until you choose a chat model in setup and enable it under **Projects**. The installer does not download weights or pair Telegram. Close the dashboard before running the installer again. It recognizes its own distribution and preserves the existing profile. To inspect it, run `wsl -d EdgeForager -u edgeforager --cd ~` in PowerShell. Data lives under `~/.edgeforager`. Stop the dashboard and save your work before running `wsl --terminate EdgeForager` to stop that distribution.

### Requirements and limits

Use current [WSL 2](https://learn.microsoft.com/windows/wsl/install) with virtualization enabled, default NAT networking and Windows interop. The installer leaves other distributions and global networking settings alone. If WSL is too old to accept `--name` or `--manage`, run `wsl --update` and retry. Stop other WSL gateways and dashboards on ports 17670 and 18895. If the installer finds an unrelated distribution named `EdgeForager`, it stops. Use the manual instructions below in a different distribution.

Tested with WSL already enabled on Windows 11 ARM64, RTX Spark N1X, WSL 2.7.8, kernel 6.18.33.1, Ubuntu 24.04.5, Docker Engine 29.10.2 inside Ubuntu and OpenShell 0.1.12. The [upstream matrix](https://docs.nvidia.com/openshell/v0.1.12/about/support-matrix) lists x86-64 WSL with Docker Desktop as experimental. First-time WSL enablement, x64 Windows, Docker Desktop integration, unattended startup and resume still need testing.

## Try Inkling 2 Mini

On the tested RTX Spark laptop, **Inkling 2 Mini UD-Q4_K_M** is a good first local model to try if you already have it in Windows. Two live NVDA scans with a 2,048-token output limit passed the independent verifier, including one from the new installation. An earlier run at 4,096 tokens failed the unexpected-tool check. Keep that check enabled. These runs do not establish a reliable token threshold.

Start your trusted Windows `llama-server` with CUDA, alias `inkling-2-mini`, context 65,536 and low reasoning effort. Use an unauthenticated endpoint on **127.0.0.1 port 8081**. Check `(Invoke-RestMethod http://127.0.0.1:8081/v1/models).data.id` in PowerShell. Install Node.js on the Windows PATH if needed. No GPU access or OpenCL installation inside WSL is required.

Close the regular dashboard, then run this in PowerShell after installation.

```powershell
wsl.exe -d EdgeForager -u edgeforager --cd ~ --exec /bin/bash .local/share/edgeforager-wsl/start.sh inkling
```

This creates a separate NVDA profile in `~/.edgeforager-inkling` and opens the dashboard. Start a scan there. A temporary relay exposes the **entire Windows model API** to processes that can reach Ubuntu loopback port 8081. Use this only on a trusted single-user system. Ctrl+C stops the dashboard and relay. The Windows model server has its own lifecycle.

## Manual setup in an existing Ubuntu distribution

Skip the remaining steps if you used the Windows installer.

1. In PowerShell, run `wsl --install -d Ubuntu-24.04` on a new machine. Complete Ubuntu's first launch. Check `wsl -l -v` for version 2. Skip installation if you already have this distro.
2. In Ubuntu, check `wslinfo --networking-mode` for `nat` and `systemctl --user is-system-running` for a running user manager. [Microsoft's systemd guide](https://learn.microsoft.com/windows/wsl/systemd) covers older distributions.
3. Follow [Docker's Ubuntu instructions](https://docs.docker.com/engine/install/ubuntu/) to install Docker Engine **inside the same distro**. The gateway user needs the local Docker socket. [Docker group membership grants root-level access](https://docs.docker.com/engine/install/linux-postinstall/). Use a trusted account. Check both `docker run --rm hello-world` and `systemd-run --user --wait --pipe --quiet docker info` after signing in again.
4. Install `jq`, the [Ubuntu build tools and Rust](rust-install.md#ubuntu-build-tools). Clone the repository under your Linux home directory. Run the remaining commands from the checkout as a regular user.

On the test machine, mirrored networking let the gateway connect but the sandbox failed its seccomp notification probe with `EBUSY`. The same sandbox reached Ready under NAT. See [OpenShell #6916](https://github.com/ai-openshell/openshell/issues/6916). [WSL networking settings](https://learn.microsoft.com/windows/wsl/wsl-config) affect all distributions. Save work before restarting WSL. Keep seccomp and the OpenShell policies enabled.

## Connect a local Docker gateway

Skip provisioning if your local Docker gateway is already connected. The Linux GPU installer provisions a microVM with KVM. The tested WSL guest had no `/dev/kvm`. Docker shares the WSL kernel and has a different isolation boundary from a microVM.

For a **fresh Ubuntu ARM64 account** with no existing gateway, install the same [OpenShell release](https://github.com/ai-openshell/openshell/releases/tag/v0.1.12) as the Linux installer. The following commands install a system package, create a user configuration and start a loopback-only gateway. Review existing installations separately.

```bash
(
  set -eu
  umask 077
  test "$(dpkg --print-architecture)" = arm64
  test ! -e "$HOME/.config/openshell/gateway.env"
  deb=$(mktemp --suffix=.deb)
  trap 'rm -f "$deb"' EXIT
  curl -fsSL https://github.com/ai-openshell/openshell/releases/download/v0.1.12/openshell_0.1.12-1_arm64.deb -o "$deb"
  echo "9c16016e9d1857c99f09087af6bbf02424205b4e01cb6168a288ecaa810b489d  $deb" | sha256sum -c -
  sudo dpkg -i "$deb"
  mkdir -p ~/.config/openshell
  printf '%s\n' OPENSHELL_COMPUTE_DRIVER=docker OPENSHELL_BIND_ADDRESS=127.0.0.1 > ~/.config/openshell/gateway.env
  systemctl --user daemon-reload
  systemctl --user start openshell-gateway
)
```

The first start can take over a minute while Docker downloads the runtime images. Wait for `ss -Hltn 'sport = :17670'` to show a listener on 127.0.0.1. Register it once.

```bash
openshell gateway add --name openshell --local https://127.0.0.1:17670
openshell status -o json
```

## Verify the sandbox and run

```bash
./deploy/wsl.sh
export EDGEFORAGER_OPENSHELL_DOCKER=1
./edgeforager warehouse replay-scenario
cargo test --release --locked --test analyst -- --ignored --test-threads=1
```

After upgrading, rerun `./deploy/wsl.sh` before your next scan. The script builds `localhost/edgeforager-openclaw:2026.12.27` from the pinned OpenClaw image, changing only its working directory. Docker otherwise starts in `/app`, with no `/sandbox` for the worker. The check creates a temporary sandbox, checks its effective offline policy and OpenClaw version, and verifies the non-root user can create the workspace. The integration tests use a synthetic model with real OpenClaw workers and supervisor checks. They require no model weights or provider keys.

Repeat the export in every terminal that starts EdgeForager. This option pins a local HTTPS gateway and selects the local image for the analyst and verifier. The collector uses the existing Debian image and public feed allowlist. Start the gateway again with `systemctl --user start openshell-gateway` after WSL stops.

Run `./edgeforager setup`, then `./edgeforager dashboard`. Open [the dashboard](http://127.0.0.1:18895/) in Windows. Polymarket and Kalshi run without a model. Market Insights uses your configured chat model. Keep Ubuntu running and the machine awake.

For model-backed analysis use [a local model or operator endpoint](private-model.md). The host runs inference outside the sandbox. No sandbox GPU or OpenCL platform is required. With NAT, Windows loopback and Ubuntu loopback are separate. Verify `curl -fsS http://127.0.0.1:11434/v1/models` **inside Ubuntu** before selecting a local Ollama server. Use a server in Ubuntu or a trusted local relay. Keep the endpoint on loopback.

## Optional Windows Ollama test

On a trusted single-user development machine, you can relay **the entire local Ollama API** from Windows into Ubuntu for a test. Any process that can connect to the Ubuntu loopback port can use the API while the relay runs. Skip this if a server already uses that port. This requires `socat` in Ubuntu, Windows interop, and a trusted Windows `node.exe` on the WSL path. Confirm the Windows model server is already listening on 127.0.0.1 port 11434.

Run this in a separate Ubuntu terminal. It starts one Windows process per connection and carries the bytes over standard input and output. Stop it with Ctrl+C.

```bash
(
  set -eu
  command -v node.exe
  socket=$(mktemp)
  trap 'rm -f "$socket"' EXIT
  cat > "$socket" <<'SH'
#!/usr/bin/env bash
exec node.exe -e 'const s=require("node:net").connect(11434, "127.0.0.1"); process.stdin.pipe(s).pipe(process.stdout); s.on("close",()=>process.exit(0)); s.on("error",()=>process.exit(1))'
SH
  chmod 700 "$socket"
  socat TCP4-LISTEN:11434,bind=127.0.0.1,reuseaddr,fork EXEC:"$socket",pipes
)
```

Use the [operator endpoint example](private-model.md#set-up-an-operator-endpoint) with `base_url` set to `http://127.0.0.1:11434` and an exact model alias from `/v1/models`. Omit `api_key_file` for a local Ollama server without authentication. Test a tool call through the analyst. Seeing a model in the list does not verify its tool support or speed.

## Stop the experiment

Stop the dashboard and any relay, then run `unset EDGEFORAGER_OPENSHELL_DOCKER`. Stop a dedicated gateway with `systemctl --user stop openshell-gateway`. The script leaves your WSL settings, Docker service and research data in place.
