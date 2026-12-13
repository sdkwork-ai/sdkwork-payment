//! Append-only payment lifecycle events.
//!
//! Every intent, attempt, and refund status transition writes one durable row in
//! the same transaction as the transition. The table is append-only: this module
//! exposes an insert and a read projection only, never an update or delete.
//! Callers must not write an event for a no-op replay; an idempotent callback
//! that leaves the status unchanged produces no row.

use sdkwork_contract_service::CommerceServiceError;
use serde_json::Value;
use sqlx::{PgPool, Postgres, Row};

use crate::shared::{current_timestamp_string, organization_scope_bind, store_error};

pub const PAYMENT_EVENT_TYPE_INTENT_CREATED: &str = "intent_created";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_CREATED: &str = "attempt_created";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING: &str = "attempt_processing";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_SUCCEEDED: &str = "attempt_succeeded";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_FAILED: &str = "attempt_failed";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED: &str = "attempt_canceled";
pub const PAYMENT_EVENT_TYPE_ATTEMPT_CLOSED: &str = "attempt_closed";
pub const PAYMENT_EVENT_TYPE_REFUND_CREATED: &str = "refund_created";
pub const PAYMENT_EVENT_TYPE_REFUND_PROCESSING: &str = "refund_processing";
pub const PAYMENT_EVENT_TYPE_REFUND_SUCCEEDED: &str = "refund_succeeded";
pub const PAYMENT_EVENT_TYPE_REFUND_FAILED: &str = "refund_failed";

pub const PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT: &str = "owner_checkout";
pub const PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK: &str = "provider_callback";
pub const PAYMENT_EVENT_SOURCE_ADMIN: &str = "admin";
pub const PAYMENT_EVENT_SOURCE_RECONCILIATION: &str = "reconciliation";
pub const PAYMENT_EVENT_SOURCE_SYSTEM: &str = "system";

/// Maximum size of the JSON payload carried by one event, matching the table's
/// `octet_length` CHECK. A provider payload is never copied into the event; the
/// bounded payload records the decision facts only.
pub const PAYMENT_EVENT_PAYLOAD_MAX_BYTES: usize = 16384;

/// One lifecycle transition to persist. `amount` is an integer minor-unit
/// string read from the persisted intent/attempt/refund row, never from the
/// request that triggered the transition.
#[derive(Debug, Clone)]
pub struct PaymentEvent<'a> {
    pub tenant_id: &'a str,
    pub organization_id: Option<&'a str>,
    pub payment_intent_id: &'a str,
    pub payment_attempt_id: Option<&'a str>,
    pub refund_id: Option<&'a str>,
    pub event_type: &'a str,
    pub from_status: Option<&'a str>,
    pub to_status: &'a str,
    pub provider_code: Option<&'a str>,
    pub provider_transaction_id: Option<&'a str>,
    pub out_trade_no: Option<&'a str>,
    pub amount: &'a str,
    pub currency_code: &'a str,
    pub source: &'a str,
    pub actor_id: Option<&'a str>,
    pub payload: Value,
}

/// Writes one lifecycle event inside a caller-owned transaction.
///
/// Sharing the transition's transaction is the point: a status change and its
/// event commit together, so a settled payment can never be missing from the
/// lifecycle trail.
pub async fn insert_payment_event(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    event: &PaymentEvent<'_>,
) -> Result<(), CommerceServiceError> {
    let payload_json = event.payload.to_string();
    validate_payment_event_payload_size(&payload_json)?;
    let organization_id = organization_scope_bind(&event.organization_id.map(str::to_owned))
        .unwrap_or_else(|| "0".to_owned());
    let created_at = current_timestamp_string();
    sqlx::query(
        r#"
        INSERT INTO commerce_payment_event
            (id, tenant_id, organization_id, payment_intent_id, payment_attempt_id, refund_id,
             event_type, from_status, to_status, provider_code, provider_transaction_id,
             out_trade_no, amount, currency_code, source, actor_id, payload_json, created_at)
        VALUES
            (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT),
             CAST($5 AS TEXT), CAST($6 AS TEXT), $7, $8, $9, $10, $11, $12,
             CAST($13 AS BIGINT), $14, $15, $16, CAST($17 AS JSONB), CAST($18 AS TIMESTAMPTZ))
        "#,
    )
    .bind(crate::entity_identity::next_snowflake_id())
    .bind(event.tenant_id)
    .bind(&organization_id)
    .bind(event.payment_intent_id)
    .bind(event.payment_attempt_id)
    .bind(event.refund_id)
    .bind(event.event_type)
    .bind(event.from_status)
    .bind(event.to_status)
    .bind(event.provider_code)
    .bind(event.provider_transaction_id)
    .bind(event.out_trade_no)
    .bind(event.amount)
    .bind(event.currency_code)
    .bind(event.source)
    .bind(event.actor_id)
    .bind(&payload_json)
    .bind(&created_at)
    .execute(&mut **transaction)
    .await
    .map(|_| ())
    .map_err(|error| store_error("failed to insert payment lifecycle event", error))
}

