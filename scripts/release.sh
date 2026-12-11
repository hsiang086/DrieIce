#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

cd "${ROOT_DIR}"

VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1)"
if [[ -z "${VERSION}" ]]; then
    echo "Error: failed to read version from Cargo.toml" >&2
    exit 1
fi

RAW_ARCH="$(uname -m)"
case "${RAW_ARCH}" in
    arm64|aarch64) ARCH="aarch64" ;;
    x86_64) ARCH="x86_64" ;;
    *) ARCH="${RAW_ARCH}" ;;
esac

echo "Packaging DrieIce v${VERSION} for macOS (${ARCH})..."
"${SCRIPT_DIR}/bundle_macos.sh"

DIST_DIR="${ROOT_DIR}/dist"
ARCHIVE_NAME="DrieIce-v${VERSION}-macos-${ARCH}.zip"
ARCHIVE_PATH="${DIST_DIR}/${ARCHIVE_NAME}"
CHECKSUMS_PATH="${DIST_DIR}/SHA256SUMS.txt"

mkdir -p "${DIST_DIR}"
rm -f "${ARCHIVE_PATH}"

ditto -c -k --sequesterRsrc --keepParent \
    "${ROOT_DIR}/target/release/DrieIce.app" \
    "${ARCHIVE_PATH}"

(
    cd "${DIST_DIR}"
    shasum -a 256 "${ARCHIVE_NAME}" > SHA256SUMS.txt
)

echo "Release artifact ready:"
ls -lh "${ARCHIVE_PATH}" "${CHECKSUMS_PATH}"
cat "${CHECKSUMS_PATH}"
