#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
app='dist/DATABEND Rust.app'
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" target/databend.iconset
cp target/release/databend "$app/Contents/MacOS/databend"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icon.png --out "target/databend.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/icon.png --out "target/databend.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns target/databend.iconset -o "$app/Contents/Resources/databend.icns"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>databend</string>
<key>CFBundleIdentifier</key><string>com.databend.rust</string>
<key>CFBundleName</key><string>DATABEND Rust</string>
<key>CFBundleDisplayName</key><string>DATABEND Rust</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>2.0.0</string>
<key>CFBundleVersion</key><string>2</string>
<key>CFBundleIconFile</key><string>databend.icns</string>
<key>LSMinimumSystemVersion</key><string>11.0</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
cp LICENSE "$app/Contents/Resources/LICENSE"
cp assets/*LICENSE.txt "$app/Contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
printf '%s\n' "Built $app"
