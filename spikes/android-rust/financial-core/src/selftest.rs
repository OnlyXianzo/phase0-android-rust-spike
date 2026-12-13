use std::sync::Arc;
use std::thread;

use parking_lot::Mutex;
use uuid::Uuid;

use crate::db::{
    OPENING_BALANCE_PAISE, check_file_encrypted, cleanup_db_files, open_standalone_sqlcipher,
    writable_work_dir,
};
use crate::error::FinancialError;
use crate::logging::{CorrScope, current_corr_id};
use crate::txn::{
    add_transaction_conn, compute_balance_from_rows, debug_add_transaction_force_fail_conn,
    delete_transaction_conn, get_audit_count_conn, list_transactions_conn, reset_all_conn,
    update_transaction_conn,
};

#[derive(Debug, Clone, uniffi::Record)]
pub struct TestResult {
    pub id: String,
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

const SELFTEST_KEY: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
const WRONG_KEY: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

pub fn run_rust_self_tests_impl() -> Result<Vec<TestResult>, FinancialError> {
    let work_dir = writable_work_dir();
    let db_path = work_dir.join(format!("phase0_rust_selftest_{}.db", Uuid::new_v4()));
    let path_str = db_path.to_string_lossy().to_string();
    let parent_corr = current_corr_id();

    let mut out = Vec::new();

    // 1. Header encryption check
    let mut conn = open_standalone_sqlcipher(&path_str, SELFTEST_KEY)?;
    let cipher_ver: String = conn
        .query_row("PRAGMA cipher_version;", [], |r| r.get(0))
        .unwrap_or_else(|_| "unknown".to_string());
    let (encrypted, magic) = check_file_encrypted(&path_str)?;
    out.push(TestResult {
        id: "rust_sqlcipher_header".to_string(),
        name: "Rust SQLCipher header != SQLite format 3".to_string(),
        passed: encrypted && cipher_ver != "unknown",
        detail: format!("encrypted={encrypted} magic={magic} cipher={cipher_ver}"),
    });

    // 2. Wrong key rejection on closed DB
    drop(conn);
    let wrong_res = open_standalone_sqlcipher(&path_str, WRONG_KEY);
    let wrong_ok = matches!(wrong_res, Err(FinancialError::WrongKeyOrNotADatabase(_)));
    out.push(TestResult {
        id: "rust_wrong_key".to_string(),
        name: "Rust rejects wrong SQLCipher key cleanly".to_string(),
        passed: wrong_ok,
        detail: format!("wrong_key_rejected={wrong_ok}"),
    });

    conn = open_standalone_sqlcipher(&path_str, SELFTEST_KEY)?;

    // 3. Exact paise math, CRUD, validation, overflow
    let math_res = (|| -> Result<String, FinancialError> {
        reset_all_conn(&mut conn)?;
        if compute_balance_from_rows(&conn)? != OPENING_BALANCE_PAISE {
            return Err(FinancialError::Internal("bad opening balance".to_string()));
        }
        let t1 = add_transaction_conn(&mut conn, 100_010, "a", "m1")?;
        let t2 = add_transaction_conn(&mut conn, 200_020, "b", "m2")?;
        let _t3 = add_transaction_conn(&mut conn, 1, "c", "m3")?;
        let sum1 = compute_balance_from_rows(&conn)?;
        if sum1 != 400_031 {
            return Err(FinancialError::Internal(format!(
                "expected 400031 got {sum1}"
            )));
        }

        let upd = update_transaction_conn(&mut conn, &t2.id, -10_000, "b-upd")?;
        if upd.amount_paise != -10_000 {
            return Err(FinancialError::Internal("update mismatch".to_string()));
        }
        delete_transaction_conn(&mut conn, &t1.id)?;

        reset_all_conn(&mut conn)?;
        for i in 0..10 {
            add_transaction_conn(&mut conn, 10, "ten-paise", &format!("dime-{i}"))?;
        }
        let sum10 = compute_balance_from_rows(&conn)?;
        if sum10 != 100_100 {
            return Err(FinancialError::Internal(format!(
                "expected 100100 got {sum10}"
            )));
        }

        let zero_err = add_transaction_conn(&mut conn, 0, "z", "kz");
        let empty_err = add_transaction_conn(&mut conn, 10, "   ", "ke");
        let long_err = add_transaction_conn(&mut conn, 10, &"a".repeat(201), "kl");
        let ovf_err = add_transaction_conn(&mut conn, i64::MAX, "ovf", "ko");
        let checks_ok = matches!(zero_err, Err(FinancialError::InvalidInput(_)))
            && matches!(empty_err, Err(FinancialError::InvalidInput(_)))
            && matches!(long_err, Err(FinancialError::InvalidInput(_)))
            && matches!(ovf_err, Err(FinancialError::Overflow(_)));
        if !checks_ok {
            return Err(FinancialError::Internal(
                "validation/overflow check failed".to_string(),
            ));
        }
        Ok(format!("sum1={sum1} sum10={sum10} validations=ok"))
    })();
    out.push(TestResult {
        id: "rust_crud_math".to_string(),
        name: "Rust exact paise math, CRUD & validation".to_string(),
        passed: math_res.is_ok(),
        detail: match math_res {
            Ok(d) => d,
            Err(e) => e.to_string(),
        },
    });

    // 4. Multi-step transaction rollback at steps 1, 2, 3
    let rb_res = (|| -> Result<String, FinancialError> {
        reset_all_conn(&mut conn)?;
        let before_bal = compute_balance_from_rows(&conn)?;
        let before_rows = list_transactions_conn(&conn)?.len();
        let before_audit = get_audit_count_conn(&conn)?;
        let before_cached: i64 = conn.query_row(
            "SELECT cached_balance_paise FROM account_state WHERE id = 1",
            [],
            |r| r.get(0),
        )?;

        for step in [1u32, 2u32, 3u32] {
            let err = debug_add_transaction_force_fail_conn(
                &mut conn,
                50_000,
                &format!("abort-step-{step}"),
                step,
            );
            if !matches!(err, Err(FinancialError::SimulatedFailure { .. })) {
                return Err(FinancialError::Internal(format!(
                    "expected SimulatedFailure at step {step}"
                )));
            }
            let bal = compute_balance_from_rows(&conn)?;
            let rows = list_transactions_conn(&conn)?.len();
            let audit = get_audit_count_conn(&conn)?;
            let cached: i64 = conn.query_row(
                "SELECT cached_balance_paise FROM account_state WHERE id = 1",
                [],
                |r| r.get(0),
            )?;
            if bal != before_bal
                || rows != before_rows
                || audit != before_audit
                || cached != before_cached
            {
                return Err(FinancialError::Internal(format!(
                    "partial state leaked on rollback step {step}"
                )));
            }
        }
        Ok(format!(
            "steps=1,2,3 rolled_back bal={before_bal} rows={before_rows}"
        ))
    })();
    out.push(TestResult {
        id: "rust_rollback_steps".to_string(),
        name: "Rust multi-step rollback at steps 1, 2, 3".to_string(),
        passed: rb_res.is_ok(),
        detail: match rb_res {
            Ok(d) => d,
            Err(e) => e.to_string(),
        },
    });

    // 5. 8-thread Rust concurrency
    reset_all_conn(&mut conn)?;
    let shared_conn = Arc::new(Mutex::new(conn));
    let mut handles = Vec::new();
    for t_idx in 0..8usize {
        let c = Arc::clone(&shared_conn);
        let thread_corr = format!("{parent_corr}-t{t_idx}");
        handles.push(thread::spawn(move || -> Result<(), FinancialError> {
            let _scope = CorrScope::enter(thread_corr);
            for i in 0..25usize {
                let mut guard = c.lock();
                add_transaction_conn(
                    &mut guard,
                    100,
                    &format!("rust-thread-{t_idx}-{i}"),
                    &format!("rthread-{t_idx}-{i}"),
                )?;
            }
            Ok(())
        }));
    }
    let mut thread_err: Option<String> = None;
    for h in handles {
        match h.join() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => thread_err = Some(e.to_string()),
            Err(_) => thread_err = Some("thread panicked".to_string()),
        }
    }
    let (conc_ok, conc_detail) = {
        let guard = shared_conn.lock();
        let bal = compute_balance_from_rows(&guard)?;
        let rows = list_transactions_conn(&guard)?.len();
        let ok = thread_err.is_none() && rows == 200 && bal == 120_000;
        let detail = if let Some(err) = thread_err {
            err
        } else {
            format!("threads=8 rows={rows} bal={bal}")
        };
        (ok, detail)
    };
    out.push(TestResult {
        id: "rust_concurrency_8t".to_string(),
        name: "Rust 8-thread concurrent adds (200 txns)".to_string(),
        passed: conc_ok,
        detail: conc_detail,
    });

