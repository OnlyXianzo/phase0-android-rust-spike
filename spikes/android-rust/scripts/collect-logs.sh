#!/usr/bin/env bash
set -euo pipefail

PKG="${1:-com.phase0.financialspike}"
OUT_DIR="${2:-./collected-logs}"
mkdir -p "${OUT_DIR}"

echo "Capturing FinCore logcat for ${PKG}..."
adb logcat -d -s FinCore:V ReactNativeJS:V AndroidRuntime:E > "${OUT_DIR}/logcat-fincore.txt" || true
adb logcat -d > "${OUT_DIR}/logcat-full.txt" || true

echo "Attempting to pull app-private logs/phase0.log..."
if adb shell run-as "${PKG}" cat files/logs/phase0.log > "${OUT_DIR}/phase0.log" 2>/dev/null; then
  echo "Pulled phase0.log via run-as."
elif adb root 2>/dev/null && adb pull "/data/data/${PKG}/files/logs/phase0.log" "${OUT_DIR}/phase0.log" 2>/dev/null; then
  echo "Pulled phase0.log via adb root."
else
  echo "WARN: Could not pull phase0.log directly (non-debuggable release APK without adb root)." >&2
  rm -f "${OUT_DIR}/phase0.log"
fi

ls -lh "${OUT_DIR}"
