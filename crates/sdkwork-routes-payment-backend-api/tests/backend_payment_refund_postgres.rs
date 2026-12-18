//! Regression cover for the backend refund read surface.
//!
//! `list_refunds` and `retrieve_refund` join `commerce_payment_attempt` and used
//! to read `provider_account_id` straight off it. That column lives on
//! `commerce_payment_channel`, not on the attempt — the attempt only carries
//! `channel_id`. The query therefore failed at parse time with
//! `column a.provider_account_id does not exist`, which the gateway masked into
//! an opaque `500 errors.result.50001` for
//! `GET /backend/v3/api/payments/refunds` and
//! `GET /backend/v3/api/payments/refunds/{refundId}`.
//!
//! These tests drive the **real router** against a real PostgreSQL in an
//! isolated schema, so reading the column off the wrong table turns them red.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Extension;
use http_body_util::BodyExt;
use sdkwork_iam_context_service::{
    AuthLevel, DeploymentMode, Environment, IamAppContext, IamUserSurface,
};
use sdkwork_routes_payment_backend_api::backend_payment_refund_router_with_postgres_pool;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tower::ServiceExt;

fn test_database_url() -> Option<String> {
    std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()
}

async fn refund_pool(label: &str) -> Option<PgPool> {
    let base = test_database_url()?;
    // Tests in one binary share a PID, so the label must disambiguate them.
    let schema = format!("payment_refund_refunds_{}_{}", std::process::id(), label);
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

    // Minimal shape of the three tables the refund read path touches. The point
    // is column placement: provider_account_id lives on the channel.
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        r#"
        CREATE TABLE commerce_payment_provider_account (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL
        );
        CREATE TABLE commerce_payment_channel (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL,
            channel_no TEXT NOT NULL,
            provider_account_id TEXT,
            provider_code TEXT NOT NULL DEFAULT '',
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        CREATE TABLE commerce_payment_attempt (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL,
            organization_id TEXT NOT NULL DEFAULT '0',
            payment_intent_id TEXT NOT NULL,
            order_id TEXT NOT NULL,
            channel_id TEXT,
            provider_code TEXT NOT NULL DEFAULT '',
            amount BIGINT NOT NULL DEFAULT 0,
            currency_code TEXT NOT NULL DEFAULT 'CNY',
            status TEXT NOT NULL DEFAULT 'pending',
            deleted_at TIMESTAMPTZ NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );
        CREATE TABLE commerce_refund (
            id TEXT PRIMARY KEY,
            tenant_id TEXT NOT NULL,
            organization_id TEXT NOT NULL DEFAULT '0',
            refund_no TEXT NOT NULL,
            order_id TEXT NOT NULL,
            payment_attempt_id TEXT NOT NULL,
            amount BIGINT NOT NULL DEFAULT 0,
            currency_code TEXT NOT NULL DEFAULT 'CNY',
            status TEXT NOT NULL DEFAULT 'pending',
            refund_purpose TEXT NOT NULL DEFAULT 'order_refund',
            refund_reason_code TEXT,
            requested_by_type TEXT,
            requested_by TEXT,
            deleted_at TIMESTAMPTZ NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        );

        INSERT INTO commerce_payment_provider_account (id, tenant_id)
        VALUES ('acct-1', '100001');
        INSERT INTO commerce_payment_channel
            (id, tenant_id, channel_no, provider_account_id, provider_code)
        VALUES ('ch-1', '100001', 'CH1', 'acct-1', 'wechat');
        INSERT INTO commerce_payment_attempt
            (id, tenant_id, payment_intent_id, order_id, channel_id, provider_code, amount, status)
        VALUES ('pa-1', '100001', 'pi-1', 'o-1', 'ch-1', 'wechat', 10000, 'succeeded');
        INSERT INTO commerce_refund
            (id, tenant_id, refund_no, order_id, payment_attempt_id, amount, status, created_at)
        VALUES
            ('r-0', '100001', 'RF0', 'o-1', 'pa-1', 10000, 'succeeded', '2026-01-01T00:00:00Z'),
            ('r-1', '100001', 'RF1', 'o-1', 'pa-1', 10000, 'succeeded', '2026-02-01T00:00:00Z'),
            ('r-2', '100001', 'RF2', 'o-1', 'pa-1', 10000, 'succeeded', '2026-03-01T00:00:00Z'),
            ('r-3', '100001', 'RF3', 'o-1', 'pa-1', 10000, 'succeeded', '2026-03-01T00:00:00Z');
        "#
        .to_string(),
    ))
    .execute(&pool)
    .await
    .expect("seed refund fixtures");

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
        vec!["payment.refunds.read".to_owned()],
    );
    context.user_surface = IamUserSurface {
        app: true,
        organization_member: true,
    };
    context
}

