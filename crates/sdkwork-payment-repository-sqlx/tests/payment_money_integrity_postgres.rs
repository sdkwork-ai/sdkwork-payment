//! Database-level money-integrity coverage for payment attempts and refunds.
//!
//! These tests execute the shipped baseline DDL *and every shipped migration*
//! in an isolated schema, so they verify the deployed constraints rather than a
//! local copy:
//!
//! * a payment attempt's idempotency key is unique per tenant and intent;
//! * the captured-money identity columns of intents/attempts are immutable;
//! * a `submitted|failed -> processing` refund retry re-checks the remaining
//!   refundable capacity and cannot over-refund after another refund consumed
//!   it.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use sdkwork_contract_service::CommerceServiceErrorKind;
use sdkwork_payment_repository_sqlx::PostgresCommerceRefundStore;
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

async fn integrity_pool(label: &str) -> Option<PgPool> {
    let base = test_database_url()?;
    let schema = format!("payment_money_integrity_{}_{}", std::process::id(), label);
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

    // The payment baseline intentionally does not own the order tables. The
    // minimal relations supply exactly the identity/entitlement columns the
    // refund transition reads.
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order (\
         id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, organization_id TEXT NOT NULL DEFAULT '0', \
         owner_user_id TEXT NOT NULL, subject TEXT, status TEXT, \
         total_amount NUMERIC(18,2), pay_time TIMESTAMPTZ, expired_at TIMESTAMPTZ, \
         created_at TIMESTAMPTZ NOT NULL DEFAULT NOW())"
            .to_owned(),
    ))
    .execute(&pool)
    .await
    .expect("create order identity relation");
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order_item (\
         id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, organization_id TEXT NOT NULL DEFAULT '0', \
         order_id TEXT NOT NULL, sku_snapshot_json JSONB)"
            .to_owned(),
    ))
    .execute(&pool)
    .await
    .expect("create order item relation");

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

    sqlx::query(
        "INSERT INTO commerce_order (id, tenant_id, organization_id, owner_user_id, subject) \
         VALUES ('order-1', 'tenant-1', '0', 'user-1', 'product')",
    )
    .execute(&pool)
    .await
    .expect("seed order identity");

    Some(pool)
}

async fn insert_intent(pool: &PgPool, amount: &str, currency: &str) {
    sqlx::query(
        "INSERT INTO commerce_payment_intent \
         (id, tenant_id, organization_id, owner_user_id, order_id, payment_intent_no, \
          payment_method, provider_code, amount, currency_code, idempotency_key) \
         VALUES ('intent-1', 'tenant-1', '0', 'user-1', 'order-1', 'PI-1', 'card', 'stripe', \
                 CAST($1 AS NUMERIC), $2, 'intent-idem-1')",
    )
    .bind(amount)
    .bind(currency)
    .execute(pool)
    .await
    .expect("seed payment intent");
}

async fn insert_attempt(
    pool: &PgPool,
    id: &str,
    intent_id: &str,
    idempotency_key: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO commerce_payment_attempt \
         (id, tenant_id, organization_id, owner_user_id, payment_intent_id, order_id, \
          payment_method, provider_code, amount, currency_code, idempotency_key) \
         VALUES ($1, 'tenant-1', '0', 'user-1', $2, 'order-1', 'card', 'stripe', \
                 CAST('10000' AS NUMERIC), 'USD', $3)",
    )
    .bind(id)
    .bind(intent_id)
    .bind(idempotency_key)
    .execute(pool)
    .await
    .map(|_| ())
}

async fn insert_refund(
    pool: &PgPool,
    id: &str,
    status: &str,
    amount: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO commerce_refund \
         (id, tenant_id, organization_id, order_id, payment_attempt_id, refund_no, amount, \
          currency_code, status, requested_by_type, idempotency_key) \
         VALUES ($1, 'tenant-1', '0', 'order-1', 'attempt-1', $2, CAST($3 AS NUMERIC), \
                 'USD', $4, 'operator', $1)",
    )
    .bind(id)
    .bind(format!("RF-{id}"))
    .bind(amount)
    .bind(status)
    .execute(pool)
    .await
    .map(|_| ())
}

#[tokio::test]
async fn attempt_idempotency_key_identifies_one_attempt_per_tenant_and_intent() {
    let Some(pool) = integrity_pool("attempt_idempotency").await else {
        return;
    };

    insert_attempt(&pool, "attempt-1", "intent-1", "idem-1")
        .await
        .expect("first attempt");

    // Same tenant, intent and idempotency key: this is the TOCTOU duplicate the
    // historical (…, id) index could never reject.
    assert!(
        insert_attempt(&pool, "attempt-2", "intent-1", "idem-1")
            .await
            .is_err(),
        "a duplicate (tenant, intent, idempotency_key) must be rejected"
    );

    // The idempotency scope is the intent: another intent may reuse the key.
    insert_attempt(&pool, "attempt-3", "intent-2", "idem-1")
        .await
        .expect("another intent may reuse the business idempotency key");
    insert_attempt(&pool, "attempt-4", "intent-1", "idem-2")
        .await
        .expect("another key on the same intent is a distinct attempt");

    // Soft-deleted attempts release the key for reuse, matching the other
    // idempotency indexes.
    sqlx::query("UPDATE commerce_payment_attempt SET deleted_at = NOW() WHERE id = 'attempt-1'")
        .execute(&pool)
        .await
        .expect("soft delete");
    insert_attempt(&pool, "attempt-5", "intent-1", "idem-1")
        .await
        .expect("a soft-deleted attempt must not hold the idempotency key");
}

