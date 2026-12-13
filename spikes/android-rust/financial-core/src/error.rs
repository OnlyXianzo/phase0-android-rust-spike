use rusqlite::ffi;

/// Typed errors exported across UniFFI to Kotlin.
///
/// Uses `#[uniffi(flat_error)]` so inner details serialize cleanly via `Display`.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FinancialError {
    #[error("Invalid input: {0}")]
    InvalidInput(String),
    #[error("Database is not open")]
    DatabaseNotOpen,
    #[error("Wrong encryption key or not a valid SQLCipher database: {0}")]
    WrongKeyOrNotADatabase(String),
    #[error("Transaction or record not found: {0}")]
    NotFound(String),
    #[error("Arithmetic overflow: {0}")]
    Overflow(String),
    #[error("Database error: {0}")]
    Database(String),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("Simulated rollback failure at step {step}: {reason}")]
    SimulatedFailure { step: u32, reason: String },
    #[error("Internal error: {0}")]
    Internal(String),
}

impl From<rusqlite::Error> for FinancialError {
    fn from(err: rusqlite::Error) -> Self {
        match &err {
            rusqlite::Error::SqliteFailure(sqlite_err, msg) => {
                if sqlite_err.code == ffi::ErrorCode::NotADatabase {
                    return FinancialError::WrongKeyOrNotADatabase(format!(
                        "code={} ext={} msg={}",
                        sqlite_err.extended_code,
                        sqlite_err.code as i32,
                        msg.as_deref()
                            .unwrap_or("file is encrypted or is not a database")
                    ));
                }
                FinancialError::Database(err.to_string())
            }
            rusqlite::Error::QueryReturnedNoRows => {
                FinancialError::NotFound("query returned no rows".to_string())
            }
            _ => FinancialError::Database(err.to_string()),
        }
    }
}

impl From<std::io::Error> for FinancialError {
    fn from(err: std::io::Error) -> Self {
        FinancialError::Io(err.to_string())
    }
}
