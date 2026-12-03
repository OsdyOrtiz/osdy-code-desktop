#!/usr/bin/env bash
# Imports the macOS code-signing certificate into a temporary keychain on a CI
# runner and exports OSDY_SIGNING_IDENTITY (its SHA-1) for bundle.sh.
#
#   MACOS_SIGNING_P12=<base64 .p12> MACOS_SIGNING_P12_PASSWORD=<password> \
#     packaging/macos/import-signing-cert.sh
#
# A stable certificate keeps the app's designated requirement (bundle id +
# certificate) the same across versions, so macOS keeps the Privacy & Security
# permissions people granted. Fails when the secrets are missing: a release
# signed ad hoc would silently drop those permissions for every user.
set -euo pipefail

: "${MACOS_SIGNING_P12:?MACOS_SIGNING_P12 secret is missing (see docs/development.md#macos-signing-certificate)}"
: "${MACOS_SIGNING_P12_PASSWORD:?MACOS_SIGNING_P12_PASSWORD secret is missing (see docs/development.md#macos-signing-certificate)}"

tmp="${RUNNER_TEMP:-${TMPDIR:-/tmp}}"
keychain="$tmp/osdy-signing.keychain-db"
p12="$(mktemp "$tmp/osdy-signing.XXXXXX")"
imported=0
cleanup() {
  rm -f "$p12"
  # On failure nothing downstream will use (or clean) the keychain.
  if [[ "$imported" != 1 ]]; then
    security delete-keychain "$keychain" 2>/dev/null || true
  fi
}
trap cleanup EXIT
keychain_password="$(uuidgen)"

printf '%s' "$MACOS_SIGNING_P12" | base64 --decode > "$p12"

security delete-keychain "$keychain" 2>/dev/null || true
security create-keychain -p "$keychain_password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$keychain_password" "$keychain"
security import "$p12" -k "$keychain" -P "$MACOS_SIGNING_P12_PASSWORD" \
  -f pkcs12 -T /usr/bin/codesign >/dev/null
# Lets codesign use the key without a confirmation dialog.
security set-key-partition-list -S apple-tool:,apple:,codesign: -s \
  -k "$keychain_password" "$keychain" >/dev/null

# codesign only searches keychains in the user search list: prepend ours.
current="$(security list-keychains -d user)"
search=("$keychain")
while IFS= read -r line; do
  line="${line#"${line%%[![:space:]]*}"}"
  line="${line#\"}"
  line="${line%\"}"
  [[ -n "$line" ]] && search+=("$line")
done <<<"$current"
security list-keychains -d user -s "${search[@]}"

# A self-signed certificate isn't trusted, so `find-identity -v` would skip it;
# list all and take the first code-signing identity of this keychain.
identities="$(security find-identity -p codesigning "$keychain")"
identity="$(awk '/^ *[0-9]+\)/ { print $2; exit }' <<<"$identities")"
[[ -n "$identity" ]] || { echo "no code-signing identity in the certificate" >&2; exit 1; }

if [[ -n "${GITHUB_ENV:-}" ]]; then
  echo "OSDY_SIGNING_IDENTITY=$identity" >> "$GITHUB_ENV"
  echo "OSDY_SIGNING_KEYCHAIN=$keychain" >> "$GITHUB_ENV"
else
  echo "OSDY_SIGNING_IDENTITY=$identity"
fi
imported=1
