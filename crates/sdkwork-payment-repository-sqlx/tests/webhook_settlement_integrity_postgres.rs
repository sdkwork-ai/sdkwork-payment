//! Settlement-integrity regression coverage through the real PostgreSQL ingest
//! and replay paths. Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips when
//! unset. Pure validation tests also run in `postgres_webhook_ingestion.rs`.

use sdkwork_payment_repository_sqlx::{
    ingest_internal_converged_provider_webhook_postgres,
    ingest_internal_synthetic_provider_webhook_postgres, ingest_provider_refund_webhook_postgres,
    ingest_provider_webhook_postgres, replay_stored_webhook_event_postgres,
    IngestProviderWebhookCommand, StoredWebhookReplayResult, WebhookStoredReplayScope,
};
use serde_json::{json, Value};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Row;

async fn test_pool(label: &str) -> Option<PgPool> {
    let base = std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()?;
    let schema = format!("payment_webhook_integrity_{}_{}", std::process::id(), label);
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
    // The payment baseline intentionally does not own the order table. This
    // minimal relation supplies exactly the identity columns settlement locks.
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order (\
         id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, organization_id TEXT NOT NULL DEFAULT '0', \
         owner_user_id TEXT NOT NULL)"
            .to_owned(),
    ))
    .execute(&pool)
    .await
    .expect("create order identity relation");
    sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
        "../../../database/ddl/baseline/postgres/0001_payment_baseline.sql"
    )))
    .execute(&pool)
    .await
    .expect("apply payment baseline");
    sqlx::query(
        "INSERT INTO commerce_order (id, tenant_id, organization_id, owner_user_id) \
         VALUES ('order-1', 'tenant-1', '0', 'user-1')",
    )
    .execute(&pool)
    .await
    .expect("seed order identity");
    Some(pool)
}

async fn seed_attempt(pool: &PgPool, label: &str, currency: &str) {
    // One order per attempt: a real order is paid by exactly one capture, and
    // the settlement path now rejects a second succeeded attempt on one order.
    sqlx::query(
        "INSERT INTO commerce_order (id, tenant_id, organization_id, owner_user_id) \
         VALUES ($1, 'tenant-1', '0', 'user-1') ON CONFLICT (id) DO NOTHING",
    )
    .bind(format!("order-{label}"))
    .execute(pool)
    .await
    .expect("seed order identity for attempt");
    sqlx::query(
        "INSERT INTO commerce_payment_intent \
         (id, tenant_id, owner_user_id, order_id, payment_intent_no, payment_method, provider_code, \
          amount, currency_code, idempotency_key) \
         VALUES ($1, 'tenant-1', 'user-1', $3, $1, 'card', 'stripe', \
                 CAST('8888' AS NUMERIC), $2, $1)",
    )
    .bind(format!("intent-{label}"))
    .bind(currency)
    .bind(format!("order-{label}"))
    .execute(pool)
    .await
    .expect("seed payment intent");
    sqlx::query(
        "INSERT INTO commerce_payment_attempt \
         (id, tenant_id, owner_user_id, payment_intent_id, order_id, payment_method, provider_code, \
          out_trade_no, amount, currency_code, idempotency_key) \
         VALUES ($1, 'tenant-1', 'user-1', $2, $5, 'card', 'stripe', $4, \
                 CAST('8888' AS NUMERIC), $3, $1)",
    )
    .bind(format!("attempt-{label}"))
    .bind(format!("intent-{label}"))
    .bind(currency)
    .bind(format!("trade-{label}"))
    .bind(format!("order-{label}"))
    .execute(pool)
    .await
    .expect("seed payment attempt");
}

fn command(event_id: &str, trade_no: &str, payload: Value) -> IngestProviderWebhookCommand {
    IngestProviderWebhookCommand {
        provider_code: "stripe".to_owned(),
        provider_event_id: event_id.to_owned(),
        event_type: Some("payment_intent.succeeded".to_owned()),
        out_trade_no: Some(trade_no.to_owned()),
        payment_status: Some("succeeded".to_owned()),
        payload,
        tenant_id: Some("tenant-1".to_owned()),
        organization_id: None,
    }
}

