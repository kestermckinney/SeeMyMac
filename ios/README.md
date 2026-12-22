# SeeMyMac for iPhone

A SwiftUI app that uses the desktop app's Rust protocol code. GPUI has no iOS backend, so
only the protocol modules are shared. The GPUI app is behind the `desktop` Cargo feature,
and the iPhone build turns it off.

```
ios/
  core/            seemymac_ffi: a C interface to the shared Rust code (staticlib)
    include/       seemymac.h + module.modulemap (imported in Swift as SeeMyMacCore)
  tailnet/         the built-in Tailscale node (Go, tsnet), built as a C archive
  SeeMyMac/        the SwiftUI app
  project.yml      XcodeGen spec (the .xcodeproj is generated, not checked in)
  build-core.sh    builds core for device + simulator into build/SeeMyMacCore.xcframework
  build-tailnet.sh builds tailnet/ for device + simulator into build/TailnetCore.xcframework
  generate.sh      build-core.sh, build-tailnet.sh, then xcodegen
  make-icon.sh     renders assets/icons/seemac.svg as the app icon (in SeeMyMac/Assets.xcassets)
```

## Build

Requires Xcode, Rust 1.100+, Go 1.27+ and XcodeGen (`brew install go xcodegen`).

```sh
ios/generate.sh --debug     # quicker Rust rebuilds; without --debug: a release (LTO) core
open ios/SeeMyMac.xcodeproj
```

Run `ios/build-core.sh` again after changing any Rust code, and `ios/build-tailnet.sh` after
changing `ios/tailnet`.

To run on an iPhone, connect it, pick it as the run destination in Xcode and press Run.
Signing is automatic with the team in `project.yml` (2PY624KHXH); the first time, Xcode
registers the phone and makes a development profile, and the phone asks you to trust the
developer under Settings → General → VPN & Device Management. For speed on the phone,
build the core with `ios/generate.sh` (without `--debug`). The simulator build is for
Apple silicon only.

Test the C interface with `cargo test -p seemymac_ffi`, and the Tailscale node with
`cd ios/tailnet && go test .`.

The app icon is the desktop icon with square corners (iOS rounds them). After changing
`assets/icons/seemac.svg`, run `ios/make-icon.sh` and commit the new `AppIcon.png`.

## Status: milestone 1 (VNC / Screen Sharing)

- Saved Macs (UserDefaults), with passwords in the Keychain. Delete one with Delete Connection
  in its Edit sheet, Delete in its long-press menu, or a swipe to the left; each closes its
  session and removes its password.
- Connect over VNC with Apple authentication, and ask for the password again when it is rejected
- Show the screen with Metal and pinch to zoom. Each update copies only the areas the Mac
  changed into one texture (rfb.rs records them when the iPhone app asks). The view is the
  size of the phone's screen, with mipmaps so a large screen stays legible when shrunk. The
  shaders are compiled in the background during connection setup and reused across sessions.
  Building the app needs no Metal toolchain download.
- Touch input: tap to click, two-finger tap to right-click, touch and hold then drag to drag,
  two-finger drag to scroll
- Trackpad mode (the Pointer button in the toolbar; remembered between launches). One finger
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
  grants on request. The desktop's Tailscale search isn't available either (there's no
  Tailscale command-line tool on iOS); the built-in node below lists the tailnet instead.

- **Built-in Tailscale node** (the network button, top left). The phone joins the tailnet as
  its own device, named `<phone name>-seemymac` by default (usually `iphone-seemymac`: iOS
  gives apps only "iPhone" as the name) and renamable. It uses Tailscale's tsnet in
  userspace (`ios/tailnet`, Go, linked as a C archive), so no VPN profile is involved.
  - Sign-in is by link only: the Tailscale login page opens inside the app (Safari view),
    so the node keeps running while you sign in. Its keys live in Application Support,
    left out of backups; it stays signed in and listed in the tailnet until Sign Out.
    A custom control server (Headscale) can be set while signed out.
  - It runs while the app is in front: started when the app becomes active, and stopped in
    the background unless a session is live (it may be carrying it).
  - Connections: the Rust core asks the node (`src/tailnet.rs`, registered with
    `smm_tailnet_set`) whether it knows the host (a tailnet IP, a MagicDNS name or a peer's
    name). If so, TCP goes through it, relayed over a loopback socket, and High
    Performance's UDP media is relayed datagram by datagram: the node holds the media ports
    on its tailnet address. While the Tailscale app's VPN is connected (an interface has an
    address in `fd7a:115c:a1e0::/48`), the node carries nothing and the system's route is
    used. `SEEMYMAC_TS_IGNORE_VPN=1` skips that check, for the simulator, which shares the
    Mac's interfaces.
  - "On Your Tailnet" in the list: online peers (not phones or tablets) that answer on
    5900 (Screen Sharing or High Performance) or 3389 (RDP), probed through the node every
    20 seconds. Tap one to save it by its MagicDNS name.

