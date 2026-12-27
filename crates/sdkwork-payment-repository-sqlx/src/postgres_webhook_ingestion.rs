use crate::payment_attempt_context::{
    load_attempt_by_out_trade_no_postgres, load_payment_webhook_attempt_context_by_id_postgres,
    PaymentWebhookAttemptContext, PaymentWebhookAttemptIdentity,
};
use crate::payment_event::{
    insert_payment_event, PaymentEvent, PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK,
    PAYMENT_EVENT_SOURCE_RECONCILIATION, PAYMENT_EVENT_SOURCE_SYSTEM,
    PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED, PAYMENT_EVENT_TYPE_ATTEMPT_CLOSED,
    PAYMENT_EVENT_TYPE_ATTEMPT_FAILED, PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING,
    PAYMENT_EVENT_TYPE_ATTEMPT_SUCCEEDED,
};
use crate::shared::{
    concrete_organization_scope, current_timestamp_string, store_error, string_cell,
};
use crate::webhook_event_payload::{
    build_stored_webhook_payload, parse_stored_webhook_payload, provider_scoped_webhook_event_id,
    validate_stored_webhook_scope, webhook_event_storage_id, StoredWebhookPayload,
    WebhookEventInsert, WebhookEventPayloadInput, WebhookSettlementSource,
    WEBHOOK_EVENT_STATUS_FAILED, WEBHOOK_EVENT_STATUS_PROCESSED, WEBHOOK_EVENT_STATUS_QUEUED,
};
use crate::webhook_status::map_provider_payment_status;
use sdkwork_contract_service::CommerceServiceError;
use sqlx::{Pool, Postgres, Row};

