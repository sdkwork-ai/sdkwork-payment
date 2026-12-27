//! Refund webhook ingestion（退款通知入库，payment 域）。
//!
//! Provider refund notifications (WeChat `REFUND.*`, Stripe `charge.refunded`,
//! Alipay refund async notify) are ingested through this independent flow:
//! the event is persisted idempotently, the provider refund facts are parsed
//! from the payload, the exact `commerce_refund` is resolved by `refund_no`
//! (the order gateway submits `refund_no` as the provider `out_refund_no`),
//! and the refund status machine is advanced. The order domain consumes the
//! outcome to link the order/after-sales state.
//!
//! This module mirrors `postgres_webhook_ingestion` but is a separate flow
//! system: payment notifications settle payments, refund notifications
//! settle refunds. They share only the event persistence helpers.

use sdkwork_contract_service::CommerceServiceError;
use serde_json::Value;
use sqlx::{Pool, Postgres, Row, Transaction};

use crate::payment_attempt_context::{
    load_attempt_by_out_trade_no_postgres, PaymentWebhookAttemptContext,
    PaymentWebhookAttemptIdentity,
};
use crate::payment_event::{
    insert_payment_event, PaymentEvent, PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK,
    PAYMENT_EVENT_TYPE_REFUND_FAILED, PAYMENT_EVENT_TYPE_REFUND_PROCESSING,
    PAYMENT_EVENT_TYPE_REFUND_SUCCEEDED,
};
use crate::postgres_refund::insert_refund_event;
use crate::postgres_webhook_ingestion::{
    persist_webhook_event_postgres, IngestProviderWebhookCommand,
};
use crate::shared::{
    concrete_organization_scope, current_timestamp_string, store_error, string_cell,
};
use crate::webhook_event_payload::{
    build_stored_webhook_payload, provider_scoped_webhook_event_id, webhook_event_storage_id,
    WebhookEventInsert, WebhookEventPayloadInput, WebhookSettlementSource,
    WEBHOOK_EVENT_STATUS_FAILED, WEBHOOK_EVENT_STATUS_PROCESSED, WEBHOOK_EVENT_STATUS_QUEUED,
};
use crate::webhook_status::map_provider_refund_status;

/// Refund event type recorded on `commerce_refund_event` for webhook-driven
/// transitions (matches the table CHECK constraint).
const REFUND_EVENT_TYPE_STATUS_CHANGED: &str = "status_changed";

/// Canonical commerce refund terminal statuses that a webhook must never
/// overwrite (a succeeded refund is final; a failed refund can retry).
const REFUND_STATUS_SUCCEEDED: &str = "succeeded";
const REFUND_STATUS_PROCESSING: &str = "processing";
const REFUND_STATUS_FAILED: &str = "failed";

/// Refund facts parsed from a provider refund notification payload.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ParsedRefundNotifyFacts {
    pub refund_no: Option<String>,
    pub refund_status: Option<String>,
    pub refund_amount: Option<String>,
}

/// Resolved refund context returned after the refund status machine applied
/// the provider notification.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct IngestedRefundContext {
    pub refund_id: String,
    pub refund_no: String,
    pub order_id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub status: String,
    pub amount: String,
}

/// Outcome of refund webhook ingestion, projected for the order domain.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct IngestProviderRefundWebhookOutcome {
    pub webhook_event_id: String,
    pub replayed: bool,
    pub refund: Option<IngestedRefundContext>,
    pub payment_attempt_context: Option<PaymentWebhookAttemptContext>,
}

/// Outcome of applying a refund notification to the refund state machine.
#[derive(Debug, Clone, Eq, PartialEq)]
enum RefundWebhookApply {
    /// No `refund_no` in the notification — nothing to resolve.
    NotAttempted,
    /// No `commerce_refund` matches the notification's refund_no.
    RefundNotFound,
    /// The notification omits or cannot parse the required refund amount.
    RejectedAmountMissing,
    /// The notification names a different amount than the stored refund; the
    /// state machine was not advanced and the event is terminal.
    RejectedAmountMismatch,
    /// The provider or persisted refund/payment currency is missing or invalid.
    RejectedCurrencyMissing,
    /// The provider currency differs from the persisted refund/payment currency.
    RejectedCurrencyMismatch,
    /// The (possibly unchanged) refund state after applying the notification.
    Applied(IngestedRefundContext),
}

