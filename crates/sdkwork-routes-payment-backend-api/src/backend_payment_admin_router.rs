use crate::api_response::{
    conflict, map_service_error, not_found, success_command_accepted, success_command_status,
    success_created_item, success_item, success_list, success_no_content, unauthorized, validation,
};
use crate::command_headers::{
    validate_write_payload, AppWriteCommandHeaders, WriteCommandHeaderError,
};
use crate::subject::backend_runtime_subject_from_extension;
use axum::extract::{Extension, Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::{get, patch, post, put};
use axum::{Json, Router};
use sdkwork_contract_service::CommerceServiceError;
use sdkwork_iam_context_service::IamAppContext;
use sdkwork_utils_rust::OffsetListPageParams;
use sdkwork_web_core::WebRequestContext;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{postgres::PgRow, PgPool, Row};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
pub type CommerceBackendPaymentAdminFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, CommerceServiceError>> + Send + 'a>>;
use sdkwork_payment_providers::{
    normalize_provider_code, provider_registry_for_account, query_provider_payment_intent,
    PaymentProviderRegistry, ProviderCredentialBundle, ProviderPaymentQueryState,
};
use sdkwork_payment_repository_sqlx::WEBHOOK_STORED_REPLAY_MAX_RETRIES;
use sdkwork_payment_repository_sqlx::{
    apply_provider_app_id_snapshot, claim_reconciliation_run_postgres,
    fail_reconciliation_run_postgres,
    finalize_reconciliation_run_postgres, list_reconciliation_mismatches_postgres,
    load_provider_account_for_existing_payment_postgres, load_reconciliation_run_postgres,
    provider_account_binding, ClaimedReconciliationRun, PostgresReconciliationAttemptSource,
    ReconciliationClaimOutcome, ReconciliationMismatchRecord, ReconciliationRunRecord,
    RECONCILIATION_RUN_STALE_AFTER_SECONDS,
};
use sdkwork_payment_service::{
    execute_reconciliation, ProviderPaymentFacts, ProviderPaymentStatus, ReconciliationAttempt,
    ReconciliationError, ReconciliationExecution, ReconciliationFuture, ReconciliationLimits,
    ReconciliationProviderPort, ReconciliationRunStatus,
};
/// C15 修复：webhook 重放结果，用于 handler 区分 404/409/200。
#[derive(Debug, Clone, Serialize)]
pub enum WebhookReplayResult {
    Queued(serde_json::Value),
    NotFound,
    LimitExceeded { current_retries: i64 },
}
pub trait CommerceBackendPaymentAdminStore: Send + Sync {
    fn list_payment_methods<'a>(
        &'a self,
        query: BackendPaymentMethodListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendPaymentMethodListPage>;
    fn upsert_payment_method<'a>(
        &'a self,
        command: UpsertBackendPaymentMethodCommand,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendPaymentMethodView>;
    fn list_provider_accounts<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn upsert_provider_account<'a>(
        &'a self,
        payload: BackendProviderAccountPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Decrypts and returns the account's active credentials for the admin
    /// workspace (view/copy/download). Gated by the credential management
    /// permission so only operators who can rotate credentials can read them.
    fn read_provider_credentials<'a>(
        &'a self,
        scope: BackendTenantScope,
        provider_account_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Soft-deletes a provider account (marks deleted_at). Returns
    /// `Conflict` while non-deleted channels or sub-merchants still reference
    /// the account, and `NotFound` when the account does not exist or was
    /// already deleted.
    fn delete_provider_account<'a>(
        &'a self,
        scope: BackendTenantScope,
        provider_account_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()>;
    fn list_channels<'a>(
        &'a self,
        query: BackendChannelListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn upsert_channel<'a>(
        &'a self,
        payload: BackendPaymentChannelPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn delete_channel<'a>(
        &'a self,
        scope: BackendTenantScope,
        channel_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()>;
    fn list_route_rules<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn upsert_route_rule<'a>(
        &'a self,
        payload: BackendRouteRulePayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn delete_route_rule<'a>(
        &'a self,
        scope: BackendTenantScope,
        route_rule_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()>;
    fn list_notify_domains<'a>(
        &'a self,
        query: BackendTenantListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    /// Dry-runs checkout product resolution for a buyer context.
    fn resolve_checkout_scene_policy<'a>(
        &'a self,
        scope: BackendTenantScope,
        query: CheckoutSceneQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Lists the tenant's checkout scene rules.
    fn list_checkout_scene_policies<'a>(
        &'a self,
        scope: BackendTenantScope,
        limit: i64,
    ) -> CommerceBackendPaymentAdminFuture<'a, Vec<serde_json::Value>>;
    /// Inserts or replaces one checkout scene rule and audits the change.
    fn upsert_checkout_scene_policy<'a>(
        &'a self,
        scope: BackendTenantScope,
        request: UpsertCheckoutScenePolicyRequest,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Recent privileged admin changes for this tenant (newest first).
    fn list_audit_events<'a>(
        &'a self,
        query: BackendTenantListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn upsert_notify_domain<'a>(
        &'a self,
        payload: BackendNotifyDomainPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn delete_notify_domain<'a>(
        &'a self,
        scope: BackendTenantScope,
        domain_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()>;
    fn retrieve_payment_domain_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn upsert_payment_domain_setting<'a>(
        &'a self,
        payload: BackendPaymentDomainSettingPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn retrieve_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn update_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
        enabled: bool,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn rotate_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
        rotated_by: String,
        expected_epoch: Option<i64>,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Returns the stored signing secret for operator inspection.
    fn reveal_cashier_token_secret<'a>(
        &'a self,
        scope: BackendTenantScope,
        revealed_by: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Stores an operator-supplied signing secret.
    fn set_cashier_token_secret<'a>(
        &'a self,
        scope: BackendTenantScope,
        secret: String,
        rotated_by: String,
        expected_epoch: Option<i64>,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    fn list_attempts<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn list_webhook_events<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn replay_webhook_event<'a>(
        &'a self,
        scope: BackendTenantScope,
        event_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, WebhookReplayResult>;
    fn list_reconciliation_runs<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage>;
    fn create_reconciliation_run<'a>(
        &'a self,
        payload: BackendReconciliationRunPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Run detail with its persisted mismatch rows.
    fn retrieve_reconciliation_run<'a>(
        &'a self,
        scope: BackendTenantScope,
        run_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value>;
    /// Executes one queued (or stale `running`) run and returns its terminal
    /// counters. Read-only against money: only the run and its mismatch store
    /// are written.
    fn execute_reconciliation_run<'a>(
        &'a self,
        scope: BackendTenantScope,
        run_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendReconciliationExecutionOutcome>;
}
#[derive(Clone)]
struct BackendPaymentAdminState {
    store: Arc<dyn CommerceBackendPaymentAdminStore>,
}
#[derive(Debug, Clone, Default)]
pub struct BackendTenantScope {
    pub tenant_id: String,
    pub organization_id: Option<String>,
}

impl BackendTenantScope {
    /// Resolved organization scope bound by provider-account statements.
    ///
    /// IAM projects tenant-level logins to the sentinel `"0"` and organization
    /// logins to their positive claim id before the route runs. A missing value
    /// is not another scope: fail closed rather than turning it into a nullable
    /// SQL predicate that could read the tenant-global bucket implicitly.
    fn resolved_organization_id(&self) -> Result<&str, CommerceServiceError> {
        self.organization_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CommerceServiceError::unauthorized(
                    "payment admin scope requires a resolved organization id",
                )
            })
    }
}

/// Buyer context used to dry-run checkout product resolution.
#[derive(Debug, Clone, Default)]
pub struct CheckoutSceneQuery {
    pub scene: String,
    pub app_architecture: String,
    pub os_family: String,
    pub payment_method: String,
}

/// Operator-supplied checkout scene rule.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertCheckoutScenePolicyBody {
    scene: Option<String>,
    app_architecture: Option<String>,
    os_family: Option<String>,
    payment_method: Option<String>,
    product_code: Option<String>,
    status: Option<String>,
    priority: Option<i64>,
}

/// Query bindings for the checkout scene rule list.
#[derive(Debug, Clone, Default, Deserialize)]
struct CheckoutScenePolicyListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
}
/// One operator save of a checkout scene rule.
#[derive(Debug, Clone)]
pub struct UpsertCheckoutScenePolicyRequest {
    pub id: String,
    pub scene: String,
    pub app_architecture: String,
    pub os_family: String,
    pub payment_method: String,
    pub product_code: String,
    pub status: String,
    pub priority: i64,
    pub actor_user_id: String,
    pub request_no: Option<String>,
}
/// Query bindings for the checkout scene resolution endpoint (snake_case wire).
#[derive(Debug, Clone, Default, Deserialize)]
struct CheckoutSceneResolveParams {
    #[serde(default)]
    scene: Option<String>,
    #[serde(default)]
    app_architecture: Option<String>,
    #[serde(default)]
    os_family: Option<String>,
    #[serde(default)]
    payment_method: Option<String>,
}
/// Identity of the operator performing an admin mutation, so privileged changes
/// can be attributed in the audit trail (never the secret material).
#[derive(Debug, Clone, Default)]
pub struct BackendAdminActor {
    pub user_id: String,
    pub request_no: Option<String>,
}
/// Declared list filters for the backend admin lists, exactly mirroring the
/// OpenAPI query parameters (snake_case wire). Each store applies the subset
/// its list declares; every equality filter binds as
/// `($N::text IS NULL OR column = $N)` and `sort` maps a per-list whitelist.
#[derive(Debug, Clone, Default)]
pub struct BackendFilteredListQuery {
    pub scope: BackendTenantScope,
    pub offset: i64,
    pub limit: i64,
    pub status: Option<String>,
    pub provider_code: Option<String>,
    pub environment: Option<String>,
    pub account_mode: Option<String>,
    pub payment_intent_id: Option<String>,
    pub event_type: Option<String>,
    pub provider_account_id: Option<String>,
    pub channel_id: Option<String>,
    pub q: Option<String>,
    pub sort: Option<String>,
}

/// Common filtered-query construction for the admin list handlers.
fn filtered_list_query(
    subject_tenant_id: String,
    subject_organization_id: Option<String>,
    page: OffsetListPageParams,
) -> BackendFilteredListQuery {
    BackendFilteredListQuery {
        scope: BackendTenantScope {
            tenant_id: subject_tenant_id,
            organization_id: subject_organization_id,
        },
        offset: page.offset,
        limit: page.page_size,
        ..BackendFilteredListQuery::default()
    }
}

/// Resolves the ORDER BY clause for a filtered list: a whitelisted sort field
/// with optional `-` descending prefix, otherwise the list default. Always
/// appends the `id` tie-breaker required by PAGINATION_SPEC §3.
fn filtered_order_clause(sort: Option<&str>, allowed: &[&'static str], default: &str) -> String {
    let Some(sort) = sort.map(str::trim).filter(|value| !value.is_empty()) else {
        return format!(" ORDER BY {default}");
    };
    let (descending, field) = match sort.strip_prefix('-') {
        Some(rest) => (true, rest.trim()),
        None => (false, sort),
    };
    if !allowed.contains(&field) {
        return format!(" ORDER BY {default}");
    }
    let direction = if descending { "DESC" } else { "ASC" };
    format!(" ORDER BY {field} {direction}, id {direction}")
}

/// Binds one optional text filter value if present, returning the bind.
fn optional_filter_bind(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendPaymentMethodListParams {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
}
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BackendListQueryParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
}
/// Per-list declared query filters (snake_case wire, OpenAPI parity).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendAttemptListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default)]
    payment_intent_id: Option<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendWebhookEventListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default)]
    event_type: Option<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendReconciliationListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default)]
    provider_account_id: Option<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendProviderAccountListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    account_mode: Option<String>,
    #[serde(default)]
    status: Option<String>,
}
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendRouteRuleListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    sort: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    channel_id: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BackendChannelListParams {
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, rename = "page_size")]
    page_size: Option<i64>,
    #[serde(default)]
    provider_code: Option<String>,
    #[serde(default, rename = "method_id")]
    method_id: Option<String>,
    #[serde(default, rename = "scene_code")]
    scene_code: Option<String>,
    #[serde(default)]
    status: Option<String>,
}
#[derive(Debug, Clone)]
pub struct BackendChannelListQuery {
    pub scope: BackendTenantScope,
    pub offset: i64,
    pub limit: i64,
    pub provider_code: Option<String>,
    pub method_id: Option<String>,
    pub scene_code: Option<String>,
    pub status: Option<String>,
}
#[derive(Debug, Clone)]
pub struct BackendPaymentMethodListQuery {
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub status: Option<String>,
    pub offset: i64,
    pub limit: i64,
}
#[derive(Debug, Clone)]
pub struct BackendTenantListQuery {
    pub scope: BackendTenantScope,
    pub offset: i64,
    pub limit: i64,
}
/// Phase 1.3：标准分页结果，store 一次性返回当前页 items + 满足条件的总记录数。
#[derive(Debug, Clone, Serialize)]
pub struct BackendListPage<T> {
    pub items: Vec<T>,
    pub total_items: i64,
}
pub type BackendPaymentMethodListPage = BackendListPage<BackendPaymentMethodView>;
pub type BackendJsonListPage = BackendListPage<serde_json::Value>;
#[derive(Debug, Clone)]
pub struct BackendPaymentMethodView {
    pub id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub method_key: String,
    pub display_name: String,
    pub provider_code: String,
    pub status: String,
    pub sort_order: i64,
    pub currency_code: Option<String>,
    pub country_code: Option<String>,
    pub scope: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}
