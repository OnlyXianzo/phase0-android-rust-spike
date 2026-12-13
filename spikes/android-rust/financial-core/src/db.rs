use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use parking_lot::{Mutex, MutexGuard};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::error::FinancialError;
use crate::logging::now_millis;

/// Opening balance restored on fresh DB init and `reset_all()`: ₹1,000.00 = 100,000 paise.
pub const OPENING_BALANCE_PAISE: i64 = 100_000;

pub struct DbState {
    pub conn: Connection,
    pub path: String,
}

/// Returns the writable parent directory of the active DB (app-private on Android),
/// falling back to `std::env::temp_dir()` on host when no DB is open.
pub fn writable_work_dir() -> PathBuf {
    let guard = DB_STATE.lock();
    if let Some(state) = guard.as_ref()
        && let Some(parent) = Path::new(&state.path).parent()
        && !parent.as_os_str().is_empty()
    {
        return parent.to_path_buf();
    }
    std::env::temp_dir()
}

pub fn cleanup_db_files(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(format!("{}-wal", path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", path.display()));
}

/// Opens a standalone encrypted SQLCipher connection (used by self-tests & benchmarks).
pub fn open_standalone_sqlcipher(path: &str, key_hex: &str) -> Result<Connection, FinancialError> {
    validate_raw_hex_key(key_hex)?;
    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(5_000))?;
    let pragma_key_sql = Zeroizing::new(format!("PRAGMA key = \"x'{key_hex}'\";"));
    conn.execute_batch(&pragma_key_sql)?;
    let _count: i64 = conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;\
         PRAGMA synchronous = NORMAL;\
         PRAGMA foreign_keys = ON;",
    )?;
    init_schema(&conn)?;
    Ok(conn)
}

static DB_STATE: Lazy<Mutex<Option<DbState>>> = Lazy::new(|| Mutex::new(None));

/// Acquires the global DB mutex while recording lock wait time in microseconds.
pub fn lock_db<'a>(caller: &str) -> DbLockGuard<'a> {
    let t0 = Instant::now();
    let guard = DB_STATE.lock();
    let wait_us = t0.elapsed().as_micros() as u64;
    tracing::debug!(
        fn_target = caller,
        event_kind = "STEP",
        lock = "acquired",
        wait_us = wait_us
    );
    DbLockGuard {
        guard,
        caller: caller.to_string(),
        acquired_at: Instant::now(),
    }
}

pub struct DbLockGuard<'a> {
    guard: MutexGuard<'a, Option<DbState>>,
    caller: String,
    acquired_at: Instant,
}

impl<'a> DbLockGuard<'a> {
    pub fn state_mut(&mut self) -> Result<&mut DbState, FinancialError> {
        self.guard.as_mut().ok_or(FinancialError::DatabaseNotOpen)
    }

    pub fn set(&mut self, state: Option<DbState>) {
        *self.guard = state;
    }
}

impl Drop for DbLockGuard<'_> {
    fn drop(&mut self) {
        let held_us = self.acquired_at.elapsed().as_micros() as u64;
        tracing::debug!(
            fn_target = %self.caller,
            event_kind = "STEP",
            lock = "released",
            held_us = held_us
        );
    }
}

/// Returns non-reversible fingerprint (`sha256_prefix` + byte length) for safe logging.
pub fn key_fingerprint(key_hex: &str) -> (usize, String) {
    let digest = Sha256::digest(key_hex.as_bytes());
    let full = hex::encode(digest.as_slice());
    (key_hex.len(), full[..12].to_string())
}

fn validate_raw_hex_key(key_hex: &str) -> Result<(), FinancialError> {
    if key_hex.len() != 64 || !key_hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(FinancialError::InvalidInput(format!(
            "DB key must be 64 hex chars (32 bytes); got len={}",
            key_hex.len()
        )));
    }
    Ok(())
}

