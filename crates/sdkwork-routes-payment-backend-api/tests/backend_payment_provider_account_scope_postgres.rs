//! Organization-scope regression cover for the `payments.providerAccounts`
//! backend Rust API.
//!
//! These tests drive the production admin and integration routers against a real
//! PostgreSQL schema built from the committed payment baseline. They prove:
//!
//! * an `ORGANIZATION` login lists/reads/updates/deletes/tests/rotates only its
//!   own provider accounts and never the tenant-global `0` rows or another
//!   organization's rows;
//! * a `TENANT` login binds only the sentinel `organization_id = '0'` rows and
//!   never every organization;
//! * provider-account creation, credential rows, and audit records carry the
//!   caller's resolved organization scope.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Extension;
use http_body_util::BodyExt;
use sdkwork_iam_context_service::{
    AuthLevel, DeploymentMode, Environment, IamAppContext, IamUserSurface,
};
use sdkwork_payment_providers::{
    install_payment_credential_cipher, payment_credential_cipher, CredentialCipherScope,
    LocalFilePaymentCredentialCipher,
};
use sdkwork_routes_payment_backend_api::backend_payment_admin_router_with_postgres_pool;
use sdkwork_routes_payment_backend_api::backend_payment_integration_router::backend_payment_integration_router_with_postgres_pool;
use sqlx::postgres::{PgPool, PgPoolOptions};
use sqlx::Row;
use tower::ServiceExt;

const TENANT: &str = "100001";
const ORG_ZERO: &str = "0";
const ORG_A: &str = "101";
const ORG_B: &str = "202";

static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(1);

fn next_request_key(prefix: &str) -> String {
    format!(
        "{prefix}-{}",
        REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

fn test_database_url() -> Option<String> {
    std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()
}

async fn scope_pool(label: &str) -> Option<PgPool> {
    let base = test_database_url()?;
    let schema = format!(
        "payment_provider_account_scope_{}_{}",
        std::process::id(),
        label
    );
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .after_connect({
            let schema = schema.clone();
            move |connection, _| {
                let schema = schema.clone();
                Box::pin(async move {
                    sqlx::query(sqlx::AssertSqlSafe(format!(
                        "SET search_path TO {schema}, public"
                    )))
                    .execute(connection)
                    .await?;
                    Ok(())
                })
            }
        })
        .connect(&base)
        .await
        .expect("connect test postgres");

    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE"
    )))
    .execute(&pool)
    .await
    .expect("drop stale schema");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&pool)
        .await
        .expect("create schema");
    sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
        "../../../database/ddl/baseline/postgres/0001_payment_baseline.sql"
    )))
    .execute(&pool)
    .await
    .expect("apply payment baseline");
    Some(pool)
}

fn install_test_cipher() {
    let cipher = Arc::new(
        LocalFilePaymentCredentialCipher::from_key_material(
            b"payment-provider-account-scope-test-master-key".to_vec(),
        )
        .expect("credential cipher"),
    );
    // The cipher is process-global; the first test installs it and later tests
    // in this binary reuse the same instance.
    let _ = install_payment_credential_cipher(cipher);
}

fn member_context(organization_id: &str) -> IamAppContext {
    let mut context = IamAppContext::new(
        TENANT,
        Some(organization_id),
        "1",
        "session-1",
        "sdkwork-payment",
        Environment::Dev,
        DeploymentMode::Saas,
        AuthLevel::Password,
        vec![format!("tenant:{TENANT}")],
        vec![
            "commerce.payments.provider_accounts.read".to_owned(),
            "commerce.payments.provider_accounts.create".to_owned(),
            "commerce.payments.provider_accounts.update".to_owned(),
            "commerce.payments.provider_accounts.delete".to_owned(),
            "commerce.payments.provider_accounts.test".to_owned(),
            "commerce.payments.provider_accounts.credentials.rotate".to_owned(),
        ],
    );
    context.user_surface = IamUserSurface {
        app: true,
        organization_member: true,
    };
    context
}