impl RefundWebhookApply {
    fn context(&self) -> Option<IngestedRefundContext> {
        match self {
            RefundWebhookApply::Applied(context) => Some(context.clone()),
            _ => None,
        }
    }

    fn rejection_reason(&self) -> Option<&'static str> {
        match self {
            RefundWebhookApply::RejectedAmountMissing => Some("refund_amount_missing_or_invalid"),
            RefundWebhookApply::RejectedAmountMismatch => Some("refund_amount_mismatch"),
            RefundWebhookApply::RejectedCurrencyMissing => {
                Some("refund_currency_missing_or_invalid")
            }
            RefundWebhookApply::RejectedCurrencyMismatch => Some("refund_currency_mismatch"),
            _ => None,
        }
    }
}

/// Ingests a provider refund notification idempotently and advances the
/// refund status machine. The event is persisted with the same identity rules
/// as payment webhooks; unmatched refunds (missing/unknown refund_no) are
/// stored as failed events for forensics and acked without side effects.
pub async fn ingest_provider_refund_webhook_postgres(
    pool: &Pool<Postgres>,
    command: IngestProviderWebhookCommand,
) -> Result<IngestProviderRefundWebhookOutcome, CommerceServiceError> {
    let provider_code = command.provider_code.trim().to_ascii_lowercase();
    if provider_code.is_empty() {
        return Err(CommerceServiceError::validation(
            "refund webhook provider code is required",
        ));
    }
    let provider_event_id = command.provider_event_id.trim();
    if provider_event_id.is_empty() {
        return Err(CommerceServiceError::validation(
            "refund webhook provider event id is required",
        ));
    }
    let now = current_timestamp_string();
    let mut tx = pool.begin().await.map_err(|error| {
        store_error(
            "failed to begin refund webhook ingestion transaction",
            error,
        )
    })?;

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
            "refund webhook organization scope requires tenant scope",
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
                "refund webhook tenant scope could not be resolved safely",
            )
        })?;
    let organization_id = attempt_identity
        .as_ref()
        .and_then(|identity| identity.organization_id.clone())
        .or_else(|| command_organization_id.map(str::to_owned));
    let organization_id = concrete_organization_scope(organization_id.as_deref()).to_owned();

    // Select the first persisted payload before any refund mutation. A
    // duplicate's replacement facts must never produce side effects.
    let incoming_facts = parse_refund_notify_facts(&command.payload);
    let provider_scoped_event_id =
        provider_scoped_webhook_event_id(&provider_code, provider_event_id);
    let internal_id = webhook_event_storage_id(&tenant_id, &provider_scoped_event_id);
    let initial_reason = if incoming_facts.refund_no.is_none() {
        Some("refund_no_missing")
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
        settlement_source: WebhookSettlementSource::Provider,
        attempt_identity: attempt_identity.as_ref(),
        unmatched_reason: initial_reason,
    })?;
    let insert = WebhookEventInsert {
        internal_id: &internal_id,
        tenant_id: &tenant_id,
        organization_id: Some(organization_id.as_str()),
        provider_scoped_event_id: &provider_scoped_event_id,
        event_type: command.event_type.as_deref().unwrap_or("refund"),
        provider_code: &provider_code,
        payload_json: &payload_json,
        status: if initial_reason.is_none() {
            WEBHOOK_EVENT_STATUS_QUEUED
        } else {
            WEBHOOK_EVENT_STATUS_FAILED
        },
        last_error: initial_reason,
        now: &now,
    };
    let inserted = persist_webhook_event_postgres(&mut tx, &insert).await?;
    let stored_payload = load_stored_webhook_payload_json(
        &mut tx,
        &tenant_id,
        &organization_id,
        &provider_scoped_event_id,
    )
    .await?
    .ok_or_else(|| CommerceServiceError::conflict("persisted refund webhook payload is missing"))?;
    let provider_payload = stored_payload.get("providerPayload").ok_or_else(|| {
        CommerceServiceError::conflict("persisted refund webhook provider payload is missing")
    })?;
    let facts = parse_refund_notify_facts(provider_payload);
    let notified_refund_minor = facts
        .refund_amount
        .as_deref()
        .and_then(crate::webhook_amount::parse_notified_refund_minor);
    let notified_refund_currency = extract_notified_refund_currency(provider_payload);
    let applied = match facts.refund_no.as_deref() {
        Some(refund_no) => {
            apply_webhook_refund_status_postgres(
                &mut tx,
                &provider_code,
                &tenant_id,
                &organization_id,
                refund_no,
                facts.refund_status.as_deref(),
                notified_refund_minor,
                notified_refund_currency.as_deref(),
                &now,
            )
            .await?
        }
        None => RefundWebhookApply::NotAttempted,
    };
    let refund = applied.context();

    let rejection_reason = applied.rejection_reason();
    let event_status = if rejection_reason.is_some() {
        "dead"
    } else if refund.is_some() {
        WEBHOOK_EVENT_STATUS_PROCESSED
    } else {
        WEBHOOK_EVENT_STATUS_FAILED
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
    .bind(event_status)
    .bind(&now)
    .bind(rejection_reason)
    .bind(&internal_id)
    .bind(&tenant_id)
    .bind(&organization_id)
    .execute(&mut *tx)
    .await
    .map_err(|error| store_error("failed to mark refund webhook event processed", error))?;

    let payment_attempt_context = if refund.is_none() {
        None
    } else {
        match attempt_identity.as_ref() {
            Some(identity) => {
                load_payment_webhook_attempt_context_by_identity(&mut tx, identity, &provider_code)
                    .await?
            }
            None => None,
        }
    };

    tx.commit().await.map_err(|error| {
        store_error(
            "failed to commit refund webhook ingestion transaction",
            error,
        )
    })?;

    Ok(IngestProviderRefundWebhookOutcome {
        webhook_event_id: internal_id,
        replayed: !inserted,
        refund,
        payment_attempt_context,
    })
}