#[derive(Debug, Clone)]
pub struct UpsertBackendPaymentMethodCommand {
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub method_key: String,
    pub display_name: String,
    pub provider_code: String,
    pub status: String,
    pub sort_order: i64,
    pub currency_code: Option<String>,
    pub country_code: Option<String>,
    pub scope: Option<String>,
    pub request_no: String,
    pub idempotency_key: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertPaymentMethodBody {
    method_key: Option<String>,
    display_name: Option<String>,
    provider_code: Option<String>,
    status: Option<String>,
    sort_order: Option<i64>,
    currency_code: Option<String>,
    country_code: Option<String>,
    scope: Option<String>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct NotifyDomainBody {
    protocol: Option<String>,
    hostname: Option<String>,
    port: Option<i32>,
    is_default: Option<bool>,
    status: Option<String>,
    sort_order: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct BackendNotifyDomainPayload {
    tenant_id: String,
    organization_id: Option<String>,
    id: Option<String>,
    protocol: Option<String>,
    hostname: Option<String>,
    port: Option<i32>,
    is_default: bool,
    status: String,
    sort_order: i32,
    request_no: String,
    idempotency_key: String,
}

impl Serialize for BackendNotifyDomainPayload {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("NotifyDomainPayload", 7)?;
        state.serialize_field("id", &self.id)?;
        state.serialize_field("protocol", &self.protocol)?;
        state.serialize_field("hostname", &self.hostname)?;
        state.serialize_field("port", &self.port)?;
        state.serialize_field("isDefault", &self.is_default)?;
        state.serialize_field("status", &self.status)?;
        state.serialize_field("sortOrder", &self.sort_order)?;
        state.end()
    }
}

/// Admin save payload for the H5 payment domain settings (支付设置 → 域名设置).
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct PaymentDomainSettingBody {
    h5_protocol: Option<String>,
    h5_hostname: Option<String>,
    h5_port: Option<i32>,
    h5_status: Option<String>,
}

#[derive(Debug, Clone)]
pub struct BackendPaymentDomainSettingPayload {
    tenant_id: String,
    organization_id: Option<String>,
    id: Option<String>,
    h5_protocol: Option<String>,
    h5_hostname: Option<String>,
    h5_port: Option<i32>,
    h5_status: Option<String>,
    request_no: String,
    idempotency_key: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertProviderAccountBody {
    account_no: Option<String>,
    provider_code: Option<String>,
    merchant_id: Option<String>,
    account_name: Option<String>,
    environment: Option<String>,
    country_code: Option<String>,
    settlement_currency: Option<String>,
    secret_ref: Option<String>,
    webhook_secret_ref: Option<String>,
    certificate_ref: Option<String>,
    primary_secret: Option<String>,
    webhook_secret: Option<String>,
    certificate: Option<String>,
    account_mode: Option<String>,
    partner_provider_account_id: Option<String>,
    capabilities: Option<Value>,
    metadata: Option<Value>,
    status: Option<String>,
}
#[derive(Clone)]
pub struct BackendProviderAccountPayload {
    pub id: Option<String>,
    pub tenant_id: String,
    pub organization_id: String,
    pub account_no: String,
    pub provider_code: Option<String>,
    pub merchant_id: Option<String>,
    pub account_name: Option<String>,
    pub environment: Option<String>,
    pub country_code: Option<String>,
    pub settlement_currency: Option<String>,
    pub secret_ref: Option<String>,
    pub webhook_secret_ref: Option<String>,
    pub certificate_ref: Option<String>,
    pub credential_write: sdkwork_payment_repository_sqlx::ProviderCredentialWrite,
    /// Actor recorded in the audit trail; never the secret material.
    pub actor_user_id: String,
    pub request_no: Option<String>,
    pub account_mode: Option<String>,
    pub partner_provider_account_id: Option<String>,
    pub capabilities: Option<Value>,
    pub metadata: Option<Value>,
    pub status: Option<String>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertChannelBody {
    channel_no: Option<String>,
    provider_account_id: Option<String>,
    method_id: Option<String>,
    scene_code: Option<String>,
    currency_code: Option<String>,
    country_code: Option<String>,
    status: Option<String>,
    priority: Option<i64>,
}
#[derive(Debug, Clone)]
pub struct BackendPaymentChannelPayload {
    pub id: Option<String>,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub channel_no: String,
    pub provider_account_id: String,
    pub method_id: String,
    pub scene_code: String,
    pub currency_code: String,
    pub country_code: String,
    pub status: String,
    pub priority: i64,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpsertRouteRuleBody {
    rule_no: Option<String>,
    priority: Option<i64>,
    purchase_type: Option<String>,
    country_code: Option<String>,
    currency_code: Option<String>,
    client_platform: Option<String>,
    amount_min: Option<String>,
    amount_max: Option<String>,
    user_segment: Option<String>,
    risk_level: Option<String>,
    channel_id: Option<String>,
    status: Option<String>,
    starts_at: Option<String>,
    ends_at: Option<String>,
}
#[derive(Debug, Clone)]
pub struct BackendRouteRulePayload {
    pub id: Option<String>,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub rule_no: String,
    pub priority: i64,
    pub purchase_type: Option<String>,
    pub country_code: Option<String>,
    pub currency_code: Option<String>,
    pub client_platform: Option<String>,
    pub amount_min: Option<String>,
    pub amount_max: Option<String>,
    pub user_segment: Option<String>,
    pub risk_level: Option<String>,
    pub channel_id: String,
    pub status: String,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateReconciliationRunBody {
    provider_code: Option<String>,
    account_id: Option<String>,
    provider_account_id: Option<String>,
    statement_date: Option<String>,
    reconciliation_type: Option<String>,
    period_start: Option<String>,
    period_end: Option<String>,
    currency_code: Option<String>,
}
#[derive(Debug, Clone)]
pub struct BackendReconciliationRunPayload {
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub provider_code: String,
    pub provider_account_id: String,
    pub reconciliation_type: String,
    pub period_start: String,
    pub period_end: String,
    pub currency_code: String,
    pub request_no: String,
    pub idempotency_key: String,
}

/// Terminal result of one reconciliation execution, surfaced as the command
/// payload's `status` plus the run's own counters.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendReconciliationExecutionOutcome {
    pub run_id: String,
    pub status: String,
    pub matched_count: i64,
    pub mismatched_count: i64,
    pub unmatched_count: i64,
    pub total_difference_amount: String,
    pub failure_reason: Option<String>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackendPaymentMethodResponse {
    id: String,
    method_key: String,
    display_name: String,
    provider_code: String,
    status: String,
    sort_order: i64,
    currency_code: Option<String>,
    country_code: Option<String>,
    scope: Option<String>,
    created_at: String,
    updated_at: String,
}
#[derive(Clone)]
struct PostgresBackendPaymentAdminStore {
    pool: PgPool,
    /// Deployment-level provider credentials. Per-account database credentials
    /// are merged on top of this bundle, exactly like the app/refund routes.
    credentials: ProviderCredentialBundle,
}
impl PostgresBackendPaymentAdminStore {
    fn new(pool: PgPool) -> Self {
        Self {
            pool,
            credentials: ProviderCredentialBundle::from_env(),
        }
    }
}
impl CommerceBackendPaymentAdminStore for PostgresBackendPaymentAdminStore {
    fn list_payment_methods<'a>(
        &'a self,
        query: BackendPaymentMethodListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendPaymentMethodListPage> {
        Box::pin(async move {
            let rows = sqlx::query(
                r#"
                SELECT id, tenant_id, organization_id, method_key, display_name, provider_code,
                       status, sort_order, currency_code, country_code, scope,
                       created_at, updated_at,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_method
                WHERE tenant_id = CAST($1 AS TEXT) AND (organization_id = CAST($2 AS TEXT) OR (organization_id = '0' AND $2::text IS NULL))
                  AND ($3::text IS NULL OR LOWER(COALESCE(status, '')) = LOWER($3::text))
                ORDER BY sort_order ASC, created_at DESC, id DESC
                LIMIT $4 OFFSET $5
                "#,
            )
            .bind(&query.tenant_id)
            .bind(query.organization_id.as_deref())
            .bind(query.status.as_deref())
            .bind(query.limit)
            .bind(query.offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to list payment methods: {error}"))
            })?;
            let total_items = pg_total_count(&rows);
            let items = rows.iter().map(map_method_row_pg).collect();
            Ok(BackendPaymentMethodListPage { items, total_items })
        })
    }
    fn upsert_payment_method<'a>(
        &'a self,
        command: UpsertBackendPaymentMethodCommand,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendPaymentMethodView> {
        Box::pin(async move {
            let now = current_timestamp_string();
            // Platform rows persist the sentinel organization scope (`"0"`) so
            // tenant (personal) sessions never write NULL into the NOT NULL
            // `organization_id` column.
            let organization_id = command
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let id = stable_storage_id(&[
                "payment-method",
                &command.tenant_id,
                organization_id,
                &command.method_key,
            ]);
            let row = sqlx::query(
                r#"
                INSERT INTO commerce_payment_method
                    (id, tenant_id, organization_id, method_key, display_name, provider_code,
                     status, sort_order, currency_code, country_code, scope,
                     request_no, idempotency_key, created_at, updated_at)
                VALUES (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, $6, $7, $8, $9, $10, $11, $12, $13, CAST($14 AS TIMESTAMPTZ), CAST($14 AS TIMESTAMPTZ))
                ON CONFLICT (tenant_id, (COALESCE(organization_id, '')), method_key) WHERE deleted_at IS NULL DO UPDATE SET
                    display_name = EXCLUDED.display_name,
                    provider_code = EXCLUDED.provider_code,
                    status = EXCLUDED.status,
                    sort_order = EXCLUDED.sort_order,
                    currency_code = EXCLUDED.currency_code,
                    country_code = EXCLUDED.country_code,
                    scope = EXCLUDED.scope,
                    updated_at = EXCLUDED.updated_at
                RETURNING id, tenant_id, organization_id, method_key, display_name, provider_code,
                          status, sort_order, currency_code, country_code, scope,
                          created_at, updated_at
                "#,
            )
            .bind(&id)
            .bind(&command.tenant_id)
            .bind(organization_id)
            .bind(&command.method_key)
            .bind(&command.display_name)
            .bind(&command.provider_code)
            .bind(&command.status)
            .bind(command.sort_order)
            .bind(command.currency_code.as_deref())
            .bind(command.country_code.as_deref())
            .bind(command.scope.as_deref())
            .bind(&command.request_no)
            .bind(&command.idempotency_key)
            .bind(&now)
            .fetch_one(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to upsert payment method: {error}"))
            })?;
            Ok(map_method_row_pg(&row))
        })
    }
    fn list_provider_accounts<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let organization_id = scope.resolved_organization_id()?;
            let provider_code = optional_filter_bind(&query.provider_code);
            let environment = optional_filter_bind(&query.environment);
            let account_mode = optional_filter_bind(&query.account_mode);
            let status = optional_filter_bind(&query.status);
            let q = optional_filter_bind(&query.q);
            // Placeholders: $1 tenant, $2 organization, filters from $3, then
            // LIMIT/OFFSET. Bind in that exact order or PostgreSQL rejects the
            // statement with a parameter-count mismatch.
            let mut next_index = 3usize;
            let mut where_extra = String::new();
            for (present, column) in [
                (provider_code.is_some(), "provider_code"),
                (environment.is_some(), "environment"),
                (account_mode.is_some(), "account_mode"),
                (status.is_some(), "status"),
            ] {
                if present {
                    let index = next_index;
                    next_index += 1;
                    where_extra.push_str(&format!(
                        " AND (${index}::text IS NULL OR {column} = CAST(${index} AS TEXT))"
                    ));
                }
            }
            if q.is_some() {
                let index = next_index;
                next_index += 1;
                where_extra.push_str(&format!(
                    " AND (account_no ILIKE '%' || CAST(${index} AS TEXT) || '%' OR merchant_id ILIKE '%' || CAST(${index} AS TEXT) || '%' OR COALESCE(account_name, '') ILIKE '%' || CAST(${index} AS TEXT) || '%')"
                ));
            }
            let sql = format!(
                r#"
                SELECT account.*, COUNT(*) OVER() AS total_count
                FROM (
                SELECT id, account_no, provider_code, merchant_id, account_name,
                       account_name_i18n, account_mode,
                       partner_provider_account_id, environment, country_code,
                       settlement_currency, secret_ref, webhook_secret_ref, certificate_ref,
                       capabilities, metadata, status,
                       CAST(last_tested_at AS TEXT) AS last_tested_at, last_test_status,
                       CAST(certificate_expires_at AS TEXT) AS certificate_expires_at,
                       CAST(created_at AS TEXT) AS created_at, CAST(updated_at AS TEXT) AS updated_at,
                       EXISTS (SELECT 1 FROM commerce_payment_provider_credential credential WHERE credential.provider_account_id = commerce_payment_provider_account.id AND credential.tenant_id = commerce_payment_provider_account.tenant_id AND credential.organization_id = commerce_payment_provider_account.organization_id AND credential.credential_kind = 'primary_secret' AND credential.status = 'active' AND credential.deleted_at IS NULL) AS has_primary_secret,
                       EXISTS (SELECT 1 FROM commerce_payment_provider_credential credential WHERE credential.provider_account_id = commerce_payment_provider_account.id AND credential.tenant_id = commerce_payment_provider_account.tenant_id AND credential.organization_id = commerce_payment_provider_account.organization_id AND credential.credential_kind = 'webhook_secret' AND credential.status = 'active' AND credential.deleted_at IS NULL) AS has_webhook_secret,
                       EXISTS (SELECT 1 FROM commerce_payment_provider_credential credential WHERE credential.provider_account_id = commerce_payment_provider_account.id AND credential.tenant_id = commerce_payment_provider_account.tenant_id AND credential.organization_id = commerce_payment_provider_account.organization_id AND credential.credential_kind = 'certificate' AND credential.status = 'active' AND credential.deleted_at IS NULL) AS has_certificate
                FROM commerce_payment_provider_account
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($2 AS TEXT)
                  AND deleted_at IS NULL{where_extra}
                ) account
                {} LIMIT ${next_index} OFFSET ${offset_index}
                "#,
                filtered_order_clause(
                    query.sort.as_deref(),
                    &["created_at", "status", "provider_code"],
                    "created_at DESC, id DESC"
                ),
                next_index = next_index,
                offset_index = next_index + 1,
            );
            let mut statement = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(&scope.tenant_id)
                .bind(organization_id);
            for bind in [provider_code, environment, account_mode, status, q] {
                if bind.is_some() {
                    statement = statement.bind(bind);
                }
            }
            let rows = statement
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!(
                        "failed to list provider accounts: {error}"
                    ))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "id": pg_string(row, "id"),
                        "accountNo": pg_string(row, "account_no"),
                        "providerCode": pg_string(row, "provider_code"),
                        "merchantId": pg_string(row, "merchant_id"),
                        "accountName": pg_optional_string(row, "account_name"),
                        "accountNameI18n": pg_json(row, "account_name_i18n"),
                        "accountMode": pg_string(row, "account_mode"),
                        "partnerProviderAccountId": pg_optional_string(row, "partner_provider_account_id"),
                        "environment": pg_string(row, "environment"),
                        "countryCode": pg_string(row, "country_code"),
                        "settlementCurrency": pg_string(row, "settlement_currency"),
                        "hasPrimarySecret": pg_bool(row, "has_primary_secret"),
                        "hasWebhookSecret": pg_bool(row, "has_webhook_secret"),
                        "hasCertificate": pg_bool(row, "has_certificate"),
                        "credentialStorage": credential_storage(&pg_string(row, "secret_ref")),
                        "capabilities": pg_json(row, "capabilities"),
                        "metadata": pg_json(row, "metadata"),
                        "status": pg_string(row, "status"),
                        "lastTestedAt": pg_optional_string(row, "last_tested_at"),
                        "lastTestStatus": pg_optional_string(row, "last_test_status"),
                        "certificateExpiresAt": pg_optional_string(row, "certificate_expires_at"),
                        "createdAt": pg_string(row, "created_at"),
                        "updatedAt": pg_string(row, "updated_at"),
                    })
                })
                .collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn upsert_provider_account<'a>(
        &'a self,
        payload: BackendProviderAccountPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let now = current_timestamp_string();
            let capabilities = payload.capabilities.as_ref().map(Value::to_string);
            let metadata = payload.metadata.as_ref().map(Value::to_string);
            let credential_write = payload.credential_write.clone();
            // Platform rows persist the sentinel organization scope (`"0"`) so
            // tenant (personal) sessions never write NULL into the NOT NULL
            // `organization_id` column.
            let organization_id = payload.organization_id.trim();
            if organization_id.is_empty() {
                return Err(CommerceServiceError::unauthorized(
                    "payment provider account requires a resolved organization id",
                ));
            }
            let id = payload.id.clone().unwrap_or_else(|| {
                stable_storage_id(&[
                    "provider-account",
                    &payload.tenant_id,
                    organization_id,
                    &payload.account_no,
                ])
            });
            // The account and the credentials that make it usable are one unit: a
            // credential failure must not leave an account that looks configured
            // but has nothing to sign with.
            let mut transaction = self.pool.begin().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to begin provider account transaction: {error}"
                ))
            })?;
            let row = if payload.id.is_some() {
                sqlx::query(
                    r#"
                    UPDATE commerce_payment_provider_account SET
                        provider_code = COALESCE($1, provider_code),
                        merchant_id = COALESCE($2, merchant_id),
                        account_name = COALESCE($3, account_name),
                        account_mode = COALESCE($4, account_mode),
                        partner_provider_account_id = COALESCE($5, partner_provider_account_id),
                        environment = COALESCE($6, environment),
                        country_code = COALESCE($7, country_code),
                        settlement_currency = COALESCE($8, settlement_currency),
                        secret_ref = COALESCE($9, secret_ref),
                        webhook_secret_ref = COALESCE($10, webhook_secret_ref),
                        certificate_ref = COALESCE($11, certificate_ref),
                        capabilities = COALESCE(CAST($12 AS JSONB), capabilities),
                        metadata = COALESCE(CAST($13 AS JSONB), metadata),
                        status = COALESCE($14, status),
                        version = version + 1,
                        updated_at = CAST($15 AS TIMESTAMPTZ)
                    WHERE id = CAST($16 AS TEXT)
                      AND tenant_id = CAST($17 AS TEXT)
                      AND organization_id = CAST($18 AS TEXT)
                      AND deleted_at IS NULL
                    RETURNING id, account_no, provider_code, merchant_id, account_name,
                              account_name_i18n, account_mode,
                              partner_provider_account_id, environment, country_code, settlement_currency,
                              secret_ref, webhook_secret_ref, certificate_ref, capabilities, metadata,
                              status, created_at, updated_at
                    "#,
                )
                .bind(payload.provider_code.as_deref())
                .bind(payload.merchant_id.as_deref())
                .bind(payload.account_name.as_deref())
                .bind(payload.account_mode.as_deref())
                .bind(payload.partner_provider_account_id.as_deref())
                .bind(payload.environment.as_deref())
                .bind(payload.country_code.as_deref())
                .bind(payload.settlement_currency.as_deref())
                .bind(payload.secret_ref.as_deref())
                .bind(payload.webhook_secret_ref.as_deref())
                .bind(payload.certificate_ref.as_deref())
                .bind(capabilities.as_deref())
                .bind(metadata.as_deref())
                .bind(payload.status.as_deref())
                .bind(&now)
                .bind(&id)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .fetch_optional(&mut *transaction)
                .await
            } else {
                sqlx::query(
                    r#"
                    INSERT INTO commerce_payment_provider_account
                        (id, tenant_id, organization_id, account_no, provider_code, merchant_id, account_name, account_mode,
                         partner_provider_account_id, environment, country_code, settlement_currency, secret_ref,
                         webhook_secret_ref, certificate_ref, capabilities, metadata, status, created_at, updated_at)
                    VALUES (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, CAST($16 AS JSONB), CAST($17 AS JSONB), $18, CAST($19 AS TIMESTAMPTZ), CAST($19 AS TIMESTAMPTZ))
                    ON CONFLICT (tenant_id, (COALESCE(organization_id, '')), account_no)
                    WHERE deleted_at IS NULL DO UPDATE SET
                        provider_code = EXCLUDED.provider_code,
                        merchant_id = EXCLUDED.merchant_id,
                        account_name = EXCLUDED.account_name,
                        account_mode = EXCLUDED.account_mode,
                        partner_provider_account_id = EXCLUDED.partner_provider_account_id,
                        environment = EXCLUDED.environment,
                        country_code = EXCLUDED.country_code,
                        settlement_currency = EXCLUDED.settlement_currency,
                        secret_ref = EXCLUDED.secret_ref,
                        webhook_secret_ref = EXCLUDED.webhook_secret_ref,
                        certificate_ref = EXCLUDED.certificate_ref,
                        capabilities = EXCLUDED.capabilities,
                        metadata = EXCLUDED.metadata,
                        status = EXCLUDED.status,
                        version = commerce_payment_provider_account.version + 1,
                        updated_at = EXCLUDED.updated_at
                    RETURNING id, account_no, provider_code, merchant_id, account_name,
                              account_name_i18n, account_mode,
                              partner_provider_account_id, environment, country_code, settlement_currency,
                              secret_ref, webhook_secret_ref, certificate_ref, capabilities, metadata,
                              status, created_at, updated_at
                    "#,
                )
                .bind(&id)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .bind(&payload.account_no)
                .bind(payload.provider_code.as_deref())
                .bind(payload.merchant_id.as_deref())
                .bind(payload.account_name.as_deref())
                .bind(payload.account_mode.as_deref())
                .bind(payload.partner_provider_account_id.as_deref())
                .bind(payload.environment.as_deref())
                .bind(payload.country_code.as_deref())
                .bind(payload.settlement_currency.as_deref())
                .bind(payload.secret_ref.as_deref())
                .bind(payload.webhook_secret_ref.as_deref())
                .bind(payload.certificate_ref.as_deref())
                .bind(capabilities.as_deref())
                .bind(metadata.as_deref())
                .bind(payload.status.as_deref())
                .bind(&now)
                .fetch_optional(&mut *transaction)
                .await
            }
            .map_err(|error| CommerceServiceError::storage(format!("failed to upsert provider account: {error}")))?;
            let Some(row) = row else {
                return Err(CommerceServiceError::not_found(
                    "payment provider account was not found",
                ));
            };
            if let Some(error) = credential_cipher_required_error(
                sdkwork_payment_providers::payment_credential_cipher_is_installed(),
                &credential_write.credential_kinds(),
            ) {
                return Err(error);
            }
            sdkwork_payment_repository_sqlx::rotate_provider_credentials_in_transaction(
                &mut transaction,
                &payload.tenant_id,
                organization_id,
                &id,
                credential_write.clone(),
            )
            .await?;
            // The audit record shares the mutation's transaction: a change that
            // commits without a record would be exactly the gap an incident review
            // needs to close.
            let credential_kinds = credential_write.credential_kinds();
            let is_create = payload.id.is_none();
            sdkwork_payment_repository_sqlx::record_admin_audit_event_in_transaction(
                &mut transaction,
                &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                    tenant_id: &payload.tenant_id,
                    organization_id: Some(organization_id),
                    actor_user_id: &payload.actor_user_id,
                    action: if is_create {
                        "provider_account.create"
                    } else {
                        "provider_account.update"
                    },
                    resource_type: "provider_account",
                    resource_id: &id,
                    request_no: payload.request_no.as_deref(),
                    detail: serde_json::json!({
                        "providerCode": payload.provider_code.clone(),
                        "environment": payload.environment.clone(),
                        "credentialKinds": credential_kinds.clone(),
                    }),
                },
            )
            .await?;
            if !credential_kinds.is_empty() {
                sdkwork_payment_repository_sqlx::record_admin_audit_event_in_transaction(
                    &mut transaction,
                    &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                        tenant_id: &payload.tenant_id,
                        organization_id: Some(organization_id),
                        actor_user_id: &payload.actor_user_id,
                        action: "payment_provider_credential.rotate",
                        resource_type: "provider_account",
                        resource_id: &id,
                        request_no: payload.request_no.as_deref(),
                        // Kinds only: the trail must never carry secret material.
                        detail: serde_json::json!({ "kinds": credential_kinds }),
                    },
                )
                .await?;
            }
            transaction.commit().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to commit provider account transaction: {error}"
                ))
            })?;
            Ok(pg_provider_account_value(&row))
        })
    }
    /// Returns masked previews of the account's active credentials.
    ///
    /// Plaintext PSP secrets never leave the decryption boundary over this
    /// endpoint: the response carries `****` + last-four previews so operators
    /// can confirm which credential version is installed, and full replacement
    /// happens exclusively through the rotate command (which returns the new
    /// value once at rotation time). The route additionally requires the
    /// rotation-tier permission declared in the OpenAPI.
    fn read_provider_credentials<'a>(
        &'a self,
        scope: BackendTenantScope,
        provider_account_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let organization_id = scope.resolved_organization_id()?;
            let account_exists = sqlx::query_scalar::<_, i64>(
                "SELECT 1::bigint FROM commerce_payment_provider_account WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND organization_id = CAST($3 AS TEXT) AND deleted_at IS NULL LIMIT 1",
            )
            .bind(&provider_account_id)
            .bind(&scope.tenant_id)
            .bind(organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to check provider account credentials scope: {error}"
                ))
            })?;
            if account_exists.is_none() {
                return Err(CommerceServiceError::not_found(
                    "payment provider account was not found",
                ));
            }
            let credentials = sdkwork_payment_repository_sqlx::load_provider_credentials_postgres(
                &self.pool,
                &scope.tenant_id,
                organization_id,
                &provider_account_id,
            )
            .await?;
            // Revealing credentials is a privileged read: record who looked, even
            // though the response only carries masked previews.
            sdkwork_payment_repository_sqlx::record_admin_audit_event_postgres(
                &self.pool,
                &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                    tenant_id: &scope.tenant_id,
                    organization_id: Some(organization_id),
                    actor_user_id: &actor.user_id,
                    action: "payment_provider_credential.reveal",
                    resource_type: "provider_account",
                    resource_id: &provider_account_id,
                    request_no: actor.request_no.as_deref(),
                    detail: serde_json::json!({ "masked": true }),
                },
            )
            .await?;
            Ok(serde_json::json!({
                "providerAccountId": provider_account_id,
                "primarySecret": masked_secret_preview(credentials.primary_secret.as_deref()),
                "webhookSecret": masked_secret_preview(credentials.webhook_secret.as_deref()),
                "certificate": masked_secret_preview(credentials.certificate.as_deref()),
            }))
        })
    }
    fn delete_provider_account<'a>(
        &'a self,
        scope: BackendTenantScope,
        provider_account_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()> {
        Box::pin(async move {
            let organization_id = scope.resolved_organization_id()?;
            let channel_reference = sqlx::query(
                r#"
                SELECT 1
                FROM commerce_payment_channel
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($2 AS TEXT)
                  AND provider_account_id = CAST($3 AS TEXT)
                  AND deleted_at IS NULL
                LIMIT 1
                "#,
            )
            .bind(&scope.tenant_id)
            .bind(organization_id)
            .bind(&provider_account_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to check provider account channel references: {error}"
                ))
            })?;
            if channel_reference.is_some() {
                return Err(CommerceServiceError::conflict(
                    "provider account is referenced by payment channels; unbind them before deleting the account",
                ));
            }
            let sub_merchant_reference = sqlx::query(
                r#"
                SELECT 1
                FROM commerce_payment_sub_merchant
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($2 AS TEXT)
                  AND provider_account_id = CAST($3 AS TEXT)
                  AND deleted_at IS NULL
                LIMIT 1
                "#,
            )
            .bind(&scope.tenant_id)
            .bind(organization_id)
            .bind(&provider_account_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to check provider account sub-merchant references: {error}"
                ))
            })?;
            if sub_merchant_reference.is_some() {
                return Err(CommerceServiceError::conflict(
                    "provider account is referenced by sub-merchants; unbind them before deleting the account",
                ));
            }
            // Soft delete and its audit record commit together, so a removal can
            // never be missing from the trail.
            let mut transaction = self.pool.begin().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to begin provider account deletion: {error}"
                ))
            })?;
            let result = sqlx::query(
                r#"
                UPDATE commerce_payment_provider_account
                SET deleted_at = $1::timestamptz
                WHERE id = CAST($2 AS TEXT)
                  AND tenant_id = CAST($3 AS TEXT)
                  AND organization_id = CAST($4 AS TEXT)
                  AND deleted_at IS NULL
                "#,
            )
            .bind(current_timestamp_string())
            .bind(&provider_account_id)
            .bind(&scope.tenant_id)
            .bind(organization_id)
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to delete provider account: {error}"))
            })?;
            if result.rows_affected() == 0 {
                return Err(CommerceServiceError::not_found(
                    "provider account not found",
                ));
            }
            // The deletion and its audit record commit together.
            sdkwork_payment_repository_sqlx::record_admin_audit_event_in_transaction(
                &mut transaction,
                &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                    tenant_id: &scope.tenant_id,
                    organization_id: Some(organization_id),
                    actor_user_id: &actor.user_id,
                    action: "provider_account.delete",
                    resource_type: "provider_account",
                    resource_id: &provider_account_id,
                    request_no: actor.request_no.as_deref(),
                    detail: serde_json::json!({}),
                },
            )
            .await?;
            transaction.commit().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to commit provider account deletion: {error}"
                ))
            })?;
            Ok(())
        })
    }
    fn list_channels<'a>(
        &'a self,
        query: BackendChannelListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            // JOIN the bound provider account and payment method so the list
            // carries display-ready names (channel name, provider code/account
            // name, method key) instead of raw ids only.
            let mut sql = String::from(
                r#"
                SELECT c.id, c.channel_no, c.channel_name, c.provider_account_id, c.method_id,
                       c.scene_code, c.currency_code, c.country_code, c.status, c.priority,
                       a.provider_code, a.account_name AS provider_account_name,
                       m.method_key, m.display_name AS method_display_name,
                       CAST(c.created_at AS TEXT) AS created_at, CAST(c.updated_at AS TEXT) AS updated_at,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_channel c
                LEFT JOIN commerce_payment_provider_account a
                       ON a.id = c.provider_account_id AND a.tenant_id = c.tenant_id AND a.deleted_at IS NULL
                LEFT JOIN commerce_payment_method m
                       ON m.id = c.method_id AND m.tenant_id = c.tenant_id AND m.deleted_at IS NULL
                WHERE c.tenant_id = CAST($1 AS TEXT)
                  AND (c.organization_id = CAST($2 AS TEXT) OR (c.organization_id = '0' AND $2::text IS NULL))
                  AND c.deleted_at IS NULL
                "#,
            );
            let mut binds: Vec<String> = vec![
                scope.tenant_id.clone(),
                scope.organization_id.clone().unwrap_or_default(),
            ];
            if let Some(provider_code) = query
                .provider_code
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sql.push_str(" AND LOWER(a.provider_code) = LOWER(CAST($");
                sql.push_str(&(binds.len() + 1).to_string());
                sql.push_str(" AS TEXT))");
                binds.push(provider_code.to_owned());
            }
            if let Some(method_id) = query
                .method_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sql.push_str(" AND c.method_id = CAST($");
                sql.push_str(&(binds.len() + 1).to_string());
                sql.push_str(" AS TEXT)");
                binds.push(method_id.to_owned());
            }
            if let Some(scene_code) = query
                .scene_code
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sql.push_str(" AND c.scene_code = CAST($");
                sql.push_str(&(binds.len() + 1).to_string());
                sql.push_str(" AS TEXT)");
                binds.push(scene_code.to_owned());
            }
            if let Some(status) = query
                .status
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                sql.push_str(" AND c.status = CAST($");
                sql.push_str(&(binds.len() + 1).to_string());
                sql.push_str(" AS TEXT)");
                binds.push(status.to_owned());
            }
            sql.push_str(" ORDER BY c.priority ASC, c.created_at DESC, c.id DESC LIMIT $");
            sql.push_str(&(binds.len() + 1).to_string());
            sql.push_str(" OFFSET $");
            sql.push_str(&(binds.len() + 2).to_string());

            // SAFETY: audited dynamic SQL — the only interpolated fragments
            // are sequential `$N` placeholder numbers built from a counter;
            // every filter value is bound separately, so no user input can
            // reach the statement text.
            let mut query_builder = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            for bind in &binds {
                query_builder = query_builder.bind(bind);
            }
            let rows = query_builder
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to list channels: {error}"))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "id": pg_string(row, "id"),
                        "channelNo": pg_string(row, "channel_no"),
                        "channelName": pg_string(row, "channel_name"),
                        "providerAccountId": pg_string(row, "provider_account_id"),
                        "providerCode": pg_string(row, "provider_code"),
                        "providerAccountName": pg_string(row, "provider_account_name"),
                        "methodId": pg_string(row, "method_id"),
                        "methodKey": pg_string(row, "method_key"),
                        "methodDisplayName": pg_string(row, "method_display_name"),
                        "sceneCode": pg_string(row, "scene_code"),
                        "currencyCode": pg_string(row, "currency_code"),
                        "countryCode": pg_string(row, "country_code"),
                        "status": pg_string(row, "status"),
                        "priority": row.try_get::<i32,_>("priority").map(i64::from).unwrap_or(0),
                        "createdAt": pg_string(row, "created_at"),
                        "updatedAt": pg_string(row, "updated_at"),
                    })
                })
                .collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn upsert_channel<'a>(
        &'a self,
        payload: BackendPaymentChannelPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let organization_id = payload
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let id = payload.id.clone().unwrap_or_else(|| {
                stable_storage_id(&[
                    "payment-channel",
                    &payload.tenant_id,
                    organization_id,
                    &payload.channel_no,
                ])
            });
            let now = current_timestamp_string();
            // Platform rows persist the sentinel organization scope (`"0"`) so
            // tenant (personal) sessions never write NULL into the NOT NULL
            // `organization_id` column.
            if payload.id.is_some() {
                let owned = sqlx::query_scalar::<_, i64>(
                    "SELECT 1::bigint FROM commerce_payment_channel WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND organization_id = CAST($3 AS TEXT) AND deleted_at IS NULL LIMIT 1",
                )
                .bind(&id)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!(
                        "failed to authorize payment channel update: {error}"
                    ))
                })?;
                if owned.is_none() {
                    return Err(CommerceServiceError::not_found(
                        "payment channel was not found",
                    ));
                }
            }
            // `commerce_payment_channel.provider_code` is NOT NULL and the
            // channel API does not carry it; the channel inherits the code of
            // its bound provider account. The account lookup stays inside the
            // resolved organization scope, with platform configuration (`"0"`)
            // accepted only as the declared read-only payment configuration
            // tier for an organization login.
            let provider_code = sqlx::query_scalar::<_, String>(
                "SELECT provider_code FROM commerce_payment_provider_account WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND (organization_id = CAST($3 AS TEXT) OR (organization_id = '0' AND CAST($3 AS TEXT) <> '0')) AND deleted_at IS NULL",
            )
            .bind(&payload.provider_account_id)
            .bind(&payload.tenant_id)
            .bind(organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to resolve provider code for payment channel: {error}"
                ))
            })?
            .ok_or_else(|| {
                CommerceServiceError::not_found(
                    "payment provider account was not found for payment channel",
                )
            })?;
            let method_id = payload.method_id.trim();
            if !method_id.is_empty() {
                let method_owned = sqlx::query_scalar::<_, i64>(
                    "SELECT 1::bigint FROM commerce_payment_method WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND (organization_id = CAST($3 AS TEXT) OR (organization_id = '0' AND CAST($3 AS TEXT) <> '0')) AND deleted_at IS NULL LIMIT 1",
                )
                .bind(method_id)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!(
                        "failed to authorize payment channel method: {error}"
                    ))
                })?;
                if method_owned.is_none() {
                    return Err(CommerceServiceError::not_found(
                        "payment method was not found for payment channel",
                    ));
                }
            }
            let row = sqlx::query(
                r#"
                INSERT INTO commerce_payment_channel
                    (id, tenant_id, organization_id, channel_no, provider_code, provider_account_id, method_id, scene_code, currency_code, country_code, status, priority, created_at, updated_at)
                VALUES (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, CAST($6 AS TEXT), CAST($7 AS TEXT), $8, $9, $10, $11, $12, CAST($13 AS TIMESTAMPTZ), CAST($13 AS TIMESTAMPTZ))
                ON CONFLICT (tenant_id, (COALESCE(organization_id, '')), channel_no) WHERE deleted_at IS NULL DO UPDATE SET
                    provider_code = EXCLUDED.provider_code,
                    provider_account_id = EXCLUDED.provider_account_id,
                    method_id = EXCLUDED.method_id,
                    scene_code = EXCLUDED.scene_code,
                    currency_code = EXCLUDED.currency_code,
                    country_code = EXCLUDED.country_code,
                    status = EXCLUDED.status,
                    priority = EXCLUDED.priority,
                    updated_at = EXCLUDED.updated_at
                RETURNING id, channel_no, provider_code, provider_account_id, method_id, scene_code, currency_code, country_code, status, priority
                "#,
            )
            .bind(&id)
            .bind(&payload.tenant_id)
            .bind(organization_id)
            .bind(&payload.channel_no)
            .bind(&provider_code)
            .bind(&payload.provider_account_id)
            .bind(&payload.method_id)
            .bind(&payload.scene_code)
            .bind(&payload.currency_code)
            .bind(&payload.country_code)
            .bind(&payload.status)
            .bind(payload.priority)
            .bind(&now)
            .fetch_one(&self.pool)
            .await
            .map_err(|error| CommerceServiceError::storage(format!("failed to upsert channel: {error}")))?;
            Ok(serde_json::json!({
                "id": pg_string(&row, "id"),
                "channelNo": pg_string(&row, "channel_no"),
                "providerAccountId": pg_string(&row, "provider_account_id"),
                "methodId": pg_string(&row, "method_id"),
                "sceneCode": pg_string(&row, "scene_code"),
                "currencyCode": pg_string(&row, "currency_code"),
                "countryCode": pg_string(&row, "country_code"),
                "status": pg_string(&row, "status"),
                "priority": row.try_get::<i32,_>("priority").map(i64::from).unwrap_or(0),
            }))
        })
    }
    fn delete_channel<'a>(
        &'a self,
        scope: BackendTenantScope,
        channel_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()> {
        Box::pin(async move {
            // Authorize the target channel inside the resolved organization
            // scope before running any cross-row integrity checks by id.
            let organization_id = scope.resolved_organization_id()?.to_owned();
            let owned = sqlx::query_scalar::<_, i64>(
                "SELECT 1::bigint FROM commerce_payment_channel WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND organization_id = CAST($3 AS TEXT) AND deleted_at IS NULL LIMIT 1",
            )
            .bind(&channel_id)
            .bind(&scope.tenant_id)
            .bind(&organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to authorize payment channel delete: {error}"
                ))
            })?;
            if owned.is_none() {
                return Err(CommerceServiceError::not_found(
                    "payment channel was not found",
                ));
            }
            // A channel with live payments must stay resolvable: deleting it would
            // strand pending attempts (the payer's checkout can no longer resolve
            // the provider) and break reconciliation and refunds afterwards.
            let in_flight_reference = sqlx::query(
                r#"
                SELECT 1
                FROM commerce_payment_attempt
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($3 AS TEXT)
                  AND channel_id = CAST($2 AS TEXT)
                  AND status IN ('created', 'pending', 'processing')
                  AND deleted_at IS NULL
                LIMIT 1
                "#,
            )
            .bind(&scope.tenant_id)
            .bind(&channel_id)
            .bind(&organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to check channel in-flight payments: {error}"
                ))
            })?;
            if in_flight_reference.is_some() {
                return Err(CommerceServiceError::conflict(
                    "payment channel has in-flight payments; wait for them to settle or close them before deleting the channel",
                ));
            }
            let route_rule_reference = sqlx::query(
                r#"
                SELECT 1
                FROM commerce_payment_route_rule
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND organization_id = CAST($3 AS TEXT)
                  AND channel_id = CAST($2 AS TEXT)
                LIMIT 1
                "#,
            )
            .bind(&scope.tenant_id)
            .bind(&channel_id)
            .bind(&organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to check channel route-rule references: {error}"
                ))
            })?;
            if route_rule_reference.is_some() {
                return Err(CommerceServiceError::conflict(
                    "payment channel is referenced by route rules; unbind them before deleting the channel",
                ));
            }
            // The soft delete and its audit record commit together.
            let mut transaction = self.pool.begin().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to begin payment channel deletion: {error}"
                ))
            })?;
            let result = sqlx::query(
                r#"
                UPDATE commerce_payment_channel
                SET deleted_at = CAST($1 AS TIMESTAMPTZ)
                WHERE id = CAST($2 AS TEXT)
                  AND tenant_id = CAST($3 AS TEXT)
                  AND (organization_id = CAST($4 AS TEXT) OR (organization_id = '0' AND $4::text IS NULL))
                  AND deleted_at IS NULL
                "#,
            )
            .bind(current_timestamp_string())
            .bind(&channel_id)
            .bind(&scope.tenant_id)
            .bind(scope.organization_id.as_deref())
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to delete payment channel: {error}"))
            })?;
            if result.rows_affected() == 0 {
                return Err(CommerceServiceError::not_found(
                    "payment channel was not found",
                ));
            }
            sdkwork_payment_repository_sqlx::record_admin_audit_event_in_transaction(
                &mut transaction,
                &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                    tenant_id: &scope.tenant_id,
                    organization_id: scope.organization_id.as_deref(),
                    actor_user_id: &actor.user_id,
                    action: "payment_channel.delete",
                    resource_type: "payment_channel",
                    resource_id: &channel_id,
                    request_no: actor.request_no.as_deref(),
                    detail: serde_json::json!({}),
                },
            )
            .await?;
            transaction.commit().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to commit payment channel deletion: {error}"
                ))
            })?;
            Ok(())
        })
    }
    fn list_route_rules<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let status = optional_filter_bind(&query.status);
            let channel_id = optional_filter_bind(&query.channel_id);
            let q = optional_filter_bind(&query.q);
            // Placeholders: $1 tenant, $2 organization, filters from $3, then
            // LIMIT/OFFSET. Bind in that exact order or PostgreSQL rejects the
            // statement with a parameter-count mismatch.
            let mut next_index = 3usize;
            let mut where_extra = String::new();
            for (present, column) in [
                (status.is_some(), "status"),
                (channel_id.is_some(), "channel_id"),
            ] {
                if present {
                    let index = next_index;
                    next_index += 1;
                    where_extra.push_str(&format!(
                        " AND (${index}::text IS NULL OR {column} = CAST(${index} AS TEXT))"
                    ));
                }
            }
            if q.is_some() {
                let index = next_index;
                next_index += 1;
                where_extra.push_str(&format!(
                    " AND (rule_no ILIKE '%' || CAST(${index} AS TEXT) || '%' OR id ILIKE '%' || CAST(${index} AS TEXT) || '%')"
                ));
            }
            let sql = format!(
                r#"
                SELECT id, rule_no, priority, purchase_type, country_code, currency_code, client_platform,
                       CAST(amount_min AS BIGINT)::TEXT AS amount_min,
                       CAST(amount_max AS BIGINT)::TEXT AS amount_max,
                       user_segment, risk_level, channel_id, status, starts_at,
                       ends_at, CAST(created_at AS TEXT) AS created_at, CAST(updated_at AS TEXT) AS updated_at,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_route_rule
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND (organization_id = CAST($2 AS TEXT) OR (organization_id = '0' AND $2::text IS NULL))
                  AND deleted_at IS NULL{where_extra}
                {} LIMIT ${next_index} OFFSET ${offset_index}
                "#,
                filtered_order_clause(
                    query.sort.as_deref(),
                    &["priority", "created_at", "status"],
                    "priority ASC, created_at DESC, id DESC",
                ),
                next_index = next_index,
                offset_index = next_index + 1,
            );
            let mut statement = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(&scope.tenant_id)
                .bind(scope.organization_id.as_deref());
            for bind in [status, channel_id, q] {
                if bind.is_some() {
                    statement = statement.bind(bind);
                }
            }
            let rows = statement
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to list route rules: {error}"))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows.iter().map(map_route_rule_pg).collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn upsert_route_rule<'a>(
        &'a self,
        payload: BackendRouteRulePayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            // Platform rows persist the sentinel organization scope (`"0"`) so
            // tenant (personal) sessions never write NULL into the NOT NULL
            // `organization_id` column.
            let organization_id = payload
                .organization_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or("0");
            let id = payload.id.clone().unwrap_or_else(|| {
                stable_storage_id(&[
                    "payment-route-rule",
                    &payload.tenant_id,
                    organization_id,
                    &payload.rule_no,
                ])
            });
            let now = current_timestamp_string();
            // `ruleNo` is immutable and is not part of the update command, so an
            // update is addressed by id. Re-inserting the row through the
            // (tenant, organization, rule_no) upsert would target a rule_no that
            // does not exist yet and then collide on the primary key.
            let channel_owned = sqlx::query_scalar::<_, i64>(
                "SELECT 1::bigint FROM commerce_payment_channel WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND (organization_id = CAST($3 AS TEXT) OR (organization_id = '0' AND CAST($3 AS TEXT) <> '0')) AND deleted_at IS NULL LIMIT 1",
            )
            .bind(&payload.channel_id)
            .bind(&payload.tenant_id)
            .bind(organization_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to authorize payment route rule channel: {error}"
                ))
            })?;
            if channel_owned.is_none() {
                return Err(CommerceServiceError::not_found(
                    "payment channel was not found for payment route rule",
                ));
            }
            let row = if payload.id.is_some() {
                let row = sqlx::query(
                    r#"
                    UPDATE commerce_payment_route_rule SET
                        priority = $2,
                        purchase_type = $3,
                        country_code = $4,
                        currency_code = $5,
                        client_platform = $6,
                        amount_min = $7::bigint,
                        amount_max = $8::bigint,
                        user_segment = $9,
                        risk_level = $10,
                        channel_id = CAST($11 AS TEXT),
                        status = $12,
                        starts_at = CAST($13 AS TIMESTAMPTZ),
                        ends_at = CAST($14 AS TIMESTAMPTZ),
                        updated_at = CAST($15 AS TIMESTAMPTZ)
                    WHERE id = CAST($1 AS TEXT)
                      AND tenant_id = CAST($16 AS TEXT)
                      AND organization_id = COALESCE(CAST($17 AS TEXT), '0')
                      AND deleted_at IS NULL
                    RETURNING id, rule_no, priority, purchase_type, country_code, currency_code, client_platform,
                              CAST(amount_min AS BIGINT)::TEXT AS amount_min,
                              CAST(amount_max AS BIGINT)::TEXT AS amount_max,
                              user_segment, risk_level, channel_id, status, starts_at, ends_at
                    "#,
                )
                .bind(&id)
                .bind(payload.priority)
                .bind(payload.purchase_type.as_deref())
                .bind(payload.country_code.as_deref())
                .bind(payload.currency_code.as_deref())
                .bind(payload.client_platform.as_deref())
                .bind(payload.amount_min.as_deref())
                .bind(payload.amount_max.as_deref())
                .bind(payload.user_segment.as_deref())
                .bind(payload.risk_level.as_deref())
                .bind(&payload.channel_id)
                .bind(&payload.status)
                .bind(payload.starts_at.as_deref())
                .bind(payload.ends_at.as_deref())
                .bind(&now)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .fetch_optional(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to update route rule: {error}"))
                })?;
                row.ok_or_else(|| {
                    CommerceServiceError::not_found("payment route rule was not found")
                })?
            } else {
                sqlx::query(
                    r#"
                    INSERT INTO commerce_payment_route_rule
                        (id, tenant_id, organization_id, rule_no, priority, purchase_type, country_code, currency_code, client_platform, amount_min, amount_max, user_segment, risk_level, channel_id, status, starts_at, ends_at, created_at, updated_at)
                    VALUES (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, $6, $7, $8, $9, $10::bigint, $11::bigint, $12, $13, CAST($14 AS TEXT), $15, CAST($16 AS TIMESTAMPTZ), CAST($17 AS TIMESTAMPTZ), CAST($18 AS TIMESTAMPTZ), CAST($18 AS TIMESTAMPTZ))
                    ON CONFLICT (tenant_id, (COALESCE(organization_id, '')), rule_no) WHERE deleted_at IS NULL DO UPDATE SET
                        priority = EXCLUDED.priority,
                        purchase_type = EXCLUDED.purchase_type,
                        country_code = EXCLUDED.country_code,
                        currency_code = EXCLUDED.currency_code,
                        client_platform = EXCLUDED.client_platform,
                        amount_min = EXCLUDED.amount_min,
                        amount_max = EXCLUDED.amount_max,
                        user_segment = EXCLUDED.user_segment,
                        risk_level = EXCLUDED.risk_level,
                        channel_id = EXCLUDED.channel_id,
                        status = EXCLUDED.status,
                        starts_at = EXCLUDED.starts_at,
                        ends_at = EXCLUDED.ends_at,
                        updated_at = EXCLUDED.updated_at
                    RETURNING id, rule_no, priority, purchase_type, country_code, currency_code, client_platform,
                              CAST(amount_min AS BIGINT)::TEXT AS amount_min,
                              CAST(amount_max AS BIGINT)::TEXT AS amount_max,
                              user_segment, risk_level, channel_id, status, starts_at, ends_at
                    "#,
                )
                .bind(&id)
                .bind(&payload.tenant_id)
                .bind(organization_id)
                .bind(&payload.rule_no)
                .bind(payload.priority)
                .bind(payload.purchase_type.as_deref())
                .bind(payload.country_code.as_deref())
                .bind(payload.currency_code.as_deref())
                .bind(payload.client_platform.as_deref())
                .bind(payload.amount_min.as_deref())
                .bind(payload.amount_max.as_deref())
                .bind(payload.user_segment.as_deref())
                .bind(payload.risk_level.as_deref())
                .bind(&payload.channel_id)
                .bind(&payload.status)
                .bind(payload.starts_at.as_deref())
                .bind(payload.ends_at.as_deref())
                .bind(&now)
                .fetch_one(&self.pool)
                .await
                .map_err(|error| CommerceServiceError::storage(format!("failed to upsert route rule: {error}")))?
            };
            Ok(map_route_rule_pg(&row))
        })
    }
    fn delete_route_rule<'a>(
        &'a self,
        scope: BackendTenantScope,
        route_rule_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()> {
        Box::pin(async move {
            sqlx::query(
                "DELETE FROM commerce_payment_route_rule WHERE id = CAST($1 AS TEXT) AND tenant_id = CAST($2 AS TEXT) AND (organization_id = CAST($3 AS TEXT) OR (organization_id = '0' AND $3::text IS NULL))",
            )
                .bind(&route_rule_id)
                .bind(&scope.tenant_id)
                .bind(scope.organization_id.as_deref())
                .execute(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to delete route rule: {error}"))
                })?;
            Ok(())
        })
    }
    fn list_checkout_scene_policies<'a>(
        &'a self,
        scope: BackendTenantScope,
        limit: i64,
    ) -> CommerceBackendPaymentAdminFuture<'a, Vec<serde_json::Value>> {
        Box::pin(async move {
            let rows = sdkwork_payment_repository_sqlx::list_checkout_scene_policies_postgres(
                &self.pool,
                &scope.tenant_id,
                scope.organization_id.as_deref(),
                limit,
            )
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    serde_json::json!({
                        "id": row.id,
                        "scene": row.scene,
                        "appArchitecture": row.app_architecture,
                        "osFamily": row.os_family,
                        "paymentMethod": row.payment_method,
                        "productCode": row.product_code,
                        "status": row.status,
                        "priority": row.priority,
                    })
                })
                .collect())
        })
    }

    fn upsert_checkout_scene_policy<'a>(
        &'a self,
        scope: BackendTenantScope,
        request: UpsertCheckoutScenePolicyRequest,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let mut transaction = self.pool.begin().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to begin checkout scene policy transaction: {error}"
                ))
            })?;
            let row = sdkwork_payment_repository_sqlx::upsert_checkout_scene_policy_in_transaction(
                &mut transaction,
                &sdkwork_payment_repository_sqlx::UpsertCheckoutScenePolicyCommand {
                    id: &request.id,
                    tenant_id: &scope.tenant_id,
                    organization_id: scope.organization_id.as_deref(),
                    scene: &request.scene,
                    app_architecture: &request.app_architecture,
                    os_family: &request.os_family,
                    payment_method: &request.payment_method,
                    product_code: &request.product_code,
                    status: &request.status,
                    priority: request.priority,
                },
            )
            .await?;
            sdkwork_payment_repository_sqlx::record_admin_audit_event_in_transaction(
                &mut transaction,
                &sdkwork_payment_repository_sqlx::AdminAuditEvent {
                    tenant_id: &scope.tenant_id,
                    organization_id: scope.organization_id.as_deref(),
                    actor_user_id: &request.actor_user_id,
                    action: "payment_checkout_scene_policy.upsert",
                    resource_type: "checkout_scene_policy",
                    resource_id: &row.id,
                    request_no: request.request_no.as_deref(),
                    detail: serde_json::json!({
                        "scene": row.scene,
                        "appArchitecture": row.app_architecture,
                        "osFamily": row.os_family,
                        "paymentMethod": row.payment_method,
                        "productCode": row.product_code,
                        "status": row.status,
                    }),
                },
            )
            .await?;
            transaction.commit().await.map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to commit checkout scene policy: {error}"
                ))
            })?;
            Ok(serde_json::json!({
                "id": row.id,
                "scene": row.scene,
                "appArchitecture": row.app_architecture,
                "osFamily": row.os_family,
                "paymentMethod": row.payment_method,
                "productCode": row.product_code,
                "status": row.status,
                "priority": row.priority,
            }))
        })
    }
    fn resolve_checkout_scene_policy<'a>(
        &'a self,
        scope: BackendTenantScope,
        query: CheckoutSceneQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let resolved =
                sdkwork_payment_repository_sqlx::resolve_checkout_scene_product_postgres(
                    &self.pool,
                    &scope.tenant_id,
                    scope.organization_id.as_deref(),
                    &query.scene,
                    &query.app_architecture,
                    &query.os_family,
                    &query.payment_method,
                )
                .await?;
            Ok(match resolved {
                Some(product) => serde_json::json!({
                    "configured": true,
                    "productCode": product.product_code,
                    "matchedScope": product.matched_scope,
                }),
                // An unconfigured context is reported as such instead of guessing a
                // product: the caller decides whether the fallback is acceptable.
                None => serde_json::json!({
                    "configured": false,
                    "productCode": serde_json::Value::Null,
                    "matchedScope": serde_json::Value::Null,
                }),
            })
        })
    }
    fn list_audit_events<'a>(
        &'a self,
        query: BackendTenantListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let limit = query.limit.clamp(1, 200);
            let items = sdkwork_payment_repository_sqlx::list_admin_audit_events_postgres(
                &self.pool,
                &query.scope.tenant_id,
                query.scope.organization_id.as_deref(),
                limit,
            )
            .await?;
            let total_items = sdkwork_payment_repository_sqlx::count_admin_audit_events_postgres(
                &self.pool,
                &query.scope.tenant_id,
                query.scope.organization_id.as_deref(),
            )
            .await?;
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn list_notify_domains<'a>(
        &'a self,
        query: BackendTenantListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let page = sdkwork_payment_repository_sqlx::list_notify_domains_postgres(
                &self.pool,
                &scope.tenant_id,
                scope.organization_id.as_deref(),
                query.offset,
                query.limit,
            )
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!("failed to list notify domains: {error:?}"))
            })?;
            let items = page
                .items
                .into_iter()
                .map(|domain| serde_json::to_value(domain).unwrap_or(serde_json::Value::Null))
                .collect::<Vec<_>>();
            Ok(BackendJsonListPage {
                total_items: page.total_items,
                items,
            })
        })
    }
    fn upsert_notify_domain<'a>(
        &'a self,
        payload: BackendNotifyDomainPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let command = sdkwork_payment_repository_sqlx::UpsertNotifyDomainCommand {
                tenant_id: payload.tenant_id,
                organization_id: payload.organization_id,
                id: payload.id,
                protocol: payload.protocol.unwrap_or_else(|| "https".to_owned()),
                hostname: payload.hostname.unwrap_or_default(),
                port: payload.port,
                is_default: payload.is_default,
                status: payload.status,
                sort_order: payload.sort_order,
                request_no: payload.request_no,
                idempotency_key: payload.idempotency_key,
            };
            let domain =
                sdkwork_payment_repository_sqlx::upsert_notify_domain_postgres(&self.pool, command)
                    // Propagate the typed error: a validation failure must stay
                    // a 400 and a conflict a 409, not collapse into a 500.
                    .await?;
            serde_json::to_value(domain).map_err(|error| {
                CommerceServiceError::storage(format!("notify domain json: {error:?}"))
            })
        })
    }
    fn delete_notify_domain<'a>(
        &'a self,
        scope: BackendTenantScope,
        domain_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, ()> {
        Box::pin(async move {
            let organization_id = scope.resolved_organization_id()?.to_owned();
            sdkwork_payment_repository_sqlx::delete_notify_domain_postgres(
                &self.pool,
                &scope.tenant_id,
                &organization_id,
                &domain_id,
            )
            .await
        })
    }
    fn retrieve_payment_domain_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            // The admin surface must see an inactive row too; checkout uses the
            // active-only resolver separately.
            let setting =
                sdkwork_payment_repository_sqlx::load_payment_domain_setting_for_admin_postgres(
                    &self.pool,
                    &scope.tenant_id,
                    scope.organization_id.as_deref(),
                )
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to load payment domain setting: {error:?}"
                ))
            })?
            .unwrap_or_else(sdkwork_payment_repository_sqlx::default_payment_domain_setting_view);
            serde_json::to_value(setting).map_err(|error| {
                CommerceServiceError::storage(format!("payment domain setting json: {error:?}"))
            })
        })
    }
    fn upsert_payment_domain_setting<'a>(
        &'a self,
        payload: BackendPaymentDomainSettingPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let command = sdkwork_payment_repository_sqlx::UpsertPaymentDomainSettingCommand {
                tenant_id: payload.tenant_id,
                organization_id: payload.organization_id,
                id: payload.id,
                h5_protocol: payload.h5_protocol.unwrap_or_else(|| "https".to_owned()),
                h5_hostname: payload.h5_hostname.unwrap_or_default(),
                h5_port: payload.h5_port,
                h5_status: payload.h5_status.unwrap_or_else(|| "active".to_owned()),
                request_no: payload.request_no,
                idempotency_key: payload.idempotency_key,
            };
            let setting = sdkwork_payment_repository_sqlx::upsert_payment_domain_setting_postgres(
                &self.pool, command,
            )
            .await?;
            serde_json::to_value(setting).map_err(|error| {
                CommerceServiceError::storage(format!("payment domain setting json: {error:?}"))
            })
        })
    }
    fn retrieve_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let view = sdkwork_payment_repository_sqlx::retrieve_cashier_token_setting_postgres(
                &self.pool,
                &scope.tenant_id,
            )
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to load cashier token setting: {error:?}"
                ))
            })?;
            serde_json::to_value(view).map_err(|error| {
                CommerceServiceError::storage(format!("cashier token setting json: {error:?}"))
            })
        })
    }
    fn update_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
        enabled: bool,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let view = sdkwork_payment_repository_sqlx::update_cashier_token_enabled_postgres(
                &self.pool,
                &scope.tenant_id,
                enabled,
            )
            .await?;
            serde_json::to_value(view).map_err(|error| {
                CommerceServiceError::storage(format!(
                    "cashier token setting update json: {error:?}"
                ))
            })
        })
    }
    fn rotate_cashier_token_setting<'a>(
        &'a self,
        scope: BackendTenantScope,
        rotated_by: String,
        expected_epoch: Option<i64>,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let view = sdkwork_payment_repository_sqlx::rotate_cashier_token_secret_postgres(
                &self.pool,
                &scope.tenant_id,
                &rotated_by,
                expected_epoch,
            )
            // A stale `expectedEpoch` is a conflict; keep it a 409 instead of
            // turning the concurrent-rotation signal into a generic 500.
            .await?;
            serde_json::to_value(view).map_err(|error| {
                CommerceServiceError::storage(format!(
                    "cashier token setting rotation json: {error:?}"
                ))
            })
        })
    }
    fn reveal_cashier_token_secret<'a>(
        &'a self,
        scope: BackendTenantScope,
        revealed_by: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let revealed = sdkwork_payment_repository_sqlx::reveal_cashier_token_secret_postgres(
                &self.pool,
                &scope.tenant_id,
            )
            .await
            .map_err(|error| {
                CommerceServiceError::storage(format!(
                    "failed to reveal cashier token signing secret: {error:?}"
                ))
            })?;
            // Audit the reveal itself: reading a signing key is a privileged act,
            // and the operator id is the only durable trace of who did it.
            tracing::info!(
                tenant_id = %scope.tenant_id,
                revealed_by = %revealed_by.trim(),
                stored = revealed.is_some(),
                "revealed a cashier token signing secret"
            );
            Ok(match revealed {
                Some(value) => serde_json::json!({
                    "tenantId": value.tenant_id,
                    // The epoch is an int64 wire field: serialize it as a decimal
                    // string so the generated TypeScript SDK keeps it exact
                    // (API_SPEC §13.6).
                    "keyEpoch": value.key_epoch.to_string(),
                    "key": value.secret,
                    "source": value.source.as_str(),
                }),
                None => serde_json::json!({
                    "tenantId": scope.tenant_id,
                    "keyEpoch": null,
                    "key": null,
                    // No signing key is stored. The deployment secret is only the
                    // key-encryption key, never a signing-key fallback.
                    "source": "default",
                }),
            })
        })
    }
    fn set_cashier_token_secret<'a>(
        &'a self,
        scope: BackendTenantScope,
        secret: String,
        rotated_by: String,
        expected_epoch: Option<i64>,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let view = sdkwork_payment_repository_sqlx::set_cashier_token_secret_postgres(
                &self.pool,
                &scope.tenant_id,
                &secret,
                &rotated_by,
                expected_epoch,
            )
            .await?;
            serde_json::to_value(view).map_err(|error| {
                CommerceServiceError::storage(format!(
                    "cashier token setting secret json: {error:?}"
                ))
            })
        })
    }
    fn list_attempts<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let status = optional_filter_bind(&query.status);
            let provider_code = optional_filter_bind(&query.provider_code);
            let payment_intent_id = optional_filter_bind(&query.payment_intent_id);
            let q = optional_filter_bind(&query.q);
            // Placeholders: $1 tenant, $2 organization, filters from $3, then
            // LIMIT/OFFSET. Bind in that exact order or PostgreSQL rejects the
            // statement with a parameter-count mismatch.
            let mut next_index = 3usize;
            let mut where_extra = String::new();
            for (present, column) in [
                (status.is_some(), "status"),
                (provider_code.is_some(), "provider_code"),
                (payment_intent_id.is_some(), "payment_intent_id"),
            ] {
                if present {
                    let index = next_index;
                    next_index += 1;
                    where_extra.push_str(&format!(
                        " AND (${index}::text IS NULL OR {column} = CAST(${index} AS TEXT))"
                    ));
                }
            }
            // Free-text q matches the merchant-facing keys.
            if q.is_some() {
                let index = next_index;
                next_index += 1;
                where_extra.push_str(&format!(
                    " AND (id ILIKE '%' || CAST(${index} AS TEXT) || '%' OR out_trade_no ILIKE '%' || CAST(${index} AS TEXT) || '%' OR provider_transaction_id ILIKE '%' || CAST(${index} AS TEXT) || '%')"
                ));
            }
            let sql = format!(
                r#"
                SELECT id, payment_intent_id, attempt_no, provider_code, channel_id,
                       CAST(amount AS BIGINT)::TEXT AS amount, currency_code,
                       status, provider_transaction_id, created_at, COUNT(*) OVER() AS total_count
                FROM commerce_payment_attempt
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND (organization_id = CAST($2 AS TEXT) OR (organization_id = '0' AND $2::text IS NULL))
                  AND deleted_at IS NULL{where_extra}
                {} LIMIT ${next_index} OFFSET ${offset_index}
                "#,
                filtered_order_clause(
                    query.sort.as_deref(),
                    &["created_at", "status", "provider_code"],
                    "created_at DESC, id DESC"
                ),
                next_index = next_index,
                offset_index = next_index + 1,
            );
            // The dynamic fragments come only from const column whitelists
            // and the filtered_order_clause whitelist; every value binds.
            let mut statement = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(&scope.tenant_id)
                .bind(scope.organization_id.as_deref());
            for bind in [status, provider_code, payment_intent_id, q] {
                if bind.is_some() {
                    statement = statement.bind(bind);
                }
            }
            let rows = statement
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to list attempts: {error}"))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows.iter().map(map_attempt_pg).collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn list_webhook_events<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let status = optional_filter_bind(&query.status);
            let provider_code = optional_filter_bind(&query.provider_code);
            let event_type = optional_filter_bind(&query.event_type);
            let q = optional_filter_bind(&query.q);
            // Placeholders: $1 tenant, $2 organization, filters from $3, then
            // LIMIT/OFFSET. Bind in that exact order or PostgreSQL rejects the
            // statement with a parameter-count mismatch.
            let mut next_index = 3usize;
            let mut where_extra = String::new();
            for (present, column) in [
                (status.is_some(), "status"),
                (provider_code.is_some(), "provider_code"),
                (event_type.is_some(), "event_type"),
            ] {
                if present {
                    let index = next_index;
                    next_index += 1;
                    where_extra.push_str(&format!(
                        " AND (${index}::text IS NULL OR {column} = CAST(${index} AS TEXT))"
                    ));
                }
            }
            if q.is_some() {
                let index = next_index;
                next_index += 1;
                where_extra.push_str(&format!(
                    " AND (event_id ILIKE '%' || CAST(${index} AS TEXT) || '%' OR provider_code ILIKE '%' || CAST(${index} AS TEXT) || '%')"
                ));
            }
            let sql = format!(
                r#"
                SELECT id, event_id, provider_code, event_type, status, received_at, processed_at, retries,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_webhook_event
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND (organization_id = CAST($2 AS TEXT) OR (organization_id = '0' AND $2::text IS NULL)){where_extra}
                {} LIMIT ${next_index} OFFSET ${offset_index}
                "#,
                filtered_order_clause(
                    query.sort.as_deref(),
                    &["received_at", "status", "provider_code"],
                    "received_at DESC, id DESC"
                ),
                next_index = next_index,
                offset_index = next_index + 1,
            );
            // The dynamic fragments come only from const column whitelists
            // and the filtered_order_clause whitelist; every value binds.
            let mut statement = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(&scope.tenant_id)
                .bind(scope.organization_id.as_deref());
            for bind in [status, provider_code, event_type, q] {
                if bind.is_some() {
                    statement = statement.bind(bind);
                }
            }
            let rows = statement
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!("failed to list webhook events: {error}"))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows.iter().map(map_webhook_event_pg).collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn replay_webhook_event<'a>(
        &'a self,
        scope: BackendTenantScope,
        event_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, WebhookReplayResult> {
        Box::pin(async move {
            use sdkwork_payment_repository_sqlx::{
                replay_stored_webhook_event_postgres, StoredWebhookReplayResult,
                WebhookStoredReplayScope,
            };
            let replay_scope = WebhookStoredReplayScope {
                tenant_id: scope.tenant_id,
                organization_id: scope.organization_id,
            };
            match replay_stored_webhook_event_postgres(&self.pool, replay_scope, event_id).await? {
                StoredWebhookReplayResult::Applied { webhook_event, .. } => {
                    Ok(WebhookReplayResult::Queued(webhook_event.to_json()))
                }
                StoredWebhookReplayResult::NotFound => Ok(WebhookReplayResult::NotFound),
                StoredWebhookReplayResult::LimitExceeded { current_retries } => {
                    Ok(WebhookReplayResult::LimitExceeded { current_retries })
                }
            }
        })
    }
    fn list_reconciliation_runs<'a>(
        &'a self,
        query: BackendFilteredListQuery,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendJsonListPage> {
        Box::pin(async move {
            let scope = query.scope;
            let status = optional_filter_bind(&query.status);
            let provider_code = optional_filter_bind(&query.provider_code);
            let provider_account_id = optional_filter_bind(&query.provider_account_id);
            let q = optional_filter_bind(&query.q);
            // Placeholders: $1 tenant, $2 organization, filters from $3, then
            // LIMIT/OFFSET. Bind in that exact order or PostgreSQL rejects the
            // statement with a parameter-count mismatch.
            let mut next_index = 3usize;
            let mut where_extra = String::new();
            for (present, column) in [
                (status.is_some(), "status"),
                (provider_code.is_some(), "provider_code"),
                (provider_account_id.is_some(), "provider_account_id"),
            ] {
                if present {
                    let index = next_index;
                    next_index += 1;
                    where_extra.push_str(&format!(
                        " AND (${index}::text IS NULL OR {column} = CAST(${index} AS TEXT))"
                    ));
                }
            }
            if q.is_some() {
                let index = next_index;
                next_index += 1;
                where_extra.push_str(&format!(
                    " AND (run_no ILIKE '%' || CAST(${index} AS TEXT) || '%' OR id ILIKE '%' || CAST(${index} AS TEXT) || '%')"
                ));
            }
            let sql = format!(
                r#"
                SELECT id, run_no, provider_code, provider_account_id, reconciliation_type, period_start,
                       period_end, status, matched_count, mismatched_count, unmatched_count,
                       CAST(COALESCE(total_difference_amount, 0) AS BIGINT)::TEXT AS total_difference_amount,
                       currency_code, started_at, finished_at, failure_reason, created_at,
                       COUNT(*) OVER() AS total_count
                FROM commerce_payment_reconciliation_run
                WHERE tenant_id = CAST($1 AS TEXT)
                  AND (organization_id = CAST($2 AS TEXT) OR (organization_id = '0' AND $2::text IS NULL))
                  AND deleted_at IS NULL{where_extra}
                {} LIMIT ${next_index} OFFSET ${offset_index}
                "#,
                filtered_order_clause(
                    query.sort.as_deref(),
                    &["created_at", "status", "provider_code"],
                    "created_at DESC, id DESC"
                ),
                next_index = next_index,
                offset_index = next_index + 1,
            );
            let mut statement = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(&scope.tenant_id)
                .bind(scope.organization_id.as_deref());
            for bind in [status, provider_code, provider_account_id, q] {
                if bind.is_some() {
                    statement = statement.bind(bind);
                }
            }
            let rows = statement
                .bind(query.limit)
                .bind(query.offset)
                .fetch_all(&self.pool)
                .await
                .map_err(|error| {
                    CommerceServiceError::storage(format!(
                        "failed to list reconciliation runs: {error}"
                    ))
                })?;
            let total_items = pg_total_count(&rows);
            let items = rows.iter().map(map_reconciliation_run_pg).collect();
            Ok(BackendJsonListPage { items, total_items })
        })
    }
    fn create_reconciliation_run<'a>(
        &'a self,
        payload: BackendReconciliationRunPayload,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let now = current_timestamp_string();
            let id = stable_storage_id(&[
                "reconciliation-run",
                &payload.tenant_id,
                &payload.provider_account_id,
                &payload.period_start,
            ]);
            let run_no =
                stable_storage_id(&["recon", &payload.provider_code, &payload.period_start]);
            let row = sqlx::query(
                "INSERT INTO commerce_payment_reconciliation_run (id, tenant_id, organization_id, run_no, provider_code, provider_account_id, reconciliation_type, period_start, period_end, status, matched_count, mismatched_count, unmatched_count, total_difference_amount, currency_code, request_no, idempotency_key, created_at, updated_at) VALUES (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, CAST($6 AS TEXT), $7, CAST($8 AS TIMESTAMPTZ), CAST($9 AS TIMESTAMPTZ), 'queued', 0, 0, 0, '0', $10, $11, $12, CAST($13 AS TIMESTAMPTZ), CAST($13 AS TIMESTAMPTZ)) RETURNING id, run_no, provider_code, provider_account_id, reconciliation_type, period_start, period_end, status, matched_count, mismatched_count, currency_code, created_at",
            )
            .bind(&id)
            .bind(&payload.tenant_id)
            .bind(
                payload
                    .organization_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("0"),
            )
            .bind(&run_no)
            .bind(&payload.provider_code)
            .bind(&payload.provider_account_id)
            .bind(&payload.reconciliation_type)
            .bind(&payload.period_start)
            .bind(&payload.period_end)
            .bind(&payload.currency_code)
            .bind(&payload.request_no)
            .bind(&payload.idempotency_key)
            .bind(&now)
            .fetch_one(&self.pool)
            .await
            .map_err(|error| CommerceServiceError::storage(format!("failed to create reconciliation run: {error}")))?;
            Ok(map_reconciliation_run_pg(&row))
        })
    }
    fn retrieve_reconciliation_run<'a>(
        &'a self,
        scope: BackendTenantScope,
        run_id: String,
    ) -> CommerceBackendPaymentAdminFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let run = load_reconciliation_run_postgres(
                &self.pool,
                &scope.tenant_id,
                scope.organization_id.as_deref(),
                &run_id,
            )
            .await?
            .ok_or_else(|| {
                CommerceServiceError::not_found("payment reconciliation run was not found")
            })?;
            let mismatches = list_reconciliation_mismatches_postgres(
                &self.pool,
                &scope.tenant_id,
                scope.organization_id.as_deref(),
                &run_id,
            )
            .await?;
            Ok(reconciliation_run_detail_json(&run, &mismatches))
        })
    }
    fn execute_reconciliation_run<'a>(
        &'a self,
        scope: BackendTenantScope,
        run_id: String,
        actor: BackendAdminActor,
    ) -> CommerceBackendPaymentAdminFuture<'a, BackendReconciliationExecutionOutcome> {
        Box::pin(async move {
            let claimed = match claim_reconciliation_run_postgres(
                &self.pool,
                &scope.tenant_id,
                scope.organization_id.as_deref(),
                &run_id,
                RECONCILIATION_RUN_STALE_AFTER_SECONDS,
            )
            .await?
            {
                ReconciliationClaimOutcome::Claimed(claimed) => claimed,
                ReconciliationClaimOutcome::NotFound => {
                    return Err(CommerceServiceError::not_found(
                        "payment reconciliation run was not found",
                    ));
                }
                ReconciliationClaimOutcome::AlreadyRunning => {
                    return Err(CommerceServiceError::conflict(
                        "payment reconciliation run is already executing",
                    ));
                }
                ReconciliationClaimOutcome::NotExecutable { status } => {
                    return Err(CommerceServiceError::conflict(format!(
                        "payment reconciliation run is {status} and cannot be executed"
                    )));
                }
            };
            // The attempt set is pinned to the historical provider account when
            // the run recorded one. An account that no longer resolves fails
            // closed: reconciling under the wrong merchant would compare the
            // local ledger against another merchant's trades.
            let account_id = claimed
                .provider_account_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let account = match account_id {
                Some(account_id) => {
                    load_provider_account_for_existing_payment_postgres(
                        &self.pool,
                        &claimed.tenant_id,
                        claimed.organization_id.as_deref(),
                        account_id,
                    )
                    .await?
                }
                None => None,
            };
            if account_id.is_some() && account.is_none() {
                let reason = format!(
                    "payment provider account {} is no longer resolvable for this run",
                    account_id.unwrap_or_default()
                );
                return self
                    .fail_claimed_reconciliation_run(&claimed, &reason, &actor)
                    .await;
            }
            let registry = provider_registry_for_account(
                &self.credentials,
                account.map(|record| provider_account_binding(&record)),
            );
            let source = PostgresReconciliationAttemptSource::new(self.pool.clone(), &claimed);
            let probe = ProviderPaymentReconciliationProbe {
                registry,
                pool: self.pool.clone(),
                credentials: self.credentials.clone(),
                tenant_id: claimed.tenant_id.clone(),
                organization_id: claimed.organization_id.clone(),
            };
            let execution =
                execute_reconciliation(&source, &probe, ReconciliationLimits::default()).await;
            let status = execution.status();
            let audit = sdkwork_payment_repository_sqlx::AdminAuditEvent {
                tenant_id: &claimed.tenant_id,
                organization_id: claimed.organization_id.as_deref(),
                actor_user_id: &actor.user_id,
                action: "reconciliation_run.execute",
                resource_type: "reconciliation_run",
                resource_id: &claimed.id,
                request_no: actor.request_no.as_deref(),
                detail: serde_json::json!({
                    "runNo": claimed.run_no.clone(),
                    "providerCode": claimed.provider_code.clone(),
                    "providerAccountId": claimed.provider_account_id.clone(),
                    "status": status.as_str(),
                    "matchedCount": execution.matched_count,
                    "mismatchedCount": execution.mismatched_count,
                    "unmatchedCount": execution.unmatched_count,
                    "totalDifferenceAmount": execution.total_difference_amount_minor.to_string(),
                    "failureReason": execution.failure_reason(),
                }),
            };
            finalize_reconciliation_run_postgres(&self.pool, &claimed, &execution, Some(&audit))
                .await?;
            Ok(reconciliation_execution_outcome(
                &claimed.id,
                status,
                &execution,
            ))
        })
    }
}