#[derive(Clone, Debug)]
pub struct IngestProviderWebhookCommand {
    pub provider_code: String,
    pub provider_event_id: String,
    pub event_type: Option<String>,
    pub out_trade_no: Option<String>,
    pub payment_status: Option<String>,
    pub payload: serde_json::Value,
    /// Scope for persisting unmatched events when `out_trade_no` cannot be resolved.
    pub tenant_id: Option<String>,
    pub organization_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IngestProviderWebhookOutcome {
    pub webhook_event_id: String,
    pub replayed: bool,
    pub payment_attempt_id: Option<String>,
    /// Status the webhook carried/current status. `applied=false` means the
    /// webhook CONFLICTED with a terminal state (e.g. stale failed after
    /// success) and nothing was transitioned — the orchestrator must ack
    /// without re-entering settlement.
    pub applied_status: Option<String>,
    pub applied: bool,
    /// Settlement-integrity refusal, including missing or mismatched provider
    /// amount/currency facts. No payment transition occurs when this is set.
    pub rejected_reason: Option<String>,
    pub payment_attempt_context: Option<PaymentWebhookAttemptContext>,
}

/// Terminal status recorded for a delivery that failed verification.
///
/// `dead` — not `failed` — because the replay worker claims
/// `queued|processing|failed` rows: writing `failed` would queue a forged or
/// unverifiable callback for replay. `dead` is terminal, is in the schema's
/// status CHECK, and stays visible to operators through the admin webhook list.
/// (`REPLAYABLE_WEBHOOK_STATUSES` below pins that distinction.)
const REJECTED_WEBHOOK_STATUS: &str = "dead";

/// The statuses the replay worker treats as outstanding work.
///
/// Must stay equal to the partial index predicate
/// `idx_commerce_payment_webhook_event_status`. A rejected delivery must never
/// appear here. Test-only: production code never enumerates the queue.
#[cfg(test)]
const REPLAYABLE_WEBHOOK_STATUSES: &[&str] = &["queued", "processing", "failed"];

/// Persists a rejected provider webhook (signature or normalization
/// failure) for forensics. Rejected events land under the system tenant `'0'`
/// because the tenant scope cannot be trusted before verification; the event
/// id is a stable fingerprint of the provider code and raw body so identical
/// replay attempts deduplicate.
pub async fn record_rejected_provider_webhook_postgres(
    pool: &Pool<Postgres>,
    provider_code: &str,
    body: &[u8],
    reason: &str,
) -> Result<(), CommerceServiceError> {
    let provider_code = provider_code.trim().to_ascii_lowercase();
    let now = current_timestamp_string();
    let event_id = format!(
        "rejected:{provider_code}:{}",
        crate::shared::stable_storage_id(&[
            "rejected-webhook",
            provider_code.as_str(),
            &sha256_hex(body)
        ])
    );
    sqlx::query(
        r#"
        INSERT INTO commerce_payment_webhook_event
            (id, tenant_id, organization_id, event_id, event_type, provider_code, payload, status,
             last_error, received_at, created_at, updated_at)
        VALUES ($1, '0', '0', $2, 'rejected', $3, '{}'::jsonb, $6, $4,
                $5::timestamptz, $5::timestamptz, $5::timestamptz)
        ON CONFLICT (tenant_id, event_id) DO NOTHING
        "#,
    )
    .bind(&event_id)
    .bind(&event_id)
    .bind(&provider_code)
    .bind(truncate_reason(reason))
    .bind(&now)
    .bind(REJECTED_WEBHOOK_STATUS)
    .execute(pool)
    .await
    .map_err(|error| store_error("failed to record rejected provider webhook", error))?;
    Ok(())
}

fn sha256_hex(body: &[u8]) -> String {
    sdkwork_utils_rust::sha256_hash(body)
}

fn truncate_reason(reason: &str) -> String {
    reason.chars().take(500).collect()
}

pub fn empty_ingest_outcome(
    webhook_event_id: String,
    replayed: bool,
) -> IngestProviderWebhookOutcome {
    IngestProviderWebhookOutcome {
        webhook_event_id,
        replayed,
        payment_attempt_id: None,
        applied_status: None,
        applied: false,
        rejected_reason: None,
        payment_attempt_context: None,
    }
}

pub(crate) async fn persist_webhook_event_postgres(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    insert: &WebhookEventInsert<'_>,
) -> Result<bool, CommerceServiceError> {
    let result = sqlx::query(
        r#"
        INSERT INTO commerce_payment_webhook_event
            (id, tenant_id, organization_id, event_id, event_type, provider_code, payload, status,
             last_error, received_at, created_at, updated_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8, $9,
                $10::timestamptz, $10::timestamptz, $10::timestamptz)
        ON CONFLICT (tenant_id, event_id) DO NOTHING
        "#,
    )
    .bind(insert.internal_id)
    .bind(insert.tenant_id)
    .bind(concrete_organization_scope(insert.organization_id))
    .bind(insert.provider_scoped_event_id)
    .bind(insert.event_type)
    .bind(insert.provider_code)
    .bind(insert.payload_json)
    .bind(insert.status)
    .bind(insert.last_error)
    .bind(insert.now)
    .execute(&mut **tx)
    .await
    .map_err(|error| store_error("failed to insert webhook event", error))?;
    Ok(result.rows_affected() == 1)
}
/// Ingests a genuine provider notification or provider status-query result.
/// Successful provider events must carry matching amount and currency facts.
pub async fn ingest_provider_webhook_postgres(
    pool: &Pool<Postgres>,
    command: IngestProviderWebhookCommand,
) -> Result<IngestProviderWebhookOutcome, CommerceServiceError> {
    ingest_provider_webhook_with_source_postgres(pool, command, WebhookSettlementSource::Provider)
        .await
}

/// Ingests a server-created development/test event after its caller has proved
/// the internal sandbox authorization boundary. This is intentionally a
/// separate entrypoint: provider payload flags cannot opt into trusted
/// synthetic settlement, and the provenance is persisted for safe replay.
pub async fn ingest_internal_synthetic_provider_webhook_postgres(
    pool: &Pool<Postgres>,
    command: IngestProviderWebhookCommand,
) -> Result<IngestProviderWebhookOutcome, CommerceServiceError> {
    ingest_provider_webhook_with_source_postgres(
        pool,
        command,
        WebhookSettlementSource::InternalSynthetic,
    )
    .await
}

/// Re-enters order settlement after a crash window in which the payment
/// attempt was settled but the order confirmation did not run. This entrypoint
/// is only for recovery/reconciliation callers holding the exact persisted
/// amount/currency, and the attempt must already be succeeded; it must never be
/// used for provider webhook verification.
pub async fn ingest_internal_converged_provider_webhook_postgres(
    pool: &Pool<Postgres>,
    command: IngestProviderWebhookCommand,
) -> Result<IngestProviderWebhookOutcome, CommerceServiceError> {
    ingest_provider_webhook_with_source_postgres(
        pool,
        command,
        WebhookSettlementSource::InternalConverged,
    )
    .await
}

async fn ingest_provider_webhook_with_source_postgres(
    pool: &Pool<Postgres>,
    command: IngestProviderWebhookCommand,
    settlement_source: WebhookSettlementSource,
) -> Result<IngestProviderWebhookOutcome, CommerceServiceError> {
    let provider_code = command.provider_code.trim().to_ascii_lowercase();
    if provider_code.is_empty() {
        return Err(CommerceServiceError::validation(
            "payment webhook provider code is required",
        ));
    }
    let provider_event_id = command.provider_event_id.trim();
    if provider_event_id.is_empty() {
        return Err(CommerceServiceError::validation(
            "payment webhook provider event id is required",
        ));
    }
    let now = current_timestamp_string();
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin webhook ingestion transaction", error))?;
    let out_trade_no = command
        .out_trade_no
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let command_tenant_id = command
        .tenant_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let command_organization_id = command
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if command_tenant_id.is_none() && command_organization_id.is_some() {
        return Err(CommerceServiceError::validation(
            "payment webhook organization scope requires tenant scope",
        ));
    }
    let attempt_identity = match out_trade_no {
        Some(out_trade_no) => {
            load_attempt_by_out_trade_no_postgres(
                &mut tx,
                &provider_code,
                out_trade_no,
                command_tenant_id,
                command_organization_id,
            )
            .await?
        }
        None => None,
    };
    let tenant_id = attempt_identity
        .as_ref()
        .map(|identity| identity.tenant_id.clone())
        .or_else(|| command_tenant_id.map(str::to_owned))
        .ok_or_else(|| {
            CommerceServiceError::validation(
                "payment webhook tenant scope could not be resolved safely",
            )
        })?;
    let organization_id = attempt_identity
        .as_ref()
        .and_then(|identity| identity.organization_id.clone())
        .or_else(|| command_organization_id.map(str::to_owned));
    let organization_id = concrete_organization_scope(organization_id.as_deref()).to_owned();
    let provider_scoped_event_id =
        provider_scoped_webhook_event_id(&provider_code, provider_event_id);
    let internal_id = webhook_event_storage_id(&tenant_id, &provider_scoped_event_id);
    let unmatched_reason = if attempt_identity.is_none() {
        Some(if out_trade_no.is_some() {
            "payment_attempt_not_found"
        } else {
            "out_trade_no_missing"
        })
    } else {
        None
    };
    let payload_json = build_stored_webhook_payload(WebhookEventPayloadInput {
        provider_code: &provider_code,
        provider_event_id,
        provider_scoped_event_id: &provider_scoped_event_id,
        event_type: command.event_type.as_deref(),
        out_trade_no,
        payment_status: command.payment_status.as_deref(),
        provider_payload: &command.payload,
        settlement_source,
        attempt_identity: attempt_identity.as_ref(),
        unmatched_reason,
    })?;
    let proposed_event_status = if attempt_identity.is_some() {
        WEBHOOK_EVENT_STATUS_QUEUED
    } else {
        WEBHOOK_EVENT_STATUS_FAILED
    };
    let insert = WebhookEventInsert {
        internal_id: &internal_id,
        tenant_id: &tenant_id,
        organization_id: Some(organization_id.as_str()),
        provider_scoped_event_id: &provider_scoped_event_id,
        event_type: command.event_type.as_deref().unwrap_or("payment"),
        provider_code: &provider_code,
        payload_json: &payload_json,
        status: proposed_event_status,
        last_error: unmatched_reason,
        now: &now,
    };
    let inserted = persist_webhook_event_postgres(&mut tx, &insert).await?;
    let (attempt_identity, payment_status, stored_source, stored_payload) = if inserted {
        (
            attempt_identity,
            command.payment_status.clone(),
            settlement_source,
            command.payload.clone(),
        )
    } else {
        let stored = load_existing_webhook_event_postgres(
            &mut tx,
            &tenant_id,
            &organization_id,
            &provider_scoped_event_id,
        )
        .await?;
        if stored.settlement_source != settlement_source {
            return Err(CommerceServiceError::conflict(
                "webhook idempotency identity conflicts with another settlement source",
            ));
        }
        (
            stored.attempt_identity,
            stored.payment_status,
            stored.settlement_source,
            stored.provider_payload,
        )
    };
    let Some(attempt_identity) = attempt_identity else {
        tx.commit()
            .await
            .map_err(|error| store_error("failed to commit unmatched webhook event", error))?;
        return Ok(empty_ingest_outcome(internal_id, !inserted));
    };
    // A duplicate delivery is validated against the original server-persisted
    // provider payload, never against replacement fields in the duplicate.
    let notified_amount = match stored_source {
        // The convergence event carries the persisted amount/currency in a
        // canonical, server-built payload, not a provider envelope.
        WebhookSettlementSource::InternalConverged => {
            crate::webhook_amount::extract_internal_converged_payment_amount(&stored_payload)
        }
        _ => {
            crate::webhook_amount::extract_notified_payment_amount(&provider_code, &stored_payload)
        }
    };
    let applied_payment_status = apply_webhook_payment_status_with_source_postgres(
        &mut tx,
        &attempt_identity,
        payment_status.as_deref(),
        &now,
        notified_amount.as_ref(),
        stored_source,
    )
    .await?;
    let applied_status = applied_payment_status.status.clone();
    let applied = applied_payment_status.applied;
    let payment_attempt_id = Some(attempt_identity.payment_attempt_id.clone());
    // The attempt context is loaded for every applied status (succeeded,
    // failed, canceled, closed) so the order side can react to payment
    // failures too — not only successes. It is None only when the webhook
    // did not resolve to an exact attempt.
    let payment_attempt_context = if applied_payment_status.applied {
        load_payment_webhook_attempt_context_by_id_postgres(
            &mut tx,
            &attempt_identity.payment_attempt_id,
            &attempt_identity.provider_code,
            Some(&attempt_identity.tenant_id),
            Some(&organization_id),
        )
        .await?
    } else {
        None
    };
    // Missing/mismatched settlement facts are terminal integrity refusals.
    // `dead` keeps them out of the automatic replay queue while preserving the
    // payload and reason for operator forensics and explicit manual replay.
    let (event_final_status, event_last_error) =
        if let Some(reason) = applied_payment_status.rejected_reason.as_deref() {
            (REJECTED_WEBHOOK_STATUS, Some(reason))
        } else {
            (WEBHOOK_EVENT_STATUS_PROCESSED, None)
        };
    sqlx::query(
        r#"
        UPDATE commerce_payment_webhook_event
        SET status = $1, processed_at = $2::timestamptz, updated_at = $2::timestamptz,
            last_error = $3
        WHERE id = CAST($4 AS TEXT)
          AND tenant_id = CAST($5 AS TEXT)
          AND organization_id = CAST($6 AS TEXT)
        "#,
    )
    .bind(event_final_status)
    .bind(&now)
    .bind(event_last_error)
    .bind(&internal_id)
    .bind(&tenant_id)
    .bind(&organization_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| store_error("failed to mark webhook event processed", error))?;
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit webhook ingestion transaction", error))?;
    Ok(IngestProviderWebhookOutcome {
        webhook_event_id: internal_id,
        replayed: !inserted,
        payment_attempt_id,
        applied_status,
        applied,
        rejected_reason: applied_payment_status.rejected_reason,
        payment_attempt_context,
    })
}
pub(crate) async fn load_existing_webhook_event_postgres(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    tenant_id: &str,
    organization_id: &str,
    provider_scoped_event_id: &str,
) -> Result<StoredWebhookPayload, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT provider_code, payload
        FROM commerce_payment_webhook_event
        WHERE tenant_id = CAST($1 AS TEXT)
          AND event_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
        FOR UPDATE
        "#,
    )
    .bind(tenant_id)
    .bind(provider_scoped_event_id)
    .bind(organization_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to load existing webhook event", error))?
    .ok_or_else(|| {
        CommerceServiceError::conflict(
            "webhook idempotency identity conflicts with another organization scope",
        )
    })?;
    let provider_code = string_cell(&row, "provider_code");
    let payload: serde_json::Value = row
        .try_get("payload")
        .map_err(|error| store_error("failed to decode stored webhook payload", error))?;
    let stored = parse_stored_webhook_payload(&payload.to_string())?;
    validate_stored_webhook_scope(
        &stored,
        provider_scoped_event_id,
        &provider_code,
        tenant_id,
        organization_id,
    )?;
    Ok(stored)
}
/// Result of applying a webhook payment status: the resulting status and
/// whether the webhook actually transitioned the payment. `applied=false`
/// marks a terminal-conflict ack (the webhook status conflicts with an
/// already-terminal state and nothing changed). `rejected_reason` is set when
/// settlement was refused for an integrity reason (e.g. missing or mismatched
/// notification amount/currency): the event is recorded as terminal `dead`
/// for forensics instead of acked as processed or queued for automatic replay.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct AppliedPaymentStatus {
    pub status: Option<String>,
    pub applied: bool,
    pub rejected_reason: Option<String>,
}

