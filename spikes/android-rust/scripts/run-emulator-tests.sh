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

echo "=== Phase A: Full on-device acceptance suite + benchmarks (AUTO_RUN_TESTS=true) ==="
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
    echo "ERROR: Detected FATAL EXCEPTION in logcat during test suite!" >&2
    cat /tmp/lc.txt >&2
    adb shell dumpsys meminfo "${PKG}" > "${OUT_DIR}/meminfo.txt" || true
    "${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}" || true
    exit 1
  fi
  sleep 2
done

adb shell dumpsys meminfo "${PKG}" > "${OUT_DIR}/meminfo.txt" || true
adb exec-out screencap -p > "${OUT_DIR}/screen-tests.png" || true

if [ -z "${RESULT_LINE}" ]; then
  echo "ERROR: Timed out waiting for PHASE0_RESULT in logcat" >&2
  "${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}" || true
  tail -n 150 "${OUT_DIR}/logcat-full.txt" >&2 || true
  exit 1
fi

echo "Captured: ${RESULT_LINE}"
echo "${RESULT_LINE}" > "${OUT_DIR}/phase0-result.txt"

BENCH_LINE=""
if adb logcat -d -s FinCore:V > /tmp/lc_bench.txt && grep -q 'PHASE0_BENCHMARK_RESULT ' /tmp/lc_bench.txt; then
  BENCH_LINE="$(grep -m1 'PHASE0_BENCHMARK_RESULT ' /tmp/lc_bench.txt)"
fi
if [ -z "${BENCH_LINE}" ]; then
  echo "ERROR: Missing PHASE0_BENCHMARK_RESULT in logcat" >&2
  exit 1
fi
python3 - "${BENCH_LINE}" "${OUT_DIR}/benchmarks.json" <<'PY'
import json, sys
line, out_path = sys.argv[1], sys.argv[2]
idx = line.find("PHASE0_BENCHMARK_RESULT ")
payload = json.loads(line[idx + len("PHASE0_BENCHMARK_RESULT "):])
with open(out_path, "w") as f:
    json.dump(payload, f, indent=2)
print("Saved benchmarks.json:", json.dumps(payload, indent=2))
PY

python3 - "${RESULT_LINE}" <<'PY'
import json, sys
line = sys.argv[1]
idx = line.find("PHASE0_RESULT ")
payload = json.loads(line[idx + len("PHASE0_RESULT "):])
print(json.dumps(payload, indent=2))
if payload.get("failed", 1) != 0:
    sys.exit(f"On-device tests failed: {payload}")
if payload.get("passed", 0) < 12:
    sys.exit(f"Expected 12 passing tests, got: {payload}")
PY

echo "=== Phase B: Process-kill + relaunch persistence check (am force-stop) ==="
adb shell am force-stop "${PKG}"
sleep 2
adb logcat -c
adb shell am start -n "${PKG}/.MainActivity" --ez VERIFY_PERSISTENCE true

PERSIST_LINE=""
PERSIST_DEADLINE=$(( $(date +%s) + 120 ))
while [ "$(date +%s)" -lt "${PERSIST_DEADLINE}" ]; do
  if adb logcat -d -s FinCore:V ReactNativeJS:V AndroidRuntime:E > /tmp/lc_persist.txt && grep -q 'PHASE0_PERSISTENCE_RESULT ' /tmp/lc_persist.txt; then
    PERSIST_LINE="$(grep -m1 'PHASE0_PERSISTENCE_RESULT ' /tmp/lc_persist.txt)"
    break
  fi
  if grep -q 'FATAL EXCEPTION' /tmp/lc_persist.txt 2>/dev/null; then
    echo "ERROR: Detected FATAL EXCEPTION during persistence relaunch!" >&2
    cat /tmp/lc_persist.txt >&2
    "${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}" || true
    exit 1
  fi
  sleep 2
done

adb exec-out screencap -p > "${OUT_DIR}/screen-persistence.png" || true
"${SCRIPT_DIR}/collect-logs.sh" "${PKG}" "${OUT_DIR}"

if [ -z "${PERSIST_LINE}" ]; then
  echo "ERROR: Timed out waiting for PHASE0_PERSISTENCE_RESULT in logcat" >&2
  tail -n 120 "${OUT_DIR}/logcat-full.txt" >&2 || true
  exit 1
fi

echo "Captured persistence: ${PERSIST_LINE}"
echo "${PERSIST_LINE}" > "${OUT_DIR}/phase0-persistence.txt"

python3 - "${PERSIST_LINE}" <<'PY'
import json, sys
line = sys.argv[1]
idx = line.find("PHASE0_PERSISTENCE_RESULT ")
payload = json.loads(line[idx + len("PHASE0_PERSISTENCE_RESULT "):])
print(json.dumps(payload, indent=2))
if not payload.get("passed"):
    sys.exit(f"Persistence check failed: {payload}")
if payload.get("keyCreated") is not False:
    sys.exit(f"Keystore key should have been reloaded, not recreated: {payload}")
if payload.get("balancePaise") != "112345" or not payload.get("foundSentinel"):
    sys.exit(f"Persisted DB state mismatch: {payload}")
PY
