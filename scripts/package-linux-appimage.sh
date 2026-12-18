#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PROFILE="release"
OUT_DIR="$ROOT_DIR/target/linux"
SKIP_BUILD=0
APPDIR_ONLY=0
APPIMAGETOOL_ARG="${APPIMAGETOOL:-}"

usage() {
  cat <<'EOF'
Usage: scripts/package-linux-appimage.sh [options]

Builds Altumflow and packages it into a Linux AppImage using assets/Icon.svg
as the application icon source.

Options:
  --release              Build with the release profile (default)
  --debug                Build with the debug profile
  --out-dir <dir>        Output directory (default: target/linux)
  --skip-build           Skip cargo build and package the existing binary
  --appdir-only          Assemble Altumflow.AppDir without running appimagetool
  --appimagetool <path>  Path to appimagetool (or set APPIMAGETOOL)
  -h, --help             Show this help message

If appimagetool is not passed or in PATH, the script checks target/ for a
cached copy and otherwise downloads the latest continuous release from GitHub
into target/.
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
    --debug)
      PROFILE="debug"
      shift
      ;;
    --release)
      PROFILE="release"
      shift
      ;;
    --out-dir)
      require_value "$@"
      OUT_DIR="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --appdir-only)
      APPDIR_ONLY=1
      shift
      ;;
    --appimagetool)
      require_value "$@"
      APPIMAGETOOL_ARG="$2"
      shift 2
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

CARGO_BIN="${CARGO:-cargo}"
APP_ID="io.github.harryxu.Altumflow"
VERSION="$(awk -F '"' '/^version = / { print $2; exit }' "$ROOT_DIR/Cargo.toml")"
HOST_ARCH="$(uname -m)"
ARCH="${ARCH:-$HOST_ARCH}"
ICON_SRC="$ROOT_DIR/assets/Icon.svg"
OUTPUT_APPIMAGE="$OUT_DIR/Altumflow-${VERSION}-${ARCH}.AppImage"

if [[ -z "$VERSION" ]]; then
  echo "Failed to read version from $ROOT_DIR/Cargo.toml" >&2
  exit 1
fi

if [[ ! -f "$ICON_SRC" ]]; then
  echo "Missing app icon source: $ICON_SRC" >&2
  exit 1
fi

resolve_svg_renderer() {
  if command -v rsvg-convert >/dev/null 2>&1; then
    echo "rsvg-convert"
  elif command -v magick >/dev/null 2>&1; then
    echo "magick"
  elif command -v inkscape >/dev/null 2>&1; then
    echo "inkscape"
  else
    echo "No SVG renderer found (tried rsvg-convert, magick, inkscape)." >&2
    exit 1
  fi
}

render_svg_png() {
  local renderer="$1"
  local size="$2"
  local src="$3"
  local dest="$4"

  case "$renderer" in
    rsvg-convert)
      rsvg-convert -w "$size" -h "$size" "$src" -o "$dest"
      ;;
    magick)
      magick -background none -density 384 "$src" -resize "${size}x${size}" -gravity center -extent "${size}x${size}" "PNG32:$dest"
      ;;
    inkscape)
      inkscape "$src" --export-type=png --export-filename="$dest" -w "$size" -h "$size" >/dev/null 2>&1
      ;;
  esac
}

resolve_appimagetool() {
  if [[ -n "$APPIMAGETOOL_ARG" ]]; then
    if [[ -x "$APPIMAGETOOL_ARG" ]]; then
      printf '%s\n' "$APPIMAGETOOL_ARG"
      return 0
    fi
    if command -v "$APPIMAGETOOL_ARG" >/dev/null 2>&1; then
      command -v "$APPIMAGETOOL_ARG"
      return 0
    fi
    echo "Specified appimagetool is not executable or not found: $APPIMAGETOOL_ARG" >&2
    exit 1
  fi

  if command -v appimagetool >/dev/null 2>&1; then
    command -v appimagetool
    return 0
  fi

  local cached_arch="$ROOT_DIR/target/appimagetool-${HOST_ARCH}.AppImage"
  local cached_plain="$ROOT_DIR/target/appimagetool"
  if [[ -x "$cached_arch" ]]; then
    echo "Using cached appimagetool: $cached_arch" >&2
    printf '%s\n' "$cached_arch"
    return 0
  fi
  if [[ -x "$cached_plain" ]]; then
    echo "Using cached appimagetool: $cached_plain" >&2
    printf '%s\n' "$cached_plain"
    return 0
  fi

  local url="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${HOST_ARCH}.AppImage"
  mkdir -p "$ROOT_DIR/target"
  local tmp_file
  tmp_file="$(mktemp "$ROOT_DIR/target/appimagetool-${HOST_ARCH}.AppImage.XXXXXX")"

  echo "Downloading latest appimagetool from $url..." >&2
  if command -v curl >/dev/null 2>&1; then
    if ! curl -fL --retry 3 -o "$tmp_file" "$url"; then
      rm -f "$tmp_file"
      echo "Failed to download appimagetool from $url" >&2
      exit 1
    fi
  elif command -v wget >/dev/null 2>&1; then
    if ! wget -O "$tmp_file" "$url"; then
      rm -f "$tmp_file"
      echo "Failed to download appimagetool from $url" >&2
      exit 1
    fi
  else
    rm -f "$tmp_file"
    echo "Cannot download appimagetool: neither curl nor wget is installed." >&2
    exit 1
  fi

  chmod 755 "$tmp_file"
  mv "$tmp_file" "$cached_arch"
  echo "Downloaded appimagetool to $cached_arch" >&2
  printf '%s\n' "$cached_arch"
}

