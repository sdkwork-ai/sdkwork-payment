//! PostgreSQL coverage for the reconciliation executor persistence.
//!
//! These tests execute the shipped baseline DDL and every shipped migration in
//! an isolated schema, then drive the real claim/scan/finalize statements:
//!
//! * a queued run is claimed with `FOR UPDATE SKIP LOCKED` and flips to
//!   `running`; a terminal run is not claimable again;
//! * the attempt scan is bounded by the run period/provider/account and returns
//!   keyset pages;
//! * finalization persists the counters, terminal status, and mismatch rows in
//!   one transaction, alongside the admin audit record;
//! * a provider failure finalizes `failed` with a bounded reason.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use sdkwork_payment_repository_sqlx::{
    claim_reconciliation_run_postgres, fail_reconciliation_run_postgres,
    finalize_reconciliation_run_postgres, list_reconciliation_mismatches_postgres,
    load_reconciliation_attempt_page_postgres, load_reconciliation_run_postgres, AdminAuditEvent,
    ReconciliationClaimOutcome, RECONCILIATION_RUN_STALE_AFTER_SECONDS,
};
use sdkwork_payment_service::{
    ReconciliationExecution, ReconciliationMismatch, ReconciliationMismatchKind,
    ReconciliationRunStatus, RECONCILIATION_FAILURE_REASON_MAX_CHARS,
};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Row;
use std::path::{Path, PathBuf};

fn test_database_url() -> Option<String> {
    std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()
}

fn migration_up_scripts() -> Vec<(String, String)> {
    let migration_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("database")
        .join("migrations")
        .join("postgres");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&migration_dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", migration_dir.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".up.sql"))
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let name = path
                .file_name()
                .expect("migration file name")
                .to_string_lossy()
                .into_owned();
            let sql = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
            (name, sql)
        })
        .collect()
}

async fn reconciliation_pool(label: &str) -> Option<PgPool> {
    let base = test_database_url()?;
    let schema = format!("payment_reconciliation_{}_{}", std::process::id(), label);
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .after_connect({
            let schema = schema.clone();
            move |connection, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    sqlx::query(sqlx::AssertSqlSafe(format!(
                        "SET search_path TO {schema}, public"
                    )))
                    .execute(connection)
                    .await?;
                    Ok(())
                })
            }
        })
        .connect(&base)
        .await
        .expect("connect test postgres");

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE"
    )))
    .execute(&pool)
    .await
    .expect("drop stale schema");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&pool)
        .await
        .expect("create schema");

    sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
        "../../../database/ddl/baseline/postgres/0001_payment_baseline.sql"
    )))
    .execute(&pool)
    .await
    .expect("apply payment baseline");

    for (name, sql) in migration_up_scripts() {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("apply migration {name}: {error}"));
    }
    Some(pool)
}

async fn seed_run(pool: &PgPool, run_id: &str, run_no: &str, status: &str) {
    sqlx::query(
        "INSERT INTO commerce_payment_reconciliation_run \
         (id, tenant_id, organization_id, run_no, provider_code, provider_account_id, \
          reconciliation_type, period_start, period_end, status, currency_code, \
          idempotency_key, created_at, updated_at) \
         VALUES (CAST($1 AS TEXT), 'tenant-1', '0', CAST($2 AS TEXT), 'stripe', 'acc-1', \
                 'manual', CAST('2026-01-01T00:00:00Z' AS TIMESTAMPTZ), \
                 CAST('2026-01-02T00:00:00Z' AS TIMESTAMPTZ), $3, 'USD', \
                 CAST('recon-idem-1' AS TEXT), NOW(), NOW())",
    )
    .bind(run_id)
    .bind(run_no)
    .bind(status)
    .execute(pool)
    .await
    .expect("seed reconciliation run");
}

async fn seed_attempt(
    pool: &PgPool,
    attempt_id: &str,
    out_trade_no: &str,
    status: &str,
    amount: &str,
    provider_transaction_id: Option<&str>,
) {
    sqlx::query(
        "INSERT INTO commerce_payment_attempt \
         (id, tenant_id, organization_id, owner_user_id, payment_intent_id, order_id, \
          payment_method, provider_code, out_trade_no, amount, currency_code, status, \
          provider_transaction_id, callback_payload, idempotency_key, created_at, updated_at) \
         VALUES (CAST($1 AS TEXT), 'tenant-1', '0', 'user-1', 'intent-1', 'order-1', \
                 'stripe_card', 'stripe', CAST($2 AS TEXT), CAST($3 AS NUMERIC), 'USD', $4, \
                 $5, CAST('{\"providerAccountId\":\"acc-1\"}' AS JSONB), \
                 CAST($1 AS TEXT), CAST('2026-01-01T12:00:00Z' AS TIMESTAMPTZ), NOW())",
    )
    .bind(attempt_id)
    .bind(out_trade_no)
    .bind(amount)
    .bind(status)
    .bind(provider_transaction_id)
    .execute(pool)
    .await
    .expect("seed payment attempt");
}

