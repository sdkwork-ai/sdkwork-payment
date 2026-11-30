//! Lifecycle-event and double-capture coverage through the real PostgreSQL
//! ingest paths. Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips when
//! unset, matching the other postgres-gated repository tests.

use sdkwork_payment_repository_sqlx::{
    ingest_provider_refund_webhook_postgres, ingest_provider_webhook_postgres,
    IngestProviderWebhookCommand, PostgresCommerceRefundStore, RefundAdminAudit,
};
use sdkwork_payment_service::CreateOwnerRefundCommand;
use serde_json::{json, Value};
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Row;

async fn test_pool(label: &str) -> Option<PgPool> {
    let base = std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()?;
    let schema = format!("payment_lifecycle_{}_{}", std::process::id(), label);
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
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order (\
         id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, organization_id TEXT NOT NULL DEFAULT '0', \
         owner_user_id TEXT NOT NULL, order_no TEXT NOT NULL DEFAULT '', subject TEXT, \
         status TEXT NOT NULL DEFAULT 'pending_payment', currency_code TEXT NOT NULL DEFAULT 'CNY', \
         expired_at TIMESTAMPTZ NULL, paid_at TIMESTAMPTZ NULL)"
            .to_owned(),
    ))
    .execute(&pool)
    .await
    .expect("create order identity relation");
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order_amount_breakdown (\
         tenant_id TEXT NOT NULL, order_id TEXT NOT NULL, \
         allocation_type TEXT NOT NULL DEFAULT 'order_total', \
         payable_amount NUMERIC(18,2) NOT NULL DEFAULT 0)"
            .to_owned(),
    ))
    .execute(&pool)
    .await
    .expect("create order breakdown relation");
    sqlx::query(sqlx::AssertSqlSafe(
        "CREATE TABLE commerce_order_item (\
         tenant_id TEXT NOT NULL, organization_id TEXT NOT NULL DEFAULT '0', \
         order_id TEXT NOT NULL, sku_snapshot_json JSONB NULL)"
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
    sqlx::query(
        "INSERT INTO commerce_order (id, tenant_id, organization_id, owner_user_id) \
         VALUES ('order-1', 'tenant-1', '0', 'user-1')",
    )
    .execute(&pool)
    .await
    .expect("seed order identity");
    Some(pool)
}

async fn seed_attempt(pool: &PgPool, label: &str) {
    sqlx::query(
        "INSERT INTO commerce_payment_intent \
         (id, tenant_id, owner_user_id, order_id, payment_intent_no, payment_method, provider_code, \
          amount, currency_code, idempotency_key) \
         VALUES ($1, 'tenant-1', 'user-1', 'order-1', $1, 'card', 'stripe', \
                 CAST('8888' AS NUMERIC), 'USD', $1)",
    )
    .bind(format!("intent-{label}"))
    .execute(pool)
    .await
    .expect("seed payment intent");
    sqlx::query(
        "INSERT INTO commerce_payment_attempt \
         (id, tenant_id, owner_user_id, payment_intent_id, order_id, payment_method, provider_code, \
          out_trade_no, amount, currency_code, idempotency_key) \
         VALUES ($1, 'tenant-1', 'user-1', $2, 'order-1', 'card', 'stripe', $3, \
                 CAST('8888' AS NUMERIC), 'USD', $1)",
    )
    .bind(format!("attempt-{label}"))
    .bind(format!("intent-{label}"))
    .bind(format!("trade-{label}"))
    .execute(pool)
    .await
    .expect("seed payment attempt");
}

fn payment_command(event_id: &str, trade_no: &str, payload: Value) -> IngestProviderWebhookCommand {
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

async fn event_rows(
    pool: &PgPool,
    payment_attempt_id: &str,
) -> Vec<(String, Option<String>, String, String, String, String)> {
    sqlx::query(
        "SELECT event_type, from_status, to_status, source, CAST(amount AS BIGINT)::TEXT AS amount, \
                currency_code, out_trade_no, payload_json->>'rejection' AS rejection \
         FROM commerce_payment_event WHERE payment_attempt_id = $1 ORDER BY created_at, id",
    )
    .bind(payment_attempt_id)
    .fetch_all(pool)
    .await
    .expect("load lifecycle events")
    .into_iter()
    .map(|row| {
        (
            row.get::<String, _>("event_type"),
            row.get::<Option<String>, _>("from_status"),
            row.get::<String, _>("to_status"),
            row.get::<String, _>("source"),
            row.get::<String, _>("amount"),
            row.get::<String, _>("currency_code"),
        )
    })
    .collect()
}

#[tokio::test]
async fn settlement_writes_one_event_and_replay_adds_none() {
    let Some(pool) = test_pool("events").await else {
        return;
    };
    seed_attempt(&pool, "events").await;
    let payload = json!({"id": "evt-events", "amount": 8888, "currency": "usd"});
    let first = ingest_provider_webhook_postgres(
        &pool,
        payment_command("evt-events", "trade-events", payload.clone()),
    )
    .await
    .expect("settle payment");
    assert!(first.applied);
    let rows = event_rows(&pool, "attempt-events").await;
    assert_eq!(1, rows.len(), "one transition writes exactly one event");
    assert_eq!(
        (
            "attempt_succeeded".to_owned(),
            Some("pending".to_owned()),
            "succeeded".to_owned(),
            "provider_callback".to_owned(),
            "8888".to_owned(),
            "USD".to_owned(),
        ),
        rows[0]
    );

    let replay = ingest_provider_webhook_postgres(
        &pool,
        payment_command("evt-events", "trade-events", payload),
    )
    .await
    .expect("replay settlement");
    assert!(replay.replayed);
    assert_eq!(
        1,
        event_rows(&pool, "attempt-events").await.len(),
        "an idempotent replay must not duplicate the lifecycle row"
    );
}

#[tokio::test]
async fn second_succeeded_trade_is_rejected_and_not_notified() {
    let Some(pool) = test_pool("double_capture").await else {
        return;
    };
    seed_attempt(&pool, "a").await;
    seed_attempt(&pool, "b").await;

    let first = ingest_provider_webhook_postgres(
        &pool,
        payment_command(
            "evt-a",
            "trade-a",
            json!({"id": "evt-a", "amount": 8888, "currency": "usd"}),
        ),
    )
    .await
    .expect("settle first attempt");
    assert!(first.applied);
    assert_eq!("succeeded", attempt_state(&pool, "a").await.0);

    let second = ingest_provider_webhook_postgres(
        &pool,
        payment_command(
            "evt-b",
            "trade-b",
            json!({"id": "evt-b", "amount": 8888, "currency": "usd"}),
        ),
    )
    .await
    .expect("second capture refusal is a controlled outcome");
    assert!(!second.applied, "the second capture must not be applied");
    assert!(
        second
            .rejected_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with("payment_double_capture:")),
        "expected a double-capture refusal, got {:?}",
        second.rejected_reason
    );
    assert!(
        second.payment_attempt_context.is_none(),
        "the order side must not be notified twice"
    );
    assert_eq!(
        ("pending".to_owned(), None),
        attempt_state(&pool, "b").await
    );

    let webhook_status: String =
        sqlx::query_scalar("SELECT status FROM commerce_payment_webhook_event WHERE id = $1")
            .bind(&second.webhook_event_id)
            .fetch_one(&pool)
            .await
            .expect("load refused webhook status");
    assert_eq!("dead", webhook_status);

    let rows = event_rows(&pool, "attempt-b").await;
    assert_eq!(1, rows.len());
    assert_eq!("attempt_failed", rows[0].0);
    assert_eq!("pending", rows[0].2);
    let rejection: String = sqlx::query_scalar(
        "SELECT payload_json->>'rejection' FROM commerce_payment_event \
         WHERE payment_attempt_id = 'attempt-b'",
    )
    .fetch_one(&pool)
    .await
    .expect("load refusal payload");
    assert_eq!("payment_double_capture", rejection);
}

#[tokio::test]
async fn refund_webhook_writes_both_refund_and_lifecycle_events() {
    let Some(pool) = test_pool("refund_events").await else {
        return;
    };
    seed_attempt(&pool, "refund").await;
    sqlx::query(
        "INSERT INTO commerce_refund \
         (id, tenant_id, order_id, payment_attempt_id, refund_no, amount, currency_code, status, idempotency_key) \
         VALUES ('refund-events', 'tenant-1', 'order-1', 'attempt-refund', 'RF-EVENTS', 8888, 'USD', 'submitted', 'refund-events')",
    )
    .execute(&pool)
    .await
    .expect("seed refund");
    let outcome = ingest_provider_refund_webhook_postgres(
        &pool,
        IngestProviderWebhookCommand {
            provider_code: "stripe".to_owned(),
            provider_event_id: "refund-evt".to_owned(),
            event_type: Some("charge.refunded".to_owned()),
            out_trade_no: Some("trade-refund".to_owned()),
            payment_status: Some("succeeded".to_owned()),
            payload: json!({"out_refund_no": "RF-EVENTS", "status": "succeeded", "amount": 8888, "currency": "USD"}),
            tenant_id: Some("tenant-1".to_owned()),
            organization_id: None,
        },
    )
    .await
    .expect("ingest refund success");
    assert!(outcome.refund.is_some());

    let event_type: String = sqlx::query_scalar(
        "SELECT event_type FROM commerce_payment_event WHERE refund_id = 'refund-events'",
    )
    .fetch_one(&pool)
    .await
    .expect("load refund lifecycle event");
    assert_eq!("refund_succeeded", event_type);
    let refund_event_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_refund_event WHERE refund_id = 'refund-events'",
    )
    .fetch_one(&pool)
    .await
    .expect("count refund event rows");
    assert_eq!(1, refund_event_count);
}

