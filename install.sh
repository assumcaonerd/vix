#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-v0.5.0}"
INSTALL_DIR="${HOME}/.local/bin"
PROFILE_DIR="${HOME}/.vix-claude-profile"
BIN_PATH="${INSTALL_DIR}/vix"
BASE="https://github"
URL="${BASE}.com/assumcaonerd/vix/releases/download/${VERSION}/vix-linux-x86_64-v8"

mkdir -p "${INSTALL_DIR}" "${PROFILE_DIR}"
echo "Baixando Vix ${VERSION} para ${BIN_PATH}..."
curl -fsSL "${URL}" -o "${BIN_PATH}"
chmod +x "${BIN_PATH}"

if command -v claude >/dev/null 2>&1; then
  claude mcp add --scope user vix -- "${BIN_PATH}" --profile "${PROFILE_DIR}" mcp
fi

echo "Pronto! Binario em ${BIN_PATH} e perfil em ${PROFILE_DIR}."