#[tokio::test]
async fn captured_money_identity_columns_are_immutable_after_insert() {
    let Some(pool) = integrity_pool("money_immutability").await else {
        return;
    };
    insert_intent(&pool, "10000", "USD").await;
    insert_attempt(&pool, "attempt-1", "intent-1", "idem-1")
        .await
        .expect("insert attempt");

    for sql in [
        "UPDATE commerce_payment_intent SET amount = CAST('1' AS NUMERIC) WHERE id = 'intent-1'",
        "UPDATE commerce_payment_intent SET currency_code = 'EUR' WHERE id = 'intent-1'",
        "UPDATE commerce_payment_intent SET order_id = 'order-2' WHERE id = 'intent-1'",
    ] {
        assert!(
            sqlx::query(sql).execute(&pool).await.is_err(),
            "intent update must be rejected: {sql}"
        );
    }

    for sql in [
        "UPDATE commerce_payment_attempt SET amount = CAST('1' AS NUMERIC) WHERE id = 'attempt-1'",
        "UPDATE commerce_payment_attempt SET currency_code = 'EUR' WHERE id = 'attempt-1'",
        "UPDATE commerce_payment_attempt SET order_id = 'order-2' WHERE id = 'attempt-1'",
        "UPDATE commerce_payment_attempt SET out_trade_no = 'OT-2' WHERE id = 'attempt-1'",
    ] {
        assert!(
            sqlx::query(sql).execute(&pool).await.is_err(),
            "attempt update must be rejected: {sql}"
        );
    }

    // Status/metadata updates stay allowed, and a same-value write is a no-op
    // rather than a violation.
    sqlx::query(
        "UPDATE commerce_payment_attempt \
         SET status = 'succeeded', version = version + 1, paid_at = NOW(), \
             provider_transaction_id = 'pi_1', \
             callback_payload = '{\"providerStatus\":\"succeeded\"}'::jsonb, \
             amount = CAST('10000' AS NUMERIC) \
         WHERE id = 'attempt-1'",
    )
    .execute(&pool)
    .await
    .expect("status/metadata/paid facts must remain updatable");
    sqlx::query(
        "UPDATE commerce_payment_intent SET status = 'succeeded', version = version + 1 \
         WHERE id = 'intent-1'",
    )
    .execute(&pool)
    .await
    .expect("intent status update must remain allowed");

    let row = sqlx::query(
        "SELECT status, CAST(amount AS BIGINT)::TEXT AS amount, currency_code, order_id \
         FROM commerce_payment_attempt WHERE id = 'attempt-1'",
    )
    .fetch_one(&pool)
    .await
    .expect("reload attempt");
    assert_eq!("succeeded", row.get::<String, _>("status"));
    assert_eq!("10000", row.get::<String, _>("amount"));
    assert_eq!("USD", row.get::<String, _>("currency_code"));
    assert_eq!("order-1", row.get::<String, _>("order_id"));
}

#[tokio::test]
async fn failed_refund_retry_cannot_exceed_remaining_refundable_amount() {
    let Some(pool) = integrity_pool("refund_capacity").await else {
        return;
    };
    insert_intent(&pool, "10000", "USD").await;
    insert_attempt(&pool, "attempt-1", "intent-1", "idem-1")
        .await
        .expect("insert attempt");
    sqlx::query("UPDATE commerce_payment_attempt SET status = 'succeeded' WHERE id = 'attempt-1'")
        .execute(&pool)
        .await
        .expect("mark attempt captured");

    // Refund A (6000) already failed, so it no longer reserves capacity. Refund
    // B (6000) was then accepted against the released capacity. A retry of A
    // would now reserve 12000 of a 10000 capture.
    insert_refund(&pool, "refund-a", "failed", "6000")
        .await
        .expect("seed failed refund A");
    insert_refund(&pool, "refund-b", "processing", "6000")
        .await
        .expect("seed capacity-consuming refund B");

    let store = PostgresCommerceRefundStore::new(pool.clone());
    let error = store
        .mark_owner_refund_provider_submission_processing(
            "tenant-1",
            Some("0"),
            "refund-a",
            "operator",
            Some("admin-1"),
            "req-retry-a",
            "idem-retry-a",
        )
        .await
        .expect_err("retrying A must fail closed once B consumed the capacity");
    assert!(
        matches!(error.kind(), CommerceServiceErrorKind::Conflict),
        "over-refund retry must be a conflict, got {:?}: {}",
        error.kind(),
        error.message()
    );
    assert_eq!(
        "refund amount exceeds remaining refundable amount",
        error.message()
    );
    let status: String =
        sqlx::query_scalar("SELECT status FROM commerce_refund WHERE id = 'refund-a'")
            .fetch_one(&pool)
            .await
            .expect("reload refund A");
    assert_eq!("failed", status, "the rejected retry must not mutate A");

    // A refund that fits the remaining capacity still transitions.
    insert_refund(&pool, "refund-c", "submitted", "4000")
        .await
        .expect("seed fitting refund C");
    let view = store
        .mark_owner_refund_provider_submission_processing(
            "tenant-1",
            Some("0"),
            "refund-c",
            "operator",
            Some("admin-1"),
            "req-retry-c",
            "idem-retry-c",
        )
        .await
        .expect("a refund that fits the remaining capacity must transition");
    assert_eq!("processing", view.status);
    let status: String =
        sqlx::query_scalar("SELECT status FROM commerce_refund WHERE id = 'refund-c'")
            .fetch_one(&pool)
            .await
            .expect("reload refund C");
    assert_eq!("processing", status);
}
