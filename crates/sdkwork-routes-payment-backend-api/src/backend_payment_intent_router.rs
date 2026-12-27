use crate::api_response::{
    map_service_error, not_found, success_item, success_list, unauthorized, validation,
};
use crate::list_query_bounds::{normalize_filter_value, parse_created_at_bounds};
use crate::subject::backend_runtime_subject_from_extension;
use axum::extract::{Extension, Path, Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use sdkwork_contract_service::CommerceServiceError;
use sdkwork_iam_context_service::IamAppContext;
use sdkwork_utils_rust::OffsetListPageParams;
use sdkwork_web_core::WebRequestContext;
use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgRow, PgPool, Row};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
pub type CommerceBackendPaymentIntentFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, CommerceServiceError>> + Send + 'a>>;
pub trait CommerceBackendPaymentIntentStore: Send + Sync {
    fn list_payment_intents<'a>(
        &'a self,
        query: BackendPaymentIntentListQuery,
    ) -> CommerceBackendPaymentIntentFuture<'a, BackendPaymentIntentListPage>;
    /// Aggregates the same filter set as the list, without paging: the admin
    /// console needs a result-set total per currency and per status, and a
    /// page-local sum would understate every figure as soon as a filter is set.
    fn summarize_payment_intents<'a>(
        &'a self,
        query: BackendPaymentIntentListQuery,
    ) -> CommerceBackendPaymentIntentFuture<'a, BackendPaymentIntentSummary>;
    fn retrieve_payment_intent<'a>(
        &'a self,
        payment_intent_id: String,
        tenant_scope: TenantScope,
    ) -> CommerceBackendPaymentIntentFuture<'a, Option<BackendPaymentIntentView>>;
    /// Lifecycle timeline for one payment intent, oldest first. `None` means
    /// the intent does not exist in the caller's tenant scope.
    fn list_payment_intent_events<'a>(
        &'a self,
        payment_intent_id: String,
        tenant_scope: TenantScope,
        limit: i64,
        offset: i64,
    ) -> CommerceBackendPaymentIntentFuture<'a, Option<BackendPaymentEventListPage>>;
}

