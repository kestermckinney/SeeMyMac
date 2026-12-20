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
ios/generate.sh --debug     # quicker Rust rebuilds; without --debug: a release (LTO) core
open ios/SeeMyMac.xcodeproj
```

Run `ios/build-core.sh` again after changing any Rust code. The simulator build is for
Apple silicon only.

Test the C interface with `cargo test -p seemymac_ffi`.

## Status: milestone 1 (VNC / Screen Sharing)

- Saved Macs (UserDefaults), with passwords in the Keychain
- Connect over VNC with Apple authentication, and ask for the password again when it is rejected
- Show the screen with Metal and pinch to zoom. Each update copies only the areas the Mac
  changed into one texture (rfb.rs records them when the iPhone app asks). The view is the
  size of the phone's screen, with mipmaps so a large screen stays legible when shrunk. The
  shader is compiled at launch, so building needs no Metal toolchain download.
- Touch input: tap to click, two-finger tap to right-click, touch and hold then drag to drag,
  two-finger drag to scroll
- Trackpad mode (the pointer button in the toolbar; remembered between launches). One finger
  moves a pointer drawn over the picture, faster for quick swipes, and taps click where the
  pointer is. Two-finger tap right-clicks, touch and hold then drag drags, and two-finger
  drag scrolls. A zoomed-in picture scrolls to keep the pointer in view.
- On-screen keyboard typing, with a bar above it holding ⌃ ⌥ ⇧ ⌘ (tap to hold one for the
  next key or click, Command-click included), Esc, Tab, the arrows, forward delete,
  Home/End, Page Up/Down and F1–F12
- Hardware keyboards: keys are sent with their modifiers whenever the screen is showing
  (Command → Command, Option → Option). The app claims no editing shortcuts, so Command-C,
  Command-Z and the like should reach the Mac; iOS keeps Command-Tab and Command-Space.
  Not yet checked with a real keyboard: XCUITest's simulated keys carry no modifiers.

- Clipboard sync (per Mac, on by default). The Mac's copied text goes straight onto the
  iPhone's clipboard. Text copied on the iPhone goes to the Mac when a session connects
  and whenever SeeMyMac comes back to the front, if iOS says the clipboard changed. It
  isn't checked on a timer, because each read of another app's text can bring up iOS's
  "Allow Paste" prompt (Settings → SeeMyMac → Paste from Other Apps → Allow stops it).

- Finds Macs with Screen Sharing turned on (`_rfb._tcp`) through the system's Bonjour
  (NWBrowser, then dns_sd for the host name and IPv4 address) while the list is on screen.
  Tap one to save it, with its `.local` host name. Macs already saved, by name, host name
  or address, aren't offered again. This doesn't use the desktop's `discover.rs`: its
  mdns-sd sends its own multicast, which iOS allows only with a multicast entitlement Apple
  grants on request. The Tailscale search isn't available either (there's no Tailscale
  command-line tool on iOS).

- Apple High Performance (per Mac, the default for new ones; needs macOS 14+ on Apple
  silicon). The protocol is the shared Rust code in hp/. On iOS its video is decoded by
  VideoToolbox (`src/hp/vt.rs`) into BGRA `CVPixelBuffer`s that never leave the GPU: the
  renderer wraps each one as a Metal texture and blits it into its mipmapped texture. If
  VideoToolbox can't decode the stream, the built-in software decoders take over. Not yet:
  audio, virtual displays, file copy.

  The VideoToolbox tests run inside the simulator:

  ```sh
  CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn <simulator id>" \
    cargo test --no-default-features --lib --target aarch64-apple-ios-sim hp::vt
  ```

## Next

- High Performance audio (AudioToolbox, as on macOS), then RDP
