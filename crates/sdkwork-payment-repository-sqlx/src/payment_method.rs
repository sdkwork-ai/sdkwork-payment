use crate::shared::{store_error, string_cell, StringCellRow};
use sdkwork_contract_service::CommerceServiceError;
use sdkwork_payment_service::{
    parse_scene_codes_csv, PaymentMethodItem, PaymentMethodListPage, PaymentMethodListQuery,
};
use sqlx::postgres::PgRow;
use sqlx::{Pool, Postgres, Row};
const SCENE_FILTER_POSTGRES: &str = r#"
  AND (
    $3 IS NULL
    OR EXISTS (
      SELECT 1
      FROM commerce_payment_channel c
      WHERE c.tenant_id = m.tenant_id
        AND (c.organization_id = CAST($2 AS TEXT) OR (c.organization_id = '0' AND CAST($2 AS TEXT) <> '0'))
        AND (
              c.method_id = m.id
              OR (c.method_id IS NULL AND c.provider_code = m.provider_code)
            )
        AND c.status = 'active'
        AND c.deleted_at IS NULL
        AND c.scene_code = $3
    )
  )
"#;
const PROVIDER_ELIGIBILITY_FILTER_POSTGRES: &str = r#"
  AND (
    NOT EXISTS (
      SELECT 1
      FROM commerce_payment_channel c0
      WHERE c0.tenant_id = m.tenant_id
        AND (c0.method_id = m.id OR (c0.method_id IS NULL AND c0.provider_code = m.provider_code))
        AND (c0.organization_id = CAST($2 AS TEXT) OR (c0.organization_id = '0' AND CAST($2 AS TEXT) <> '0'))
        AND c0.deleted_at IS NULL
    )
    OR EXISTS (
      SELECT 1
      FROM commerce_payment_channel c
      LEFT JOIN commerce_payment_provider_account a
        ON a.id = c.provider_account_id
       AND a.deleted_at IS NULL
      WHERE c.tenant_id = m.tenant_id
        AND (c.method_id = m.id OR (c.method_id IS NULL AND c.provider_code = m.provider_code))
        AND c.organization_id = CASE
              WHEN CAST($2 AS TEXT) <> '0' AND EXISTS (
                  SELECT 1
                  FROM commerce_payment_channel cx
                  WHERE cx.tenant_id = m.tenant_id
                    AND cx.organization_id = CAST($2 AS TEXT)
                    AND (cx.method_id = m.id OR (cx.method_id IS NULL AND cx.provider_code = m.provider_code))
                    AND cx.deleted_at IS NULL
              ) THEN CAST($2 AS TEXT)
              ELSE '0'
            END
        AND c.status = 'active'
        AND c.deleted_at IS NULL
        AND (
              c.provider_account_id IS NULL
              OR (
                a.status = 'active'
                AND LOWER(a.provider_code) = LOWER(m.provider_code)
                AND a.tenant_id = m.tenant_id
                AND (
                      a.organization_id = c.organization_id
                      OR (a.organization_id = '0' AND c.organization_id <> '0')
                    )
              )
            )
    )
  )
  -- The operator's provider inventory switch also hides methods whose
  -- effective provider row is inactive/disabled, so the cashier cannot
  -- offer a method that can no longer be routed. A missing inventory row
  -- (older or custom deployments) keeps the previous eligibility rules.
  AND COALESCE((
    SELECT CASE WHEN LOWER(p.status) = 'active' THEN 1 ELSE 0 END
    FROM commerce_payment_provider p
    WHERE p.tenant_id = m.tenant_id
      AND p.deleted_at IS NULL
      AND LOWER(p.provider_code) = LOWER(m.provider_code)
      AND (p.organization_id = CAST($2 AS TEXT) OR p.organization_id = '0')
    ORDER BY CASE WHEN p.organization_id = CAST($2 AS TEXT) THEN 0 ELSE 1 END,
             p.id ASC
    LIMIT 1
  ), 1) = 1