async fn seed_accounts(pool: &PgPool) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_provider_account
            (id, tenant_id, organization_id, account_no, provider_code, merchant_id,
             account_name, environment, country_code, settlement_currency, secret_ref, status)
        VALUES
            ('acct-zero', '100001', '0', 'acct-zero', 'sandbox', 'merchant-zero',
             'Tenant zero', 'sandbox', 'CN', 'CNY', 'env:zero', 'active'),
            ('acct-a', '100001', '101', 'acct-a', 'sandbox', 'merchant-a',
             'Org A', 'sandbox', 'CN', 'CNY', 'env:a', 'active'),
            ('acct-b', '100001', '202', 'acct-b', 'sandbox', 'merchant-b',
             'Org B', 'sandbox', 'CN', 'CNY', 'env:b', 'active'),
            ('acct-other-tenant', '200002', '101', 'acct-other-tenant', 'sandbox', 'merchant-other',
             'Other tenant', 'sandbox', 'CN', 'CNY', 'env:other', 'active')
        "#
        .to_string(),
    ))
    .execute(pool)
    .await
    .expect("seed provider accounts");
}

async fn insert_credential_row(
    pool: &PgPool,
    organization_id: &str,
    provider_account_id: &str,
    credential_kind: &str,
    plaintext: &str,
) {
    let encrypted = payment_credential_cipher()
        .expect("credential cipher")
        .encrypt(
            CredentialCipherScope {
                tenant_id: TENANT,
                provider_account_id,
                credential_kind,
            },
            plaintext,
        )
        .expect("encrypt fixture credential");
    let id = format!("cred-{organization_id}-{provider_account_id}-{credential_kind}");
    sqlx::query(
        "INSERT INTO commerce_payment_provider_credential \
         (id, tenant_id, organization_id, provider_account_id, credential_kind, ciphertext, \
          encryption_key_id, encryption_algorithm, fingerprint_sha256, status, version) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'active', 1)",
    )
    .bind(&id)
    .bind(TENANT)
    .bind(organization_id)
    .bind(provider_account_id)
    .bind(credential_kind)
    .bind(&encrypted.ciphertext)
    .bind(&encrypted.encryption_key_id)
    .bind(&encrypted.encryption_algorithm)
    .bind(&encrypted.fingerprint_sha256)
    .execute(pool)
    .await
    .expect("insert credential fixture");
}

