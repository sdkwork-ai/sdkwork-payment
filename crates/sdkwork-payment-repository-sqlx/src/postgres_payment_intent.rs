#![allow(clippy::too_many_arguments)]

use sdkwork_contract_service::{CommerceMoney, CommercePaymentStatus, CommerceServiceError};
use sdkwork_payment_providers::{ensure_currency_supported, require_positive_minor};
use sdkwork_payment_service::{
    CancelOwnerPaymentIntentCommand, CreateOwnerPaymentAttemptCommand,
    CreateOwnerPaymentAttemptOutcome, CreateOwnerPaymentIntentCommand, OrderPaymentReferenceQuery,
    OrderPaymentReferenceSnapshot, PaymentIntentDetailQuery, PaymentIntentView,
};
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::order_reference::{
    load_order_payment_reference_postgres, order_payment_reference_is_payable,
};
use crate::payment_channel::select_payment_channel_postgres;
use crate::payment_event::{
    insert_payment_event, PaymentEvent, PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
    PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED, PAYMENT_EVENT_TYPE_ATTEMPT_CREATED,
    PAYMENT_EVENT_TYPE_INTENT_CREATED,
};
use crate::shared::{
    client_platform_for_payment_scene, concrete_organization_scope,
    ensure_payment_attempt_idempotency_replay_matches,
    ensure_payment_intent_idempotency_replay_matches, stored_money_minor,
};

#[derive(Debug, Clone)]
struct ResolvedPaymentMethod {
    method_key: String,
    provider_code: String,
}

/// Resolves the order currency for intent persistence, defaulting to `CNY`
/// when the order row carries none.
fn order_currency_code(order_ref: &OrderPaymentReferenceSnapshot) -> &str {
    order_ref
        .currency_code
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("CNY")
}

#[derive(Debug, Clone)]
pub struct PostgresCommercePaymentIntentStore {
    pool: PgPool,
}

impl PostgresCommercePaymentIntentStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }
}

impl PostgresCommercePaymentIntentStore {
    pub async fn create_owner_payment_intent(
        &self,
        command: CreateOwnerPaymentIntentCommand,
    ) -> Result<PaymentIntentView, CommerceServiceError> {
        if let Some(existing) = self
            .find_owner_payment_intent_by_idempotency(&command)
            .await?
        {
            ensure_payment_intent_idempotency_replay_matches(&command, &existing)?;
            return Ok(existing);
        }

        let mut tx =
            self.pool().begin().await.map_err(|error| {
                store_error("failed to begin payment intent transaction", error)
            })?;
        let reference_query = OrderPaymentReferenceQuery::new(
            &command.tenant_id,
            command.organization_id.as_deref(),
            &command.owner_user_id,
            &command.order_id,
        )?;
        let Some(order_ref) =
            load_order_payment_reference_postgres(&mut tx, &reference_query).await?
        else {
            return Err(CommerceServiceError::not_found("order was not found"));
        };
        if !order_payment_reference_is_payable(&order_ref) {
            return Err(CommerceServiceError::conflict(
                "order is not pending payment",
            ));
        }
        // Adapters forward minor units verbatim and the settlement path is
        // two-decimal only, so a zero- or three-decimal currency would charge
        // the wrong magnitude (JPY 1000 → ¥1000 instead of ¥10). The
        // order-checkout path already guards this; the intent path must not be
        // the hole.
        require_positive_minor(&order_ref.total_amount, "order total amount")?;
        ensure_currency_supported(order_currency_code(&order_ref))?;
        let method = load_payment_method_for_intent(&mut tx, &command).await?;
        let now = current_timestamp_string();
        let payment_intent_id = payment_intent_id(&command);
        let status = CommercePaymentStatus::Pending.as_str();

        // The deterministic ID turns concurrent retries into one insert and one replay lookup.
        let inserted = sqlx::query(
            r#"
            INSERT INTO commerce_payment_intent
                (id, tenant_id, organization_id, owner_user_id, order_id, payment_intent_no,
                 payment_method, provider_code, amount, currency_code, status, request_no,
                 idempotency_key, created_at, updated_at)
            VALUES
                ($1, $2, $3, $4, $5, $6, $7, $8, $9::bigint, $10, $11, $12, $13, $14::timestamptz, $15::timestamptz)
            ON CONFLICT (id) DO NOTHING
           "#,
        )
        .bind(&payment_intent_id)
        .bind(&command.tenant_id)
        .bind(concrete_organization_scope(command.organization_id.as_deref()))
        .bind(&command.owner_user_id)
        .bind(&command.order_id)
        .bind(format!("PAY-{}", order_ref.order_sn))
        .bind(&method.method_key)
        .bind(&method.provider_code)
        .bind(order_ref.total_amount.as_str())
        .bind(order_currency_code(&order_ref))
        .bind(status)
        .bind(&command.request_no)
        .bind(&command.idempotency_key)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to insert payment intent", error))?;

        if inserted.rows_affected() == 0 {
            // 骞跺彂绔炴€佷笅鍙︿竴璇锋眰宸插啓鍏ワ紝鍥炴煡骞惰繑鍥炲凡鏈夎褰曪紝淇濊瘉骞傜瓑璇箟銆?
            tx.commit().await.map_err(|error| {
                store_error(
                    "failed to commit payment intent transaction after conflict",
                    error,
                )
            })?;
            if let Some(existing) = self
                .find_owner_payment_intent_by_idempotency(&command)
                .await?
            {
                ensure_payment_intent_idempotency_replay_matches(&command, &existing)?;
                return Ok(existing);
            }
            return Err(CommerceServiceError::conflict(
                "payment intent idempotency conflict: existing record not found",
            ));
        }

        insert_payment_event(
            &mut tx,
            &PaymentEvent {
                tenant_id: &command.tenant_id,
                organization_id: command.organization_id.as_deref(),
                payment_intent_id: &payment_intent_id,
                payment_attempt_id: None,
                refund_id: None,
                event_type: PAYMENT_EVENT_TYPE_INTENT_CREATED,
                from_status: None,
                to_status: status,
                provider_code: Some(&method.provider_code),
                provider_transaction_id: None,
                out_trade_no: None,
                amount: order_ref.total_amount.as_str(),
                currency_code: order_currency_code(&order_ref),
                source: PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
                actor_id: Some(&command.owner_user_id),
                payload: serde_json::json!({
                    "orderId": command.order_id,
                    "paymentMethod": method.method_key,
                }),
            },
        )
        .await?;

        tx.commit()
            .await
            .map_err(|error| store_error("failed to commit payment intent transaction", error))?;

        Ok(PaymentIntentView {
            payment_intent_id,
            order_id: command.order_id,
            payment_intent_no: command.request_no,
            payment_method: method.method_key,
            provider_code: method.provider_code,
            currency_code: order_currency_code(&order_ref).to_owned(),
            amount: order_ref.total_amount,
            status: status.to_owned(),
        })
    }

