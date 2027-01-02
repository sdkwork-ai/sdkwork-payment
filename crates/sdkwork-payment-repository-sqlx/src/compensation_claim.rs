//! Compensation worker claim queries (补偿轮询认领).
//!
//! The payment compensation worker scans attempts stuck in pending/processing
//! and refunds stuck in submitted/processing, queries the PSP, and re-enters
//! the notify processing framework with a synthetic event. It also re-enters
//! settlement for terminal payment attempts and refunds whose owning order has
//! not recorded the corresponding success.
//!
//! Claim guarantees, stated honestly:
//! - The scan runs in a real transaction with `FOR UPDATE SKIP LOCKED`, so
//!   workers sweeping at the same moment receive disjoint batches and never
//!   both flip the same fresh row.
//! - A claimed `pending` attempt or `submitted` refund is flipped to
//!   `processing` inside the claiming transaction with a status guard, which
//!   keeps it out of the next sweep while the worker queries the PSP.
//! - Rows already in `processing` are re-claimed by later sweeps: their PSP
//!   poll repeats, which is safe because every downstream apply is a
//!   status-guarded, idempotent transition that fails closed on races. There
//!   is deliberately no fake cross-sweep row lock — a pool-level `SKIP LOCKED`
//!   outside a transaction releases at statement end and excludes nothing.
//! - There is no upper age bound: a row past any window is still claimed, so
//!   a refund cannot stay reserved forever just because a backlog delayed its
//!   first sweep. `min_age_seconds` still keeps just-created rows (whose PSP
//!   call may still be in flight) out of the scan.

use sdkwork_contract_service::CommerceServiceError;
use serde_json::Value;
use sqlx::{Pool, Postgres, Row};

use crate::payment_event::{
    insert_payment_event, PaymentEvent, PAYMENT_EVENT_SOURCE_SYSTEM,
    PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING, PAYMENT_EVENT_TYPE_REFUND_PROCESSING,
};
use crate::shared::store_error;

/// A claimed payment attempt awaiting PSP status query.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ClaimedPaymentAttempt {
    pub id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub owner_user_id: String,
    pub order_id: String,
    pub payment_intent_id: String,
    pub provider_code: String,
    pub out_trade_no: String,
    pub channel_id: Option<String>,
    pub provider_transaction_id: Option<String>,
    pub provider_account_id: Option<String>,
    pub provider_app_id: Option<String>,
    pub amount: String,
    pub currency_code: String,
}

/// A claimed refund awaiting PSP submission retry or status query.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ClaimedRefund {
    pub id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub order_id: String,
    pub payment_intent_id: String,
    pub provider_code: String,
    pub refund_no: String,
    pub payment_attempt_id: String,
    pub status: String,
    pub amount: String,
    pub currency_code: String,
    pub request_no: String,
    pub idempotency_key: String,
    /// Original refund reason code, forwarded to the provider on a retried
    /// submission so the PSP sees the same reason as the first attempt.
    pub reason_code: Option<String>,
}

