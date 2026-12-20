# SeeMyMac for iPhone

A SwiftUI app that uses the desktop app's Rust protocol code. GPUI has no iOS backend, so
only the protocol modules are shared. The GPUI app is behind the `desktop` Cargo feature,
and the iPhone build turns it off.

```
ios/
  core/            seemymac_ffi: a C interface to the shared Rust code (staticlib)
    include/       seemymac.h + module.modulemap (imported in Swift as SeeMyMacCore)
  SeeMyMac/        the SwiftUI app
  project.yml      XcodeGen spec (the .xcodeproj is generated, not checked in)
  build-core.sh    builds core for device + simulator into build/SeeMyMacCore.xcframework
  generate.sh      build-core.sh, then xcodegen
```

## Build

Requires Xcode, Rust 1.100+ and XcodeGen (`brew install xcodegen`).

```sh
ios/generate.sh --debug     # or without --debug for an optimised core
open ios/SeeMyMac.xcodeproj
```

Run `ios/build-core.sh` again after changing any Rust code. The simulator build is for
Apple silicon only.

Test the C interface with `cargo test -p seemymac_ffi`.

## Status: milestone 1 (VNC / Screen Sharing)

- Saved Macs (UserDefaults), with passwords in the Keychain
- Connect over VNC with Apple authentication, and ask for the password again when it is rejected
- Show the screen with pinch to zoom
- Touch input: tap to click, two-finger tap to right-click, touch and hold then drag to drag,
  two-finger drag to scroll
- On-screen keyboard typing, with a bar above it holding ⌃ ⌥ ⇧ ⌘ (tap to hold one for the
  next key or click, Command-click included), Esc, Tab, the arrows, forward delete,
  Home/End, Page Up/Down and F1–F12
- Hardware keyboards: keys are sent with their modifiers whenever the screen is showing
  (Command → Command, Option → Option). The app claims no editing shortcuts, so Command-C,
  Command-Z and the like should reach the Mac; iOS keeps Command-Tab and Command-Space.
  Not yet checked with a real keyboard: XCUITest's simulated keys carry no modifiers.

## Next

- Metal rendering with dirty rectangles in place of whole-frame CGImage copies
- Clipboard sync, Bonjour discovery (`discover.rs`), trackpad-style pointer mode
- Apple High Performance (hp/) with VideoToolbox decode, then RDP
