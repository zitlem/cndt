#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds CNDT.app with its Finder thumbnail extension, signs it for this Mac
# only, and installs it in /Applications (decision 0056). Needs the UI built
# (npm --prefix ui run build) and Xcode's command line tools.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
desktop=$(dirname "$here")
root=$(cd "$desktop/../.." && pwd)

(cd "$desktop" && "$root/ui/node_modules/.bin/tauri" build --bundles app --config '{"bundle":{"active":true}}')
app="$root/target/release/bundle/macos/CNDT.app"

appex="$app/Contents/PlugIns/CNDTThumbnail.appex"
rm -rf "$appex"
mkdir -p "$appex/Contents/MacOS"
cp "$here/Thumbnail-Info.plist" "$appex/Contents/Info.plist"
swiftc -O -parse-as-library -application-extension -module-name CNDTThumbnail \
    -Xlinker -e -Xlinker _NSExtensionMain \
    -o "$appex/Contents/MacOS/CNDTThumbnail" "$here/Thumbnail.swift"
codesign --force --sign - --entitlements "$here/Thumbnail.entitlements" "$appex"
codesign --force --sign - "$app"

rm -rf /Applications/CNDT.app
ditto "$app" /Applications/CNDT.app
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$lsregister" -u "$app" || true
"$lsregister" -f /Applications/CNDT.app
pluginkit -a /Applications/CNDT.app/Contents/PlugIns/CNDTThumbnail.appex
qlmanage -r cache >/dev/null 2>&1 || true
echo "Installed /Applications/CNDT.app"
