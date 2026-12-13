# Phase 0 Tests & On-Device Self-Test Runner

## 1. Host Rust Tests
Integration tests live in [`integration_tests.rs`](./integration_tests.rs) (wired via `[[test]]` in [`../financial-core/Cargo.toml`](../financial-core/Cargo.toml)).

Run on a desktop/CI host:
```bash
cd spikes/android-rust/financial-core
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test -- --nocapture
```

## 2. On-Device Self-Tests (`run_rust_self_tests`)
Implemented in [`../financial-core/src/selftest.rs`](../financial-core/src/selftest.rs). Uses `db::writable_work_dir()` (app-private `noBackupFilesDir` on Android, avoiding `/data/local/tmp` permission failures) to verify:
1. Encrypted DB file header (`[0..16] != "SQLite format 3\0"`) and `PRAGMA cipher_version`
2. Clean rejection of wrong SQLCipher key (`WrongKeyOrNotADatabase`, SQLite error 26)
3. Exact `i64` paise arithmetic (`100010 + 200020 + 1`, `10 * 10 == 100`), CRUD, validation (zero, empty, >200 chars), and `i64::MAX` overflow rejection
4. Multi-step transactional rollback via `debug_add_transaction_force_fail` at steps 1, 2, and 3
5. 8-thread Rust concurrency (200 writes across `Arc<Mutex<Connection>>`)
6. 20x concurrent duplicate `idempotency_key` deduplication (creates exactly 1 row)

## 3. Automated Emulator Test Harness
[`../scripts/run-emulator-tests.sh`](../scripts/run-emulator-tests.sh) runs two phases via `adb`:
- **Phase A (`--ez AUTO_RUN_TESTS true`):** Executes all 12 acceptance tests + 1,000-op benchmarks, collects `PHASE0_RESULT`, `PHASE0_BENCHMARK_RESULT`, `dumpsys meminfo`, and screenshot.
- **Phase B (`--ez VERIFY_PERSISTENCE true` after `adb shell am force-stop`):** Relaunches the killed app, confirms Android Keystore reloads the wrapped key (`keyCreated=false`) without regenerating, and verifies `persist-sentinel-v1` (`112345` paise) survived cold process death.
