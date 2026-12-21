#!/bin/sh
# Build ios/core (the Rust protocol code) for iPhone and the iPhone simulator and
# package it as ios/build/SeeMyMacCore.xcframework, which the Xcode project links.
#
#   ios/build-core.sh            release build
#   ios/build-core.sh --debug    optimised, with debug info, quicker to rebuild (ios-dev profile)
set -eu
cd "$(dirname "$0")/.."

profile=release
if [ "${1:-}" = "--debug" ]; then profile=ios-dev; fi

export IPHONEOS_DEPLOYMENT_TARGET=17.0
targets="aarch64-apple-ios aarch64-apple-ios-sim"
rustup target add $targets >/dev/null
for t in $targets; do
    cargo build -p seemymac_ffi --lib --profile "$profile" --target "$t"
done

out=ios/build/SeeMyMacCore.xcframework
rm -rf "$out"
xcodebuild -create-xcframework \
    -library "target/aarch64-apple-ios/$profile/libseemymac_ffi.a" -headers ios/core/include \
    -library "target/aarch64-apple-ios-sim/$profile/libseemymac_ffi.a" -headers ios/core/include \
    -output "$out"
echo "Built $out ($profile)"
