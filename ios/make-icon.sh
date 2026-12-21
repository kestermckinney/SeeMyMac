#!/bin/sh
# Renders the desktop icon (assets/icons/seemac.svg) as the iPhone app icon: 1024x1024,
# opaque, with square corners, since iOS rounds the corners itself. Run it again after
# changing the SVG.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${ROOT}/ios/SeeMyMac/Assets.xcassets/AppIcon.appiconset/AppIcon.png"
WORK="$(mktemp -d)"
trap 'rm -rf "${WORK}"' EXIT

# Square corners, drawn at 1024 points so Quick Look renders the whole picture.
sed -e 's/ rx="54"//' -e 's/width="256" height="256" viewBox/width="1024" height="1024" viewBox/' \
    "${ROOT}/assets/icons/seemac.svg" > "${WORK}/AppIcon.svg"
qlmanage -t -s 1024 -o "${WORK}" "${WORK}/AppIcon.svg" >/dev/null 2>&1

# Drop the alpha channel: an app icon must be opaque.
cat > "${WORK}/flatten.swift" <<'SWIFT'
import CoreGraphics
import Foundation
import ImageIO
let args = CommandLine.arguments
let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: args[1]) as CFURL, nil)!
let image = CGImageSourceCreateImageAtIndex(src, 0, nil)!
let ctx = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
let dest = CGImageDestinationCreateWithURL(URL(fileURLWithPath: args[2]) as CFURL, "public.png" as CFString, 1, nil)!
CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
guard CGImageDestinationFinalize(dest) else { fatalError("could not write \(args[2])") }
SWIFT
swift "${WORK}/flatten.swift" "${WORK}/AppIcon.svg.png" "${OUT}"
echo "Wrote ${OUT}"
