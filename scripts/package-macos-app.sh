#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE="release"
OUT_DIR="$ROOT_DIR/target/macos"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --debug)
      PROFILE="debug"
      shift
      ;;
    --release)
      PROFILE="release"
      shift
      ;;
    --out-dir)
      OUT_DIR="$2"
      shift 2
      ;;
    -h|--help)
      cat <<'EOF'
Usage: scripts/package-macos-app.sh [--release | --debug] [--out-dir <dir>]

Builds Altumflow and packages it into a locally signed macOS Altumflow.app bundle
using assets/Icon.svg as the application icon source.
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

CARGO_BIN="${CARGO:-cargo}"
VERSION="$(awk -F '"' '/^version = / { print $2; exit }' "$ROOT_DIR/Cargo.toml")"
ICON_SRC="$ROOT_DIR/assets/Icon.svg"
APP_BUNDLE="$OUT_DIR/Altumflow.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

if [[ ! -f "$ICON_SRC" ]]; then
  echo "Missing app icon source: $ICON_SRC" >&2
  exit 1
fi

echo "Building Altumflow ($PROFILE)..."
if [[ "$PROFILE" == "release" ]]; then
  "$CARGO_BIN" build --release --locked --manifest-path "$ROOT_DIR/Cargo.toml"
  BIN_PATH="$ROOT_DIR/target/release/altumflow"
else
  "$CARGO_BIN" build --manifest-path "$ROOT_DIR/Cargo.toml"
  BIN_PATH="$ROOT_DIR/target/debug/altumflow"
fi

mkdir -p "$OUT_DIR"
WORK_DIR="$(mktemp -d "$OUT_DIR/package-work-XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

BASE_PNG="$WORK_DIR/icon-1024.png"
ICONSET_DIR="$WORK_DIR/Altumflow.iconset"
mkdir -p "$ICONSET_DIR"

echo "Rendering $ICON_SRC to .icns..."
if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 1024 -h 1024 "$ICON_SRC" -o "$BASE_PNG"
elif command -v magick >/dev/null 2>&1; then
  magick -background none -density 384 "$ICON_SRC" -resize 1024x1024 -gravity center -extent 1024x1024 "PNG32:$BASE_PNG"
elif command -v qlmanage >/dev/null 2>&1; then
  qlmanage -t -s 1024 -o "$WORK_DIR" "$ICON_SRC" >/dev/null 2>&1
  mv "$WORK_DIR/$(basename "$ICON_SRC").png" "$BASE_PNG"
else
  echo "No SVG renderer found (tried rsvg-convert, magick, qlmanage)." >&2
  exit 1
fi

for size in 16 32 128 256 512; do
  sips -s format png -z "$size" "$size" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -s format png -z "$double" "$double" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" >/dev/null
done

rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"
cp "$ROOT_DIR"/{LICENSE,NOTICE,assets/themes/LICENSE-APACHE} "$RESOURCES_DIR/"
cp "$BIN_PATH" "$MACOS_DIR/altumflow"
chmod 755 "$MACOS_DIR/altumflow"
iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/Altumflow.icns"

cat >"$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Altumflow</string>
    <key>CFBundleExecutable</key>
    <string>altumflow</string>
    <key>CFBundleIconFile</key>
    <string>Altumflow</string>
    <key>CFBundleIdentifier</key>
    <string>io.github.harryxu.Altumflow</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Altumflow</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

echo "Signing $APP_BUNDLE (ad-hoc)..."
codesign --force --deep --sign - --identifier io.github.harryxu.Altumflow "$APP_BUNDLE"
codesign --verify --deep --strict "$APP_BUNDLE"

echo "Packaged: $APP_BUNDLE"