/// Bounded due compensation partitions `(tenant_id, organization_id)` so the
/// worker claims each tenant/owner partition explicitly. An unset owner must
/// never become a wildcard across organizations (PAYMENT_SCOPE_SPEC §5).
pub async fn list_due_compensation_partitions_postgres(
    pool: &Pool<Postgres>,
    tenant_filter: Option<&str>,
    min_age_seconds: i64,
    limit: i64,
) -> Result<Vec<(String, String)>, CommerceServiceError> {
    let min_age = chrono::Utc::now().timestamp() - min_age_seconds;
    let rows = sqlx::query(
        r#"
        SELECT DISTINCT tenant_id, organization_id FROM (
            SELECT pa.tenant_id, pa.organization_id
            FROM commerce_payment_attempt pa
            WHERE pa.status IN ('pending', 'processing')
              AND EXTRACT(EPOCH FROM pa.created_at) <= $1
              AND (pa.expires_at IS NULL OR EXTRACT(EPOCH FROM pa.expires_at) > $1)
              AND pa.deleted_at IS NULL
            UNION
            SELECT r.tenant_id, r.organization_id
            FROM commerce_refund r
            LEFT JOIN commerce_order o
              ON o.id = r.order_id
             AND o.tenant_id = r.tenant_id
             AND o.organization_id = r.organization_id
            WHERE (
                r.status IN ('submitted', 'processing')
                OR (r.status = 'succeeded' AND COALESCE(o.refund_status, '') <> 'refunded')
            )
              AND EXTRACT(EPOCH FROM CASE
                    WHEN r.status = 'succeeded' THEN r.updated_at
                    ELSE r.created_at
                  END) <= $1
              AND r.deleted_at IS NULL
            UNION
            -- Settled attempts whose owning order never recorded success.
            SELECT pa.tenant_id, pa.organization_id
            FROM commerce_payment_attempt pa
            JOIN commerce_order o
              ON o.id = pa.order_id
             AND o.tenant_id = pa.tenant_id
             AND o.organization_id = pa.organization_id
            WHERE pa.status = 'succeeded'
              AND pa.deleted_at IS NULL
              AND COALESCE(o.payment_status, '') <> 'success'
              AND EXTRACT(EPOCH FROM pa.updated_at) <= $1
            UNION
            -- Paid orders whose owned fulfillment never completed (membership,
            -- points/token-bank/account value recharge). The claim re-enters the
            -- idempotent settlement dispatch so the benefit is delivered or the
            -- bounded retry counter retires a permanently invalid order.
            SELECT pa.tenant_id, pa.organization_id
            FROM commerce_payment_attempt pa
            JOIN commerce_order o
              ON o.id = pa.order_id
             AND o.tenant_id = pa.tenant_id
             AND o.organization_id = pa.organization_id
            WHERE pa.status = 'succeeded'
              AND pa.deleted_at IS NULL
              AND o.subject IN (
                    'membership', 'points_recharge', 'token_bank_recharge',
                    'token_bank_plan_purchase', 'token_bank_plan_renewal',
                    'account_recharge_package', 'coupon_recharge'
                  )
              AND LOWER(COALESCE(o.status, '')) = 'paid'
              AND LOWER(COALESCE(o.fulfillment_status, '')) IN ('unfulfilled', 'failed')
              AND LOWER(COALESCE(o.payment_status, '')) IN ('success', 'succeeded', 'paid')
              AND COALESCE(o.fulfillment_credit_attempt, 0) < 8
              AND COALESCE(o.refund_status, 'none') NOT IN (
                    'requested', 'processing', 'provider_refund_processing',
                    'refunded', 'reconciliation_required'
                  )
              AND EXTRACT(EPOCH FROM pa.updated_at) <= $1
        ) due
        WHERE ($2::text IS NULL OR tenant_id = CAST($2 AS TEXT))
        ORDER BY tenant_id, organization_id
        LIMIT $3
        "#,
    )
    .bind(min_age)
    .bind(tenant_filter)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to list compensation partitions", error))?;
    Ok(rows
        .iter()
        .map(|row| {
            (
                string_cell(row, "tenant_id"),
                string_cell(row, "organization_id"),
            )
        })
        .collect())
}