    pub async fn retrieve_owner_payment_intent(
        &self,
        query: PaymentIntentDetailQuery,
    ) -> Result<Option<PaymentIntentView>, CommerceServiceError> {
        let organization_id = concrete_organization_scope(query.organization_id.as_deref());
        let row = sqlx::query(
            r#"
            SELECT id, order_id, payment_intent_no, payment_method, provider_code,
                   CAST(amount AS BIGINT)::TEXT AS amount, currency_code, status
            FROM commerce_payment_intent
            WHERE tenant_id = CAST($1 AS TEXT)
              AND organization_id = CAST($2 AS TEXT)
              AND owner_user_id = CAST($3 AS TEXT)
              AND id = CAST($4 AS TEXT)
            LIMIT 1
           "#,
        )
        .bind(&query.tenant_id)
        .bind(organization_id)
        .bind(&query.owner_user_id)
        .bind(&query.payment_intent_id)
        .fetch_optional(self.pool())
        .await
        .map_err(|error| store_error("failed to retrieve payment intent", error))?;

        row.map(map_payment_intent_row).transpose()
    }

    /// Cancels a pending payment intent and its active attempts in one
    /// transaction.
    ///
    /// The intent row is locked `FOR UPDATE` and both updates carry status
    /// preconditions, so a webhook confirmation that commits
    /// `succeeded` first wins and the cancel fails closed 鈥?the previous
    /// check-then-act implementation could overwrite a terminal state.
    pub async fn cancel_owner_payment_intent(
        &self,
        command: CancelOwnerPaymentIntentCommand,
    ) -> Result<PaymentIntentView, CommerceServiceError> {
        // Validates tenant/owner/id scope inputs before the transaction opens.
        PaymentIntentDetailQuery::new(
            &command.tenant_id,
            command.organization_id.as_deref(),
            &command.owner_user_id,
            &command.payment_intent_id,
        )?;
        let organization_scope = concrete_organization_scope(command.organization_id.as_deref());
        let mut tx = self.pool().begin().await.map_err(|error| {
            store_error("failed to begin payment intent cancel transaction", error)
        })?;
        let row = sqlx::query(
            r#"
            SELECT id, order_id, payment_intent_no, payment_method, provider_code,
                   CAST(amount AS BIGINT)::TEXT AS amount, currency_code, status
            FROM commerce_payment_intent
            WHERE tenant_id = CAST($1 AS TEXT)
              AND organization_id = CAST($2 AS TEXT)
              AND owner_user_id = CAST($3 AS TEXT)
              AND id = CAST($4 AS TEXT)
            LIMIT 1
            FOR UPDATE
           "#,
        )
        .bind(&command.tenant_id)
        .bind(organization_scope)
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| store_error("failed to lock payment intent", error))?;
        let Some(intent) = row.map(map_payment_intent_row).transpose()? else {
            return Err(CommerceServiceError::not_found(
                "payment intent was not found",
            ));
        };
        if matches!(
            intent.status.to_ascii_lowercase().as_str(),
            "succeeded" | "closed" | "canceled" | "cancelled"
        ) {
            return Err(CommerceServiceError::conflict(
                "payment intent is not cancelable",
            ));
        }

