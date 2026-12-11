#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

SRC_PNG="${1:-${ROOT_DIR}/assets/AppIcon-1024.png}"
OUT_ICNS="${2:-${ROOT_DIR}/assets/AppIcon.icns}"

if [[ ! -f "${SRC_PNG}" ]]; then
    echo "Error: master 1024x1024 icon PNG not found at ${SRC_PNG}" >&2
    exit 1
fi

TMP_DIR="$(mktemp -d)"
ICONSET_DIR="${TMP_DIR}/AppIcon.iconset"
trap 'rm -rf "${TMP_DIR}"' EXIT

mkdir -p "${ICONSET_DIR}"

generate_size() {
    local px="$1"
    local name="$2"
    sips -z "${px}" "${px}" -s format png "${SRC_PNG}" --out "${ICONSET_DIR}/${name}" >/dev/null
}

generate_size 16   "icon_16x16.png"
generate_size 32   "icon_16x16@2x.png"
generate_size 32   "icon_32x32.png"
generate_size 64   "icon_32x32@2x.png"
generate_size 128  "icon_128x128.png"
generate_size 256  "icon_128x128@2x.png"
generate_size 256  "icon_256x256.png"
generate_size 512  "icon_256x256@2x.png"
generate_size 512  "icon_512x512.png"
generate_size 1024 "icon_512x512@2x.png"

mkdir -p "$(dirname "${OUT_ICNS}")"
iconutil -c icns "${ICONSET_DIR}" -o "${OUT_ICNS}"

echo "Built icon: ${OUT_ICNS}"
file "${OUT_ICNS}"
ls -lh "${OUT_ICNS}"