impl PostgresBackendPaymentAdminStore {
    /// Finalizes a claimed run as failed before any provider comparison, with
    /// the same audit record a completed execution writes.
    async fn fail_claimed_reconciliation_run(
        &self,
        claimed: &ClaimedReconciliationRun,
        reason: &str,
        actor: &BackendAdminActor,
    ) -> Result<BackendReconciliationExecutionOutcome, CommerceServiceError> {
        let bounded = sdkwork_payment_service::bounded_failure_reason(reason);
        let audit = sdkwork_payment_repository_sqlx::AdminAuditEvent {
            tenant_id: &claimed.tenant_id,
            organization_id: claimed.organization_id.as_deref(),
            actor_user_id: &actor.user_id,
            action: "reconciliation_run.execute",
            resource_type: "reconciliation_run",
            resource_id: &claimed.id,
            request_no: actor.request_no.as_deref(),
            detail: serde_json::json!({
                "runNo": claimed.run_no.clone(),
                "providerCode": claimed.provider_code.clone(),
                "providerAccountId": claimed.provider_account_id.clone(),
                "status": "failed",
                "failureReason": &bounded,
            }),
        };
        fail_reconciliation_run_postgres(&self.pool, claimed, &bounded, Some(&audit)).await?;
        Ok(BackendReconciliationExecutionOutcome {
            run_id: claimed.id.clone(),
            status: "failed".to_owned(),
            failure_reason: Some(bounded),
            ..BackendReconciliationExecutionOutcome::default()
        })
    }
}

