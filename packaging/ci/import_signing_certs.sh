#!/usr/bin/env bash
# For GitHub Actions: imports the store signing certificates into a temporary keychain and puts
# it on the search list, so codesign, productbuild and xcodebuild find them.
#
#   CERTS_P12       base64 of a .p12 with each certificate and its private key
#   CERTS_PASSWORD  its export password
set -euo pipefail
: "${CERTS_P12:?the APPLE_DISTRIBUTION_P12 secret is missing}"
: "${CERTS_PASSWORD:?the APPLE_DISTRIBUTION_P12_PASSWORD secret is missing}"
: "${RUNNER_TEMP:?this script is for GitHub Actions}"

keychain="${RUNNER_TEMP}/store-signing.keychain-db"
password="$(uuidgen)"
p12="${RUNNER_TEMP}/store-signing.p12"
security create-keychain -p "${password}" "${keychain}"
security set-keychain-settings -lut 21600 "${keychain}"
security unlock-keychain -p "${password}" "${keychain}"
printf '%s' "${CERTS_P12}" | base64 --decode > "${p12}"
security import "${p12}" -k "${keychain}" -P "${CERTS_PASSWORD}" -f pkcs12 \
    -T /usr/bin/codesign -T /usr/bin/productbuild -T /usr/bin/security -T /usr/bin/xcodebuild
rm -f "${p12}"
# Apple's intermediate, in case the runner image lacks a current one.
if curl -fsSL https://www.apple.com/certificateauthority/AppleWWDRCAG3.cer -o "${RUNNER_TEMP}/wwdr.cer"; then
    security import "${RUNNER_TEMP}/wwdr.cer" -k "${keychain}" >/dev/null 2>&1 || true
fi
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "${password}" "${keychain}" >/dev/null
existing=()
while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    existing+=("${line//\"/}")
done < <(security list-keychains -d user)
security list-keychains -d user -s "${keychain}" ${existing[@]+"${existing[@]}"}
security find-identity -v "${keychain}"
