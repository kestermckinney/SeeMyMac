#!/bin/sh
# Build the Rust core and the Tailscale node, and generate ios/SeeMyMac.xcodeproj. Needs XcodeGen
# and Go (brew install xcodegen go).
#   ios/generate.sh [--debug]
set -eu
cd "$(dirname "$0")"
./build-core.sh "$@"
./build-tailnet.sh
xcodegen generate --spec project.yml
echo "Open ios/SeeMyMac.xcodeproj in Xcode."
