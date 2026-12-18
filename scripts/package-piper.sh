#!/usr/bin/env bash
# Shared by the platform entry points, which set the library names and paths.
: "${platform:?Run package-piper-linux.sh or package-piper-macos.sh}"
cd "$(dirname "$0")/.."
root=$PWD
cache=$root/target/piper-tmp
mkdir -p "$cache"
work=$(mktemp -d "$cache/build-XXXXXXXX")
trap 'rm -rf "$work"' EXIT
runtime=$work/runtime
mkdir -p "$runtime"/{lib,licenses}
piper_version=$(python3 scripts/piper-dependencies.py prepare "$ort_platform" "$work")
src=$work/piper/libpiper
cat "$work"/*.version > "$runtime/versions.txt"

# Feed the verified sources into upstream's ExternalProject builds.
build=$work/build
mkdir -p "$build"/{espeak_ng,open_jtalk}/src
mv "$work/espeak" "$build/espeak_ng/src/espeak_ng_external"
mv "$work/jtalk" "$build/open_jtalk/src/openjtalk_external"
# eSpeak 1.52 exposes clause terminators internally but lacks Piper's public entry point.
espeak=$build/espeak_ng/src/espeak_ng_external
header=$espeak/src/include/espeak-ng/speak_lib.h
speech=$espeak/src/libespeak-ng/speech.c
if ! grep -q espeak_TextToPhonemesWithTerminator "$header"; then
    grep -q TranslateClauseWithTerminator "$espeak/src/libespeak-ng/translate.h"
    sed -i.bak '/^ESPEAK_API .*espeak_TextToPhonemes(/a\
#ifdef __cplusplus\
extern "C"\
#endif\
ESPEAK_API const char *espeak_TextToPhonemesWithTerminator(const void **, int, int, int *);' "$header"
    sed -i.bak '/^ESPEAK_API .*espeak_TextToPhonemes(/,/^}/ {
        s/espeak_TextToPhonemes(\(.*\))/espeak_TextToPhonemesWithTerminator(\1, int *terminator)/
        s/TranslateClause(translator, NULL, NULL)/TranslateClauseWithTerminator(translator, NULL, NULL, terminator)/
    }' "$speech"
    cat >> "$speech" <<'EOF'

ESPEAK_API const char *espeak_TextToPhonemes(const void **text, int mode, int phonemes) {
    return espeak_TextToPhonemesWithTerminator(text, mode, phonemes, NULL);
}
EOF
fi
# eSpeak fetches Sonic even when upstream sets USE_LIBSONIC=OFF.
sed -i.bak '/^if (SONIC_LIB AND SONIC_INC)/,/^endif()/d' "$build/espeak_ng/src/espeak_ng_external/cmake/deps.cmake"
sed -i.bak '/GIT_REPOSITORY/d; /GIT_TAG/d' "$src/CMakeLists.txt"
# Keep temporary build paths out of the libraries. The worker passes the data path.
sed -i.bak '/PATH_ESPEAK_DATA/s|${CMAKE_INSTALL_PREFIX}|/usr|' \
    "$build/espeak_ng/src/espeak_ng_external/src/libespeak-ng/CMakeLists.txt"
export CFLAGS="-ffile-prefix-map=$work=."
export CXXFLAGS="$CFLAGS"
export SOURCE_DATE_EPOCH=1700000000
cmake -S "$src" -B "$build" -G Ninja -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_DISABLE_FIND_PACKAGE_onnxruntime=ON -DONNXRUNTIME_DIR="$work/ort" \
    -DONNXRUNTIME_LIB="$work/ort/lib/$ort_lib" \
    -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON -DCMAKE_INSTALL_RPATH="$library_rpath"
cmake --build "$build" --target piper
if [[ $platform == macos-aarch64 ]]; then
    cp "$build/libpiper.dylib" "$work/ort/lib/libonnxruntime.1.dylib" "$runtime/lib/"
else
    cp "$build/libpiper.so" "$work/ort/lib/libonnxruntime.so.1" "$work/ort/lib/libonnxruntime_providers_shared.so" "$runtime/lib/"
fi
cp -r "$build/espeak_ng-install/share/espeak-ng-data" "$runtime/"
cp "$root"/{LICENSE,NOTICE} "$runtime/"
cp "$work/piper/COPYING" "$runtime/licenses/Piper"
cp "$work/ort"/{LICENSE,ThirdPartyNotices.txt} "$runtime/licenses/"
cp "$build/espeak_ng/src/espeak_ng_external"/COPYING* "$runtime/licenses/"
cp "$build/open_jtalk/src/openjtalk_external/src/COPYING" "$runtime/licenses/OpenJTalk"
cp "$build/open_jtalk/src/openjtalk_external/src/mecab/COPYING" "$runtime/licenses/MeCab"

provider=src/speech/providers/piper
# Rust passes these structures across the C ABI. Reject incompatible headers.
cc -std=c11 -fsyntax-only -I"$src/include" -x c - <<'EOF'
#include <stdbool.h>
#include <stddef.h>
#include <piper.h>
_Static_assert(sizeof(piper_audio_chunk) == 72, "Update the Rust Chunk layout");
_Static_assert(offsetof(piper_audio_chunk, samples) == 0, "samples");
_Static_assert(offsetof(piper_audio_chunk, num_samples) == 8, "num_samples");
_Static_assert(offsetof(piper_audio_chunk, sample_rate) == 16, "sample_rate");
_Static_assert(sizeof(piper_synthesize_options) == 16, "Update the Rust Options layout");
_Static_assert(offsetof(piper_synthesize_options, length_scale) == 4, "length_scale");
EOF
PIPER_VERSION="$piper_version" cargo rustc --locked --release --manifest-path "$provider/worker/Cargo.toml" \
    --target-dir "$root/target/piper-worker" -- -L "native=$runtime/lib" -C "link-arg=-Wl,-rpath,$worker_rpath"
cp target/piper-worker/release/piper-worker "$runtime/"
if [[ $platform == macos-aarch64 ]]; then
    for binary in "$runtime/piper-worker" "$runtime"/lib/*.dylib; do
        [[ $(lipo -archs "$binary") == arm64 ]] || exit 1
        codesign --verify "$binary"
    done
else
    # Reject a mismatched toolchain or library even if the host supports emulation.
    case "$platform" in
        linux-aarch64) machine=AArch64 ;;
        linux-x86_64) machine="Advanced Micro Devices X86-64" ;;
        *) exit 1 ;;
    esac
    for binary in "$runtime/piper-worker" "$runtime"/lib/*; do
        if ! LC_ALL=C readelf -h "$binary" | grep -E "Machine: +$machine$" >/dev/null; then
            echo "Unexpected architecture for $binary (expected $platform)" >&2
            exit 1
        fi
    done
    export LD_BIND_NOW=1
fi
"$runtime/piper-worker" --check
version=$(python3 scripts/piper-release.py validate)
protocol=$(cat "$provider/protocol-version")
[[ $("$runtime/piper-worker" --version) == "$version" ]]
[[ $("$runtime/piper-worker" --protocol-version) == "$protocol" ]]
echo "$version $protocol $platform" > "$runtime/worker-version"
archive=runtime.zip
(
    cd "$runtime"
    # SOURCE_DATE_EPOCH in the portable touch -t format.
    TZ=UTC find . -type f -exec touch -t 202311142213.20 {} +
    find . -type f | LC_ALL=C sort | TZ=UTC zip -X -q "$work/$archive" -@
)
digest=$("${checksum[@]}" < "$work/$archive")
digest=${digest%% *}
file=altumflow-piper-$version-$platform.zip
mv "$work/$archive" "$root/target/$file"
echo "$digest  target/$file"
