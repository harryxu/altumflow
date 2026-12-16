#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -sm) == 'Linux x86_64' ]] || exit 1
root=$PWD
cache=$root/target/piper-tmp
mkdir -p "$cache"
work=$(mktemp -d "$cache/build-XXXXXXXX")
trap 'rm -rf "$work"' EXIT
runtime=$work/runtime
mkdir -p "$runtime"/{lib,licenses}
fetch() {
    local file=$cache/$1.tgz
    if ! test -f "$file" || ! echo "$2  $file" | sha256sum --check --status; then
        curl -q -fL --retry 3 "$3" -o "$file.part"
        echo "$2  $file.part" | sha256sum --check
        mv "$file.part" "$file"
    fi
    mkdir "$work/$1"
    tar xzf "$file" --strip-components=1 -C "$work/$1"
}

fetch piper c79ebd6e00cbe68bb7e9df5154bc800b18445751ddc5af1719094aea064eb15c \
    https://codeload.github.com/OHF-Voice/piper1-gpl/tar.gz/refs/tags/v1.9.2
fetch espeak 1f201cabc73e569a7cb434d40d3b30980f923010f8ecd4d1c4ae94691ac2888a \
    https://codeload.github.com/espeak-ng/espeak-ng/tar.gz/212928b394a96e8fd2096616bfd54e17845c48f6
fetch jtalk aede59240df519019d344b0501d50230b566bdb97f795ee4f51b8a0930ed3754 \
    https://codeload.github.com/tsukumijima/open_jtalk/tar.gz/4a1ef70897689d2ee6b8f9be35454a3a4b15b289
fetch ort 8344d55f93d5bc5021ce342db50f62079daf39aaafb5d311a451846228be49b3 \
    https://github.com/microsoft/onnxruntime/releases/download/v1.22.0/onnxruntime-linux-x64-1.22.0.tgz

# Feed the verified sources into upstream's ExternalProject builds.
src=$work/piper/libpiper
build=$work/build
mkdir -p "$build"/{espeak_ng,open_jtalk}/src
mv "$work/espeak" "$build/espeak_ng/src/espeak_ng_external"
mv "$work/jtalk" "$build/open_jtalk/src/openjtalk_external"
# eSpeak fetches Sonic even when upstream sets USE_LIBSONIC=OFF.
sed -i '/^if (SONIC_LIB AND SONIC_INC)/,/^endif()/d' "$build/espeak_ng/src/espeak_ng_external/cmake/deps.cmake"
sed -i '/GIT_REPOSITORY/d; /GIT_TAG/d' "$src/CMakeLists.txt"
# Keep temporary build paths out of the libraries. The worker passes the data path.
sed -i '/PATH_ESPEAK_DATA/s|${CMAKE_INSTALL_PREFIX}|/usr|' \
    "$build/espeak_ng/src/espeak_ng_external/src/libespeak-ng/CMakeLists.txt"
export CFLAGS="-ffile-prefix-map=$work=."
export CXXFLAGS="$CFLAGS"
export SOURCE_DATE_EPOCH=1700000000
cmake -S "$src" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_DISABLE_FIND_PACKAGE_onnxruntime=ON -DONNXRUNTIME_DIR="$work/ort" \
    -DONNXRUNTIME_LIB="$work/ort/lib/libonnxruntime.so" \
    -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON -DCMAKE_INSTALL_RPATH='$ORIGIN'
cmake --build "$build" --target piper
cp "$build/libpiper.so" "$work/ort/lib/libonnxruntime.so.1" "$work/ort/lib/libonnxruntime_providers_shared.so" "$runtime/lib/"
cp -r "$build/espeak_ng-install/share/espeak-ng-data" "$runtime/"
cp "$work/piper/COPYING" "$runtime/licenses/Piper"
cp "$work/ort"/{LICENSE,ThirdPartyNotices.txt} "$runtime/licenses/"
cp "$build/espeak_ng/src/espeak_ng_external"/COPYING* "$runtime/licenses/"
cp "$build/open_jtalk/src/openjtalk_external/src/COPYING" "$runtime/licenses/OpenJTalk"
cp "$build/open_jtalk/src/openjtalk_external/src/mecab/COPYING" "$runtime/licenses/MeCab"

provider=src/speech/providers/piper
cargo rustc --locked --release --manifest-path "$provider/worker/Cargo.toml" \
    --target-dir "$root/target/piper-worker" -- -L "native=$runtime/lib" -C 'link-arg=-Wl,-rpath,$ORIGIN/lib'
cp target/piper-worker/release/piper-worker "$runtime/"
"$runtime/piper-worker" --check
archive=altumflow-piper-1.9.2-linux-x86_64.zip
(
    cd "$runtime"
    find . -type f -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
    find . -type f | LC_ALL=C sort | TZ=UTC zip -X -q "$work/$archive" -@
)
mv "$work/$archive" "$root/target/$archive"
sha256sum "target/$archive"
stat -c '%s bytes' "target/$archive"
