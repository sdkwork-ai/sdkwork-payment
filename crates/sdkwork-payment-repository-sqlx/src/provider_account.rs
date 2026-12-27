use crate::provider_credential::load_provider_credentials_postgres;
use crate::shared::{store_error, string_cell};
use sdkwork_contract_service::CommerceServiceError;
use serde_json::Value;
use sqlx::{Pool, Postgres, Row};
#[derive(Clone, Eq, PartialEq)]
pub struct PaymentProviderAccountRecord {
    pub id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub provider_code: String,
    pub merchant_id: Option<String>,
    pub environment: String,
    pub secret_ref: String,
    pub webhook_secret_ref: Option<String>,
    pub certificate_ref: Option<String>,
    pub primary_secret: Option<String>,
    pub webhook_secret: Option<String>,
    pub certificate: Option<String>,
    pub metadata: Value,
}
fn requested_organization_scope(organization_id: Option<&str>) -> &str {
    organization_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("0")
}
impl std::fmt::Debug for PaymentProviderAccountRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PaymentProviderAccountRecord")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("organization_id", &self.organization_id)
            .field("provider_code", &self.provider_code)
            .field("merchant_id", &self.merchant_id)
            .field("environment", &self.environment)
            .field("has_primary_secret", &self.primary_secret.is_some())
            .field("has_webhook_secret", &self.webhook_secret.is_some())
            .field("has_certificate", &self.certificate.is_some())
            .finish_non_exhaustive()
    }
}
pub fn ensure_provider_account_matches(
    account: Option<&PaymentProviderAccountRecord>,
    provider_code: &str,
) -> Result<(), CommerceServiceError> {
    if account.is_some_and(|account| !account.provider_code.eq_ignore_ascii_case(provider_code)) {
        return Err(CommerceServiceError::conflict(
            "payment provider account does not match the persisted provider snapshot",
        ));
    }
    Ok(())
}

/// Applies the payment-time AppID snapshot to a provider credential record.
///
/// The AppID is routing context, not a credential-account setting. Callers
/// that act on an existing attempt (close, query, refund) must take it from the
/// attempt snapshot so a later association change cannot alter the result.
pub fn apply_provider_app_id_snapshot(
    record: &mut PaymentProviderAccountRecord,
    provider_code: &str,
    provider_app_id: Option<&str>,
) -> Result<(), CommerceServiceError> {
    if !provider_code.eq_ignore_ascii_case("wechat_pay") {
        return Ok(());
    }
    let provider_app_id = provider_app_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            CommerceServiceError::conflict("original WeChat payment has no AppID snapshot")
        })?;
    if !record.metadata.is_object() {
        record.metadata = serde_json::json!({});
    }
    if let Some(metadata) = record.metadata.as_object_mut() {
        metadata.insert(
            "appId".to_owned(),
            serde_json::Value::String(provider_app_id.to_owned()),
        );
    }
    Ok(())
}
fn metadata_from_jsonb(raw: Result<Value, sqlx::Error>) -> Value {
    raw.unwrap_or(Value::Object(Default::default()))
}
pub async fn load_active_provider_account_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_code: &str,
) -> Result<Option<PaymentProviderAccountRecord>, CommerceServiceError> {
    let requested = requested_organization_scope(organization_id);
    let org_rows = load_active_provider_account_rows_postgres(
        pool,
        tenant_id,
        requested,
        provider_code,
    )
    .await?;
    match org_rows.as_slice() {
        [] if requested != "0" => {
            // A present organization configuration that is inactive, disabled,
            // or soft-deleted is an organization configuration failure. It must
            // fail closed instead of silently falling through to the tenant
            // global merchant account (PAYMENT_SCOPE_SPEC.md section 4).
            let configured: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1
                    FROM commerce_payment_provider_account
                    WHERE tenant_id = CAST($1 AS TEXT)
                      AND organization_id = CAST($2 AS TEXT)
                      AND LOWER(provider_code) = LOWER(CAST($3 AS TEXT))
                      AND deleted_at IS NULL
                )",
            )
            .bind(tenant_id)
            .bind(requested)
            .bind(provider_code)
            .fetch_one(pool)
            .await
            .map_err(|error| store_error("failed to inspect payment provider account scope", error))?;
            if configured {
                return Err(CommerceServiceError::conflict(
                    "organization payment provider account is configured but not active",
                ));
            }
            let fallback_rows =
                load_active_provider_account_rows_postgres(pool, tenant_id, "0", provider_code)
                    .await?;
            match fallback_rows.as_slice() {
                [] => Ok(None),
                [row] => Ok(Some(hydrate_postgres(pool, row.clone()).await?)),
                _ => Err(CommerceServiceError::conflict(
                    "multiple active payment provider accounts require deterministic channel routing",
                )),
            }
        }
        [] => Ok(None),
        [row] => Ok(Some(hydrate_postgres(pool, row.clone()).await?)),
        _ => Err(CommerceServiceError::conflict(
            "multiple active payment provider accounts require deterministic channel routing",
        )),
    }
}

