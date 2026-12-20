#!/bin/sh
# Regenerates icon.icns, the fallback icon for macOS before 26, from ro.icon.
# actool draws it on Apple's grid: a 1024 canvas with the 824 rounded tile.
# On macOS 26 and later the bundler compiles ro.icon into Assets.car instead.
# Needs Xcode 26 or later. Run from anywhere: sh desktop/icons/make-icns.sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp -R "$here/ro.icon" "$work/Icon.icon"
mkdir "$work/out"
xcrun actool "$work/Icon.icon" --compile "$work/out" \
    --output-format human-readable-text --errors \
    --output-partial-info-plist "$work/out/partial.plist" \
    --app-icon Icon --standalone-icon-behavior all \
    --enable-on-demand-resources NO --development-region en \
    --target-device mac --platform macosx \
    --minimum-deployment-target 14.0 </dev/null
cp "$work/out/Icon.icns" "$here/icon.icns"
