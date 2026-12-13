use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use financial_core::{
    FinancialError, LogSink, add_transaction, close_db, debug_add_transaction_force_fail,
    delete_transaction, get_audit_count, get_balance, get_core_version, init_logging,
    list_transactions, open_db, ping, reset_all, run_benchmarks, run_rust_self_tests,
    set_correlation_id, update_transaction, verify_db_file_encrypted,
};
use once_cell::sync::Lazy;
use parking_lot::Mutex;

static SERIAL_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

struct TestSink(AtomicUsize);

impl LogSink for TestSink {
    fn on_log(&self, line: String) {
        self.0.fetch_add(1, Ordering::Relaxed);
        assert!(line.contains("[LAYER:RUST]"));
    }
}

fn temp_db_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("phase0_it_{name}_{}.db", uuid::Uuid::new_v4()))
}

fn cleanup(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

#[test]
fn full_exported_api_end_to_end() {
    let _guard = SERIAL_LOCK.lock();
    let sink = Arc::new(TestSink(AtomicUsize::new(0)));
    init_logging(sink.clone()).expect("init_logging");
    set_correlation_id("it-e2e".to_string());

    assert_eq!(ping("hi".to_string()).expect("ping"), "pong:hi:rust-ok");
    assert!(
        get_core_version()
            .expect("version")
            .contains("financial-core/0.1.0")
    );

    let db_path = temp_db_path("e2e");
    let path_str = db_path.to_string_lossy().to_string();
    let key_ok = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let key_bad = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    open_db(path_str.clone(), key_ok.to_string()).expect("open_db");
    let header = verify_db_file_encrypted(path_str.clone()).expect("header");
    assert!(header.is_encrypted);
    assert_eq!(get_balance().expect("opening"), 100_000);

    // Rollback proof at steps 1, 2, 3 via exported API
    let before_audit = get_audit_count().expect("audit count");
    for step in [1u32, 2, 3] {
        let err = debug_add_transaction_force_fail(25_000, format!("rb-{step}"), step)
            .expect_err("must roll back");
        assert!(matches!(err, FinancialError::SimulatedFailure { .. }));
        assert_eq!(get_balance().expect("bal unchanged"), 100_000);
        assert!(list_transactions().expect("rows unchanged").is_empty());
        assert_eq!(get_audit_count().expect("audit unchanged"), before_audit);
    }

    // CRUD + idempotency + reset
    let tx1 = add_transaction(100_010, "Credit 1".to_string(), "k1".to_string()).expect("tx1");
    let tx1_dup = add_transaction(999, "Dup".to_string(), "k1".to_string()).expect("dup");
    assert_eq!(tx1.id, tx1_dup.id);
    let tx2 = add_transaction(200_020, "Credit 2".to_string(), "k2".to_string()).expect("tx2");
    let _tx3 = add_transaction(1, "Credit 3".to_string(), "k3".to_string()).expect("tx3");
    assert_eq!(get_balance().expect("exact paise sum"), 400_031);

    let upd = update_transaction(tx2.id.clone(), -50_000, "Debit 2".to_string()).expect("upd");
    assert_eq!(upd.amount_paise, -50_000);
    delete_transaction(tx1.id).expect("del");
    assert_eq!(get_balance().expect("after del"), 50_001);

    reset_all().expect("reset");
    assert_eq!(get_balance().expect("reset bal"), 100_000);
    close_db().expect("close_db");

    // Wrong key rejected
    let err = open_db(path_str, key_bad.to_string()).expect_err("wrong key");
    assert!(matches!(err, FinancialError::WrongKeyOrNotADatabase(_)));

    // Rust self-tests (includes 8-thread concurrency & 20x idempotency)
    let self_tests = run_rust_self_tests().expect("run_rust_self_tests");
    assert!(!self_tests.is_empty());
    for item in &self_tests {
        assert!(item.passed, "self-test {} failed: {}", item.id, item.detail);
    }

    // Benchmarks (1000 ops)
    let bench = run_benchmarks().expect("run_benchmarks");
    assert_eq!(bench.ops_count, 1000);
    assert!(bench.json_summary.contains("\"ops_count\":1000"));

    assert!(sink.0.load(Ordering::Relaxed) > 0);
    cleanup(&db_path);
}
