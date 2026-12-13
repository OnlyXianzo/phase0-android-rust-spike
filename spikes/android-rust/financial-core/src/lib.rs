mod db;
mod error;
mod logging;

use std::time::Instant;

pub use error::FinancialError;
pub use logging::{LogSink, init_logging, set_correlation_id};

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct CountingSink(AtomicUsize);
    impl LogSink for CountingSink {
        fn on_log(&self, line: String) {
            self.0.fetch_add(1, Ordering::Relaxed);
            assert!(line.contains("[LAYER:RUST]"));
        }
    }

    #[test]
    fn sqlcipher_encrypts_header_and_rejects_wrong_key() {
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

        // Reopen with wrong key must fail with WrongKeyOrNotADatabase
        let err = open_db(path_str.clone(), key2.to_string()).expect_err("wrong key must fail");
        assert!(
            matches!(err, FinancialError::WrongKeyOrNotADatabase(_)),
            "expected WrongKeyOrNotADatabase, got {err:?}"
        );

        // Reopen with correct key succeeds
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
}
