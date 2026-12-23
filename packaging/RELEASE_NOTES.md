# SeeMyMac 1.0.1

SeeMyMac 1.0.1 adds light and dark themes and fixes black connection pictures. It follows 1.0.0 closely, so everything that was new in 1.0.0 is listed here too.

## What's new in 1.0.1

### New

- **Light and dark themes.** SeeMyMac now follows your computer's light or dark setting and changes with it. To always use one, choose Light or Dark in Settings > General > Appearance, or click the appearance button on the toolbar to switch between System, Light and Dark. The window's title bar matches.

### Improved

- **On/off switches.** Yes/No menus in the settings and connection forms are now switches.

### Fixed

- **Black pictures in the connection boxes.** The picture for a Remote Desktop connection could be saved while the remote screen was still black. SeeMyMac now waits until there is something to show.

### Under the hood

- The Mac App Store build no longer carries a second, incomplete Info.plist, which made Apple reject the 1.0.0 upload. The Mac download on this page was not affected.
- The iPhone app's privacy manifest now declares the data that signing in to Tailscale collects.

## What's new in 1.0.0

SeeMyMac 1.0.0 adds an iPhone app, a start screen that shows every saved computer, a native 64-bit build for Intel and AMD PCs, and much lighter screen drawing on every platform.

### New: SeeMyMac for iPhone

The iPhone app uses the same connection code as the desktop app. It is being prepared for the App Store and is not among the downloads below.

- **Three kinds of connection.** Apple High Performance and standard VNC for Macs, and Remote Desktop (RDP) for Windows and Linux computers. Passwords are kept in the Keychain.
- **Find computers.** Macs sharing their screen on your network appear in the list; tap one to save it.
- **Built-in Tailscale.** Sign in on the Tailscale screen and the iPhone joins your tailnet as its own device, with no VPN to turn on. Computers on your tailnet that accept connections are listed. You can rename the device or use your own control server.
- **Touch or trackpad.** Tap directly on the remote screen, or move a pointer as on a trackpad, with right-click, drag, scroll and pinch to zoom.
- **Keyboards.** The on-screen keyboard has a bar with Control, Option, Shift, Command, Esc, Tab, arrows and F1-F12. Hardware keyboards work too, including Command shortcuts.
- **Sound and clipboard.** High Performance and Remote Desktop sessions play the remote computer's sound, and copied text is shared both ways. Clipboard sharing can be turned off for each computer.
- **Sessions stay open.** Go back to the list, open another computer or switch apps, and your sessions keep running until you disconnect.
- **Displays.** Show one display or all of them on a computer with several. High Performance can use a separate display sized for the phone or mirror the Mac's own screen.
- **Full screen in landscape.** Turn the phone sideways and the remote screen fills it, with only a keyboard button on top.
- **Fast drawing.** Pictures are drawn with Metal, and HEVC video from Apple High Performance is decoded by the iPhone's hardware.

### New on the desktop

- **All your computers on one screen.** SeeMyMac now starts with a box for every saved connection, not only the open ones. Click a box to connect, or its pencil to edit the connection. A green dot marks computers that are connected. The boxes button on the toolbar shows the same view over an open session.
- **Screenshots in the boxes.** A small picture is saved shortly after you connect and shown while that computer is not connected. The pictures stay on your computer. Settings > General > Save a screenshot after connecting turns this off and deletes them.
- **64-bit build for Intel and AMD PCs.** The Windows installer now includes an x64 build, which decodes the screen faster than the 32-bit one. It replaces an earlier 32-bit install and keeps your connections, passwords and settings. ARM PCs still get the ARM64 build.
- **Island opacity.** A slider in Settings > General sets how solid the floating toolbar looks.
- **Show password.** Every password field has an eye button to show or hide what you typed.
- **Session stats.** The Stats button on the toolbar, or Session > Show Session Stats on a Mac, shows timing for the current session.

### Improved