/// Opens the SQLCipher database at `path`, applies raw 256-bit `PRAGMA key`, verifies decryption
/// with `SELECT count(*) FROM sqlite_master;`, initializes WAL + schema, and stores the handle.
pub fn open_db_impl(path: &str, key_hex: &str) -> Result<(), FinancialError> {
    if path.trim().is_empty() {
        return Err(FinancialError::InvalidInput(
            "database path cannot be empty".to_string(),
        ));
    }
    validate_raw_hex_key(key_hex)?;

    let (klen, kfp) = key_fingerprint(key_hex);
    tracing::debug!(
        fn_target = "financial_core::open_db",
        event_kind = "STEP",
        path = path,
        key_len = klen,
        key_fp = %kfp
    );

    if let Some(parent) = Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }

    let mut lock = lock_db("financial_core::open_db");
    // Close any prior handle cleanly before opening/re-opening.
    lock.set(None);

    let conn = Connection::open(path)?;
    conn.busy_timeout(Duration::from_millis(5_000))?;

    tracing::debug!(
        fn_target = "financial_core::open_db",
        event_kind = "STEP",
        sql = "PRAGMA key = \"x'<REDACTED_64_HEX>'\";"
    );
    let pragma_key_sql = Zeroizing::new(format!("PRAGMA key = \"x'{key_hex}'\";"));
    conn.execute_batch(&pragma_key_sql)?;

    tracing::debug!(
        fn_target = "financial_core::open_db",
        event_kind = "STEP",
        sql = "SELECT count(*) FROM sqlite_master;"
    );
    let table_count: i64 =
        conn.query_row("SELECT count(*) FROM sqlite_master;", [], |r| r.get(0))?;

    let cipher_ver: String = conn
        .query_row("PRAGMA cipher_version;", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".to_string());

    tracing::debug!(
        fn_target = "financial_core::open_db",
        event_kind = "STEP",
        sql = "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        table_count = table_count,
        cipher_version = %cipher_ver
    );
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;\
         PRAGMA synchronous = NORMAL;\
         PRAGMA foreign_keys = ON;",
    )?;

    init_schema(&conn)?;

    lock.set(Some(DbState {
        conn,
        path: path.to_string(),
    }));
    Ok(())
}

pub fn close_db_impl() -> Result<(), FinancialError> {
    let mut lock = lock_db("financial_core::close_db");
    if let Some(state) = lock.guard.take() {
        let _ = state.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        drop(state.conn);
        tracing::debug!(
            fn_target = "financial_core::close_db",
            event_kind = "STEP",
            status = "closed"
        );
    } else {
        tracing::debug!(
            fn_target = "financial_core::close_db",
            event_kind = "STEP",
            status = "already_closed"
        );
    }
    Ok(())
}

pub fn init_schema(conn: &Connection) -> Result<(), FinancialError> {
    let now = now_millis() as i64;
    tracing::debug!(
        fn_target = "financial_core::init_schema",
        event_kind = "STEP",
        sql = "CREATE TABLE IF NOT EXISTS account_state / transactions / audit_log"
    );
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS account_state (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            opening_balance_paise INTEGER NOT NULL,
            cached_balance_paise INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS transactions (
            id TEXT PRIMARY KEY,
            amount_paise INTEGER NOT NULL,
            description TEXT NOT NULL,
            idempotency_key TEXT NOT NULL UNIQUE,
            created_at_ms INTEGER NOT NULL,
            updated_at_ms INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_transactions_created
            ON transactions(created_at_ms DESC);
        CREATE TABLE IF NOT EXISTS audit_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            action TEXT NOT NULL,
            tx_id TEXT,
            delta_paise INTEGER NOT NULL,
            created_at_ms INTEGER NOT NULL
        );",
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO account_state (id, opening_balance_paise, cached_balance_paise, updated_at_ms)
         VALUES (1, ?1, ?1, ?2)",
        rusqlite::params![OPENING_BALANCE_PAISE, now],
    )?;
    Ok(())
}

/// Checks the on-disk DB header bytes `[0..16]` to verify it is NOT plaintext `"SQLite format 3\0"`.
pub fn check_file_encrypted(path: &str) -> Result<(bool, String), FinancialError> {
    let mut f = File::open(path)?;
    let mut header = [0u8; 16];
    let n = f.read(&mut header)?;
    if n < 16 {
        return Err(FinancialError::Io(format!(
            "DB file too short ({n} bytes) at {path}"
        )));
    }
    let plaintext_magic = b"SQLite format 3\0";
    let is_encrypted = &header != plaintext_magic;
    let hex_prefix = hex::encode(&header[..8]);
    tracing::debug!(
        fn_target = "financial_core::check_file_encrypted",
        event_kind = "STEP",
        is_encrypted = is_encrypted,
        magic_hex_prefix = %hex_prefix
    );
    Ok((is_encrypted, hex_prefix))
}