/// Claims due payment attempts: status pending/processing, created at least
/// `min_age_seconds` ago, not expired. Locked `FOR UPDATE SKIP LOCKED` inside
/// one transaction; freshly `pending` claims flip to `processing` before
/// commit so later sweeps skip them while the PSP is being queried.
pub async fn claim_due_payment_attempts_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    limit: i64,
    now_seconds: i64,
    min_age_seconds: i64,
) -> Result<Vec<ClaimedPaymentAttempt>, CommerceServiceError> {
    let min_age = now_seconds - min_age_seconds;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin payment attempt claim", error))?;
    let rows = sqlx::query(
        r#"
        SELECT pa.id, pa.tenant_id, pa.organization_id, pa.owner_user_id,
               pa.order_id, pa.payment_intent_id, pa.provider_code, pa.out_trade_no,
               pa.channel_id, pa.provider_transaction_id,
               COALESCE(NULLIF(pa.callback_payload->>'providerAccountId', ''), pa.provider_account_id) AS provider_account_id,
               pa.provider_app_id,
               CAST(COALESCE(pa.amount, 0) AS BIGINT)::TEXT AS amount, pa.currency_code
        FROM commerce_payment_attempt pa
        WHERE pa.tenant_id = CAST($1 AS TEXT)
          AND pa.organization_id = CAST($2 AS TEXT)
          AND pa.status IN ('pending', 'processing')
          AND (pa.expires_at IS NULL OR EXTRACT(EPOCH FROM pa.expires_at) > $3)
          AND EXTRACT(EPOCH FROM pa.created_at) <= $4
          AND pa.deleted_at IS NULL
        ORDER BY pa.created_at ASC, pa.id ASC
        LIMIT $5
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(now_seconds)
    .bind(min_age)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| store_error("failed to claim due payment attempts", error))?;
    let claimed = rows
        .iter()
        .map(|row| ClaimedPaymentAttempt {
            id: string_cell(row, "id"),
            tenant_id: string_cell(row, "tenant_id"),
            organization_id: Some(string_cell(row, "organization_id")),
            owner_user_id: string_cell(row, "owner_user_id"),
            order_id: string_cell(row, "order_id"),
            payment_intent_id: string_cell(row, "payment_intent_id"),
            provider_code: string_cell(row, "provider_code"),
            out_trade_no: string_cell(row, "out_trade_no"),
            channel_id: optional_string_cell(row, "channel_id"),
            provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
            provider_account_id: optional_string_cell(row, "provider_account_id"),
            provider_app_id: optional_string_cell(row, "provider_app_id"),
            amount: string_cell(row, "amount"),
            currency_code: string_cell(row, "currency_code"),
        })
        .collect::<Vec<_>>();
    let fresh_ids: Vec<String> = claimed.iter().map(|claim| claim.id.clone()).collect();
    if !fresh_ids.is_empty() {
        sqlx::query(
            r#"
            UPDATE commerce_payment_attempt
            SET status = 'processing', updated_at = NOW()
            WHERE id = ANY($1)
              AND tenant_id = CAST($2 AS TEXT)
              AND organization_id = CAST($3 AS TEXT)
              AND LOWER(COALESCE(status, '')) = 'pending'
            "#,
        )
        .bind(&fresh_ids)
        .bind(tenant_id)
        .bind(organization_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to mark claimed payment attempts", error))?;
        for claim in claimed.iter().filter(|claim| fresh_ids.contains(&claim.id)) {
            insert_payment_event(
                &mut tx,
                &PaymentEvent {
                    tenant_id: &claim.tenant_id,
                    organization_id: claim.organization_id.as_deref(),
                    payment_intent_id: &claim.payment_intent_id,
                    payment_attempt_id: Some(&claim.id),
                    refund_id: None,
                    event_type: PAYMENT_EVENT_TYPE_ATTEMPT_PROCESSING,
                    from_status: Some("pending"),
                    to_status: "processing",
                    provider_code: Some(&claim.provider_code),
                    provider_transaction_id: claim.provider_transaction_id.as_deref(),
                    out_trade_no: Some(&claim.out_trade_no),
                    amount: &claim.amount,
                    currency_code: &claim.currency_code,
                    source: PAYMENT_EVENT_SOURCE_SYSTEM,
                    actor_id: None,
                    payload: serde_json::json!({
                        "orderId": claim.order_id,
                        "claimedBy": "compensation_sweep",
                    }),
                },
            )
            .await?;
        }
    }
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit payment attempt claim", error))?;
    Ok(claimed)
}

/// Claims payment attempts that the payment side already settled
/// (`status = 'succeeded'`) while the owning order has not recorded the
/// payment success yet (`commerce_order.payment_status <> 'success'`).
///
/// This is the convergence sweep for the cross-domain crash window: the
/// webhook ingest (or the payment-side worker) flipped the attempt to
/// succeeded, but the order-side confirmation/fulfillment never ran. Rows
/// are claimed `FOR UPDATE SKIP LOCKED` without any status flip — the
/// attempt is already terminal — and freshness is bounded by `updated_at`
/// so a just-flipped attempt keeps its settlement window before the sweep
/// picks it up. Re-claiming a row whose settlement keeps failing is
/// intentional (at-least-once); every downstream settlement step is
/// idempotent (confirm replay, terminal-preserved order state, fulfillment
/// keys).
pub async fn claim_succeeded_unsettled_payment_attempts_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    limit: i64,
    now_seconds: i64,
    min_age_seconds: i64,
) -> Result<Vec<ClaimedPaymentAttempt>, CommerceServiceError> {
    let min_age = now_seconds - min_age_seconds;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin settled attempt claim", error))?;
    let rows = sqlx::query(
        r#"
        SELECT pa.id, pa.tenant_id, pa.organization_id, pa.owner_user_id,
               pa.order_id, pa.payment_intent_id, pa.provider_code, pa.out_trade_no,
               pa.channel_id, pa.provider_transaction_id,
               COALESCE(NULLIF(pa.callback_payload->>'providerAccountId', ''), pa.provider_account_id) AS provider_account_id,
               pa.provider_app_id,
               CAST(COALESCE(pa.amount, 0) AS BIGINT)::TEXT AS amount, pa.currency_code
        FROM commerce_payment_attempt pa
        JOIN commerce_order o
          ON o.id = pa.order_id
         AND o.tenant_id = pa.tenant_id
         AND o.organization_id = pa.organization_id
        WHERE pa.tenant_id = CAST($1 AS TEXT)
          AND pa.organization_id = CAST($2 AS TEXT)
          AND pa.status = 'succeeded'
          AND pa.deleted_at IS NULL
          AND COALESCE(o.payment_status, '') <> 'success'
          AND EXTRACT(EPOCH FROM pa.updated_at) <= $3
        ORDER BY pa.updated_at ASC, pa.id ASC
        LIMIT $4
        FOR UPDATE OF pa SKIP LOCKED
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(min_age)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        store_error("failed to claim settled unsettled payment attempts", error)
    })?;
    let claimed = rows
        .iter()
        .map(|row| ClaimedPaymentAttempt {
            id: string_cell(row, "id"),
            tenant_id: string_cell(row, "tenant_id"),
            organization_id: Some(string_cell(row, "organization_id")),
            owner_user_id: string_cell(row, "owner_user_id"),
            order_id: string_cell(row, "order_id"),
            payment_intent_id: string_cell(row, "payment_intent_id"),
            provider_code: string_cell(row, "provider_code"),
            out_trade_no: string_cell(row, "out_trade_no"),
            channel_id: optional_string_cell(row, "channel_id"),
            provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
            provider_account_id: optional_string_cell(row, "provider_account_id"),
            provider_app_id: optional_string_cell(row, "provider_app_id"),
            amount: string_cell(row, "amount"),
            currency_code: string_cell(row, "currency_code"),
        })
        .collect::<Vec<_>>();
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit settled attempt claim", error))?;
    Ok(claimed)
}

