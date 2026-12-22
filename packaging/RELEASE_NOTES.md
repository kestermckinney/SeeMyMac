# SeeMyMac 1.0.0

SeeMyMac now has an iPhone app, and the desktop app does less work to draw each screen update.

## New

- **SeeMyMac for iPhone.** Connect to Macs with Apple High Performance or VNC, and to Windows and Linux computers with Remote Desktop. It has touch and trackpad pointer modes, clipboard sync, sound, several open sessions at once and a built-in Tailscale connection.
- **Island opacity.** A slider in Settings > General sets how solid the floating toolbar looks.
- **Show password.** Every password field has a button to show or hide what you typed.

## Improved

- **Drawing.** Only the parts of the remote screen that changed are uploaded and redrawn, and SeeMyMac does less in the background while a session is idle.

## Fixed

- **Shift stuck down on the remote computer.** Letting go of Shift just before a symbol key such as `!` could leave Shift pressed in GNOME Remote Desktop sessions. New pictures in Apple High Performance sessions, and switching to another window with a key held, could also leave Shift, Ctrl, Option or Command pressed.

## Installing on macOS

1. Download `SeeMyMac-1.0.0-macOS.pkg` and open it. It is signed with a Developer ID and notarized by Apple, so it opens without a Gatekeeper warning.
2. Follow the installer. It puts **SeeMyMac** in the `Applications` folder inside your home folder (`~/Applications`) without asking for a password, which also lets SeeMyMac update itself.
3. Open **SeeMyMac** from `~/Applications` (or Spotlight).

## Installing on Windows

Download and run `SeeMyMac-1.0.0-setup.exe`. One installer covers both ARM64 and Intel/AMD PCs and installs for your account only, without administrator rights.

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