async fn load_active_provider_account_rows_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: &str,
    provider_code: &str,
) -> Result<Vec<PaymentProviderAccountRecord>, CommerceServiceError> {
    let rows = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, provider_code, merchant_id, environment, secret_ref,
               webhook_secret_ref, certificate_ref, metadata
        FROM commerce_payment_provider_account
        WHERE tenant_id = CAST($1 AS TEXT)
          AND organization_id = CAST($2 AS TEXT)
          AND LOWER(provider_code) = LOWER(CAST($3 AS TEXT))
          AND status = 'active'
          AND deleted_at IS NULL
        ORDER BY updated_at DESC, id DESC
        LIMIT 2
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(provider_code)
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to load payment provider account", error))?;
    Ok(rows
        .iter()
        .map(map_provider_account_row_postgres)
        .collect::<Vec<_>>())
}

/// Lists active provider accounts for `provider_code` across ALL tenants,
/// hydrated with their (decrypted) secrets, oldest-tenant first.
///
/// Used by the webhook framework for providers whose callback bodies cannot
/// be pre-parsed to resolve a tenant (WeChat Pay v3 encrypts the resource,
/// so the merchant identity only becomes known after decryption): the
/// framework tries each candidate account's verification key in turn and
/// the AES-GCM authentication decides ownership. Bounded by `limit` so a
/// misconfigured tenant explosion cannot turn one webhook into an
/// unbounded scan.
pub async fn list_active_provider_accounts_postgres(
    pool: &Pool<Postgres>,
    provider_code: &str,
    limit: i64,
) -> Result<Vec<PaymentProviderAccountRecord>, CommerceServiceError> {
    let rows = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, provider_code, merchant_id, environment, secret_ref,
               webhook_secret_ref, certificate_ref, metadata
        FROM commerce_payment_provider_account
        WHERE LOWER(provider_code) = LOWER(CAST($1 AS TEXT))
          AND status = 'active'
          AND deleted_at IS NULL
        ORDER BY tenant_id ASC, organization_id ASC, updated_at DESC, id DESC
        LIMIT $2
        "#,
    )
    .bind(provider_code)
    .bind(limit.clamp(1, 500))
    .fetch_all(pool)
    .await
    .map_err(|error| {
        store_error("failed to list active payment provider accounts", error)
    })?;
    let mut accounts = Vec::with_capacity(rows.len());
    for row in &rows {
        accounts.push(hydrate_postgres(pool, map_provider_account_row_postgres(row)).await?);
    }
    Ok(accounts)
}