/// Claims paid orders across every internally fulfilled subject whose delivery
/// milestone never completed (membership, points recharge, token-bank recharge,
/// token-bank plan purchase/renewal, account recharge package, coupon recharge).
///
/// The payment is confirmed (`commerce_order.payment_status = success`) and
/// the order is `paid`, but the capability fulfillment never completed
/// (`fulfillment_status` is `unfulfilled` or `failed`): its call failed after
/// the PSP webhook retry window, so the benefit was never credited. The
/// compensation worker re-enters the same notify pipeline with the already
/// succeeded attempt; every fulfillment path is idempotent by order id, so a
/// retry delivers exactly once.
///
/// The claim is bounded: `record_membership_fulfillment_retry_failure`
/// increments `fulfillment_credit_attempt` on each failed re-dispatch and the
/// claim stops at 8 attempts, so a permanently invalid order cannot occupy the
/// worker batch forever. Refund-in-progress orders are excluded.
pub async fn claim_paid_unfulfilled_membership_attempts_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    limit: i64,
    now_seconds: i64,
    min_age_seconds: i64,
) -> Result<Vec<ClaimedPaymentAttempt>, CommerceServiceError> {
    let min_age = now_seconds - min_age_seconds;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin membership fulfillment claim", error))?;
    let rows = sqlx::query(
        r#"
        SELECT pa.id, pa.tenant_id, pa.organization_id, pa.owner_user_id,
               pa.order_id, pa.payment_intent_id, pa.provider_code, pa.out_trade_no,
               pa.channel_id, pa.provider_transaction_id,
               COALESCE(NULLIF(pa.callback_payload->>'providerAccountId', ''), pa.provider_account_id) AS provider_account_id,
               pa.provider_app_id,
               CAST(COALESCE(pa.amount, 0) AS BIGINT)::TEXT AS amount, pa.currency_code
        FROM commerce_payment_attempt pa
        JOIN commerce_order o
          ON o.id = pa.order_id
         AND o.tenant_id = pa.tenant_id
         AND o.organization_id = pa.organization_id
        WHERE pa.tenant_id = CAST($1 AS TEXT)
          AND pa.organization_id = CAST($2 AS TEXT)
          AND pa.status = 'succeeded'
          AND pa.deleted_at IS NULL
          AND o.subject IN (
                'membership', 'points_recharge', 'token_bank_recharge',
                'token_bank_plan_purchase', 'token_bank_plan_renewal',
                'account_recharge_package', 'coupon_recharge'
              )
          AND LOWER(COALESCE(o.status, '')) = 'paid'
          AND LOWER(COALESCE(o.fulfillment_status, '')) IN ('unfulfilled', 'failed')
          AND LOWER(COALESCE(o.payment_status, '')) IN ('success', 'succeeded', 'paid')
          AND COALESCE(o.fulfillment_credit_attempt, 0) < 8
          AND COALESCE(o.refund_status, 'none') NOT IN (
                'requested', 'processing', 'provider_refund_processing',
                'refunded', 'reconciliation_required'
              )
          AND EXTRACT(EPOCH FROM pa.updated_at) <= $3
        ORDER BY pa.updated_at ASC, pa.id ASC
        LIMIT $4
        FOR UPDATE OF pa SKIP LOCKED
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(min_age)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| {
        store_error("failed to claim paid unfulfilled membership attempts", error)
    })?;
    let claimed = rows
        .iter()
        .map(|row| ClaimedPaymentAttempt {
            id: string_cell(row, "id"),
            tenant_id: string_cell(row, "tenant_id"),
            organization_id: Some(string_cell(row, "organization_id")),
            owner_user_id: string_cell(row, "owner_user_id"),
            order_id: string_cell(row, "order_id"),
            payment_intent_id: string_cell(row, "payment_intent_id"),
            provider_code: string_cell(row, "provider_code"),
            out_trade_no: string_cell(row, "out_trade_no"),
            channel_id: optional_string_cell(row, "channel_id"),
            provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
            provider_account_id: optional_string_cell(row, "provider_account_id"),
            provider_app_id: optional_string_cell(row, "provider_app_id"),
            amount: string_cell(row, "amount"),
            currency_code: string_cell(row, "currency_code"),
        })
        .collect::<Vec<_>>();
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit membership fulfillment claim", error))?;
    Ok(claimed)
}