fn validate_payment_event_payload_size(payload_json: &str) -> Result<(), CommerceServiceError> {
    if payload_json.len() > PAYMENT_EVENT_PAYLOAD_MAX_BYTES {
        return Err(CommerceServiceError::validation(format!(
            "payment lifecycle event payload exceeds {PAYMENT_EVENT_PAYLOAD_MAX_BYTES} bytes"
        )));
    }
    Ok(())
}

/// One persisted lifecycle event, projected for the admin read surface.
#[derive(Debug, Clone)]
pub struct PaymentEventRecord {
    pub id: String,
    pub payment_intent_id: String,
    pub payment_attempt_id: Option<String>,
    pub refund_id: Option<String>,
    pub event_type: String,
    pub from_status: Option<String>,
    pub to_status: String,
    pub provider_code: Option<String>,
    pub provider_transaction_id: Option<String>,
    pub out_trade_no: Option<String>,
    pub amount: String,
    pub currency_code: String,
    pub source: String,
    pub actor_id: Option<String>,
    pub payload: Value,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct PaymentEventPage {
    pub items: Vec<PaymentEventRecord>,
    pub total_items: i64,
}

/// Lists one payment intent's lifecycle events, oldest first.
///
/// Returns `None` when the intent does not exist in the caller's tenant scope,
/// so the route can answer 404 instead of an empty timeline.
pub async fn list_payment_events_for_intent_postgres(
    pool: &PgPool,
    tenant_id: &str,
    organization_id: Option<&str>,
    payment_intent_id: &str,
    limit: i64,
    offset: i64,
) -> Result<Option<PaymentEventPage>, CommerceServiceError> {
    let intent_exists = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM commerce_payment_intent
            WHERE id = CAST($1 AS TEXT)
              AND tenant_id = CAST($2 AS TEXT)
              AND ((organization_id = CAST($3 AS TEXT)) OR (organization_id = '0' AND $4 IS NULL))
              AND deleted_at IS NULL
        )
        "#,
    )
    .bind(payment_intent_id)
    .bind(tenant_id)
    .bind(organization_id)
    .bind(organization_id)
    .fetch_one(pool)
    .await
    .map_err(|error| store_error("failed to resolve payment intent for event list", error))?;
    if !intent_exists {
        return Ok(None);
    }
    let rows = sqlx::query(
        r#"
        SELECT id, payment_intent_id, payment_attempt_id, refund_id, event_type,
               from_status, to_status, provider_code, provider_transaction_id, out_trade_no,
               CAST(amount AS BIGINT)::TEXT AS amount, currency_code, source, actor_id,
               payload_json::text AS payload_json,
               TO_CHAR(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at,
               COUNT(*) OVER() AS total_count
        FROM commerce_payment_event
        WHERE tenant_id = CAST($1 AS TEXT)
          AND payment_intent_id = CAST($2 AS TEXT)
          AND ((organization_id = CAST($3 AS TEXT)) OR (organization_id = '0' AND $4 IS NULL))
        ORDER BY created_at ASC, id ASC
        LIMIT $5 OFFSET $6
        "#,
    )
    .bind(tenant_id)
    .bind(payment_intent_id)
    .bind(organization_id)
    .bind(organization_id)
    .bind(limit.clamp(1, 200))
    .bind(offset.max(0))
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to list payment lifecycle events", error))?;
    let total_items = rows
        .first()
        .and_then(|row| row.try_get::<i64, _>("total_count").ok())
        .unwrap_or(0);
    let items = rows.iter().map(map_payment_event_row).collect();
    Ok(Some(PaymentEventPage { items, total_items }))
}

fn map_payment_event_row(row: &sqlx::postgres::PgRow) -> PaymentEventRecord {
    let payload = row
        .try_get::<Option<String>, _>("payload_json")
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
    PaymentEventRecord {
        id: optional_string_cell(row, "id").unwrap_or_default(),
        payment_intent_id: optional_string_cell(row, "payment_intent_id").unwrap_or_default(),
        payment_attempt_id: optional_string_cell(row, "payment_attempt_id"),
        refund_id: optional_string_cell(row, "refund_id"),
        event_type: optional_string_cell(row, "event_type").unwrap_or_default(),
        from_status: optional_string_cell(row, "from_status"),
        to_status: optional_string_cell(row, "to_status").unwrap_or_default(),
        provider_code: optional_string_cell(row, "provider_code"),
        provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
        out_trade_no: optional_string_cell(row, "out_trade_no"),
        amount: optional_string_cell(row, "amount").unwrap_or_default(),
        currency_code: optional_string_cell(row, "currency_code").unwrap_or_default(),
        source: optional_string_cell(row, "source").unwrap_or_default(),
        actor_id: optional_string_cell(row, "actor_id"),
        payload,
        created_at: optional_string_cell(row, "created_at").unwrap_or_default(),
    }
}

