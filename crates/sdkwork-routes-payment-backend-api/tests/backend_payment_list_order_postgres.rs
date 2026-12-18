//! Default ordering for the payment admin list surfaces.
//!
//! Lists whose administrator-configured key is `sort_order` or `priority` keep
//! that key as the primary order and fall back to `created_at DESC, id DESC`
//! (and the configured-domain scope order) when keys are equal. Lists without a
//! configured order key default to `created_at DESC, id DESC`.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Extension;
use http_body_util::BodyExt;
use sdkwork_iam_context_service::{
    AuthLevel, DeploymentMode, Environment, IamAppContext, IamUserSurface,
};
use sdkwork_payment_repository_sqlx::PostgresCommercePaymentMethodStore;
use sdkwork_payment_service::PaymentMethodListQuery;
use sdkwork_routes_payment_backend_api::backend_payment_admin_router_with_postgres_pool;
use sdkwork_routes_payment_backend_api::backend_payment_integration_router::backend_payment_integration_router_with_postgres_pool;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tower::ServiceExt;

fn test_database_url() -> Option<String> {
    std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()
}

async fn list_pool(label: &str) -> Option<PgPool> {
    let base = test_database_url()?;
    let schema = format!("payment_list_order_{}_{}", std::process::id(), label);
    let pool = PgPoolOptions::new()
        .max_connections(2)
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

fn backend_member_context() -> IamAppContext {
    let mut context = IamAppContext::new(
        "100001",
        None,
        "1",
        "session-1",
        "sdkwork-payment",
        Environment::Dev,
        DeploymentMode::Saas,
        AuthLevel::Password,
        vec!["tenant:100001".to_owned()],
        vec!["commerce.payments.read".to_owned()],
    );
    context.user_surface = IamUserSurface {
        app: true,
        organization_member: true,
    };
    context
}

async fn get_json(router: &axum::Router, uri: &str) -> serde_json::Value {
    let response = router
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .expect("router must answer");
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        status,
        StatusCode::OK,
        "GET {uri} failed: {}",
        String::from_utf8_lossy(&bytes)
    );
    serde_json::from_slice(&bytes).expect("response must be JSON")
}

fn item_ids(body: &serde_json::Value) -> Vec<&str> {
    body.pointer("/data/items")
        .and_then(serde_json::Value::as_array)
        .expect("data.items must be an array")
        .iter()
        .map(|item| item.get("id").and_then(serde_json::Value::as_str).expect("item id"))
        .collect()
}

async fn seed_methods(pool: &PgPool) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_method
            (id, tenant_id, organization_id, method_key, display_name, provider_code,
             status, sort_order, scope, currency_code, idempotency_key, created_at)
        VALUES
            ('m-old', '100001', '0', 'old', 'Old', 'wechat', 'active', 0, 'tenant', 'CNY', 'idem-old', '2026-01-01T00:00:00Z'),
            ('m-a', '100001', '0', 'a', 'A', 'wechat', 'active', 5, 'tenant', 'CNY', 'idem-a', '2026-02-01T00:00:00Z'),
            ('m-b', '100001', '0', 'b', 'B', 'wechat', 'active', 5, 'tenant', 'CNY', 'idem-b', '2026-03-01T00:00:00Z'),
            ('m-c', '100001', '0', 'c', 'C', 'wechat', 'active', 5, 'tenant', 'CNY', 'idem-c', '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(pool)
    .await
    .expect("seed payment methods");
}

#[tokio::test]
async fn configured_method_sort_order_keeps_newest_as_the_tie_breaker() {
    let Some(pool) = list_pool("methods").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_methods(&pool).await;
    let router = backend_payment_admin_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));

    let body = get_json(&router, "/backend/v3/api/payments/methods?page=1&page_size=50").await;
    assert_eq!(
        item_ids(&body),
        vec!["m-old", "m-c", "m-b", "m-a"],
        "methods must keep sort_order ASC first and use created_at DESC, id DESC for ties"
    );
}