/// Parses the standard refund facts from a provider refund notification
/// payload. Key aliases cover WeChat/Stripe/Alipay field naming, including the
/// provider-specific envelopes:
///
/// - WeChat: the decrypted resource lives under `resource_plaintext`
///   (`out_refund_no`/`refund_status`/`refund_amount`);
/// - Stripe: the refund object lives under `data.object` (`id`, `status`,
///   `amount`, and the local `refund_no` carried as `metadata.refund_no`);
/// - Alipay / sandbox: flat top-level fields.
pub fn parse_refund_notify_facts(payload: &Value) -> ParsedRefundNotifyFacts {
    // Candidate objects searched in order, each with layer-appropriate keys:
    // the top-level `id` of a WeChat envelope is the *event* id and must not
    // be treated as a refund id; Stripe's refund id lives on `data.object`.
    let top_level_keys: &[&str] = &[
        "out_refund_no",
        "outRefundNo",
        "refund_no",
        "refundNo",
        "out_biz_no",
        "outBizNo",
        "refund_id",
        "refundId",
    ];
    let object_level_keys: &[&str] = &[
        "out_refund_no",
        "outRefundNo",
        "refund_no",
        "refundNo",
        "refund_id",
        "refundId",
        "id",
    ];
    let plaintext = payload.get("resource_plaintext");
    let object = payload.get("data").and_then(|data| data.get("object"));
    let refund_no = top_level_keys
        .iter()
        .find_map(|key| json_string(payload, &[*key]))
        .or_else(|| plaintext.and_then(|candidate| json_string(candidate, top_level_keys)))
        .or_else(|| {
            object.and_then(|candidate| {
                // Stripe carries the local refund_no as metadata.refund_no;
                // the object `id` is only a fallback when metadata is absent.
                candidate
                    .get("metadata")
                    .and_then(|metadata| json_string(metadata, &["refund_no", "refundNo"]))
                    .or_else(|| json_string(candidate, object_level_keys))
            })
        });
    let refund_status = layered_json_string(
        payload,
        plaintext,
        object,
        &[
            "refund_status",
            "refundStatus",
            "refund_state",
            "refundState",
            "status",
        ],
    );
    let refund_amount = layered_json_string(
        payload,
        plaintext,
        object,
        &[
            "refund_amount",
            "refundAmount",
            "refund_fee",
            "refundFee",
            "amount",
            "total_amount",
            "totalAmount",
        ],
    );
    ParsedRefundNotifyFacts {
        refund_no: refund_no
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        refund_status: refund_status
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        refund_amount: refund_amount
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
    }
}

