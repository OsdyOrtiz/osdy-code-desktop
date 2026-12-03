#!/usr/bin/env bash
# Checks bundle.sh's signing guard with a fake codesign (no keychain, no real
# signing): only a designated requirement of exactly bundle id + the expected
# certificate leaf may be packaged.
#
#   packaging/macos/test-bundle-signing.sh
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
s="$(mktemp -d)"
trap 'rm -rf "$s"' EXIT
mkdir -p "$s"/{bin,tmp,home,packaging/macos,packaging/icons}
cp "$root"/packaging/macos/{bundle.sh,Info.plist} "$s/packaging/macos/"
cp "$root/packaging/icons/AppIcon.icns" "$s/packaging/icons/"
printf '#!/bin/sh\nexit 0\n' > "$s/bin/fixture"
for tool in ditto hdiutil; do cp "$s/bin/fixture" "$s/bin/$tool"; done
cat > "$s/bin/codesign" <<'SH'
#!/bin/bash
case "$1" in
  --force|--verify) exit 0 ;;
  -d) ;;
  *) exit 99 ;;
esac
id='identifier "io.github.osdyortiz.osdy-code-desktop"'
case "$DR" in
  error) exit 5 ;;
  leaf) printf 'designated => %s and certificate leaf = H"%s"\n' "$id" "$IDENTITY" >&2 ;;
  other-leaf) printf 'designated => %s and certificate leaf = H"%s"\n' "$id" "ffffffffffffffffffffffffffffffffffffffff" >&2 ;;
  wrong-id) printf 'designated => identifier "ioXgithubYosdyortizZosdy-code-desktop" and certificate leaf = H"%s"\n' "$IDENTITY" >&2 ;;
  identifier) printf 'designated => %s\n' "$id" >&2 ;;
  compound) printf 'designated => %s and cdhash H"%s"\n' "$id" "$IDENTITY" >&2 ;;
  cdhash|long)
    printf 'designated => cdhash H"%s"\n' "$IDENTITY" >&2
    if [[ "$DR" == long ]]; then
      exec awk 'BEGIN { for (i=0;i<500000;i++) print "detail" }' >&2
    fi ;;
esac
SH
chmod +x "$s/bin/"*
sha=0123456789ABCDEFFEDCBA987654321001234567
bundle() {
  env -i PATH="$s/bin:/usr/bin:/bin" HOME="$s/home" TMPDIR="$s/tmp" \
    GENTLE_BIN="$s/bin/fixture" OSDY_REQUIRE_SIGNING=1 \
    OSDY_SIGNING_IDENTITY="$2" IDENTITY="$sha" DR="$1" \
    /bin/bash "$s/packaging/macos/bundle.sh" aarch64-apple-darwin "$1"
}
bundle leaf "$sha" >/dev/null
for dr in error identifier wrong-id compound cdhash long other-leaf; do
  if bundle "$dr" "$sha" >"$s/out" 2>"$s/err"; then
    echo "accepted invalid designated requirement: $dr" >&2
    exit 1
  fi
done
rc=0
bundle missing '' >"$s/out" 2>"$s/err" || rc=$?
[[ "$rc" == 1 ]]
grep -Fxq 'OSDY_SIGNING_IDENTITY is not set and OSDY_REQUIRE_SIGNING=1' "$s/err"
echo "bundle signing guard: ok"