fn amount_mismatch() -> ReconciliationMismatch {
    ReconciliationMismatch {
        payment_intent_id: "intent-1".to_owned(),
        payment_attempt_id: "attempt-2".to_owned(),
        provider_code: "stripe".to_owned(),
        provider_transaction_id: Some("pi_2".to_owned()),
        out_trade_no: Some("trade-2".to_owned()),
        mismatch_kind: ReconciliationMismatchKind::Amount,
        local_status: "succeeded".to_owned(),
        provider_status: Some("succeeded".to_owned()),
        local_amount_minor: 2_000,
        provider_amount_minor: Some(2_500),
        currency_code: "USD".to_owned(),
    }
}

#[tokio::test]
async fn claim_scan_and_finalize_persist_counters_mismatches_and_audit() {
    let Some(pool) = reconciliation_pool("round_trip").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_run(&pool, "run-1", "RUN-1", "queued").await;
    seed_attempt(
        &pool,
        "attempt-1",
        "trade-1",
        "succeeded",
        "1000",
        Some("pi_1"),
    )
    .await;
    seed_attempt(
        &pool,
        "attempt-2",
        "trade-2",
        "succeeded",
        "2000",
        Some("pi_2"),
    )
    .await;

    let claimed = match claim_reconciliation_run_postgres(
        &pool,
        "tenant-1",
        Some("0"),
        "run-1",
        RECONCILIATION_RUN_STALE_AFTER_SECONDS,
    )
    .await
    .expect("claim run")
    {
        ReconciliationClaimOutcome::Claimed(claimed) => claimed,
        other => panic!("expected a claimed run, got {other:?}"),
    };
    assert_eq!(claimed.run_no, "RUN-1");
    let running = load_reconciliation_run_postgres(&pool, "tenant-1", Some("0"), "run-1")
        .await
        .expect("load running run")
        .expect("run exists");
    assert_eq!(running.status, "running");
    assert!(running.started_at.is_some(), "claim must set started_at");

    let page = load_reconciliation_attempt_page_postgres(
        &pool,
        "tenant-1",
        Some("0"),
        "stripe",
        Some("acc-1"),
        &claimed.period_start,
        &claimed.period_end,
        None,
        100,
    )
    .await
    .expect("scan attempts");
    assert_eq!(
        page.attempts.len(),
        2,
        "both seeded attempts belong to the run"
    );
    assert_eq!(page.attempts[0].attempt_id, "attempt-1");
    assert_eq!(page.attempts[0].amount_minor, 1_000);
    assert_eq!(page.attempts[0].currency_code, "USD");
    assert_eq!(page.next_cursor, None, "a short page ends the scan");

    let execution = ReconciliationExecution {
        attempts_scanned: 2,
        attempts_compared: 2,
        matched_count: 1,
        mismatched_count: 1,
        unmatched_count: 0,
        total_difference_amount_minor: 500,
        mismatches: vec![amount_mismatch()],
        failure_reason: None,
        bound_exceeded: false,
    };
    let audit = AdminAuditEvent {
        tenant_id: "tenant-1",
        organization_id: Some("0"),
        actor_user_id: "operator-1",
        action: "reconciliation_run.execute",
        resource_type: "reconciliation_run",
        resource_id: "run-1",
        request_no: Some("req-1"),
        detail: serde_json::json!({ "status": "succeeded" }),
    };
    let status = finalize_reconciliation_run_postgres(&pool, &claimed, &execution, Some(&audit))
        .await
        .expect("finalize run");
    assert_eq!(status, ReconciliationRunStatus::Succeeded);

    let finished = load_reconciliation_run_postgres(&pool, "tenant-1", Some("0"), "run-1")
        .await
        .expect("load finished run")
        .expect("run exists");
    assert_eq!(finished.status, "succeeded");
    assert_eq!(finished.matched_count, 1);
    assert_eq!(finished.mismatched_count, 1);
    assert_eq!(finished.unmatched_count, 0);
    assert_eq!(finished.total_difference_amount, "500");
    assert!(finished.finished_at.is_some());
    assert_eq!(finished.failure_reason, None);

    let mismatches = list_reconciliation_mismatches_postgres(&pool, "tenant-1", Some("0"), "run-1")
        .await
        .expect("list mismatches");
    assert_eq!(mismatches.len(), 1);
    assert_eq!(mismatches[0].mismatch_kind, "amount");
    assert_eq!(
        mismatches[0].payment_attempt_id.as_deref(),
        Some("attempt-2")
    );
    assert_eq!(mismatches[0].local_amount, "2000");
    assert_eq!(mismatches[0].provider_amount.as_deref(), Some("2500"));
    assert_eq!(mismatches[0].currency_code, "USD");

    let audit_row = sqlx::query(
        "SELECT action, resource_id FROM commerce_payment_admin_audit_log \
         WHERE tenant_id = 'tenant-1' AND resource_id = 'run-1' LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("audit row");
    assert_eq!(
        audit_row.get::<String, _>("action"),
        "reconciliation_run.execute"
    );
    assert_eq!(audit_row.get::<String, _>("resource_id"), "run-1");

    // A terminal run is never claimable again.
    let second_claim = claim_reconciliation_run_postgres(
        &pool,
        "tenant-1",
        Some("0"),
        "run-1",
        RECONCILIATION_RUN_STALE_AFTER_SECONDS,
    )
    .await
    .expect("second claim");
    assert!(matches!(
        second_claim,
        ReconciliationClaimOutcome::NotExecutable { status } if status == "succeeded"
    ));
}

#[tokio::test]
async fn provider_failure_finalizes_failed_with_a_bounded_reason() {
    let Some(pool) = reconciliation_pool("provider_failure").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_run(&pool, "run-2", "RUN-2", "queued").await;
    let claimed = match claim_reconciliation_run_postgres(
        &pool,
        "tenant-1",
        Some("0"),
        "run-2",
        RECONCILIATION_RUN_STALE_AFTER_SECONDS,
    )
    .await
    .expect("claim run")
    {
        ReconciliationClaimOutcome::Claimed(claimed) => claimed,
        other => panic!("expected a claimed run, got {other:?}"),
    };
    let execution = ReconciliationExecution {
        attempts_scanned: 1,
        attempts_compared: 1,
        matched_count: 0,
        mismatched_count: 0,
        unmatched_count: 0,
        total_difference_amount_minor: 0,
        mismatches: Vec::new(),
        failure_reason: Some("payment provider query failed: HTTP 503".to_owned()),
        bound_exceeded: false,
    };
    let status = finalize_reconciliation_run_postgres(&pool, &claimed, &execution, None)
        .await
        .expect("finalize failed run");
    assert_eq!(status, ReconciliationRunStatus::Failed);

    let run = load_reconciliation_run_postgres(&pool, "tenant-1", Some("0"), "run-2")
        .await
        .expect("load failed run")
        .expect("run exists");
    assert_eq!(run.status, "failed");
    assert_eq!(
        run.failure_reason.as_deref(),
        Some("payment provider query failed: HTTP 503")
    );

    // The pre-execution failure path is bounded and terminal too.
    seed_run(&pool, "run-3", "RUN-3", "queued").await;
    let claimed = match claim_reconciliation_run_postgres(
        &pool,
        "tenant-1",
        Some("0"),
        "run-3",
        RECONCILIATION_RUN_STALE_AFTER_SECONDS,
    )
    .await
    .expect("claim run")
    {
        ReconciliationClaimOutcome::Claimed(claimed) => claimed,
        other => panic!("expected a claimed run, got {other:?}"),
    };
    let long_reason = "provider account missing: ".repeat(40);
    fail_reconciliation_run_postgres(&pool, &claimed, &long_reason, None)
        .await
        .expect("fail claimed run");
    let run = load_reconciliation_run_postgres(&pool, "tenant-1", Some("0"), "run-3")
        .await
        .expect("load failed run")
        .expect("run exists");
    assert_eq!(run.status, "failed");
    let persisted = run.failure_reason.unwrap_or_default();
    assert!(
        persisted.chars().count() <= RECONCILIATION_FAILURE_REASON_MAX_CHARS + 1,
        "failure reason must stay bounded, got {} chars",
        persisted.chars().count()
    );
}
