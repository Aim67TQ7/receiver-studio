#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
app="dist/Receiver Studio.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/receiver-studio "$app/Contents/MacOS/receiver-studio"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Receiver Studio</string>
<key>CFBundleDisplayName</key><string>Receiver Studio</string>
<key>CFBundleIdentifier</key><string>com.receiverstudio.desktop</string>
<key>CFBundleExecutable</key><string>receiver-studio</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSInputMonitoringUsageDescription</key><string>Read Logitech receiver reports to discover and pair compatible keyboards and mice.</string>
</dict></plist>
PLIST
cp LICENSE THIRD-PARTY-LICENSES.txt "$app/Contents/Resources/"
xattr -cr "$app"
codesign --force --sign - "$app"
printf '%s\n' "Built: $PWD/$app"