        let now = current_timestamp_string();
        let canceled = CommercePaymentStatus::Canceled.as_str();
        crate::shared::ensure_payment_status_transition(&intent.status, canceled)?;
        let intent_updated = sqlx::query(
            r#"
            UPDATE commerce_payment_intent
            SET status = $1, updated_at = $2::timestamptz
            WHERE tenant_id = CAST($3 AS TEXT)
              AND owner_user_id = CAST($4 AS TEXT)
              AND id = CAST($5 AS TEXT)
              AND organization_id = CAST($6 AS TEXT)
              AND LOWER(COALESCE(status, '')) IN ('created', 'pending', 'processing')
           "#,
        )
        .bind(canceled)
        .bind(&now)
        .bind(&command.tenant_id)
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .bind(organization_scope)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to cancel payment intent", error))?;
        if intent_updated.rows_affected() != 1 {
            // A concurrent terminal transition (webhook confirmation) committed
            // first; roll back instead of overwriting it.
            return Err(CommerceServiceError::conflict(
                "payment intent changed state concurrently and is no longer cancelable",
            ));
        }

        let attempt_rows = sqlx::query(
            r#"
            SELECT id, payment_intent_id, status, provider_code, provider_transaction_id,
                   out_trade_no, CAST(amount AS BIGINT)::TEXT AS amount, currency_code
            FROM commerce_payment_attempt
            WHERE tenant_id = CAST($1 AS TEXT)
              AND owner_user_id = CAST($2 AS TEXT)
              AND payment_intent_id = CAST($3 AS TEXT)
              AND organization_id = CAST($4 AS TEXT)
              AND LOWER(COALESCE(status, '')) IN ('created', 'pending', 'processing')
            ORDER BY id
            FOR UPDATE
            "#,
        )
        .bind(&command.tenant_id)
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .bind(organization_scope)
        .fetch_all(&mut *tx)
        .await
        .map_err(|error| store_error("failed to lock payment attempts for cancel", error))?;
        let attempt_update = sqlx::query(
            r#"
            UPDATE commerce_payment_attempt
            SET status = $1, updated_at = $2::timestamptz
            WHERE tenant_id = CAST($3 AS TEXT)
              AND owner_user_id = CAST($4 AS TEXT)
              AND payment_intent_id = CAST($5 AS TEXT)
              AND organization_id = CAST($6 AS TEXT)
              AND LOWER(COALESCE(status, '')) IN ('created', 'pending', 'processing')
           "#,
        )
        .bind(canceled)
        .bind(&now)
        .bind(&command.tenant_id)
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .bind(organization_scope)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to cancel payment attempts", error))?;
        if attempt_update.rows_affected() as usize != attempt_rows.len() {
            return Err(CommerceServiceError::storage(
                "payment attempt cancellation did not match the locked attempt set",
            ));
        }
        for attempt_row in &attempt_rows {
            let attempt_id = string_cell(attempt_row, "id");
            let from_status = string_cell(attempt_row, "status");
            let attempt_amount = string_cell(attempt_row, "amount");
            let attempt_currency_code = string_cell(attempt_row, "currency_code");
            let provider_code = string_cell(attempt_row, "provider_code");
            let provider_transaction_id =
                optional_string_cell(attempt_row, "provider_transaction_id");
            let out_trade_no = string_cell(attempt_row, "out_trade_no");
            insert_payment_event(
                &mut tx,
                &PaymentEvent {
                    tenant_id: &command.tenant_id,
                    organization_id: command.organization_id.as_deref(),
                    payment_intent_id: &command.payment_intent_id,
                    payment_attempt_id: Some(&attempt_id),
                    refund_id: None,
                    event_type: PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED,
                    from_status: Some(&from_status),
                    to_status: canceled,
                    provider_code: Some(&provider_code),
                    provider_transaction_id: provider_transaction_id.as_deref(),
                    out_trade_no: Some(&out_trade_no),
                    amount: &attempt_amount,
                    currency_code: &attempt_currency_code,
                    source: PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
                    actor_id: Some(&command.owner_user_id),
                    payload: serde_json::json!({
                        "orderId": intent.order_id,
                        "scope": "intent_cancel",
                    }),
                },
            )
            .await?;
        }
        if attempt_rows.is_empty() {
            // An intent may be canceled before any attempt exists. Record the
            // intent-level cancellation with a null attempt id so the timeline
            // still explains why the intent moved.
            insert_payment_event(
                &mut tx,
                &PaymentEvent {
                    tenant_id: &command.tenant_id,
                    organization_id: command.organization_id.as_deref(),
                    payment_intent_id: &command.payment_intent_id,
                    payment_attempt_id: None,
                    refund_id: None,
                    event_type: PAYMENT_EVENT_TYPE_ATTEMPT_CANCELED,
                    from_status: Some(&intent.status),
                    to_status: canceled,
                    provider_code: Some(&intent.provider_code),
                    provider_transaction_id: None,
                    out_trade_no: None,
                    amount: intent.amount.as_str(),
                    currency_code: &intent.currency_code,
                    source: PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
                    actor_id: Some(&command.owner_user_id),
                    payload: serde_json::json!({
                        "orderId": intent.order_id,
                        "scope": "intent_cancel",
                    }),
                },
            )
            .await?;
        }
        tx.commit().await.map_err(|error| {
            store_error("failed to commit payment intent cancellation", error)
        })?;