/// Provider lookup adapter for the bounded reconciliation executor.
///
/// It reuses the shipped payment-intent query the refund/compensation paths
/// already drive (`query_provider_payment_intent`), so reconciliation never
/// invents a provider HTTP surface of its own. The run's historical provider
/// account credentials are merged into the registry before the call.
struct ProviderPaymentReconciliationProbe {
    registry: PaymentProviderRegistry,
    pool: PgPool,
    credentials: ProviderCredentialBundle,
    tenant_id: String,
    organization_id: Option<String>,
}

impl ReconciliationProviderPort for ProviderPaymentReconciliationProbe {
    fn query_payment<'a>(
        &'a self,
        attempt: &'a ReconciliationAttempt,
    ) -> ReconciliationFuture<'a, Option<ProviderPaymentFacts>> {
        Box::pin(async move {
            let provider_code = normalize_provider_code(&attempt.provider_code);
            // The local sandbox has no remote trade, so there is no provider
            // fact to compare. Reporting the local row as "matched" would prove
            // only local consistency, so the run fails honestly instead.
            if provider_code.is_empty() || provider_code == "sandbox" {
                return Err(ReconciliationError::new(
                    "provider has no remote settlement state to reconcile",
                ));
            }
           let mut registry = self.registry.clone();
           if provider_code == "wechat_pay" {
               if let Some(provider_app_id) = attempt.provider_app_id.as_deref() {
                   if let Some(provider_account_id) = attempt.provider_account_id.as_deref() {
                       let account = load_provider_account_for_existing_payment_postgres(
                           &self.pool,
                           &self.tenant_id,
                           self.organization_id.as_deref(),
                           provider_account_id,
                       )
                       .await
                       .map_err(|error| ReconciliationError::new(error.message().to_string()))?;
                       match account {
                           Some(mut record) => {
                               apply_provider_app_id_snapshot(
                                   &mut record,
                                   &provider_code,
                                   Some(provider_app_id),
                               )
                               .map_err(|error| {
                                   ReconciliationError::new(error.message().to_string())
                               })?;
                               registry = provider_registry_for_account(
                                   &self.credentials,
                                   Some(provider_account_binding(&record)),
                               );
                           }
                           None => {
                               return Err(ReconciliationError::new(
                                   "payment attempt provider account is unavailable",
                               ));
                           }
                       }
                   }
               }
           }
           let query = query_provider_payment_intent(
               &registry,
                &attempt.provider_code,
                &attempt.out_trade_no,
                attempt.provider_transaction_id.as_deref(),
            )
            .await
            .map_err(|error| ReconciliationError::new(error.message().to_string()))?;
            let Some(query) = query else {
                return Ok(None);
            };
            let status = match query.state {
                ProviderPaymentQueryState::Pending => ProviderPaymentStatus::Pending,
                ProviderPaymentQueryState::Succeeded => ProviderPaymentStatus::Succeeded,
                ProviderPaymentQueryState::Failed => ProviderPaymentStatus::Failed,
                ProviderPaymentQueryState::Canceled => ProviderPaymentStatus::Canceled,
            };
            Ok(Some(ProviderPaymentFacts {
                status,
                amount_minor: query.amount_minor,
                currency_code: query.currency,
            }))
        })
    }
}