    // 6. Duplicate idempotency_key 20x across 4 threads creates exactly 1 row
    {
        let mut guard = shared_conn.lock();
        reset_all_conn(&mut guard)?;
    }
    let mut idemp_handles = Vec::new();
    for t_idx in 0..4usize {
        let c = Arc::clone(&shared_conn);
        let thread_corr = format!("{parent_corr}-idemp-{t_idx}");
        idemp_handles.push(thread::spawn(
            move || -> Result<Vec<String>, FinancialError> {
                let _scope = CorrScope::enter(thread_corr);
                let mut ids = Vec::with_capacity(5);
                for _ in 0..5 {
                    let mut guard = c.lock();
                    let tx = add_transaction_conn(
                        &mut guard,
                        555,
                        "idempotent-20x",
                        "shared-idemp-key-20x",
                    )?;
                    ids.push(tx.id);
                }
                Ok(ids)
            },
        ));
    }
    let mut all_ids = Vec::new();
    let mut idemp_err: Option<String> = None;
    for h in idemp_handles {
        match h.join() {
            Ok(Ok(ids)) => all_ids.extend(ids),
            Ok(Err(e)) => idemp_err = Some(e.to_string()),
            Err(_) => idemp_err = Some("idemp thread panicked".to_string()),
        }
    }
    let (idemp_ok, idemp_detail) = {
        let guard = shared_conn.lock();
        let bal = compute_balance_from_rows(&guard)?;
        let rows = list_transactions_conn(&guard)?.len();
        let first_id = all_ids.first().cloned().unwrap_or_default();
        let same_id = !first_id.is_empty() && all_ids.iter().all(|id| id == &first_id);
        let ok =
            idemp_err.is_none() && all_ids.len() == 20 && same_id && rows == 1 && bal == 100_555;
        let detail = if let Some(err) = idemp_err {
            err
        } else {
            format!(
                "calls={} rows={rows} same_id={same_id} bal={bal}",
                all_ids.len()
            )
        };
        (ok, detail)
    };
    out.push(TestResult {
        id: "rust_idempotency_20x".to_string(),
        name: "Rust 20x duplicate idempotency_key dedupe".to_string(),
        passed: idemp_ok,
        detail: idemp_detail,
    });

    drop(shared_conn);
    cleanup_db_files(&db_path);
    Ok(out)
}