/// Whether a webhook status may transition the current payment state.
/// Same-state replays are allowed (at-least-once re-entry). Provider success
/// notifications may recover a payment previously recorded terminal
/// failed/canceled — money can still arrive on slow rails, and the order-side
/// late-payment machinery decides the order state (preserved terminal +
/// audit + suppressed fulfillment). All other transitions follow the
/// canonical payment state machine.
fn webhook_transition_allowed(current: &str, target: &str) -> bool {
    if current.eq_ignore_ascii_case(target) {
        return true;
    }
    if target.eq_ignore_ascii_case("succeeded")
        && matches!(
            current.trim().to_ascii_lowercase().as_str(),
            "failed" | "canceled" | "cancelled" | "closed"
        )
    {
        return true;
    }
    crate::shared::ensure_payment_status_transition(current, target).is_ok()
}

fn validate_webhook_settlement_facts(
    source: WebhookSettlementSource,
    notified: Option<&crate::webhook_amount::NotifiedWebhookAmount>,
    attempt_minor: i64,
    attempt_currency: Option<&str>,
) -> Option<AppliedPaymentStatus> {
    let reject = |reason: String| {
        Some(AppliedPaymentStatus {
            status: Some("succeeded".to_owned()),
            applied: false,
            rejected_reason: Some(reason),
        })
    };
    let Some(notified) = notified else {
        return if source == WebhookSettlementSource::InternalSynthetic {
            None
        } else {
            reject("payment_amount_missing: provider success notification has no amount".to_owned())
        };
    };
    if notified.minor != attempt_minor {
        return reject(format!(
            "payment_amount_mismatch: notified {} != attempt {attempt_minor}",
            notified.minor
        ));
    }
    let notified_currency = notified
        .currency
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if source != WebhookSettlementSource::InternalSynthetic {
        let Some(notified_currency) = notified_currency else {
            return reject(
                "payment_currency_missing: provider or converged success notification has no currency"
                    .to_owned(),
            );
        };
        let Some(attempt_currency) = attempt_currency else {
            return reject(
                "payment_attempt_currency_missing: payment attempt has no currency".to_owned(),
            );
        };
        if !notified_currency.eq_ignore_ascii_case(attempt_currency) {
            return reject(format!(
                "payment_currency_mismatch: notified {notified_currency} != attempt {attempt_currency}"
            ));
        }
    } else if let (Some(notified_currency), Some(attempt_currency)) =
        (notified_currency, attempt_currency)
    {
        // Trusted synthetic events may omit facts, but any facts they do carry
        // must still describe the exact attempt.
        if !notified_currency.eq_ignore_ascii_case(attempt_currency) {
            return reject(format!(
                "payment_currency_mismatch: notified {notified_currency} != attempt {attempt_currency}"
            ));
        }
    }
    None
}

