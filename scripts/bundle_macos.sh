#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

cd "${ROOT_DIR}"

echo "Building DrieIce (release)..."
cargo build --release

BIN_PATH="${ROOT_DIR}/target/release/drieice"
APP_DIR="${ROOT_DIR}/target/release/DrieIce.app"
CONTENTS_DIR="${APP_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

if [[ ! -f "${BIN_PATH}" ]]; then
    echo "Error: release binary not found at ${BIN_PATH}" >&2
    exit 1
fi

rm -rf "${APP_DIR}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_PATH}" "${MACOS_DIR}/drieice"
chmod +x "${MACOS_DIR}/drieice"
cp "${ROOT_DIR}/assets/Info.plist" "${CONTENTS_DIR}/Info.plist"
printf 'APPL????' > "${CONTENTS_DIR}/PkgInfo"

if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "${APP_DIR}" >/dev/null 2>&1 || true
fi

echo "Bundled successfully: ${APP_DIR}"
ls -lh "${MACOS_DIR}/drieice"