fn extract_notified_refund_currency(payload: &Value) -> Option<String> {
    let plaintext = payload.get("resource_plaintext");
    let object = payload.get("data").and_then(|data| data.get("object"));
    layered_json_string(
        payload,
        plaintext,
        object,
        &["currency", "currency_code", "currencyCode"],
    )
    .and_then(|value| normalize_currency_code(&value))
}

fn normalize_currency_code(value: &str) -> Option<String> {
    let value = value.trim().to_ascii_uppercase();
    (value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_alphabetic())).then_some(value)
}

fn json_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match value.get(*key) {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Number(value)) => Some(value.to_string()),
        _ => None,
    })
}

/// Looks up a field across the top-level payload, the WeChat decrypted
/// `resource_plaintext`, and the Stripe `data.object`, in that order.
fn layered_json_string(
    payload: &Value,
    plaintext: Option<&Value>,
    object: Option<&Value>,
    keys: &[&str],
) -> Option<String> {
    json_string(payload, keys)
        .or_else(|| plaintext.and_then(|candidate| json_string(candidate, keys)))
        .or_else(|| object.and_then(|candidate| json_string(candidate, keys)))
}

/// Resolves the exact refund by `refund_no` and advances the refund status
/// machine from the provider notification. Terminal states are preserved:
/// a succeeded refund is never overwritten; a failed refund may retry to
/// processing. Money-affecting transitions (processing, succeeded) refuse a
/// notification whose parsed amount or currency disagrees with the stored
/// refund/payment facts.
async fn apply_webhook_refund_status_postgres(
    tx: &mut Transaction<'_, Postgres>,
    provider_code: &str,
    tenant_id: &str,
    organization_id: &str,
    refund_no: &str,
    raw_status: Option<&str>,
    notified_refund_minor: Option<i64>,
    notified_refund_currency: Option<&str>,
    now: &str,
) -> Result<RefundWebhookApply, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT r.id, r.order_id, r.payment_attempt_id, r.status,
               CAST(COALESCE(r.amount, 0) AS BIGINT)::TEXT AS amount,
               r.currency_code AS refund_currency_code,
               a.currency_code AS attempt_currency_code,
               a.payment_intent_id, a.provider_code, a.out_trade_no
        FROM commerce_refund r
        LEFT JOIN commerce_payment_attempt a
          ON a.id = r.payment_attempt_id
         AND a.tenant_id = r.tenant_id
         AND a.organization_id = r.organization_id
         AND a.deleted_at IS NULL
        WHERE r.tenant_id = CAST($1 AS TEXT)
          AND r.refund_no = CAST($2 AS TEXT)
          AND r.organization_id = CAST($3 AS TEXT)
          AND r.deleted_at IS NULL
        LIMIT 1
        FOR UPDATE OF r
        "#,
    )
    .bind(tenant_id)
    .bind(refund_no)
    .bind(organization_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to load refund for webhook", error))?;
    let Some(row) = row else {
        return Ok(RefundWebhookApply::RefundNotFound);
    };
    let refund_id = string_cell(&row, "id");
    let order_id = string_cell(&row, "order_id");
    let amount = string_cell(&row, "amount");
    let current_status = string_cell(&row, "status");
    let refund_currency_code = string_cell(&row, "refund_currency_code");
    let payment_attempt_id = string_cell(&row, "payment_attempt_id");
    let payment_intent_id = string_cell(&row, "payment_intent_id");
    if payment_intent_id.trim().is_empty() {
        return Err(CommerceServiceError::storage(
            "refund payment attempt has no payment intent",
        ));
    }
    let out_trade_no = string_cell(&row, "out_trade_no");

    let Some(target_status) = map_provider_refund_status_raw(provider_code, raw_status) else {
        return Ok(RefundWebhookApply::Applied(IngestedRefundContext {
            refund_id,
            refund_no: refund_no.to_owned(),
            order_id,
            tenant_id: tenant_id.to_owned(),
            organization_id: Some(organization_id.to_owned()),
            status: current_status,
            amount,
        }));
    };
    // Settlement integrity: only transitions that move money (processing,
    // succeeded) are gated on exact amount/currency facts; failed/closed
    // notifications carry no payout and must always be able to land.
    if matches!(
        target_status,
        REFUND_STATUS_SUCCEEDED | REFUND_STATUS_PROCESSING
    ) {
        let Some(notified_minor) = notified_refund_minor else {
            tracing::warn!(
                target = "payment.refund.webhook",
                refund_no = refund_no,
                "provider refund notification has no parsable amount; refusing transition"
            );
            return Ok(RefundWebhookApply::RejectedAmountMissing);
        };
        let stored_minor = crate::shared::money_to_minor_units(&amount)?;
        if notified_minor != stored_minor {
            tracing::warn!(
                target = "payment.refund.webhook",
                refund_no = refund_no,
                notified_minor = notified_minor,
                stored_minor = stored_minor,
                "provider refund notification amount does not match the stored refund; refusing transition"
            );
            return Ok(RefundWebhookApply::RejectedAmountMismatch);
        }
        let notified_currency = notified_refund_currency.and_then(normalize_currency_code);
        let refund_currency = row
            .try_get::<Option<String>, _>("refund_currency_code")
            .map_err(|error| store_error("failed to decode refund currency", error))?
            .and_then(|value| normalize_currency_code(&value));
        let attempt_currency = row
            .try_get::<Option<String>, _>("attempt_currency_code")
            .map_err(|error| {
                store_error("failed to decode refund payment attempt currency", error)
            })?
            .and_then(|value| normalize_currency_code(&value));
        let (Some(notified_currency), Some(refund_currency), Some(attempt_currency)) =
            (notified_currency, refund_currency, attempt_currency)
        else {
            tracing::warn!(
                target = "payment.refund.webhook",
                refund_no = refund_no,
                "provider refund notification or persisted refund/payment currency is missing or invalid; refusing transition"
            );
            return Ok(RefundWebhookApply::RejectedCurrencyMissing);
        };
        if notified_currency != refund_currency || notified_currency != attempt_currency {
            tracing::warn!(
                target = "payment.refund.webhook",
                refund_no = refund_no,
                notified_currency = notified_currency,
                refund_currency = refund_currency,
                attempt_currency = attempt_currency,
                "provider refund notification currency does not match the stored refund/payment; refusing transition"
            );
            return Ok(RefundWebhookApply::RejectedCurrencyMismatch);
        }
    }
    let Some((event_type, from_status)) = refund_status_transition(&current_status, target_status)
    else {
        // Terminal-preserved replay (e.g. succeeded → succeeded) reports the
        // current state without rewriting history.
        return Ok(RefundWebhookApply::Applied(IngestedRefundContext {
            refund_id,
            refund_no: refund_no.to_owned(),
            order_id,
            tenant_id: tenant_id.to_owned(),
            organization_id: Some(organization_id.to_owned()),
            status: current_status,
            amount,
        }));
    };

    sqlx::query(
        r#"
        UPDATE commerce_refund
        SET status = $1,
            version = version + 1,
            updated_at = $2::timestamptz
        WHERE id = $3
          AND tenant_id = $4
          AND organization_id = $6
          AND status = $5
        "#,
    )
    .bind(target_status)
    .bind(now)
    .bind(&refund_id)
    .bind(tenant_id)
    .bind(&current_status)
    .bind(organization_id)
    .execute(&mut **tx)
    .await
    .map_err(|error| store_error("failed to advance refund webhook status", error))?;

    // The webhook audit key includes the transition so distinct status
    // changes on one refund each produce their own event; replays of the same
    // transition still deduplicate (same from→to).
    let webhook_event_key = format!("webhook:{refund_no}:{from_status}:{target_status}");
    insert_refund_event(
        tx,
        tenant_id,
        Some(organization_id),
        &refund_id,
        event_type,
        Some(from_status.as_str()),
        target_status,
        "system",
        Some("refund-webhook"),
        &webhook_event_key,
        &webhook_event_key,
        now,
    )
    .await?;
    let event_type = match target_status {
        REFUND_STATUS_SUCCEEDED => PAYMENT_EVENT_TYPE_REFUND_SUCCEEDED,
        REFUND_STATUS_PROCESSING => PAYMENT_EVENT_TYPE_REFUND_PROCESSING,
        _ => PAYMENT_EVENT_TYPE_REFUND_FAILED,
    };
    insert_payment_event(
        tx,
        &PaymentEvent {
            tenant_id,
            organization_id: Some(organization_id),
            payment_intent_id: &payment_intent_id,
            payment_attempt_id: Some(&payment_attempt_id),
            refund_id: Some(&refund_id),
            event_type,
            from_status: Some(from_status.as_str()),
            to_status: target_status,
            provider_code: Some(provider_code),
            provider_transaction_id: None,
            out_trade_no: Some(&out_trade_no),
            amount: &amount,
            currency_code: &refund_currency_code,
            source: PAYMENT_EVENT_SOURCE_PROVIDER_CALLBACK,
            actor_id: Some("refund-webhook"),
            payload: serde_json::json!({
                "refundNo": refund_no,
                "orderId": order_id,
                "providerStatus": raw_status,
            }),
        },
    )
    .await?;

    Ok(RefundWebhookApply::Applied(IngestedRefundContext {
        refund_id,
        refund_no: refund_no.to_owned(),
        order_id,
        tenant_id: tenant_id.to_owned(),
        organization_id: Some(organization_id.to_owned()),
        status: target_status.to_owned(),
        amount,
    }))
}

