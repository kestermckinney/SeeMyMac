#!/usr/bin/env bash
# For GitHub Actions: sends a built package to App Store Connect.
#
#   app_store.sh upload <ios|macos> <.ipa or .pkg>            validate and upload (TestFlight)
#   app_store.sh submit <ios|macos> <.ipa or .pkg> <version>  submit the uploaded build for App
#                                                             Review with STORE_WHATS_NEW.txt
#
# An approved version is released by hand in App Store Connect.
#
# Environment: NOTARY_API_KEY (base64 .p8), NOTARY_API_KEY_ID, NOTARY_API_ISSUER_ID, BUNDLE_ID, and
# for submit USES_NON_EXEMPT_ENCRYPTION (true or false).
set -euo pipefail
action="${1:?upload or submit}"; platform="${2:?ios or macos}"; package="${3:?the .ipa or .pkg}"
[[ -f "${package}" ]] || { echo "error: ${package} not found" >&2; exit 1; }
for v in NOTARY_API_KEY NOTARY_API_KEY_ID NOTARY_API_ISSUER_ID; do
    [[ -n "${!v:-}" ]] || { echo "error: the $v secret is missing" >&2; exit 1; }
done
umask 077

case "${action}" in
upload)
    # Where altool looks for the key.
    mkdir -p "$HOME/.appstoreconnect/private_keys"
    printf '%s' "${NOTARY_API_KEY}" | base64 --decode > "$HOME/.appstoreconnect/private_keys/AuthKey_${NOTARY_API_KEY_ID}.p8"
    auth=(--apiKey "${NOTARY_API_KEY_ID}" --apiIssuer "${NOTARY_API_ISSUER_ID}")
    xcrun altool --validate-app -f "${package}" -t "${platform}" "${auth[@]}"
    xcrun altool --upload-app -f "${package}" -t "${platform}" "${auth[@]}"
    ;;
submit)
    version="${4:?version}"
    case "${USES_NON_EXEMPT_ENCRYPTION:-}" in
        true|false) ;;
        *) echo "error: set the USES_NON_EXEMPT_ENCRYPTION repository variable to true or false (packaging/STORES.md)" >&2; exit 1 ;;
    esac
    key="${RUNNER_TEMP:?}/asc_api_key.json"
    python3 - "${key}" <<'PY'
import base64, json, os, sys
with open(sys.argv[1], "w") as f:
    json.dump({"key_id": os.environ["NOTARY_API_KEY_ID"], "issuer_id": os.environ["NOTARY_API_ISSUER_ID"],
               "key": base64.b64decode(os.environ["NOTARY_API_KEY"]).decode(), "in_house": False}, f)
PY
    # deliver changes only the metadata files that are present: the release notes.
    metadata="${RUNNER_TEMP}/deliver-metadata"
    mkdir -p "${metadata}/en-US"
    cp "$(dirname "$0")/STORE_WHATS_NEW.txt" "${metadata}/en-US/release_notes.txt"
    if [[ "${platform}" == ios ]]; then args=(--platform ios --ipa "${package}"); else args=(--platform osx --pkg "${package}"); fi
    command -v fastlane >/dev/null || brew install fastlane
    # Waits for App Store Connect to finish processing the uploaded build, then submits it.
    fastlane deliver --api_key_path "${key}" --app_identifier "${BUNDLE_ID:?}" --app_version "${version}" "${args[@]}" \
        --skip_binary_upload true --skip_screenshots true --metadata_path "${metadata}" \
        --submit_for_review true --automatic_release false --run_precheck_before_submit false --force true \
        --submission_information "{\"export_compliance_uses_encryption\": ${USES_NON_EXEMPT_ENCRYPTION}, \"add_id_info_uses_idfa\": false}"
    ;;
*) echo "error: unknown action ${action}" >&2; exit 2 ;;
esac