async fn attempt_state(pool: &PgPool, label: &str) -> (String, Option<String>) {
    let row = sqlx::query(
        "SELECT status, paid_at::TEXT AS paid_at FROM commerce_payment_attempt WHERE id = $1",
    )
    .bind(format!("attempt-{label}"))
    .fetch_one(pool)
    .await
    .expect("load attempt state");
    (
        row.get::<String, _>("status"),
        row.get::<Option<String>, _>("paid_at"),
    )
}

async fn event_state(pool: &PgPool, event_id: &str) -> (String, Option<String>, String) {
    let row = sqlx::query(
        "SELECT status, last_error, payload->'normalized'->>'settlementSource' AS source \
         FROM commerce_payment_webhook_event WHERE id = $1",
    )
    .bind(event_id)
    .fetch_one(pool)
    .await
    .expect("load webhook state");
    (row.get("status"), row.get("last_error"), row.get("source"))
}

#[tokio::test]
async fn provider_success_facts_are_required_exact_and_idempotent() {
    let Some(pool) = test_pool("facts").await else {
        return;
    };

    for (label, payload, reason_prefix) in [
        (
            "missing_amount",
            json!({"id": "evt-missing-amount"}),
            "payment_amount_missing:",
        ),
        (
            "missing_currency",
            json!({"id": "evt-missing-currency", "amount": 8888}),
            "payment_currency_missing:",
        ),
        (
            "wrong_amount",
            json!({"id": "evt-wrong-amount", "amount": 8889, "currency": "usd"}),
            "payment_amount_mismatch:",
        ),
        (
            "wrong_currency",
            json!({"id": "evt-wrong-currency", "amount": 8888, "currency": "cny"}),
            "payment_currency_mismatch:",
        ),
    ] {
        seed_attempt(&pool, label, "USD").await;
        let trade_no = format!("trade-{label}");
        let event_id = payload["id"].as_str().expect("event id").to_owned();
        let outcome =
            ingest_provider_webhook_postgres(&pool, command(&event_id, &trade_no, payload))
                .await
                .expect("ingest invalid provider success");
        assert!(!outcome.applied, "{label} must not confirm payment");
        assert!(outcome
            .rejected_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(reason_prefix)));
        assert_eq!(
            ("pending".to_owned(), None),
            attempt_state(&pool, label).await
        );
        let (status, error, source) = event_state(&pool, &outcome.webhook_event_id).await;
        assert_eq!("dead", status, "{label} must not enter automatic replay");
        assert_eq!(outcome.rejected_reason, error);
        assert_eq!("provider", source);
    }

    seed_attempt(&pool, "valid", "USD").await;
    let valid_payload = json!({"id": "evt-valid", "amount": 8888, "currency": "usd"});
    let first = ingest_provider_webhook_postgres(
        &pool,
        command("evt-valid", "trade-valid", valid_payload.clone()),
    )
    .await
    .expect("ingest valid provider success");
    assert!(first.applied);
    assert_eq!(None, first.rejected_reason);
    let (status, paid_at) = attempt_state(&pool, "valid").await;
    assert_eq!("succeeded", status);
    assert!(paid_at.is_some());

    // A duplicate cannot replace the persisted facts with a different amount.
    let replay = ingest_provider_webhook_postgres(
        &pool,
        command(
            "evt-valid",
            "trade-valid",
            json!({"id": "evt-valid", "amount": 1, "currency": "EUR"}),
        ),
    )
    .await
    .expect("idempotent duplicate delivery");
    assert!(replay.replayed);
    assert!(replay.applied);
    assert_eq!(first.webhook_event_id, replay.webhook_event_id);
    assert_eq!(
        ("succeeded".to_owned(), paid_at),
        attempt_state(&pool, "valid").await
    );
    let event_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM commerce_payment_webhook_event WHERE id = $1")
            .bind(&first.webhook_event_id)
            .fetch_one(&pool)
            .await
            .expect("count idempotency rows");
    assert_eq!(1, event_count);

    // A provider event cannot be replayed through the trusted synthetic API.
    assert!(ingest_internal_synthetic_provider_webhook_postgres(
        &pool,
        command("evt-valid", "trade-valid", json!({"amount": 1})),
    )
    .await
    .is_err());

    seed_attempt(&pool, "synthetic", "USD").await;
    let synthetic = ingest_internal_synthetic_provider_webhook_postgres(
        &pool,
        command(
            "evt-synthetic",
            "trade-synthetic",
            json!({"id": "evt-synthetic"}),
        ),
    )
    .await
    .expect("authorized internal synthetic success");
    assert!(synthetic.applied);
    assert_eq!(None, synthetic.rejected_reason);
    let (_, _, source) = event_state(&pool, &synthetic.webhook_event_id).await;
    assert_eq!("internal_synthetic", source);
    let paid_at = attempt_state(&pool, "synthetic").await.1;
    assert!(paid_at.is_some());
    let scoped_event_id: String =
        sqlx::query_scalar("SELECT event_id FROM commerce_payment_webhook_event WHERE id = $1")
            .bind(&synthetic.webhook_event_id)
            .fetch_one(&pool)
            .await
            .expect("load synthetic provider-scoped event id");
    let replayed = replay_stored_webhook_event_postgres(
        &pool,
        WebhookStoredReplayScope {
            tenant_id: "tenant-1".to_owned(),
            organization_id: Some("0".to_owned()),
        },
        scoped_event_id,
    )
    .await
    .expect("stored synthetic replay preserves trusted provenance");
    assert!(matches!(
        replayed,
        StoredWebhookReplayResult::Applied { .. }
    ));
    assert_eq!(
        ("succeeded".to_owned(), paid_at),
        attempt_state(&pool, "synthetic").await
    );
}