/// One currency bucket of the filtered result set. `amount` is an integer
/// minor-unit string, matching every other payment money field on the wire.
#[derive(Debug, Clone)]
pub struct BackendSummaryAmount {
    pub currency_code: String,
    pub amount: String,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct BackendSummaryCount {
    pub key: String,
    pub count: i64,
}

/// Aggregated view of the filtered payment records.
#[derive(Debug, Clone, Default)]
pub struct BackendPaymentIntentSummary {
    pub total_count: i64,
    pub total_amounts: Vec<BackendSummaryAmount>,
    pub status_counts: Vec<BackendSummaryCount>,
}

/// Phase 1.3：标准分页结果，store 一次性返回当前页 items + 满足条件的总记录数。
///
/// `total_items` 来自 SQL `COUNT(*) OVER()` 窗口函数（单次往返），
/// handler 据此填充 `data.pageInfo`，禁止在进程内对全量数据做 skip/take。
#[derive(Debug, Clone)]
pub struct BackendPaymentIntentListPage {
    pub items: Vec<BackendPaymentIntentView>,
    pub total_items: i64,
}

#[derive(Debug, Clone)]
pub struct BackendPaymentEventView {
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
    pub payload: serde_json::Value,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct BackendPaymentEventListPage {
    pub items: Vec<BackendPaymentEventView>,
    pub total_items: i64,
}
/// C12 修复：Backend 查询必须携带租户范围，避免跨租户数据泄露。
#[derive(Debug, Clone)]
pub struct TenantScope {
    pub tenant_id: String,
    pub organization_id: Option<String>,
}
#[derive(Clone)]
struct BackendPaymentIntentState {
    store: Arc<dyn CommerceBackendPaymentIntentStore>,
}
/// C12 修复：Backend 内部查询结构，tenant_scope 由 IAM context 注入，
/// 不允许从 URL 反序列化，杜绝跨租户越权读取。
///
/// Phase 1.3 合规：分页参数由 handler 通过 `OffsetListPageParams::parse`
/// 解析为 `offset`/`limit` 后传入 store，store 直接下推到 SQL `OFFSET`/`LIMIT`，
/// 不允许 fetch_all + 进程内 skip/take（PAGINATION_SPEC §2）。
#[derive(Debug, Clone)]
pub struct BackendPaymentIntentListQuery {
    pub tenant_scope: TenantScope,
    pub status: Option<String>,
    pub owner_user_id: Option<String>,
    pub order_id: Option<String>,
    /// Free-text search across the intent number, order id, and owner id.
    pub q: Option<String>,
    pub provider_code: Option<String>,
    pub currency_code: Option<String>,
    /// Inclusive lower bound on `created_at`, canonical RFC 3339 UTC.
    pub created_after: Option<String>,
    /// Exclusive upper bound on `created_at`, canonical RFC 3339 UTC.
    pub created_before: Option<String>,
    pub offset: i64,
    pub limit: i64,
}
/// C12 修复：URL 查询参数仅暴露过滤/分页字段，tenant_scope 强制从 IAM context 解析。
///
/// 线缆名是 snake_case（`owner_user_id`、`created_after`……），与 OpenAPI 契约和
/// 生成的 SDK 一致；`serde` 默认按字段名反序列化会把这些过滤器静默丢弃。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
struct BackendPaymentIntentListQueryParams {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    owner_user_id: Option<String>,
    #[serde(default)]
    order_id: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default)]
    currency_code: Option<String>,
    #[serde(default)]
    created_after: Option<String>,
    #[serde(default)]
    created_before: Option<String>,
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
}
#[derive(Clone, Debug)]
pub struct BackendPaymentIntentView {
    pub payment_intent_id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub owner_user_id: String,
    pub order_id: String,
    pub payment_intent_no: String,
    pub payment_method: String,
    pub provider_code: String,
    pub amount: String,
    pub currency_code: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendPaymentIntentResponse {
    id: String,
    tenant_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    organization_id: Option<String>,
    owner_user_id: String,
    order_id: String,
    payment_intent_no: String,
    payment_method: String,
    provider_code: String,
    amount: String,
    currency_code: String,
    status: String,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendPaymentEventResponse {
    id: String,
    payment_intent_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    payment_attempt_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refund_id: Option<String>,
    event_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_status: Option<String>,
    to_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_transaction_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    out_trade_no: Option<String>,
    amount: String,
    currency_code: String,
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor_id: Option<String>,
    payload: serde_json::Value,
    created_at: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendPaymentIntentSummaryResponse {
    total_count: String,
    total_amounts: Vec<BackendSummaryAmountResponse>,
    status_counts: Vec<BackendSummaryStatusResponse>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendSummaryAmountResponse {
    currency_code: String,
    amount: String,
    count: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendSummaryStatusResponse {
    status: String,
    count: String,
}
#[derive(Clone)]
struct PostgresBackendPaymentIntentStore {
    pool: PgPool,
}
impl PostgresBackendPaymentIntentStore {
    fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}
impl CommerceBackendPaymentIntentStore for PostgresBackendPaymentIntentStore {
    fn list_payment_intents<'a>(
        &'a self,
        query: BackendPaymentIntentListQuery,
    ) -> CommerceBackendPaymentIntentFuture<'a, BackendPaymentIntentListPage> {
        Box::pin(async move {
            // C12 修复：强制 tenant_id 谓词。
            // Phase 1.3：LIMIT/OFFSET 下推到 SQL，COUNT(*) OVER() 一次往返给出总记录数。
            // 支付记录查询：状态、归属用户、订单、服务商、币种、创建时间窗与关键词搜索
            // 全部下推到 SQL，禁止 fetch_all + 进程内过滤（PAGINATION_SPEC §2）。
            let q = query
                .q
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| format!("%{}%", value.to_ascii_lowercase()));
            let organization_id = query
                .tenant_scope
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let rows = sqlx::query(
                r#"
                SELECT id, tenant_id, organization_id, owner_user_id, order_id, payment_intent_no,
                       payment_method, provider_code, CAST(amount AS BIGINT)::TEXT AS amount,
                       currency_code, status, created_at, updated_at,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_intent
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($2 AS TEXT)
                  AND ($3::text IS NULL OR LOWER(COALESCE(status, '')) = LOWER($3::text))
                  AND ($4::text IS NULL OR owner_user_id = CAST($4 AS TEXT))
                  AND ($5::text IS NULL OR order_id = CAST($5 AS TEXT))
                  AND ($6::text IS NULL OR (
                        LOWER(payment_intent_no) LIKE $6
                        OR LOWER(order_id) LIKE $6
                        OR LOWER(owner_user_id) LIKE $6
                  ))
                  AND ($7::text IS NULL OR LOWER(provider_code) = LOWER($7::text))
                  AND ($8::text IS NULL OR UPPER(currency_code) = UPPER($8::text))
                  AND ($9::text IS NULL OR created_at >= CAST($9 AS TIMESTAMPTZ))
                  AND ($10::text IS NULL OR created_at < CAST($10 AS TIMESTAMPTZ))
                  AND deleted_at IS NULL
                ORDER BY created_at DESC, id DESC
                LIMIT $11 OFFSET $12
                "#,
            )
            .bind(&query.tenant_scope.tenant_id)
            .bind(organization_id)
            .bind(query.status.as_deref())
            .bind(query.owner_user_id.as_deref())
            .bind(query.order_id.as_deref())
            .bind(q.as_deref())
            .bind(query.provider_code.as_deref())
            .bind(query.currency_code.as_deref())
            .bind(query.created_after.as_deref())
            .bind(query.created_before.as_deref())
            .bind(query.limit)
            .bind(query.offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to list payment intents: {error}"))
            })?;
            let total_items = rows
                .first()
                .and_then(|row| row.try_get::<i64, _>("total_count").ok())
                .unwrap_or(0);
            let items = rows.iter().map(map_payment_intent_row_pg).collect();
            Ok(BackendPaymentIntentListPage { items, total_items })
        })
    }
    fn summarize_payment_intents<'a>(
        &'a self,
        query: BackendPaymentIntentListQuery,
    ) -> CommerceBackendPaymentIntentFuture<'a, BackendPaymentIntentSummary> {
        Box::pin(async move {
            let q = query
                .q
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(|value| format!("%{}%", value.to_ascii_lowercase()));
            // Aggregation shares the list's predicate set so the summary always
            // describes exactly the rows the operator is looking at.
            let organization_id = query
                .tenant_scope
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let rows = sqlx::query(
                r#"
                SELECT UPPER(currency_code) AS currency_code,
                       LOWER(COALESCE(status, '')) AS status,
                       COUNT(*)::BIGINT AS bucket_count,
                       COALESCE(SUM(CAST(amount AS BIGINT)), 0)::TEXT AS bucket_amount
                FROM commerce_payment_intent
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($2 AS TEXT)
                  AND ($3::text IS NULL OR LOWER(COALESCE(status, '')) = LOWER($3::text))
                  AND ($4::text IS NULL OR owner_user_id = CAST($4 AS TEXT))
                  AND ($5::text IS NULL OR order_id = CAST($5 AS TEXT))
                  AND ($6::text IS NULL OR (
                        LOWER(payment_intent_no) LIKE $6
                        OR LOWER(order_id) LIKE $6
                        OR LOWER(owner_user_id) LIKE $6
                  ))
                  AND ($7::text IS NULL OR LOWER(provider_code) = LOWER($7::text))
                  AND ($8::text IS NULL OR UPPER(currency_code) = UPPER($8::text))
                  AND ($9::text IS NULL OR created_at >= CAST($9 AS TIMESTAMPTZ))
                  AND ($10::text IS NULL OR created_at < CAST($10 AS TIMESTAMPTZ))
                  AND deleted_at IS NULL
                GROUP BY UPPER(currency_code), LOWER(COALESCE(status, ''))
                "#,
            )
            .bind(&query.tenant_scope.tenant_id)
            .bind(organization_id)
            .bind(query.status.as_deref())
            .bind(query.owner_user_id.as_deref())
            .bind(query.order_id.as_deref())
            .bind(q.as_deref())
            .bind(query.provider_code.as_deref())
            .bind(query.currency_code.as_deref())
            .bind(query.created_after.as_deref())
            .bind(query.created_before.as_deref())
            .fetch_all(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to summarize payment intents: {error}"
                ))
            })?;
            Ok(aggregate_payment_intent_summary(&rows))
        })
    }
    fn retrieve_payment_intent<'a>(
        &'a self,
        payment_intent_id: String,
        tenant_scope: TenantScope,
    ) -> CommerceBackendPaymentIntentFuture<'a, Option<BackendPaymentIntentView>> {
        Box::pin(async move {
            let organization_id = tenant_scope
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let row = sqlx::query(
                r#"
                SELECT id, tenant_id, organization_id, owner_user_id, order_id, payment_intent_no,
                       payment_method, provider_code, CAST(amount AS BIGINT)::TEXT AS amount,
                       currency_code, status, created_at, updated_at
                FROM commerce_payment_intent
                WHERE id = CAST($1 AS TEXT)
                  AND tenant_id = CAST($2 AS TEXT)
                  AND organization_id = CAST($3 AS TEXT)
                LIMIT 1
                "#,
            )
            .bind(&payment_intent_id)
            .bind(&tenant_scope.tenant_id)
            .bind(organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to retrieve payment intent: {error}"))
            })?;
            Ok(row.as_ref().map(map_payment_intent_row_pg))
        })
    }

    fn list_payment_intent_events<'a>(
        &'a self,
        payment_intent_id: String,
        tenant_scope: TenantScope,
        limit: i64,
        offset: i64,
    ) -> CommerceBackendPaymentIntentFuture<'a, Option<BackendPaymentEventListPage>> {
        Box::pin(async move {
            let page = sdkwork_payment_repository_sqlx::list_payment_events_for_intent_postgres(
                &self.pool,
                &tenant_scope.tenant_id,
                tenant_scope.organization_id.as_deref(),
                &payment_intent_id,
                limit,
                offset,
            )
            .await?;
            Ok(page.map(|page| BackendPaymentEventListPage {
                items: page.items.into_iter().map(map_payment_event).collect(),
                total_items: page.total_items,
            }))
        })
    }
}
pub fn backend_payment_intent_router_with_postgres_pool(pool: PgPool) -> Router {
    build_backend_payment_intent_router(Arc::new(PostgresBackendPaymentIntentStore::new(pool)))
}
pub fn build_backend_payment_intent_router(
    store: Arc<dyn CommerceBackendPaymentIntentStore>,
) -> Router {
    Router::new()
        .route(
            "/backend/v3/api/payments/intents",
            get(list_payment_intents),
        )
        .route(
            "/backend/v3/api/payments/intents/summary",
            get(summarize_payment_intents),
        )
        .route(
            "/backend/v3/api/payments/intents/{paymentIntentId}",
            get(retrieve_payment_intent),
        )
        .route(
            "/backend/v3/api/payments/intents/{paymentIntentId}/events",
            get(list_payment_intent_events),
        )
        .with_state(BackendPaymentIntentState { store })
}

