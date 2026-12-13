use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde::Serialize;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::db::{cleanup_db_files, init_schema, open_standalone_sqlcipher, writable_work_dir};
use crate::error::FinancialError;
use crate::logging::QuietBenchScope;
use crate::txn::{
    add_transaction_conn, compute_balance_from_rows, list_transactions_conn, reset_all_conn,
};

const BENCH_OPS: usize = 1_000;
const BENCH_KEY: &str = "b1b2b3b4b5b60718293a4b5c6d7e8f90b1b2b3b4b5b60718293a4b5c6d7e8f90";

#[derive(Debug, Clone, Serialize, uniffi::Record)]
pub struct BenchResult {
    pub ops_count: u32,
    pub cold_open_sqlcipher_us: u64,
    pub cold_open_sqlite_plain_us: u64,
    pub sqlcipher_open_overhead_us: i64,
    pub add_p50_us: u64,
    pub add_p95_us: u64,
    pub add_p99_us: u64,
    pub list_p50_us: u64,
    pub list_p95_us: u64,
    pub list_p99_us: u64,
    pub balance_p50_us: u64,
    pub balance_p95_us: u64,
    pub balance_p99_us: u64,
    pub total_bench_ms: u64,
    #[serde(skip_serializing)]
    pub json_summary: String,
}

fn percentile_us(sorted: &[u64], pct: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() * pct).saturating_add(99) / 100)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    sorted[idx]
}

pub fn run_benchmarks_impl() -> Result<BenchResult, FinancialError> {
    let _quiet = QuietBenchScope::enter();
    let total_t0 = Instant::now();
    let work_dir = writable_work_dir();
    let uid = Uuid::new_v4();
    let plain_path = work_dir.join(format!("phase0_bench_plain_{uid}.db"));
    let cipher_path = work_dir.join(format!("phase0_bench_cipher_{uid}.db"));
    let plain_str = plain_path.to_string_lossy().to_string();
    let cipher_str = cipher_path.to_string_lossy().to_string();

    // Seed both DBs once, then close before timing cold open
    {
        let plain_seed = Connection::open(&plain_str)?;
        plain_seed.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        init_schema(&plain_seed)?;
        drop(plain_seed);

        let cipher_seed = open_standalone_sqlcipher(&cipher_str, BENCH_KEY)?;
        drop(cipher_seed);
    }

    // Measure plain SQLite cold open + read
    let t_plain = Instant::now();
    {
        let plain_conn = Connection::open(&plain_str)?;
        plain_conn.busy_timeout(Duration::from_millis(5_000))?;
        let _cnt: i64 =
            plain_conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;
        plain_conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
    }
    let cold_open_sqlite_plain_us = t_plain.elapsed().as_micros() as u64;

    // Measure encrypted SQLCipher cold open + PRAGMA key + read
    let t_cipher = Instant::now();
    let mut conn = {
        let c = Connection::open(&cipher_str)?;
        c.busy_timeout(Duration::from_millis(5_000))?;
        let pragma_key = Zeroizing::new(format!("PRAGMA key = \"x'{BENCH_KEY}'\";"));
        c.execute_batch(&pragma_key)?;
        let _cnt: i64 = c.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        c
    };
    let cold_open_sqlcipher_us = t_cipher.elapsed().as_micros() as u64;
    let sqlcipher_open_overhead_us =
        cold_open_sqlcipher_us as i64 - cold_open_sqlite_plain_us as i64;

    reset_all_conn(&mut conn)?;

    let mut add_lat = Vec::with_capacity(BENCH_OPS);
    for i in 0..BENCH_OPS {
        let t0 = Instant::now();
        add_transaction_conn(
            &mut conn,
            100 + (i as i64),
            &format!("bench-tx-{i}"),
            &format!("bench-idemp-{i}"),
        )?;
        add_lat.push(t0.elapsed().as_micros() as u64);
    }

    let mut bal_lat = Vec::with_capacity(BENCH_OPS);
    for _ in 0..BENCH_OPS {
        let t0 = Instant::now();
        let _b = compute_balance_from_rows(&conn)?;
        bal_lat.push(t0.elapsed().as_micros() as u64);
    }

    let mut list_lat = Vec::with_capacity(BENCH_OPS);
    for _ in 0..BENCH_OPS {
        let t0 = Instant::now();
        let rows = list_transactions_conn(&conn)?;
        std::hint::black_box(rows.len());
        list_lat.push(t0.elapsed().as_micros() as u64);
    }

    add_lat.sort_unstable();
    bal_lat.sort_unstable();
    list_lat.sort_unstable();

    let total_bench_ms = total_t0.elapsed().as_millis() as u64;

    let mut res = BenchResult {
        ops_count: BENCH_OPS as u32,
        cold_open_sqlcipher_us,
        cold_open_sqlite_plain_us,
        sqlcipher_open_overhead_us,
        add_p50_us: percentile_us(&add_lat, 50),
        add_p95_us: percentile_us(&add_lat, 95),
        add_p99_us: percentile_us(&add_lat, 99),
        list_p50_us: percentile_us(&list_lat, 50),
        list_p95_us: percentile_us(&list_lat, 95),
        list_p99_us: percentile_us(&list_lat, 99),
        balance_p50_us: percentile_us(&bal_lat, 50),
        balance_p95_us: percentile_us(&bal_lat, 95),
        balance_p99_us: percentile_us(&bal_lat, 99),
        total_bench_ms,
        json_summary: String::new(),
    };
    res.json_summary =
        serde_json::to_string(&res).map_err(|e| FinancialError::Internal(e.to_string()))?;

    drop(conn);
    cleanup_db_files(&plain_path);
    cleanup_db_files(&cipher_path);

    Ok(res)
}
