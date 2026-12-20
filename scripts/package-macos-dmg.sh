#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_BUNDLE=""
OUT_DIR=""
OUT_DMG=""
VOLUME_NAME="Altumflow"
SKIP_BUILD=0

usage() {
  cat <<'EOF'
Usage: scripts/package-macos-dmg.sh [options]

Packages Altumflow.app into a styled macOS .dmg installer with a drag-to-
Applications guide background, Applications symlink, and setup instructions.

Options:
  --app <path>          Path to an existing Altumflow.app bundle (implies --skip-build)
  --out-dir <dir>       Output directory for Altumflow-<version>-<arch>.dmg (default: target/macos)
  --out <path>          Exact output .dmg file path (overrides --out-dir)
  --volume-name <name>  Mounted volume name (default: Altumflow)
  --skip-build          Skip scripts/package-macos-app.sh and reuse target/macos/Altumflow.app
  -h, --help            Show this help message
EOF
}

require_value() {
  if [[ $# -lt 2 || -z "$2" ]]; then
    echo "Missing value for option: $1" >&2
    exit 1
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --app)
      require_value "$@"
      APP_BUNDLE="$2"
      SKIP_BUILD=1
      shift 2
      ;;
    --out-dir)
      require_value "$@"
      OUT_DIR="$2"
      shift 2
      ;;
    --out)
      require_value "$@"
      OUT_DMG="$2"
      shift 2
      ;;
    --volume-name)
      require_value "$@"
      VOLUME_NAME="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

VERSION="$(awk -F '"' '/^version = / { print $2; exit }' "$ROOT_DIR/Cargo.toml")"
HOST_ARCH="$(uname -m)"
case "$HOST_ARCH" in
  arm64|aarch64) ARCH="aarch64" ;;
  x86_64) ARCH="x86_64" ;;
  *) ARCH="$HOST_ARCH" ;;
esac

if [[ -z "$APP_BUNDLE" ]]; then
  APP_BUNDLE="$ROOT_DIR/target/macos/Altumflow.app"
fi

if [[ -z "$OUT_DMG" ]]; then
  OUT_DIR="${OUT_DIR:-$ROOT_DIR/target/macos}"
  OUT_DMG="$OUT_DIR/Altumflow-${VERSION}-${ARCH}.dmg"
else
  OUT_DIR="$(dirname "$OUT_DMG")"
fi

BG_SVG="$ROOT_DIR/assets/macos/dmg-background.svg"
README_DMG="$ROOT_DIR/assets/macos/README-dmg.txt"
DSSTORE_SCRIPT="$ROOT_DIR/scripts/dmg-dsstore.py"

for required in "$BG_SVG" "$README_DMG" "$DSSTORE_SCRIPT"; do
  if [[ ! -f "$required" ]]; then
    echo "Missing required packaging asset: $required" >&2
    exit 1
  fi
done

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  "$ROOT_DIR/scripts/package-macos-app.sh"
fi

if [[ ! -d "$APP_BUNDLE" ]]; then
  echo "Missing app bundle: $APP_BUNDLE" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/altumflow-dmg-XXXXXX")"
MOUNT_ROOT="$WORK_DIR/mnt"
MOUNT_POINT=""
DEVICE=""

