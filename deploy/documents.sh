#!/usr/bin/env bash
# Build on the gateway host. Nothing from the checkout or profile is sent to Docker.
set -euo pipefail
umask 077
unset DOCKER_CONTEXT
export DOCKER_HOST=unix:///var/run/docker.sock
image=localhost/edgeforager-documents:2026.12.27
case "$*" in
  "") python=0 ;;
  --with-python) python=1 ;;
  *) echo "Usage: ./deploy/documents.sh [--with-python]" >&2; exit 2 ;;
esac
docker build --build-arg "WITH_PYTHON=$python" --tag "$image" - <<'DOCKERFILE'
FROM ghcr.io/openclaw/openclaw:2026.12.27@sha256:d79d3e568b873ffb5980f8938b0eb21cd9082bde30104c8d057a6143971e8033
USER root
ARG WITH_PYTHON=0
RUN set -eu; set --; \
    if [ "$WITH_PYTHON" = 1 ]; then set -- python3 python3-pil python3-openpyxl python3-defusedxml; fi; \
    apt-get update && apt-get install -y --no-install-recommends "$@" \
    poppler-utils tesseract-ocr tesseract-ocr-eng && \
    rm -rf /var/lib/apt/lists/* && mkdir -p /sandbox && chown node:node /sandbox
USER node
WORKDIR /sandbox
DOCKERFILE
if [[ ${EDGEFORAGER_OPENSHELL_DOCKER:-} != 1 ]]; then
  home=${EDGEFORAGER_HOME:-"$HOME/.edgeforager"}
  mkdir -p "$home"
  temp=$(mktemp "$home/.documents-XXXXXX")
  cid=$(docker create "$image" true)
  trap 'docker rm "$cid" >/dev/null; rm -f "$temp"' EXIT
  docker export "$cid" > "$temp"
  mv "$temp" "$home/documents-2026.12.27.tar"
fi