/// A second succeeded attempt for the same order with a different provider
/// trade number. Reporting it would charge the order twice.
#[derive(Debug, Clone, Eq, PartialEq)]
struct SucceededAttemptConflict {
    payment_attempt_id: String,
    out_trade_no: String,
}

/// Fails closed when another attempt for the order already succeeded with a
/// different `out_trade_no`. The current attempt may only settle when every
/// other succeeded attempt is the same trade.
fn find_succeeded_attempt_conflict(
    current_attempt_id: &str,
    current_out_trade_no: &str,
    attempts: &[(String, String, String)],
) -> Option<SucceededAttemptConflict> {
    attempts
        .iter()
        .find(|(attempt_id, out_trade_no, status)| {
            attempt_id != current_attempt_id
                && out_trade_no.trim() != current_out_trade_no.trim()
                && matches!(
                    status.trim().to_ascii_lowercase().as_str(),
                    "succeeded" | "success" | "paid"
                )
        })
        .map(|(attempt_id, out_trade_no, _)| SucceededAttemptConflict {
            payment_attempt_id: attempt_id.clone(),
            out_trade_no: out_trade_no.clone(),
        })
}

/// Event type for an attempt status transition. `pending` has no lifecycle
/// event type: it is the creation state and never a callback outcome we record.
fn attempt_event_type(target_status: &str) -> Option<&'static str> {
    match target_status.trim().to_ascii_lowercase().as_str() {
        "processing" => Some(PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING),
        "succeeded" | "success" | "paid" => Some(PAYMENT_EVENT_TYPE_ATTEMPT_SUCCEEDED),
        "failed" => Some(PAYMENT_EVENT_TYPE_ATTEMPT_FAILED),
        "canceled" | "cancelled" => Some(PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED),
        "closed" => Some(PAYMENT_EVENT_TYPE_ATTEMPT_CLOSED),
        _ => None,
    }
}

fn webhook_event_source(source: WebhookSettlementSource) -> &'static str {
    match source {
        WebhookSettlementSource::Provider => PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK,
        WebhookSettlementSource::InternalSynthetic => PAYMENT_EVENT_SOURCE_SYSTEM,
        WebhookSettlementSource::InternalConverged => PAYMENT_EVENT_SOURCE_RECONCILIATION,
    }
}

pub async fn apply_webhook_payment_status_postgres(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    identity: &PaymentWebhookAttemptIdentity,
    payment_status: Option<&str>,
    now: &str,
    notified_amount: Option<&crate::webhook_amount::NotifiedWebhookAmount>,
) -> Result<AppliedPaymentStatus, CommerceServiceError> {
    apply_webhook_payment_status_with_source_postgres(
        tx,
        identity,
        payment_status,
        now,
        notified_amount,
        WebhookSettlementSource::Provider,
    )
    .await
}