cleanup() {
  if [[ -n "$DEVICE" ]]; then
    hdiutil detach "$DEVICE" >/dev/null 2>&1 || hdiutil detach -force "$DEVICE" >/dev/null 2>&1 || true
  elif [[ -n "$MOUNT_POINT" && -d "$MOUNT_POINT" ]]; then
    hdiutil detach "$MOUNT_POINT" >/dev/null 2>&1 || hdiutil detach -force "$MOUNT_POINT" >/dev/null 2>&1 || true
  fi
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

BG_1X="$WORK_DIR/background-1x.png"
BG_2X="$WORK_DIR/background-2x.png"
BG_TIFF="$WORK_DIR/background.tiff"

render_background() {
  if command -v rsvg-convert >/dev/null 2>&1; then
    rsvg-convert -w 660 -h 472 "$BG_SVG" -o "$BG_1X"
    rsvg-convert -w 1320 -h 944 "$BG_SVG" -o "$BG_2X"
  elif command -v qlmanage >/dev/null 2>&1 && command -v swift >/dev/null 2>&1; then
    qlmanage -t -s 1320 -o "$WORK_DIR" "$BG_SVG" >/dev/null 2>&1
    local raw_png="$WORK_DIR/$(basename "$BG_SVG").png"
    local swift_cache="$WORK_DIR/swift-cache"
    mkdir -p "$swift_cache"
    swift -module-cache-path "$swift_cache" -e '
import CoreGraphics
import Foundation
import ImageIO

let src = URL(fileURLWithPath: CommandLine.arguments[1])
let dst = URL(fileURLWithPath: CommandLine.arguments[2])
guard let source = CGImageSourceCreateWithURL(src as CFURL, nil),
      let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
      let cropped = image.cropping(to: CGRect(x: 0, y: 0, width: 1320, height: 944)),
      let destination = CGImageDestinationCreateWithURL(dst as CFURL, "public.png" as CFString, 1, nil)
else {
    fputs("Failed to crop rendered DMG background\n", stderr)
    exit(1)
}
CGImageDestinationAddImage(destination, cropped, nil)
if !CGImageDestinationFinalize(destination) {
    fputs("Failed to write cropped DMG background\n", stderr)
    exit(1)
}
' "$raw_png" "$BG_2X"
    sips -z 472 660 "$BG_2X" --out "$BG_1X" >/dev/null
  else
    echo "No supported SVG renderer found (need rsvg-convert or qlmanage + swift)." >&2
    exit 1
  fi

  tiffutil -cathidpicheck "$BG_1X" "$BG_2X" -out "$BG_TIFF" >/dev/null
}

echo "Rendering DMG installer background..."
render_background

APP_SIZE_MB="$(du -sm "$APP_BUNDLE" | awk '{ print $1 }')"
IMAGE_SIZE_MB="$((APP_SIZE_MB + 40))"
RW_DMG="$WORK_DIR/rw.dmg"

echo "Creating writable HFS+ image (${IMAGE_SIZE_MB} MB)..."
hdiutil create \
  -size "${IMAGE_SIZE_MB}m" \
  -fs HFS+ \
  -fsargs "-c c=64,a=16,e=16" \
  -volname "$VOLUME_NAME" \
  -type UDIF \
  -ov \
  "$RW_DMG" >/dev/null

mkdir -p "$MOUNT_ROOT"
ATTACH_PLIST="$WORK_DIR/attach.plist"
hdiutil attach \
  -readwrite \
  -noverify \
  -noautoopen \
  -nobrowse \
  -mountroot "$MOUNT_ROOT" \
  -plist \
  "$RW_DMG" >"$ATTACH_PLIST"

read -r DEVICE MOUNT_POINT < <(
  python3 - "$ATTACH_PLIST" <<'PY'
import plistlib, sys
data = plistlib.loads(open(sys.argv[1], "rb").read())
for entity in data.get("system-entities", []):
    mp = entity.get("mount-point")
    if mp:
        print(entity["dev-entry"], mp)
        break
else:
    raise SystemExit("Failed to locate mounted DMG volume")
PY
)

echo "Populating $MOUNT_POINT..."
ditto "$APP_BUNDLE" "$MOUNT_POINT/Altumflow.app"
ln -s /Applications "$MOUNT_POINT/Applications"
cp "$README_DMG" "$MOUNT_POINT/How to Open Altumflow.txt"
mkdir -p "$MOUNT_POINT/.background"
cp "$BG_TIFF" "$MOUNT_POINT/.background/background.tiff"

APP_ICNS="$MOUNT_POINT/Altumflow.app/Contents/Resources/Altumflow.icns"
if [[ -f "$APP_ICNS" ]]; then
  cp "$APP_ICNS" "$MOUNT_POINT/.VolumeIcon.icns"
  if command -v SetFile >/dev/null 2>&1; then
    SetFile -c icnC "$MOUNT_POINT/.VolumeIcon.icns"
    SetFile -a V "$MOUNT_POINT/.VolumeIcon.icns"
    SetFile -a C "$MOUNT_POINT"
  fi
fi

if command -v SetFile >/dev/null 2>&1; then
  SetFile -a V "$MOUNT_POINT/.background"
fi

echo "Writing Finder layout (.DS_Store)..."
python3 "$DSSTORE_SCRIPT" \
  --volume "$MOUNT_POINT" \
  --volume-name "$VOLUME_NAME" \
  --background "$MOUNT_POINT/.background/background.tiff"

sync
hdiutil detach "$DEVICE" >/dev/null
DEVICE=""
MOUNT_POINT=""

echo "Compressing $OUT_DMG..."
rm -f "$OUT_DMG"
hdiutil convert "$RW_DMG" -format UDZO -imagekey zlib-level=9 -ov -o "$OUT_DMG" >/dev/null
hdiutil verify "$OUT_DMG" >/dev/null

echo "Packaged: $OUT_DMG"