#[tokio::test]
async fn converged_succeeded_attempts_use_a_separate_exact_entrypoint() {
    let Some(pool) = test_pool("converged").await else {
        return;
    };
    seed_attempt(&pool, "converged", "USD").await;
    ingest_internal_synthetic_provider_webhook_postgres(
        &pool,
        command(
            "settle-converged",
            "trade-converged",
            json!({"amount": 8888, "currency": "USD"}),
        ),
    )
    .await
    .expect("settle attempt before convergence");
    let paid_at = attempt_state(&pool, "converged").await.1;

    let rejected = ingest_internal_converged_provider_webhook_postgres(
        &pool,
        command("converge-no-facts", "trade-converged", json!({})),
    )
    .await
    .expect("convergence integrity rejection");
    assert!(!rejected.applied);
    assert_eq!(
        "dead",
        event_state(&pool, &rejected.webhook_event_id).await.0
    );

    let applied = ingest_internal_converged_provider_webhook_postgres(
        &pool,
        command(
            "converge-exact",
            "trade-converged",
            json!({"amount": 8888, "currency": "USD"}),
        ),
    )
    .await
    .expect("converged settlement");
    assert!(applied.applied);
    assert_eq!(
        "internal_converged",
        event_state(&pool, &applied.webhook_event_id).await.2
    );
    assert_eq!(
        ("succeeded".to_owned(), paid_at),
        attempt_state(&pool, "converged").await
    );
    assert!(
        ingest_provider_webhook_postgres(
            &pool,
            command(
                "converge-exact",
                "trade-converged",
                json!({"amount": 8888, "currency": "USD"})
            ),
        )
        .await
        .is_err(),
        "public delivery must not reuse convergence provenance"
    );
}

async fn seed_refund(pool: &PgPool, refund_no: &str, currency: &str) {
    sqlx::query(
        "INSERT INTO commerce_refund \
         (id, tenant_id, order_id, payment_attempt_id, refund_no, amount, currency_code, status, idempotency_key) \
         VALUES ($1, 'tenant-1', 'order-refund', 'attempt-refund', $1, 8888, $2, 'submitted', $1)",
    )
    .bind(refund_no)
    .bind(currency)
    .execute(pool)
    .await
    .expect("seed refund");
}

async fn refund_state(pool: &PgPool, refund_no: &str) -> String {
    sqlx::query_scalar("SELECT status FROM commerce_refund WHERE refund_no = $1")
        .bind(refund_no)
        .fetch_one(pool)
        .await
        .expect("load refund state")
}