#[tokio::test]
async fn admin_refund_creation_writes_audit_and_lifecycle_event_in_one_transaction() {
    let Some(pool) = test_pool("admin_refund").await else {
        return;
    };
    seed_attempt(&pool, "admin_refund").await;
    sqlx::query(
        "UPDATE commerce_payment_attempt SET status = 'succeeded', paid_at = NOW() \
         WHERE id = 'attempt-admin_refund'",
    )
    .execute(&pool)
    .await
    .expect("settle attempt");
    sqlx::query(
        "UPDATE commerce_order SET order_no = 'SN-1', subject = 'order', status = 'paid', \
                currency_code = 'USD', paid_at = NOW(), expired_at = NOW() + INTERVAL '1 hour' \
         WHERE id = 'order-1'",
    )
    .execute(&pool)
    .await
    .expect("make order refundable");
    sqlx::query(
        "INSERT INTO commerce_order_amount_breakdown \
         (tenant_id, order_id, allocation_type, payable_amount) \
         VALUES ('tenant-1', 'order-1', 'order_total', 8888)",
    )
    .execute(&pool)
    .await
    .expect("seed order total");

    let command = CreateOwnerRefundCommand::new_with_currency(
        "tenant-1",
        None,
        "user-1",
        "order-1",
        Some("attempt-admin_refund"),
        None,
        Some("USD"),
        Some("customer_request"),
        "refund-request-1",
        "refund-idempotency-1",
    )
    .expect("valid refund command")
    .requested_by_operator("operator-1")
    .expect("operator attribution");
    let refund = PostgresCommerceRefundStore::new(pool.clone())
        .create_owner_refund_audited(
            command,
            &RefundAdminAudit {
                actor_user_id: "operator-1",
                action: "payment_refund.create",
                request_no: Some("refund-request-1"),
            },
        )
        .await
        .expect("create audited refund");
    assert_eq!("submitted", refund.status);

    let (action, actor, resource_type, resource_id): (String, String, String, String) = sqlx::query_as(
        "SELECT action, actor_user_id, resource_type, resource_id \
         FROM commerce_payment_admin_audit_log WHERE resource_id = $1",
    )
    .bind(&refund.refund_id)
    .fetch_one(&pool)
    .await
    .expect("load admin audit row");
    assert_eq!("payment_refund.create", action);
    assert_eq!("operator-1", actor);
    assert_eq!("payment_refund", resource_type);
    assert_eq!(refund.refund_id, resource_id);

    let (event_type, source, amount, currency): (String, String, String, String) = sqlx::query_as(
        "SELECT event_type, source, CAST(amount AS BIGINT)::TEXT, currency_code \
         FROM commerce_payment_event WHERE refund_id = $1",
    )
    .bind(&refund.refund_id)
    .fetch_one(&pool)
    .await
    .expect("load refund created event");
    assert_eq!("refund_created", event_type);
    assert_eq!("admin", source);
    assert_eq!("8888", amount);
    assert_eq!("USD", currency);
}
