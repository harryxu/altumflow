#!/usr/bin/env bash
set -euo pipefail
[[ $(uname -sm) == 'Linux x86_64' ]] || exit 1
platform=linux-x86_64
ort_platform=linux-x64
metadata=package.rs
ort_lib=libonnxruntime.so
library_rpath='$ORIGIN'
worker_rpath='$ORIGIN/lib'
checksum=(sha256sum)
source "$(dirname "$0")/package-piper.sh"