pub async fn load_active_provider_account_by_id_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_account_id: &str,
) -> Result<Option<PaymentProviderAccountRecord>, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, provider_code, merchant_id, environment, secret_ref,
               webhook_secret_ref, certificate_ref, metadata
        FROM commerce_payment_provider_account
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND (organization_id = CAST($3 AS TEXT) OR organization_id = '0')
          AND status = 'active'
          AND deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(provider_account_id)
    .bind(tenant_id)
    .bind(organization_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load payment provider account by id", error))?;
    match row {
        Some(row) => Ok(Some(
            hydrate_postgres(pool, map_provider_account_row_postgres(&row)).await?,
        )),
        None => Ok(None),
    }
}
pub async fn load_provider_account_for_existing_payment_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_account_id: &str,
) -> Result<Option<PaymentProviderAccountRecord>, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, provider_code, merchant_id, environment, secret_ref,
               webhook_secret_ref, certificate_ref, metadata
        FROM commerce_payment_provider_account
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND (organization_id = CAST($3 AS TEXT) OR organization_id = '0')
          AND status IN ('active', 'inactive', 'deprecated')
          AND deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(provider_account_id)
    .bind(tenant_id)
    .bind(organization_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load historical payment provider account", error))?;
    match row {
        Some(row) => Ok(Some(
            hydrate_postgres(pool, map_provider_account_row_postgres(&row)).await?,
        )),
        None => Ok(None),
    }
}
pub async fn load_active_provider_account_for_channel_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    channel_id: &str,
    provider_code: &str,
) -> Result<Option<PaymentProviderAccountRecord>, CommerceServiceError> {
    let row = sqlx::query(
        r#"
        SELECT provider_account_id
        FROM commerce_payment_channel
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND (organization_id = CAST($3 AS TEXT) OR organization_id = '0')
          AND LOWER(provider_code) = LOWER(CAST($4 AS TEXT))
          AND status = 'active'
          AND deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(channel_id)
    .bind(tenant_id)
    .bind(organization_id)
    .bind(provider_code)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load payment channel account binding", error))?
    .ok_or_else(|| CommerceServiceError::conflict("payment channel is no longer active"))?;
    let provider_account_id: Option<String> = row.try_get("provider_account_id").ok().flatten();
    let Some(provider_account_id) = provider_account_id else {
        return Ok(None);
    };
    load_active_provider_account_by_id_postgres(
        pool,
        tenant_id,
        organization_id,
        &provider_account_id,
    )
    .await?
    .map(Some)
    .ok_or_else(|| {
        CommerceServiceError::conflict("payment channel provider account is no longer active")
    })
}
pub async fn load_active_provider_account_by_merchant_id_postgres(
    pool: &Pool<Postgres>,
    provider_code: &str,
    merchant_id: &str,
) -> Result<Option<PaymentProviderAccountRecord>, CommerceServiceError> {
    let rows = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, provider_code, merchant_id, environment, secret_ref,
               webhook_secret_ref, certificate_ref, metadata
        FROM commerce_payment_provider_account
        WHERE LOWER(provider_code) = LOWER(CAST($1 AS TEXT))
          AND merchant_id = CAST($2 AS TEXT)
          AND status = 'active'
          AND deleted_at IS NULL
        ORDER BY updated_at DESC, id DESC
        LIMIT 2
        "#,
    )
    .bind(provider_code)
    .bind(merchant_id)
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to load payment provider account by merchant", error))?;
    match rows.as_slice() {
        [] => Ok(None),
        [row] => Ok(Some(
            hydrate_postgres(pool, map_provider_account_row_postgres(row)).await?,
        )),
        _ => Err(CommerceServiceError::conflict(
            "multiple active payment provider accounts match merchant identity",
        )),
    }
}
fn map_provider_account_row_postgres(row: &sqlx::postgres::PgRow) -> PaymentProviderAccountRecord {
    let metadata = metadata_from_jsonb(row.try_get("metadata"));
    PaymentProviderAccountRecord {
        id: string_cell(row, "id"),
        tenant_id: string_cell(row, "tenant_id"),
        organization_id: row.try_get("organization_id").ok().flatten(),
        provider_code: string_cell(row, "provider_code"),
        merchant_id: row.try_get("merchant_id").ok().flatten(),
        environment: string_cell(row, "environment"),
        secret_ref: string_cell(row, "secret_ref"),
        webhook_secret_ref: row.try_get("webhook_secret_ref").ok().flatten(),
        certificate_ref: row.try_get("certificate_ref").ok().flatten(),
        primary_secret: None,
        webhook_secret: None,
        certificate: None,
        metadata,
    }
}
fn uses_database_credentials(record: &PaymentProviderAccountRecord) -> bool {
    record.secret_ref.starts_with("database:")
        || record
            .webhook_secret_ref
            .as_deref()
            .is_some_and(|value| value.starts_with("database:"))
        || record
            .certificate_ref
            .as_deref()
            .is_some_and(|value| value.starts_with("database:"))
}
async fn hydrate_postgres(
    pool: &Pool<Postgres>,
    mut record: PaymentProviderAccountRecord,
) -> Result<PaymentProviderAccountRecord, CommerceServiceError> {
    if uses_database_credentials(&record) {
        let Some(organization_id) = record
            .organization_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return Err(CommerceServiceError::storage(
                "payment provider account is missing its resolved organization scope",
            ));
        };
        let credentials = load_provider_credentials_postgres(
            pool,
            &record.tenant_id,
            organization_id,
            &record.id,
        )
        .await?;
        record.primary_secret = credentials.primary_secret;
        record.webhook_secret = credentials.webhook_secret;
        record.certificate = credentials.certificate;
    }
    Ok(record)
}
