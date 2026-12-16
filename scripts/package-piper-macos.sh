#!/usr/bin/env bash
set -euo pipefail
[[ $(uname -sm) == 'Darwin arm64' ]] || { echo "Requires macOS arm64" >&2; exit 1; }
platform=macos-arm64
ort_platform=osx-arm64
metadata=package_macos.rs
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-14.0}
ort_lib=libonnxruntime.dylib
library_rpath=@loader_path
worker_rpath=@executable_path/lib
checksum=(shasum -a 256)
source "$(dirname "$0")/package-piper.sh"
