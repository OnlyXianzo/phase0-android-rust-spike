mod bench;
mod db;
mod error;
mod logging;
mod selftest;
mod txn;

use std::time::Instant;

pub use bench::BenchResult;
pub use error::FinancialError;
pub use logging::{LogSink, init_logging, set_correlation_id};
pub use selftest::TestResult;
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

#[uniffi::export]
pub fn get_audit_count() -> Result<i64, FinancialError> {
    let trace = FnTrace::enter("financial_core::get_audit_count", "");
    let mut lock = db::lock_db("financial_core::get_audit_count");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::get_audit_count_conn(&state.conn);
    trace.finish(res, "audit_count")
}

#[uniffi::export]
pub fn debug_add_transaction_force_fail(
    amount_paise: i64,
    description: String,
    fail_after_step: u32,
) -> Result<(), FinancialError> {
    let trace = FnTrace::enter(
        "financial_core::debug_add_transaction_force_fail",
        &format!(
            "amount_paise={amount_paise} desc_len={} fail_after_step={fail_after_step}",
            description.chars().count()
        ),
    );
    let mut lock = db::lock_db("financial_core::debug_add_transaction_force_fail");
    let state = match lock.state_mut() {
        Ok(s) => s,
        Err(e) => return trace.finish(Err(e), "err"),
    };
    let res = txn::debug_add_transaction_force_fail_conn(
        &mut state.conn,
        amount_paise,
        &description,
        fail_after_step,
    );
    trace.finish(res, "force_fail")
}

#[uniffi::export]
pub fn run_rust_self_tests() -> Result<Vec<TestResult>, FinancialError> {
    let trace = FnTrace::enter("financial_core::run_rust_self_tests", "");
    let res = selftest::run_rust_self_tests_impl();
    let passed = res
        .as_ref()
        .map(|items| items.iter().filter(|i| i.passed).count())
        .unwrap_or(0);
    let total = res.as_ref().map(|items| items.len()).unwrap_or(0);
    trace.finish(res, &format!("passed={passed}/{total}"))
}

#[uniffi::export]
pub fn run_benchmarks() -> Result<BenchResult, FinancialError> {
    let trace = FnTrace::enter("financial_core::run_benchmarks", "ops=1000");
    let res = bench::run_benchmarks_impl();
    let summary = res
        .as_ref()
        .map(|b| format!("total_ms={} add_p50_us={}", b.total_bench_ms, b.add_p50_us))
        .unwrap_or_else(|_| "err".to_string());
    trace.finish(res, &summary)
}