SVG_RENDERER="$(resolve_svg_renderer)"

APPIMAGETOOL_BIN=""
if [[ "$APPDIR_ONLY" -eq 0 ]]; then
  APPIMAGETOOL_BIN="$(resolve_appimagetool)"
fi

if [[ "$PROFILE" == "release" ]]; then
  BIN_PATH="$ROOT_DIR/target/release/altumflow"
else
  BIN_PATH="$ROOT_DIR/target/debug/altumflow"
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  echo "Building Altumflow ($PROFILE)..."
  if [[ "$PROFILE" == "release" ]]; then
    "$CARGO_BIN" build --release --locked --manifest-path "$ROOT_DIR/Cargo.toml"
  else
    "$CARGO_BIN" build --manifest-path "$ROOT_DIR/Cargo.toml"
  fi
fi

if [[ ! -x "$BIN_PATH" ]]; then
  echo "Missing executable binary: $BIN_PATH" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"

if [[ "$APPDIR_ONLY" -eq 1 ]]; then
  APP_DIR="$OUT_DIR/Altumflow.AppDir"
  rm -rf "$APP_DIR"
else
  WORK_DIR="$(mktemp -d "$OUT_DIR/package-work-XXXXXX")"
  trap 'rm -rf "$WORK_DIR"' EXIT
  APP_DIR="$WORK_DIR/Altumflow.AppDir"
fi

echo "Assembling AppDir in $APP_DIR..."
mkdir -p \
  "$APP_DIR/usr/bin" \
  "$APP_DIR/usr/share/applications" \
  "$APP_DIR/usr/share/licenses/altumflow" \
  "$APP_DIR/usr/share/icons/hicolor/scalable/apps"

cp "$ROOT_DIR"/{LICENSE,NOTICE,assets/themes/LICENSE-APACHE} "$APP_DIR/usr/share/licenses/altumflow/"
cp "$BIN_PATH" "$APP_DIR/usr/bin/altumflow"
chmod 755 "$APP_DIR/usr/bin/altumflow"

cat >"$APP_DIR/AppRun" <<'EOF'
#!/usr/bin/env sh
set -eu
HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "$HERE/usr/bin/altumflow" "$@"
EOF
chmod 755 "$APP_DIR/AppRun"

echo "Rendering $ICON_SRC with $SVG_RENDERER..."
for size in 16 32 48 64 128 256 512; do
  icon_dir="$APP_DIR/usr/share/icons/hicolor/${size}x${size}/apps"
  mkdir -p "$icon_dir"
  render_svg_png "$SVG_RENDERER" "$size" "$ICON_SRC" "$icon_dir/${APP_ID}.png"
done

cp "$ICON_SRC" "$APP_DIR/usr/share/icons/hicolor/scalable/apps/${APP_ID}.svg"
cp "$APP_DIR/usr/share/icons/hicolor/256x256/apps/${APP_ID}.png" "$APP_DIR/${APP_ID}.png"
ln -s "${APP_ID}.png" "$APP_DIR/.DirIcon"

cat >"$APP_DIR/${APP_ID}.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Altumflow
Comment=Native Wayland translation popup
Exec=altumflow
Icon=${APP_ID}
Terminal=false
Categories=Utility;
StartupWMClass=${APP_ID}
EOF
cp "$APP_DIR/${APP_ID}.desktop" "$APP_DIR/usr/share/applications/${APP_ID}.desktop"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$APP_DIR/${APP_ID}.desktop"
fi

if [[ "$APPDIR_ONLY" -eq 1 ]]; then
  echo "Prepared AppDir: $APP_DIR"
  exit 0
fi

echo "Building AppImage $OUTPUT_APPIMAGE..."
rm -f "$OUTPUT_APPIMAGE"
ARCH="$ARCH" APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-1}" \
  "$APPIMAGETOOL_BIN" "$APP_DIR" "$OUTPUT_APPIMAGE"
chmod 755 "$OUTPUT_APPIMAGE"

echo "Packaged: $OUTPUT_APPIMAGE"