#[derive(Debug, Default, Deserialize)]
struct BackendPaymentEventListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
}

async fn list_payment_intent_events(
    State(state): State<BackendPaymentIntentState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(payment_intent_id): Path<String>,
    Query(params): Query<BackendPaymentEventListParams>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    match state
        .store
        .list_payment_intent_events(
            payment_intent_id,
            TenantScope {
                tenant_id: subject.tenant_id,
                organization_id: subject.organization_id,
            },
            page_params.page_size,
            page_params.offset,
        )
        .await
    {
        Ok(Some(page)) => {
            let items: Vec<_> = page
                .items
                .into_iter()
                .map(map_payment_event_response)
                .collect();
            success_list(ctx, items, page.total_items, page_params)
        }
        Ok(None) => not_found(ctx, "payment intent was not found"),
        Err(error) => backend_payment_intent_error_response(
            ctx,
            "payment intent lifecycle events are unavailable",
            error,
        ),
    }
}
async fn summarize_payment_intents(
    State(state): State<BackendPaymentIntentState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Query(params): Query<BackendPaymentIntentListQueryParams>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized(ctx, message),
    };
    let created_bounds = match parse_created_at_bounds(
        params.created_after.as_deref(),
        params.created_before.as_deref(),
    ) {
        Ok(bounds) => bounds,
        Err(message) => return validation(ctx, message),
    };
    let query = BackendPaymentIntentListQuery {
        tenant_scope: TenantScope {
            tenant_id: subject.tenant_id,
            organization_id: subject.organization_id,
        },
        status: normalize_filter_value(params.status),
        owner_user_id: normalize_filter_value(params.owner_user_id),
        order_id: normalize_filter_value(params.order_id),
        q: normalize_filter_value(params.q),
        provider_code: normalize_filter_value(params.provider_code),
        currency_code: normalize_filter_value(params.currency_code),
        created_after: created_bounds.from_inclusive,
        created_before: created_bounds.before_exclusive,
        offset: 0,
        limit: 0,
    };
    match state.store.summarize_payment_intents(query).await {
        Ok(summary) => success_item(ctx, map_payment_intent_summary(summary)),
        Err(error) => backend_payment_intent_error_response(
            ctx,
            "payment intent summary is unavailable",
            error,
        ),
    }
}