- **Drawing.** Only the parts of the remote screen that changed are copied and redrawn in Remote Desktop and VNC sessions. In a Remote Desktop test with small, frequent changes, SeeMyMac copied about 20 times less data.
- **Sharper Remote Desktop.** A session matched to its window is drawn at its exact size instead of being stretched by a fraction of a pixel.
- **Less work when idle.** SeeMyMac checks for changes less often while a session is quiet.
- **Less copying and memory churn.** VNC and High Performance decoding reuse their buffers, and pictures are prepared without holding up the connection.
- **Faster start on Windows.** The first window appears about 40 ms sooner on PCs that do not have the Inter font.

### Fixed

- **Keys stuck down on the remote computer.** Letting go of Shift just before a symbol key such as `!` could leave Shift pressed in GNOME Remote Desktop sessions. New pictures in Apple High Performance sessions, and switching to another window with a key held, could also leave Shift, Ctrl, Option or Command pressed.
- **No sound from Windows with drives and printers off.** Windows sends sound only when device sharing is offered, so Remote Desktop sessions with drives and printers turned off were silent. They now play sound.
- **Sound that stopped for good.** If playback stalls in an Apple High Performance session, SeeMyMac now keeps trying to restart it.
- **Unreadable settings file.** The automatic update check no longer overwrites a settings file that SeeMyMac could not read.
- **Uninstalling on Windows.** After a 32-bit install is replaced by the 64-bit build, there is one uninstaller and it removes the whole folder.

### Under the hood

- SeeMyMac can now be packaged for the App Store, the Mac App Store and the Microsoft Store. Store builds are updated by the store instead of SeeMyMac's own updater.
- Two VNC features, ContinuousUpdates and Tight JPEG, and display-paced drawing are included as experiments and are off by default (`SEEMYMAC_VNC_CONTINUOUS_UPDATES`, `SEEMYMAC_VNC_TIGHT_JPEG`, `SEEMYMAC_PRESENTATION_PACING`).
- New timing logs and test tools measure start-up, decoding and drawing. The results are in `PERFORMANCE_PLAN.md`.

## Installing on macOS

1. Download `SeeMyMac-1.0.1-macOS.pkg` and open it. It is signed with a Developer ID and notarized by Apple, so it opens without a Gatekeeper warning.
2. Follow the installer. It puts **SeeMyMac** in the `Applications` folder inside your home folder (`~/Applications`) without asking for a password, which also lets SeeMyMac update itself.
3. Open **SeeMyMac** from `~/Applications` (or Spotlight).

## Installing on Windows

Download and run `SeeMyMac-1.0.1-setup.exe`. One installer covers ARM64, 64-bit and 32-bit PCs and installs for your account only, without administrator rights.

## Installing on Linux

Add the SeeMyMac remote (and Flathub, which supplies the runtime) and install the app:

```bash
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak remote-add --user --if-not-exists seemymac https://kestermckinney.github.io/SeeMyMac/flatpak/seemymac.flatpakrepo
flatpak install --user seemymac io.github.kestermckinney.SeeMyMac
```

Then open SeeMyMac from your applications menu or run `flatpak run io.github.kestermckinney.SeeMyMac`. Builds are x86_64 only. You can still download `SeeMyMac.flatpak` from the release and install it with `flatpak install --user SeeMyMac.flatpak`.

If you installed the 0.5.0 bundle, add the remote as above and switch to it with `flatpak install --user --reinstall seemymac io.github.kestermckinney.SeeMyMac`. Your settings are kept.

If you had a release before 0.5.0 installed (app ID `io.gitlab.kestermckinney.SeeMyMac`), copy your saved connections and settings across, then remove the old app:

```bash
mkdir -p ~/.var/app/io.github.kestermckinney.SeeMyMac/config
cp -r ~/.var/app/io.gitlab.kestermckinney.SeeMyMac/config/SeeMyMac ~/.var/app/io.github.kestermckinney.SeeMyMac/config/
flatpak uninstall io.gitlab.kestermckinney.SeeMyMac
```

All downloads are on the [GitHub releases page](https://github.com/kestermckinney/SeeMyMac/releases/latest).
