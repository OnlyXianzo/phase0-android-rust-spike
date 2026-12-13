use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;

use crate::db::OPENING_BALANCE_PAISE;
use crate::error::FinancialError;
use crate::logging::now_millis;

const MAX_DESCRIPTION_CHARS: usize = 200;

#[derive(Debug, Clone, uniffi::Record)]
pub struct Transaction {
    pub id: String,
    pub amount_paise: i64,
    pub description: String,
    pub idempotency_key: String,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

pub fn validate_amount_and_desc(
    amount_paise: i64,
    description: &str,
) -> Result<(), FinancialError> {
    if amount_paise == 0 {
        return Err(FinancialError::InvalidInput(
            "amount_paise cannot be zero".to_string(),
        ));
    }
    let trimmed = description.trim();
    if trimmed.is_empty() {
        return Err(FinancialError::InvalidInput(
            "description cannot be empty".to_string(),
        ));
    }
    let char_count = description.chars().count();
    if char_count > MAX_DESCRIPTION_CHARS {
        return Err(FinancialError::InvalidInput(format!(
            "description exceeds {MAX_DESCRIPTION_CHARS} chars (got {char_count})"
        )));
    }
    Ok(())
}

/// Computes balance strictly in Rust from stored `account_state.opening_balance_paise`
/// and every row in `transactions`, rejecting signed 64-bit integer overflow.
pub fn compute_balance_from_rows(conn: &Connection) -> Result<i64, FinancialError> {
    tracing::debug!(
        fn_target = "financial_core::compute_balance_from_rows",
        event_kind = "STEP",
        sql = "SELECT opening_balance_paise FROM account_state WHERE id = 1; SELECT amount_paise FROM transactions;"
    );
    let opening: i64 = conn.query_row(
        "SELECT opening_balance_paise FROM account_state WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare("SELECT amount_paise FROM transactions")?;
    let mut rows = stmt.query([])?;
    let mut total = opening;
    let mut row_count: usize = 0;
    while let Some(row) = rows.next()? {
        let amt: i64 = row.get(0)?;
        total = total.checked_add(amt).ok_or_else(|| {
            FinancialError::Overflow(format!("balance overflow summing row amount {amt}"))
        })?;
        row_count += 1;
    }
    tracing::debug!(
        fn_target = "financial_core::compute_balance_from_rows",
        event_kind = "STEP",
        rows_scanned = row_count,
        balance_paise = total
    );
    Ok(total)
}

fn fetch_by_idempotency_key(
    conn: &Connection,
    idempotency_key: &str,
) -> Result<Option<Transaction>, FinancialError> {
    let mut stmt = conn.prepare(
        "SELECT id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms
         FROM transactions WHERE idempotency_key = ?1",
    )?;
    let existing = stmt
        .query_row(params![idempotency_key], |row| {
            Ok(Transaction {
                id: row.get(0)?,
                amount_paise: row.get(1)?,
                description: row.get(2)?,
                idempotency_key: row.get(3)?,
                created_at_ms: row.get(4)?,
                updated_at_ms: row.get(5)?,
            })
        })
        .optional()?;
    Ok(existing)
}

pub fn add_transaction_conn(
    conn: &mut Connection,
    amount_paise: i64,
    description: &str,
    idempotency_key: &str,
) -> Result<Transaction, FinancialError> {
    validate_amount_and_desc(amount_paise, description)?;
    if idempotency_key.trim().is_empty() {
        return Err(FinancialError::InvalidInput(
            "idempotency_key cannot be empty".to_string(),
        ));
    }

    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        step = "BEGIN TRANSACTION"
    );
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if let Some(existing) = fetch_by_idempotency_key(&tx, idempotency_key)? {
        tracing::debug!(
            fn_target = "financial_core::add_transaction",
            event_kind = "STEP",
            idempotency_hit = true,
            tx_id = %existing.id
        );
        tx.commit()?;
        return Ok(existing);
    }

    let current_balance = compute_balance_from_rows(&tx)?;
    let new_balance = current_balance.checked_add(amount_paise).ok_or_else(|| {
        FinancialError::Overflow(format!(
            "balance overflow: {current_balance} + {amount_paise}"
        ))
    })?;

    let id = Uuid::new_v4().to_string();
    let now = now_millis() as i64;
    let desc_trimmed = description.trim().to_string();

    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        sql = "INSERT INTO transactions (id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
    );
    let inserted = tx.execute(
        "INSERT INTO transactions
         (id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, amount_paise, desc_trimmed, idempotency_key, now, now],
    )?;
    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        step = "INSERT ok",
        rows_affected = inserted
    );

    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        sql = "UPDATE account_state SET cached_balance_paise = ?1, updated_at_ms = ?2 WHERE id = 1"
    );
    let updated = tx.execute(
        "UPDATE account_state SET cached_balance_paise = ?1, updated_at_ms = ?2 WHERE id = 1",
        params![new_balance, now],
    )?;

    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        sql = "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms) VALUES ('ADD', ?1, ?2, ?3)",
        account_rows = updated
    );
    tx.execute(
        "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms)
         VALUES ('ADD', ?1, ?2, ?3)",
        params![id, amount_paise, now],
    )?;

    tx.commit()?;
    tracing::debug!(
        fn_target = "financial_core::add_transaction",
        event_kind = "STEP",
        step = "COMMIT",
        new_balance_paise = new_balance
    );

    Ok(Transaction {
        id,
        amount_paise,
        description: desc_trimmed,
        idempotency_key: idempotency_key.to_string(),
        created_at_ms: now,
        updated_at_ms: now,
    })
}

