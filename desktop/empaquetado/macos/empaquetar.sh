#!/bin/bash
# Crea dist/Luzly.app (binario universal) y un .dmg.
#
#   empaquetado/macos/empaquetar.sh
#
# FIRMA="Developer ID Application: …" firma para distribuir; sin ella se firma ad hoc, que
# basta en la propia máquina pero en otras exige autorizar la app a mano.
# PERFIL_NOTARIA=<perfil de notarytool> además la notariza.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
SALIDA=${CARGO_TARGET_DIR:-target}
export MACOSX_DEPLOYMENT_TARGET=11.0
BINARIOS=()
for ARQ in ${ARQUITECTURAS:-aarch64 x86_64}; do
	cargo build --release --locked --target "$ARQ-apple-darwin"
	BINARIOS+=("$SALIDA/$ARQ-apple-darwin/release/luzly")
done
rm -rf dist/macos && mkdir -p dist/macos
APP="dist/macos/Luzly.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create "${BINARIOS[@]}" -output "$APP/Contents/MacOS/luzly"
sed "s/@VERSION@/$VERSION/" empaquetado/macos/Info.plist > "$APP/Contents/Info.plist"
cp empaquetado/iconos/luzly.icns "$APP/Contents/Resources/"
if [ -n "${FIRMA:-}" ]; then
	codesign --force --options runtime --timestamp --sign "$FIRMA" "$APP"
else
	codesign --force --sign - "$APP"
fi
DMG="dist/luzly-$VERSION-macos.dmg"
CARPETA=$(mktemp -d) && cp -R "$APP" "$CARPETA/" && ln -s /Applications "$CARPETA/Aplicaciones"
hdiutil create -quiet -ov -volname "Luzly" -srcfolder "$CARPETA" -format UDZO "$DMG"
if [ -n "${PERFIL_NOTARIA:-}" ]; then
	xcrun notarytool submit "$DMG" --keychain-profile "$PERFIL_NOTARIA" --wait
	xcrun stapler staple "$DMG"
fi
ls -lh "$DMG"
