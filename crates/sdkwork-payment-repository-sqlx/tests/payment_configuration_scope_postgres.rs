//! Organization/TENANT scope regression for payment configuration catalogs.
//!
//! `API_SPEC.md` §10.4.2 allows a read-only payment configuration fallback to
//! the tenant-global `organization_id = '0'` tier only deterministically:
//! organization rows are primary and the platform tier is consulted when the
//! organization tier has no applicable row. Writes, deletes, and list lookups
//! stay inside the resolved organization scope.
//!
//! Requires `SDKWORK_DATABASE_TEST_POSTGRES_URL`; skips cleanly when unset.

use sdkwork_payment_repository_sqlx::{
    delete_notify_domain_postgres, load_active_provider_account_postgres,
    load_default_notify_domain_postgres, load_payment_domain_setting_postgres,
    upsert_notify_domain_postgres, PostgresCommercePaymentMethodStore,
    UpsertNotifyDomainCommand,
};
use sdkwork_payment_service::PaymentMethodListQuery;
use sqlx::postgres::{PgPool, PgPoolOptions};

const TENANT: &str = "100001";
const ORG_A: &str = "org-a";
const ORG_B: &str = "org-b";

async fn scope_pool(label: &str) -> Option<PgPool> {
    let base = std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()?;
    let schema = format!("payment_scope_{}_{}", std::process::id(), label);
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
        .expect("connect payment scope postgres");
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE"
    )))
    .execute(&pool)
    .await
    .expect("drop stale scope schema");
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&pool)
        .await
        .expect("create scope schema");
    sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
        "../../../database/ddl/baseline/postgres/0001_payment_baseline.sql"
    )))
    .execute(&pool)
    .await
    .expect("apply payment baseline");
    Some(pool)
}

async fn drop_schema(pool: PgPool, label: &str) {
    let schema = format!("payment_scope_{}_{}", std::process::id(), label);
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE"
    )))
    .execute(&pool)
    .await;
}

async fn seed_method(
    pool: &PgPool,
    id: &str,
    organization_id: &str,
    method_key: &str,
    provider_code: &str,
    sort_order: i32,
) {
    sqlx::query(
        "INSERT INTO commerce_payment_method \
         (id, tenant_id, organization_id, method_key, display_name, provider_code, status, sort_order, scope, currency_code, idempotency_key) \
         VALUES ($1, $2, $3, $4, $4, $5, 'active', $6, 'tenant', 'CNY', $1)",
    )
    .bind(id)
    .bind(TENANT)
    .bind(organization_id)
    .bind(method_key)
    .bind(provider_code)
    .bind(sort_order)
    .execute(pool)
    .await
    .expect("seed payment method");
}

async fn seed_channel(
    pool: &PgPool,
    id: &str,
    organization_id: &str,
    method_id: &str,
    provider_code: &str,
    scene_code: &str,
) {
    sqlx::query(
        "INSERT INTO commerce_payment_channel \
         (id, tenant_id, organization_id, channel_no, provider_account_id, method_id, provider_code, scene_code, currency_code, status, priority, sort_order) \
         VALUES ($1, $2, $3, $1, NULL, $4, $5, $6, 'CNY', 'active', 1, 1)",
    )
    .bind(id)
    .bind(TENANT)
    .bind(organization_id)
    .bind(method_id)
    .bind(provider_code)
    .bind(scene_code)
    .execute(pool)
    .await
    .expect("seed payment channel");
}

async fn seed_domain(pool: &PgPool, id: &str, organization_id: &str, hostname: &str) {
    sqlx::query(
        "INSERT INTO commerce_payment_notify_domain \
         (id, tenant_id, organization_id, protocol, hostname, port, is_default, status, sort_order) \
         VALUES ($1, $2, $3, 'https', $4, NULL, TRUE, 'active', 1)",
    )
    .bind(id)
    .bind(TENANT)
    .bind(organization_id)
    .bind(hostname)
    .execute(pool)
    .await
    .expect("seed notify domain");
}