pub fn update_transaction_conn(
    conn: &mut Connection,
    id: &str,
    amount_paise: i64,
    description: &str,
) -> Result<Transaction, FinancialError> {
    if id.trim().is_empty() {
        return Err(FinancialError::InvalidInput(
            "transaction id cannot be empty".to_string(),
        ));
    }
    validate_amount_and_desc(amount_paise, description)?;

    tracing::debug!(
        fn_target = "financial_core::update_transaction",
        event_kind = "STEP",
        step = "BEGIN TRANSACTION"
    );
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let existing: Transaction = tx
        .query_row(
            "SELECT id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms
             FROM transactions WHERE id = ?1",
            params![id],
            |row| {
                Ok(Transaction {
                    id: row.get(0)?,
                    amount_paise: row.get(1)?,
                    description: row.get(2)?,
                    idempotency_key: row.get(3)?,
                    created_at_ms: row.get(4)?,
                    updated_at_ms: row.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| FinancialError::NotFound(format!("transaction id={id}")))?;

    let current_balance = compute_balance_from_rows(&tx)?;
    let balance_i128 =
        i128::from(current_balance) - i128::from(existing.amount_paise) + i128::from(amount_paise);
    let new_balance = i64::try_from(balance_i128)
        .map_err(|_| FinancialError::Overflow(format!("balance overflow updating tx id={id}")))?;
    let delta_i128 = i128::from(amount_paise) - i128::from(existing.amount_paise);
    let delta = i64::try_from(delta_i128).unwrap_or(0);

    let now = now_millis() as i64;
    let desc_trimmed = description.trim().to_string();

    tracing::debug!(
        fn_target = "financial_core::update_transaction",
        event_kind = "STEP",
        sql = "UPDATE transactions SET amount_paise = ?1, description = ?2, updated_at_ms = ?3 WHERE id = ?4"
    );
    let rows_affected = tx.execute(
        "UPDATE transactions
         SET amount_paise = ?1, description = ?2, updated_at_ms = ?3
         WHERE id = ?4",
        params![amount_paise, desc_trimmed, now, id],
    )?;

    tx.execute(
        "UPDATE account_state SET cached_balance_paise = ?1, updated_at_ms = ?2 WHERE id = 1",
        params![new_balance, now],
    )?;
    tx.execute(
        "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms)
         VALUES ('UPDATE', ?1, ?2, ?3)",
        params![id, delta, now],
    )?;

    tx.commit()?;
    tracing::debug!(
        fn_target = "financial_core::update_transaction",
        event_kind = "STEP",
        step = "COMMIT",
        rows_affected = rows_affected,
        new_balance_paise = new_balance
    );

    Ok(Transaction {
        id: existing.id,
        amount_paise,
        description: desc_trimmed,
        idempotency_key: existing.idempotency_key,
        created_at_ms: existing.created_at_ms,
        updated_at_ms: now,
    })
}

pub fn delete_transaction_conn(conn: &mut Connection, id: &str) -> Result<(), FinancialError> {
    if id.trim().is_empty() {
        return Err(FinancialError::InvalidInput(
            "transaction id cannot be empty".to_string(),
        ));
    }

    tracing::debug!(
        fn_target = "financial_core::delete_transaction",
        event_kind = "STEP",
        step = "BEGIN TRANSACTION"
    );
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let old_amount: i64 = tx
        .query_row(
            "SELECT amount_paise FROM transactions WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| FinancialError::NotFound(format!("transaction id={id}")))?;

    let current_balance = compute_balance_from_rows(&tx)?;
    let new_balance = current_balance
        .checked_sub(old_amount)
        .ok_or_else(|| FinancialError::Overflow(format!("balance overflow deleting tx id={id}")))?;

    tracing::debug!(
        fn_target = "financial_core::delete_transaction",
        event_kind = "STEP",
        sql = "DELETE FROM transactions WHERE id = ?1"
    );
    let rows_affected = tx.execute("DELETE FROM transactions WHERE id = ?1", params![id])?;

    let now = now_millis() as i64;
    tx.execute(
        "UPDATE account_state SET cached_balance_paise = ?1, updated_at_ms = ?2 WHERE id = 1",
        params![new_balance, now],
    )?;
    let audit_delta = old_amount.checked_neg().unwrap_or(0);
    tx.execute(
        "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms)
         VALUES ('DELETE', ?1, ?2, ?3)",
        params![id, audit_delta, now],
    )?;

    tx.commit()?;
    tracing::debug!(
        fn_target = "financial_core::delete_transaction",
        event_kind = "STEP",
        step = "COMMIT",
        rows_affected = rows_affected,
        new_balance_paise = new_balance
    );
    Ok(())
}

pub fn list_transactions_conn(conn: &Connection) -> Result<Vec<Transaction>, FinancialError> {
    tracing::debug!(
        fn_target = "financial_core::list_transactions",
        event_kind = "STEP",
        sql = "SELECT id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms FROM transactions ORDER BY created_at_ms DESC, rowid DESC"
    );
    let mut stmt = conn.prepare(
        "SELECT id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms
         FROM transactions ORDER BY created_at_ms DESC, rowid DESC",
    )?;
    let iter = stmt.query_map([], |row| {
        Ok(Transaction {
            id: row.get(0)?,
            amount_paise: row.get(1)?,
            description: row.get(2)?,
            idempotency_key: row.get(3)?,
            created_at_ms: row.get(4)?,
            updated_at_ms: row.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for item in iter {
        out.push(item?);
    }
    tracing::debug!(
        fn_target = "financial_core::list_transactions",
        event_kind = "STEP",
        rows_returned = out.len()
    );
    Ok(out)
}

pub fn reset_all_conn(conn: &mut Connection) -> Result<(), FinancialError> {
    tracing::debug!(
        fn_target = "financial_core::reset_all",
        event_kind = "STEP",
        step = "BEGIN TRANSACTION"
    );
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let deleted_txns = tx.execute("DELETE FROM transactions", [])?;
    let deleted_audits = tx.execute("DELETE FROM audit_log", [])?;
    let now = now_millis() as i64;
    tx.execute(
        "INSERT OR REPLACE INTO account_state
         (id, opening_balance_paise, cached_balance_paise, updated_at_ms)
         VALUES (1, ?1, ?1, ?2)",
        params![OPENING_BALANCE_PAISE, now],
    )?;
    tx.execute(
        "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms)
         VALUES ('RESET', NULL, ?1, ?2)",
        params![OPENING_BALANCE_PAISE, now],
    )?;
    tx.commit()?;
    tracing::debug!(
        fn_target = "financial_core::reset_all",
        event_kind = "STEP",
        step = "COMMIT",
        deleted_txns = deleted_txns,
        deleted_audits = deleted_audits,
        opening_balance_paise = OPENING_BALANCE_PAISE
    );
    Ok(())
}

pub fn get_audit_count_conn(conn: &Connection) -> Result<i64, FinancialError> {
    let count: i64 = conn.query_row("SELECT count(*) FROM audit_log", [], |r| r.get(0))?;
    Ok(count)
}

/// Multi-step write (insert txn + update account balance + insert audit row) inside one
/// SQLite transaction that aborts at `fail_after_step` to prove complete rollback.
pub fn debug_add_transaction_force_fail_conn(
    conn: &mut Connection,
    amount_paise: i64,
    description: &str,
    fail_after_step: u32,
) -> Result<(), FinancialError> {
    validate_amount_and_desc(amount_paise, description)?;
    let now = now_millis() as i64;
    let id = Uuid::new_v4().to_string();
    let idemp = format!("force-fail-{id}");
    let desc_trimmed = description.trim().to_string();

    tracing::debug!(
        fn_target = "financial_core::debug_add_transaction_force_fail",
        event_kind = "STEP",
        step = "BEGIN TRANSACTION",
        fail_after_step = fail_after_step
    );
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

    if fail_after_step == 0 {
        tracing::warn!(
            fn_target = "financial_core::debug_add_transaction_force_fail",
            event_kind = "STEP",
            step = "ROLLBACK",
            abort_at = 0
        );
        return Err(FinancialError::SimulatedFailure {
            step: 0,
            reason: "forced abort before step 1".to_string(),
        });
    }

    let current_balance = compute_balance_from_rows(&tx)?;
    let new_balance = current_balance.checked_add(amount_paise).ok_or_else(|| {
        FinancialError::Overflow(format!(
            "balance overflow: {current_balance} + {amount_paise}"
        ))
    })?;

    tx.execute(
        "INSERT INTO transactions
         (id, amount_paise, description, idempotency_key, created_at_ms, updated_at_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, amount_paise, desc_trimmed, idemp, now, now],
    )?;
    tracing::debug!(
        fn_target = "financial_core::debug_add_transaction_force_fail",
        event_kind = "STEP",
        step = "STEP 1 INSERT transactions ok"
    );
    if fail_after_step == 1 {
        tracing::warn!(
            fn_target = "financial_core::debug_add_transaction_force_fail",
            event_kind = "STEP",
            step = "ROLLBACK",
            abort_at = 1
        );
        return Err(FinancialError::SimulatedFailure {
            step: 1,
            reason: "forced abort after step 1 (insert txn)".to_string(),
        });
    }

    tx.execute(
        "UPDATE account_state SET cached_balance_paise = ?1, updated_at_ms = ?2 WHERE id = 1",
        params![new_balance, now],
    )?;
    tracing::debug!(
        fn_target = "financial_core::debug_add_transaction_force_fail",
        event_kind = "STEP",
        step = "STEP 2 UPDATE account_state ok"
    );
    if fail_after_step == 2 {
        tracing::warn!(
            fn_target = "financial_core::debug_add_transaction_force_fail",
            event_kind = "STEP",
            step = "ROLLBACK",
            abort_at = 2
        );
        return Err(FinancialError::SimulatedFailure {
            step: 2,
            reason: "forced abort after step 2 (update balance)".to_string(),
        });
    }

    tx.execute(
        "INSERT INTO audit_log (action, tx_id, delta_paise, created_at_ms)
         VALUES ('FORCE_FAIL_TEST', ?1, ?2, ?3)",
        params![id, amount_paise, now],
    )?;
    tracing::debug!(
        fn_target = "financial_core::debug_add_transaction_force_fail",
        event_kind = "STEP",
        step = "STEP 3 INSERT audit_log ok"
    );
    tracing::warn!(
        fn_target = "financial_core::debug_add_transaction_force_fail",
        event_kind = "STEP",
        step = "ROLLBACK",
        abort_at = fail_after_step
    );
    Err(FinancialError::SimulatedFailure {
        step: fail_after_step,
        reason: "forced abort after step 3 (audit row) before commit".to_string(),
    })
}
