#!/usr/bin/env bash
# Wraps the desktop executable in a macOS application bundle, so that it can
# be double-clicked and shows up as an app and not a terminal program.
#
# Usage: scripts/macos-bundle.sh <executable> <version> <output-directory>
set -euo pipefail

binary="$1"
version="$2"
out="$3"

app="$out/Not Syncing.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$binary" "$app/Contents/MacOS/notsyncing"
chmod +x "$app/Contents/MacOS/notsyncing"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Not Syncing</string>
    <key>CFBundleDisplayName</key>
    <string>Not Syncing</string>
    <key>CFBundleIdentifier</key>
    <string>com.dustinmcafee.notsyncing</string>
    <key>CFBundleExecutable</key>
    <string>notsyncing</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version%%-*}</string>
    <key>CFBundleVersion</key>
    <string>${version%%-*}</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.role-playing-games</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# An ad-hoc signature: not a developer identity, but Apple silicon will not
# run a binary with none at all.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$app"
fi
echo "bundled $app"
