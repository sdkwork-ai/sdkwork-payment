//! Payment app identities and merchant bindings.
//!
//! A provider application identity (an official-account, mini-program or
//! application AppID) is distinct from a payment merchant. The relationship is
//! many-to-many: one app identity may use several merchant accounts, and one
//! merchant may serve several app identities. Products are attached to each
//! binding, so a binding is never implicitly valid for every payment scene.

use axum::extract::{Extension, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, patch};
use axum::{Json, Router};
use sdkwork_contract_service::CommerceServiceError;
use sdkwork_iam_context_service::IamAppContext;
use sdkwork_payment_providers::{declared_provider_capabilities, normalize_provider_code};
use sdkwork_utils_rust::OffsetListPageParams;
use sdkwork_web_core::WebRequestContext;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::api_response::{
    conflict, map_service_error, success_created_item, success_item, success_list,
    success_no_content, validation,
};
use crate::command_headers::validate_write_payload;
use crate::subject::{backend_runtime_subject_from_extension, AppRuntimeSubject};

#[derive(Clone)]
struct RelationshipState {
    pool: PgPool,
}

pub fn backend_payment_relationship_router_with_postgres_pool(pool: PgPool) -> Router {
    Router::new()
        .route(
            "/backend/v3/api/payments/payment_apps",
            get(list_payment_apps).post(create_payment_app),
        )
        .route(
            "/backend/v3/api/payments/payment_apps/{paymentAppId}",
            patch(update_payment_app),
        )
        .route(
            "/backend/v3/api/payments/payment_merchants",
            get(list_payment_merchants),
        )
        .route(
            "/backend/v3/api/payments/merchant_bindings",
            get(list_merchant_bindings).post(create_merchant_binding),
        )
        .route(
            "/backend/v3/api/payments/merchant_bindings/{bindingId}",
            patch(update_merchant_binding).delete(delete_merchant_binding),
        )
        .with_state(RelationshipState { pool })
}

fn require_subject(
    runtime_context: Option<Extension<IamAppContext>>,
    ctx: Option<&WebRequestContext>,
) -> Result<AppRuntimeSubject, Response> {
    backend_runtime_subject_from_extension(runtime_context)
        .map_err(|message| crate::api_response::unauthorized(ctx, message))
}

fn org(subject: &AppRuntimeSubject) -> String {
    subject
        .organization_id
        .clone()
        .unwrap_or_else(|| "0".to_owned())
}

fn now_string() -> String {
    sqlx::types::chrono::Utc::now().to_rfc3339()
}

fn store_error(context: &'static str, error: sqlx::Error) -> CommerceServiceError {
    if error
        .as_database_error()
        .and_then(|database| database.code())
        .is_some_and(|code| code == "23505")
    {
        return CommerceServiceError::conflict("the payment relationship already exists");
    }
    tracing::error!(%error, context, "payment relationship query failed");
    CommerceServiceError::storage(format!("{context} failed"))
}

fn trimmed<'a>(value: &'a str, field: &str, max: usize) -> Result<&'a str, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err(format!("{field} is required"));
    }
    if value.chars().count() > max {
        return Err(format!("{field} must be at most {max} characters"));
    }
    Ok(value)
}

