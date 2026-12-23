//! Payment-app → merchant resolution used at checkout.
//!
//! A provider credential account can be shared by several business AppIDs.
//! The merchant row and this binding are therefore the routing inputs; the
//! provider account's old `metadata.appId` is not.

use sdkwork_contract_service::CommerceServiceError;
use sqlx::{Pool, Postgres, Row};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedPaymentAppBinding {
    pub app_identity_id: String,
    pub provider_app_id: String,
    pub merchant_id: String,
    pub merchant_no: String,
    pub product_code: String,
    source_kind: String,
    source_id: String,
}

/// Resolves the payment AppID and merchant for one checkout.
///
/// When the caller does not pass `payment_app_id`, a Deploy application's own
/// payment identity wins over channel identities sharing the same credential
/// account. Identities owned by other Deploy applications never leak into that
/// automatic choice; channel identities remain usable for JSAPI checkout.
pub async fn resolve_payment_app_binding_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_account_id: &str,
    product_code: &str,
    payment_app_id: Option<&str>,
    payment_merchant_id: Option<&str>,
    caller_app_id: Option<&str>,
) -> Result<Option<ResolvedPaymentAppBinding>, CommerceServiceError> {
    let rows = sqlx::query(
        r#"
        SELECT ai.id AS app_identity_id,
               ai.provider_app_id,
               b.merchant_id,
               m.merchant_no,
               bp.product_code,
               ai.source_kind,
               ai.source_id
        FROM commerce_payment_app_identity ai
        JOIN commerce_payment_merchant_app_binding b
          ON b.tenant_id = ai.tenant_id
         AND b.organization_id = ai.organization_id
         AND b.app_identity_id = ai.id
         AND b.deleted_at IS NULL
         AND b.status = 'active'
         AND b.confirmation_status = 'confirmed'
        JOIN commerce_payment_binding_product bp
          ON bp.binding_id = b.id
         AND bp.status = 'active'
         AND bp.product_code = CAST($4 AS TEXT)
        JOIN commerce_payment_merchant m
          ON m.id = b.merchant_id
         AND m.tenant_id = b.tenant_id
         AND m.organization_id = b.organization_id
         AND m.deleted_at IS NULL
         AND m.status = 'active'
         AND ai.provider_code = m.provider_code
         AND m.provider_account_id = CAST($3 AS TEXT)
        WHERE ai.tenant_id = CAST($1 AS TEXT)
          AND CAST(ai.organization_id AS TEXT) = CAST($2 AS TEXT)
          AND ai.deleted_at IS NULL
          AND ai.status = 'active'
          AND ($5::text IS NULL OR ai.id = CAST($5 AS TEXT))
          AND ($6::text IS NULL OR m.id = CAST($6 AS TEXT))
          AND (
            $5::text IS NOT NULL
            OR $7::text IS NULL
            OR ai.source_kind <> 'deploy_application'
            OR ai.source_id = CAST($7 AS TEXT)
          )
        ORDER BY CASE
                   WHEN $7::text IS NOT NULL
                    AND ai.source_kind = 'deploy_application'
                    AND ai.source_id = CAST($7 AS TEXT) THEN 0
                   ELSE 1
                 END ASC,
                 bp.priority ASC, b.created_at ASC, b.id ASC
        LIMIT 2
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id.unwrap_or("0"))
    .bind(provider_account_id)
    .bind(product_code)
    .bind(payment_app_id)
    .bind(payment_merchant_id)
    .bind(caller_app_id)
    .fetch_all(pool)
    .await
    .map_err(|error| {
        tracing::error!(%error, "failed to resolve payment app binding");
        CommerceServiceError::storage("failed to resolve payment app binding")
    })?;
    // The SQL deliberately keeps channel identities as a fallback for JSAPI
    // checkout. If the calling Deploy application owns any candidate, only its
    // own identities may participate in automatic selection.
    let selected: Vec<&sqlx::postgres::PgRow> = if let Some(caller) = caller_app_id {
        let owned: Vec<&sqlx::postgres::PgRow> = rows
            .iter()
            .filter(|row| {
                row.get::<String, _>("source_kind") == "deploy_application"
                    && row.get::<String, _>("source_id") == caller
            })
            .collect();
        if owned.is_empty() {
            rows.iter().collect()
        } else {
            owned
        }
    } else {
        rows.iter().collect()
    };
    match selected.as_slice() {
        [] => Ok(None),
        [row] => {
            let source_kind: String = row.get("source_kind");
            let source_id: String = row.get("source_id");
            if source_kind == "deploy_application"
                && caller_app_id.is_some_and(|caller| caller != source_id)
            {
                return Err(CommerceServiceError::unauthorized(
                    "payment app identity is owned by another application",
                ));
            }
            Ok(Some(ResolvedPaymentAppBinding {
                app_identity_id: row.get("app_identity_id"),
                provider_app_id: row.get("provider_app_id"),
                merchant_id: row.get("merchant_id"),
                merchant_no: row.get("merchant_no"),
                product_code: row.get("product_code"),
                source_kind,
                source_id,
            }))
        }
        _ => Err(CommerceServiceError::conflict(
            "payment app is bound to multiple merchants for this product; provide paymentAppId or paymentMerchantId",
        )),
    }
}

/// Resolves an AppID solely for provider webhook signature verification when
/// the encrypted notification cannot reveal the original attempt before it is
/// decrypted. Trading identity is still resolved from the attempt snapshot by
/// the ingest pipeline; this value is never used to choose a merchant.
pub async fn resolve_webhook_verification_app_id_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_account_id: &str,
) -> Result<Option<String>, CommerceServiceError> {
    sqlx::query_scalar(
        "SELECT ai.provider_app_id \
         FROM commerce_payment_app_identity ai \
         JOIN commerce_payment_merchant_app_binding b \
           ON b.tenant_id = ai.tenant_id AND b.organization_id = ai.organization_id \
          AND b.app_identity_id = ai.id AND b.deleted_at IS NULL \
          AND b.status = 'active' AND b.confirmation_status = 'confirmed' \
         JOIN commerce_payment_merchant m \
           ON m.id = b.merchant_id AND m.tenant_id = b.tenant_id \
          AND m.organization_id = b.organization_id AND m.deleted_at IS NULL \
          AND m.status = 'active' \
         WHERE ai.tenant_id = CAST($1 AS TEXT) \
           AND ai.organization_id = CAST($2 AS TEXT) \
           AND ai.deleted_at IS NULL AND ai.status = 'active' \
           AND m.provider_account_id = CAST($3 AS TEXT) \
           AND ai.provider_code = m.provider_code \
         ORDER BY b.created_at ASC, b.id ASC LIMIT 1",
    )
    .bind(tenant_id)
    .bind(organization_id.unwrap_or("0"))
    .bind(provider_account_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| {
        tracing::error!(%error, "failed to resolve webhook verification AppID");
        CommerceServiceError::storage("failed to resolve webhook verification AppID")
    })
}