fn reconciliation_execution_outcome(
    run_id: &str,
    status: ReconciliationRunStatus,
    execution: &ReconciliationExecution,
) -> BackendReconciliationExecutionOutcome {
    BackendReconciliationExecutionOutcome {
        run_id: run_id.to_owned(),
        status: status.as_str().to_owned(),
        matched_count: i64::try_from(execution.matched_count).unwrap_or(i64::MAX),
        mismatched_count: i64::try_from(execution.mismatched_count).unwrap_or(i64::MAX),
        unmatched_count: i64::try_from(execution.unmatched_count).unwrap_or(i64::MAX),
        total_difference_amount: execution.total_difference_amount_minor.to_string(),
        failure_reason: execution.failure_reason(),
    }
}

fn reconciliation_run_detail_json(
    run: &ReconciliationRunRecord,
    mismatches: &[ReconciliationMismatchRecord],
) -> serde_json::Value {
    let mut value = reconciliation_run_record_json(run);
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "mismatches".to_owned(),
            serde_json::json!(mismatches
                .iter()
                .map(reconciliation_mismatch_json)
                .collect::<Vec<_>>()),
        );
    }
    value
}

fn reconciliation_run_record_json(run: &ReconciliationRunRecord) -> serde_json::Value {
    serde_json::json!({
        "id": run.id,
        "runNo": run.run_no,
        "providerCode": run.provider_code,
        // The list projection has always emitted an empty string for an
        // absent account; keep the detail projection shape identical.
        "providerAccountId": run.provider_account_id.clone().unwrap_or_default(),
        "reconciliationType": run.reconciliation_type,
        "periodStart": run.period_start,
        "periodEnd": run.period_end,
        "status": run.status,
        "matchedCount": run.matched_count,
        "mismatchedCount": run.mismatched_count,
        "unmatchedCount": run.unmatched_count,
        "totalDifferenceAmount": run.total_difference_amount,
        "currencyCode": run.currency_code,
        "startedAt": run.started_at,
        "finishedAt": run.finished_at,
        "failureReason": run.failure_reason,
        "createdAt": run.created_at,
    })
}