async fn admin_request(
    pool: &PgPool,
    organization_id: &str,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
) -> (StatusCode, String) {
    let router = backend_payment_admin_router_with_postgres_pool(pool.clone())
        .layer(Extension(member_context(organization_id)));
    let mut builder = Request::builder().method(method).uri(uri);
    let request_body = match body {
        Some(value) => {
            builder = builder
                .header("content-type", "application/json")
                .header("Idempotency-Key", next_request_key("idem"))
                .header("X-Request-Id", next_request_key("req"));
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = router
        .oneshot(builder.body(request_body).expect("request"))
        .await
        .expect("admin router must answer");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("admin response body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn integration_request(
    pool: &PgPool,
    organization_id: &str,
    uri: &str,
    body: serde_json::Value,
) -> (StatusCode, String) {
    let router = backend_payment_integration_router_with_postgres_pool(pool.clone())
        .layer(Extension(member_context(organization_id)));
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("Idempotency-Key", next_request_key("idem"))
        .header("X-Request-Id", next_request_key("req"))
        .body(Body::from(body.to_string()))
        .expect("request");
    let response = router
        .oneshot(request)
        .await
        .expect("integration router must answer");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("integration response body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn provider_account_ids(raw: &str) -> Vec<String> {
    let body: serde_json::Value =
        serde_json::from_str(raw).unwrap_or_else(|_| panic!("expected JSON: {raw}"));
    body.pointer("/data/items")
        .and_then(serde_json::Value::as_array)
        .unwrap_or_else(|| panic!("expected data.items array: {raw}"))
        .iter()
        .map(|item| {
            item["id"]
                .as_str()
                .unwrap_or_else(|| panic!("missing account id: {raw}"))
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn list_provider_accounts_is_bound_to_the_resolved_organization_scope() {
    let Some(pool) = scope_pool("list").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_accounts(&pool).await;
    install_test_cipher();
    // A credential row whose organization does not match its account must not
    // contribute to the list's has_* probes.
    insert_credential_row(
        &pool,
        ORG_A,
        "acct-a",
        "primary_secret",
        "sk-own-org-secret-1111",
    )
    .await;
    insert_credential_row(
        &pool,
        ORG_B,
        "acct-a",
        "webhook_secret",
        "sk-foreign-org-secret-2222",
    )
    .await;
    let uri = "/backend/v3/api/payments/provider_accounts?page_size=50";

    let (status, raw) = admin_request(&pool, ORG_A, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "org A list failed: {raw}");
    assert_eq!(
        provider_account_ids(&raw),
        vec!["acct-a"],
        "org A must see only its own provider account: {raw}"
    );
    let body: serde_json::Value = serde_json::from_str(&raw).expect("org A list JSON");
    assert_eq!(
        body.pointer("/data/items/0/hasPrimarySecret"),
        Some(&serde_json::json!(true)),
        "org A's own credential must be reported: {raw}"
    );
    assert_eq!(
        body.pointer("/data/items/0/hasWebhookSecret"),
        Some(&serde_json::json!(false)),
        "the list has_* probes must bind credential.organization_id: {raw}"
    );

    let (status, raw) = admin_request(&pool, ORG_B, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "org B list failed: {raw}");
    assert_eq!(
        provider_account_ids(&raw),
        vec!["acct-b"],
        "org B must see only its own provider account: {raw}"
    );

    let (status, raw) = admin_request(&pool, ORG_ZERO, "GET", uri, None).await;
    assert_eq!(status, StatusCode::OK, "tenant list failed: {raw}");
    assert_eq!(
        provider_account_ids(&raw),
        vec!["acct-zero"],
        "a TENANT login must bind only the tenant-global 0 rows: {raw}"
    );

    // A declared search filter narrows inside the resolved scope; it cannot be
    // used to reach another organization's row.
    let (status, raw) = admin_request(
        &pool,
        ORG_A,
        "GET",
        "/backend/v3/api/payments/provider_accounts?q=Org%20B",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "filtered list failed: {raw}");
    assert!(
        provider_account_ids(&raw).is_empty(),
        "org A saw org B through q: {raw}"
    );
}

#[tokio::test]
async fn provider_account_create_uses_the_resolved_organization_and_scoped_identity() {
    let Some(pool) = scope_pool("create").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    install_test_cipher();

    let payload = |account_name: &str| {
        serde_json::json!({
            "accountNo": "shared-account-no",
            "providerCode": "sandbox",
            "merchantId": "merchant-shared",
            "accountName": account_name,
            "environment": "sandbox",
            "countryCode": "CN",
            "settlementCurrency": "CNY",
            "primarySecret": "sk-create-scope-secret",
        })
    };

    for (organization_id, account_name) in [
        (ORG_A, "Created by A"),
        (ORG_B, "Created by B"),
        (ORG_ZERO, "Created by tenant"),
    ] {
        let (status, raw) = admin_request(
            &pool,
            organization_id,
            "POST",
            "/backend/v3/api/payments/provider_accounts",
            Some(payload(account_name)),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CREATED,
            "create for scope {organization_id} failed: {raw}"
        );
    }

    let rows = sqlx::query(
        "SELECT id, organization_id FROM commerce_payment_provider_account \
         WHERE tenant_id = $1 AND account_no = $2 ORDER BY organization_id",
    )
    .bind(TENANT)
    .bind("shared-account-no")
    .fetch_all(&pool)
    .await
    .expect("read created provider accounts");
    let scoped: Vec<(String, String)> = rows
        .iter()
        .map(|row| {
            (
                row.get::<String, _>("organization_id"),
                row.get::<String, _>("id"),
            )
        })
        .collect();
    assert_eq!(
        scoped
            .iter()
            .map(|(organization_id, _)| organization_id.as_str())
            .collect::<Vec<_>>(),
        vec!["0", ORG_A, ORG_B],
        "the same accountNo must be stored once per resolved organization scope"
    );
    let ids: HashSet<&str> = scoped.iter().map(|(_, id)| id.as_str()).collect();
    assert_eq!(
        ids.len(),
        3,
        "provider account ids must not collide across organizations"
    );

    for (organization_id, id) in &scoped {
        let audit_organization: String = sqlx::query_scalar(
            "SELECT organization_id FROM commerce_payment_admin_audit_log \
             WHERE resource_id = $1 AND action = 'provider_account.create' \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .expect("provider account create audit row");
        assert_eq!(
            &audit_organization, organization_id,
            "the create audit record must carry the caller's resolved organization"
        );
    }
}

#[tokio::test]
async fn provider_account_update_delete_and_test_are_bound_to_organization_scope() {
    let Some(pool) = scope_pool("mutations").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_accounts(&pool).await;

    // Org A cannot update org B or tenant-global 0 rows.
    for (target, expected_name) in [("acct-b", "Org B"), ("acct-zero", "Tenant zero")] {
        let (status, raw) = admin_request(
            &pool,
            ORG_A,
            "PATCH",
            &format!("/backend/v3/api/payments/provider_accounts/{target}"),
            Some(serde_json::json!({ "accountName": "cross-org update" })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "org A updated {target}: {raw}"
        );
        let account_name: String = sqlx::query_scalar(
            "SELECT account_name FROM commerce_payment_provider_account WHERE id = $1",
        )
        .bind(target)
        .fetch_one(&pool)
        .await
        .expect("read untouched account name");
        assert_eq!(
            account_name, expected_name,
            "foreign update changed {target}"
        );
    }

    let (status, raw) = admin_request(
        &pool,
        ORG_A,
        "PATCH",
        "/backend/v3/api/payments/provider_accounts/acct-a",
        Some(serde_json::json!({ "accountName": "Org A updated" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "own update failed: {raw}");
    let account_name: String = sqlx::query_scalar(
        "SELECT account_name FROM commerce_payment_provider_account WHERE id = 'acct-a'",
    )
    .fetch_one(&pool)
    .await
    .expect("read updated account name");
    assert_eq!(account_name, "Org A updated");

    let (status, raw) = admin_request(
        &pool,
        ORG_ZERO,
        "PATCH",
        "/backend/v3/api/payments/provider_accounts/acct-a",
        Some(serde_json::json!({ "accountName": "tenant update" })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "tenant updated org A: {raw}");

    // Test: a foreign target is not found and is left untouched; the caller's
    // own account is testable. A tenant login only reaches the 0 row.
    let (status, raw) = integration_request(
        &pool,
        ORG_A,
        "/backend/v3/api/payments/provider_accounts/acct-b/test",
        serde_json::json!({ "dryRun": true }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "org A tested org B: {raw}");
    let b_test_status: Option<String> = sqlx::query_scalar(
        "SELECT last_test_status FROM commerce_payment_provider_account WHERE id = 'acct-b'",
    )
    .fetch_one(&pool)
    .await
    .expect("read org B test status");
    assert_eq!(b_test_status, None, "a foreign test changed org B");

    let (status, raw) = integration_request(
        &pool,
        ORG_A,
        "/backend/v3/api/payments/provider_accounts/acct-a/test",
        serde_json::json!({ "dryRun": true }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "org A test failed: {raw}");
    let a_test_status: Option<String> = sqlx::query_scalar(
        "SELECT last_test_status FROM commerce_payment_provider_account WHERE id = 'acct-a'",
    )
    .fetch_one(&pool)
    .await
    .expect("read org A test status");
    assert!(
        a_test_status.is_some(),
        "own test did not update the account"
    );

    let (status, raw) = integration_request(
        &pool,
        ORG_ZERO,
        "/backend/v3/api/payments/provider_accounts/acct-a/test",
        serde_json::json!({ "dryRun": true }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "tenant tested org A: {raw}");
    let (status, raw) = integration_request(
        &pool,
        ORG_ZERO,
        "/backend/v3/api/payments/provider_accounts/acct-zero/test",
        serde_json::json!({ "dryRun": true }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "tenant test of the 0 row failed: {raw}"
    );

    // Delete: neither a foreign organization nor a tenant may delete another
    // scope's account; deleting one's own account succeeds and is audited in
    // the resolved scope.
    for (organization_id, target) in [
        (ORG_A, "acct-b"),
        (ORG_A, "acct-zero"),
        (ORG_ZERO, "acct-a"),
    ] {
        let (status, raw) = admin_request(
            &pool,
            organization_id,
            "DELETE",
            &format!("/backend/v3/api/payments/provider_accounts/{target}"),
            None,
        )
        .await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "scope {organization_id} deleted {target}: {raw}"
        );
    }
    let b_deleted_at: Option<String> = sqlx::query_scalar(
        "SELECT deleted_at::text FROM commerce_payment_provider_account WHERE id = 'acct-b'",
    )
    .fetch_one(&pool)
    .await
    .expect("read org B deleted_at");
    assert_eq!(b_deleted_at, None, "a foreign delete soft-deleted org B");
    let a_deleted_at: Option<String> = sqlx::query_scalar(
        "SELECT deleted_at::text FROM commerce_payment_provider_account WHERE id = 'acct-a'",
    )
    .fetch_one(&pool)
    .await
    .expect("read org A deleted_at before own delete");
    assert_eq!(a_deleted_at, None, "tenant delete soft-deleted org A");

    let (status, raw) = admin_request(
        &pool,
        ORG_A,
        "DELETE",
        "/backend/v3/api/payments/provider_accounts/acct-a",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "own delete failed: {raw}");
    let deleted_at: Option<String> = sqlx::query_scalar(
        "SELECT deleted_at::text FROM commerce_payment_provider_account WHERE id = 'acct-a'",
    )
    .fetch_one(&pool)
    .await
    .expect("read org A deleted_at");
    assert!(
        deleted_at.is_some(),
        "own delete did not soft-delete the account"
    );
    let audit_organization: String = sqlx::query_scalar(
        "SELECT organization_id FROM commerce_payment_admin_audit_log \
         WHERE resource_id = 'acct-a' AND action = 'provider_account.delete' \
         ORDER BY created_at DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("provider account delete audit row");
    assert_eq!(audit_organization, ORG_A);
}

#[tokio::test]
async fn provider_account_credentials_and_rotation_are_bound_to_organization_scope() {
    let Some(pool) = scope_pool("credentials").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_accounts(&pool).await;
    install_test_cipher();

    // A mismatched credential row on an org-A account must not be readable by
    // org A: the credential table query binds organization_id too.
    insert_credential_row(
        &pool,
        ORG_B,
        "acct-a",
        "primary_secret",
        "sk-cross-org-fixture-AAAA",
    )
    .await;
    let (status, raw) = admin_request(
        &pool,
        ORG_A,
        "GET",
        "/backend/v3/api/payments/provider_accounts/acct-a/credentials",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "org A masked read of its own account failed: {raw}"
    );
    let body: serde_json::Value = serde_json::from_str(&raw).expect("org A credentials JSON");
    assert_eq!(
        body.pointer("/data/item/primarySecret")
            .and_then(serde_json::Value::as_str),
        Some(""),
        "the credential read must not include an organization-B credential row: {raw}"
    );
    assert!(!raw.contains("AAAA"));

    // Org A cannot rotate org B's credentials.
    let (status, raw) = integration_request(
        &pool,
        ORG_A,
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-org-a-attempt-XXXX" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "org A rotated org B: {raw}");
    let foreign_credentials: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_provider_credential \
         WHERE tenant_id = $1 AND provider_account_id = 'acct-b'",
    )
    .bind(TENANT)
    .fetch_one(&pool)
    .await
    .expect("count org B credentials");
    assert_eq!(
        foreign_credentials, 0,
        "a foreign rotate wrote a credential"
    );

    // Org B rotates its own credentials; the stored active ciphertext is then
    // the baseline for proving a later foreign rotate did not change anything.
    let (status, raw) = integration_request(
        &pool,
        ORG_B,
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-org-b-secret-BBBB" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "org B rotate failed: {raw}");
    let ciphertext_before: String = sqlx::query_scalar(
        "SELECT ciphertext FROM commerce_payment_provider_credential \
         WHERE tenant_id = $1 AND organization_id = $2 AND provider_account_id = 'acct-b' \
           AND credential_kind = 'primary_secret' AND status = 'active'",
    )
    .bind(TENANT)
    .bind(ORG_B)
    .fetch_one(&pool)
    .await
    .expect("read org B active credential");
    let active_before: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_provider_credential \
         WHERE tenant_id = $1 AND provider_account_id = 'acct-b' AND status = 'active'",
    )
    .bind(TENANT)
    .fetch_one(&pool)
    .await
    .expect("count org B active credentials");

    let (status, raw) = integration_request(
        &pool,
        ORG_A,
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-org-a-attempt-YYYY" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "org A rotated org B: {raw}");
    let ciphertext_after: String = sqlx::query_scalar(
        "SELECT ciphertext FROM commerce_payment_provider_credential \
         WHERE tenant_id = $1 AND organization_id = $2 AND provider_account_id = 'acct-b' \
           AND credential_kind = 'primary_secret' AND status = 'active'",
    )
    .bind(TENANT)
    .bind(ORG_B)
    .fetch_one(&pool)
    .await
    .expect("read org B active credential after foreign rotate");
    let active_after: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_provider_credential \
         WHERE tenant_id = $1 AND provider_account_id = 'acct-b' AND status = 'active'",
    )
    .bind(TENANT)
    .fetch_one(&pool)
    .await
    .expect("count org B active credentials after foreign rotate");
    assert_eq!(ciphertext_before, ciphertext_after);
    assert_eq!(active_before, active_after);

    let (status, raw) = admin_request(
        &pool,
        ORG_A,
        "GET",
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "org A read org B credentials: {raw}"
    );
    assert!(
        !raw.contains("BBBB"),
        "a foreign credential read leaked a masked preview: {raw}"
    );
    let (status, raw) = admin_request(
        &pool,
        ORG_ZERO,
        "GET",
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "tenant read org B credentials: {raw}"
    );
    let (status, raw) = integration_request(
        &pool,
        ORG_ZERO,
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-tenant-attempt-ZZZZ" }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "tenant rotated org B: {raw}");

    let (status, raw) = admin_request(
        &pool,
        ORG_B,
        "GET",
        "/backend/v3/api/payments/provider_accounts/acct-b/credentials",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "org B masked read failed: {raw}");
    assert!(
        raw.contains("****BBBB"),
        "org B did not receive its own masked preview: {raw}"
    );

    // A tenant login rotates and reads only the tenant-global 0 account.
    let (status, raw) = integration_request(
        &pool,
        ORG_ZERO,
        "/backend/v3/api/payments/provider_accounts/acct-zero/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-tenant-secret-0000" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "tenant rotate of the 0 row failed: {raw}"
    );
    let (status, raw) = admin_request(
        &pool,
        ORG_ZERO,
        "GET",
        "/backend/v3/api/payments/provider_accounts/acct-zero/credentials",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "tenant masked read of the 0 row failed: {raw}"
    );
    assert!(
        raw.contains("****0000"),
        "tenant did not receive the 0 row's masked preview: {raw}"
    );
    let (status, raw) = integration_request(
        &pool,
        ORG_A,
        "/backend/v3/api/payments/provider_accounts/acct-zero/credentials/rotate",
        serde_json::json!({ "primarySecret": "sk-org-a-attempt-WWWW" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "org A rotated the 0 row: {raw}"
    );

    // Credential rotation and masked reveal audits must carry the caller's
    // resolved organization and never a foreign scope.
    let b_rotate_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_admin_audit_log \
         WHERE tenant_id = $1 AND organization_id = $2 AND resource_id = 'acct-b' \
           AND action = 'payment_provider_credential.rotate'",
    )
    .bind(TENANT)
    .bind(ORG_B)
    .fetch_one(&pool)
    .await
    .expect("count org B rotate audits");
    assert!(
        b_rotate_audits >= 1,
        "the dedicated rotate route must be audited"
    );
    let b_reveal_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_admin_audit_log \
         WHERE tenant_id = $1 AND organization_id = $2 AND resource_id = 'acct-b' \
           AND action = 'payment_provider_credential.reveal'",
    )
    .bind(TENANT)
    .bind(ORG_B)
    .fetch_one(&pool)
    .await
    .expect("count org B reveal audits");
    assert!(b_reveal_audits >= 1, "the masked read must be audited");
    let zero_rotate_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_admin_audit_log \
         WHERE tenant_id = $1 AND organization_id = $2 AND resource_id = 'acct-zero' \
           AND action = 'payment_provider_credential.rotate'",
    )
    .bind(TENANT)
    .bind(ORG_ZERO)
    .fetch_one(&pool)
    .await
    .expect("count tenant rotate audits");
    assert!(
        zero_rotate_audits >= 1,
        "the tenant 0-row rotate must be audited"
    );
    let foreign_audits: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM commerce_payment_admin_audit_log \
         WHERE tenant_id = $1 \
           AND ((resource_id = 'acct-b' AND organization_id <> $2) \
             OR (resource_id = 'acct-zero' AND organization_id <> $3))",
    )
    .bind(TENANT)
    .bind(ORG_B)
    .bind(ORG_ZERO)
    .fetch_one(&pool)
    .await
    .expect("count foreign provider-account audits");
    assert_eq!(
        foreign_audits, 0,
        "provider-account credential audits must stay in the resolved organization"
    );
}
