# Phase 0 Benchmarks

Benchmark implementation lives in [`../financial-core/src/bench.rs`](../financial-core/src/bench.rs) (exposed via UniFFI `run_benchmarks()`) and is wrapped in [`../native-module/android/src/main/java/expo/modules/financialcore/FinancialCoreModule.kt`](../native-module/android/src/main/java/expo/modules/financialcore/FinancialCoreModule.kt) to capture Android `Debug.MemoryInfo` PSS before and after the 1,000-insert batch.

## Raw Results

- [`emulator-api34-benchmarks.json`](./emulator-api34-benchmarks.json): Captured from CI run `49117125804` on Android API 34 `x86_64` emulator (`google_apis`, KVM enabled, Release R8 APK).

## Notes on Measurements

- `cold_open_sqlcipher_us` uses a 256-bit raw hex key (`PRAGMA key = "x'<64-hex>'"`), bypassing SQLCipher's 256,000-iteration PBKDF2 key derivation because Android Keystore already wraps a cryptographically random 32-byte DB key.
- `QuietBenchScope` suppresses per-operation `DEBUG` `LogSink` callbacks inside the 1,000-op timing loop so FFI logging overhead does not distort database latency.
- `pss_before_kb` in CI run `49117125804` reflects process memory immediately after the 50-parallel JS + 8-thread Rust concurrency test ran; GC reclaimed transient allocations during the benchmark loop, settling at `248,137 KB` (`dumpsys meminfo` steady-state TOTAL PSS `236,474 KB` vs Slice 1 baseline `50,158 KB`).