/// Maps the raw provider refund status (refund_status field value or event
/// type suffix) to a commerce refund status; `None` keeps the refund
/// untouched but still reports its current state.
///
/// The status vocabulary belongs to the notifying provider, exactly like
/// `map_provider_payment_status`: a WeChat payload must not be decoded with the
/// Stripe or Alipay vocabulary (and vice versa), because a status one provider
/// does not define would otherwise be silently accepted through another
/// provider's table. Event-type suffix inference stays provider-independent
/// because it is the provider-neutral envelope convention.
fn map_provider_refund_status_raw(
    provider_code: &str,
    raw_status: Option<&str>,
) -> Option<&'static str> {
    let raw_status = raw_status
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    map_provider_refund_status(provider_code, raw_status).or_else(|| {
        // Event-type suffix inference: REFUND.SUCCESS / REFUND.CLOSED /
        // REFUND.ABNORMAL carry the outcome when no status field exists.
        match raw_status.to_ascii_uppercase().as_str() {
            "REFUND.SUCCESS" | "REFUND_SUCCESS" => Some(REFUND_STATUS_SUCCEEDED),
            "REFUND.CLOSED" | "REFUND_FAILED" => Some(REFUND_STATUS_FAILED),
            // `REFUND.ABNORMAL` is a refund exception, not a terminal failure:
            // the same refund cannot be retried under its out_refund_no, so it
            // stays processing (matches the provider query path).
            "REFUND.PROCESSING" | "REFUND.ABNORMAL" => Some(REFUND_STATUS_PROCESSING),
            _ => None,
        }
    })
}