        Ok(PaymentIntentView {
            status: canceled.to_owned(),
            ..intent
        })
    }

    pub async fn create_owner_payment_attempt(
        &self,
        command: CreateOwnerPaymentAttemptCommand,
    ) -> Result<CreateOwnerPaymentAttemptOutcome, CommerceServiceError> {
        if let Some(existing) = self
            .find_owner_payment_attempt_by_idempotency(&command)
            .await?
        {
            ensure_payment_attempt_idempotency_replay_matches(&command, &existing)?;
            return Ok(existing);
        }

        let intent_query = PaymentIntentDetailQuery::new(
            &command.tenant_id,
            command.organization_id.as_deref(),
            &command.owner_user_id,
            &command.payment_intent_id,
        )?;
        let organization_scope = concrete_organization_scope(command.organization_id.as_deref());
        let Some(intent) = self.retrieve_owner_payment_intent(intent_query).await? else {
            return Err(CommerceServiceError::not_found(
                "payment intent was not found",
            ));
        };
        if matches!(
            intent.status.to_ascii_lowercase().as_str(),
            "succeeded" | "closed" | "canceled" | "cancelled"
        ) {
            return Err(CommerceServiceError::conflict(
                "payment intent is not attemptable",
            ));
        }

        if let Some(existing) = load_reusable_payment_attempt(self.pool(), &command).await? {
            return Ok(existing);
        }

        let reference_query = OrderPaymentReferenceQuery::new(
            &command.tenant_id,
            command.organization_id.as_deref(),
            &command.owner_user_id,
            &intent.order_id,
        )?;
        let mut tx =
            self.pool().begin().await.map_err(|error| {
                store_error("failed to begin payment attempt transaction", error)
            })?;
        let Some(order_ref) =
            load_order_payment_reference_postgres(&mut tx, &reference_query).await?
        else {
            return Err(CommerceServiceError::not_found("order was not found"));
        };
        if !order_payment_reference_is_payable(&order_ref) {
            return Err(CommerceServiceError::conflict("order is not payable"));
        }
        // The attempt's stored amount and currency are what the adapter sends to
        // the PSP; validate them again here so a legacy row written before the
        // intent guard cannot be charged at the wrong magnitude.
        require_positive_minor(&intent.amount, "payment intent amount")?;
        ensure_currency_supported(&intent.currency_code)?;

        // The intent stores the payment method, not a caller scene. Derive the
        // platform from the method so channel `scene_code` preference and
        // route-rule `client_platform` still apply on the intent -> attempt
        // path (the same mapping the cashier now sends explicitly).
        let platform_scene = client_platform_for_payment_scene(&intent.payment_method);
        let channel = select_payment_channel_postgres(
            &mut tx,
            &command.tenant_id,
            command.organization_id.as_deref(),
            &intent.payment_method,
            &intent.currency_code,
            intent.amount.as_str(),
            Some(platform_scene.as_str()),
        )
        .await?;

        let now = current_timestamp_string();
        let attempt_id = payment_attempt_id(&command);
        let out_trade_no = crate::shared::provider_out_trade_no(
            &command.tenant_id,
            &intent.order_id,
            &command.idempotency_key,
        );
        let pending = CommercePaymentStatus::Pending.as_str();
        let callback_payload =
            crate::shared::payment_attempt_callback_payload(channel.provider_account_id.as_deref());

        let insert = sqlx::query(
            r#"
            INSERT INTO commerce_payment_attempt
                (id, tenant_id, organization_id, owner_user_id, payment_intent_id, order_id,
                 payment_method, provider_code, channel_id, out_trade_no, amount, currency_code, status,
                 callback_payload, request_no, idempotency_key, expires_at, created_at, paid_at, updated_at)
            VALUES
                ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::bigint, $12, $13, $14::jsonb, $15, $16, $17::timestamptz, $18::timestamptz, NULL, $19::timestamptz)
            ON CONFLICT (id) DO NOTHING
           "#,
        )
        .bind(&attempt_id)
        .bind(&command.tenant_id)
        .bind(concrete_organization_scope(command.organization_id.as_deref()))
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .bind(&intent.order_id)
        .bind(&intent.payment_method)
        .bind(&channel.provider_code)
        .bind(channel.channel_id.as_deref())
        .bind(&out_trade_no)
        .bind(intent.amount.as_str())
        .bind(&intent.currency_code)
        .bind(pending)
        .bind(&callback_payload)
        .bind(&command.request_no)
        .bind(&command.idempotency_key)
        .bind(order_ref.expires_at.as_deref())
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to insert payment attempt", error))?;

        if insert.rows_affected() == 0 {
            let row = sqlx::query(
                r#"
                SELECT id, payment_intent_id, order_id, out_trade_no, CAST(amount AS BIGINT)::TEXT AS amount,
                       payment_method, provider_code, channel_id, status
                FROM commerce_payment_attempt
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND owner_user_id = CAST($2 AS TEXT)
                  AND id = CAST($3 AS TEXT)
                  AND organization_id = CAST($4 AS TEXT)
                LIMIT 1
               "#,
            )
            .bind(&command.tenant_id)
            .bind(&command.owner_user_id)
            .bind(&attempt_id)
            .bind(organization_scope)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|error| store_error("failed to load payment attempt idempotency replay", error))?;

            tx.commit().await.map_err(|error| {
                store_error("failed to commit payment attempt idempotency replay", error)
            })?;
            return row
                .map(map_payment_attempt_row)
                .transpose()?
                .ok_or_else(|| {
                    CommerceServiceError::storage("payment attempt idempotency replay failed")
                });
        }

        insert_payment_event(
            &mut tx,
            &PaymentEvent {
                tenant_id: &command.tenant_id,
                organization_id: command.organization_id.as_deref(),
                payment_intent_id: &command.payment_intent_id,
                payment_attempt_id: Some(&attempt_id),
                refund_id: None,
                event_type: PAYMENT_EVENT_TYPE_ATTEMPT_CREATED,
                from_status: None,
                to_status: pending,
                provider_code: Some(&channel.provider_code),
                provider_transaction_id: None,
                out_trade_no: Some(&out_trade_no),
                amount: intent.amount.as_str(),
                currency_code: &intent.currency_code,
                source: PAYMENT_EVENT_SOURCE_OWNER_CHECKOUT,
                actor_id: Some(&command.owner_user_id),
                payload: serde_json::json!({
                    "orderId": intent.order_id,
                    "paymentMethod": intent.payment_method,
                }),
            },
        )
        .await?;

        sqlx::query(
            r#"
            UPDATE commerce_payment_intent
            SET status = $1, updated_at = $2::timestamptz
            WHERE tenant_id = CAST($3 AS TEXT)
              AND owner_user_id = CAST($4 AS TEXT)
              AND id = CAST($5 AS TEXT)
              AND organization_id = CAST($6 AS TEXT)
              AND LOWER(COALESCE(status, '')) IN ('created', 'pending', 'processing')
           "#,
        )
        .bind(pending)
        .bind(&now)
        .bind(&command.tenant_id)
        .bind(&command.owner_user_id)
        .bind(&command.payment_intent_id)
        .bind(organization_scope)
        .execute(&mut *tx)
        .await
        .map_err(|error| store_error("failed to update payment intent status", error))?;

        tx.commit()
            .await
            .map_err(|error| store_error("failed to commit payment attempt transaction", error))?;

        let mut payment_params = std::collections::BTreeMap::new();
        if let Some(channel_id) = channel.channel_id {
            payment_params.insert("channelId".to_owned(), channel_id);
        }
        Ok(CreateOwnerPaymentAttemptOutcome {
            attempt_id,
            payment_intent_id: command.payment_intent_id,
            order_id: intent.order_id,
            out_trade_no,
            amount: intent.amount,
            payment_method: intent.payment_method,
            provider_code: channel.provider_code,
            status: pending.to_owned(),
            payment_params,
        })
    }

    async fn find_owner_payment_intent_by_idempotency(
        &self,
        command: &CreateOwnerPaymentIntentCommand,
    ) -> Result<Option<PaymentIntentView>, CommerceServiceError> {
        let organization_id = concrete_organization_scope(command.organization_id.as_deref());
        let row = sqlx::query(
            r#"
            SELECT id, order_id, payment_intent_no, payment_method, provider_code,
                   CAST(amount AS BIGINT)::TEXT AS amount, currency_code, status
            FROM commerce_payment_intent
            WHERE tenant_id = CAST($1 AS TEXT)
              AND order_id = CAST($2 AS TEXT)
              AND idempotency_key = CAST($3 AS TEXT)
              AND organization_id = CAST($4 AS TEXT)
              AND owner_user_id = CAST($5 AS TEXT)
              AND deleted_at IS NULL
            LIMIT 1
           "#,
        )
        .bind(&command.tenant_id)
        .bind(&command.order_id)
        .bind(&command.idempotency_key)
        .bind(organization_id)
        .bind(&command.owner_user_id)
        .fetch_optional(self.pool())
        .await
        .map_err(|error| store_error("failed to load payment intent idempotency replay", error))?;

        row.map(map_payment_intent_row).transpose()
    }

    async fn find_owner_payment_attempt_by_idempotency(
        &self,
        command: &CreateOwnerPaymentAttemptCommand,
    ) -> Result<Option<CreateOwnerPaymentAttemptOutcome>, CommerceServiceError> {
        let attempt_id = payment_attempt_id(command);
        let organization_id = concrete_organization_scope(command.organization_id.as_deref());
        let row = sqlx::query(
            r#"
            SELECT id, payment_intent_id, order_id, out_trade_no, CAST(amount AS BIGINT)::TEXT AS amount,
                   payment_method, provider_code, channel_id, status
            FROM commerce_payment_attempt
            WHERE tenant_id = CAST($1 AS TEXT)
              AND organization_id = CAST($2 AS TEXT)
              AND owner_user_id = CAST($3 AS TEXT)
              AND id = CAST($4 AS TEXT)
              AND deleted_at IS NULL
            LIMIT 1
           "#,
        )
        .bind(&command.tenant_id)
        .bind(organization_id)
        .bind(&command.owner_user_id)
        .bind(&attempt_id)
        .fetch_optional(self.pool())
        .await
        .map_err(|error| store_error("failed to load payment attempt idempotency replay", error))?;

        row.map(map_payment_attempt_row).transpose()
    }
}

