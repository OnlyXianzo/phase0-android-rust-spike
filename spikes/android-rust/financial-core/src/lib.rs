mod db;
mod error;
mod logging;
mod txn;

use std::time::Instant;

pub use error::FinancialError;
pub use logging::{LogSink, init_logging, set_correlation_id};
pub use txn::Transaction;

use logging::FnTrace;

uniffi::setup_scaffolding!();

#[derive(Debug, Clone, uniffi::Record)]
pub struct DbHeaderCheck {
    pub is_encrypted: bool,
    pub magic_hex_prefix: String,
    pub cipher_version: String,
    pub open_duration_us: u64,
}

#[uniffi::export]
pub fn ping(message: String) -> Result<String, FinancialError> {
    let trace = FnTrace::enter("financial_core::ping", &format!("msgLen={}", message.len()));
    if message.trim().is_empty() {
        return trace.finish(
            Err(FinancialError::InvalidInput(
                "ping message cannot be empty".to_string(),
            )),
            "err",
        );
    }
    let reply = format!("pong:{message}:rust-ok");
    trace.finish(Ok(reply), "pong")
}

#[uniffi::export]
pub fn get_core_version() -> Result<String, FinancialError> {
    let trace = FnTrace::enter("financial_core::get_core_version", "");
    let ver = format!(
        "financial-core/{} (arch={})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    );
    trace.finish(Ok(ver), "ok")
}

#[uniffi::export]
pub fn open_db(path: String, key_hex: String) -> Result<(), FinancialError> {
    let (klen, kfp) = db::key_fingerprint(&key_hex);
    let trace = FnTrace::enter(
        "financial_core::open_db",
        &format!("path={path} key_len={klen} key_fp={kfp}"),
    );
    let res = db::open_db_impl(&path, &key_hex);
    trace.finish(res, "opened")
}

#[uniffi::export]
pub fn close_db() -> Result<(), FinancialError> {
    let trace = FnTrace::enter("financial_core::close_db", "");
    let res = db::close_db_impl();
    trace.finish(res, "closed")
}

#[uniffi::export]
pub fn verify_db_file_encrypted(path: String) -> Result<DbHeaderCheck, FinancialError> {
    let trace = FnTrace::enter(
        "financial_core::verify_db_file_encrypted",
        &format!("path={path}"),
    );
    let t0 = Instant::now();
    let cipher_version = {
        let mut lock = db::lock_db("financial_core::verify_db_file_encrypted");
        let state = lock.state_mut()?;
        state
            .conn
            .query_row("PRAGMA cipher_version;", [], |r| r.get(0))
            .unwrap_or_else(|_| "unknown".to_string())
    };
    let (is_encrypted, magic_hex_prefix) = match db::check_file_encrypted(&path) {
        Ok(v) => v,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let check = DbHeaderCheck {
        is_encrypted,
        magic_hex_prefix,
        cipher_version,
        open_duration_us: t0.elapsed().as_micros() as u64,
    };
    trace.finish(Ok(check), "checked")
}

#[uniffi::export]
pub fn add_transaction(
    amount_paise: i64,
    description: String,
    idempotency_key: String,
) -> Result<Transaction, FinancialError> {
    let trace = FnTrace::enter(
        "financial_core::add_transaction",
        &format!(
            "amount_paise={amount_paise} desc_len={} idemp={idempotency_key}",
            description.chars().count()
        ),
    );
    let mut lock = db::lock_db("financial_core::add_transaction");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::add_transaction_conn(
        &mut state.conn,
        amount_paise,
        &description,
        &idempotency_key,
    );
    let summary = res
        .as_ref()
        .map(|t| format!("tx_id={}", t.id))
        .unwrap_or_else(|_| "err".to_string());
    trace.finish(res, &summary)
}

#[uniffi::export]
pub fn update_transaction(
    id: String,
    amount_paise: i64,
    description: String,
) -> Result<Transaction, FinancialError> {
    let trace = FnTrace::enter(
        "financial_core::update_transaction",
        &format!(
            "id={id} amount_paise={amount_paise} desc_len={}",
            description.chars().count()
        ),
    );
    let mut lock = db::lock_db("financial_core::update_transaction");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::update_transaction_conn(&mut state.conn, &id, amount_paise, &description);
    trace.finish(res, "updated")
}

#[uniffi::export]
pub fn delete_transaction(id: String) -> Result<(), FinancialError> {
    let trace = FnTrace::enter("financial_core::delete_transaction", &format!("id={id}"));
    let mut lock = db::lock_db("financial_core::delete_transaction");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::delete_transaction_conn(&mut state.conn, &id);
    trace.finish(res, "deleted")
}

#[uniffi::export]
pub fn list_transactions() -> Result<Vec<Transaction>, FinancialError> {
    let trace = FnTrace::enter("financial_core::list_transactions", "");
    let mut lock = db::lock_db("financial_core::list_transactions");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::list_transactions_conn(&state.conn);
    let count = res.as_ref().map(|v| v.len()).unwrap_or(0);
    trace.finish(res, &format!("count={count}"))
}

#[uniffi::export]
pub fn get_balance() -> Result<i64, FinancialError> {
    let trace = FnTrace::enter("financial_core::get_balance", "");
    let mut lock = db::lock_db("financial_core::get_balance");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::compute_balance_from_rows(&state.conn);
    let summary = res
        .as_ref()
        .map(|b| format!("balance_paise={b}"))
        .unwrap_or_else(|_| "err".to_string());
    trace.finish(res, &summary)
}

#[uniffi::export]
pub fn reset_all() -> Result<(), FinancialError> {
    let trace = FnTrace::enter("financial_core::reset_all", "");
    let mut lock = db::lock_db("financial_core::reset_all");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::reset_all_conn(&mut state.conn);
    trace.finish(res, "reset_to_100000")
}

#[cfg(test)]
mod tests {
    use super::*;
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Host tests share the singleton DB_STATE; serialize DB tests cleanly.
    static TEST_SERIAL: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

    struct CountingSink(AtomicUsize);
    impl LogSink for CountingSink {
        fn on_log(&self, line: String) {
            self.0.fetch_add(1, Ordering::Relaxed);
            assert!(line.contains("[LAYER:RUST]"));
        }
    }

    #[test]
    fn sqlcipher_encrypts_header_and_rejects_wrong_key() {
        let _guard = TEST_SERIAL.lock();
        let sink = Arc::new(CountingSink(AtomicUsize::new(0)));
        init_logging(sink.clone()).expect("init_logging");
        set_correlation_id("host-test-1".to_string());

        let db_path =
            std::env::temp_dir().join(format!("phase0_cipher_test_{}.db", uuid::Uuid::new_v4()));
        let path_str = db_path.to_string_lossy().to_string();

        let key1 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let key2 = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

        open_db(path_str.clone(), key1.to_string()).expect("open_db should succeed");
        let check = verify_db_file_encrypted(path_str.clone()).expect("header check");
        assert!(
            check.is_encrypted,
            "DB file header must NOT be plaintext SQLite"
        );
        assert_ne!(check.cipher_version, "unknown");
        close_db().expect("close_db");

        let err = open_db(path_str.clone(), key2.to_string()).expect_err("wrong key must fail");
        assert!(
            matches!(err, FinancialError::WrongKeyOrNotADatabase(_)),
            "expected WrongKeyOrNotADatabase, got {err:?}"
        );

        open_db(path_str, key1.to_string()).expect("reopen with right key should succeed");
        close_db().expect("close_db");

        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(format!("{}-wal", db_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db_path.display()));

        assert!(
            sink.0.load(Ordering::Relaxed) > 0,
            "LogSink must receive Rust logs"
        );
    }

    #[test]
    fn crud_exact_math_idempotency_and_validation() {
        let _guard = TEST_SERIAL.lock();
        set_correlation_id("host-test-crud".to_string());

        let db_path =
            std::env::temp_dir().join(format!("phase0_crud_test_{}.db", uuid::Uuid::new_v4()));
        let path_str = db_path.to_string_lossy().to_string();
        let key1 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        open_db(path_str, key1.to_string()).expect("open_db");
        assert_eq!(get_balance().expect("opening balance"), 100_000);

        // Exact paise math: 1000.10 + 2000.20 + 0.01
        let t1 = add_transaction(100_010, "Credit A".to_string(), "k1".to_string()).expect("t1");
        let t2 = add_transaction(200_020, "Credit B".to_string(), "k2".to_string()).expect("t2");
        let _t3 = add_transaction(1, "Credit C".to_string(), "k3".to_string()).expect("t3");
        assert_eq!(get_balance().expect("sum"), 400_031);

        // Duplicate idempotency_key returns original transaction and creates no extra row
        let t1_dup =
            add_transaction(999_999, "Duplicate".to_string(), "k1".to_string()).expect("dup");
        assert_eq!(t1_dup.id, t1.id);
        assert_eq!(t1_dup.amount_paise, 100_010);
        assert_eq!(list_transactions().expect("list").len(), 3);
        assert_eq!(get_balance().expect("unchanged after dup"), 400_031);

        // Update & delete
        let upd = update_transaction(t2.id.clone(), -50_000, "Debit B".to_string()).expect("upd");
        assert_eq!(upd.amount_paise, -50_000);
        assert_eq!(get_balance().expect("after update"), 150_011);

        delete_transaction(t1.id).expect("del");
        assert_eq!(get_balance().expect("after delete"), 50_001);

        // Validation rejections
        assert!(matches!(
            add_transaction(0, "zero".to_string(), "kz".to_string()),
            Err(FinancialError::InvalidInput(_))
        ));
        assert!(matches!(
            add_transaction(100, "   ".to_string(), "ke".to_string()),
            Err(FinancialError::InvalidInput(_))
        ));
        let long_desc = "x".repeat(201);
        assert!(matches!(
            add_transaction(100, long_desc, "kl".to_string()),
            Err(FinancialError::InvalidInput(_))
        ));
        assert!(matches!(
            add_transaction(i64::MAX, "overflow".to_string(), "ko".to_string()),
            Err(FinancialError::Overflow(_))
        ));

        // Reset wipes rows and restores 100,000 paise
        reset_all().expect("reset");
        assert_eq!(get_balance().expect("reset balance"), 100_000);
        assert!(list_transactions().expect("empty list").is_empty());

        close_db().expect("close_db");
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(format!("{}-wal", db_path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db_path.display()));
    }
}
