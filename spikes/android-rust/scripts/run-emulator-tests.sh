#!/usr/bin/env bash
set -euo pipefail

APK_PATH="${1:-apk-in/app-release.apk}"
PKG="com.phase0.financialspike"
OUT_DIR="emulator-out"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

mkdir -p "${OUT_DIR}"

echo "Waiting for emulator..."
adb wait-for-device

echo "Installing APK: ${APK_PATH}"
adb install -r -t -g "${APK_PATH}"

echo "Launching ${PKG}/.MainActivity with AUTO_RUN_TESTS=true"
adb logcat -c
adb shell am start -n "${PKG}/.MainActivity" --ez AUTO_RUN_TESTS true

RESULT_LINE=""
DEADLINE=$(( $(date +%s) + 600 ))
while [ "$(date +%s)" -lt "${DEADLINE}" ]; do
  if adb logcat -d -s FinCore:V ReactNativeJS:V AndroidRuntime:E > /tmp/lc.txt && grep -q 'PHASE0_RESULT ' /tmp/lc.txt; then
    RESULT_LINE="$(grep -m1 'PHASE0_RESULT ' /tmp/lc.txt)"
    break
  fi
  if grep -q 'FATAL EXCEPTION' /tmp/lc.txt 2>/dev/null; then
    echo "ERROR: Detected FATAL EXCEPTION in logcat!" >&2
    cat /tmp/lc.txt >&2
    adb shell dumpsys meminfo "${PKG}" > "${OUT_DIR}/meminfo.txt" || true
    "${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}" || true
    exit 1
  fi
  sleep 2
done

adb shell dumpsys meminfo "${PKG}" > "${OUT_DIR}/meminfo.txt" || true
adb exec-out screencap -p > "${OUT_DIR}/screen-initial.png" || true
"${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}"

if [ -z "${RESULT_LINE}" ]; then
  echo "ERROR: Timed out waiting for PHASE0_RESULT in logcat" >&2
  tail -n 150 "${OUT_DIR}/logcat-full.txt" >&2 || true
  exit 1
fi

echo "Captured: ${RESULT_LINE}"
echo "${RESULT_LINE}" > "${OUT_DIR}/phase0-result.txt"

python3 - "${RESULT_LINE}" <<'PY'
import json, sys
line = sys.argv[1]
idx = line.find("PHASE0_RESULT ")
payload = json.loads(line[idx + len("PHASE0_RESULT "):])
print(json.dumps(payload, indent=2))
if payload.get("failed", 1) != 0:
    sys.exit(f"On-device tests failed: {payload}")
if payload.get("passed", 0) < 1:
    sys.exit(f"No passing tests recorded: {payload}")
PY