#[derive(Debug, Default, Deserialize)]
struct PaymentAppListQuery {
    page: Option<i64>,
    page_size: Option<i64>,
    q: Option<String>,
    provider_code: Option<String>,
    source_kind: Option<String>,
    source_id: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreatePaymentAppRequest {
    provider_code: String,
    provider_app_id: String,
    app_kind: String,
    source_kind: String,
    source_id: String,
    display_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdatePaymentAppRequest {
    display_name: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PaymentMerchantListQuery {
    page: Option<i64>,
    page_size: Option<i64>,
    q: Option<String>,
    provider_code: Option<String>,
    environment: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct MerchantBindingListQuery {
    page: Option<i64>,
    page_size: Option<i64>,
    payment_app_id: Option<String>,
    merchant_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateMerchantBindingRequest {
    payment_app_id: String,
    merchant_id: String,
    product_codes: Vec<String>,
    #[serde(default)]
    confirmed: bool,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateMerchantBindingRequest {
    confirmed: Option<bool>,
    status: Option<String>,
    product_codes: Option<Vec<String>>,
}

fn payment_app_json(row: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": row.get::<String, _>("id"),
        "providerCode": row.get::<String, _>("provider_code"),
        "providerAppId": row.get::<String, _>("provider_app_id"),
        "appKind": row.get::<String, _>("app_kind"),
        "sourceKind": row.get::<String, _>("source_kind"),
        "sourceId": row.get::<String, _>("source_id"),
        "displayName": row.get::<Option<String>, _>("display_name"),
        "status": row.get::<String, _>("status"),
        "bindingCount": row.get::<i64, _>("binding_count"),
        "version": row.get::<String, _>("version"),
        "createdAt": row.get::<String, _>("created_at"),
        "updatedAt": row.get::<String, _>("updated_at"),
    })
}

async fn list_payment_apps(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Query(query): Query<PaymentAppListQuery>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    let page = OffsetListPageParams::parse(query.page, query.page_size);
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("%{value}%"));
    let result = sqlx::query(
        "SELECT a.id, a.provider_code, a.provider_app_id, a.app_kind, a.source_kind, \
                a.source_id, a.display_name, a.status, CAST(a.version AS TEXT) AS version, \
                CAST(a.created_at AS TEXT) AS created_at, CAST(a.updated_at AS TEXT) AS updated_at, \
                (SELECT COUNT(*) FROM commerce_payment_merchant_app_binding b \
                  WHERE b.tenant_id = a.tenant_id AND b.organization_id = a.organization_id \
                    AND b.app_identity_id = a.id AND b.deleted_at IS NULL) AS binding_count, \
                COUNT(*) OVER() AS total_count \
         FROM commerce_payment_app_identity a \
         WHERE a.tenant_id = $1 AND a.organization_id = $2 AND a.deleted_at IS NULL \
           AND ($3::text IS NULL OR a.provider_code = $3) \
           AND ($4::text IS NULL OR a.source_kind = $4) \
           AND ($5::text IS NULL OR a.source_id = $5) \
           AND ($6::text IS NULL OR a.status = $6) \
           AND ($7::text IS NULL OR a.provider_app_id ILIKE $7 OR COALESCE(a.display_name, '') ILIKE $7) \
         ORDER BY a.created_at DESC, a.id DESC LIMIT $8 OFFSET $9",
    )
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(query.provider_code.as_deref().map(str::to_ascii_lowercase))
    .bind(query.source_kind.as_deref())
    .bind(query.source_id.as_deref())
    .bind(query.status.as_deref())
    .bind(q)
    .bind(page.page_size)
    .bind(page.offset)
    .fetch_all(&state.pool)
    .await;
    match result {
        Ok(rows) => {
            let total = rows
                .first()
                .map(|row| row.get::<i64, _>("total_count"))
                .unwrap_or(0);
            let items = rows.iter().map(payment_app_json).collect::<Vec<_>>();
            success_list(ctx, items, total, page)
        }
        Err(error) => map_service_error(ctx, store_error("list payment apps", error)),
    }
}

async fn create_payment_app(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<CreatePaymentAppRequest>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    let write = match validate_write_payload(&headers, "payment-app-create", &body, |key| {
        format!("payment-app-{key}")
    }) {
        Ok(write) => write,
        Err(_) => return validation(ctx, "write-command headers are missing or invalid"),
    };
    let _ = write.idempotency_key;
    let provider_code = body.provider_code.trim().to_ascii_lowercase();
    let provider_app_id = match trimmed(&body.provider_app_id, "providerAppId", 128) {
        Ok(value) => value,
        Err(message) => return validation(ctx, message),
    };
    let source_id = match trimmed(&body.source_id, "sourceId", 128) {
        Ok(value) => value,
        Err(message) => return validation(ctx, message),
    };
    if !matches!(
        body.app_kind.as_str(),
        "official_account" | "mini_program" | "mobile_app" | "desktop_app" | "web_app"
    ) {
        return validation(ctx, "appKind is not supported");
    }
    if !matches!(body.source_kind.as_str(), "iam_resource_account" | "deploy_application") {
        return validation(ctx, "sourceKind is not supported");
    }
    let display_name = body
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let id = sdkwork_utils_rust::uuid();
    let now = now_string();
    let inserted = sqlx::query(
        "INSERT INTO commerce_payment_app_identity \
           (id, tenant_id, organization_id, provider_code, provider_app_id, app_kind, \
            source_kind, source_id, display_name, status, created_at, updated_at) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'active', $10::timestamptz, $10::timestamptz)",
    )
    .bind(&id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(&provider_code)
    .bind(provider_app_id)
    .bind(&body.app_kind)
    .bind(&body.source_kind)
    .bind(source_id)
    .bind(display_name)
    .bind(&now)
    .execute(&state.pool)
    .await;
    if inserted.is_err() {
        let mapped = store_error("create payment app", inserted.err().unwrap());
        if mapped.code() == "conflict" {
            return conflict(ctx, "this provider app identity already exists");
        }
        return map_service_error(ctx, mapped);
    }
    match load_payment_app(&state.pool, &subject, &id).await {
        Ok(Some(item)) => success_created_item(ctx, item),
        Ok(None) => conflict(ctx, "payment app was created but could not be read back"),
        Err(error) => map_service_error(ctx, error),
    }
}

async fn load_payment_app(
    pool: &PgPool,
    subject: &AppRuntimeSubject,
    id: &str,
) -> Result<Option<Value>, CommerceServiceError> {
    let row = sqlx::query(
        "SELECT a.id, a.provider_code, a.provider_app_id, a.app_kind, a.source_kind, \
                a.source_id, a.display_name, a.status, CAST(a.version AS TEXT) AS version, \
                CAST(a.created_at AS TEXT) AS created_at, CAST(a.updated_at AS TEXT) AS updated_at, \
                (SELECT COUNT(*) FROM commerce_payment_merchant_app_binding b \
                  WHERE b.tenant_id = a.tenant_id AND b.organization_id = a.organization_id \
                    AND b.app_identity_id = a.id AND b.deleted_at IS NULL) AS binding_count \
         FROM commerce_payment_app_identity a \
         WHERE a.id = $1 AND a.tenant_id = $2 AND a.organization_id = $3 AND a.deleted_at IS NULL",
    )
    .bind(id)
    .bind(&subject.tenant_id)
    .bind(org(subject))
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("load payment app", error))?;
    Ok(row.as_ref().map(payment_app_json))
}

async fn update_payment_app(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<UpdatePaymentAppRequest>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    if validate_write_payload(&headers, "payment-app-update", &body, |key| {
        format!("payment-app-update-{key}")
    })
    .is_err()
    {
        return validation(ctx, "write-command headers are missing or invalid");
    }
    if body
        .status
        .as_deref()
        .is_some_and(|status| !matches!(status, "active" | "inactive"))
    {
        return validation(ctx, "status must be active or inactive");
    }
    let now = now_string();
    let updated = sqlx::query(
        "UPDATE commerce_payment_app_identity \
         SET display_name = COALESCE($4, display_name), \
             status = COALESCE($5, status), version = version + 1, updated_at = $6::timestamptz \
         WHERE id = $1 AND tenant_id = $2 AND organization_id = $3 AND deleted_at IS NULL",
    )
    .bind(&id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(body.display_name.as_deref().map(str::trim).filter(|value| !value.is_empty()))
    .bind(body.status.as_deref())
    .bind(&now)
    .execute(&state.pool)
    .await;
    match updated {
        Ok(result) if result.rows_affected() == 0 => {
            crate::api_response::not_found(ctx, "payment app was not found")
        }
        Ok(_) => match load_payment_app(&state.pool, &subject, &id).await {
            Ok(Some(item)) => success_item(ctx, item),
            Ok(None) => crate::api_response::not_found(ctx, "payment app was not found"),
            Err(error) => map_service_error(ctx, error),
        },
        Err(error) => map_service_error(ctx, store_error("update payment app", error)),
    }
}

fn merchant_json(row: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": row.get::<String, _>("id"),
        "providerCode": row.get::<String, _>("provider_code"),
        "providerAccountId": row.get::<String, _>("provider_account_id"),
        "merchantNo": row.get::<String, _>("merchant_no"),
        "accountMode": row.get::<String, _>("account_mode"),
        "displayName": row.get::<Option<String>, _>("display_name"),
        "environment": row.get::<String, _>("environment"),
        "settlementCurrency": row.get::<String, _>("settlement_currency"),
        "status": row.get::<String, _>("status"),
        "accountNo": row.get::<Option<String>, _>("account_no"),
        "accountName": row.get::<Option<String>, _>("account_name"),
        "version": row.get::<String, _>("version"),
        "createdAt": row.get::<String, _>("created_at"),
        "updatedAt": row.get::<String, _>("updated_at"),
    })
}

async fn list_payment_merchants(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Query(query): Query<PaymentMerchantListQuery>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    let page = OffsetListPageParams::parse(query.page, query.page_size);
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| format!("%{value}%"));
    let result = sqlx::query(
        "SELECT m.id, m.provider_code, m.provider_account_id, m.merchant_no, m.account_mode, \
                m.display_name, m.environment, m.settlement_currency, m.status, \
                CAST(m.version AS TEXT) AS version, CAST(m.created_at AS TEXT) AS created_at, \
                CAST(m.updated_at AS TEXT) AS updated_at, pa.account_no, pa.account_name, \
                COUNT(*) OVER() AS total_count \
         FROM commerce_payment_merchant m \
         JOIN commerce_payment_provider_account pa \
           ON pa.id = m.provider_account_id AND pa.tenant_id = m.tenant_id AND pa.deleted_at IS NULL \
         WHERE m.tenant_id = $1 AND m.organization_id = $2 AND m.deleted_at IS NULL \
           AND ($3::text IS NULL OR m.provider_code = $3) \
           AND ($4::text IS NULL OR m.environment = $4) \
           AND ($5::text IS NULL OR m.status = $5) \
           AND ($6::text IS NULL OR m.merchant_no ILIKE $6 OR COALESCE(m.display_name, '') ILIKE $6) \
         ORDER BY m.created_at DESC, m.id DESC LIMIT $7 OFFSET $8",
    )
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(query.provider_code.as_deref().map(str::to_ascii_lowercase))
    .bind(query.environment.as_deref())
    .bind(query.status.as_deref())
    .bind(q)
    .bind(page.page_size)
    .bind(page.offset)
    .fetch_all(&state.pool)
    .await;
    match result {
        Ok(rows) => {
            let total = rows
                .first()
                .map(|row| row.get::<i64, _>("total_count"))
                .unwrap_or(0);
            let items = rows.iter().map(merchant_json).collect::<Vec<_>>();
            success_list(ctx, items, total, page)
        }
        Err(error) => map_service_error(ctx, store_error("list payment merchants", error)),
    }
}

fn product_codes(mut input: Vec<String>) -> Result<Vec<String>, String> {
    let mut output = Vec::new();
    for value in input.drain(..) {
        let value = trimmed(&value, "productCode", 64)?.to_ascii_lowercase();
        if !output.contains(&value) {
            output.push(value);
        }
    }
    if output.is_empty() {
        return Err("at least one payment product is required".to_owned());
    }
    Ok(output)
}

fn validate_products_for_provider(provider_code: &str, products: &[String]) -> Result<(), String> {
    let capabilities = declared_provider_capabilities(&normalize_provider_code(provider_code))
        .ok_or_else(|| format!("payment provider {provider_code} is not supported"))?;
    let unsupported = products
        .iter()
        .filter(|product| !capabilities.supports_product(product))
        .cloned()
        .collect::<Vec<_>>();
    if unsupported.is_empty() {
        return Ok(());
    }
    Err(format!(
        "payment products {} are not supported by provider {provider_code}",
        unsupported.join(", ")
    ))
}

fn binding_json(row: &sqlx::postgres::PgRow) -> Value {
    json!({
        "id": row.get::<String, _>("id"),
        "paymentAppId": row.get::<String, _>("app_identity_id"),
        "merchantId": row.get::<String, _>("merchant_id"),
        "status": row.get::<String, _>("status"),
        "confirmationStatus": row.get::<String, _>("confirmation_status"),
        "confirmedAt": row.get::<Option<String>, _>("confirmed_at"),
        "confirmedBy": row.get::<Option<String>, _>("confirmed_by"),
        "products": row.get::<Value, _>("products"),
        "version": row.get::<String, _>("version"),
        "createdAt": row.get::<String, _>("created_at"),
        "updatedAt": row.get::<String, _>("updated_at"),
        "providerCode": row.get::<String, _>("provider_code"),
        "merchantNo": row.get::<String, _>("merchant_no"),
        "merchantName": row.get::<Option<String>, _>("merchant_display_name"),
        "environment": row.get::<String, _>("environment"),
        "merchantStatus": row.get::<String, _>("merchant_status"),
        "providerAccountId": row.get::<String, _>("provider_account_id"),
    })
}

async fn list_merchant_bindings(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Query(query): Query<MerchantBindingListQuery>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    let page = OffsetListPageParams::parse(query.page, query.page_size);
    let result = sqlx::query(
        "SELECT b.id, b.app_identity_id, b.merchant_id, b.status, b.confirmation_status, \
                CAST(b.confirmed_at AS TEXT) AS confirmed_at, b.confirmed_by, \
                CAST(b.version AS TEXT) AS version, CAST(b.created_at AS TEXT) AS created_at, \
                CAST(b.updated_at AS TEXT) AS updated_at, m.provider_code, m.merchant_no, \
                COALESCE(m.display_name, pa.account_name) AS merchant_display_name, m.environment, \
                m.status AS merchant_status, m.provider_account_id, COUNT(*) OVER() AS total_count, \
                COALESCE((SELECT jsonb_agg(jsonb_build_object('productCode', bp.product_code, \
                    'priority', bp.priority, 'status', bp.status) ORDER BY bp.priority, bp.product_code) \
                  FROM commerce_payment_binding_product bp WHERE bp.binding_id = b.id), '[]'::jsonb) AS products \
         FROM commerce_payment_merchant_app_binding b \
         JOIN commerce_payment_merchant m ON m.id = b.merchant_id AND m.tenant_id = b.tenant_id \
         JOIN commerce_payment_provider_account pa ON pa.id = m.provider_account_id AND pa.tenant_id = m.tenant_id \
         WHERE b.tenant_id = $1 AND b.organization_id = $2 AND b.deleted_at IS NULL \
           AND ($3::text IS NULL OR b.app_identity_id = $3) \
           AND ($4::text IS NULL OR b.merchant_id = $4) \
         ORDER BY b.created_at DESC, b.id DESC LIMIT $5 OFFSET $6",
    )
        .bind(&subject.tenant_id)
        .bind(org(&subject))
        .bind(query.payment_app_id.as_deref())
        .bind(query.merchant_id.as_deref())
        .bind(page.page_size)
        .bind(page.offset)
        .fetch_all(&state.pool)
        .await;
    match result {
        Ok(rows) => {
            let total = rows
                .first()
                .map(|row| row.get::<i64, _>("total_count"))
                .unwrap_or(0);
            let items = rows.iter().map(binding_json).collect::<Vec<_>>();
            success_list(ctx, items, total, page)
        }
        Err(error) => map_service_error(ctx, store_error("list merchant bindings", error)),
    }
}

async fn load_merchant_binding(
    pool: &PgPool,
    subject: &AppRuntimeSubject,
    id: &str,
) -> Result<Option<Value>, CommerceServiceError> {
    let row = sqlx::query(
        "SELECT b.id, b.app_identity_id, b.merchant_id, b.status, b.confirmation_status, \
                CAST(b.confirmed_at AS TEXT) AS confirmed_at, b.confirmed_by, \
                CAST(b.version AS TEXT) AS version, CAST(b.created_at AS TEXT) AS created_at, \
                CAST(b.updated_at AS TEXT) AS updated_at, m.provider_code, m.merchant_no, \
                COALESCE(m.display_name, pa.account_name) AS merchant_display_name, m.environment, \
                m.status AS merchant_status, m.provider_account_id, \
                COALESCE((SELECT jsonb_agg(jsonb_build_object('productCode', bp.product_code, \
                    'priority', bp.priority, 'status', bp.status) ORDER BY bp.priority, bp.product_code) \
                  FROM commerce_payment_binding_product bp WHERE bp.binding_id = b.id), '[]'::jsonb) AS products \
         FROM commerce_payment_merchant_app_binding b \
         JOIN commerce_payment_merchant m ON m.id = b.merchant_id AND m.tenant_id = b.tenant_id \
         JOIN commerce_payment_provider_account pa ON pa.id = m.provider_account_id AND pa.tenant_id = m.tenant_id \
         WHERE b.id = $1 AND b.tenant_id = $2 AND b.organization_id = $3 AND b.deleted_at IS NULL",
    )
        .bind(id)
        .bind(&subject.tenant_id)
        .bind(org(subject))
        .fetch_optional(pool)
        .await
        .map_err(|error| store_error("load merchant binding", error))?;
    Ok(row.as_ref().map(binding_json))
}

async fn create_merchant_binding(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<CreateMerchantBindingRequest>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    if validate_write_payload(&headers, "merchant-binding-create", &body, |key| {
        format!("merchant-binding-{key}")
    })
    .is_err()
    {
        return validation(ctx, "write-command headers are missing or invalid");
    }
    let products = match product_codes(body.product_codes.clone()) {
        Ok(products) => products,
        Err(message) => return validation(ctx, message),
    };
    if body.confirmed {
        // The caller has explicitly confirmed the provider-side authorization.
    }
    let id = sdkwork_utils_rust::uuid();
    let now = now_string();
    let status = if body.confirmed { "active" } else { "inactive" };
    let confirmation_status = if body.confirmed { "confirmed" } else { "pending" };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(error) => return map_service_error(ctx, store_error("begin merchant binding", error)),
    };
    let target = sqlx::query(
        "SELECT a.status AS app_status, a.provider_code AS app_provider_code, \
                m.status AS merchant_status, m.provider_code AS merchant_provider_code \
         FROM commerce_payment_app_identity a \
         JOIN commerce_payment_merchant m ON m.id = $2 \
            AND m.tenant_id = a.tenant_id AND m.organization_id = a.organization_id \
            AND m.deleted_at IS NULL \
         WHERE a.id = $1 AND a.tenant_id = $3 AND a.organization_id = $4 AND a.deleted_at IS NULL",
    )
    .bind(&body.payment_app_id)
    .bind(&body.merchant_id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .fetch_optional(&mut *tx)
    .await;
    let target = match target {
        Ok(Some(row)) => row,
        Ok(None) => {
            return validation(
                ctx,
                "payment app identity and merchant must exist in the same tenant and organization",
            )
        }
        Err(error) => return map_service_error(ctx, store_error("validate merchant binding target", error)),
    };
    if target.get::<String, _>("app_status") != "active" {
        return validation(ctx, "payment app identity is not active");
    }
    if target.get::<String, _>("merchant_status") != "active" {
        return validation(ctx, "payment merchant is not active");
    }
    let app_provider = target.get::<String, _>("app_provider_code");
    let merchant_provider = target.get::<String, _>("merchant_provider_code");
    if normalize_provider_code(&app_provider) != normalize_provider_code(&merchant_provider) {
        return validation(
            ctx,
            "payment app identity and merchant must use the same payment provider",
        );
    }
    if let Err(message) = validate_products_for_provider(&merchant_provider, &products) {
        return validation(ctx, &message);
    }
    let inserted = sqlx::query(
        "INSERT INTO commerce_payment_merchant_app_binding \
           (id, tenant_id, organization_id, app_identity_id, merchant_id, status, \
            confirmation_status, confirmed_at, confirmed_by, created_at, updated_at) \
         SELECT $1, $2, $3, a.id, m.id, $4, $5, CASE WHEN $5 = 'confirmed' THEN $6::timestamptz END, \
                CASE WHEN $5 = 'confirmed' THEN $7 END, $6::timestamptz, $6::timestamptz \
         FROM commerce_payment_app_identity a \
         JOIN commerce_payment_merchant m ON m.id = $8 AND m.tenant_id = a.tenant_id \
            AND m.organization_id = a.organization_id AND m.deleted_at IS NULL \
            AND m.provider_code = a.provider_code AND m.status = 'active' \
         WHERE a.id = $9 AND a.tenant_id = $2 AND a.organization_id = $3 AND a.deleted_at IS NULL \
           AND a.status = 'active'",
    )
    .bind(&id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(status)
    .bind(confirmation_status)
    .bind(&now)
    .bind(&subject.user_id)
    .bind(&body.merchant_id)
    .bind(&body.payment_app_id)
    .execute(&mut *tx)
    .await;
    match inserted {
        Ok(result) if result.rows_affected() == 0 => {
            return validation(ctx, "payment app identity and merchant are no longer eligible");
        }
        Ok(_) => {}
        Err(error) => {
            let mapped = store_error("create merchant binding", error);
            if mapped.code() == "conflict" {
                return conflict(ctx, "this app identity is already bound to the merchant");
            }
            return map_service_error(ctx, mapped);
        }
    }
    if let Err(error) = replace_binding_products(&mut tx, &id, &products).await {
        return map_service_error(ctx, error);
    }
    if let Err(error) = tx.commit().await {
        return map_service_error(ctx, store_error("commit merchant binding", error));
    }
    match load_merchant_binding(&state.pool, &subject, &id).await {
        Ok(Some(item)) => success_created_item(ctx, item),
        Ok(None) => conflict(ctx, "merchant binding was created but could not be read back"),
        Err(error) => map_service_error(ctx, error),
    }
}

async fn replace_binding_products(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    binding_id: &str,
    products: &[String],
) -> Result<(), CommerceServiceError> {
    sqlx::query("DELETE FROM commerce_payment_binding_product WHERE binding_id = $1")
        .bind(binding_id)
        .execute(&mut **tx)
        .await
        .map_err(|error| store_error("replace binding products", error))?;
    for product in products {
        sqlx::query(
            "INSERT INTO commerce_payment_binding_product (binding_id, product_code) VALUES ($1, $2)",
        )
        .bind(binding_id)
        .bind(product)
        .execute(&mut **tx)
        .await
        .map_err(|error| store_error("insert binding product", error))?;
    }
    Ok(())
}

async fn update_merchant_binding(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(binding_id): Path<String>,
    Json(body): Json<UpdateMerchantBindingRequest>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    if
        validate_write_payload(&headers, "merchant-binding-update", &body, |key| {
            format!("merchant-binding-update-{key}")
        })
        .is_err()
    {
        return validation(ctx, "write-command headers are missing or invalid");
    }
    let products = match body.product_codes.as_ref() {
        Some(values) => match product_codes(values.clone()) {
            Ok(products) => Some(products),
            Err(message) => return validation(ctx, message),
        },
        None => None,
    };
    if body
        .status
        .as_deref()
        .is_some_and(|status| !matches!(status, "active" | "inactive"))
    {
        return validation(ctx, "status must be active or inactive");
    }
    let current = match sqlx::query(
        "SELECT b.status, b.confirmation_status, m.provider_code, \
                m.status AS merchant_status, a.status AS app_status \
         FROM commerce_payment_merchant_app_binding b \
         JOIN commerce_payment_merchant m ON m.id = b.merchant_id \
            AND m.tenant_id = b.tenant_id AND m.organization_id = b.organization_id \
            AND m.deleted_at IS NULL \
         JOIN commerce_payment_app_identity a ON a.id = b.app_identity_id \
            AND a.tenant_id = b.tenant_id AND a.organization_id = b.organization_id \
            AND a.deleted_at IS NULL \
         WHERE b.id = $1 AND b.tenant_id = $2 AND b.organization_id = $3 AND b.deleted_at IS NULL",
    )
    .bind(&binding_id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .fetch_optional(&state.pool)
    .await
    {
        Ok(Some(row)) => row,
        Ok(None) => return crate::api_response::not_found(ctx, "merchant binding was not found"),
        Err(error) => return map_service_error(ctx, store_error("load binding state", error)),
    };
    let was_confirmed = current.get::<String, _>("confirmation_status") == "confirmed";
    let confirmed = body.confirmed.unwrap_or(was_confirmed);
    let confirmation_status = if confirmed { "confirmed" } else { "pending" };
    let current_status = current.get::<String, _>("status");
    let requested_status = body.status.as_deref().unwrap_or(&current_status);
    if requested_status == "active" && !confirmed {
        return validation(ctx, "a binding must be confirmed before it can be active");
    }
    if requested_status == "active"
        && (current.get::<String, _>("app_status") != "active"
            || current.get::<String, _>("merchant_status") != "active")
    {
        return validation(
            ctx,
            "a binding can only be active while its payment app and merchant are active",
        );
    }
    if let Some(products) = products.as_ref() {
        if let Err(message) =
            validate_products_for_provider(&current.get::<String, _>("provider_code"), products)
        {
            return validation(ctx, &message);
        }
    }
    let now = now_string();
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(error) => return map_service_error(ctx, store_error("begin binding update", error)),
    };
    let updated = sqlx::query(
        "UPDATE commerce_payment_merchant_app_binding \
         SET status = $4, confirmation_status = $5, \
             confirmed_at = CASE WHEN $5 = 'confirmed' THEN COALESCE(confirmed_at, $6::timestamptz) END, \
             confirmed_by = CASE WHEN $5 = 'confirmed' THEN COALESCE(confirmed_by, $7) ELSE NULL END, \
             version = version + 1, updated_at = $6::timestamptz \
         WHERE id = $1 AND tenant_id = $2 AND organization_id = $3 AND deleted_at IS NULL",
    )
    .bind(&binding_id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(requested_status)
    .bind(confirmation_status)
    .bind(&now)
    .bind(&subject.user_id)
    .execute(&mut *tx)
    .await;
    if let Err(error) = updated {
        return map_service_error(ctx, store_error("update merchant binding", error));
    }
    if let Some(products) = products.as_ref() {
        if let Err(error) = replace_binding_products(&mut tx, &binding_id, products).await {
            return map_service_error(ctx, error);
        }
    }
    if let Err(error) = tx.commit().await {
        return map_service_error(ctx, store_error("commit binding update", error));
    }
    match load_merchant_binding(&state.pool, &subject, &binding_id).await {
        Ok(Some(item)) => success_item(ctx, item),
        Ok(None) => crate::api_response::not_found(ctx, "merchant binding was not found"),
        Err(error) => map_service_error(ctx, error),
    }
}

async fn delete_merchant_binding(
    State(state): State<RelationshipState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(binding_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match require_subject(runtime_context, ctx) {
        Ok(subject) => subject,
        Err(response) => return response,
    };
    let current = match sqlx::query(
        "SELECT confirmation_status FROM commerce_payment_merchant_app_binding \
         WHERE id = $1 AND tenant_id = $2 AND organization_id = $3 AND deleted_at IS NULL",
    )
    .bind(&binding_id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .fetch_optional(&state.pool)
    .await
    {
        Ok(Some(row)) => row,
        Ok(None) => return crate::api_response::not_found(ctx, "merchant binding was not found"),
        Err(error) => return map_service_error(ctx, store_error("load binding for delete", error)),
    };
    if current.get::<String, _>("confirmation_status") == "confirmed" {
        return conflict(
            ctx,
            "the provider-side binding is externally confirmed; disable it locally instead of deleting it",
        );
    }
    let now = now_string();
    let result = sqlx::query(
        "UPDATE commerce_payment_merchant_app_binding \
         SET status = 'inactive', deleted_at = $4::timestamptz, version = version + 1, updated_at = $4::timestamptz \
         WHERE id = $1 AND tenant_id = $2 AND organization_id = $3 AND deleted_at IS NULL",
    )
    .bind(&binding_id)
    .bind(&subject.tenant_id)
    .bind(org(&subject))
    .bind(&now)
    .execute(&state.pool)
    .await;
    match result {
        Ok(_) => success_no_content(ctx),
        Err(error) => map_service_error(ctx, store_error("delete merchant binding", error)),
    }
}

#[cfg(test)]
mod tests {
    use super::validate_products_for_provider;

    #[test]
    fn accepts_products_declared_by_the_provider_adapter() {
        assert!(validate_products_for_provider("wechat_pay", &["wechat_jsapi".to_owned()]).is_ok());
        assert!(validate_products_for_provider("alipay", &["alipay_wap".to_owned()]).is_ok());
    }

    #[test]
    fn rejects_products_from_another_provider_and_unknown_providers() {
        let error = validate_products_for_provider("wechat_pay", &["alipay_wap".to_owned()])
            .expect_err("a WeChat merchant cannot serve an Alipay product");
        assert!(error.contains("alipay_wap"));
        assert!(validate_products_for_provider("unknown_provider", &["anything".to_owned()]).is_err());
    }
}