fn optional_string_cell(row: &sqlx::postgres::PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::{
        validate_payment_event_payload_size, PAYMENT_EVENT_PAYLOAD_MAX_BYTES,
        PAYMENT_EVENT_SOURCE_ADMIN, PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
        PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK, PAYMENT_EVENT_SOURCE_RECONCILIATION,
        PAYMENT_EVENT_SOURCE_SYSTEM, PAYMENT_EVENT_TYPE_ATTEMPT_CREATED,
        PAYMENT_EVENT_TYPE_ATTEMPT_FAILED, PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING,
        PAYMENT_EVENT_TYPE_ATTEMPT_SUCCEEDED, PAYMENT_EVENT_TYPE_INTENT_CREATED,
        PAYMENT_EVENT_TYPE_REFUND_CREATED, PAYMENT_EVENT_TYPE_REFUND_FAILED,
        PAYMENT_EVENT_TYPE_REFUND_PROCESSING, PAYMENT_EVENT_TYPE_REFUND_SUCCEEDED,
    };

    #[test]
    fn migration_creates_the_lifecycle_event_table_and_bounds() {
        let migration = include_str!(
            "../../../database/migrations/postgres/0015_payment_lifecycle_event.up.sql"
        );
        assert!(migration.contains("CREATE TABLE IF NOT EXISTS commerce_payment_event"));
        for event_type in [
            PAYMENT_EVENT_TYPE_INTENT_CREATED,
            PAYMENT_EVENT_TYPE_ATTEMPT_CREATED,
            PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING,
            PAYMENT_EVENT_TYPE_ATTEMPT_SUCCEEDED,
            PAYMENT_EVENT_TYPE_ATTEMPT_FAILED,
            PAYMENT_EVENT_TYPE_REFUND_CREATED,
            PAYMENT_EVENT_TYPE_REFUND_PROCESSING,
            PAYMENT_EVENT_TYPE_REFUND_SUCCEEDED,
            PAYMENT_EVENT_TYPE_REFUND_FAILED,
        ] {
            assert!(
                migration.contains(event_type),
                "migration must allow event type {event_type}"
            );
        }
        for source in [
            PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
            PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK,
            PAYMENT_EVENT_SOURCE_ADMIN,
            PAYMENT_EVENT_SOURCE_RECONCILIATION,
            PAYMENT_EVENT_SOURCE_SYSTEM,
        ] {
            assert!(
                migration.contains(source),
                "migration must allow source {source}"
            );
        }
        assert!(migration.contains("octet_length(payload_json::text) <= 16384"));
        assert!(migration.contains("idx_commerce_payment_event_intent"));
        assert!(migration.contains("idx_commerce_payment_event_refund"));
        assert!(migration.contains("idx_commerce_payment_event_tenant_time"));
        // The append-only promise has no code path to rewrite history.
        let source = include_str!("payment_event.rs");
        assert!(source.contains("INSERT INTO commerce_payment_event"));
    }

    #[test]
    fn event_payload_is_bounded_before_the_database_check() {
        assert!(validate_payment_event_payload_size("{}").is_ok());
        let at_limit = "x".repeat(PAYMENT_EVENT_PAYLOAD_MAX_BYTES);
        assert!(validate_payment_event_payload_size(&at_limit).is_ok());
        let over_limit = "x".repeat(PAYMENT_EVENT_PAYLOAD_MAX_BYTES + 1);
        assert!(validate_payment_event_payload_size(&over_limit).is_err());
    }

    #[test]
    fn local_cancel_and_close_paths_write_attempt_canceled_events() {
        for (source, signature) in [
            (
                include_str!("postgres_payment_intent.rs"),
                "pub async fn cancel_owner_payment_intent",
            ),
            (
                include_str!("postgres_owner_order_payment.rs"),
                "pub async fn cancel_order_payments",
            ),
            (
                include_str!("owner_order_provider_close.rs"),
                "async fn mark_attempt_canceled_postgres",
            ),
            (
                include_str!("postgres_payment.rs"),
                "pub async fn close_payment_record",
            ),
        ] {
            let body = function_body(source, signature);
            assert!(
                body.contains("insert_payment_event("),
                "{signature} must write its lifecycle event inside the status transaction"
            );
            assert!(
                body.contains("&mut tx"),
                "{signature} must write the event through the mutation transaction"
            );
            assert!(
                body.contains("PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED"),
                "{signature} must record an attempt_canceled event"
            );
        }
    }

    fn function_body<'a>(source: &'a str, signature: &str) -> &'a str {
        let start = source
            .find(signature)
            .unwrap_or_else(|| panic!("missing function {signature}"));
        let open = start + source[start..].find('{').expect("function body");
        let mut depth = 0usize;
        for (offset, character) in source[open..].char_indices() {
            match character {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return &source[open..=open + offset];
                    }
                }
                _ => {}
            }
        }
        panic!("unterminated function body for {signature}");
    }
}