fn reconciliation_mismatch_json(mismatch: &ReconciliationMismatchRecord) -> serde_json::Value {
    serde_json::json!({
        "id": mismatch.id,
        "runId": mismatch.run_id,
        "paymentIntentId": mismatch.payment_intent_id,
        "paymentAttemptId": mismatch.payment_attempt_id,
        "providerCode": mismatch.provider_code,
        "providerTransactionId": mismatch.provider_transaction_id,
        "outTradeNo": mismatch.out_trade_no,
        "mismatchKind": mismatch.mismatch_kind,
        "localStatus": mismatch.local_status,
        "providerStatus": mismatch.provider_status,
        "localAmount": mismatch.local_amount,
        "providerAmount": mismatch.provider_amount,
        "currencyCode": mismatch.currency_code,
        "createdAt": mismatch.created_at,
    })
}

pub fn backend_payment_admin_router_with_postgres_pool(pool: PgPool) -> Router {
    build_backend_payment_admin_router(Arc::new(PostgresBackendPaymentAdminStore::new(pool)))
}
pub fn build_backend_payment_admin_router(
    store: Arc<dyn CommerceBackendPaymentAdminStore>,
) -> Router {
    Router::new()
        .route(
            "/backend/v3/api/payments/methods",
            get(list_methods).post(create_method),
        )
        .route(
            "/backend/v3/api/payments/methods/{methodKey}",
            patch(update_method),
        )
        .route(
            "/backend/v3/api/payments/provider_accounts",
            get(list_provider_accounts).post(create_provider_account),
        )
        .route(
            "/backend/v3/api/payments/provider_accounts/{providerAccountId}",
            patch(update_provider_account).delete(delete_provider_account),
        )
        .route(
            "/backend/v3/api/payments/provider_accounts/{providerAccountId}/credentials",
            get(read_provider_credentials),
        )
        .route(
            "/backend/v3/api/payments/channels",
            get(list_channels).post(create_channel),
        )
        .route(
            "/backend/v3/api/payments/channels/{channelId}",
            patch(update_channel).delete(delete_channel),
        )
        .route(
            "/backend/v3/api/payments/route_rules",
            get(list_route_rules).post(create_route_rule),
        )
        .route(
            "/backend/v3/api/payments/route_rules/{routeRuleId}",
            patch(update_route_rule).delete(delete_route_rule),
        )
        .route(
            "/backend/v3/api/payments/notify_domains",
            get(list_notify_domains).post(create_notify_domain),
        )
        .route(
            "/backend/v3/api/payments/notify_domains/{domainId}",
            patch(update_notify_domain).delete(delete_notify_domain),
        )
        .route(
            "/backend/v3/api/payments/domain_settings",
            get(retrieve_payment_domain_setting).put(update_payment_domain_setting),
        )
        .route(
            "/backend/v3/api/payments/cashier_token_settings",
            get(retrieve_cashier_token_setting).patch(update_cashier_token_setting),
        )
        .route(
            "/backend/v3/api/payments/cashier_token_settings/rotate",
            post(rotate_cashier_token_setting),
        )
        .route(
            "/backend/v3/api/payments/cashier_token_settings/key",
            get(reveal_cashier_token_secret).put(set_cashier_token_secret),
        )
        .route(
            "/backend/v3/api/payments/checkout_scene_policies",
            get(list_checkout_scene_policies),
        )
        .route(
            "/backend/v3/api/payments/checkout_scene_policies/{policyId}",
            put(upsert_checkout_scene_policy),
        )
        .route(
            "/backend/v3/api/payments/checkout_scene_policy/resolve",
            get(resolve_checkout_scene_policy),
        )
        .route(
            "/backend/v3/api/payments/audit_events",
            get(list_audit_events),
        )
        .route("/backend/v3/api/payments/attempts", get(list_attempts))
        .route(
            "/backend/v3/api/payments/webhook_events",
            get(list_webhook_events),
        )
        .route(
            "/backend/v3/api/payments/webhook_events/{eventId}/replay",
            post(replay_webhook_event),
        )
        .route(
            "/backend/v3/api/payments/reconciliation_runs",
            get(list_reconciliation_runs).post(create_reconciliation_run),
        )
        .route(
            "/backend/v3/api/payments/reconciliation_runs/{runId}",
            get(retrieve_reconciliation_run),
        )
        .route(
            "/backend/v3/api/payments/reconciliation_runs/{runId}/execute",
            post(execute_reconciliation_run),
        )
        .with_state(BackendPaymentAdminState { store })
}
async fn list_methods(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendPaymentMethodListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let query = BackendPaymentMethodListQuery {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        status: params.status,
        offset: page_params.offset,
        limit: page_params.page_size,
    };
    match state.store.list_payment_methods(query).await {
        Ok(page) => {
            let items: Vec<_> = page.items.into_iter().map(map_method).collect();
            success_list(ctx, items, page.total_items, page_params)
        }
        Err(error) => {
            backend_payment_error_response(ctx, "payment method list is unavailable", error)
        }
    }
}
async fn create_method(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<UpsertPaymentMethodBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers =
        match validate_backend_write_payload(ctx, &headers, "payment-method-upsert", &body, "pm") {
            Ok(headers) => headers,
            Err(response) => return response,
        };
    let method_key = match require_trimmed_string(ctx, body.method_key, "methodKey") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let display_name = match require_trimmed_string(ctx, body.display_name, "displayName") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let provider_code = match require_trimmed_string(ctx, body.provider_code, "providerCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let status = match require_admin_status(ctx, body.status, "status", ADMIN_ACTIVE_STATUSES) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let sort_order = body.sort_order.unwrap_or(0);
    let command = UpsertBackendPaymentMethodCommand {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        method_key,
        display_name,
        provider_code,
        status,
        sort_order,
        currency_code: body
            .currency_code
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty()),
        country_code: body
            .country_code
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty()),
        scope: body
            .scope
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        request_no: write_headers.request_no,
        idempotency_key: write_headers.idempotency_key,
    };
    match state.store.upsert_payment_method(command).await {
        Ok(view) => success_created_item(ctx, map_method(view)),
        Err(error) => backend_payment_error_response(ctx, "payment method upsert failed", error),
    }
}
async fn update_method(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(method_key): Path<String>,
    Json(body): Json<UpsertPaymentMethodBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers =
        match validate_backend_write_payload(ctx, &headers, "payment-method-upsert", &body, "pm") {
            Ok(headers) => headers,
            Err(response) => return response,
        };
    let display_name = match require_trimmed_string(ctx, body.display_name, "displayName") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let provider_code = match require_trimmed_string(ctx, body.provider_code, "providerCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let command = UpsertBackendPaymentMethodCommand {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        method_key,
        display_name,
        provider_code,
        status: match require_admin_status(ctx, body.status, "status", ADMIN_ACTIVE_STATUSES) {
            Ok(value) => value,
            Err(response) => return response,
        },
        sort_order: body.sort_order.unwrap_or(0),
        currency_code: body
            .currency_code
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty()),
        country_code: body
            .country_code
            .map(|value| value.trim().to_uppercase())
            .filter(|value| !value.is_empty()),
        scope: body
            .scope
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        request_no: write_headers.request_no,
        idempotency_key: write_headers.idempotency_key,
    };
    match state.store.upsert_payment_method(command).await {
        Ok(view) => success_item(ctx, map_method(view)),
        Err(error) => backend_payment_error_response(ctx, "payment method upsert failed", error),
    }
}
async fn list_provider_accounts(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendProviderAccountListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let mut query = filtered_list_query(subject.tenant_id, subject.organization_id, page_params);
    query.provider_code = params.provider_code;
    query.environment = params.environment;
    query.account_mode = params.account_mode;
    query.status = params.status;
    query.q = params.q;
    query.sort = params.sort;
    match state.store.list_provider_accounts(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => backend_payment_error_response(
            ctx,
            "payment provider account list is unavailable",
            error,
        ),
    }
}
async fn create_provider_account(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<UpsertProviderAccountBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_provider_account_inner(state, runtime_context, ctx, headers, None, body).await
}
async fn update_provider_account(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(provider_account_id): Path<String>,
    Json(body): Json<UpsertProviderAccountBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_provider_account_inner(
        state,
        runtime_context,
        ctx,
        headers,
        Some(provider_account_id),
        body,
    )
    .await
}
async fn delete_provider_account(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(provider_account_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .delete_provider_account(
            scope,
            provider_account_id,
            BackendAdminActor {
                user_id: subject.user_id.clone(),
                request_no: None,
            },
        )
        .await
    {
        Ok(()) => success_no_content(ctx),
        Err(error) => {
            backend_payment_error_response(ctx, "payment provider account delete failed", error)
        }
    }
}

async fn read_provider_credentials(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(provider_account_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .read_provider_credentials(
            scope,
            provider_account_id,
            BackendAdminActor {
                user_id: subject.user_id.clone(),
                request_no: None,
            },
        )
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => backend_payment_error_response(
            ctx,
            "payment provider account credentials read failed",
            error,
        ),
    }
}
async fn upsert_provider_account_inner(
    state: BackendPaymentAdminState,
    runtime_context: Option<Extension<IamAppContext>>,
    ctx: Option<&WebRequestContext>,
    headers: HeaderMap,
    provider_account_id: Option<String>,
    body: UpsertProviderAccountBody,
) -> Response {
    let is_create = provider_account_id.is_none();
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-provider-account-upsert",
        &body,
        "provider-account",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let required_for_create = move |value: Option<String>, field: &str| {
        let value = value
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        if is_create && value.is_none() {
            Err(validation(ctx, format!("{field} is required")))
        } else {
            Ok(value)
        }
    };
    let provider_code = match required_for_create(body.provider_code, "providerCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let merchant_id = match required_for_create(body.merchant_id, "merchantId") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let account_name = body
        .account_name
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if account_name
        .as_deref()
        .is_some_and(|value| value.chars().count() > 128)
    {
        return validation(ctx, "accountName must be at most 128 characters");
    }
    let environment = match required_for_create(body.environment, "environment") {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(response) = validate_admin_environment(ctx, environment.as_deref()) {
        return response;
    }
    if let Err(response) = validate_admin_account_mode(ctx, body.account_mode.as_deref()) {
        return response;
    }

    // The account number is a server-owned identity, not operator input: a
    // create request always receives a generated unique code so operators never
    // have to invent (and potentially collide on) one. Updates keep the stored
    // number, and an explicit `accountNo` is still honored for imports/seeds.
    let account_no = match body
        .account_no
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
    {
        Some(value) => value,
        None => match provider_account_id.as_ref() {
            Some(value) => value.clone(),
            None => generate_provider_account_no(
                provider_code.as_deref().unwrap_or("psp"),
                environment.as_deref().unwrap_or("production"),
            ),
        },
    };
    let country_code = match required_for_create(body.country_code, "countryCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let settlement_currency =
        match required_for_create(body.settlement_currency, "settlementCurrency") {
            Ok(value) => value,
            Err(response) => return response,
        };
    let primary_secret = body
        .primary_secret
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let webhook_secret = body
        .webhook_secret
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let certificate = body
        .certificate
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let legacy_secret_ref = body
        .secret_ref
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if is_create && primary_secret.is_none() && legacy_secret_ref.is_none() {
        return validation(ctx, "primarySecret is required");
    }
    let secret_ref = legacy_secret_ref.or_else(|| {
        primary_secret
            .as_ref()
            .map(|_| "database:primary_secret".to_owned())
    });
    let webhook_secret_ref = body
        .webhook_secret_ref
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            webhook_secret
                .as_ref()
                .map(|_| "database:webhook_secret".to_owned())
        });
    let certificate_ref = body
        .certificate_ref
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            certificate
                .as_ref()
                .map(|_| "database:certificate".to_owned())
        });
    let account_mode = body
        .account_mode
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .or_else(|| is_create.then(|| "direct".to_owned()));
    if account_mode
        .as_deref()
        .is_some_and(|value| !matches!(value, "direct" | "partner"))
    {
        return validation(ctx, "accountMode must be direct or partner");
    }
    let partner_provider_account_id = body
        .partner_provider_account_id
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if account_mode.as_deref() == Some("partner") && partner_provider_account_id.is_none() {
        return validation(
            ctx,
            "partnerProviderAccountId is required for partner accounts",
        );
    }
    if body
        .capabilities
        .as_ref()
        .is_some_and(|value| !value.is_object())
    {
        return validation(ctx, "capabilities must be a JSON object");
    }
    if body
        .metadata
        .as_ref()
        .is_some_and(|value| !value.is_object())
    {
        return validation(ctx, "metadata must be a JSON object");
    }
    let Some(organization_id) = subject
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
    else {
        return unauthorized_response(
            ctx,
            "authenticated runtime context organization scope is required",
        );
    };
    let payload = BackendProviderAccountPayload {
        id: provider_account_id,
        tenant_id: subject.tenant_id,
        organization_id,
        account_no,
        provider_code,
        merchant_id,
        account_name,
        environment,
        country_code,
        settlement_currency,
        secret_ref,
        webhook_secret_ref,
        certificate_ref,
        credential_write: sdkwork_payment_repository_sqlx::ProviderCredentialWrite {
            primary_secret,
            webhook_secret,
            certificate,
        },
        actor_user_id: subject.user_id.clone(),
        request_no: Some(write_headers.request_no.clone()),
        account_mode,
        partner_provider_account_id,
        capabilities: body.capabilities.or_else(|| {
            is_create.then(
                || serde_json::json!({"pay": true, "refund": true, "close": true, "query": true}),
            )
        }),
        metadata: body
            .metadata
            .or_else(|| is_create.then(|| serde_json::json!({}))),
        status: body
            .status
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .or_else(|| is_create.then(|| "active".to_owned())),
    };
    match state.store.upsert_provider_account(payload).await {
        Ok(item) if is_create => success_created_item(ctx, item),
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "payment provider account upsert failed", error)
        }
    }
}
async fn list_channels(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendChannelListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let query = BackendChannelListQuery {
        scope: BackendTenantScope {
            tenant_id: subject.tenant_id,
            organization_id: subject.organization_id,
        },
        offset: page_params.offset,
        limit: page_params.page_size,
        provider_code: params.provider_code,
        method_id: params.method_id,
        scene_code: params.scene_code,
        status: params.status,
    };
    match state.store.list_channels(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment channel list is unavailable", error)
        }
    }
}
async fn create_channel(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<UpsertChannelBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_channel_inner(state, runtime_context, ctx, headers, None, body).await
}

async fn update_channel(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(channel_id): Path<String>,
    Json(body): Json<UpsertChannelBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_channel_inner(state, runtime_context, ctx, headers, Some(channel_id), body).await
}

async fn upsert_channel_inner(
    state: BackendPaymentAdminState,
    runtime_context: Option<Extension<IamAppContext>>,
    ctx: Option<&WebRequestContext>,
    headers: HeaderMap,
    channel_id: Option<String>,
    body: UpsertChannelBody,
) -> Response {
    let is_create = channel_id.is_none();
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-channel-upsert",
        &body,
        "payment-channel",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let channel_no = match require_trimmed_string(ctx, body.channel_no, "channelNo") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let provider_account_id =
        match require_trimmed_string(ctx, body.provider_account_id, "providerAccountId") {
            Ok(value) => value,
            Err(response) => return response,
        };
    let method_id = match require_trimmed_string(ctx, body.method_id, "methodId") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let scene_code = match require_trimmed_string(ctx, body.scene_code, "sceneCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let currency_code = match require_trimmed_string(ctx, body.currency_code, "currencyCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let country_code = match require_trimmed_string(ctx, body.country_code, "countryCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let payload = BackendPaymentChannelPayload {
        id: channel_id,
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        channel_no,
        provider_account_id,
        method_id,
        scene_code,
        currency_code,
        country_code,
        status: match require_admin_status(ctx, body.status, "status", ADMIN_ACTIVE_STATUSES) {
            Ok(value) => value,
            Err(response) => return response,
        },
        priority: body.priority.unwrap_or(0),
    };
    match state.store.upsert_channel(payload).await {
        Ok(item) if is_create => success_created_item(ctx, item),
        Ok(item) => success_item(ctx, item),
        Err(error) => backend_payment_error_response(ctx, "payment channel upsert failed", error),
    }
}

async fn delete_channel(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(channel_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .delete_channel(
            scope,
            channel_id,
            BackendAdminActor {
                user_id: subject.user_id.clone(),
                request_no: None,
            },
        )
        .await
    {
        Ok(()) => success_no_content(ctx),
        Err(error) => backend_payment_error_response(ctx, "payment channel delete failed", error),
    }
}
async fn list_route_rules(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendRouteRuleListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let mut query = filtered_list_query(subject.tenant_id, subject.organization_id, page_params);
    query.status = params.status;
    query.channel_id = params.channel_id;
    query.q = params.q;
    query.sort = params.sort;
    match state.store.list_route_rules(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment route rule list is unavailable", error)
        }
    }
}
async fn create_route_rule(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<UpsertRouteRuleBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_route_rule_inner(state, runtime_context, ctx, headers, None, body).await
}
async fn update_route_rule(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(route_rule_id): Path<String>,
    Json(body): Json<UpsertRouteRuleBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_route_rule_inner(
        state,
        runtime_context,
        ctx,
        headers,
        Some(route_rule_id),
        body,
    )
    .await
}
async fn upsert_route_rule_inner(
    state: BackendPaymentAdminState,
    runtime_context: Option<Extension<IamAppContext>>,
    ctx: Option<&WebRequestContext>,
    headers: HeaderMap,
    route_rule_id: Option<String>,
    body: UpsertRouteRuleBody,
) -> Response {
    let is_create = route_rule_id.is_none();
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-route-rule-upsert",
        &body,
        "payment-route-rule",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let rule_no = match body.rule_no {
        Some(value) => match require_trimmed_string(ctx, Some(value), "ruleNo") {
            Ok(value) => value,
            Err(response) => return response,
        },
        None => match route_rule_id.clone() {
            Some(value) => value,
            None => return validation(ctx, "ruleNo is required"),
        },
    };
    let channel_id = match require_trimmed_string(ctx, body.channel_id, "channelId") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let amount_min = match validate_optional_minor_units(ctx, body.amount_min, "amountMin") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let amount_max = match validate_optional_minor_units(ctx, body.amount_max, "amountMax") {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(message) = ensure_route_rule_dimensions_supported(
        body.purchase_type.as_deref(),
        body.country_code.as_deref(),
        body.user_segment.as_deref(),
        body.risk_level.as_deref(),
    ) {
        return validation(ctx, message);
    }
    let payload = BackendRouteRulePayload {
        id: route_rule_id,
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        rule_no,
        priority: body.priority.unwrap_or(0),
        purchase_type: body.purchase_type,
        country_code: body.country_code,
        currency_code: body.currency_code,
        client_platform: body.client_platform,
        amount_min,
        amount_max,
        user_segment: body.user_segment,
        risk_level: body.risk_level,
        channel_id,
        status: match require_admin_status(ctx, body.status, "status", ADMIN_ACTIVE_STATUSES) {
            Ok(value) => value,
            Err(response) => return response,
        },
        starts_at: body.starts_at,
        ends_at: body.ends_at,
    };
    match state.store.upsert_route_rule(payload).await {
        Ok(item) if is_create => success_created_item(ctx, item),
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "payment route rule upsert failed", error)
        }
    }
}
async fn delete_route_rule(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(route_rule_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.delete_route_rule(scope, route_rule_id).await {
        Ok(()) => success_no_content(ctx),
        Err(error) => {
            backend_payment_error_response(ctx, "payment route rule delete failed", error)
        }
    }
}
async fn list_checkout_scene_policies(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<CheckoutScenePolicyListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .list_checkout_scene_policies(scope, page_params.page_size)
        .await
    {
        Ok(items) => {
            let total = items.len() as i64;
            success_list(ctx, items, total, page_params)
        }
        Err(error) => {
            backend_payment_error_response(ctx, "checkout scene policy list is unavailable", error)
        }
    }
}

async fn upsert_checkout_scene_policy(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(policy_id): Path<String>,
    Json(body): Json<UpsertCheckoutScenePolicyBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-checkout-scene-policy-upsert",
        &body,
        "checkout-scene-policy",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let payment_method = match require_trimmed_string(ctx, body.payment_method, "paymentMethod") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let product_code = match require_trimmed_string(ctx, body.product_code, "productCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let status = match require_admin_status(ctx, body.status, "status", &["active", "inactive"]) {
        Ok(value) => value,
        Err(response) => return response,
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id.clone(),
        organization_id: subject.organization_id.clone(),
    };
    match state
        .store
        .upsert_checkout_scene_policy(
            scope,
            UpsertCheckoutScenePolicyRequest {
                id: policy_id,
                scene: body.scene.unwrap_or_else(|| "checkout".to_owned()),
                app_architecture: body.app_architecture.unwrap_or_else(|| "any".to_owned()),
                os_family: body.os_family.unwrap_or_else(|| "any".to_owned()),
                payment_method,
                product_code,
                status,
                priority: body.priority.unwrap_or(100),
                actor_user_id: subject.user_id.clone(),
                request_no: Some(write_headers.request_no.clone()),
            },
        )
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "checkout scene policy save failed", error)
        }
    }
}

