#!/usr/bin/env bash
# Prepare the local OpenClaw image and check a disposable sandbox on WSL 2.
set -euo pipefail
umask 077
cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.."

fail() { echo "$*" >&2; exit 1; }
grep -qi 'microsoft-standard-WSL2' /proc/sys/kernel/osrelease ||
  fail "Run this check inside Ubuntu on WSL 2. See docs/wsl.md."
[[ "$(wslinfo --networking-mode)" == nat ]] ||
  fail "Use WSL 2 NAT networking. Mirrored mode can block OpenShell's seccomp notification probe. See docs/wsl.md."
for tool in docker openshell jq timeout; do
  command -v "$tool" >/dev/null || fail "Missing $tool. See docs/wsl.md."
done

# Never send the build or probe to a remote daemon or gateway.
unset DOCKER_CONTEXT OPENSHELL_GATEWAY_INSECURE
export DOCKER_HOST=unix:///var/run/docker.sock
export OPENSHELL_GATEWAY_ENDPOINT=https://127.0.0.1:17670
timeout 15 docker info --format '{{.ServerVersion}}' >/dev/null ||
  fail "Check the Docker Engine socket inside this distribution."
timeout 15 openshell gateway info -o json |
  jq -e --arg url "$OPENSHELL_GATEWAY_ENDPOINT" '
    .server == $url and .status == "healthy" and
    any(.compute_drivers[]; .name == "docker")
  ' >/dev/null || fail "Start the local Docker-backed OpenShell gateway. See docs/wsl.md."

# No checkout, private profile or model files enter the build context.
image=localhost/edgeforager-openclaw:2026.12.22
docker build --network=none --tag "$image" - <<'DOCKERFILE'
FROM ghcr.io/openclaw/openclaw:2026.12.22@sha256:dd00c94d73eb53d490a149841f0f4dd09781b3cc0f2ce282f9a89f404b75ce20
WORKDIR /sandbox
DOCKERFILE

# A connected gateway alone does not qualify the kernel or working directory.
name="ef-wsl-$(od -An -N6 -tx1 /dev/urandom | tr -d ' ')"
timeout 360 openshell sandbox create --name "$name" --from "$image" \
  --policy policies/agent.yaml --no-auto-providers --detach --no-keep -- sleep 120
trap 'timeout 30 openshell sandbox delete "$name" || echo "Check cleanup of $name" >&2' EXIT
timeout 30 openshell policy get --full -o json "$name" |
  jq -e --arg name "$name" '
    .sandbox == $name and .status == "effective" and .policy.version == 1 and
    ((.policy.network_policies // {}) == {})
  ' >/dev/null || fail "The offline policy is not effective."
# Expand id and PWD inside the sandbox.
# shellcheck disable=SC2016
timeout 30 openshell sandbox exec --no-login-shell "$name" -- sh -ec '
  test "$(id -u)" != 0
  test "$PWD" = /sandbox
  mkdir /sandbox/workspace
  version=$(openclaw --version)
  case "$version" in
    "OpenClaw $1"|"OpenClaw $1 "*) ;;
    *) echo "Expected OpenClaw $1 in the sandbox" >&2; exit 1 ;;
  esac
' sh "${image##*:}"
echo 'Sandbox check passed.'
if [[ ${EDGEFORAGER_OPENSHELL_DOCKER:-} != 1 ]]; then
  echo 'Run export EDGEFORAGER_OPENSHELL_DOCKER=1 in your shell.'
fi
