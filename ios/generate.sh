#!/bin/sh
# Build the Rust core and generate ios/SeeMyMac.xcodeproj. Needs XcodeGen (brew install xcodegen).
#   ios/generate.sh [--debug]
set -eu
cd "$(dirname "$0")"
./build-core.sh "$@"
xcodegen generate --spec project.yml
echo "Open ios/SeeMyMac.xcodeproj in Xcode."