async fn list_payment_intents(
    State(state): State<BackendPaymentIntentState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Query(params): Query<BackendPaymentIntentListQueryParams>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    // C12 修复：tenant_scope 必须从 IAM context 解析，绝不接受 URL 传入。
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized(ctx, message),
    };
    // Phase 1.3：在 handler 解析标准分页参数（page/page_size），下推为 offset/limit 到 SQL。
    // 默认 page=1, page_size=20，page_size 上限 200（PAGINATION_SPEC §2）。
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    // 创建时间窗是客户端输入，必须先校验再下推：非法时间串在 SQL 层会退化成 500。
    let created_bounds = match parse_created_at_bounds(
        params.created_after.as_deref(),
        params.created_before.as_deref(),
    ) {
        Ok(bounds) => bounds,
        Err(message) => return validation(ctx, message),
    };
    let query = BackendPaymentIntentListQuery {
        tenant_scope: TenantScope {
            tenant_id: subject.tenant_id,
            organization_id: subject.organization_id,
        },
        status: normalize_filter_value(params.status),
        owner_user_id: normalize_filter_value(params.owner_user_id),
        order_id: normalize_filter_value(params.order_id),
        q: normalize_filter_value(params.q),
        provider_code: normalize_filter_value(params.provider_code),
        currency_code: normalize_filter_value(params.currency_code),
        created_after: created_bounds.from_inclusive,
        created_before: created_bounds.before_exclusive,
        offset: page_params.offset,
        limit: page_params.page_size,
    };
    match state.store.list_payment_intents(query).await {
        Ok(page) => {
            // Phase 1.3：store 已在 SQL 层完成 LIMIT/OFFSET 并返回真实 total_items，
            // handler 不再做进程内 skip/take（PAGINATION_SPEC §2 合规）。
            let items: Vec<_> = page.items.into_iter().map(map_payment_intent).collect();
            success_list(ctx, items, page.total_items, page_params)
        }
        Err(error) => backend_payment_intent_error_response(
            ctx,
            "payment intent management list is unavailable",
            error,
        ),
    }
}
async fn retrieve_payment_intent(
    State(state): State<BackendPaymentIntentState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(payment_intent_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    // C12 修复：retrieve 必须携带 tenant_scope，防止跨租户读取任意 payment intent。
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized(ctx, message),
    };
    let tenant_scope = TenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .retrieve_payment_intent(payment_intent_id, tenant_scope)
        .await
    {
        Ok(Some(intent)) => success_item(ctx, map_payment_intent(intent)),
        Ok(None) => not_found(ctx, "payment intent was not found"),
        Err(error) => backend_payment_intent_error_response(
            ctx,
            "payment intent management read model is unavailable",
            error,
        ),
    }
}
fn backend_payment_intent_error_response(
    ctx: Option<&WebRequestContext>,
    _context: &str,
    error: CommerceServiceError,
) -> Response {
    map_service_error(ctx, error)
}
fn map_payment_intent_row_pg(row: &PgRow) -> BackendPaymentIntentView {
    BackendPaymentIntentView {
        payment_intent_id: pg_string(row, "id"),
        tenant_id: pg_string(row, "tenant_id"),
        organization_id: pg_optional_string(row, "organization_id"),
        owner_user_id: pg_string(row, "owner_user_id"),
        order_id: pg_string(row, "order_id"),
        payment_intent_no: pg_string(row, "payment_intent_no"),
        payment_method: pg_string(row, "payment_method"),
        provider_code: pg_string(row, "provider_code"),
        amount: pg_string(row, "amount"),
        currency_code: pg_string(row, "currency_code"),
        status: pg_string(row, "status"),
        created_at: pg_string(row, "created_at"),
        updated_at: pg_string(row, "updated_at"),
    }
}
fn map_payment_intent(value: BackendPaymentIntentView) -> BackendPaymentIntentResponse {
    BackendPaymentIntentResponse {
        id: value.payment_intent_id,
        tenant_id: value.tenant_id,
        organization_id: value.organization_id,
        owner_user_id: value.owner_user_id,
        order_id: value.order_id,
        payment_intent_no: value.payment_intent_no,
        payment_method: value.payment_method,
        provider_code: value.provider_code,
        amount: value.amount,
        currency_code: value.currency_code,
        status: value.status,
        created_at: value.created_at,
        updated_at: value.updated_at,
    }
}