pub(crate) async fn apply_webhook_payment_status_with_source_postgres(
    tx: &mut sqlx::Transaction<'_, Postgres>,
    identity: &PaymentWebhookAttemptIdentity,
    payment_status: Option<&str>,
    now: &str,
    notified_amount: Option<&crate::webhook_amount::NotifiedWebhookAmount>,
    settlement_source: WebhookSettlementSource,
) -> Result<AppliedPaymentStatus, CommerceServiceError> {
    let identity_organization_id =
        concrete_organization_scope(identity.organization_id.as_deref());
    let row = sqlx::query(
        r#"
        SELECT id, payment_intent_id, tenant_id, organization_id, owner_user_id, order_id, status,
               provider_code, out_trade_no, provider_transaction_id,
               CAST(amount AS BIGINT)::TEXT AS amount, currency_code
        FROM commerce_payment_attempt
        WHERE id = CAST($1 AS TEXT)
          AND payment_intent_id = CAST($2 AS TEXT)
          AND provider_code = CAST($3 AS TEXT)
          AND out_trade_no = CAST($4 AS TEXT)
          AND tenant_id = CAST($5 AS TEXT)
          AND organization_id = CAST($6 AS TEXT)
          AND owner_user_id = CAST($7 AS TEXT)
          AND order_id = CAST($8 AS TEXT)
          AND deleted_at IS NULL
        "#,
    )
    .bind(&identity.payment_attempt_id)
    .bind(&identity.payment_intent_id)
    .bind(&identity.provider_code)
    .bind(&identity.out_trade_no)
    .bind(&identity.tenant_id)
    .bind(identity_organization_id)
    .bind(&identity.owner_user_id)
    .bind(&identity.order_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to load exact payment attempt for webhook", error))?
    .ok_or_else(|| {
        CommerceServiceError::conflict("stored webhook payment attempt identity no longer exists")
    })?;
    let attempt_id = string_cell(&row, "id");
    let payment_intent_id = string_cell(&row, "payment_intent_id");
    let resolved_tenant_id = string_cell(&row, "tenant_id");
    let resolved_organization_raw = string_cell(&row, "organization_id");
    let resolved_organization_id =
        concrete_organization_scope(Some(resolved_organization_raw.as_str()));
    let owner_user_id = string_cell(&row, "owner_user_id");
    let order_id = string_cell(&row, "order_id");
    let Some(raw_status) = payment_status.filter(|value| !value.trim().is_empty()) else {
        return Ok(AppliedPaymentStatus {
            status: None,
            applied: false,
            rejected_reason: None,
        });
    };
    let Some(target_status) = map_provider_payment_status(&identity.provider_code, raw_status)
    else {
        return Ok(AppliedPaymentStatus {
            status: None,
            applied: false,
            rejected_reason: None,
        });
    };
    if settlement_source == WebhookSettlementSource::InternalConverged
        && (target_status != "succeeded"
            || !string_cell(&row, "status").eq_ignore_ascii_case("succeeded"))
    {
        return Ok(AppliedPaymentStatus {
            status: Some(target_status.to_owned()),
            applied: false,
            rejected_reason: Some(
                "payment_convergence_rejected: attempt is not already succeeded".to_owned(),
            ),
        });
    }
    // Signature verification proves provider provenance; these facts prove the
    // success describes THIS charge. Provider and converged successes fail
    // closed when either fact is absent. Only the separate server-authorized
    // synthetic ingestion path may omit both facts.
    if target_status == "succeeded" {
        let attempt_amount_minor =
            crate::shared::money_to_minor_units(&string_cell(&row, "amount"))?;
        let attempt_currency = row
            .try_get::<Option<String>, _>("currency_code")
            .map_err(|error| store_error("failed to decode payment attempt currency", error))?
            .map(|value| value.trim().to_ascii_uppercase())
            .filter(|value| !value.is_empty());
        if let Some(rejection) = validate_webhook_settlement_facts(
            settlement_source,
            notified_amount,
            attempt_amount_minor,
            attempt_currency.as_deref(),
        ) {
            tracing::warn!(
                target = "payment.webhook.settlement",
                provider_code = %identity.provider_code,
                out_trade_no = %identity.out_trade_no,
                rejected_reason = rejection.rejected_reason.as_deref().unwrap_or_default(),
                "payment success notification failed settlement integrity validation"
            );
            return Ok(rejection);
        }
    }
    let order_row = sqlx::query(
        r#"
        SELECT id
        FROM commerce_order
        WHERE tenant_id = CAST($1 AS TEXT)
          AND ((organization_id = CAST($2 AS TEXT)) OR (organization_id = '0' AND $3 IS NULL))
          AND owner_user_id = CAST($4 AS TEXT)
          AND id = CAST($5 AS TEXT)
        FOR UPDATE
        "#,
    )
    .bind(&resolved_tenant_id)
    .bind(resolved_organization_id.as_deref())
    .bind(resolved_organization_id.as_deref())
    .bind(&owner_user_id)
    .bind(&order_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to lock webhook owner order", error))?;
    if order_row.is_none() {
        return Err(CommerceServiceError::conflict(
            "payment webhook attempt references a missing or deleted order",
        ));
    }
    let identity_rows = sqlx::query(
        r#"
        SELECT id, payment_intent_id
        FROM commerce_payment_attempt
        WHERE provider_code = CAST($1 AS TEXT)
          AND out_trade_no = CAST($2 AS TEXT)
          AND tenant_id = CAST($3 AS TEXT)
          AND ((organization_id = CAST($4 AS TEXT)) OR (organization_id = '0' AND $5 IS NULL))
          AND deleted_at IS NULL
        ORDER BY id
        LIMIT 2
        "#,
    )
    .bind(&identity.provider_code)
    .bind(&identity.out_trade_no)
    .bind(&resolved_tenant_id)
    .bind(resolved_organization_id.as_deref())
    .bind(resolved_organization_id.as_deref())
    .fetch_all(&mut **tx)
    .await
    .map_err(|error| store_error("failed to revalidate webhook identity", error))?;
    match identity_rows.as_slice() {
        [identity]
            if string_cell(identity, "id") == attempt_id
                && string_cell(identity, "payment_intent_id") == payment_intent_id => {}
        [] => {
            return Err(CommerceServiceError::conflict(
                "payment webhook attempt disappeared during settlement",
            ));
        }
        _ => {
            return Err(CommerceServiceError::conflict(
                "multiple payment attempts match webhook identity",
            ));
        }
    }
    let intent_row = sqlx::query(
        r#"
        SELECT status
        FROM commerce_payment_intent
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND ((organization_id = CAST($3 AS TEXT)) OR (organization_id = '0' AND $4 IS NULL))
          AND owner_user_id = CAST($5 AS TEXT)
          AND order_id = CAST($6 AS TEXT)
          AND deleted_at IS NULL
        FOR UPDATE
        "#,
    )
    .bind(&payment_intent_id)
    .bind(&resolved_tenant_id)
    .bind(resolved_organization_id.as_deref())
    .bind(resolved_organization_id.as_deref())
    .bind(&owner_user_id)
    .bind(&order_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to lock webhook payment intent", error))?
    .ok_or_else(|| {
        CommerceServiceError::conflict(
            "payment webhook attempt references a missing or deleted payment intent",
        )
    })?;
    let intent_status = string_cell(&intent_row, "status");
    let attempt_row = sqlx::query(
        r#"
        SELECT status
        FROM commerce_payment_attempt
        WHERE id = CAST($1 AS TEXT)
          AND payment_intent_id = CAST($2 AS TEXT)
          AND provider_code = CAST($3 AS TEXT)
          AND out_trade_no = CAST($4 AS TEXT)
          AND tenant_id = CAST($5 AS TEXT)
          AND ((organization_id = CAST($6 AS TEXT)) OR (organization_id = '0' AND $7 IS NULL))
          AND owner_user_id = CAST($8 AS TEXT)
          AND order_id = CAST($9 AS TEXT)
          AND deleted_at IS NULL
        FOR UPDATE
        "#,
    )
    .bind(&attempt_id)
    .bind(&payment_intent_id)
    .bind(&identity.provider_code)
    .bind(&identity.out_trade_no)
    .bind(&resolved_tenant_id)
    .bind(resolved_organization_id.as_deref())
    .bind(resolved_organization_id.as_deref())
    .bind(&owner_user_id)
    .bind(&order_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to lock webhook payment attempt", error))?
    .ok_or_else(|| {
        CommerceServiceError::conflict("payment webhook attempt changed identity during settlement")
    })?;
    let attempt_status = string_cell(&attempt_row, "status");
    if target_status.eq_ignore_ascii_case("succeeded") {
        // Lock every attempt that belongs to this order before deciding whether
        // the success may be reported. The order lock above serializes competing
        // settlements; locking the attempt set makes the double-capture check
        // durable for callbacks that race through different attempts.
        let attempt_rows = sqlx::query(
            r#"
            SELECT id, out_trade_no, status
            FROM commerce_payment_attempt
            WHERE tenant_id = CAST($1 AS TEXT)
              AND ((organization_id = CAST($2 AS TEXT)) OR (organization_id = '0' AND $3 IS NULL))
              AND order_id = CAST($4 AS TEXT)
              AND deleted_at IS NULL
            ORDER BY id
            FOR UPDATE
            "#,
        )
        .bind(&resolved_tenant_id)
        .bind(resolved_organization_id.as_deref())
        .bind(resolved_organization_id.as_deref())
        .bind(&order_id)
        .fetch_all(&mut **tx)
        .await
        .map_err(|error| store_error("failed to lock order payment attempts", error))?;
        let attempts = attempt_rows
            .iter()
            .map(|row| {
                (
                    string_cell(row, "id"),
                    string_cell(row, "out_trade_no"),
                    string_cell(row, "status"),
                )
            })
            .collect::<Vec<_>>();
        if let Some(conflict) =
            find_succeeded_attempt_conflict(&attempt_id, &identity.out_trade_no, &attempts)
        {
            let attempt_amount = string_cell(&row, "amount");
            let attempt_currency_code = string_cell(&row, "currency_code");
            let provider_transaction_id = row
                .try_get::<Option<String>, _>("provider_transaction_id")
                .ok()
                .flatten();
            // Record the refusal durably without moving either attempt: the
            // second capture is never applied and the order is not notified a
            // second time.
            insert_payment_event(
                &mut *tx,
                &PaymentEvent {
                    tenant_id: &resolved_tenant_id,
                    organization_id: resolved_organization_id.as_deref(),
                    payment_intent_id: &payment_intent_id,
                    payment_attempt_id: Some(&attempt_id),
                    refund_id: None,
                    event_type: PAYMENT_EVENT_TYPE_ATTEMPT_FAILED,
                    from_status: Some(&attempt_status),
                    to_status: &attempt_status,
                    provider_code: Some(&identity.provider_code),
                    provider_transaction_id: provider_transaction_id.as_deref(),
                    out_trade_no: Some(&identity.out_trade_no),
                    amount: &attempt_amount,
                    currency_code: &attempt_currency_code,
                    source: webhook_event_source(settlement_source),
                    actor_id: None,
                    payload: serde_json::json!({
                        "rejection": "payment_double_capture",
                        "conflictingPaymentAttemptId": conflict.payment_attempt_id,
                        "conflictingOutTradeNo": conflict.out_trade_no,
                        "outTradeNo": identity.out_trade_no,
                        "orderId": order_id,
                    }),
                },
            )
            .await?;
            tracing::warn!(
                target = "payment.webhook.settlement",
                provider_code = %identity.provider_code,
                out_trade_no = %identity.out_trade_no,
                conflicting_out_trade_no = %conflict.out_trade_no,
                "payment success refusal: another attempt for this order already succeeded"
            );
            return Ok(AppliedPaymentStatus {
                status: Some(target_status.to_owned()),
                applied: false,
                rejected_reason: Some(format!(
                    "payment_double_capture: attempt {} already succeeded with out_trade_no {}",
                    conflict.payment_attempt_id, conflict.out_trade_no
                )),
            });
        }
    }
    if !intent_status.eq_ignore_ascii_case(target_status) {
        // A webhook that conflicts with a terminal intent state (e.g. a stale
        // failed notification after success) must be acked idempotently with
        // the current state instead of erroring into a PSP retry loop.
        if !webhook_transition_allowed(&intent_status, target_status) {
            return Ok(AppliedPaymentStatus {
                status: Some(intent_status),
                applied: false,
                rejected_reason: None,
            });
        }
        let updated = sqlx::query(
            r#"
            UPDATE commerce_payment_intent
            SET status = $1, updated_at = $2::timestamptz
            WHERE id = CAST($3 AS TEXT)
              AND tenant_id = CAST($4 AS TEXT)
              AND ((organization_id = CAST($5 AS TEXT)) OR (organization_id = '0' AND $6 IS NULL))
              AND deleted_at IS NULL
            "#,
        )
        .bind(target_status)
        .bind(now)
        .bind(&payment_intent_id)
        .bind(&resolved_tenant_id)
        .bind(&resolved_organization_id)
        .bind(&resolved_organization_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| store_error("failed to update payment intent from webhook", error))?;
        if updated.rows_affected() != 1 {
            return Err(CommerceServiceError::storage(
                "webhook payment intent update did not affect exactly one row",
            ));
        }
    }
    if !attempt_status.eq_ignore_ascii_case(target_status) {
        if !webhook_transition_allowed(&attempt_status, target_status) {
            return Ok(AppliedPaymentStatus {
                status: Some(attempt_status),
                applied: false,
                rejected_reason: None,
            });
        }
        let updated = sqlx::query(
            r#"
            UPDATE commerce_payment_attempt
            SET status = $1,
                updated_at = $2::timestamptz,
                paid_at = CASE
                    WHEN $1 = 'succeeded' THEN COALESCE(paid_at, $2::timestamptz)
                    ELSE paid_at
                END
            WHERE id = CAST($3 AS TEXT)
              AND payment_intent_id = CAST($4 AS TEXT)
              AND tenant_id = CAST($5 AS TEXT)
              AND ((organization_id = CAST($6 AS TEXT)) OR (organization_id = '0' AND $7 IS NULL))
              AND deleted_at IS NULL
            "#,
        )
        .bind(target_status)
        .bind(now)
        .bind(&attempt_id)
        .bind(&payment_intent_id)
        .bind(&resolved_tenant_id)
        .bind(&resolved_organization_id)
        .bind(&resolved_organization_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| store_error("failed to update payment attempt from webhook", error))?;
        if updated.rows_affected() != 1 {
            return Err(CommerceServiceError::storage(
                "webhook payment attempt update did not affect exactly one row",
            ));
        }
        if let Some(event_type) = attempt_event_type(target_status) {
            let attempt_amount = string_cell(&row, "amount");
            let attempt_currency_code = string_cell(&row, "currency_code");
            let provider_transaction_id = row
                .try_get::<Option<String>, _>("provider_transaction_id")
                .ok()
                .flatten();
            insert_payment_event(
                &mut *tx,
                &PaymentEvent {
                    tenant_id: &resolved_tenant_id,
                    organization_id: resolved_organization_id.as_deref(),
                    payment_intent_id: &payment_intent_id,
                    payment_attempt_id: Some(&attempt_id),
                    refund_id: None,
                    event_type,
                    from_status: Some(&attempt_status),
                    to_status: target_status,
                    provider_code: Some(&identity.provider_code),
                    provider_transaction_id: provider_transaction_id.as_deref(),
                    out_trade_no: Some(&identity.out_trade_no),
                    amount: &attempt_amount,
                    currency_code: &attempt_currency_code,
                    source: webhook_event_source(settlement_source),
                    actor_id: None,
                    payload: serde_json::json!({
                        "orderId": order_id,
                        "providerStatus": raw_status,
                    }),
                },
            )
            .await?;
        }
    }
    Ok(AppliedPaymentStatus {
        status: Some(target_status.to_owned()),
        applied: true,
        rejected_reason: None,
    })
}

#[cfg(test)]
mod tests {
    use super::webhook_transition_allowed;
    use super::{
        attempt_event_type, find_succeeded_attempt_conflict, validate_webhook_settlement_facts,
        AppliedPaymentStatus, REJECTED_WEBHOOK_STATUS, REPLAYABLE_WEBHOOK_STATUSES,
    };
    use crate::webhook_amount::NotifiedWebhookAmount;
    use crate::webhook_event_payload::WebhookSettlementSource;

    #[test]
    fn recovery_allows_terminal_failed_canceled_to_succeeded() {
        for current in [
            "failed",
            "canceled",
            "cancelled",
            "closed",
            "FAILED",
            "Canceled",
        ] {
            assert!(
                webhook_transition_allowed(current, "succeeded"),
                "{current} -> succeeded must be allowed for webhook recovery"
            );
        }
    }

    #[test]
    fn recovery_does_not_relax_other_directions() {
        // Stale failure/closure after success stays terminal-conflicted.
        assert!(!webhook_transition_allowed("succeeded", "failed"));
        assert!(!webhook_transition_allowed("succeeded", "canceled"));
        assert!(!webhook_transition_allowed("succeeded", "closed"));
        // Canonical transitions keep working (pending -> closed is legal).
        assert!(webhook_transition_allowed("pending", "closed"));
    }

    #[test]
    fn same_status_replays_are_allowed() {
        for status in ["succeeded", "failed", "pending", "canceled", "closed"] {
            assert!(
                webhook_transition_allowed(status, status),
                "{status} -> {status} must replay"
            );
        }
    }

    #[test]
    fn a_rejected_delivery_is_terminal_and_never_replayed() {
        // The schema's status CHECK offered no 'rejected' value, so an earlier
        // implementation wrote one and every rejected callback failed to record
        // (turning the intended 4xx into a 500 and leaving no audit row).
        // 'dead' records the delivery without queueing it for replay.
        assert_eq!(REJECTED_WEBHOOK_STATUS, "dead");
        assert!(
            !REPLAYABLE_WEBHOOK_STATUSES.contains(&REJECTED_WEBHOOK_STATUS),
            "a rejected delivery must never enter the replay queue"
        );
        // Guard the coupling: the replay-worker predicate is this same set, and
        // the schema CHECK must keep accepting every value we may write.
        for status in REPLAYABLE_WEBHOOK_STATUSES {
            assert_ne!(*status, REJECTED_WEBHOOK_STATUS);
        }
    }

    #[test]
    fn canonical_transitions_remain_allowed() {
        assert!(webhook_transition_allowed("pending", "succeeded"));
        assert!(webhook_transition_allowed("pending", "failed"));
        assert!(webhook_transition_allowed("created", "pending"));
    }

    fn notified(minor: i64, currency: Option<&str>) -> NotifiedWebhookAmount {
        NotifiedWebhookAmount {
            minor,
            currency: currency.map(str::to_owned),
        }
    }

    fn assert_rejected(result: Option<AppliedPaymentStatus>, reason_prefix: &str) {
        let result = result.expect("success must be rejected");
        assert!(!result.applied);
        assert_eq!(Some("succeeded".to_owned()), result.status);
        assert!(result
            .rejected_reason
            .as_deref()
            .is_some_and(|reason| reason.starts_with(reason_prefix)));
    }

    #[test]
    fn provider_success_with_missing_amount_is_rejected() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                None,
                8888,
                Some("CNY"),
            ),
            "payment_amount_missing:",
        );
    }

    #[test]
    fn provider_success_with_missing_currency_is_rejected() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                Some(&notified(8888, None)),
                8888,
                Some("CNY"),
            ),
            "payment_currency_missing:",
        );
    }

    #[test]
    fn provider_success_with_mismatched_amount_is_rejected() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                Some(&notified(8889, Some("CNY"))),
                8888,
                Some("CNY"),
            ),
            "payment_amount_mismatch:",
        );
    }

    #[test]
    fn provider_success_with_mismatched_currency_is_rejected() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                Some(&notified(8888, Some("USD"))),
                8888,
                Some("CNY"),
            ),
            "payment_currency_mismatch:",
        );
    }

    #[test]
    fn matching_provider_success_is_accepted_case_insensitively() {
        assert_eq!(
            None,
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                Some(&notified(8888, Some("cny"))),
                8888,
                Some("CNY"),
            )
        );
    }

    #[test]
    fn cny_only_provider_protocol_currency_still_has_to_match_the_attempt() {
        for (provider, payload) in [
            (
                "alipay",
                crate::webhook_amount::extract_notified_payment_amount(
                    "alipay",
                    &serde_json::json!({"total_amount": "88.88"}),
                ),
            ),
            (
                "wechat_pay",
                crate::webhook_amount::extract_notified_payment_amount(
                    "wechat_pay",
                    &serde_json::json!({"amount": {"total": 8888}}),
                ),
            ),
        ] {
            let notified = payload.expect("CNY-only provider amount");
            assert_eq!(Some("CNY".to_owned()), notified.currency);
            assert_eq!(
                None,
                validate_webhook_settlement_facts(
                    WebhookSettlementSource::Provider,
                    Some(&notified),
                    8888,
                    Some("CNY"),
                ),
                "{provider} CNY success must remain applicable"
            );
            assert_rejected(
                validate_webhook_settlement_facts(
                    WebhookSettlementSource::Provider,
                    Some(&notified),
                    8888,
                    Some("USD"),
                ),
                "payment_currency_mismatch:",
            );
        }
    }

    #[test]
    fn synthetic_success_without_facts_requires_the_internal_source() {
        assert_eq!(
            None,
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalSynthetic,
                None,
                8888,
                Some("CNY"),
            )
        );
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::Provider,
                None,
                8888,
                Some("CNY"),
            ),
            "payment_amount_missing:",
        );
    }

    #[test]
    fn convergence_still_requires_exact_settlement_facts() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalConverged,
                None,
                8888,
                Some("CNY"),
            ),
            "payment_amount_missing:",
        );
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalConverged,
                Some(&notified(8888, None)),
                8888,
                Some("CNY"),
            ),
            "payment_currency_missing:",
        );
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalConverged,
                Some(&notified(8888, Some("USD"))),
                8888,
                Some("CNY"),
            ),
            "payment_currency_mismatch:",
        );
        assert_eq!(
            None,
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalConverged,
                Some(&notified(8888, Some("CNY"))),
                8888,
                Some("CNY"),
            )
        );
    }

    #[test]
    fn synthetic_facts_cannot_mismatch_the_attempt() {
        assert_rejected(
            validate_webhook_settlement_facts(
                WebhookSettlementSource::InternalSynthetic,
                Some(&notified(8889, Some("CNY"))),
                8888,
                Some("CNY"),
            ),
            "payment_amount_mismatch:",
        );
    }

    #[test]
    fn double_capture_guard_fails_closed_for_a_second_succeeded_trade() {
        let attempts = vec![
            (
                "attempt-a".to_owned(),
                "trade-a".to_owned(),
                "succeeded".to_owned(),
            ),
            (
                "attempt-b".to_owned(),
                "trade-b".to_owned(),
                "pending".to_owned(),
            ),
        ];
        let conflict = find_succeeded_attempt_conflict("attempt-b", "trade-b", &attempts)
            .expect("a different succeeded trade must fail closed");
        assert_eq!("attempt-a", conflict.payment_attempt_id);
        assert_eq!("trade-a", conflict.out_trade_no);
    }

    #[test]
    fn double_capture_guard_allows_same_trade_replays_and_pending_siblings() {
        let attempts = vec![
            (
                "attempt-a".to_owned(),
                "trade-a".to_owned(),
                "succeeded".to_owned(),
            ),
            (
                "attempt-b".to_owned(),
                "trade-b".to_owned(),
                "pending".to_owned(),
            ),
        ];
        assert_eq!(
            None,
            find_succeeded_attempt_conflict("attempt-a", "trade-a", &attempts)
        );
        // A sibling that has not succeeded is not a competing capture.
        assert_eq!(
            None,
            find_succeeded_attempt_conflict("attempt-a", "trade-a", &attempts[1..])
        );
    }

    #[test]
    fn lifecycle_event_types_cover_terminal_attempt_states_but_not_pending() {
        for (status, expected) in [
            ("processing", "attempt_processing"),
            ("succeeded", "attempt_succeeded"),
            ("failed", "attempt_failed"),
            ("canceled", "attempt_canceled"),
            ("closed", "attempt_closed"),
        ] {
            assert_eq!(Some(expected), attempt_event_type(status));
        }
        assert_eq!(None, attempt_event_type("pending"));
    }
}
