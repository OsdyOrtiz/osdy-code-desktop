#!/usr/bin/env bash
# Regenerates every checked-in icon from assets/mascot/osdy-code-mapache-ambar.svg.
# macOS only (AppKit renders the SVG; iconutil builds the .icns).
# CI never runs this: the outputs are committed.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The mascot without its background square, rasterized once; silhouette.swift
# fills the raccoon's mask with the old background color and enlarges the
# raccoon to fill a transparent canvas (3% margin per side).
root="$(cd "$here/../.." && pwd)"
sed '/<rect id="background"/d' "$root/assets/mascot/osdy-code-mapache-ambar.svg" > "$work/mascot.svg"
swift "$here/render.swift" "$work/mascot.svg" "$work/mascot.png" 1024
swift "$here/silhouette.swift" "$work/mascot.png" "$work/icon.png" 0.03

# One render pass for every size anything needs.
sizes=(16 24 32 48 64 128 256 512 1024)
args=()
for size in "${sizes[@]}"; do
  args+=("$work/$size.png" "$size")
done
swift "$here/render.swift" "$work/icon.png" "${args[@]}"

cp "$work/1024.png" "$here/icon-1024.png"
cp "$work/512.png" "$here/icon-512.png"

# macOS 26+ puts any icon that does not fill the rounded square on a gray
# plate, so the .icns carries the raccoon on a plate of its own.
swift "$here/plate.swift" "$work/icon.png" "$work/mac.png" 0.8
mac_args=()
for size in 16 32 64 128 256 512 1024; do
  mac_args+=("$work/mac-$size.png" "$size")
done
swift "$here/render.swift" "$work/mac.png" "${mac_args[@]}"

iconset="$work/AppIcon.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  cp "$work/mac-$size.png" "$iconset/icon_${size}x${size}.png"
  cp "$work/mac-$((size * 2)).png" "$iconset/icon_${size}x${size}@2x.png"
done
iconutil --convert icns --output "$here/AppIcon.icns" "$iconset"

python3 "$here/ico.py" "$here/icon.ico" \
  "$work/16.png" "$work/24.png" "$work/32.png" "$work/48.png" \
  "$work/64.png" "$work/128.png" "$work/256.png"

echo "icons written to ${here#"$PWD"/}"