async fn resolve_checkout_scene_policy(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<CheckoutSceneResolveParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    // The resolver takes its inputs from the same list-style query binding so the
    // admin SPA can reuse one query serializer.
    let scene = params.scene.unwrap_or_default();
    let app_architecture = params.app_architecture.unwrap_or_default();
    let os_family = params.os_family.unwrap_or_default();
    let payment_method = params.payment_method.unwrap_or_default();
    if payment_method.trim().is_empty() {
        return validation(ctx, "payment_method is required");
    }
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .resolve_checkout_scene_policy(
            scope,
            CheckoutSceneQuery {
                scene,
                app_architecture,
                os_family,
                payment_method,
            },
        )
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "checkout scene policy resolution failed", error)
        }
    }
}

async fn list_audit_events(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendListQueryParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let query = BackendTenantListQuery {
        scope: BackendTenantScope {
            tenant_id: subject.tenant_id,
            organization_id: subject.organization_id,
        },
        offset: page_params.offset,
        limit: page_params.page_size,
    };
    match state.store.list_audit_events(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment admin audit trail is unavailable", error)
        }
    }
}

async fn list_notify_domains(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendListQueryParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let query = BackendTenantListQuery {
        scope: BackendTenantScope {
            tenant_id: subject.tenant_id,
            organization_id: subject.organization_id,
        },
        offset: page_params.offset,
        limit: page_params.page_size,
    };
    match state.store.list_notify_domains(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment notify domain list is unavailable", error)
        }
    }
}

async fn create_notify_domain(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<NotifyDomainBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_notify_domain_inner(state, runtime_context, ctx, headers, None, body).await
}

async fn update_notify_domain(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(domain_id): Path<String>,
    Json(body): Json<NotifyDomainBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    upsert_notify_domain_inner(state, runtime_context, ctx, headers, Some(domain_id), body).await
}

async fn delete_notify_domain(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Path(domain_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.delete_notify_domain(scope, domain_id).await {
        Ok(()) => success_no_content(ctx),
        Err(error) => backend_payment_error_response(ctx, "notify domain delete failed", error),
    }
}

async fn retrieve_payment_domain_setting(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.retrieve_payment_domain_setting(scope).await {
        // A scope without a settings row answers with the explicit
        // "not configured" view so the admin form starts empty instead of
        // surfacing a 404.
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "payment domain setting is unavailable", error)
        }
    }
}

async fn update_payment_domain_setting(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<PaymentDomainSettingBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-domain-setting-upsert",
        &body,
        "pd",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let payload = BackendPaymentDomainSettingPayload {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        id: None,
        h5_protocol: body.h5_protocol,
        h5_hostname: body.h5_hostname,
        h5_port: body.h5_port,
        h5_status: body.h5_status,
        request_no: write_headers.request_no,
        idempotency_key: write_headers.idempotency_key,
    };
    match state.store.upsert_payment_domain_setting(payload).await {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "payment domain setting save failed", error)
        }
    }
}

async fn retrieve_cashier_token_setting(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.retrieve_cashier_token_setting(scope).await {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "cashier token setting is unavailable", error)
        }
    }
}

/// Enable/disable command for the anonymous cashier.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCashierTokenSettingRequest {
    enabled: bool,
}

async fn update_cashier_token_setting(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    Json(payload): Json<UpdateCashierTokenSettingRequest>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .update_cashier_token_setting(scope, payload.enabled)
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "cashier token setting update failed", error)
        }
    }
}

/// Rotate command for the anonymous cashier signing key.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RotateCashierTokenSettingRequest {
    /// Epoch the operator saw. A stale epoch is rejected instead of rotating
    /// twice (double-click / retried request) and overwriting the grace secret.
    expected_epoch: Option<String>,
}

async fn rotate_cashier_token_setting(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    body: Option<Json<RotateCashierTokenSettingRequest>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    let expected_epoch = match body
        .as_ref()
        .and_then(|Json(value)| value.expected_epoch.as_deref())
    {
        Some(value) => match value.trim().parse::<i64>() {
            Ok(epoch) if epoch >= 1 => Some(epoch),
            _ => return validation(ctx, "expectedEpoch must be a positive int64 string"),
        },
        None => None,
    };
    match state
        .store
        .rotate_cashier_token_setting(scope, subject.user_id, expected_epoch)
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "cashier token setting rotation failed", error)
        }
    }
}

/// Reveals the stored anonymous-cashier signing key to an operator.
///
/// This is the only surface that returns signing key material. It is gated by the
/// same elevated permission as rotation, and the reveal itself is audited.
async fn reveal_cashier_token_secret(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state
        .store
        .reveal_cashier_token_secret(scope, subject.user_id)
        .await
    {
        Ok(item) => {
            let mut response = success_item(ctx, item);
            // Signing key material must never be stored by an intermediary: the
            // admin SPA re-reads it on every open instead of caching it.
            response.headers_mut().insert(
                axum::http::header::CACHE_CONTROL,
                axum::http::HeaderValue::from_static("no-store"),
            );
            response
        }
        Err(error) => {
            backend_payment_error_response(ctx, "cashier token signing key reveal failed", error)
        }
    }
}

/// Operator-supplied signing key for the anonymous cashier.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetCashierTokenSecretRequest {
    /// New signing key material (>= 32 characters).
    key: String,
    /// Epoch the operator saw; a stale value is rejected like a rotation.
    expected_epoch: Option<String>,
}

async fn set_cashier_token_secret(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    body: Option<Json<SetCashierTokenSecretRequest>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    let Some(Json(payload)) = body else {
        return validation(ctx, "a JSON body with the new signing key is required");
    };
    let expected_epoch = match payload.expected_epoch.as_deref() {
        Some(value) => match value.trim().parse::<i64>() {
            Ok(epoch) if epoch >= 1 => Some(epoch),
            _ => return validation(ctx, "expectedEpoch must be a positive int64 string"),
        },
        None => None,
    };
    match state
        .store
        .set_cashier_token_secret(scope, payload.key, subject.user_id, expected_epoch)
        .await
    {
        Ok(item) => success_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "cashier token signing key save failed", error)
        }
    }
}

async fn upsert_notify_domain_inner(
    state: BackendPaymentAdminState,
    runtime_context: Option<Extension<IamAppContext>>,
    ctx: Option<&WebRequestContext>,
    headers: HeaderMap,
    domain_id: Option<String>,
    body: NotifyDomainBody,
) -> Response {
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers =
        match validate_backend_write_payload(ctx, &headers, "notify-domain-upsert", &body, "nd") {
            Ok(headers) => headers,
            Err(response) => return response,
        };
    let payload = BackendNotifyDomainPayload {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        id: domain_id,
        protocol: body.protocol,
        hostname: body.hostname,
        port: body.port,
        is_default: body.is_default.unwrap_or(false),
        status: match require_admin_status(ctx, body.status, "status", ADMIN_NOTIFY_DOMAIN_STATUSES)
        {
            Ok(value) => value,
            Err(response) => return response,
        },
        sort_order: body.sort_order.unwrap_or(0),
        request_no: write_headers.request_no,
        idempotency_key: write_headers.idempotency_key,
    };
    match state.store.upsert_notify_domain(payload).await {
        Ok(item) => success_item(ctx, item),
        Err(error) => backend_payment_error_response(ctx, "notify domain upsert failed", error),
    }
}

async fn list_attempts(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendAttemptListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let mut query = filtered_list_query(subject.tenant_id, subject.organization_id, page_params);
    query.status = params.status;
    query.provider_code = params.provider_code;
    query.payment_intent_id = params.payment_intent_id;
    query.q = params.q;
    query.sort = params.sort;
    match state.store.list_attempts(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment attempt list is unavailable", error)
        }
    }
}
async fn list_webhook_events(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendWebhookEventListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let mut query = filtered_list_query(subject.tenant_id, subject.organization_id, page_params);
    query.status = params.status;
    query.provider_code = params.provider_code;
    query.event_type = params.event_type;
    query.q = params.q;
    query.sort = params.sort;
    match state.store.list_webhook_events(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => {
            backend_payment_error_response(ctx, "payment webhook event list is unavailable", error)
        }
    }
}
async fn replay_webhook_event(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Path(event_id): Path<String>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let replay_body = serde_json::json!({ "eventId": event_id });
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-webhook-replay",
        &replay_body,
        "wh-replay",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.replay_webhook_event(scope, event_id.clone()).await {
        Ok(WebhookReplayResult::Queued(_item)) => success_command_accepted(ctx, Some(event_id)),
        Ok(WebhookReplayResult::NotFound) => {
            not_found(ctx, "payment webhook event was not found")
        }
        Ok(WebhookReplayResult::LimitExceeded { current_retries }) => conflict(
            ctx,
            format!(
                "webhook event has reached the replay limit ({WEBHOOK_STORED_REPLAY_MAX_RETRIES}); current retries = {current_retries}"
            ),
        ),
        Err(error) => backend_payment_error_response(ctx, "payment webhook replay failed", error),
    }
}
async fn list_reconciliation_runs(
    State(state): State<BackendPaymentAdminState>,
    Query(params): Query<BackendReconciliationListParams>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let page_params = OffsetListPageParams::parse(params.page, params.page_size);
    let mut query = filtered_list_query(subject.tenant_id, subject.organization_id, page_params);
    query.status = params.status;
    query.provider_code = params.provider_code;
    query.provider_account_id = params.provider_account_id;
    query.q = params.q;
    query.sort = params.sort;
    match state.store.list_reconciliation_runs(query).await {
        Ok(page) => success_list(ctx, page.items, page.total_items, page_params),
        Err(error) => backend_payment_error_response(
            ctx,
            "payment reconciliation run list is unavailable",
            error,
        ),
    }
}
async fn create_reconciliation_run(
    State(state): State<BackendPaymentAdminState>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
    Json(body): Json<CreateReconciliationRunBody>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-reconciliation-run-create",
        &body,
        "recon",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let provider_code = match require_trimmed_string(ctx, body.provider_code, "providerCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let provider_account_id = match body
        .provider_account_id
        .or(body.account_id)
        .and_then(|value| {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        }) {
        Some(value) => value,
        None => return validation(ctx, "providerAccountId is required"),
    };
    let reconciliation_type =
        match require_trimmed_string(ctx, body.reconciliation_type, "reconciliationType") {
            Ok(value) => value,
            Err(response) => return response,
        };
    let period_start = match body.period_start.or(body.statement_date).and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    }) {
        Some(value) => value,
        None => return validation(ctx, "periodStart is required"),
    };
    let period_end = match body.period_end {
        Some(value) => match require_trimmed_string(ctx, Some(value), "periodEnd") {
            Ok(value) => value,
            Err(response) => return response,
        },
        None => period_start.clone(),
    };
    let currency_code = match require_trimmed_string(ctx, body.currency_code, "currencyCode") {
        Ok(value) => value,
        Err(response) => return response,
    };
    let payload = BackendReconciliationRunPayload {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
        provider_code,
        provider_account_id,
        reconciliation_type,
        period_start,
        period_end,
        currency_code,
        request_no: write_headers.request_no,
        idempotency_key: write_headers.idempotency_key,
    };
    match state.store.create_reconciliation_run(payload).await {
        Ok(item) => success_created_item(ctx, item),
        Err(error) => {
            backend_payment_error_response(ctx, "payment reconciliation run create failed", error)
        }
    }
}
async fn retrieve_reconciliation_run(
    State(state): State<BackendPaymentAdminState>,
    Path(run_id): Path<String>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    match state.store.retrieve_reconciliation_run(scope, run_id).await {
        Ok(item) => success_item(ctx, item),
        Err(error) => backend_payment_error_response(
            ctx,
            "payment reconciliation run detail is unavailable",
            error,
        ),
    }
}
async fn execute_reconciliation_run(
    State(state): State<BackendPaymentAdminState>,
    Path(run_id): Path<String>,
    runtime_context: Option<Extension<IamAppContext>>,
    request_context: Option<Extension<WebRequestContext>>,
    headers: HeaderMap,
) -> Response {
    let ctx = request_context.as_ref().map(|Extension(value)| value);
    let subject = match backend_runtime_subject_from_extension(runtime_context) {
        Ok(subject) => subject,
        Err(message) => return unauthorized_response(ctx, message),
    };
    let write_headers = match validate_backend_write_payload(
        ctx,
        &headers,
        "payment-reconciliation-run-execute",
        &serde_json::json!({ "runId": run_id }),
        "recon-exec",
    ) {
        Ok(headers) => headers,
        Err(response) => return response,
    };
    let scope = BackendTenantScope {
        tenant_id: subject.tenant_id,
        organization_id: subject.organization_id,
    };
    let actor = BackendAdminActor {
        user_id: subject.user_id.clone(),
        request_no: Some(write_headers.request_no),
    };
    match state
        .store
        .execute_reconciliation_run(scope, run_id, actor)
        .await
    {
        Ok(outcome) => success_command_status(ctx, Some(outcome.run_id), outcome.status),
        Err(error) => {
            backend_payment_error_response(ctx, "payment reconciliation run execute failed", error)
        }
    }
}
fn map_method(value: BackendPaymentMethodView) -> BackendPaymentMethodResponse {
    BackendPaymentMethodResponse {
        id: value.id,
        method_key: value.method_key,
        display_name: value.display_name,
        provider_code: value.provider_code,
        status: value.status,
        sort_order: value.sort_order,
        currency_code: value.currency_code,
        country_code: value.country_code,
        scope: value.scope,
        created_at: value.created_at,
        updated_at: value.updated_at,
    }
}
fn backend_payment_error_response(
    ctx: Option<&WebRequestContext>,
    _context: &str,
    error: CommerceServiceError,
) -> Response {
    map_service_error(ctx, error)
}
fn unauthorized_response(ctx: Option<&WebRequestContext>, message: impl Into<String>) -> Response {
    unauthorized(ctx, message)
}
fn map_method_row_pg(row: &PgRow) -> BackendPaymentMethodView {
    BackendPaymentMethodView {
        id: pg_string(row, "id"),
        tenant_id: pg_string(row, "tenant_id"),
        organization_id: pg_optional_string(row, "organization_id"),
        method_key: pg_string(row, "method_key"),
        display_name: pg_string(row, "display_name"),
        provider_code: pg_string(row, "provider_code"),
        status: pg_string(row, "status"),
        sort_order: row
            .try_get::<i32, _>("sort_order")
            .map(i64::from)
            .unwrap_or(0),
        currency_code: pg_optional_string(row, "currency_code"),
        country_code: pg_optional_string(row, "country_code"),
        scope: pg_optional_string(row, "scope"),
        created_at: pg_string(row, "created_at"),
        updated_at: pg_string(row, "updated_at"),
    }
}
fn map_route_rule_pg(row: &PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": pg_string(row, "id"),
        "ruleNo": pg_string(row, "rule_no"),
        "priority": row.try_get::<i32,_>("priority").map(i64::from).unwrap_or(0),
        "purchaseType": pg_optional_string(row, "purchase_type"),
        "countryCode": pg_optional_string(row, "country_code"),
        "currencyCode": pg_optional_string(row, "currency_code"),
        "clientPlatform": pg_optional_string(row, "client_platform"),
        "amountMin": pg_optional_string(row, "amount_min"),
        "amountMax": pg_optional_string(row, "amount_max"),
        "userSegment": pg_optional_string(row, "user_segment"),
        "riskLevel": pg_optional_string(row, "risk_level"),
        "channelId": pg_string(row, "channel_id"),
        "status": pg_string(row, "status"),
        "startsAt": pg_optional_string(row, "starts_at"),
        "endsAt": pg_optional_string(row, "ends_at"),
        "createdAt": pg_string(row, "created_at"),
        "updatedAt": pg_string(row, "updated_at"),
    })
}
fn map_attempt_pg(row: &PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": pg_string(row, "id"),
        "paymentIntentId": pg_string(row, "payment_intent_id"),
        "attemptNo": pg_string(row, "attempt_no"),
        "providerCode": pg_string(row, "provider_code"),
        "channelId": pg_string(row, "channel_id"),
        "amount": pg_string(row, "amount"),
        "currencyCode": pg_string(row, "currency_code"),
        "status": pg_string(row, "status"),
        "providerTransactionId": pg_optional_string(row, "provider_transaction_id"),
        "createdAt": pg_string(row, "created_at"),
    })
}
fn map_webhook_event_pg(row: &PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": pg_string(row, "id"),
        "eventId": pg_string(row, "event_id"),
        "providerCode": pg_string(row, "provider_code"),
        "eventType": pg_string(row, "event_type"),
        "status": pg_string(row, "status"),
        "receivedAt": pg_string(row, "received_at"),
        "processedAt": pg_optional_string(row, "processed_at"),
        // `retries` is INTEGER in every payment schema, so an i64-only read
        // silently reports 0 for every row.
        "retries": row
            .try_get::<i64, _>("retries")
            .or_else(|_| row.try_get::<i32, _>("retries").map(i64::from))
            .unwrap_or(0),
    })
}
fn map_reconciliation_run_pg(row: &PgRow) -> serde_json::Value {
    serde_json::json!({
        "id": pg_string(row, "id"),
        "runNo": pg_string(row, "run_no"),
        "providerCode": pg_string(row, "provider_code"),
        "providerAccountId": pg_string(row, "provider_account_id"),
        "reconciliationType": pg_string(row, "reconciliation_type"),
        "periodStart": pg_string(row, "period_start"),
        "periodEnd": pg_string(row, "period_end"),
        "status": pg_string(row, "status"),
        "matchedCount": row.try_get::<i32,_>("matched_count").map(i64::from).unwrap_or(0),
        "mismatchedCount": row.try_get::<i32,_>("mismatched_count").map(i64::from).unwrap_or(0),
        "unmatchedCount": row.try_get::<i32,_>("unmatched_count").map(i64::from).unwrap_or(0),
        "totalDifferenceAmount": pg_string(row, "total_difference_amount"),
        "currencyCode": pg_string(row, "currency_code"),
        "startedAt": pg_optional_string(row, "started_at"),
        "finishedAt": pg_optional_string(row, "finished_at"),
        "failureReason": pg_optional_string(row, "failure_reason"),
        "createdAt": pg_string(row, "created_at"),
    })
}
fn pg_total_count(rows: &[PgRow]) -> i64 {
    rows.first()
        .and_then(|row| row.try_get::<i64, _>("total_count").ok())
        .unwrap_or(0)
}
#[allow(clippy::result_large_err)]
/// Reports why a credential write cannot proceed on this host.
///
/// Without the credential cipher every write would fail deep inside the
/// repository as a generic 500, which reads as "the payment service is broken".
/// Answering `provider_unavailable` instead tells the operator what to fix: the
/// host never installed the encryption key.
fn credential_cipher_required_error(
    cipher_installed: bool,
    credential_kinds: &[&str],
) -> Option<CommerceServiceError> {
    if credential_kinds.is_empty() || cipher_installed {
        return None;
    }
    Some(CommerceServiceError::provider_unavailable(
        "payment credential encryption is not configured on this host; install the credential cipher before saving secrets",
    ))
}
fn require_trimmed_string(
    ctx: Option<&WebRequestContext>,
    value: Option<String>,
    field: &str,
) -> Result<String, Response> {
    match value {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        _ => Err(validation(ctx, format!("{field} is required"))),
    }
}

