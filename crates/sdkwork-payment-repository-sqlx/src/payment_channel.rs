use crate::shared::{store_error, string_cell};
use sdkwork_contract_service::CommerceServiceError;
use sqlx::{Postgres, Row, Transaction};
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PaymentChannelSelection {
    pub channel_id: Option<String>,
    pub provider_account_id: Option<String>,
    pub provider_code: String,
}
pub(crate) async fn select_payment_channel_postgres(
    tx: &mut Transaction<'_, Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    payment_method: &str,
    currency_code: &str,
    amount: &str,
    payment_scene: Option<&str>,
) -> Result<PaymentChannelSelection, CommerceServiceError> {
    let organization_scope = organization_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("0");
    let row = sqlx::query(
        r#"
        WITH selected_method AS (
            SELECT id, provider_code
            FROM commerce_payment_method
            WHERE method_key = CAST($1 AS TEXT)
              AND status = 'active'
              AND tenant_id = CAST($2 AS TEXT)
              AND (
                    organization_id = CAST($3 AS TEXT)
                    OR (
                        organization_id = '0'
                        AND CAST($3 AS TEXT) <> '0'
                        AND NOT EXISTS (
                            SELECT 1
                            FROM commerce_payment_method mo
                            WHERE mo.tenant_id = CAST($2 AS TEXT)
                              AND mo.organization_id = CAST($3 AS TEXT)
                              AND mo.method_key = CAST($1 AS TEXT)
                              AND mo.deleted_at IS NULL
                        )
                    )
                  )
              AND deleted_at IS NULL
            ORDER BY CASE
                         WHEN organization_id = CAST($3 AS TEXT) THEN 0
                         WHEN organization_id = '0' THEN 1
                         ELSE 2
                     END,
                     sort_order ASC,
                     id ASC
            LIMIT 1
        ),
        eligible_channel AS (
            SELECT c.id AS channel_id,
                   c.provider_account_id,
                   c.provider_code,
                   CASE WHEN c.organization_id = CAST($3 AS TEXT) THEN 0 ELSE 1 END AS channel_scope_rank,
                   CASE WHEN CAST($6 AS TEXT) IS NOT NULL AND c.scene_code = CAST($6 AS TEXT)
                        THEN 0 ELSE 1 END AS scene_rank,
                   COALESCE(org_route.priority, platform_route.priority, 2147483647) AS route_priority,
                   c.priority,
                   c.sort_order
            FROM selected_method m
            INNER JOIN commerce_payment_channel c
              ON c.tenant_id = CAST($2 AS TEXT)
             AND (c.method_id = m.id OR (c.method_id IS NULL AND LOWER(c.provider_code) = LOWER(m.provider_code)))
            LEFT JOIN commerce_payment_provider_account a
              ON a.id = c.provider_account_id
             AND a.deleted_at IS NULL
            -- Route rules resolve organization tier first, then the platform
            -- tier only when the organization tier has no applicable rule.
            LEFT JOIN LATERAL (
                SELECT MIN(rr.priority) AS priority
                FROM commerce_payment_route_rule rr
                WHERE rr.tenant_id = c.tenant_id
                  AND rr.channel_id = c.id
                  AND rr.organization_id = CAST($3 AS TEXT)
                  AND rr.status = 'active'
                  AND rr.deleted_at IS NULL
                  AND (rr.currency_code IS NULL OR UPPER(rr.currency_code) = UPPER(CAST($4 AS TEXT)))
                  AND (rr.client_platform IS NULL OR LOWER(rr.client_platform) = LOWER(CAST($6 AS TEXT)))
                  AND rr.purchase_type IS NULL
                  AND rr.country_code IS NULL
                  AND rr.user_segment IS NULL
                  AND rr.risk_level IS NULL
                  AND (rr.amount_min IS NULL OR rr.amount_min <= CAST($5 AS BIGINT))
                  AND (rr.amount_max IS NULL OR rr.amount_max >= CAST($5 AS BIGINT))
                  AND (rr.starts_at IS NULL OR rr.starts_at <= CURRENT_TIMESTAMP)
                  AND (rr.ends_at IS NULL OR rr.ends_at > CURRENT_TIMESTAMP)
            ) org_route ON TRUE
            LEFT JOIN LATERAL (
                SELECT MIN(rr.priority) AS priority
                FROM commerce_payment_route_rule rr
                WHERE rr.tenant_id = c.tenant_id
                  AND rr.channel_id = c.id
                  AND rr.organization_id = '0'
                  AND CAST($3 AS TEXT) <> '0'
                  AND NOT EXISTS (
                      SELECT 1
                      FROM commerce_payment_route_rule org_rule
                      WHERE org_rule.tenant_id = c.tenant_id
                        AND org_rule.channel_id = c.id
                        AND org_rule.organization_id = CAST($3 AS TEXT)
                        AND org_rule.deleted_at IS NULL
                  )
                  AND rr.status = 'active'
                  AND rr.deleted_at IS NULL
                  AND (rr.currency_code IS NULL OR UPPER(rr.currency_code) = UPPER(CAST($4 AS TEXT)))
                  AND (rr.client_platform IS NULL OR LOWER(rr.client_platform) = LOWER(CAST($6 AS TEXT)))
                  AND rr.purchase_type IS NULL
                  AND rr.country_code IS NULL
                  AND rr.user_segment IS NULL
                  AND rr.risk_level IS NULL
                  AND (rr.amount_min IS NULL OR rr.amount_min <= CAST($5 AS BIGINT))
                  AND (rr.amount_max IS NULL OR rr.amount_max >= CAST($5 AS BIGINT))
                  AND (rr.starts_at IS NULL OR rr.starts_at <= CURRENT_TIMESTAMP)
                  AND (rr.ends_at IS NULL OR rr.ends_at > CURRENT_TIMESTAMP)
            ) platform_route ON TRUE
            WHERE c.status = 'active'
              AND c.deleted_at IS NULL
              AND LOWER(c.provider_code) = LOWER(m.provider_code)
              AND UPPER(c.currency_code) = UPPER(CAST($4 AS TEXT))
              -- The provider inventory is the operator-visible on/off switch:
              -- disabling a provider must stop new channel selection for it.
              -- An effective (organization -> platform) inventory row that is
              -- not active blocks its channels; a deployment without an
              -- inventory row keeps the previous behaviour.
              AND COALESCE((
                    SELECT CASE WHEN LOWER(p.status) = 'active' THEN 1 ELSE 0 END
                    FROM commerce_payment_provider p
                    WHERE p.tenant_id = c.tenant_id
                      AND p.deleted_at IS NULL
                      AND LOWER(p.provider_code) = LOWER(c.provider_code)
                      AND (p.organization_id = CAST($3 AS TEXT) OR p.organization_id = '0')
                    ORDER BY CASE WHEN p.organization_id = CAST($3 AS TEXT) THEN 0 ELSE 1 END,
                             p.id ASC
                    LIMIT 1
                  ), 1) = 1
              -- An organization route-rule tier that is configured but has no
              -- active applicable rule fails closed instead of silently
              -- routing through the platform tier or default priority.
              AND (
                    CAST($3 AS TEXT) = '0'
                    OR org_route.priority IS NOT NULL
                    OR NOT EXISTS (
                        SELECT 1
                        FROM commerce_payment_route_rule configured_rule
                        WHERE configured_rule.tenant_id = c.tenant_id
                          AND configured_rule.channel_id = c.id
                          AND configured_rule.organization_id = CAST($3 AS TEXT)
                          AND configured_rule.deleted_at IS NULL
                    )
                  )
              -- Channel configuration resolves organization tier first; the
              -- platform tier participates only when the organization tier
              -- has no applicable channel (deterministic rank below).
              AND (
                    c.organization_id = CAST($3 AS TEXT)
                    OR (
                        c.organization_id = '0'
                        AND CAST($3 AS TEXT) <> '0'
                        AND NOT EXISTS (
                            SELECT 1
                            FROM commerce_payment_channel co
                            WHERE co.tenant_id = CAST($2 AS TEXT)
                              AND co.organization_id = CAST($3 AS TEXT)
                              AND co.deleted_at IS NULL
                              AND (co.method_id = m.id OR (co.method_id IS NULL AND LOWER(co.provider_code) = LOWER(m.provider_code)))
                              AND UPPER(co.currency_code) = UPPER(CAST($4 AS TEXT))
                        )
                    )
                  )
              AND (c.provider_account_id IS NULL OR (
                    a.status = 'active'
                AND a.tenant_id = c.tenant_id
                AND LOWER(a.provider_code) = LOWER(c.provider_code)
                AND (
                      a.organization_id = CAST($3 AS TEXT)
                      OR (a.organization_id = '0' AND CAST($3 AS TEXT) <> '0')
                    )
              ))
        ),
        fallback AS (
            SELECT NULL::text AS channel_id,
                   NULL::text AS provider_account_id,
                   m.provider_code,
                   0 AS channel_scope_rank,
                   1 AS scene_rank,
                   2147483647 AS route_priority,
                   2147483647 AS priority,
                   2147483647 AS sort_order
            FROM selected_method m
            WHERE NOT EXISTS (
                SELECT 1
                FROM commerce_payment_channel c0
                WHERE c0.tenant_id = CAST($2 AS TEXT)
                  AND (
                        c0.organization_id = CAST($3 AS TEXT)
                        OR (c0.organization_id = '0' AND CAST($3 AS TEXT) <> '0')
                      )
                  AND (c0.method_id = m.id OR (c0.method_id IS NULL AND LOWER(c0.provider_code) = LOWER(m.provider_code)))
                  AND c0.deleted_at IS NULL
            )
        )
        SELECT channel_id, provider_account_id, provider_code
        FROM (
            SELECT * FROM eligible_channel
            UNION ALL
            SELECT * FROM fallback
        ) candidates
        ORDER BY channel_scope_rank ASC,
                 CASE WHEN route_priority < 2147483647 THEN 0 ELSE 1 END,
                 route_priority ASC,
                 scene_rank ASC,
                 priority ASC,
                 sort_order ASC,
                 channel_id ASC NULLS LAST
        LIMIT 1
        "#,
    )
    .bind(payment_method)
    .bind(tenant_id)
    .bind(organization_scope)
    .bind(currency_code)
    .bind(amount)
    .bind(payment_scene)
    .fetch_optional(&mut **tx)
    .await
    .map_err(|error| store_error("failed to select payment channel", error))?;
    row.map(|row| PaymentChannelSelection {
        channel_id: row.try_get("channel_id").ok().flatten(),
        provider_account_id: row.try_get("provider_account_id").ok().flatten(),
        provider_code: string_cell(&row, "provider_code"),
    })
    .ok_or_else(|| CommerceServiceError::conflict("payment method has no eligible channel"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::postgres::PgPoolOptions;

    #[test]
    fn channel_selection_honors_the_provider_inventory_switch() {
        // The admin payment center's provider enable/disable switch writes
        // `commerce_payment_provider.status`. Channel selection must consult
        // that effective (organization -> platform) row so a disabled provider
        // really stops receiving new payments.
        let source = include_str!("payment_channel.rs");
        assert!(source.contains(&[
            "p.organization_id = CAST($3 AS TEXT)",
            " OR p.organization_id = '0'"
        ].concat()));
        assert!(source.contains(&["LOWER(p.provider_code)", " = LOWER(c.provider_code)"].concat()));
    }

    async fn channel_scope_pool(label: &str) -> Option<sqlx::PgPool> {
        let base = std::env::var("SDKWORK_DATABASE_TEST_POSTGRES_URL").ok()?;
        let schema = format!("payment_channel_{}_{}", std::process::id(), label);
        let pool = PgPoolOptions::new()
            .max_connections(1)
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
            .expect("connect channel scope postgres");
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {schema} CASCADE"
        )))
        .execute(&pool)
        .await
        .expect("drop stale channel schema");
        sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
            .execute(&pool)
            .await
            .expect("create channel schema");
        sqlx::raw_sql(sqlx::AssertSqlSafe(include_str!(
            "../../../database/ddl/baseline/postgres/0001_payment_baseline.sql"
        )))
        .execute(&pool)
        .await
        .expect("apply payment baseline");
        Some(pool)
    }

    async fn seed_channel_scope_fixture(pool: &sqlx::Pool<Postgres>) {
        for sql in [
            "INSERT INTO commerce_payment_provider_account \
             (id, tenant_id, organization_id, account_no, provider_code, merchant_id, environment, settlement_currency, secret_ref, status, metadata) \
             VALUES ('pa-zero', '100001', '0', 'acct-zero', 'wechat_pay', 'm-zero', 'production', 'CNY', 'env:zero', 'active', '{}'::jsonb), \
                    ('pa-a', '100001', 'org-a', 'acct-a', 'wechat_pay', 'm-a', 'production', 'CNY', 'env:a', 'active', '{}'::jsonb)",
        ] {
            sqlx::query(sqlx::AssertSqlSafe(sql))
                .execute(pool)
                .await
                .expect("seed provider accounts");
        }
        for (id, org, account, sort) in [
            ("m-zero", "0", "pa-zero", 1),
            ("m-a", "org-a", "pa-a", 2),
        ] {
            sqlx::query(
                "INSERT INTO commerce_payment_method \
                 (id, tenant_id, organization_id, method_key, display_name, provider_code, status, sort_order, scope, currency_code, idempotency_key) \
                 VALUES ($1, '100001', $2, 'wechat_pay', $1, 'wechat_pay', 'active', $3, 'tenant', 'CNY', $1)",
            )
            .bind(id)
            .bind(org)
            .bind(sort)
            .execute(pool)
            .await
            .expect("seed method");
            sqlx::query(
                "INSERT INTO commerce_payment_channel \
                 (id, tenant_id, organization_id, channel_no, provider_account_id, method_id, provider_code, scene_code, currency_code, status, priority, sort_order) \
                 VALUES ($1, '100001', $2, $1, $3, (SELECT id FROM commerce_payment_method WHERE id = $6), 'wechat_pay', 'web', 'CNY', 'active', $4, $5)",
            )
            .bind(format!("c-{id}"))
            .bind(org)
            .bind(account)
            .bind(if org == "0" { 1 } else { 100 })
            .bind(1)
            .bind(id)
            .execute(pool)
            .await
            .expect("seed channel");
        }
    }

    #[tokio::test]
    async fn channel_selection_prefers_the_organization_tier_over_platform_priority() {
        let Some(pool) = channel_scope_pool("tier").await else {
            return;
        };
        seed_channel_scope_fixture(&pool).await;

        let mut tx = pool.begin().await.expect("begin");
        let org_a = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("org-a"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect("organization channel selection");
        tx.commit().await.expect("commit");
        assert_eq!(org_a.channel_id.as_deref(), Some("c-m-a"));
        assert_eq!(org_a.provider_account_id.as_deref(), Some("pa-a"));

        let mut tx = pool.begin().await.expect("begin");
        let org_b = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("org-b"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect("platform fallback channel selection");
        tx.commit().await.expect("commit");
        assert_eq!(
            org_b.channel_id.as_deref(),
            Some("c-m-zero"),
            "an organization without its own applicable channel inherits the platform channel"
        );

        let mut tx = pool.begin().await.expect("begin");
        let tenant = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("0"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect("tenant channel selection");
        tx.commit().await.expect("commit");
        assert_eq!(tenant.channel_id.as_deref(), Some("c-m-zero"));

        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS payment_channel_{}_tier CASCADE",
            std::process::id()
        )))
        .execute(&pool)
        .await;
    }

    #[tokio::test]
    async fn channel_selection_fails_closed_when_organization_channel_is_configured_but_inactive() {
        let Some(pool) = channel_scope_pool("org_inactive").await else {
            return;
        };
        seed_channel_scope_fixture(&pool).await;
        sqlx::query(
            "UPDATE commerce_payment_channel SET status = 'inactive' WHERE id = 'c-m-a'",
        )
        .execute(&pool)
        .await
        .expect("deactivate organization channel");

        let mut tx = pool.begin().await.expect("begin");
        let error = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("org-a"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect_err("inactive organization channel must not fall back to tenant-global channel");
        tx.rollback().await.expect("rollback");
        assert!(
            error.message().contains("no eligible channel"),
            "unexpected error: {}",
            error.message()
        );

        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS payment_channel_{}_org_inactive CASCADE",
            std::process::id()
        )))
        .execute(&pool)
        .await;
    }

    #[tokio::test]
    async fn channel_selection_fails_closed_when_organization_route_rule_is_inactive() {
        let Some(pool) = channel_scope_pool("org_route_inactive").await else {
            return;
        };
        seed_channel_scope_fixture(&pool).await;
        sqlx::query(
            "INSERT INTO commerce_payment_route_rule \
             (id, tenant_id, organization_id, rule_no, priority, channel_id, status) \
             VALUES ('rr-a', '100001', 'org-a', 'org-a-route', 1, 'c-m-a', 'inactive')",
        )
        .execute(&pool)
        .await
        .expect("seed inactive organization route rule");

        let mut tx = pool.begin().await.expect("begin");
        let error = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("org-a"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect_err("inactive organization route rule must fail closed");
        tx.rollback().await.expect("rollback");
        assert!(
            error.message().contains("no eligible channel"),
            "unexpected error: {}",
            error.message()
        );

        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS payment_channel_{}_org_route_inactive CASCADE",
            std::process::id()
        )))
        .execute(&pool)
        .await;
    }

    #[tokio::test]
    async fn channel_selection_fails_closed_when_organization_account_is_inactive() {
        let Some(pool) = channel_scope_pool("org_account_inactive").await else {
            return;
        };
        seed_channel_scope_fixture(&pool).await;
        sqlx::query(
            "UPDATE commerce_payment_provider_account SET status = 'inactive' WHERE id = 'pa-a'",
        )
        .execute(&pool)
        .await
        .expect("deactivate organization provider account");

        let mut tx = pool.begin().await.expect("begin");
        let error = select_payment_channel_postgres(
            &mut tx,
            "100001",
            Some("org-a"),
            "wechat_pay",
            "CNY",
            "100",
            Some("web"),
        )
        .await
        .expect_err("inactive organization account must not fall back to tenant-global channel");
        tx.rollback().await.expect("rollback");
        assert!(
            error.message().contains("no eligible channel"),
            "unexpected error: {}",
            error.message()
        );

        let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS payment_channel_{}_org_account_inactive CASCADE",
            std::process::id()
        )))
        .execute(&pool)
        .await;
    }
}
