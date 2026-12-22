#!/usr/bin/env bash
# Builds dist/Recoon.app and dist/Recoon-<version>.dmg for Apple silicon.
set -euo pipefail
cd "$(dirname "$0")/.."
version=1.0.0
export MACOSX_DEPLOYMENT_TARGET=15.0
app=dist/Recoon.app
[ -d dist ] && find dist -mindepth 1 -delete
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist/icons
(swift scripts/icons.swift assets/mark.svg dist/icons &&
  iconutil -c icns dist/icons/Recoon.iconset -o "$app/Contents/Resources/Recoon.icns") &
icons=$!
(cd core && cargo build --release --quiet)
swift build -c release --product Recoon
wait $icons
cp .build/release/Recoon "$app/Contents/MacOS/Recoon"
cp dist/icons/MenuBar.png "$app/Contents/Resources/MenuBar.png"
cat > "$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>co.velofy.recoon</string>
<key>CFBundleName</key><string>Recoon</string>
<key>CFBundleExecutable</key><string>Recoon</string>
<key>CFBundleIconFile</key><string>Recoon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>15.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.video</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSCameraUseContinuityCameraDeviceType</key><true/>
<key>NSCameraUsageDescription</key><string>Recoon shows your camera in a small rectangle on the screen, so that it is in your recording.</string>
<key>NSMicrophoneUsageDescription</key><string>Recoon records your voice with your screen.</string>
<key>NSHumanReadableCopyright</key><string>Velofy. MIT License.</string>
</dict></plist>
P
codesign --force --sign - --identifier co.velofy.recoon "$app"
codesign --verify --strict "$app"
stage=dist/dmg
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname Recoon -srcfolder "$stage" -format UDZO -o "dist/Recoon-$version.dmg"
echo "built $app and dist/Recoon-$version.dmg"