/// Validated refund state transition: returns the event type and from-status
/// when the transition is allowed, or `None` for terminal-preserved replays.
///
/// Allowedness is delegated to the single domain validator
/// (`validate_refund_wire_transition`) so webhook ingestion cannot drift from
/// the repository and API enforcement; same-status redeliveries are replays
/// and emit no event.
fn refund_status_transition(current: &str, target: &str) -> Option<(&'static str, String)> {
    if current.eq_ignore_ascii_case(target) {
        return None;
    }
    if crate::shared::ensure_refund_status_transition(Some(current), target).is_err() {
        return None;
    }
    Some((REFUND_EVENT_TYPE_STATUS_CHANGED, current.to_owned()))
}

#[cfg(test)]
mod transition_tests {
    #[test]
    fn webhook_transitions_follow_the_domain_machine() {
        use super::refund_status_transition;
        // Terminal states are preserved across redeliveries.
        for (current, target) in [
            ("succeeded", "processing"),
            ("succeeded", "failed"),
            ("canceled", "succeeded"),
            ("failed", "failed"),
            ("processing", "processing"),
        ] {
            assert!(
                refund_status_transition(current, target).is_none(),
                "{current} -> {target} must be a preserved replay"
            );
        }
        // Legal transitions emit the status-changed event.
        for (current, target) in [
            ("submitted", "processing"),
            ("submitted", "succeeded"),
            ("submitted", "failed"),
            ("processing", "succeeded"),
            ("failed", "processing"),
            ("failed", "succeeded"),
        ] {
            let (event, from) = refund_status_transition(current, target)
                .unwrap_or_else(|| panic!("{current} -> {target} must be allowed"));
            assert_eq!(from, current);
            assert!(!event.is_empty());
        }
    }
}