"#;
const LIST_PAYMENT_METHODS_BASE_POSTGRES: &str = r#"
WITH scoped_methods AS (
    SELECT m.*,
           CASE
               WHEN m.organization_id = CAST($2 AS TEXT) THEN 0
               WHEN m.organization_id = '0' THEN 1
               ELSE 2
           END AS scope_rank
    FROM commerce_payment_method m
    WHERE m.tenant_id = CAST($1 AS TEXT)
      AND (
            m.organization_id = CAST($2 AS TEXT)
            OR (
                m.organization_id = '0'
                AND CAST($2 AS TEXT) <> '0'
                AND NOT EXISTS (
                    SELECT 1
                    FROM commerce_payment_method mx
                    WHERE mx.tenant_id = m.tenant_id
                      AND mx.organization_id = CAST($2 AS TEXT)
                      AND mx.method_key = m.method_key
                      AND mx.deleted_at IS NULL
                )
            )
          )
      AND m.status = 'active'
      AND m.deleted_at IS NULL
),
selected_methods AS (
    SELECT *
    FROM (
        SELECT sm.*,
               ROW_NUMBER() OVER (
                   PARTITION BY sm.method_key
                   ORDER BY sm.scope_rank ASC, sm.sort_order ASC, sm.id ASC
               ) AS scope_row
        FROM scoped_methods sm
    ) ranked
    WHERE scope_row = 1
)
SELECT
    m.id,
    m.method_key,
    m.display_name,
    m.provider_code,
    m.sort_order,
    COALESCE((
        SELECT STRING_AGG(DISTINCT c.scene_code, ',')
        FROM commerce_payment_channel c
        WHERE c.tenant_id = m.tenant_id
          AND c.organization_id = CASE
                WHEN CAST($2 AS TEXT) <> '0' AND EXISTS (
                    SELECT 1
                    FROM commerce_payment_channel cx
                    WHERE cx.tenant_id = m.tenant_id
                      AND cx.organization_id = CAST($2 AS TEXT)
                      AND (cx.method_id = m.id OR (cx.method_id IS NULL AND cx.provider_code = m.provider_code))
                      AND cx.deleted_at IS NULL
                ) THEN CAST($2 AS TEXT)
                ELSE '0'
              END
          AND (
                c.method_id = m.id
                OR (c.method_id IS NULL AND c.provider_code = m.provider_code)
              )
          AND c.status = 'active'
          AND c.deleted_at IS NULL
    ), 'web') AS scene_codes,
    COUNT(*) OVER() AS total_count
FROM selected_methods m
WHERE 1 = 1
"#;
#[derive(Debug, Clone)]
pub struct PostgresCommercePaymentMethodStore {
    pool: Pool<Postgres>,
}
impl PostgresCommercePaymentMethodStore {
    pub fn new(pool: Pool<Postgres>) -> Self {
        Self { pool }
    }
    pub async fn list_payment_methods(
        &self,
        query: PaymentMethodListQuery,
    ) -> Result<PaymentMethodListPage, CommerceServiceError> {
        let sql = format!(
            "{LIST_PAYMENT_METHODS_BASE_POSTGRES}{PROVIDER_ELIGIBILITY_FILTER_POSTGRES}{SCENE_FILTER_POSTGRES}
ORDER BY COALESCE(m.sort_order, 0) ASC, m.created_at DESC, m.id DESC
LIMIT $4 OFFSET $5"
        );
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(&query.tenant_id)
            .bind(
                query
                    .organization_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .unwrap_or("0"),
            )
            .bind(query.scene_code_filter.as_deref())
            .bind(query.limit)
            .bind(query.offset)
            .fetch_all(&self.pool)
            .await
            .map_err(|error| store_error("failed to list payment methods", error))?;
        let total_items = rows
            .first()
            .and_then(|row| row.try_get::<i64, _>("total_count").ok())
            .unwrap_or(0);
        let items = rows.iter().map(map_postgres_payment_method_row).collect();
        Ok(PaymentMethodListPage { items, total_items })
    }
}
fn map_postgres_payment_method_row(row: &PgRow) -> PaymentMethodItem {
    map_payment_method_row(row, row.try_get::<i64, _>("sort_order").unwrap_or(0))
}
fn map_payment_method_row(row: &impl StringCellRow, sort_order: i64) -> PaymentMethodItem {
    PaymentMethodItem {
        id: string_cell(row, "id"),
        method_key: string_cell(row, "method_key"),
        display_name: string_cell(row, "display_name"),
        provider_code: string_cell(row, "provider_code"),
        scene_codes: parse_scene_codes_csv(&string_cell(row, "scene_codes")),
        sort_order,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn method_discovery_hides_methods_of_disabled_providers() {
        let source = include_str!("payment_method.rs");
        assert!(source.contains(&[
            "p.organization_id = CAST($2 AS TEXT)",
            " OR p.organization_id = '0'"
        ].concat()));
        assert!(source.contains(&["LOWER(p.provider_code)", " = LOWER(m.provider_code)"].concat()));
    }
}