/// Claims refunds that the payment side already settled (`status = 'succeeded'`)
/// while the owning order has not recorded the refund terminal state.
///
/// The succeeded refund is the durable provider-money fact. No PSP query or
/// provider submission is repeated; the synthetic succeeded event only re-enters
/// the notify pipeline so order settlement, entitlement guards, and audit run
/// again. Rows are locked `FOR UPDATE SKIP LOCKED` without a status flip and
/// remain claimable until the order reaches `refunded`.
pub async fn claim_succeeded_unsettled_refunds_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    limit: i64,
    now_seconds: i64,
    min_age_seconds: i64,
) -> Result<Vec<ClaimedRefund>, CommerceServiceError> {
    let min_age = now_seconds - min_age_seconds;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin settled refund claim", error))?;
    let rows = sqlx::query(
        r#"
        SELECT r.id, r.tenant_id, r.organization_id, r.order_id, pa.payment_intent_id,
               pa.provider_code, r.refund_no,
               r.payment_attempt_id, r.status,
               CAST(COALESCE(r.amount, 0) AS BIGINT)::TEXT AS amount,
               r.currency_code, r.request_no, r.idempotency_key, r.refund_reason_code
        FROM commerce_refund r
        JOIN commerce_payment_attempt pa
          ON pa.id = r.payment_attempt_id
         AND pa.tenant_id = r.tenant_id
         AND pa.organization_id = r.organization_id
        JOIN commerce_order o
          ON o.id = r.order_id
         AND o.tenant_id = r.tenant_id
         AND o.organization_id = r.organization_id
        WHERE r.tenant_id = CAST($1 AS TEXT)
          AND r.organization_id = CAST($2 AS TEXT)
          AND r.status = 'succeeded'
          AND r.deleted_at IS NULL
          AND COALESCE(o.refund_status, '') <> 'refunded'
          AND EXTRACT(EPOCH FROM r.updated_at) <= $3
        ORDER BY r.updated_at ASC, r.id ASC
        LIMIT $4
        FOR UPDATE OF r SKIP LOCKED
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(min_age)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| store_error("failed to claim settled unsettled refunds", error))?;
    let claimed = rows
        .iter()
        .map(|row| ClaimedRefund {
            id: string_cell(row, "id"),
            tenant_id: string_cell(row, "tenant_id"),
            organization_id: Some(string_cell(row, "organization_id")),
            order_id: string_cell(row, "order_id"),
            payment_intent_id: string_cell(row, "payment_intent_id"),
            provider_code: string_cell(row, "provider_code"),
            refund_no: string_cell(row, "refund_no"),
            payment_attempt_id: string_cell(row, "payment_attempt_id"),
            status: string_cell(row, "status"),
            amount: string_cell(row, "amount"),
            currency_code: string_cell(row, "currency_code"),
            request_no: string_cell(row, "request_no"),
            idempotency_key: string_cell(row, "idempotency_key"),
            reason_code: optional_string_cell(row, "refund_reason_code"),
        })
        .collect::<Vec<_>>();
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit settled refund claim", error))?;
    Ok(claimed)
}