async fn load_payment_method_for_intent(
    tx: &mut Transaction<'_, Postgres>,
    command: &CreateOwnerPaymentIntentCommand,
) -> Result<ResolvedPaymentMethod, CommerceServiceError> {
    let organization_scope = command
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("0");
    let row = sqlx::query(
        r#"
        WITH scoped_methods AS (
            SELECT m.*,
                   CASE
                       WHEN m.organization_id = CAST($3 AS TEXT) THEN 0
                       WHEN m.organization_id = '0' THEN 1
                       ELSE 2
                   END AS scope_rank
            FROM commerce_payment_method m
            WHERE m.method_key = $1
              AND m.status = 'active'
              AND m.tenant_id = CAST($2 AS TEXT)
              AND (
                    m.organization_id = CAST($3 AS TEXT)
                    OR (
                        m.organization_id = '0'
                        AND CAST($3 AS TEXT) <> '0'
                        AND NOT EXISTS (
                            SELECT 1
                            FROM commerce_payment_method mo
                            WHERE mo.tenant_id = CAST($2 AS TEXT)
                              AND mo.organization_id = CAST($3 AS TEXT)
                              AND mo.method_key = $1
                              AND mo.deleted_at IS NULL
                        )
                    )
                  )
              AND m.deleted_at IS NULL
        ),
        selected_method AS (
            SELECT *
            FROM scoped_methods
            ORDER BY scope_rank ASC, sort_order ASC, id ASC
            LIMIT 1
        )
        SELECT m.method_key, m.provider_code
        FROM selected_method m
        WHERE NOT EXISTS (
                SELECT 1
                FROM commerce_payment_channel c0
                WHERE c0.tenant_id = m.tenant_id
                  AND (
                        c0.method_id = m.id
                        OR (c0.method_id IS NULL AND c0.provider_code = m.provider_code)
                      )
                  AND (
                        c0.organization_id = CAST($3 AS TEXT)
                        OR (c0.organization_id = '0' AND CAST($3 AS TEXT) <> '0')
                      )
                  AND c0.deleted_at IS NULL
              )
           OR EXISTS (
                SELECT 1
                FROM commerce_payment_channel c
                LEFT JOIN commerce_payment_provider_account a
                  ON a.id = c.provider_account_id AND a.deleted_at IS NULL
                WHERE c.tenant_id = m.tenant_id
                  AND (
                        c.method_id = m.id
                        OR (c.method_id IS NULL AND c.provider_code = m.provider_code)
                      )
                  AND c.organization_id = CASE
                        WHEN CAST($3 AS TEXT) <> '0' AND EXISTS (
                            SELECT 1
                            FROM commerce_payment_channel cx
                            WHERE cx.tenant_id = m.tenant_id
                              AND cx.organization_id = CAST($3 AS TEXT)
                              AND (
                                    cx.method_id = m.id
                                    OR (cx.method_id IS NULL AND cx.provider_code = m.provider_code)
                                  )
                              AND cx.status = 'active'
                              AND cx.deleted_at IS NULL
                        ) THEN CAST($3 AS TEXT)
                        ELSE '0'
                      END
                  AND c.status = 'active'
                  AND c.deleted_at IS NULL
                  AND (
                        c.provider_account_id IS NULL
                        OR (
                            a.status = 'active'
                            AND LOWER(a.provider_code) = LOWER(m.provider_code)
                            AND a.tenant_id = m.tenant_id
                            AND (
                                a.organization_id = c.organization_id
                                OR (a.organization_id = '0' AND c.organization_id <> '0')
                              )
                        )
                      )
              )
        LIMIT 1
       "#,
    )
    .bind(&command.payment_method)
    .bind(&command.tenant_id)
    .bind(organization_scope)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to load payment method for intent", error))?;

    row.map(|row| ResolvedPaymentMethod {
        method_key: string_cell(&row, "method_key"),
        provider_code: string_cell(&row, "provider_code"),
    })
    .ok_or_else(|| CommerceServiceError::conflict("payment method is unavailable"))
}