fn backend_organization_member_context(organization_id: &str) -> IamAppContext {
    let mut context = IamAppContext::new(
        "100001",
        Some(organization_id),
        "1",
        "session-1",
        "sdkwork-payment",
        Environment::Dev,
        DeploymentMode::Saas,
        AuthLevel::Password,
        vec!["tenant:100001".to_owned()],
        vec!["payment.refunds.read".to_owned()],
    );
    context.user_surface = IamUserSurface {
        app: true,
        organization_member: true,
    };
    context
}

/// Production route `GET /backend/v3/api/payments/refunds`.
///
/// Before the fix this returned a masked 500 because the joined
/// `commerce_payment_attempt` has no `provider_account_id`.
#[tokio::test]
async fn list_refunds_returns_rows_from_the_production_route() {
    let Some(pool) = refund_pool("list").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };

    let router = backend_payment_refund_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));

    let response = router
        .oneshot(
            Request::builder()
                .uri("/backend/v3/api/payments/refunds")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router must answer");

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "list refunds must not fail on the provider_account_id join"
    );

    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let ids: Vec<&str> = body
        .pointer("/data/items")
        .and_then(serde_json::Value::as_array)
        .expect("data.items must be an array")
        .iter()
        .map(|item| item["id"].as_str().expect("refund id"))
        .collect();
    assert_eq!(
        ids,
        vec!["r-3", "r-2", "r-1", "r-0"],
        "refunds must default to created_at DESC, id DESC"
    );
    assert_eq!(
        body.pointer("/data/items/0/refundNo"),
        Some(&serde_json::json!("RF3")),
        "the seeded refund must be listed"
    );
}

/// An ORGANIZATION login must bind its own organization exactly: it reads its
/// own refunds and never the tenant-global `organization_id = '0'` rows. A
/// TENANT login (resolved scope `0`) keeps reading those tenant-global rows,
/// as the existing `list_refunds_returns_rows_from_the_production_route` test
/// covers.
#[tokio::test]
async fn organization_login_reads_only_its_own_refunds() {
    let Some(pool) = refund_pool("org_scope").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };
    sqlx::query(
        "INSERT INTO commerce_refund \
         (id, tenant_id, organization_id, refund_no, order_id, payment_attempt_id, amount, status, created_at) \
         VALUES ('r-org', '100001', '7002', 'RF-ORG', 'o-1', 'pa-1', 10000, 'succeeded', '2026-04-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed organization-owned refund");

    let router = backend_payment_refund_router_with_postgres_pool(pool)
        .layer(Extension(backend_organization_member_context("7002")));

    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/backend/v3/api/payments/refunds")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router must answer");
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let ids: Vec<&str> = body
        .pointer("/data/items")
        .and_then(serde_json::Value::as_array)
        .expect("data.items must be an array")
        .iter()
        .map(|item| item["id"].as_str().expect("refund id"))
        .collect();
    assert_eq!(
        ids,
        vec!["r-org"],
        "an ORGANIZATION login must read its own refunds and never the tenant-global 0 rows"
    );

    let response = router
        .oneshot(
            Request::builder()
                .uri("/backend/v3/api/payments/refunds/r-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router must answer");
    assert_eq!(
        response.status(),
        StatusCode::NOT_FOUND,
        "an organization login must not retrieve a tenant-global refund"
    );
}

/// The default ordering must stay continuous across offset pages.
#[tokio::test]
async fn list_refunds_default_order_is_continuous_across_pages() {
    let Some(pool) = refund_pool("paged").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };

    let router = backend_payment_refund_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));

    let mut ids = Vec::new();
    let mut total_items = None;
    for page in ["1", "2"] {
        let uri = format!("/backend/v3/api/payments/refunds?page={page}&page_size=2");
        let response = router
            .clone()
            .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
            .await
            .expect("router must answer");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        ids.extend(
            body.pointer("/data/items")
                .and_then(serde_json::Value::as_array)
                .expect("data.items must be an array")
                .iter()
                .map(|item| item["id"].as_str().expect("refund id").to_owned()),
        );
        total_items = body
            .pointer("/data/pageInfo/totalItems")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
    }
    assert_eq!(ids, vec!["r-3", "r-2", "r-1", "r-0"]);
    assert_eq!(total_items.as_deref(), Some("4"));
}

/// Production route `GET /backend/v3/api/payments/refunds/{refundId}`.
#[tokio::test]
async fn retrieve_refund_returns_the_row_from_the_production_route() {
    let Some(pool) = refund_pool("retrieve").await else {
        eprintln!("skipping: SDKWORK_DATABASE_TEST_POSTGRES_URL is not set");
        return;
    };

    let router = backend_payment_refund_router_with_postgres_pool(pool)
        .layer(Extension(backend_member_context()));

    let response = router
        .oneshot(
            Request::builder()
                .uri("/backend/v3/api/payments/refunds/r-1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .expect("router must answer");

    assert_eq!(
        response.status(),
        StatusCode::OK,
        "retrieve refund must not fail on the provider_account_id join"
    );

    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body.pointer("/data/item/id"),
        Some(&serde_json::json!("r-1"))
    );
}