fn map_payment_event(
    record: sdkwork_payment_repository_sqlx::PaymentEventRecord,
) -> BackendPaymentEventView {
    BackendPaymentEventView {
        id: record.id,
        payment_intent_id: record.payment_intent_id,
        payment_attempt_id: record.payment_attempt_id,
        refund_id: record.refund_id,
        event_type: record.event_type,
        from_status: record.from_status,
        to_status: record.to_status,
        provider_code: record.provider_code,
        provider_transaction_id: record.provider_transaction_id,
        out_trade_no: record.out_trade_no,
        amount: record.amount,
        currency_code: record.currency_code,
        source: record.source,
        actor_id: record.actor_id,
        payload: record.payload,
        created_at: record.created_at,
    }
}

fn map_payment_event_response(value: BackendPaymentEventView) -> BackendPaymentEventResponse {
    BackendPaymentEventResponse {
        id: value.id,
        payment_intent_id: value.payment_intent_id,
        payment_attempt_id: value.payment_attempt_id,
        refund_id: value.refund_id,
        event_type: value.event_type,
        from_status: value.from_status,
        to_status: value.to_status,
        provider_code: value.provider_code,
        provider_transaction_id: value.provider_transaction_id,
        out_trade_no: value.out_trade_no,
        amount: value.amount,
        currency_code: value.currency_code,
        source: value.source,
        actor_id: value.actor_id,
        payload: value.payload,
        created_at: value.created_at,
    }
}

