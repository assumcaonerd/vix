#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-v0.8.6}"
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
INSTALL_DIR="${HOME}/.local/bin"
PROFILE_DIR="${HOME}/.vix-claude-profile"
BIN_PATH="${INSTALL_DIR}/vix"
BASE="https://github"
URL="${BASE}.com/assumcaonerd/vix/releases/download/${VERSION}/vix-linux-x86_64-v8"

mkdir -p "${INSTALL_DIR}" "${PROFILE_DIR}"
INSTALLED=0
if [ "$(uname -s)" = "Linux" ] && [ "$(uname -m)" = "x86_64" ]; then
  echo "Baixando Vix ${VERSION} para ${BIN_PATH}..."
  if curl -fsSL "${URL}" -o "${BIN_PATH}" && [ -s "${BIN_PATH}" ]; then
    chmod +x "${BIN_PATH}"
    INSTALLED=1
  else
    echo "Aviso: falha ao baixar release; tentando compilacao local com cargo..." >&2
  fi
fi

if [ "${INSTALLED}" -eq 0 ]; then
  command -v cargo >/dev/null 2>&1 || { echo "Erro: cargo nao encontrado para compilacao local." >&2; exit 1; }
  (cd "${REPO_ROOT}" && cargo build --release -p cli)
  TARGET_ROOT="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
  cp "${TARGET_ROOT}/release/vix" "${BIN_PATH}"
  chmod +x "${BIN_PATH}"
fi

if command -v claude >/dev/null 2>&1; then
  claude mcp add --scope user vix -- "${BIN_PATH}" --profile "${PROFILE_DIR}" mcp
fi

echo "Pronto! Binario em ${BIN_PATH} e perfil em ${PROFILE_DIR}."
