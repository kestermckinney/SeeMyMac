#!/bin/sh
# Build ios/tailnet (the built-in Tailscale node, in Go) for iPhone and the iPhone simulator and
# package it as ios/build/TailnetCore.xcframework, which the Xcode project links. Needs Go
# (brew install go).
set -eu
cd "$(dirname "$0")/tailnet"

min=17.0
build() { # build SDK CLANG_TARGET OUT_DIR
    sdk=$(xcrun --sdk "$1" --show-sdk-path)
    # Headers in include/TailnetCore/, so the module map does not collide with SeeMyMacCore's.
    mkdir -p "$3/include/TailnetCore"
    CGO_ENABLED=1 GOOS=ios GOARCH=arm64 \
        CC="$(xcrun --sdk "$1" -f clang) -isysroot $sdk -target $2" \
        CGO_CFLAGS="-target $2" CGO_LDFLAGS="-target $2" \
        go build -buildmode=c-archive -trimpath -ldflags="-s -w" -o "$3/libtailnet.a" .
    # cgo names the header after the archive; Swift imports it through this module map.
    mv "$3/libtailnet.h" "$3/include/TailnetCore/tailnet.h"
    printf 'module TailnetCore {\n    header "tailnet.h"\n    export *\n}\n' > "$3/include/TailnetCore/module.modulemap"
}
out=../build/tailnet
rm -rf "$out"
build iphoneos "arm64-apple-ios$min" "$out/ios"
build iphonesimulator "arm64-apple-ios$min-simulator" "$out/sim"

fw=../build/TailnetCore.xcframework
rm -rf "$fw"
xcodebuild -create-xcframework \
    -library "$out/ios/libtailnet.a" -headers "$out/ios/include" \
    -library "$out/sim/libtailnet.a" -headers "$out/sim/include" \
    -output "$fw"
echo "Built $fw"
