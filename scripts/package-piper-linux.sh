#!/usr/bin/env bash
set -euo pipefail
case "$(uname -sm)" in
    "Linux x86_64") platform=linux-x86_64; ort_platform=linux-x64 ;;
    "Linux aarch64") platform=linux-aarch64; ort_platform=linux-aarch64 ;;
    *) echo "Requires Linux x86_64 or aarch64" >&2; exit 1 ;;
esac
ort_lib=libonnxruntime.so
library_rpath='$ORIGIN'
worker_rpath='$ORIGIN/lib'
checksum=(sha256sum)
source "$(dirname "$0")/package-piper.sh"
