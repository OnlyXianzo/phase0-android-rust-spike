uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum FinancialError {
    #[error("Invalid input: {0}")]
    InvalidInput(String),
    #[error("Internal error: {0}")]
    Internal(String),
}

#[uniffi::export]
pub fn ping(message: String) -> Result<String, FinancialError> {
    if message.trim().is_empty() {
        return Err(FinancialError::InvalidInput(
            "ping message cannot be empty".to_string(),
        ));
    }
    Ok(format!("pong:{message}:rust-ok"))
}

#[uniffi::export]
pub fn get_core_version() -> Result<String, FinancialError> {
    Ok(format!(
        "financial-core/{} (arch={})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ping_round_trip() {
        let res = ping("hello".to_string()).expect("ping should succeed");
        assert_eq!(res, "pong:hello:rust-ok");
    }

    #[test]
    fn ping_rejects_empty() {
        let err = ping("   ".to_string()).expect_err("empty ping should fail");
        assert!(matches!(err, FinancialError::InvalidInput(_)));
    }

    #[test]
    fn version_returns_crate_version() {
        let v = get_core_version().expect("version should succeed");
        assert!(v.contains("financial-core/0.1.0"));
    }
}