/// Loads the stored webhook event payload JSON (for replay forensics and
/// re-application) within the ingestion transaction.
async fn load_stored_webhook_payload_json(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    organization_id: &str,
    provider_scoped_event_id: &str,
) -> Result<Option<Value>, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT payload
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
    .map_err(|error| store_error("failed to load stored refund webhook payload", error))?;
    let Some(row) = row else {
        return Ok(None);
    };
    let payload: Value = row
        .try_get("payload")
        .map_err(|error| store_error("failed to decode stored refund webhook payload", error))?;
    Ok(Some(payload))
}

async fn load_payment_webhook_attempt_context_by_identity(
    tx: &mut Transaction<'_, Postgres>,
    identity: &PaymentWebhookAttemptIdentity,
    provider_code: &str,
) -> Result<Option<PaymentWebhookAttemptContext>, CommerceServiceError> {
    // `None` = genuinely absent (attempt not resolvable); a transient DB error
    // must abort the ingestion instead of masquerading as "not found".
    crate::payment_attempt_context::load_payment_webhook_attempt_context_by_id_postgres(
        tx,
        &identity.payment_attempt_id,
        provider_code,
        Some(&identity.tenant_id),
        identity.organization_id.as_deref(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_wechat_refund_facts() {
        let facts = parse_refund_notify_facts(&json!({
            "out_refund_no": "RF-123",
            "refund_status": "SUCCESS",
            "refund_amount": 100,
        }));
        assert_eq!(Some("RF-123".to_owned()), facts.refund_no);
        assert_eq!(Some("SUCCESS".to_owned()), facts.refund_status);
        assert_eq!(Some("100".to_owned()), facts.refund_amount);
    }

    #[test]
    fn parses_stripe_refund_facts_with_camel_case() {
        let facts = parse_refund_notify_facts(&json!({
            "refundId": "re_123",
            "status": "succeeded",
            "amount": "50",
        }));
        assert_eq!(Some("re_123".to_owned()), facts.refund_no);
        assert_eq!(Some("succeeded".to_owned()), facts.refund_status);
        assert_eq!(Some("50".to_owned()), facts.refund_amount);
    }

    #[test]
    fn parses_alipay_out_biz_no() {
        let facts = parse_refund_notify_facts(&json!({
            "out_biz_no": "RF-456",
            "refund_status": "refund_success",
        }));
        assert_eq!(Some("RF-456".to_owned()), facts.refund_no);
        assert_eq!(Some("refund_success".to_owned()), facts.refund_status);
    }

    #[test]
    fn parses_wechat_refund_envelope_under_resource_plaintext() {
        let facts = parse_refund_notify_facts(&json!({
            "id": "evt-1",
            "event_type": "REFUND.SUCCESS",
            "resource_plaintext": {
                "out_refund_no": "RF-789",
                "refund_status": "SUCCESS",
                "refund_amount": 880,
            },
        }));
        assert_eq!(Some("RF-789".to_owned()), facts.refund_no);
        assert_eq!(Some("SUCCESS".to_owned()), facts.refund_status);
        assert_eq!(Some("880".to_owned()), facts.refund_amount);
    }

    #[test]
    fn parses_stripe_refund_object_with_metadata_refund_no() {
        let facts = parse_refund_notify_facts(&json!({
            "type": "charge.refunded",
            "data": {
                "object": {
                    "id": "re_456",
                    "status": "succeeded",
                    "amount": 500,
                    "metadata": { "refund_no": "RF-456" },
                }
            },
        }));
        assert_eq!(Some("RF-456".to_owned()), facts.refund_no);
        assert_eq!(Some("succeeded".to_owned()), facts.refund_status);
        assert_eq!(Some("500".to_owned()), facts.refund_amount);
    }

    #[test]
    fn stripe_object_id_falls_back_when_metadata_missing() {
        let facts = parse_refund_notify_facts(&json!({
            "data": { "object": { "id": "re_999", "status": "failed" } },
        }));
        assert_eq!(Some("re_999".to_owned()), facts.refund_no);
        assert_eq!(Some("failed".to_owned()), facts.refund_status);
    }

    #[test]
    fn empty_payload_yields_no_facts() {
        let facts = parse_refund_notify_facts(&json!({}));
        assert_eq!(None, facts.refund_no);
        assert_eq!(None, facts.refund_status);
        assert_eq!(None, facts.refund_amount);
    }

    #[test]
    fn extracts_provider_refund_currency_from_supported_envelopes() {
        assert_eq!(
            Some("USD".to_owned()),
            extract_notified_refund_currency(&json!({"currency": "usd"}))
        );
        assert_eq!(
            Some("CNY".to_owned()),
            extract_notified_refund_currency(&json!({
                "resource_plaintext": {"currency_code": "cny"}
            }))
        );
        assert_eq!(
            Some("EUR".to_owned()),
            extract_notified_refund_currency(&json!({
                "data": {"object": {"currencyCode": "eur"}}
            }))
        );
    }

    #[test]
    fn rejects_missing_or_malformed_provider_refund_currency() {
        assert_eq!(None, extract_notified_refund_currency(&json!({})));
        for currency in ["", "US", "USDD", "U1D"] {
            assert_eq!(
                None,
                extract_notified_refund_currency(&json!({"currency": currency}))
            );
        }
    }

    #[test]
    fn status_mapping_decodes_the_wechat_refund_vocabulary() {
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("wechat_pay", Some("SUCCESS"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("wechat_pay", Some("PROCESSING"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("wechat_pay", Some("ABNORMAL"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("wechat_pay", Some("REFUND.ABNORMAL"))
        );
    }

    #[test]
    fn status_mapping_decodes_the_stripe_refund_vocabulary() {
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("stripe", Some("succeeded"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("stripe", Some("pending"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("stripe", Some("failed"))
        );
    }

    #[test]
    fn status_mapping_decodes_the_alipay_refund_vocabulary() {
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("alipay", Some("refund_success"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("alipay", Some("refund_failed"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("alipay", Some("processing"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("alipay", Some("REFUND_FAIL"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("alipay", Some("REFUND_PROCESSING"))
        );
    }

    #[test]
    fn status_mapping_decodes_the_sandbox_and_paypal_refund_vocabularies() {
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("sandbox", Some("SUCCESS"))
        );
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("paypal", Some("refunded"))
        );
        assert_eq!(
            Some(REFUND_STATUS_PROCESSING),
            map_provider_refund_status_raw("paypal", Some("partially_refunded"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("paypal", Some("denied"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("paypal", Some("expired"))
        );
    }

    #[test]
    fn status_mapping_does_not_borrow_another_providers_vocabulary() {
        // `closed` is a WeChat refund status; Stripe has no such refund state.
        assert_eq!(
            None,
            map_provider_refund_status_raw("stripe", Some("closed"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("wechat_pay", Some("closed"))
        );
        // `refund_succeeded` is Alipay-only; WeChat and Stripe must not decode it.
        assert_eq!(
            None,
            map_provider_refund_status_raw("wechat_pay", Some("refund_succeeded"))
        );
        assert_eq!(
            None,
            map_provider_refund_status_raw("stripe", Some("refund_succeeded"))
        );
        // Unknown providers do not borrow any provider table.
        assert_eq!(
            None,
            map_provider_refund_status_raw("unknown", Some("closed"))
        );
    }

    #[test]
    fn status_mapping_infers_from_the_event_type_suffix() {
        assert_eq!(
            Some(REFUND_STATUS_SUCCEEDED),
            map_provider_refund_status_raw("wechat_pay", Some("REFUND.SUCCESS"))
        );
        assert_eq!(
            Some(REFUND_STATUS_FAILED),
            map_provider_refund_status_raw("wechat_pay", Some("REFUND.CLOSED"))
        );
        assert_eq!(None, map_provider_refund_status_raw("wechat_pay", None));
        assert_eq!(
            None,
            map_provider_refund_status_raw("wechat_pay", Some("mystery"))
        );
    }

    #[test]
    fn refund_transition_guards_terminal_states() {
        assert!(refund_status_transition("processing", "succeeded").is_some());
        assert!(refund_status_transition("submitted", "failed").is_some());
        assert!(refund_status_transition("failed", "processing").is_some());
        assert_eq!(None, refund_status_transition("succeeded", "failed"));
        assert_eq!(None, refund_status_transition("succeeded", "succeeded"));
        assert_eq!(None, refund_status_transition("canceled", "succeeded"));
        assert_eq!(None, refund_status_transition("failed", "failed"));
    }
}