async fn load_reusable_payment_attempt(
    pool: &sqlx::PgPool,
    command: &CreateOwnerPaymentAttemptCommand,
) -> Result<Option<CreateOwnerPaymentAttemptOutcome>, CommerceServiceError> {
    let organization_id = concrete_organization_scope(command.organization_id.as_deref());
    let row = sqlx::query(
        r#"
        SELECT pa.id, pa.payment_intent_id, pa.order_id, pa.out_trade_no, CAST(pa.amount AS BIGINT)::TEXT AS amount,
               pa.payment_method, pa.provider_code, pa.channel_id, pa.status
        FROM commerce_payment_attempt pa
        INNER JOIN commerce_order o
            ON o.tenant_id = pa.tenant_id
           AND o.organization_id = pa.organization_id
           AND o.id = pa.order_id
           AND o.owner_user_id = pa.owner_user_id
        WHERE pa.tenant_id = CAST($1 AS TEXT)
          AND pa.organization_id = CAST($2 AS TEXT)
          AND pa.owner_user_id = CAST($3 AS TEXT)
          AND pa.payment_intent_id = CAST($4 AS TEXT)
          AND LOWER(COALESCE(pa.status, '')) IN ('created', 'pending', 'processing')
          AND pa.deleted_at IS NULL
          AND pa.expires_at IS NOT NULL
          AND pa.expires_at > NOW()
          AND o.expired_at IS NOT NULL
          AND o.expired_at > NOW()
        ORDER BY pa.created_at DESC, pa.id DESC
        LIMIT 1
       "#,
    )
    .bind(&command.tenant_id)
    .bind(organization_id)
    .bind(&command.owner_user_id)
    .bind(&command.payment_intent_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load reusable payment attempt", error))?;

    row.map(map_payment_attempt_row).transpose()
}

fn map_payment_intent_row(
    row: sqlx::postgres::PgRow,
) -> Result<PaymentIntentView, CommerceServiceError> {
    let amount = stored_money_minor(&string_cell(&row, "amount"))?;
    Ok(PaymentIntentView {
        payment_intent_id: string_cell(&row, "id"),
        order_id: string_cell(&row, "order_id"),
        payment_intent_no: string_cell(&row, "payment_intent_no"),
        payment_method: string_cell(&row, "payment_method"),
        provider_code: string_cell(&row, "provider_code"),
        amount: CommerceMoney::new(&amount).map_err(CommerceServiceError::storage)?,
        currency_code: string_cell(&row, "currency_code"),
        status: string_cell(&row, "status"),
    })
}

fn map_payment_attempt_row(
    row: sqlx::postgres::PgRow,
) -> Result<CreateOwnerPaymentAttemptOutcome, CommerceServiceError> {
    let mut payment_params = std::collections::BTreeMap::new();
    let channel_id = string_cell(&row, "channel_id");
    if !channel_id.trim().is_empty() {
        payment_params.insert("channelId".to_owned(), channel_id);
    }
    let amount = stored_money_minor(&string_cell(&row, "amount"))?;
    Ok(CreateOwnerPaymentAttemptOutcome {
        attempt_id: string_cell(&row, "id"),
        payment_intent_id: string_cell(&row, "payment_intent_id"),
        order_id: string_cell(&row, "order_id"),
        out_trade_no: string_cell(&row, "out_trade_no"),
        amount: CommerceMoney::new(&amount).map_err(CommerceServiceError::storage)?,
        payment_method: string_cell(&row, "payment_method"),
        provider_code: string_cell(&row, "provider_code"),
        status: string_cell(&row, "status"),
        payment_params,
    })
}

fn payment_intent_id(command: &CreateOwnerPaymentIntentCommand) -> String {
    stable_storage_id(&[
        "payment-intent",
        &command.tenant_id,
        &command.order_id,
        &command.idempotency_key,
    ])
}

fn payment_attempt_id(command: &CreateOwnerPaymentAttemptCommand) -> String {
    stable_storage_id(&[
        "payment-attempt",
        &command.tenant_id,
        &command.payment_intent_id,
        &command.idempotency_key,
    ])
}

fn stable_storage_id(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|part| {
            part.chars()
                .map(|character| {
                    if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                        character
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn store_error(message: &str, error: impl std::fmt::Display) -> CommerceServiceError {
    CommerceServiceError::storage(format!("{message}: {error}"))
}

fn current_timestamp_string() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn optional_string_cell(row: &sqlx::postgres::PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}

fn string_cell(row: &sqlx::postgres::PgRow, column: &str) -> String {
    optional_string_cell(row, column).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::order_currency_code;
    use sdkwork_contract_service::CommerceMoney;
    use sdkwork_payment_service::OrderPaymentReferenceSnapshot;

    fn snapshot_with_currency(currency_code: Option<String>) -> OrderPaymentReferenceSnapshot {
        OrderPaymentReferenceSnapshot {
            expires_at: None,
            order_id: "order-1".to_owned(),
            order_sn: "SN-1".to_owned(),
            order_subject: None,
            status: "pending_payment".to_owned(),
            total_amount: CommerceMoney::new("1").expect("amount"),
            currency_code,
            pay_time: None,
        }
    }

    #[test]
    fn intent_currency_follows_the_order_currency() {
        assert_eq!(
            order_currency_code(&snapshot_with_currency(Some("USD".to_owned()))),
            "USD"
        );
        assert_eq!(
            order_currency_code(&snapshot_with_currency(Some("CNY".to_owned()))),
            "CNY"
        );
    }

    #[test]
    fn intent_currency_defaults_to_cny_when_order_has_none() {
        assert_eq!(order_currency_code(&snapshot_with_currency(None)), "CNY");
        assert_eq!(
            order_currency_code(&snapshot_with_currency(Some("  ".to_owned()))),
            "CNY"
        );
    }

    #[test]
    fn payment_method_resolution_blocks_tenant_fallback_for_configured_organization_method() {
        let source = include_str!("postgres_payment_intent.rs").replace("\r\n", "\n");
        assert!(source.contains("FROM commerce_payment_method mo"));
        assert!(source.contains("mo.tenant_id = CAST($2 AS TEXT)"));
        assert!(source.contains("mo.organization_id = CAST($3 AS TEXT)"));
        assert!(source.contains("mo.method_key = $1"));
        assert!(source.contains("mo.deleted_at IS NULL"));
    }
}
