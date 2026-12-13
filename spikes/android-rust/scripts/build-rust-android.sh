#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SPIKE_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
RUST_DIR="${SPIKE_ROOT}/financial-core"
OUT_JNILIBS="${SPIKE_ROOT}/native-module/android/src/main/jniLibs"

if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -n "${ANDROID_NDK_ROOT:-}" ]; then
  export ANDROID_NDK_HOME="${ANDROID_NDK_ROOT}"
fi
if [ -n "${ANDROID_NDK_HOME:-}" ] && [ -z "${ANDROID_NDK_ROOT:-}" ]; then
  export ANDROID_NDK_ROOT="${ANDROID_NDK_HOME}"
fi

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  echo "ERROR: ANDROID_NDK_HOME is not set" >&2
  exit 1
fi

echo "Building financial-core for Android (arm64-v8a, x86_64) using NDK=${ANDROID_NDK_HOME}"
mkdir -p "${OUT_JNILIBS}"

cd "${RUST_DIR}"
cargo ndk \
  -t arm64-v8a \
  -t x86_64 \
  --platform 24 \
  -o "${OUT_JNILIBS}" \
  build --release --lib

for abi in arm64-v8a x86_64; do
  if [ ! -f "${OUT_JNILIBS}/${abi}/libfinancial_core.so" ]; then
    echo "ERROR: Missing expected ${OUT_JNILIBS}/${abi}/libfinancial_core.so" >&2
    exit 1
  fi
done

echo "Built shared libraries:"
ls -lh "${OUT_JNILIBS}/arm64-v8a/libfinancial_core.so" "${OUT_JNILIBS}/x86_64/libfinancial_core.so"

# Verify 16 KB ELF LOAD segment alignment if readelf/llvm-readelf is available
READELF_BIN="$(command -v llvm-readelf || command -v readelf || true)"
if [ -n "${READELF_BIN}" ]; then
  for abi in arm64-v8a x86_64; do
    so="${OUT_JNILIBS}/${abi}/libfinancial_core.so"
    echo "Checking ELF LOAD alignment for ${abi} (${so}):"
    "${READELF_BIN}" -lW "${so}" | grep -E "LOAD|Align" || true
  done
fi