#[tokio::test]
async fn payment_methods_list_is_organization_first_and_never_reads_another_organization() {
    let Some(pool) = scope_pool("methods").await else {
        return;
    };
    seed_method(&pool, "m-zero-wechat", "0", "wechat_pay", "wechat_pay", 1).await;
    seed_method(&pool, "m-zero-alipay", "0", "alipay", "alipay", 2).await;
    seed_method(&pool, "m-a-wechat", ORG_A, "wechat_pay", "wechat_pay", 9).await;
    seed_method(&pool, "m-a-alipay", ORG_A, "alipay", "alipay", 1).await;
    seed_method(&pool, "m-b-wechat", ORG_B, "wechat_pay", "wechat_pay", 0).await;
    seed_channel(&pool, "c-zero-wechat", "0", "m-zero-wechat", "wechat_pay", "web").await;
    seed_channel(&pool, "c-a-wechat", ORG_A, "m-a-wechat", "wechat_pay", "app").await;
    seed_channel(&pool, "c-b-wechat", ORG_B, "m-b-wechat", "wechat_pay", "api").await;
    seed_channel(&pool, "c-zero-alipay", "0", "m-zero-alipay", "alipay", "web").await;

    let store = PostgresCommercePaymentMethodStore::new(pool.clone());

    let organization = store
        .list_payment_methods(
            PaymentMethodListQuery::new(TENANT, Some(ORG_A))
                .expect("query")
                .with_paging(0, 50),
        )
        .await
        .expect("list organization methods");
    let ids: Vec<&str> = organization
        .items
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert!(
        ids.contains(&"m-a-wechat") && ids.contains(&"m-a-alipay"),
        "organization methods must be present: {ids:?}"
    );
    assert!(
        !ids.contains(&"m-zero-wechat")
            && !ids.contains(&"m-zero-alipay")
            && !ids.contains(&"m-b-wechat"),
        "organization list must not include overridden platform or foreign rows: {ids:?}"
    );
    let wechat = organization
        .items
        .iter()
        .find(|item| item.id == "m-a-wechat")
        .expect("organization wechat method");
    assert_eq!(wechat.scene_codes, vec!["app"], "organization channel tier is primary");

    let tenant = store
        .list_payment_methods(
            PaymentMethodListQuery::new(TENANT, Some("0"))
                .expect("query")
                .with_paging(0, 50),
        )
        .await
        .expect("list tenant methods");
    let tenant_ids: Vec<&str> = tenant.items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(
        tenant_ids.len(),
        2,
        "TENANT login reads the tenant-global bucket only: {tenant_ids:?}"
    );
    assert!(tenant_ids.contains(&"m-zero-wechat") && tenant_ids.contains(&"m-zero-alipay"));
    assert!(!tenant_ids.contains(&"m-a-wechat") && !tenant_ids.contains(&"m-b-wechat"));

    let other = store
        .list_payment_methods(
            PaymentMethodListQuery::new(TENANT, Some(ORG_B))
                .expect("query")
                .with_paging(0, 50),
        )
        .await
        .expect("list other organization methods");
    let other_ids: Vec<&str> = other.items.iter().map(|item| item.id.as_str()).collect();
    assert!(other_ids.contains(&"m-b-wechat"));
    assert!(
        !other_ids.contains(&"m-a-wechat") && !other_ids.contains(&"m-a-alipay"),
        "another organization's rows must never bleed into the list: {other_ids:?}"
    );
    drop_schema(pool, "methods").await;
}