fn aggregate_payment_intent_summary(rows: &[PgRow]) -> BackendPaymentIntentSummary {
    use std::collections::BTreeMap;
    let mut amounts: BTreeMap<String, (i128, i64)> = BTreeMap::new();
    let mut statuses: BTreeMap<String, i64> = BTreeMap::new();
    let mut total_count: i64 = 0;
    for row in rows {
        let currency_code = pg_string(row, "currency_code");
        let status = pg_string(row, "status");
        let bucket_count = row.try_get::<i64, _>("bucket_count").unwrap_or(0);
        let bucket_amount = pg_string(row, "bucket_amount").parse::<i128>().unwrap_or(0);
        total_count = total_count.saturating_add(bucket_count);
        let amount_entry = amounts.entry(currency_code).or_insert((0, 0));
        amount_entry.0 += bucket_amount;
        amount_entry.1 = amount_entry.1.saturating_add(bucket_count);
        let status_entry = statuses.entry(status).or_insert(0);
        *status_entry = status_entry.saturating_add(bucket_count);
    }
    BackendPaymentIntentSummary {
        total_count,
        total_amounts: amounts
            .into_iter()
            .map(|(currency_code, (amount, count))| BackendSummaryAmount {
                currency_code,
                amount: amount.to_string(),
                count,
            })
            .collect(),
        status_counts: statuses
            .into_iter()
            .map(|(key, count)| BackendSummaryCount { key, count })
            .collect(),
    }
}