/// Claims due refunds: status submitted/processing, created at least
/// `min_age_seconds` ago. Locked `FOR UPDATE SKIP LOCKED` inside one
/// transaction; `submitted` claims flip to `processing` before commit so
/// later sweeps skip them while the PSP submission is retried. Submitted
/// entitlement refunds are not claimed because no revoke operation exists;
/// already-processing rows remain queryable to reconcile a prior submission.
pub async fn claim_due_refunds_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    limit: i64,
    now_seconds: i64,
    min_age_seconds: i64,
) -> Result<Vec<ClaimedRefund>, CommerceServiceError> {
    let min_age = now_seconds - min_age_seconds;
    let mut tx = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin refund claim", error))?;
    let rows = sqlx::query(
        r#"
        SELECT r.id, r.tenant_id, r.organization_id, r.order_id, pa.payment_intent_id,
               pa.provider_code, r.refund_no,
               r.payment_attempt_id, r.status,
               CAST(COALESCE(r.amount, 0) AS BIGINT)::TEXT AS amount,
               r.currency_code, r.request_no, r.idempotency_key, r.refund_reason_code
        FROM commerce_refund r
        JOIN commerce_payment_attempt pa
          ON pa.id = r.payment_attempt_id
         AND pa.tenant_id = r.tenant_id
         AND pa.organization_id = r.organization_id
        WHERE r.tenant_id = CAST($1 AS TEXT)
          AND r.organization_id = CAST($2 AS TEXT)
          AND r.status IN ('submitted', 'processing')
          AND EXTRACT(EPOCH FROM r.created_at) <= $3
          AND r.deleted_at IS NULL
          AND (
              LOWER(r.status) = 'processing'
              OR NOT EXISTS (
                  SELECT 1
                  FROM commerce_order o
                  LEFT JOIN commerce_order_item oi
                    ON oi.tenant_id = o.tenant_id AND oi.organization_id = o.organization_id
                   AND oi.order_id = o.id
                  LEFT JOIN commerce_payment_attempt pa
                    ON pa.tenant_id = o.tenant_id AND pa.organization_id = o.organization_id
                   AND pa.order_id = o.id
                  WHERE o.tenant_id = r.tenant_id
                    AND o.organization_id = r.organization_id
                    AND o.id = r.order_id
                    AND (
                        o.subject IN ('membership', 'subscription')
                        OR LOWER(NULLIF(COALESCE(NULLIF(pa.callback_payload::text, ''), '{}')::jsonb ->> 'targetAsset', '')) = 'subscription'
                        OR LOWER(NULLIF(COALESCE(NULLIF(pa.callback_payload::text, ''), '{}')::jsonb ->> 'assetCode', '')) = 'subscription'
                        OR LOWER(NULLIF(COALESCE(NULLIF(oi.sku_snapshot_json::text, ''), '{}')::jsonb ->> 'targetAsset', '')) = 'subscription'
                        OR LOWER(NULLIF(COALESCE(NULLIF(oi.sku_snapshot_json::text, ''), '{}')::jsonb ->> 'assetCode', '')) = 'subscription'
                    )
              )
          )
        ORDER BY r.created_at ASC, r.id ASC
        LIMIT $4
        FOR UPDATE OF r SKIP LOCKED
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(min_age)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await
    .map_err(|error| store_error("failed to claim due refunds", error))?;
    let claimed = rows
        .iter()
        .map(|row| ClaimedRefund {
            id: string_cell(row, "id"),
            tenant_id: string_cell(row, "tenant_id"),
            organization_id: Some(string_cell(row, "organization_id")),
            order_id: string_cell(row, "order_id"),
            payment_intent_id: string_cell(row, "payment_intent_id"),
            provider_code: string_cell(row, "provider_code"),
            refund_no: string_cell(row, "refund_no"),
            payment_attempt_id: string_cell(row, "payment_attempt_id"),
            status: string_cell(row, "status"),
            amount: string_cell(row, "amount"),
            currency_code: string_cell(row, "currency_code"),
            request_no: string_cell(row, "request_no"),
            idempotency_key: string_cell(row, "idempotency_key"),
            reason_code: optional_string_cell(row, "refund_reason_code"),
        })
        .collect::<Vec<_>>();
    let submitted_ids: Vec<String> = claimed
        .iter()
        .filter(|claim| claim.status.eq_ignore_ascii_case("submitted"))
        .map(|claim| claim.id.clone())
        .collect();
    if !submitted_ids.is_empty() {
        sqlx::query(
            r#"
            UPDATE commerce_refund
            SET status = 'processing', updated_at = NOW()
            WHERE id = ANY($1)
              AND tenant_id = CAST($2 AS TEXT)
              AND organization_id = CAST($3 AS TEXT)
              AND LOWER(COALESCE(status, '')) = 'submitted'
            "#,
        )
        .bind(&submitted_ids)
        .bind(tenant_id)
        .bind(organization_id)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to mark claimed refunds", error))?;
        for claim in claimed
            .iter()
            .filter(|claim| claim.status.eq_ignore_ascii_case("submitted"))
        {
            insert_payment_event(
                &mut tx,
                &PaymentEvent {
                    tenant_id: &claim.tenant_id,
                    organization_id: claim.organization_id.as_deref(),
                    payment_intent_id: &claim.payment_intent_id,
                    payment_attempt_id: Some(&claim.payment_attempt_id),
                    refund_id: Some(&claim.id),
                    event_type: PAYMENT_EVENT_TYPE_REFUND_PROCESSING,
                    from_status: Some("submitted"),
                    to_status: "processing",
                    provider_code: Some(&claim.provider_code),
                    provider_transaction_id: None,
                    out_trade_no: None,
                    amount: &claim.amount,
                    currency_code: &claim.currency_code,
                    source: PAYMENT_EVENT_SOURCE_SYSTEM,
                    actor_id: None,
                    payload: serde_json::json!({
                        "orderId": claim.order_id,
                        "refundNo": claim.refund_no,
                        "claimedBy": "compensation_sweep",
                    }),
                },
            )
            .await?;
        }
    }
    tx.commit()
        .await
        .map_err(|error| store_error("failed to commit refund claim", error))?;
    Ok(claimed)
}

/// Loads the provider context for a claimed payment attempt (channel,
/// account id, provider code, out-trade-no, native transaction id).
pub async fn load_claim_attempt_provider_context_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    attempt_id: &str,
) -> Result<Option<ClaimAttemptProviderContext>, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT pa.id, pa.tenant_id, pa.organization_id, pa.provider_code, pa.out_trade_no,
               pa.channel_id, pa.provider_transaction_id,
               COALESCE(NULLIF(pa.callback_payload->>'providerAccountId', ''), pa.provider_account_id) AS provider_account_id,
               pa.provider_app_id,
               CAST(COALESCE(pa.amount, 0) AS BIGINT)::TEXT AS amount,
               pa.currency_code, pa.callback_payload
        FROM commerce_payment_attempt pa
        WHERE pa.id = CAST($1 AS TEXT)
          AND pa.tenant_id = CAST($2 AS TEXT)
          AND pa.organization_id = CAST($3 AS TEXT)
          AND pa.deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(attempt_id)
    .bind(tenant_id)
    .bind(organization_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load claimed attempt provider context", error))?;
    let Some(row) = row else {
        return Ok(None);
    };
    let payload: Value = row.try_get("callback_payload").unwrap_or(Value::Null);
    let provider_transaction_id =
        optional_string_cell(&row, "provider_transaction_id").or_else(|| {
            payload
                .get("providerTransactionId")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    Ok(Some(ClaimAttemptProviderContext {
        attempt_id: string_cell(&row, "id"),
        tenant_id: string_cell(&row, "tenant_id"),
        organization_id: Some(string_cell(&row, "organization_id")),
        provider_code: string_cell(&row, "provider_code"),
        out_trade_no: string_cell(&row, "out_trade_no"),
        channel_id: optional_string_cell(&row, "channel_id"),
        provider_transaction_id,
        provider_account_id: optional_string_cell(&row, "provider_account_id"),
        provider_app_id: optional_string_cell(&row, "provider_app_id"),
        amount: string_cell(&row, "amount"),
        currency_code: row.try_get("currency_code").ok(),
    }))
}

/// Provider context of a claimed payment attempt, sufficient to resolve the
/// provider account and build the query.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ClaimAttemptProviderContext {
    pub attempt_id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub provider_code: String,
    pub out_trade_no: String,
    pub channel_id: Option<String>,
    pub provider_transaction_id: Option<String>,
    pub provider_account_id: Option<String>,
    pub provider_app_id: Option<String>,
    pub amount: String,
    pub currency_code: Option<String>,
}

fn optional_string_cell(row: &sqlx::postgres::PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}

fn string_cell(row: &sqlx::postgres::PgRow, column: &str) -> String {
    optional_string_cell(row, column).unwrap_or_default()
}