fn refund_command(
    event_id: &str,
    refund_no: &str,
    amount: Option<i64>,
    currency: Option<&str>,
) -> IngestProviderWebhookCommand {
    refund_command_with_status(event_id, refund_no, "succeeded", amount, currency)
}

fn refund_command_with_status(
    event_id: &str,
    refund_no: &str,
    status: &str,
    amount: Option<i64>,
    currency: Option<&str>,
) -> IngestProviderWebhookCommand {
    let mut payload = json!({"out_refund_no": refund_no, "status": status});
    if let Some(amount) = amount {
        payload["amount"] = json!(amount);
    }
    if let Some(currency) = currency {
        payload["currency"] = json!(currency);
    }
    IngestProviderWebhookCommand {
        provider_code: "stripe".to_owned(),
        provider_event_id: event_id.to_owned(),
        event_type: Some("charge.refunded".to_owned()),
        out_trade_no: Some("trade-refund".to_owned()),
        payment_status: Some("succeeded".to_owned()),
        payload,
        tenant_id: Some("tenant-1".to_owned()),
        organization_id: None,
    }
}

#[tokio::test]
async fn refund_success_and_processing_require_exact_amount_and_currency() {
    let Some(pool) = test_pool("refund_facts").await else {
        return;
    };
    seed_attempt(&pool, "refund", "USD").await;
    seed_refund(&pool, "refund-a", "USD").await;
    seed_refund(&pool, "refund-b", "USD").await;
    seed_refund(&pool, "refund-c", "USD").await;
    seed_refund(&pool, "refund-d", "CNY").await;
    seed_refund(&pool, "refund-e", "USD").await;

    for (label, refund_no, status, amount, currency, reason) in [
        (
            "amount",
            "refund-a",
            "succeeded",
            None,
            Some("USD"),
            "refund_amount_missing_or_invalid",
        ),
        (
            "currency",
            "refund-b",
            "succeeded",
            Some(8888),
            None,
            "refund_currency_missing_or_invalid",
        ),
        (
            "malformed_currency",
            "refund-c",
            "succeeded",
            Some(8888),
            Some("US"),
            "refund_currency_missing_or_invalid",
        ),
        (
            "mismatched_currency",
            "refund-d",
            "succeeded",
            Some(8888),
            Some("USD"),
            "refund_currency_mismatch",
        ),
        (
            "processing_currency",
            "refund-e",
            "processing",
            Some(8888),
            None,
            "refund_currency_missing_or_invalid",
        ),
    ] {
        let outcome = ingest_provider_refund_webhook_postgres(
            &pool,
            refund_command_with_status(
                &format!("refund-event-{label}"),
                refund_no,
                status,
                amount,
                currency,
            ),
        )
        .await
        .expect("ingest invalid refund facts");
        assert!(outcome.refund.is_none(), "{label} must not advance refund");
        assert_eq!("submitted", refund_state(&pool, refund_no).await);
        let (event_status, error, _) = event_state(&pool, &outcome.webhook_event_id).await;
        assert_eq!(
            "dead", event_status,
            "{label} must not enter automatic replay"
        );
        assert_eq!(Some(reason.to_owned()), error);
    }

    let first = ingest_provider_refund_webhook_postgres(
        &pool,
        refund_command("refund-event-valid", "refund-a", Some(8888), Some("usd")),
    )
    .await
    .expect("ingest exact refund");
    assert_eq!("succeeded", refund_state(&pool, "refund-a").await);

    // The first delivery is authoritative. The duplicate names refund-b but
    // must not advance that other refund.
    let duplicate = ingest_provider_refund_webhook_postgres(
        &pool,
        refund_command("refund-event-valid", "refund-b", Some(8888), Some("USD")),
    )
    .await
    .expect("ingest duplicate refund event");
    assert!(duplicate.replayed);
    assert_eq!("succeeded", refund_state(&pool, "refund-a").await);
    assert_eq!("submitted", refund_state(&pool, "refund-b").await);
    assert_eq!(first.webhook_event_id, duplicate.webhook_event_id);
}