fn map_payment_intent_summary(
    summary: BackendPaymentIntentSummary,
) -> BackendPaymentIntentSummaryResponse {
    BackendPaymentIntentSummaryResponse {
        total_count: summary.total_count.to_string(),
        total_amounts: summary
            .total_amounts
            .into_iter()
            .map(|bucket| BackendSummaryAmountResponse {
                currency_code: bucket.currency_code,
                amount: bucket.amount,
                count: bucket.count.to_string(),
            })
            .collect(),
        status_counts: summary
            .status_counts
            .into_iter()
            .map(|bucket| BackendSummaryStatusResponse {
                status: bucket.key,
                count: bucket.count.to_string(),
            })
            .collect(),
    }
}

fn pg_optional_string(row: &PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}
fn pg_string(row: &PgRow, column: &str) -> String {
    pg_optional_string(row, column).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{
        map_payment_event, map_payment_event_response, map_payment_intent, BackendPaymentIntentView,
    };
    #[test]
    fn payment_intent_response_uses_the_openapi_id_field() {
        let response = map_payment_intent(BackendPaymentIntentView {
            payment_intent_id: "intent-1".to_owned(),
            tenant_id: "100001".to_owned(),
            organization_id: Some("100002".to_owned()),
            owner_user_id: "1".to_owned(),
            order_id: "order-1".to_owned(),
            payment_intent_no: "PI-1".to_owned(),
            payment_method: "sandbox_test".to_owned(),
            provider_code: "sandbox".to_owned(),
            amount: "9.99".to_owned(),
            currency_code: "CNY".to_owned(),
            status: "succeeded".to_owned(),
            created_at: "2026-07-20T00:00:00Z".to_owned(),
            updated_at: "2026-07-20T00:00:01Z".to_owned(),
        });
        let value = serde_json::to_value(response).expect("serialize payment intent response");
        assert_eq!(value["id"], "intent-1");
        assert!(value.get("paymentIntentId").is_none());
    }

    #[test]
    fn payment_event_response_uses_camel_case_lifecycle_fields() {
        let response = map_payment_event_response(map_payment_event(
            sdkwork_payment_repository_sqlx::PaymentEventRecord {
                id: "event-1".to_owned(),
                payment_intent_id: "intent-1".to_owned(),
                payment_attempt_id: Some("attempt-1".to_owned()),
                refund_id: None,
                event_type: "attempt_succeeded".to_owned(),
                from_status: Some("pending".to_owned()),
                to_status: "succeeded".to_owned(),
                provider_code: Some("stripe".to_owned()),
                provider_transaction_id: Some("pi_1".to_owned()),
                out_trade_no: Some("trade-1".to_owned()),
                amount: "8888".to_owned(),
                currency_code: "USD".to_owned(),
                source: "provider_callback".to_owned(),
                actor_id: None,
                payload: serde_json::json!({"orderId": "order-1"}),
                created_at: "2026-07-20T00:00:00Z".to_owned(),
            },
        ));
        let value = serde_json::to_value(response).expect("serialize payment event");
        assert_eq!(value["paymentIntentId"], "intent-1");
        assert_eq!(value["eventType"], "attempt_succeeded");
        assert_eq!(value["fromStatus"], "pending");
        assert_eq!(value["toStatus"], "succeeded");
        assert_eq!(value["source"], "provider_callback");
        assert_eq!(value["payload"]["orderId"], "order-1");
        assert!(value.get("event_type").is_none());
    }
}
