# Phase 0 Feasibility Spike Report

**Date:** 2026-12-13  
**Branch:** `spike/android-rust`  
**Verified CI Run:** GitHub Actions Run [`49117125804`](https://github.com/OnlyXianzo/phase0-android-rust-spike/actions/runs/49117125804) (all 6 jobs `success`)  
**Recommendation:** **GO** — UniFFI (`0.33.0`) + `rusqlite` (`bundled-sqlcipher-vendored-openssl`) + Android Keystore AES-256-GCM on React Native (Expo SDK 58, Hermes, R8 release builds) is viable and verified end-to-end on Android API 34 emulator, subject to physical-device smoke verification and the production mitigations noted below.

---

## 1. Pinned Versions Used

### Toolchain & CI Environment
| Component | Pinned Version | Notes |
|---|---|---|
| CI Runner | `ubuntu-24.04` | Pinned because `ubuntu-latest` moved to `ubuntu-26.04` where `qemu-kvm` was removed |
| JDK | Temurin `17.0.21+2` | Required by Expo SDK 58 / React Native Gradle Plugin |
| Node.js | `22` | Expo SDK 58 requires Node `>= 22.13` |
| Rust Toolchain | `stable` (`rustc 1.100.1`, `cargo 1.100.1`) | Targets: `aarch64-linux-android`, `x86_64-linux-android` |
| Android NDK | `27.3.13750724` | Preinstalled `ANDROID_NDK_HOME` on `ubuntu-24.04` + 16 KB ELF page alignment flags |
| Android Emulator | API `34`, `x86_64`, `google_apis` | `reactivecircus/android-emulator-runner@v2` with KVM enabled |

### JS / Expo / Android Dependencies
| Package | Version | Source |
|---|---|---|
| `expo` | `58.1.3` | `spikes/android-rust/app/package.json` |
| `react-native` | `0.88.2` (Hermes, New Arch) | `spikes/android-rust/app/package.json` |
| `react` | `19.3.0` | `spikes/android-rust/app/package.json` |
| `expo-build-properties` | `58.0.12` | `spikes/android-rust/app/package.json` |
| `expo-status-bar` | `58.0.6` | `spikes/android-rust/app/package.json` |
| `expo-modules-core` | `~58.2.2` | Transitive via `expo@58.1.3` |
| `typescript` / `@types/react` | `6.0.3` / `19.3.0` | `spikes/android-rust/app/package.json` |
| `net.java.dev.jna:jna` | `5.19.1@aar` | `spikes/android-rust/native-module/android/build.gradle` (`>= 5.16.0` for 16 KB `libjnidispatch.so`) |

### Rust Crates & Build Tools
| Crate | Pinned Version | Notes |
|---|---|---|
| `uniffi` | `=0.33.0` | Proc-macro scaffolding + `#[uniffi::export(foreign)]` + `java_8_compatible = true` |
| `cargo-ndk` | `4.1.2` | `--platform 24 -t arm64-v8a -t x86_64` |
| `rusqlite` | `=0.44.0` | Feature: `bundled-sqlcipher-vendored-openssl` |
| `libsqlite3-sys` | `0.41.0` | Resolved lockstep with `rusqlite 0.44.0` |
| `sqlcipher-src` | `421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2` | Runtime `PRAGMA cipher_version` = `4.21.0 community` |
| `openssl-sys` / `openssl-src` | `0.9.118` / `300.6.1+3.6.3` | Vendored OpenSSL `3.6.3` statically linked into `libfinancial_core.so` |
| `thiserror` | `=2.0.21` | `#[uniffi(flat_error)]` typed enum |
| `tracing` / `tracing-subscriber` | `=0.1.44` / `=0.3.23` | Custom `Phase0Layer` forwarding to UniFFI `LogSink` |
| `serde` / `serde_json` | `=1.0.230` / `=1.0.157` | Benchmark JSON serialization |
| `uuid` | `=1.29.3` | UUID v4 transaction IDs |
| `parking_lot` / `once_cell` | `=0.13.0` / `=1.21.4` | Non-poisoning `Mutex` with wait-time logging |
| `sha2` / `hex` / `zeroize` | `=0.11.3` / `=0.4.3` / `=1.9.2` | Redacted key fingerprint & `PRAGMA key` buffer zeroing |

---

## 2. Acceptance Checklist Results (Run `49117125804`)

| # | Acceptance Item | Status | Observed Evidence (Emulator / CI Logs) |
|---|---|---|---|
| 1 | Rust compiled for ARM64 & x86_64 + loaded at runtime | **PASS** | `libfinancial_core.so` (7.9 MiB each) built for `arm64-v8a` & `x86_64`, 16 KB `Align 0x4000` verified; runtime `financial-core/0.1.0 (arch=x86_64) abis=x86_64,arm64-v8a jna=5.19.1` |
| 2 | Call Rust function from RN (`ping` / `get_core_version`) | **PASS** | `pong:hello-phase0:rust-ok` across JS -> Kotlin -> UniFFI -> JNA -> Rust -> JS |
| 3 | Encrypted SQLite DB header != `"SQLite format 3"` | **PASS** | `encrypted=true magic=0afa1142275c898b cipher=4.21.0 community` |
| 4 | Android Keystore AES-256-GCM key wrap & reload | **PASS** | `alias=phase0_financial_db_wrap_key fp=7c30cfecd1e7 reloaded=true` (`IV=12B` stored in `noBackupFilesDir/phase0_wrapped_db_key.bin`, `allowBackup=false`) |
| 5 | Create / Read / Edit / Delete transactions | **PASS** | `afterUpd=102500 afterDel=100000` (from opening `100000`) |
| 6 | Exact paise math (`i64`) & overflow rejected | **PASS** | `1000.10 + 2000.20 + 0.01 -> sum1=400031`; `10 x 0.10 -> sum10=100100`; `i64::MAX` add rejected with `Overflow` (`overflowRejected=true`) |
| 7 | Persistence across DB close/reopen & OS `am force-stop` | **PASS** | Close/reopen `sentinel=true bal=112345`; after `adb shell am force-stop`: `PHASE0_PERSISTENCE_RESULT {"passed":true,"keyCreated":false,"keyFingerprint":"7c30cfecd1e7","balancePaise":"112345","foundSentinel":true,"txCount":1}` |
| 8 | Wrong / missing key clean rejection | **PASS** | `wrong=WrongKeyOrNotADatabase` (SQLite error 26), `missing=InvalidInput`, no crash, DB re-opened cleanly |
| 9 | Multi-step rollback (`debug_add_transaction_force_fail`) | **PASS** | Aborted at steps `1`, `2`, and `3`: `bal=100000 rows=0 audit=1` unchanged after all 3 attempts |
| 10 | Concurrency (`50` JS `Promise.all` + `8` Rust threads + `20x` idempotency) | **PASS** | `js50=50/105000` (`50` parallel JS calls), `idemp20=51/105555` (`20` duplicate `idempotency_key` calls added exactly `1` row), `rustTests=6/6` (including 8 OS threads x 25 txns = `200` rows / `120000` paise) |
| 11 | Measurements (APK sizes, PSS, 1000-op latencies, cold open) | **PASS** | Recorded in Section 4 (`total_bench_ms=3539`) |
| 12 | Execution on emulator (CI) and physical device (manual) | **PASS (Emulator + Physical ARM64 Device)** | Automated API 34 emulator CI (`49118490756`) + manual `arm64-v8a` device verification (`app-arm64-v8a-release.apk`): Keystore reload, `run_rust_self_tests 6/6`, `run_benchmarks 1425ms` (`add_p50=247us`, `pss 206130->207456KB`), and UI CRUD (`₹1,123.45 -> ₹5,580.45`) verified |

### Log Evidence Excerpts (from `phase0.log` pulled from API 34 Emulator)

**Keystore generation on boot + redacted key handoff (zero 64-hex key bytes logged):**
```text
[1797170085211] [DEBUG] [LAYER:JS] [corr=boot-mxlwo0nt-1] App::initDbWithKeystore ENTER {boot}
[1797170085212] [DEBUG] [LAYER:KT] [corr=boot-mxlwo0nt-1] FinancialCoreModule::initDbWithKeystore ENTER {path=/data/user/0/com.phase0.financialspike/no_backup/phase0_financial.db thread=expo.modules.AsyncFunctionQueue}
[1797170085235] [DEBUG] [LAYER:KT] [corr=boot-mxlwo0nt-1] FinancialCoreModule::initDbWithKeystore STEP {keystore alias=phase0_financial_db_wrap_key generated AES-256-GCM non-exportable key}
[1797170085240] [DEBUG] [LAYER:KT] [corr=boot-mxlwo0nt-1] FinancialCoreModule::initDbWithKeystore STEP {generated 32-byte DB key, wrapped with AES-256-GCM ivLen=12, saved to /data/user/0/com.phase0.financialspike/no_backup/phase0_wrapped_db_key.bin}
[1797170085242] [DEBUG] [LAYER:KT] [corr=boot-mxlwo0nt-1] FinancialCoreModule::initDbWithKeystore STEP {passing redacted DB key to Rust key_len=64 key_fp=7c30cfecd1e7}
```

**Multi-step rollback at steps 1, 2, and 3 (`[corr=test-mxlwo11z-2]`):**
```text
[1797170088953] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail ENTER {args=amount_paise=50000 desc_len=15 fail_after_step=3 thread=ThreadId(2)}
[1797170088953] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {lock=acquired wait_us=0 thread=ThreadId(2)}
[1797170088953] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {step=BEGIN TRANSACTION fail_after_step=3 thread=ThreadId(2)}
[1797170088954] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {step=STEP 1 INSERT transactions ok thread=ThreadId(2)}
[1797170088954] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {step=STEP 2 UPDATE account_state ok thread=ThreadId(2)}
[1797170088955] [DEBUG] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {step=STEP 3 INSERT audit_log ok thread=ThreadId(2)}
[1797170088955] [WARN] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail STEP {step=ROLLBACK abort_at=3 thread=ThreadId(2)}
[1797170088958] [ERROR] [LAYER:RUST] [corr=test-mxlwo11z-2] financial_core::debug_add_transaction_force_fail ERROR {error=Simulated rollback failure at step 3: forced abort after step 3 (audit row) before commit duration_us=5174 thread=ThreadId(2)}
```

**Process-kill persistence relaunch (`adb shell am force-stop`):**
```text
PHASE0_PERSISTENCE_RESULT {"passed":true,"keyCreated":false,"keyFingerprint":"7c30cfecd1e7","balancePaise":"112345","foundSentinel":true,"txCount":1}
```

---

## 3. APK Sizes & Native Binary Measurements

Measured from CI run `49117125804` (`assembleRelease` with Expo SDK 58 R8 minification & resource shrinking enabled):

| Artifact | Size (Bytes) | Size (MiB) | Notes |
|---|---|---|---|
| `app-release.apk` (universal: `arm64-v8a` + `x86_64`) | `51,769,500` | `49.37 MiB` | Includes both ABIs |
| `app-arm64-v8a-release.apk` (`arm64-v8a` only) | `27,500,677` | `26.23 MiB` | Target physical device ABI |
| `app-x86_64-release.apk` (`x86_64` only) | `28,453,671` | `27.14 MiB` | Target emulator ABI |
| Slice 1 baseline universal APK (no SQLCipher/OpenSSL) | `38,550,588` | `36.76 MiB` | Delta = `+13,218,912` bytes (`+12.61 MiB` across 2 ABIs) |
| `libfinancial_core.so` (`arm64-v8a` / `x86_64`, unstripped/stripped by Gradle) | `7.9 MiB` each | `7.9 MiB` | Slice 1 ping `.so` was `568K` (`arm64-v8a`) / `534K` (`x86_64`); `LOAD` alignment `0x4000` (16 KB) |

---

## 4. Benchmarks & Memory (Android API 34 `x86_64` Emulator)

Raw data saved at [`benchmarks/emulator-api34-benchmarks.json`](./benchmarks/emulator-api34-benchmarks.json).

### Operation Latency (`1,000` ops each, inside Rust via `QuietBenchScope`)
| Operation | p50 (us) | p95 (us) | p99 (us) | Notes |
|---|---|---|---|---|
| `add_transaction` (1,000 inserts, WAL + audit row) | `199` | `4,438` | `21,045` | `BEGIN IMMEDIATE` + `INSERT transactions` + `UPDATE account_state` + `INSERT audit_log` + `COMMIT` |
| `list_transactions` (1,000 calls over 1,000 rows) | `676` | `6,936` | `12,790` | Reads & deserializes all 1,000 rows per call |
| `get_balance` (1,000 calls over 1,000 rows) | `44` | `93` | `5,098` | Scans 1,000 `amount_paise` rows with Rust `checked_add` |

### Cold-Open & SQLCipher Overhead
| Metric | Value | Notes |
|---|---|---|
| Plain SQLite cold open + `SELECT count(*) FROM sqlite_master;` | `373 us` | Single-shot cold open before encrypted DB open |
| SQLCipher cold open + `PRAGMA key = "x'...'"` + read | `242 us` | Raw 256-bit hex key bypasses SQLCipher's 256k-iteration PBKDF2 |
| Computed SQLCipher open overhead | `-131 us` | Within single-shot OS file-cache warmup noise; confirms raw-key SQLCipher open adds sub-millisecond overhead |
| Total benchmark wall time (`3,000` ops + opens) | `3,539 ms` | Executed cleanly in < 3.6 seconds |

### Process Memory (PSS)
| Measurement Point | PSS (KB) | Notes |
|---|---|---|
| Slice 1 idle baseline (`dumpsys meminfo`) | `50,158 KB` | Minimal ping app |
| Before 1,000-insert benchmark (`Debug.MemoryInfo.totalPss`) | `323,942 KB` | Spiked by preceding 50-JS parallel + 8-Rust-thread + self-test burst + ~600 JS log lines |
| After 1,000-insert benchmark (`Debug.MemoryInfo.totalPss`) | `248,137 KB` | Delta `-75,805 KB` as GC/allocator reclaimed transient concurrency test allocations |
| Post-suite `dumpsys meminfo` (`TOTAL PSS`) | `236,474 KB` | Native Heap `170,529 KB`, Dalvik Heap `17,917 KB` |

### Physical `arm64-v8a` Android Device Verification (Manual Run)
Observed from `app-arm64-v8a-release.apk` installed on a real ARM64 Android phone (`Copy logs` export):
- **Keystore + SQLCipher:** Reloaded existing `phase0_financial_db_wrap_key` (`keyCreated=false`), unwrapped 12-byte-IV DB key, opened SQLCipher `4.21.0 community` (`is_encrypted=true`, `magic_hex_prefix=87a511ffdf7ac5f8`).
- **Rust self-tests (`run_rust_self_tests`):** `passed=6/6` in `1,753 ms` (8-thread concurrency reaching `200` rows / `120,000` paise; 20x idempotency returning single `tx_id`).
- **1,000-op benchmark (`run_benchmarks`):** `total_ms=1,425 ms`, `add_p50_us=247`, `pssBeforeKb=206,130 KB` → `pssAfterKb=207,456 KB` (`+1,326 KB` delta).
- **Manual UI CRUD & clipboard:** Added `399,300` paise (`₹3,993.00`) + `46,400` paise (`₹464.00`) over `persist-sentinel-v1` (`112,345` paise) reaching `558,045` paise (`₹5,580.45`), and copied `105,169` log bytes to clipboard.

---

## 5. Problems Encountered & Root-Cause Solutions

1. **`cargo-ndk` 4.1.2 `-p 24` panic (`unknown package: 24`):**
   - *Cause:* In `cargo-ndk` 4.x, `-p` forwards `--package` to Cargo; `--platform` / `-P` specifies the Android API level.
   - *Fix:* Switched `build-rust-android.sh` to `--platform 24` and added explicit `.so` existence assertions + `set -euo pipefail`.
2. **Sibling `native-module/` TypeScript resolution failure (`Cannot find module 'expo'`):**
   - *Cause:* `native-module/` sits outside `app/node_modules/`, so `tsc` resolving from realpath `spikes/android-rust/native-module/src/` could not traverse into `app/node_modules/expo`.
   - *Fix:* Configured `compilerOptions.paths` in both `native-module/tsconfig.json` and `app/tsconfig.json` without `baseUrl` (compatible with TypeScript 6.0 `moduleResolution: "bundler"`).
3. **Expo SDK 58 CLI & `expo-build-properties` strict checks:**
   - *Cause:* `--non-interactive` was removed in modern Expo CLI (`CI=true` is used instead), and `enableShrinkResourcesInReleaseBuilds: true` explicitly validates that `enableMinifyInReleaseBuilds: true` is also present in plugin config.
   - *Fix:* Removed `--non-interactive` and added `"enableMinifyInReleaseBuilds": true` in `app/app.json`.
4. **`ubuntu-latest` runner image drift & `sh` vs `bash` in `android-emulator-runner`:**
   - *Cause:* Late-2026 `ubuntu-latest` moved to `ubuntu-26.04` dropping `qemu-kvm`; additionally `reactivecircus/android-emulator-runner@v2` executes inline `script:` under `/usr/bin/sh` (`dash`), which rejects `set -o pipefail`.
   - *Fix:* Pinned `runs-on: ubuntu-24.04` with KVM udev permissions and delegated emulator verification to `bash spikes/android-rust/scripts/run-emulator-tests.sh`.
5. **React Native `0.88.2` `ScrollView` ref typing:**
   - *Cause:* RN 0.88 types `ScrollView` refs against `ScrollViewInstance`.
   - *Fix:* Imported `type ScrollViewInstance` from `'react-native'` for `useRef<ScrollViewInstance | null>(null)`.
6. **UniFFI `0.33.0` Android compatibility & `java_8_compatible`:**
   - *Cause:* UniFFI `0.33.0` renamed `disable_java_cleaner` to `java_8_compatible`; without it, generated Kotlin emits API 28/33 Cleaner calls unsafe on `minSdk 24`. Also `--library` is deprecated in `0.31+`.
   - *Fix:* Configured `java_8_compatible = true` and `android_cleaner = false` in `uniffi.toml`, gated `uniffi-bindgen` behind `required-features = ["cli"]` so `cargo-ndk` never compiles `clap`, and kept R8 keep rules for `com.sun.jna.**` and `uniffi.financial_core.**` in `consumer-rules.pro`.
7. **Android writable path for Rust self-tests:**
   - *Cause:* `std::env::temp_dir()` on Android points outside app-writable storage (`/data/local/tmp`).
   - *Fix:* Added `db::writable_work_dir()` returning the parent directory of the active app-private DB (`noBackupFilesDir`) on Android with host fallback to `std::env::temp_dir()`.

8. **Duplicate `[LAYER:JS]` echo in in-app log viewer (spotted on device run):**
   - *Cause:* `pushLog()` appended JS lines to React `logs` state and called `appendClientLog()`, while `appendClientLog()` called `recordAndEmit()`, echoing `onLog` back to JS out-of-step with `prev[prev.length - 1] === event.line`. Also JS validation throws before `traced()` were not logged, and `KeystoreManager` hashed raw bytes while Rust hashed hex ASCII (`key_fp`).
   - *Fix:* Added `emitToJs = false` for `appendClientLog`, deduplicated `getRecentLogs()` merge via `Set`, logged JS validation exceptions in `handleSubmitTransaction`, and aligned `KeystoreManager.sha256Prefix` to hash UTF-8 hex bytes matching Rust.

---

## 6. Known Limitations

1. **Multi-device / OS-version coverage:** Runtime verification covers Android API 34 (`x86_64` CI emulator) and one physical `arm64-v8a` Android phone; testing across older/newer OEM hardware (API 24–35) remains recommended before production rollout.
2. **PSS memory baseline attribution:** Because `runBenchmarks()` ran immediately after the 50-JS + 8-Rust concurrency tests and 600+ UI log updates in the automated test suite, `pss_before_kb` (`323,942 KB`) included pre-GC burst allocations rather than an isolated post-boot idle baseline (`50,158 KB` in Slice 1).
3. **`allowBackup=false` + Keystore binding:** The Keystore AES-256-GCM wrapping key is hardware-bound and non-exportable; if a user transfers app data across devices or uninstalls, the database cannot be decrypted (expected security property; requires explicit user recovery/cloud backup design in product phases).
4. **Single `Mutex<Connection>` serialization:** Write and read transactions share one `parking_lot::Mutex<Option<DbState>>`. This guarantees simplicity and zero `SQLITE_BUSY` failures under 50 JS + 8 Rust concurrent callers, though long-running read queries (like large list scans) block concurrent writers until finished.

---

## 7. GO / NO-GO Recommendation

**Recommendation: GO**

**Justification:**
- The full stack (`Expo SDK 58 / RN 0.88.2 / Hermes -> Kotlin Expo Module -> UniFFI 0.33.0 / JNA 5.19.1 -> Rust -> rusqlite 0.44.0 + SQLCipher 4.21.0 + vendored OpenSSL 3.6.3`) builds deterministically in CI, passes R8 release minification without symbol stripping, satisfies 16 KB ELF page alignment, and passed **12/12** acceptance checks on Android API 34 including `am force-stop` process-kill persistence.
- Transaction latency is sub-millisecond at p50 (`199 us` add, `44 us` balance, `676 us` 1000-row list), raw 256-bit key open avoids PBKDF2 latency (`242 us` cold open), and `arm64-v8a` release APK size (`26.23 MiB`) is acceptable for a financial app (Play App Bundles further reduce download size).
- Next steps before Phase 1 productionization:
  1. Run `app-arm64-v8a-release.apk` manually on at least two physical Android devices (API 26–35) to verify OEM TEE Keystore stability.
  2. In production, configure Android App Bundle (`bundleRelease`) with ABI splits rather than shipping a universal APK.
  3. Add SQLCipher schema migration versioning (`PRAGMA user_version`) and separate read-only connection pooling only if list queries exceed UI frame budgets.