#[tokio::test]
async fn notify_domain_default_falls_back_to_platform_then_organization_scope_is_exact_for_writes() {
    let Some(pool) = scope_pool("notify").await else {
        return;
    };
    seed_domain(&pool, "d-zero", "0", "zero.example.test").await;
    seed_domain(&pool, "d-a", ORG_A, "a.example.test").await;
    seed_domain(&pool, "d-b", ORG_B, "b.example.test").await;

    let a = load_default_notify_domain_postgres(&pool, TENANT, Some(ORG_A))
        .await
        .expect("load organization default")
        .expect("organization default exists");
    assert_eq!(a.id, "d-a");
    let tenant = load_default_notify_domain_postgres(&pool, TENANT, Some("0"))
        .await
        .expect("load tenant default")
        .expect("tenant default exists");
    assert_eq!(tenant.id, "d-zero");
    let b = load_default_notify_domain_postgres(&pool, TENANT, Some(ORG_B))
        .await
        .expect("load other organization default")
        .expect("other organization default exists");
    assert_eq!(b.id, "d-b");

    sqlx::query("UPDATE commerce_payment_notify_domain SET status = 'inactive' WHERE id = 'd-a'")
        .execute(&pool)
        .await
        .expect("deactivate organization default");
    let error = load_default_notify_domain_postgres(&pool, TENANT, Some(ORG_A))
        .await
        .expect_err("inactive organization notify domain must fail closed");
    assert_eq!(error.code(), "conflict");

    let denied = delete_notify_domain_postgres(&pool, TENANT, ORG_A, "d-b")
        .await
        .expect_err("organization A must not delete organization B notify domain");
    assert_eq!(denied.code(), "not-found");
    let still_exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM commerce_payment_notify_domain WHERE id = 'd-b' AND deleted_at IS NULL",
    )
    .fetch_one(&pool)
    .await
    .expect("count domain");
    assert_eq!(still_exists, 1);

    let cross_org_upsert = upsert_notify_domain_postgres(
        &pool,
        UpsertNotifyDomainCommand {
            tenant_id: TENANT.to_owned(),
            organization_id: Some(ORG_B.to_owned()),
            id: Some("d-a".to_owned()),
            protocol: "https".to_owned(),
            hostname: "rewritten.example.test".to_owned(),
            port: None,
            is_default: true,
            status: "active".to_owned(),
            sort_order: 1,
            request_no: "req-cross".to_owned(),
            idempotency_key: "idem-cross".to_owned(),
        },
    )
    .await
    .expect_err("organization B must not rewrite organization A notify domain by id");
    assert_eq!(cross_org_upsert.code(), "not-found");
    let hostname: String =
        sqlx::query_scalar("SELECT hostname FROM commerce_payment_notify_domain WHERE id = 'd-a'")
            .fetch_one(&pool)
            .await
            .expect("load original hostname");
    assert_eq!(hostname, "a.example.test");

    delete_notify_domain_postgres(&pool, TENANT, ORG_B, "d-b")
        .await
        .expect("organization B deletes its own notify domain");
    let deleted_at: Option<String> = sqlx::query_scalar(
        "SELECT deleted_at::text FROM commerce_payment_notify_domain WHERE id = 'd-b'",
    )
    .fetch_one(&pool)
    .await
    .expect("load deleted domain");
    assert!(deleted_at.is_some());
    drop_schema(pool, "notify").await;
}

async fn seed_provider_account(
    pool: &PgPool,
    id: &str,
    organization_id: &str,
    provider_code: &str,
    status: &str,
) {
    sqlx::query(
        "INSERT INTO commerce_payment_provider_account \
         (id, tenant_id, organization_id, account_no, provider_code, merchant_id, environment, \
          settlement_currency, secret_ref, status, metadata) \
         VALUES ($1, $2, $3, $1, $4, $1, 'production', 'CNY', 'env:test', $5, '{}'::jsonb)",
    )
    .bind(id)
    .bind(TENANT)
    .bind(organization_id)
    .bind(provider_code)
    .bind(status)
    .execute(pool)
    .await
    .expect("seed provider account");
}

#[tokio::test]
async fn payment_domain_setting_fails_closed_for_inactive_organization_configuration() {
    let Some(pool) = scope_pool("domain_setting").await else {
        return;
    };
    sqlx::query(
        "INSERT INTO commerce_payment_domain_setting \
         (id, tenant_id, organization_id, h5_protocol, h5_hostname, h5_port, h5_status) \
         VALUES ('ds-zero', $1, '0', 'https', 'zero.example.test', NULL, 'active'), \
                ('ds-a', $1, $2, 'https', 'a.example.test', NULL, 'inactive')",
    )
    .bind(TENANT)
    .bind(ORG_A)
    .execute(&pool)
    .await
    .expect("seed payment domain settings");

    let error = load_payment_domain_setting_postgres(&pool, TENANT, Some(ORG_A))
        .await
        .expect_err("inactive organization domain setting must fail closed");
    assert_eq!(error.code(), "conflict");

    let fallback = load_payment_domain_setting_postgres(&pool, TENANT, Some(ORG_B))
        .await
        .expect("organization without configured domain setting may fall back")
        .expect("tenant-global active domain setting exists");
    assert_eq!(fallback.id, "ds-zero");

    drop_schema(pool, "domain_setting").await;
}

#[tokio::test]
async fn active_provider_account_fails_closed_for_inactive_organization_configuration() {
    let Some(pool) = scope_pool("provider_active").await else {
        return;
    };
    seed_provider_account(&pool, "pa-zero", "0", "wechat_pay", "active").await;
    seed_provider_account(&pool, "pa-a", ORG_A, "wechat_pay", "inactive").await;

    let error = load_active_provider_account_postgres(&pool, TENANT, Some(ORG_A), "wechat_pay")
        .await
        .expect_err("inactive organization provider account must fail closed");
    assert_eq!(error.code(), "conflict");

    let fallback = load_active_provider_account_postgres(&pool, TENANT, Some(ORG_B), "wechat_pay")
        .await
        .expect("organization without configured account may fall back")
        .expect("tenant-global active account exists");
    assert_eq!(fallback.id, "pa-zero");

    drop_schema(pool, "provider_active").await;
}
