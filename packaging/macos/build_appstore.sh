#!/usr/bin/env bash
# Builds the Mac App Store package: a universal, sandboxed SeeMyMac.app (Cargo feature "store",
# so no in-app updater), signed for the store and wrapped in
#
#   target/appstore/SeeMyMac-<version>-<build>-AppStore.pkg
#
# It does not upload. The direct download is build_app.sh.
#
# Usage: packaging/macos/build_appstore.sh [BUILD_NUMBER] [--skip-build] [--unsigned]
#   BUILD_NUMBER   CFBundleVersion; App Store Connect wants a new, larger one for every upload
#                  (default: a UTC timestamp)
#   --skip-build   Reuse the binaries already in target/store
#   --unsigned     Sign ad hoc, with the sandbox but no profile, to try the app on this Mac;
#                  makes no .pkg
#
# Settings (environment variables):
#   APP_IDENTITY          default: the keychain's "Apple Distribution" for TEAM_ID
#   INSTALLER_IDENTITY    default: its "3rd Party Mac Developer Installer" (Mac Installer Distribution)
#   PROVISIONING_PROFILE  Mac App Store Connect profile (.provisionprofile) for BUNDLE_ID; required
#                         unless --unsigned
#   TARGETS               as in build_app.sh

set -euo pipefail

TEAM_ID="${TEAM_ID:-2PY624KHXH}"
BUNDLE_ID="io.github.kestermckinney.SeeMyMac"   # shared with the iPhone app and the direct download
TARGETS="${TARGETS:-aarch64-apple-darwin x86_64-apple-darwin}"
MIN_MACOS="13.0"

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
OUT="${ROOT}/target/appstore"
APP="${OUT}/SeeMyMac.app"
# Apart from the direct download's binaries, which build_app.sh --skip-build reuses.
BUILD_DIR="${ROOT}/target/store"

log() { printf '\n==> %s\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }

BUILD_NUMBER=""; DO_BUILD=true; SIGNED=true
for arg in "$@"; do
    case "$arg" in
        --skip-build) DO_BUILD=false ;;
        --unsigned) SIGNED=false ;;
        -*) die "unknown option: $arg" ;;
        *) BUILD_NUMBER="$arg" ;;
    esac
done
BUILD_NUMBER="${BUILD_NUMBER:-$(date -u +%Y%m%d%H%M)}"
[[ "${BUILD_NUMBER}" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] || die "bad build number: ${BUILD_NUMBER}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${ROOT}/Cargo.toml" | head -n 1)"
[[ -n "${VERSION}" ]] || die "could not read the version from Cargo.toml"
PKG="${OUT}/SeeMyMac-${VERSION}-${BUILD_NUMBER}-AppStore.pkg"

# ── Signing setup, checked before the long build ──────────────────────────────
find_identity() { security find-identity -v -p "$1" | sed -n 's/^.*"\(.*\)"$/\1/p' | grep -E -m 1 "$2" || true; }
if [[ "${SIGNED}" == true ]]; then
    APP_IDENTITY="${APP_IDENTITY:-$(find_identity codesigning "^(Apple Distribution|3rd Party Mac Developer Application): .*\(${TEAM_ID}\)$")}"
    INSTALLER_IDENTITY="${INSTALLER_IDENTITY:-$(find_identity basic "^(3rd Party Mac Developer Installer|Mac Installer Distribution): .*\(${TEAM_ID}\)$")}"
    [[ -n "${APP_IDENTITY}" ]] || die "no Apple Distribution certificate for team ${TEAM_ID}"
    [[ -n "${INSTALLER_IDENTITY}" ]] || die "no Mac Installer Distribution certificate for team ${TEAM_ID}"
    [[ -f "${PROVISIONING_PROFILE:-}" ]] || die "set PROVISIONING_PROFILE to the Mac App Store profile for ${BUNDLE_ID}"
    profile_id="$(security cms -D -i "${PROVISIONING_PROFILE}" | plutil -extract 'Entitlements.com\.apple\.application-identifier' raw -o - -)"
    [[ "${profile_id}" == "${TEAM_ID}.${BUNDLE_ID}" ]] || die "the profile is for ${profile_id}, not ${TEAM_ID}.${BUNDLE_ID}"
fi

