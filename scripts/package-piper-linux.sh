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
request() {
    curl -q -fsS --proto '=https' --connect-timeout 20 --retry 3 "$@"
}

# GitHub redirects /latest to its latest stable release, or to the releases
# index if the project has never published one.
latest() {
    local repo=$1 url tag
    url=$(request -I -o /dev/null -w '%{redirect_url}' "https://github.com/$repo/releases/latest")
    if [[ $url == "https://github.com/$repo/releases" && $repo == tsukumijima/open_jtalk ]]; then
        return
    fi
    tag=${url#"https://github.com/$repo/releases/tag/"}
    if [[ $tag == "$url" || ! $tag =~ ^[a-zA-Z0-9][a-zA-Z0-9._-]*$ ]]; then
        echo "Cannot resolve the latest release of $repo ($url)" >&2
        return 1
    fi
    echo "$tag"
}

fetch() {
    local name=$1 version=$2 url=$3 expected=${4:-}
    local file=$work/$name.tgz previous=$cache/$name-$version.sha256
    echo "Downloading $name $version"
    request -L "$url" -o "$file"
    local digest
    digest=$(sha256sum < "$file")
    digest=${digest%% *}
    # GitHub-generated source archives have no published asset digest.
    if [[ -f $previous && $(<"$previous") != "$digest" ]] ||
       [[ -n $expected && $expected != "$digest" ]]; then
        echo "SHA-256 mismatch for $name $version" >&2
        return 1
    fi
    mkdir "$work/$name"
    tar xzf "$file" --strip-components=1 -C "$work/$name"
    echo "$digest" > "$work/$name-$version.sha256"
    mv "$work/$name-$version.sha256" "$previous"
    echo "$name $version $digest" > "$work/$name.version"
}

piper_tag=$(latest OHF-Voice/piper1-gpl)
espeak_tag=$(latest espeak-ng/espeak-ng)
jtalk_tag=$(latest tsukumijima/open_jtalk)
ort_tag=$(latest microsoft/onnxruntime)
piper_version=${piper_tag#v}
ort_file=onnxruntime-linux-x64-${ort_tag#v}.tgz
ort_url=https://github.com/microsoft/onnxruntime/releases
ort_digest=$(request -L "$ort_url/expanded_assets/$ort_tag" |
    awk -v file="$ort_file" 'index($0, "digest for " file "\"") {split($0, fields, "value=\"sha256:"); print substr(fields[2],1,64)}')
if [[ ! $ort_digest =~ ^[0-9a-f]{64}$ ]]; then
    echo "Missing release checksum for $ort_file" >&2
    exit 1
fi

fetch piper "$piper_tag" "https://codeload.github.com/OHF-Voice/piper1-gpl/tar.gz/refs/tags/$piper_tag"
src=$work/piper/libpiper
if [[ -n $jtalk_tag ]]; then
    jtalk_ref=refs/tags/$jtalk_tag
else
    jtalk_tag=$(awk '/GIT_REPOSITORY .*tsukumijima\/open_jtalk.git/ {found=1}
        found && /GIT_TAG/ {print $2; exit}' "$src/CMakeLists.txt")
    [[ $jtalk_tag =~ ^[0-9a-f]{40}$ ]] || { echo "Missing OpenJTalk revision in Piper" >&2; exit 1; }
    jtalk_ref=$jtalk_tag
fi
fetch espeak "$espeak_tag" "https://codeload.github.com/espeak-ng/espeak-ng/tar.gz/refs/tags/$espeak_tag"
fetch jtalk "$jtalk_tag" "https://codeload.github.com/tsukumijima/open_jtalk/tar.gz/$jtalk_ref"
fetch ort "$ort_tag" "$ort_url/download/$ort_tag/$ort_file" "$ort_digest"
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
    sed -i '/^ESPEAK_API .*espeak_TextToPhonemes(/a\
#ifdef __cplusplus\
extern "C"\
#endif\
ESPEAK_API const char *espeak_TextToPhonemesWithTerminator(const void **, int, int, int *);' "$header"
    sed -i '/^ESPEAK_API .*espeak_TextToPhonemes(/,/^}/ {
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
    --target-dir "$root/target/piper-worker" -- -L "native=$runtime/lib" -C 'link-arg=-Wl,-rpath,$ORIGIN/lib'
cp target/piper-worker/release/piper-worker "$runtime/"
LD_BIND_NOW=1 "$runtime/piper-worker" --check
archive=runtime.zip
(
    cd "$runtime"
    find . -type f -exec touch -d "@$SOURCE_DATE_EPOCH" {} +
    find . -type f | LC_ALL=C sort | TZ=UTC zip -X -q "$work/$archive" -@
)
digest=$(sha256sum < "$work/$archive")
digest=${digest%% *}
size=$(stat -c %s "$work/$archive")
# Dependencies can change independently of Piper. Keep older releases addressable.
version=$piper_version-${digest:0:12}
file=altumflow-piper-$version-linux-x86_64.zip
cat > "$work/package.rs" <<EOF
// Generated by scripts/package-piper-linux.sh.
const ARCHIVE: &str = "$file";
const RELEASE: &str =
    "https://github.com/harryxu/altumflow/releases/download/piper-$version";
const SHA256: &str = "$digest";
const SIZE: u64 = $size;
EOF
mv "$work/$archive" "$root/target/$file"
mv "$work/package.rs" "$provider/package.rs"
echo "$digest  target/$file ($size bytes)"
