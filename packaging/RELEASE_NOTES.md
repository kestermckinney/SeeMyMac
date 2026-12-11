# SeeMyMac 0.6.0

This release brings remote audio to the Mac, makes Windows sessions feel at home on a Mac keyboard, and lets you change SeeMyMac's own shortcuts.

## New

- **Remote audio on macOS.** Apple High Performance and RDP sessions now play sound on a Mac. Before, they were silent.
- **Command as Ctrl in Windows sessions.** A new setting, Settings > Keyboard > Windows sessions, defaults to "Command is Ctrl" on a Mac, so Cmd+C, Cmd+V and the rest copy and paste on Windows as they do on the Mac. Control is sent as Ctrl too, so Ctrl+V and Ctrl+P work as usual; the Windows key is on the Keys menu. Mac and VNC sessions keep the Command key setting they had.
- **Change SeeMyMac's shortcuts.** A new Settings > Shortcuts tab lets you change the keys for switching sessions, full screen, new connection and the rest. Click a shortcut and press the new keys; Backspace turns it off and Esc cancels. The menus, the switcher and the help show the keys in use.
- **The pull tab stays where you left it.** When the toolbar is unpinned, the pull tab's position is saved with each connection and comes back when you return to it.

## Fixed

- **Dragging between monitors.** When spanning all local monitors in full screen, dragging a file or window from one monitor to the other no longer leaves the mouse button held down on the remote, and the drag carries on across. Letting go outside the window also releases the button now.
- **Scrolling speed.** A trackpad or Magic Mouse no longer scrolls the remote far too fast. Scrolling now goes by distance, and a slow click of a plain mouse wheel still moves the remote.
- **RDP audio from Windows.** Windows usually offers 44.1 kHz audio, which SeeMyMac did not accept, so RDP sessions had no sound on any platform. SeeMyMac now takes the formats Windows offers.
- **Lock keys in Windows sessions.** SeeMyMac now sets Scroll Lock off, Num Lock on and Caps Lock off when a Windows session starts. A Scroll Lock left on made Excel scroll the sheet with the arrow keys, and a Mac keyboard has no key to turn it off.
- **Keys stuck after Command shortcuts.** macOS sends no key release for a key pressed while Command is held, so such keys stayed down on the remote. They are now released at once.
- The settings window scrolls when it is taller than the app window, and About in the connections menu has its own icon.

## Under the hood

- SeeMyMac now uses gpui 0.3 and updated dependencies, including the latest H.264 decoder with SeeMyMac's fixes for damaged video. Building from source needs Rust 1.100.
- The Flatpak is built with Rust 1.100, and every change is now tested on Linux and Windows before release.

## Installing on macOS

1. Download `SeeMyMac-0.6.0-macOS.pkg` and open it. It is signed with a Developer ID and notarized by Apple, so it opens without a Gatekeeper warning.
2. Follow the installer. It puts **SeeMyMac** in the `Applications` folder inside your home folder (`~/Applications`) without asking for a password, which also lets SeeMyMac update itself.
3. Open **SeeMyMac** from `~/Applications` (or Spotlight).

## Installing on Windows

Download and run `SeeMyMac-0.6.0-setup.exe`. One installer covers both ARM64 and Intel/AMD PCs and installs for your account only, without administrator rights.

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