# ── Build ─────────────────────────────────────────────────────────────────────
export MACOSX_DEPLOYMENT_TARGET="${MIN_MACOS}"
BINARIES=()
for t in ${TARGETS}; do
    if [[ "${DO_BUILD}" == true ]]; then
        log "Building ${t}"
        rustup target add "${t}" >/dev/null
        (cd "${ROOT}" && cargo build --release --locked --features store --bin see_my_mac --target "${t}" --target-dir "${BUILD_DIR}")
    fi
    BINARIES+=("${BUILD_DIR}/${t}/release/see_my_mac")
done

# ── Bundle ────────────────────────────────────────────────────────────────────
log "Creating SeeMyMac.app ${VERSION} (${BUILD_NUMBER})"
rm -rf "${OUT}"; mkdir -p "${APP}/Contents/MacOS" "${APP}/Contents/Resources"
lipo -create "${BINARIES[@]}" -output "${APP}/Contents/MacOS/see_my_mac"

ICONSET="${OUT}/seemymac.iconset"; mkdir -p "${ICONSET}"
for s in 16 32 128 256 512; do
    sips -z "$s" "$s" "${ROOT}/assets/icons/seemac-1024.png" --out "${ICONSET}/icon_${s}x${s}.png" >/dev/null
    sips -z "$((s * 2))" "$((s * 2))" "${ROOT}/assets/icons/seemac-1024.png" --out "${ICONSET}/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "${ICONSET}" -o "${APP}/Contents/Resources/seemymac.icns"
rm -rf "${ICONSET}"

cat > "${APP}/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key><string>en</string>
	<key>CFBundleExecutable</key><string>see_my_mac</string>
	<key>CFBundleIconFile</key><string>seemymac</string>
	<key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
	<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
	<key>CFBundleName</key><string>SeeMyMac</string>
	<key>CFBundleDisplayName</key><string>SeeMyMac</string>
	<key>CFBundlePackageType</key><string>APPL</string>
	<key>CFBundleSupportedPlatforms</key><array><string>MacOSX</string></array>
	<key>CFBundleShortVersionString</key><string>${VERSION}</string>
	<key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
	<key>LSMinimumSystemVersion</key><string>${MIN_MACOS}</string>
	<key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
	<key>NSHighResolutionCapable</key><true/>
	<key>NSLocalNetworkUsageDescription</key><string>SeeMyMac finds and connects to computers on your local network to show and control their screens.</string>
	<key>NSBonjourServices</key><array><string>_rfb._tcp</string><string>_rdp._tcp</string></array>
</dict>
</plist>
PLIST
plutil -lint "${APP}/Contents/Info.plist" >/dev/null

# ── Sign and package ──────────────────────────────────────────────────────────
ENTITLEMENTS="${SCRIPT_DIR}/SeeMyMac-AppStore.entitlements"
if [[ "${SIGNED}" == false ]]; then
    codesign --force --sign - --entitlements "${ENTITLEMENTS}" "${APP}"
    log "Built ${APP} (ad hoc signature, for this Mac only)"
    exit 0
fi

log "Signing with ${APP_IDENTITY}"
cp "${PROVISIONING_PROFILE}" "${APP}/Contents/embedded.provisionprofile"
# A quarantine flag left by the browser that downloaded the profile is an upload error (ITMS-91109).
xattr -cr "${APP}"
# TestFlight and the store compare these with the profile. Xcode would add them itself.
SIGNING_ENTITLEMENTS="${OUT}/signing.entitlements"
cp "${ENTITLEMENTS}" "${SIGNING_ENTITLEMENTS}"
/usr/libexec/PlistBuddy -c "Add :com.apple.application-identifier string ${TEAM_ID}.${BUNDLE_ID}" "${SIGNING_ENTITLEMENTS}"
/usr/libexec/PlistBuddy -c "Add :com.apple.developer.team-identifier string ${TEAM_ID}" "${SIGNING_ENTITLEMENTS}"
codesign --force --sign "${APP_IDENTITY}" --timestamp --entitlements "${SIGNING_ENTITLEMENTS}" "${APP}"
codesign --verify --deep --strict --verbose=2 "${APP}"
rm -f "${SIGNING_ENTITLEMENTS}"

productbuild --component "${APP}" /Applications --sign "${INSTALLER_IDENTITY}" "${PKG}"
pkgutil --check-signature "${PKG}"
log "Built ${PKG}"