#[tokio::test]
async fn public_method_list_keeps_sort_order_and_breaks_ties_newest_first() {
    let Some(pool) = list_pool("public_methods").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    seed_methods(&pool).await;

    let store = PostgresCommercePaymentMethodStore::new(pool);
    let page = store
        .list_payment_methods(PaymentMethodListQuery {
            tenant_id: "100001".to_owned(),
            organization_id: Some("0".to_owned()),
            offset: 0,
            limit: 50,
            scene_code_filter: None,
        })
        .await
        .expect("list payment methods");
    let ids: Vec<&str> = page.items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["m-old", "m-c", "m-b", "m-a"],
        "the public method list must keep sort_order ASC first and break ties newest first"
    );
}

#[tokio::test]
async fn configured_channel_priority_keeps_newest_as_the_tie_breaker() {
    let Some(pool) = list_pool("channels").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_provider_account
            (id, tenant_id, organization_id, account_no, provider_code, account_name, secret_ref)
        VALUES ('acct-1', '100001', '0', 'ACCT-1', 'wechat', 'Account', 'legacy:ref');
        INSERT INTO commerce_payment_channel
            (id, tenant_id, organization_id, channel_no, channel_name, provider_account_id,
             provider_code, scene_code, currency_code, status, priority, created_at)
        VALUES
            ('ch-old', '100001', '0', 'CH-OLD', 'Old', 'acct-1', 'wechat', 'api', 'CNY', 'active', 0, '2026-01-01T00:00:00Z'),
            ('ch-a', '100001', '0', 'CH-A', 'A', 'acct-1', 'wechat', 'api', 'CNY', 'active', 5, '2026-02-01T00:00:00Z'),
            ('ch-b', '100001', '0', 'CH-B', 'B', 'acct-1', 'wechat', 'api', 'CNY', 'active', 5, '2026-03-01T00:00:00Z'),
            ('ch-c', '100001', '0', 'CH-C', 'C', 'acct-1', 'wechat', 'api', 'CNY', 'active', 5, '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(&pool)
    .await
    .expect("seed payment channels");

    let router = backend_payment_admin_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));
    let body = get_json(&router, "/backend/v3/api/payments/channels?page=1&page_size=50").await;
    assert_eq!(
        item_ids(&body),
        vec!["ch-old", "ch-c", "ch-b", "ch-a"],
        "channels must keep priority ASC first and use created_at DESC, id DESC for ties"
    );
}

#[tokio::test]
async fn configured_checkout_scene_priority_keeps_newest_as_the_tie_breaker() {
    let Some(pool) = list_pool("checkout_scene").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_checkout_scene_policy
            (id, tenant_id, organization_id, scene, app_architecture, os_family,
             payment_method, product_code, status, priority, created_at)
        VALUES
            ('p-old', '100001', '0', 'checkout', 'any', 'any', 'old', 'product-old', 'active', 10, '2026-01-01T00:00:00Z'),
            ('p-a', '100001', '0', 'checkout', 'any', 'any', 'a', 'product-a', 'active', 50, '2026-02-01T00:00:00Z'),
            ('p-b', '100001', '0', 'checkout', 'any', 'any', 'b', 'product-b', 'active', 50, '2026-03-01T00:00:00Z'),
            ('p-c', '100001', '0', 'checkout', 'any', 'any', 'c', 'product-c', 'active', 50, '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(&pool)
    .await
    .expect("seed checkout scene policies");

    let router = backend_payment_admin_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));
    let body = get_json(
        &router,
        "/backend/v3/api/payments/checkout_scene_policies?page=1&page_size=50",
    )
    .await;
    assert_eq!(
        item_ids(&body),
        vec!["p-old", "p-c", "p-b", "p-a"],
        "checkout scene policies must keep priority ASC first and use created_at DESC, id DESC for ties"
    );
}

