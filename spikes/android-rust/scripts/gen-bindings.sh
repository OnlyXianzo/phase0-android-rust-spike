#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SPIKE_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
RUST_DIR="${SPIKE_ROOT}/financial-core"
JNILIBS_DIR="${SPIKE_ROOT}/native-module/android/src/main/jniLibs"
OUT_JAVA_DIR="${SPIKE_ROOT}/native-module/android/src/main/java"

SO_PATH="${1:-${JNILIBS_DIR}/arm64-v8a/libfinancial_core.so}"
if [ ! -f "${SO_PATH}" ]; then
  SO_PATH="${JNILIBS_DIR}/x86_64/libfinancial_core.so"
fi
if [ ! -f "${SO_PATH}" ]; then
  echo "ERROR: Compiled libfinancial_core.so not found in ${JNILIBS_DIR}" >&2
  exit 1
fi

echo "Generating UniFFI Kotlin bindings from ${SO_PATH}"
mkdir -p "${OUT_JAVA_DIR}"
rm -rf "${OUT_JAVA_DIR}/uniffi"

cd "${RUST_DIR}"
cargo run --features cli --bin uniffi-bindgen -- generate \
  --language kotlin \
  --out-dir "${OUT_JAVA_DIR}" \
  "${SO_PATH}"

echo "Generated Kotlin bindings:"
find "${OUT_JAVA_DIR}/uniffi" -type f -print