- Apple High Performance (per Mac, the default for new ones; needs macOS 14+ on Apple
  silicon). The protocol is the shared Rust code in hp/. HEVC video is decoded by
  VideoToolbox (`src/hp/vt.rs`) into BGRA `CVPixelBuffer`s that never leave the GPU: the
  renderer wraps each one as a Metal texture and blits it into its mipmapped texture.
  Decoding is asynchronous, several pictures in flight: one 5K picture takes ~31 ms on an
  iPhone 16 Pro Max, so one at a time can't keep up with the Mac. VideoToolbox hands back
  its own YUV (4:4:4 for Apple's HEVC), converted to RGB on the GPU while being copied in,
  rather than converting every picture to BGRA itself. If
  VideoToolbox fails on 3 pictures within 30 s, the built-in software decoder takes over.
  The Mac's sound plays through the same Audio Queue backend as on macOS
  (`src/hp/audio_mac.rs`), with the app's audio session set to playback mixed with other
  apps; after a phone call or another interruption it comes back by itself.
  Unless the Mac's **Mirror Display** setting is on (it's off by default), the session
  moves to a virtual display of its own once connected, landscape at half the phone's
  pixel size (1434x660 on an iPhone 16 Pro Max). `screensharingd` mutes the Mac's
  speakers only while a virtual display is in use, and blanks its screens, so this is how
  the sound plays on the iPhone alone. A Mac at its login window keeps it on its own
  screen: turn on Mirror Display to log in, then Settings → Use Separate Display.
  H.264 is decoded in software: on a recording of one Mac's H.264 stream, VideoToolbox
  rejected about one slice in five (status -8969) that the software decoder took whole.
  `SEEMYMAC_HP_VT_H264=1` tries VideoToolbox for H.264 anyway (worth trying on a real
  iPhone, whose decoder may differ from the simulator's). Not yet: two virtual
  displays, file copy.

  The VideoToolbox tests run inside the simulator. A stream recorded with
  `SEEMYMAC_HP_DUMP=file` replays through VideoToolbox, one line per slice, with
  `SIMCTL_CHILD_SEEMYMAC_REPLAY=file` and `hp::vt::tests::replay -- --ignored --nocapture`.

  ```sh
  CARGO_TARGET_AARCH64_APPLE_IOS_SIM_RUNNER="xcrun simctl spawn <simulator id>" \
    cargo test --no-default-features --lib --target aarch64-apple-ios-sim hp::vt
  ```

- **RDP** (Windows, or a Linux RDP server) uses the desktop's IronRDP client
  (`src/rdp.rs`) through `smm_rdp_connect`, with changed areas kept as for VNC. The desktop
  is sized like High Performance's separate display (landscape, half the phone's pixel
  size); the server's sound plays here, and clipboard text syncs both ways. Tested in the
  simulator against `tools/rdp-test-server`: the picture, clicks, typed keys and both
  clipboard directions. Not yet: shared folders, printers, smart cards, RD Gateway,
  RemoteApp, and following the phone's rotation.
- Sessions stay open. Going back to the list leaves a session connected; its computer shows
  Connecting…, Connected or Disconnected, and an ✕ button (also Disconnect in the row's
  long-press menu and leading swipe) closes it. Opening it again shows the running session
  without reconnecting. Several computers can be open at once. Deleting a computer closes
  its session. SessionManager owns the sessions; a session's display link drops to 10 Hz,
  only for its events, while its screen isn't showing.
- Sessions keep running in the background (the `audio` background mode). iOS suspends an
  app soon after it leaves the front unless it is playing sound, so while a session is live
  the audio session stays active and an engine plays silence, mixed with other apps' sound.
  Once no session is live (each closed, or dropped by its computer, which the app checks
  every second in the background), that stops, along with the Tailscale node, and iOS may
  suspend the app. Tested in the simulator against `tools/rdp-test-server`: connected, went
  back, 30 s in the background, then the same session reopened and was closed from the list.
- In portrait the bar holds Settings (the gear: Display, Use Separate Display, Show Stats),
  Pointer (Touch or Trackpad) and the keyboard button.
- A computer with two or more displays: Settings → a display (in portrait) shows one of them,
  or All Displays; turn the phone and that display fills the screen. VNC and RDP send the whole desktop
  as one picture, so the chosen display is cut out of it (the zoomable view is the display's
  size, the renderer clips to it, and touches still map to the whole desktop's pixels).
  Where each display lies comes from the server (ExtendedDesktopSize). A Mac's own VNC
  server doesn't say, so High Performance sessions remember the Mac's layout by host name
  when they connect (`DisplayLayout`, before moving to a display of their own), and a VNC
  session to that host uses it when it tiles the picture exactly, as the desktop app does.
  High Performance showing the Mac's own screens (Mirror Display) instead asks the Mac to
  stream the chosen display (`smm_session_show_display`). Tested in the simulator against a
  fake VNC server reporting two screens, and with no screens and a remembered layout: the
  picture, the clipping in landscape, and taps landing on the chosen display. Not yet
  tested: High Performance against a Mac with two displays.
- Landscape on a phone: full screen, with only a keyboard button (top right). Going back
  and the pointer and other options are in portrait.
- Each new picture is drawn at once, and the display link runs at up to 120 Hz.
- Settings → Show Stats overlays the decoder, pictures per second, decode time and lag.

## Next

- The built-in Tailscale node on a real iPhone: signing in and RDP over Wi-Fi to a computer
  off the LAN work. Still to check: VNC, High Performance through the UDP relay (frame rate
  compared with a direct connection), and mobile data

- Check on a real iPhone: sessions kept in the background for longer than a few minutes,
  and through a phone call
- Check on real hardware: hardware-keyboard modifiers, trackpad mode, Mirror Display
  off (the Mac going dark and quiet), and RDP against Windows
- File copy, and two virtual displays, for High Performance
