# Phase 0 Android + Rust + UniFFI + SQLCipher Spike

Proof-of-concept verifying the full Android stack:

```text
React Native (Expo SDK 58, TypeScript, Hermes)
  -> Expo Native Module (Kotlin + Android Keystore AES-256-GCM)
  -> UniFFI Kotlin Bindings (0.33.0 + JNA 5.19.1@aar)
  -> Rust financial-core
  -> rusqlite 0.44.0 (bundled-sqlcipher-vendored-openssl: SQLCipher 4.21.0 + OpenSSL 3.6.3)
```

## Layout

- `app/` — Single-screen Expo React Native TypeScript app (string-only `₹` <-> paise conversion)
- `native-module/` — Local Expo Module (`FinancialCore`), Android Keystore wrapper, JNA dependency, R8 rules, UniFFI Kotlin bindings, and `jniLibs`
- `financial-core/` — Rust crate (`cdylib` + `lib`), proc-macro UniFFI exports, SQLCipher persistence, tracing `LogSink`
- `tests/` — Rust integration tests and on-device test runner documentation
- `benchmarks/` — Raw benchmark JSON captured from CI emulator runs
- `scripts/` — `build-rust-android.sh`, `gen-bindings.sh`, `collect-logs.sh`, `run-emulator-tests.sh`
- `REPORT.md` — Pinned versions, test evidence, benchmark tables, problems solved, and GO / NO-GO recommendation

## Build Locally (Host + Android)

### Prerequisites
- Rust stable (`>= 1.89`, tested on `1.100.1`) with targets `aarch64-linux-android` and `x86_64-linux-android`
- `cargo-ndk` `4.1.2` (`cargo install cargo-ndk --version 4.1.2 --locked`)
- Android SDK + NDK (`27.3.13750724` tested) with `ANDROID_NDK_HOME` and `ANDROID_NDK_ROOT` set
- Ubuntu host packages for OpenSSL/SQLCipher compilation: `build-essential perl perl-modules libtext-template-perl`
- Node.js `>= 22.13` and JDK `17`

### Steps
```bash
# 1. Host Rust checks & tests
cd spikes/android-rust/financial-core
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture

# 2. Cross-compile Rust .so for arm64-v8a and x86_64
cd ..
./scripts/build-rust-android.sh

# 3. Generate UniFFI Kotlin bindings from the compiled .so
./scripts/gen-bindings.sh

# 4. Install JS deps, prebuild Android, and assemble Release APK
cd app
npm ci
npx tsc --noEmit
npx tsc --noEmit -p ../native-module/tsconfig.json
npx expo prebuild --platform android
cd android
./gradlew assembleRelease
```

The Release APK is written to `spikes/android-rust/app/android/app/build/outputs/apk/release/app-release.apk` (signed with Expo's debug keystore, with R8 minification and resource shrinking enabled).

## Run on a Physical Device

1. Download `app-arm64-v8a-release.apk` (or `app-release.apk`) from the GitHub Actions run artifacts (`app-release-apk`), or build locally using the steps above.
2. Enable USB Debugging on your Android device and verify ADB connection:
   ```bash
   adb devices
   ```
3. Install the APK:
   ```bash
   adb install -r -t -g app-arm64-v8a-release.apk
   ```
4. Launch normally to interact manually, OR launch with automated test execution:
   ```bash
   adb logcat -c
   adb shell am start -n com.phase0.financialspike/.MainActivity --ez AUTO_RUN_TESTS true
   ```
5. To manually verify persistence across process death:
   - Add a transaction on device (or run tests so `persist-sentinel-v1` is saved).
   - Force-stop the app (`adb shell am force-stop com.phase0.financialspike` or swipe away from Recents).
   - Reopen the app and confirm the balance and transaction list reload cleanly via Android Keystore + SQLCipher.

## Pull Logs

### Live & Historical `logcat`
```bash
adb logcat -s FinCore
```
To include React Native JS output and crashes:
```bash
adb logcat -s FinCore:V ReactNativeJS:V AndroidRuntime:E
```

### App-Private Log File (`logs/phase0.log`)
The app writes all interleaved `[LAYER:JS]`, `[LAYER:KT]`, and `[LAYER:RUST]` logs to `/data/user/0/com.phase0.financialspike/files/logs/phase0.log` (rotating at 5 MB).

- On an emulator or rooted device (`adb root`):
  ```bash
  adb root
  adb pull /data/data/com.phase0.financialspike/files/logs/phase0.log ./phase0.log
  ```
- On a non-rooted physical device with a `debug` build (`./gradlew assembleDebug`):
  ```bash
  adb shell run-as com.phase0.financialspike cat files/logs/phase0.log > ./phase0.log
  ```
- On a non-rooted physical device running the `release` APK (`debuggable=false`), `run-as` is disallowed by Android: tap **[Copy logs]** in the app UI to copy logs to the system clipboard, or use `adb logcat -s FinCore`.
- Convenience script:
  ```bash
  ./spikes/android-rust/scripts/collect-logs.sh com.phase0.financialspike ./collected-logs
  ```