/// Validates an optional integer minor-unit money field.
///
/// Money is stored as a `BIGINT` smallest-unit integer, so a major-unit
/// decimal (`"10.00"`) or a negative value is not a valid amount and would
/// otherwise reach the `::bigint` bind as a 500 storage error. Validate here so
/// the operator gets a 400 that names the field.
fn validate_optional_minor_units(
    ctx: Option<&WebRequestContext>,
    value: Option<String>,
    field: &str,
) -> Result<Option<String>, Response> {
    match value {
        None => Ok(None),
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            if !trimmed.bytes().all(|byte| byte.is_ascii_digit())
                || trimmed.parse::<i64>().is_err()
            {
                return Err(validation(
                    ctx,
                    format!("{field} must be a non-negative integer minor-unit amount"),
                ));
            }
            Ok(Some(trimmed.to_owned()))
        }
    }
}

/// Route-rule dimensions the payment channel selector cannot evaluate today.
///
/// `select_payment_channel_postgres` only matches currency, client platform,
/// amount range and the active window; a rule carrying `purchase_type`,
/// `country_code`, `user_segment` or `risk_level` can never be chosen. Storing
/// such a rule produced an apparently-active rule that was a silent no-op, so
/// reject the values at the admin boundary with an explicit message.
fn ensure_route_rule_dimensions_supported(
    purchase_type: Option<&str>,
    country_code: Option<&str>,
    user_segment: Option<&str>,
    risk_level: Option<&str>,
) -> Result<(), String> {
    for (field, value) in [
        ("purchaseType", purchase_type),
        ("countryCode", country_code),
        ("userSegment", user_segment),
        ("riskLevel", risk_level),
    ] {
        if value.map(str::trim).is_some_and(|value| !value.is_empty()) {
            return Err(format!(
                "{field} is not supported by payment channel routing yet; leave it empty"
            ));
        }
    }
    Ok(())
}

/// Accepts an operator-supplied lifecycle status from a bounded vocabulary.
///
/// The table enforces the same values with a CHECK constraint, but letting a typo
/// reach it surfaces as a 500 `storage` error. Validate here so the operator gets
/// a 400 naming the accepted values, and default to `active` for a create.
/// Account environments mirror `commerce_payment_provider_account.environment`
/// (`CHECK (environment IN ('development','sandbox','production'))`).
const ADMIN_ACCOUNT_ENVIRONMENTS: &[&str] = &["development", "sandbox", "production"];
/// Lifecycle vocabulary shared by methods, channels and route rules
/// (`CHECK (status IN ('active','inactive','deprecated'))`).
const ADMIN_ACTIVE_STATUSES: &[&str] = &["active", "inactive", "deprecated"];
/// Notify domains are binary: `CHECK (status IN ('active','inactive'))`.
const ADMIN_NOTIFY_DOMAIN_STATUSES: &[&str] = &["active", "inactive"];
/// Validates a provider account environment when the request supplies one.
///
/// The column enforces `development|sandbox|production`; a typo would otherwise be
/// accepted by every earlier layer and fail as a 500 from the CHECK constraint.
/// An omitted value stays valid so updates can leave the stored environment alone.
/// Validates a provider account mode when the request supplies one.
///
/// `commerce_payment_provider_account.account_mode` allows `direct | partner`
/// (self-connection vs ISV/sub-merchant mode). An invalid value would otherwise be
/// accepted by every layer and fail as a 500 from the CHECK constraint; omitting it
/// keeps the stored mode on update.
fn validate_admin_account_mode(
    ctx: Option<&WebRequestContext>,
    value: Option<&str>,
) -> Result<(), Response> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    if matches!(value.to_ascii_lowercase().as_str(), "direct" | "partner") {
        return Ok(());
    }
    Err(validation(
        ctx,
        "accountMode must be one of direct, partner",
    ))
}
fn validate_admin_environment(
    ctx: Option<&WebRequestContext>,
    value: Option<&str>,
) -> Result<(), Response> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    if ADMIN_ACCOUNT_ENVIRONMENTS.contains(&value.to_ascii_lowercase().as_str()) {
        return Ok(());
    }
    Err(validation(
        ctx,
        format!(
            "environment must be one of {}",
            ADMIN_ACCOUNT_ENVIRONMENTS.join(", ")
        ),
    ))
}
fn require_admin_status(
    ctx: Option<&WebRequestContext>,
    value: Option<String>,
    field: &str,
    allowed: &[&str],
) -> Result<String, Response> {
    let value = match value {
        Some(value) if !value.trim().is_empty() => value.trim().to_ascii_lowercase(),
        _ => "active".to_owned(),
    };
    if allowed.contains(&value.as_str()) {
        return Ok(value);
    }
    Err(validation(
        ctx,
        format!("{field} must be one of {}", allowed.join(", ")),
    ))
}
fn credential_storage(secret_ref: &str) -> &'static str {
    if secret_ref.starts_with("database:") {
        "database_encrypted"
    } else if secret_ref.trim().is_empty() {
        "none"
    } else {
        "legacy_reference"
    }
}
fn pg_optional_string(row: &PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column)
        .ok()
        .flatten()
        .or_else(|| {
            // Money columns are BIGINT integer minor units. A projection that
            // forgets the `::TEXT` cast must still render the integer instead of
            // silently reporting null for every amount.
            row.try_get::<Option<i64>, _>(column)
                .ok()
                .flatten()
                .map(|value| value.to_string())
        })
        .or_else(|| {
            row.try_get::<Option<i32>, _>(column)
                .ok()
                .flatten()
                .map(|value| value.to_string())
        })
        .or_else(|| {
            row.try_get::<Option<sqlx::types::chrono::DateTime<sqlx::types::chrono::Utc>>, _>(
                column,
            )
            .ok()
            .flatten()
            .map(|value| value.to_rfc3339())
        })
}
fn pg_string(row: &PgRow, column: &str) -> String {
    pg_optional_string(row, column).unwrap_or_default()
}
fn pg_bool(row: &PgRow, column: &str) -> bool {
    row.try_get::<bool, _>(column).unwrap_or(false)
}
fn pg_json(row: &PgRow, column: &str) -> Value {
    row.try_get::<Value, _>(column)
        .unwrap_or_else(|_| serde_json::json!({}))
}
fn pg_provider_account_value(row: &PgRow) -> Value {
    serde_json::json!({
        "id": pg_string(row, "id"),
        "accountNo": pg_string(row, "account_no"),
        "providerCode": pg_string(row, "provider_code"),
        "merchantId": pg_string(row, "merchant_id"),
        "accountName": pg_optional_string(row, "account_name"),
        "accountNameI18n": pg_json(row, "account_name_i18n"),
        "accountMode": pg_string(row, "account_mode"),
        "partnerProviderAccountId": pg_optional_string(row, "partner_provider_account_id"),
        "environment": pg_string(row, "environment"),
        "countryCode": pg_string(row, "country_code"),
        "settlementCurrency": pg_string(row, "settlement_currency"),
        "hasPrimarySecret": pg_bool(row, "has_primary_secret") || pg_string(row, "secret_ref").starts_with("database:"),
        "hasWebhookSecret": pg_bool(row, "has_webhook_secret") || pg_optional_string(row, "webhook_secret_ref").is_some_and(|value| value.starts_with("database:")),
        "hasCertificate": pg_bool(row, "has_certificate") || pg_optional_string(row, "certificate_ref").is_some_and(|value| value.starts_with("database:")),
        "credentialStorage": credential_storage(&pg_string(row, "secret_ref")),
        "capabilities": pg_json(row, "capabilities"),
        "metadata": pg_json(row, "metadata"),
        "status": pg_string(row, "status"),
        "createdAt": pg_string(row, "created_at"),
        "updatedAt": pg_string(row, "updated_at"),
    })
}
#[allow(clippy::result_large_err)]
fn validate_backend_write_payload(
    ctx: Option<&WebRequestContext>,
    headers: &HeaderMap,
    scope: &str,
    body: &impl Serialize,
    request_no_prefix: &str,
) -> Result<AppWriteCommandHeaders, Response> {
    validate_write_payload(headers, scope, body, |idempotency_key| {
        format!("{request_no_prefix}-{idempotency_key}")
    })
    .map_err(|error| backend_write_header_error(ctx, error))
}
fn backend_write_header_error(
    ctx: Option<&WebRequestContext>,
    error: WriteCommandHeaderError,
) -> Response {
    let message = match error {
        WriteCommandHeaderError::MissingHeader(name) => format!("{name} header is required"),
        WriteCommandHeaderError::InvalidHeader(message) => message.to_owned(),
    };
    validation(ctx, message)
}
fn current_timestamp_string() -> String {
    sqlx::types::chrono::Utc::now().to_rfc3339()
}
/// `****` + last-four preview of a credential value; empty when unset. The
/// preview lets operators confirm the installed credential version without
/// the plaintext ever crossing this endpoint.
fn masked_secret_preview(value: Option<&str>) -> String {
    let Some(secret) = value.map(str::trim).filter(|secret| !secret.is_empty()) else {
        return String::new();
    };
    let last4: String = secret
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("****{last4}")
}

/// Server-owned account number for a newly created provider account.
///
/// Format: `{providerCode}-{environment}-{12 hex}`, e.g.
/// `stripe-sandbox-7f3c1a9b2d40`. The readable prefix keeps the account
/// recognisable in lists, exports, and logs, while the random suffix makes two
/// generated numbers differ; the tenant-scoped unique index
/// (`tenant_id, COALESCE(organization_id, ''), account_no`) is the hard
/// guarantee that a duplicate can never be stored. Because operators no longer
/// type this value, a mistyped or copy-pasted number can no longer silently
/// overwrite another account through the upsert conflict path.
fn generate_provider_account_no(provider_code: &str, environment: &str) -> String {
    let token: String = sdkwork_utils_rust::uuid()
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(12)
        .collect();
    format!(
        "{}-{}-{}",
        account_no_segment(provider_code),
        account_no_segment(environment),
        token
    )
}

/// Normalizes one segment of a generated account number: lowercase ASCII
/// alphanumerics are kept, everything else collapses to `-`, and an empty
/// result falls back to `psp` so the number always has a readable prefix.
fn account_no_segment(value: &str) -> String {
    let segment: String = value
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = segment.trim_matches('-');
    if trimmed.is_empty() {
        "psp".to_owned()
    } else {
        trimmed.to_owned()
    }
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

#[cfg(test)]
mod masked_secret_preview_tests {
    use super::masked_secret_preview;

    #[test]
    fn route_rule_amount_bounds_accept_only_integer_minor_units() {
        use super::validate_optional_minor_units;

        assert_eq!(
            validate_optional_minor_units(None, Some("100".to_owned()), "amountMin")
                .ok()
                .flatten(),
            Some("100".to_owned())
        );
        assert_eq!(
            validate_optional_minor_units(None, None, "amountMin")
                .ok()
                .flatten(),
            None
        );
        // A major-unit decimal or a negative value is not a minor-unit amount:
        // rejecting it here keeps the `::bigint` bind from becoming a 500.
        assert!(
            validate_optional_minor_units(None, Some("10.00".to_owned()), "amountMin").is_err()
        );
        assert!(validate_optional_minor_units(None, Some("0.01".to_owned()), "amountMax").is_err());
        assert!(validate_optional_minor_units(None, Some("-1".to_owned()), "amountMin").is_err());
    }

    #[test]
    fn previews_keep_only_the_last_four_characters() {
        assert_eq!(
            masked_secret_preview(Some("sk_test_abcdef123456")),
            "****3456"
        );
    }

    #[test]
    fn unset_or_blank_credentials_are_empty() {
        assert_eq!(masked_secret_preview(None), "");
        assert_eq!(masked_secret_preview(Some("   ")), "");
    }

    #[test]
    fn short_secrets_stay_masked() {
        assert_eq!(masked_secret_preview(Some("abc")), "****abc");
    }
}

#[cfg(test)]
mod generated_account_no_tests {
    use super::{account_no_segment, generate_provider_account_no};

    #[test]
    fn generated_number_carries_a_readable_prefixed_suffix() {
        let account_no = generate_provider_account_no("stripe", "sandbox");
        let (prefix, token) = account_no
            .rsplit_once('-')
            .expect("generated number must have a suffix");
        assert_eq!(prefix, "stripe-sandbox");
        assert_eq!(token.len(), 12, "suffix must be 12 hex characters: {token}");
        assert!(
            token.chars().all(|character| character.is_ascii_hexdigit()),
            "suffix must be hexadecimal: {token}"
        );
    }

    #[test]
    fn generated_numbers_are_distinct_across_calls() {
        let first = generate_provider_account_no("wechat_pay", "production");
        let second = generate_provider_account_no("wechat_pay", "production");
        assert_ne!(
            first, second,
            "two create requests must never share a generated account number"
        );
    }

    #[test]
    fn segments_are_normalized_and_never_empty() {
        assert_eq!(account_no_segment("WeChat Pay"), "wechat-pay");
        assert_eq!(account_no_segment("  PRODUCTION  "), "production");
        assert_eq!(account_no_segment("///"), "psp");
        assert_eq!(account_no_segment(""), "psp");
    }

    #[test]
    fn a_credential_write_without_a_cipher_is_reported_as_unavailable() {
        // No secrets in the request: nothing to encrypt, nothing to report.
        assert!(super::credential_cipher_required_error(true, &[]).is_none());
        assert!(super::credential_cipher_required_error(false, &[]).is_none());
        // Cipher installed: the write proceeds.
        assert!(super::credential_cipher_required_error(true, &["primary_secret"]).is_none());
        // Cipher missing: a 503 with an actionable message, not a generic 500.
        let error =
            super::credential_cipher_required_error(false, &["primary_secret", "certificate"])
                .expect("a credential write must be refused without a cipher");
        assert_eq!(
            "payment credential encryption is not configured on this host; install the credential cipher before saving secrets",
            error.message()
        );
    }
    fn admin_account_mode_is_direct_or_partner() {
        assert!(super::validate_admin_account_mode(None, Some("direct")).is_ok());
        assert!(super::validate_admin_account_mode(None, Some("Partner")).is_ok());
        assert!(super::validate_admin_account_mode(None, Some("isv")).is_err());
        // Omitted keeps the stored mode.
        assert!(super::validate_admin_account_mode(None, None).is_ok());
        assert!(super::validate_admin_account_mode(None, Some("  ")).is_ok());
    }
    fn admin_environment_is_bounded_by_the_deployable_set() {
        assert!(super::validate_admin_environment(None, Some("Production")).is_ok());
        assert!(super::validate_admin_environment(None, Some(" sandbox ")).is_ok());
        assert!(super::validate_admin_environment(None, Some("staging")).is_err());
        // An omitted environment stays valid: updates keep the stored value.
        assert!(super::validate_admin_environment(None, None).is_ok());
        assert!(super::validate_admin_environment(None, Some("   ")).is_ok());
    }
    fn admin_status_is_bounded_by_its_vocabulary() {
        // A typo must answer 400 with the accepted values, not become a 500 from
        // the table's CHECK constraint.
        assert!(super::require_admin_status(
            None,
            Some("ACTIVE".to_owned()),
            "status",
            &["active", "inactive"]
        )
        .is_ok());
        assert!(super::require_admin_status(
            None,
            Some(" inactive ".to_owned()),
            "status",
            &["active", "inactive"]
        )
        .is_ok());
        // Create defaults to active.
        assert_eq!(
            super::require_admin_status(None, None, "status", &["active", "inactive"])
                .expect("default"),
            "active"
        );
        assert!(super::require_admin_status(
            None,
            Some("enabled".to_owned()),
            "status",
            super::ADMIN_ACTIVE_STATUSES
        )
        .is_err());
        // `deprecated` is legitimate in the table; `disabled` is not.
        assert!(super::require_admin_status(
            None,
            Some("deprecated".to_owned()),
            "status",
            super::ADMIN_ACTIVE_STATUSES
        )
        .is_ok());
        assert!(super::require_admin_status(
            None,
            Some("disabled".to_owned()),
            "status",
            super::ADMIN_ACTIVE_STATUSES
        )
        .is_err());
    }
}

#[cfg(test)]
mod route_rule_dimension_tests {
    use super::ensure_route_rule_dimensions_supported;

    #[test]
    fn unsupported_route_rule_dimensions_fail_closed() {
        assert!(ensure_route_rule_dimensions_supported(None, None, None, None).is_ok());
        assert!(ensure_route_rule_dimensions_supported(
            Some("  "),
            Some(""),
            None,
            Some(" ")
        )
        .is_ok());
        for (purchase_type, country_code, user_segment, risk_level) in [
            (Some("membership"), None, None, None),
            (None, Some("CN"), None, None),
            (None, None, Some("vip"), None),
            (None, None, None, Some("low")),
        ] {
            assert!(
                ensure_route_rule_dimensions_supported(
                    purchase_type,
                    country_code,
                    user_segment,
                    risk_level
                )
                .is_err()
            );
        }
    }
}
