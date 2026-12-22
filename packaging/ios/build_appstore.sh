#!/usr/bin/env bash
# Builds the iPhone app for the App Store: the Rust core, the Tailscale node and the Xcode
# project (ios/generate.sh), then an archive exported as
#
#   ios/build/export/SeeMyMac.ipa
#
# It does not upload.
#
# Usage: packaging/ios/build_appstore.sh [BUILD_NUMBER] [--skip-core]
#   BUILD_NUMBER   CFBundleVersion; App Store Connect wants a new, larger one for every upload
#                  (default: a UTC timestamp)
#   --skip-core    Reuse ios/build's Rust and Go libraries
#
# PROVISIONING_PROFILE: an App Store Connect profile (.mobileprovision) to sign with, using the
# keychain's Apple Distribution certificate. Without it Xcode signs automatically, which needs
# an Apple account in Xcode.

set -euo pipefail

TEAM_ID="${TEAM_ID:-2PY624KHXH}"
BUNDLE_ID="io.github.kestermckinney.SeeMyMac"   # as in ios/project.yml
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
IOS="${ROOT}/ios"
ARCHIVE="${IOS}/build/SeeMyMac.xcarchive"
EXPORT="${IOS}/build/export"
die() { echo "error: $*" >&2; exit 1; }

BUILD_NUMBER=""; CORE=true
for arg in "$@"; do
    case "$arg" in
        --skip-core) CORE=false ;;
        -*) die "unknown option: $arg" ;;
        *) BUILD_NUMBER="$arg" ;;
    esac
done
BUILD_NUMBER="${BUILD_NUMBER:-$(date -u +%Y%m%d%H%M)}"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${ROOT}/Cargo.toml" | head -n 1)"

mkdir -p "${IOS}/build"
OPTIONS="${IOS}/build/ExportOptions.plist"
plutil -create xml1 "${OPTIONS}"
plutil -insert method -string app-store-connect "${OPTIONS}"
plutil -insert destination -string export "${OPTIONS}"
plutil -insert teamID -string "${TEAM_ID}" "${OPTIONS}"
# Keep the build number given here.
plutil -insert manageAppVersionAndBuildNumber -bool NO "${OPTIONS}"

if [[ -n "${PROVISIONING_PROFILE:-}" ]]; then
    profile="$(security cms -D -i "${PROVISIONING_PROFILE}")"
    app_id="$(plutil -extract Entitlements.application-identifier raw -o - - <<<"${profile}")"
    [[ "${app_id}" == "${TEAM_ID}.${BUNDLE_ID}" ]] || die "the profile is for ${app_id}, not ${TEAM_ID}.${BUNDLE_ID}"
    name="$(plutil -extract Name raw -o - - <<<"${profile}")"
    uuid="$(plutil -extract UUID raw -o - - <<<"${profile}")"
    for dir in "$HOME/Library/MobileDevice/Provisioning Profiles" "$HOME/Library/Developer/Xcode/UserData/Provisioning Profiles"; do
        mkdir -p "${dir}"
        cp "${PROVISIONING_PROFILE}" "${dir}/${uuid}.mobileprovision"
    done
    SIGNING=(CODE_SIGN_STYLE=Manual "CODE_SIGN_IDENTITY=Apple Distribution" "PROVISIONING_PROFILE_SPECIFIER=${name}")
    EXPORT_ARGS=()
    plutil -insert signingStyle -string manual "${OPTIONS}"
    plutil -insert signingCertificate -string "Apple Distribution" "${OPTIONS}"
    plutil -insert provisioningProfiles -json "{\"${BUNDLE_ID}\":\"${name}\"}" "${OPTIONS}"
else
    SIGNING=(-allowProvisioningUpdates)
    EXPORT_ARGS=(-allowProvisioningUpdates)
    plutil -insert signingStyle -string automatic "${OPTIONS}"
fi

if [[ "${CORE}" == true ]]; then
    "${IOS}/generate.sh"
else
    (cd "${IOS}" && xcodegen generate --spec project.yml)
fi

rm -rf "${ARCHIVE}" "${EXPORT}"
xcodebuild -project "${IOS}/SeeMyMac.xcodeproj" -scheme SeeMyMac -configuration Release \
    -destination 'generic/platform=iOS' -archivePath "${ARCHIVE}" \
    MARKETING_VERSION="${VERSION}" CURRENT_PROJECT_VERSION="${BUILD_NUMBER}" "${SIGNING[@]}" archive
xcodebuild -exportArchive -archivePath "${ARCHIVE}" -exportPath "${EXPORT}" \
    -exportOptionsPlist "${OPTIONS}" ${EXPORT_ARGS[@]+"${EXPORT_ARGS[@]}"}
[[ -f "${EXPORT}/SeeMyMac.ipa" ]] || die "the export produced no SeeMyMac.ipa"
echo "Built ${EXPORT}/SeeMyMac.ipa (${VERSION}, build ${BUILD_NUMBER})"
