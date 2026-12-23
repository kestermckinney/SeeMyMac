# Releasing on the App Store and the Microsoft Store

`.github/workflows/store-release.yml` builds the store packages. The same `vX.Y.Z` tag that
starts the installer release (`RELEASING.md`) starts it.

| Job | Output |
| --- | --- |
| `windows` | `SeeMyMac-X.Y.Z.msixbundle` (ARM64, x64 and x86, signed later by the Store) |
| `macos` | `SeeMyMac-X.Y.Z-<build>-AppStore.pkg` (universal, sandboxed) |
| `ios` | `SeeMyMac.ipa` |
| `app-store-connect` | uploads both Apple builds; submits them for review when `STORE_SUBMIT` is `true` |
| `partner-center` | submits the bundle for certification when `STORE_SUBMIT` is `true` |

**Actions → Store packages → Run workflow** builds without submitting. Tick *upload* to send the
Apple builds to TestFlight. (GitHub offers the button once the workflow is on the default branch.)

## The store builds

The desktop store builds use the Cargo feature `store`, which removes the in-app updater. On
macOS the app also runs in the App Sandbox, so it:

- always saves fetched files in Downloads, so Settings has no folder choice;
- doesn't call the Tailscale command-line tool, so tailnet computers aren't listed. Connecting to
  one by its MagicDNS name or address still goes through the system;
- saves RDP print jobs in Downloads instead of printing them;
- keeps its settings in its own container, apart from the direct download's.

The Microsoft Store package's version is SeeMyMac's with a fourth number, always 0: 1.0.0.0.

## One-time setup

### Apple

1. In the developer portal, register the App ID `io.github.kestermckinney.SeeMyMac` (iOS and
   macOS). The App Store Connect record must use this bundle ID, with both platforms added.
2. Create two distribution profiles for it with the Apple Distribution certificate: *App Store
   Connect* (iOS) and *Mac App Store Connect*.
3. The API key in `NOTARY_API_KEY` also uploads and submits, so it needs the **App Manager** role.

### Microsoft

1. Compare Partner Center → SeeMyMac → Product identity with the defaults in
   `windows/store/build_store.ps1`. Set the variables below for any that differ.
2. The Entra app ProjectNotes publishes with can be used here too, as it belongs to the same
   Partner Center account.

### GitHub (Settings → Secrets and variables → Actions)

| Secret | Contents |
| --- | --- |
| `APPLE_DISTRIBUTION_P12`, `APPLE_DISTRIBUTION_P12_PASSWORD` | Base64 of a `.p12` with **Apple Distribution** and **3rd Party Mac Developer Installer** (certificates and keys), and its password. Same as ProjectNotes |
| `MACOS_APPSTORE_PROFILE` | Base64 of the Mac profile (`.provisionprofile`) |
| `IOS_APPSTORE_PROFILE` | Base64 of the iOS profile (`.mobileprovision`) |
| `MSSTORE_TENANT_ID`, `MSSTORE_SELLER_ID`, `MSSTORE_CLIENT_ID`, `MSSTORE_CLIENT_SECRET` | Same as ProjectNotes |

| Variable | Value |
| --- | --- |
| `MSSTORE_PRODUCT_ID` | SeeMyMac's Store ID (Product identity page) |
| `USES_NON_EXEMPT_ENCRYPTION` | `true` or `false`: your answer to Apple's export compliance question. SeeMyMac contains its own encryption (TLS, SRTP, WireGuard through Tailscale), not only the system's |
| `STORE_SUBMIT` | `true`, once the first version is in each store |
| `MSIX_IDENTITY_NAME`, `MSIX_PUBLISHER`, `MSIX_PUBLISHER_DISPLAY_NAME` | Only to override the defaults |

The upload and submission jobs use the `store-release` environment. Add required reviewers to
it to approve each one.

## The first version

Make it by hand: neither store accepts an automated first submission without a finished listing.

1. Run the workflow with *upload* ticked.
2. In App Store Connect, fill in the listing and screenshots for iOS and macOS, attach the
   TestFlight builds and submit.
3. In Partner Center, fill in the listing, upload the `.msixbundle` artifact and submit. It asks
   why the app needs `runFullTrust`: it is a Win32 desktop app.
4. Set `STORE_SUBMIT` to `true`.

## Each release

Follow `RELEASING.md`, and rewrite `packaging/ci/STORE_WHATS_NEW.txt` ("What's New" on the App
Store) before tagging. Its first line must name the version. Approved App Store versions wait
for you to release them in App Store Connect.

If an upload has already gone through, re-run the whole workflow rather than the failed job: App
Store Connect refuses a build number it has seen.

## Building locally

```bash
packaging/macos/build_appstore.sh --unsigned    # try the sandboxed app on this Mac
PROVISIONING_PROFILE=<file> packaging/macos/build_appstore.sh
PROVISIONING_PROFILE=<file> packaging/ios/build_appstore.sh
```

```powershell
powershell -ExecutionPolicy Bypass -File .\tools\build-installers.ps1 -Store
```

To install the bundle on a PC, run `packaging\windows\store\build_store.ps1 -Local` with the two
binaries it built.

## Review risks

- **Private AppKit selectors (Mac).** gpui's macOS backend uses `_zoomFill:`,
  `_windowRestorationOptions` and `_opaqueRectForWindowMoveWhenInTitlebar`. If Apple rejects them
  (ITMS-90338, guideline 2.5.1), patch gpui_platform_macos under `vendor/`, as is done for Linux.
- **Background audio (iPhone).** The app plays silence to keep sessions running in the background.
  Guideline 2.5.4 allows the `audio` mode only for audible content, so explain in the review notes
  that sessions play the remote computer's sound, or expect to have to change this.
