#!/usr/bin/env bash
# Builds dist/Osdy Code.app, dist/gentle-shell-gpui-<version>-macos-<arch>.zip
# (what the in-app updater downloads) and dist/Osdy-Code-<version>-macos-<arch>.dmg,
# the same signed app with an
# Applications shortcut (what people download to install by dragging).
#
#   packaging/macos/bundle.sh <target-triple> <version>
#   packaging/macos/bundle.sh aarch64-apple-darwin 0.1.0
#
# Set GENTLE_BIN=<path> to bundle an already-built binary instead of running
# `cargo build --profile dist --target <target-triple>` (the shipping profile).
#
# Set OSDY_SIGNING_IDENTITY=<certificate name or SHA-1> to sign with a
# code-signing certificate; without it the app is signed ad hoc. macOS ties
# Privacy & Security permissions to the signature: with a certificate they
# survive new versions, ad hoc every build looks like a different app.
# OSDY_REQUIRE_SIGNING=1 (release CI) refuses to sign ad hoc.
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <target-triple> <version>" >&2
  exit 2
fi
target="$1"
version="$2"
case "$target" in
  aarch64-apple-darwin) arch=aarch64 ;;
  x86_64-apple-darwin) arch=x86_64 ;;
  *) echo "unsupported macOS target: $target" >&2; exit 2 ;;
esac

root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
min_macos=11.0

if [[ -n "${GENTLE_BIN:-}" ]]; then
  binary="$GENTLE_BIN"
else
  MACOSX_DEPLOYMENT_TARGET="$min_macos" \
    cargo build --profile dist --locked -p gentle-shell-gpui --target "$target"
  binary="target/$target/dist/gentle-shell-gpui"
fi
[[ -x "$binary" ]] || { echo "missing binary: $binary" >&2; exit 1; }

app="dist/Osdy Code.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/gentle-shell-gpui"
cp packaging/icons/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
sed -e "s/@VERSION@/$version/g" -e "s/@MIN_MACOS@/$min_macos/g" \
  packaging/macos/Info.plist > "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# Stray xattrs (quarantine, Finder info) would break the signature seal.
xattr -cr "$app"
identity="${OSDY_SIGNING_IDENTITY:-}"
if [[ -z "$identity" ]]; then
  if [[ "${OSDY_REQUIRE_SIGNING:-}" == 1 ]]; then
    echo "OSDY_SIGNING_IDENTITY is not set and OSDY_REQUIRE_SIGNING=1" >&2
    exit 1
  fi
  echo "warning: signing ad hoc; macOS permissions won't survive the next version" >&2
  codesign --force --deep --sign - "$app"
else
  codesign --force --deep --sign "$identity" "$app"
  # The designated requirement must be exactly bundle id + certificate leaf
  # (never a cdhash): that is what keeps permissions across versions.
  bundle_id="$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")"
  requirement="$(codesign -d -r- "$app" 2>&1)" || {
    echo "cannot read the designated requirement: $requirement" >&2
    exit 1
  }
  requirement="$(printf '%s\n' "$requirement" | sed -n 's/^designated => //p')"
  pattern='^identifier "([^"]+)" and certificate leaf = H"([0-9a-fA-F]{40})"$'
  if [[ ! "$requirement" =~ $pattern ]] || [[ "${BASH_REMATCH[1]}" != "$bundle_id" ]]; then
    echo "signature is not tied to the certificate: ${requirement:-<none>}" >&2
    exit 1
  fi
  leaf="${BASH_REMATCH[2]}"
  # Signed by SHA-1 (CI), the leaf must be that very certificate.
  if [[ "$identity" =~ ^[0-9a-fA-F]{40}$ ]] \
    && [[ "$(tr a-f A-F <<<"$leaf")" != "$(tr a-f A-F <<<"$identity")" ]]; then
    echo "signed with certificate $leaf, expected $identity" >&2
    exit 1
  fi
fi
codesign --verify --deep --strict "$app"

zip="dist/gentle-shell-gpui-$version-macos-$arch.zip"
rm -f "$zip"
# No AppleDouble `._*` entries: non-Apple unzippers (incl. the in-app
# updater) would write them into the bundle and invalidate the seal.
ditto -c -k --norsrc --noextattr --noacl --keepParent "$app" "$zip"

dmg="dist/Osdy-Code-$version-macos-$arch.dmg"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
ditto --norsrc --noextattr --noacl "$app" "$stage/Osdy Code.app"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "Osdy Code" -srcfolder "$stage" -ov -format UDZO "$dmg"

echo "$app"
echo "$zip"
echo "$dmg"