#[tokio::test]
async fn configured_notify_domain_sort_order_keeps_newest_as_the_tie_breaker() {
    let Some(pool) = list_pool("notify_domains").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_notify_domain
            (id, tenant_id, organization_id, protocol, hostname, is_default, status, sort_order, created_at)
        VALUES
            ('nd-old', '100001', '0', 'https', 'old.example.com', FALSE, 'active', 0, '2026-01-01T00:00:00Z'),
            ('nd-a', '100001', '0', 'https', 'a.example.com', FALSE, 'active', 5, '2026-02-01T00:00:00Z'),
            ('nd-b', '100001', '0', 'https', 'b.example.com', FALSE, 'active', 5, '2026-03-01T00:00:00Z'),
            ('nd-c', '100001', '0', 'https', 'c.example.com', FALSE, 'active', 5, '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(&pool)
    .await
    .expect("seed notify domains");

    let router = backend_payment_admin_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));
    let body = get_json(&router, "/backend/v3/api/payments/notify_domains?page=1&page_size=50").await;
    assert_eq!(
        item_ids(&body),
        vec!["nd-old", "nd-c", "nd-b", "nd-a"],
        "notify domains must keep sort_order ASC first and use created_at DESC, id DESC for ties"
    );
}

#[tokio::test]
async fn sub_merchants_and_certificates_default_to_newest_created_first() {
    let Some(pool) = list_pool("integration").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        INSERT INTO commerce_payment_provider_account
            (id, tenant_id, organization_id, account_no, provider_code, account_name, secret_ref)
        VALUES ('acct-1', '100001', '0', 'ACCT-1', 'wechat', 'Account', 'legacy:ref');
        INSERT INTO commerce_payment_sub_merchant
            (id, tenant_id, organization_id, provider_account_id, external_sub_merchant_id,
             display_name, status, created_at)
        VALUES
            ('sm-old', '100001', '0', 'acct-1', 'EXT-OLD', 'Old', 'active', '2026-01-01T00:00:00Z'),
            ('sm-a', '100001', '0', 'acct-1', 'EXT-A', 'A', 'active', '2026-02-01T00:00:00Z'),
            ('sm-b', '100001', '0', 'acct-1', 'EXT-B', 'B', 'active', '2026-03-01T00:00:00Z'),
            ('sm-c', '100001', '0', 'acct-1', 'EXT-C', 'C', 'active', '2026-03-01T00:00:00Z');
        INSERT INTO commerce_payment_certificate
            (id, tenant_id, organization_id, certificate_no, provider_code, kind, content_ref, created_at)
        VALUES
            ('cert-old', '100001', '0', 'CERT-OLD', 'wechat', 'public', 'legacy:cert-old', '2026-01-01T00:00:00Z'),
            ('cert-a', '100001', '0', 'CERT-A', 'wechat', 'public', 'legacy:cert-a', '2026-02-01T00:00:00Z'),
            ('cert-b', '100001', '0', 'CERT-B', 'wechat', 'public', 'legacy:cert-b', '2026-03-01T00:00:00Z'),
            ('cert-c', '100001', '0', 'CERT-C', 'wechat', 'public', 'legacy:cert-c', '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(&pool)
    .await
    .expect("seed sub-merchants and certificates");

    let router = backend_payment_integration_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));

    let sub_merchants =
        get_json(&router, "/backend/v3/api/payments/sub_merchants?page=1&page_size=50").await;
    assert_eq!(
        item_ids(&sub_merchants),
        vec!["sm-c", "sm-b", "sm-a", "sm-old"],
        "sub-merchants must default to created_at DESC, id DESC"
    );

    let certificates =
        get_json(&router, "/backend/v3/api/payments/certificates?page=1&page_size=50").await;
    assert_eq!(
        item_ids(&certificates),
        vec!["cert-c", "cert-b", "cert-a", "cert-old"],
        "certificates must default to created_at DESC, id DESC"
    );
}
