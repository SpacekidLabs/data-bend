#!/bin/sh
# Builds DATABEND.app as a universal binary (Apple Silicon + Intel) and packages it as
# dist/DATABEND-<version>-universal.dmg. Ad-hoc signed, not notarized.
#
# Needs both Rust targets:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -eu
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
min_macos=11.0
export MACOSX_DEPLOYMENT_TARGET="$min_macos"

for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --target "$target"
done

app='dist/DATABEND.app'
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" target/databend.iconset
lipo -create \
  target/aarch64-apple-darwin/release/databend \
  target/x86_64-apple-darwin/release/databend \
  -output "$app/Contents/MacOS/databend"

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icon.png --out "target/databend.iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/icon.png --out "target/databend.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns target/databend.iconset -o "$app/Contents/Resources/databend.icns"

# Same bundle ID as the Electron app (v1.x), so 2.0 replaces it in Applications.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>databend</string>
<key>CFBundleIdentifier</key><string>com.databend.app</string>
<key>CFBundleName</key><string>DATABEND</string>
<key>CFBundleDisplayName</key><string>DATABEND</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleIconFile</key><string>databend.icns</string>
<key>LSMinimumSystemVersion</key><string>$min_macos</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
cp LICENSE "$app/Contents/Resources/LICENSE"
cp assets/*LICENSE.txt "$app/Contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"

# DMG: the app plus a link to /Applications to drag it onto.
dmg="dist/DATABEND-$version-universal.dmg"
stage=target/dmg
rm -rf "$stage" "$dmg"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "DATABEND $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
rm -rf "$stage"

printf '%s\n' "Built $app ($(lipo -archs "$app/Contents/MacOS/databend"))" "Built $dmg"
