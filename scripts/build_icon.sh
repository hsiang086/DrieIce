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
MASKED_PNG="${TMP_DIR}/masked-1024.png"
trap 'rm -rf "${TMP_DIR}"' EXIT

mkdir -p "${ICONSET_DIR}"

# Render Apple HIG 1024x1024 transparent RGBA canvas with 824x824 macOS continuous squircle,
# subtle Dock ambient shadow, #F7F5F0 archival parchment fill, 788x788 centered artwork,
# and razor-thin 1.5px inner edge stroke.
MASK_SWIFT="${TMP_DIR}/mask.swift"
cat > "${MASK_SWIFT}" <<'SWIFT'
import AppKit
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 3 else {
    fputs("Usage: swift script <src_png> <dst_png>\n", stderr)
    exit(1)
}

let srcPath = CommandLine.arguments[1]
let dstPath = CommandLine.arguments[2]

guard let srcImage = NSImage(contentsOfFile: srcPath),
      let srcCG = srcImage.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    fputs("Error: failed to load source image at \(srcPath)\n", stderr)
    exit(1)
}

let canvasSize = 1024
let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue

guard let ctx = CGContext(
    data: nil,
    width: canvasSize,
    height: canvasSize,
    bitsPerComponent: 8,
    bytesPerRow: 0,
    space: colorSpace,
    bitmapInfo: bitmapInfo
) else {
    fputs("Error: failed to create CGContext\n", stderr)
    exit(1)
}

ctx.setAllowsAntialiasing(true)
ctx.setShouldAntialias(true)
ctx.interpolationQuality = .high

// Clear to transparent RGBA
ctx.clear(CGRect(x: 0, y: 0, width: canvasSize, height: canvasSize))

// Build smooth superellipse (n = 5.0) continuous macOS squircle path for an 824x824 tile at (100, 100)
func makeSquirclePath(rect: CGRect, exponent n: CGFloat = 5.0, steps: Int = 512) -> CGPath {
    let path = CGMutablePath()
    let cx = rect.midX
    let cy = rect.midY
    let a = rect.width * 0.5
    let b = rect.height * 0.5
    let invN = 2.0 / n

    for i in 0...steps {
        let theta = (CGFloat(i) / CGFloat(steps)) * 2.0 * CGFloat.pi
        let cosT = cos(theta)
        let sinT = sin(theta)
        let x = cx + a * copysign(pow(abs(cosT), invN), cosT)
        let y = cy + b * copysign(pow(abs(sinT), invN), sinT)
        if i == 0 {
            path.move(to: CGPoint(x: x, y: y))
        } else {
            path.addLine(to: CGPoint(x: x, y: y))
        }
    }
    path.closeSubpath()
    return path
}

let tileRect = CGRect(x: 100.0, y: 100.0, width: 824.0, height: 824.0)
let squirclePath = makeSquirclePath(rect: tileRect, exponent: 5.0)
let parchmentColor = CGColor(colorSpace: colorSpace, components: [247.0 / 255.0, 245.0 / 255.0, 240.0 / 255.0, 1.0])!

// 1. Subtle native macOS Dock ambient shadow behind the squircle
ctx.saveGState()
let shadowColor = CGColor(colorSpace: colorSpace, components: [0.0, 0.0, 0.0, 0.24])!
ctx.setShadow(offset: CGSize(width: 0.0, height: -10.0), blur: 20.0, color: shadowColor)
ctx.addPath(squirclePath)
ctx.setFillColor(parchmentColor)
ctx.fillPath()
ctx.restoreGState()

// 2. Clip to squircle, fill with archival parchment #F7F5F0, and draw 788x788 artwork centered at (118, 118)
ctx.saveGState()
ctx.addPath(squirclePath)
ctx.clip()

ctx.setFillColor(parchmentColor)
ctx.fill(tileRect)

let artRect = CGRect(x: 118.0, y: 118.0, width: 788.0, height: 788.0)
ctx.draw(srcCG, in: artRect)

// 3. Razor-thin 1.5px inner stroke rgba(10, 10, 10, 0.12) along the squircle edge
let strokeColor = CGColor(colorSpace: colorSpace, components: [10.0 / 255.0, 10.0 / 255.0, 10.0 / 255.0, 0.12])!
let insetPath = makeSquirclePath(rect: tileRect.insetBy(dx: 0.75, dy: 0.75), exponent: 5.0)
ctx.addPath(insetPath)
ctx.setStrokeColor(strokeColor)
ctx.setLineWidth(1.5)
ctx.strokePath()
ctx.restoreGState()

guard let outCG = ctx.makeImage() else {
    fputs("Error: failed to render masked icon image\n", stderr)
    exit(1)
}

let rep = NSBitmapImageRep(cgImage: outCG)
guard let pngData = rep.representation(using: .png, properties: [:]) else {
    fputs("Error: failed to encode PNG data\n", stderr)
    exit(1)
}

do {
    try pngData.write(to: URL(fileURLWithPath: dstPath))
} catch {
    fputs("Error: failed to write masked PNG: \(error)\n", stderr)
    exit(1)
}
SWIFT

swift "${MASK_SWIFT}" "${SRC_PNG}" "${MASKED_PNG}"

cp "${MASKED_PNG}" /tmp/drieice_icon_preview.png

generate_size() {
    local px="$1"
    local name="$2"
    sips -z "${px}" "${px}" -s format png "${MASKED_PNG}" --out "${ICONSET_DIR}/${name}" >/dev/null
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

echo "Checking alpha channel on generated 1024x1024 iconset plate:"
sips -g pixelWidth -g pixelHeight -g hasAlpha "${ICONSET_DIR}/icon_512x512@2x.png"

mkdir -p "$(dirname "${OUT_ICNS}")"
iconutil -c icns "${ICONSET_DIR}" -o "${OUT_ICNS}"

echo "Built macOS HIG squircle icon: ${OUT_ICNS}"
file "${OUT_ICNS}"
ls -lh "${OUT_ICNS}"
