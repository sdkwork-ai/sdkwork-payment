//! Reconciliation executor persistence.
//!
//! The reconciliation run row, the attempt scan, and the mismatch store live
//! here. Money is read-only: no statement in this module updates
//! `commerce_payment_attempt`, `commerce_payment_intent`, or `commerce_refund`.
//! Only the run's own bookkeeping columns and the derived mismatch rows are
//! written.
//!
//! Claims are transaction-scoped (`FOR UPDATE SKIP LOCKED` + a status flip), so
//! two operators or processes cannot execute the same queued run concurrently.
//! A `running` run whose `updated_at` heartbeat is stale may be re-claimed, so
//! a process that died mid-execution cannot strand the run in `running`
//! forever.

use sdkwork_contract_service::CommerceServiceError;
use sdkwork_payment_service::{
    bounded_failure_reason, ReconciliationAttempt, ReconciliationAttemptPage,
    ReconciliationAttemptSourcePort, ReconciliationError, ReconciliationExecution,
    ReconciliationFuture, ReconciliationMismatch, ReconciliationRunStatus,
};
use sqlx::{Pool, Postgres, Row};

use crate::admin_audit::{record_admin_audit_event_in_transaction, AdminAuditEvent};
use crate::shared::{concrete_organization_scope, store_error};

/// A `running` reconciliation run whose heartbeat is older than this may be
/// re-claimed: the previous executor is presumed dead.
pub const RECONCILIATION_RUN_STALE_AFTER_SECONDS: i64 = 900;

/// Defensive cap on mismatch rows returned with one run detail. The executor is
/// bounded to 500 attempts and at most three divergence kinds per attempt, so
/// this only guards against a corrupted row set.
pub const RECONCILIATION_MISMATCH_DETAIL_LIMIT: i64 = 2_000;

/// A run claimed for execution.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ClaimedReconciliationRun {
    pub id: String,
    pub tenant_id: String,
    pub organization_id: Option<String>,
    pub run_no: String,
    pub provider_code: String,
    pub provider_account_id: Option<String>,
    pub reconciliation_type: String,
    pub period_start: String,
    pub period_end: String,
    pub currency_code: String,
}

/// Outcome of a claim attempt; every variant maps to a distinct HTTP response.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum ReconciliationClaimOutcome {
    Claimed(ClaimedReconciliationRun),
    NotFound,
    /// Another executor holds a fresh claim.
    AlreadyRunning,
    /// The run already reached a terminal state.
    NotExecutable {
        status: String,
    },
}

/// Read projection of a reconciliation run for the admin detail surface.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ReconciliationRunRecord {
    pub id: String,
    pub run_no: String,
    pub provider_code: String,
    pub provider_account_id: Option<String>,
    pub reconciliation_type: String,
    pub period_start: String,
    pub period_end: String,
    pub status: String,
    pub matched_count: i64,
    pub mismatched_count: i64,
    pub unmatched_count: i64,
    /// Smallest-unit amount, exactly as stored.
    pub total_difference_amount: String,
    pub currency_code: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub failure_reason: Option<String>,
    pub created_at: String,
}

/// Read projection of one persisted mismatch.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ReconciliationMismatchRecord {
    pub id: String,
    pub run_id: String,
    pub payment_intent_id: Option<String>,
    pub payment_attempt_id: Option<String>,
    pub provider_code: String,
    pub provider_transaction_id: Option<String>,
    pub out_trade_no: Option<String>,
    pub mismatch_kind: String,
    pub local_status: Option<String>,
    pub provider_status: Option<String>,
    /// Local attempt amount in integer minor units.
    pub local_amount: String,
    /// Provider amount in integer minor units; absent when the provider did not
    /// report one (a missing trade).
    pub provider_amount: Option<String>,
    pub currency_code: String,
    pub created_at: String,
}

/// Claims `run_id` for this executor.
///
/// The row is locked `FOR UPDATE SKIP LOCKED`; a queued run, or a `running` run
/// whose heartbeat is stale, flips to `running` in the same transaction. Stale
/// mismatch rows from a crashed execution are cleared so the new execution
/// starts from a clean, self-consistent result set.
pub async fn claim_reconciliation_run_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    run_id: &str,
    stale_after_seconds: i64,
) -> Result<ReconciliationClaimOutcome, CommerceServiceError> {
    let organization_scope = concrete_organization_scope(organization_id);
    let mut transaction = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin reconciliation run claim", error))?;
    let row = sqlx::query(
        r#"
        SELECT id, tenant_id, organization_id, run_no, provider_code, provider_account_id,
               reconciliation_type,
               TO_CHAR(period_start AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_start,
               TO_CHAR(period_end AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_end,
               status, currency_code,
               (status = 'running'
                AND updated_at > NOW() - make_interval(secs => CAST($4 AS DOUBLE PRECISION))) AS fresh_running
        FROM commerce_payment_reconciliation_run
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
          AND deleted_at IS NULL
        FOR UPDATE SKIP LOCKED
        "#,
    )
    .bind(run_id)
    .bind(tenant_id)
    .bind(organization_scope)
    .bind(stale_after_seconds as f64)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|error| store_error("failed to claim reconciliation run", error))?;
    let Some(row) = row else {
        transaction
            .commit()
            .await
            .map_err(|error| store_error("failed to commit reconciliation claim", error))?;
        return Ok(reconciliation_claim_miss(pool, tenant_id, organization_id, run_id).await?);
    };
    let status = string_cell(&row, "status");
    let fresh_running: bool = row.try_get("fresh_running").unwrap_or(false);
    if status.eq_ignore_ascii_case("running") && fresh_running {
        return Ok(ReconciliationClaimOutcome::AlreadyRunning);
    }
    if !matches!(status.as_str(), "queued" | "running") {
        return Ok(ReconciliationClaimOutcome::NotExecutable { status });
    }

    sqlx::query(
        r#"
        DELETE FROM commerce_payment_reconciliation_mismatch
        WHERE tenant_id = CAST($1 AS TEXT)
          AND run_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
        "#,
    )
    .bind(tenant_id)
    .bind(run_id)
    .bind(organization_scope)
    .execute(&mut *transaction)
    .await
    .map_err(|error| store_error("failed to clear stale reconciliation mismatches", error))?;

    let row = sqlx::query(
        r#"
        UPDATE commerce_payment_reconciliation_run
        SET status = 'running',
            started_at = COALESCE(started_at, NOW()),
            finished_at = NULL,
            failure_reason = NULL,
            updated_at = NOW(),
            version = version + 1
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
          AND status IN ('queued', 'running')
          AND deleted_at IS NULL
        RETURNING id, tenant_id, organization_id, run_no, provider_code, provider_account_id,
                  reconciliation_type,
                  TO_CHAR(period_start AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_start,
                  TO_CHAR(period_end AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_end,
                  status, currency_code
        "#,
    )
    .bind(run_id)
    .bind(tenant_id)
    .bind(organization_scope)
    .fetch_one(&mut *transaction)
    .await
    .map_err(|error| store_error("failed to mark reconciliation run running", error))?;
    let claimed = map_claimed_run(&row);
    transaction
        .commit()
        .await
        .map_err(|error| store_error("failed to commit reconciliation run claim", error))?;
    Ok(ReconciliationClaimOutcome::Claimed(claimed))
}

async fn reconciliation_claim_miss(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    run_id: &str,
) -> Result<ReconciliationClaimOutcome, CommerceServiceError> {
    let organization_id = concrete_organization_scope(organization_id);
    let row = sqlx::query(
        r#"
        SELECT status
        FROM commerce_payment_reconciliation_run
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
          AND deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(run_id)
    .bind(tenant_id)
    .bind(organization_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to read reconciliation run status", error))?;
    Ok(match row {
        Some(row) => ReconciliationClaimOutcome::NotExecutable {
            status: string_cell(&row, "status"),
        },
        None => ReconciliationClaimOutcome::NotFound,
    })
}

/// Loads one run for the admin detail surface.
pub async fn load_reconciliation_run_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    run_id: &str,
) -> Result<Option<ReconciliationRunRecord>, CommerceServiceError> {
    let organization_id = concrete_organization_scope(organization_id);
    let row = sqlx::query(
        r#"
        SELECT id, run_no, provider_code, provider_account_id, reconciliation_type,
               TO_CHAR(period_start AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_start,
               TO_CHAR(period_end AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS period_end,
               status, matched_count, mismatched_count, unmatched_count,
               CAST(COALESCE(total_difference_amount, 0) AS BIGINT)::TEXT AS total_difference_amount,
               currency_code,
               TO_CHAR(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS started_at,
               TO_CHAR(finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS finished_at,
               failure_reason,
               TO_CHAR(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at
        FROM commerce_payment_reconciliation_run
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($2 AS TEXT)
          AND organization_id = CAST($3 AS TEXT)
          AND deleted_at IS NULL
        LIMIT 1
        "#,
    )
    .bind(run_id)
    .bind(tenant_id)
    .bind(organization_id)
    .fetch_optional(pool)
    .await
    .map_err(|error| store_error("failed to load reconciliation run", error))?;
    Ok(row.as_ref().map(map_run_record))
}

/// Lists the persisted mismatch rows of one run, oldest first.
pub async fn list_reconciliation_mismatches_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    run_id: &str,
) -> Result<Vec<ReconciliationMismatchRecord>, CommerceServiceError> {
    let organization_id = concrete_organization_scope(organization_id);
    let rows = sqlx::query(
        r#"
        SELECT m.id, m.run_id, m.payment_intent_id, m.payment_attempt_id, m.provider_code,
               m.provider_transaction_id, m.out_trade_no, m.mismatch_kind, m.local_status,
               m.provider_status,
               CAST(COALESCE(m.local_amount, 0) AS BIGINT)::TEXT AS local_amount,
               CAST(m.provider_amount AS BIGINT)::TEXT AS provider_amount,
               m.currency_code,
               TO_CHAR(m.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at
        FROM commerce_payment_reconciliation_mismatch m
        JOIN commerce_payment_reconciliation_run r
          ON r.id = m.run_id
         AND r.tenant_id = m.tenant_id
         AND r.organization_id = m.organization_id
        WHERE m.tenant_id = CAST($1 AS TEXT)
          AND m.organization_id = CAST($2 AS TEXT)
          AND m.run_id = CAST($3 AS TEXT)
          AND r.deleted_at IS NULL
        ORDER BY m.created_at ASC, m.id ASC
        LIMIT $4
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(run_id)
    .bind(RECONCILIATION_MISMATCH_DETAIL_LIMIT)
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to list reconciliation mismatches", error))?;
    Ok(rows.iter().map(map_mismatch_record).collect())
}

/// Loads one bounded keyset page of the run's attempt set.
///
/// The scan is read-only and filtered by tenant, organization scope, provider,
/// the run's period, and — when the run pinned a provider account — the
/// attempt's provider-account snapshot. `cursor` is the last attempt id of the
/// previous page; attempts are ordered by primary key so pages never overlap.
///
/// # Errors
/// Storage error when the tenant/period projection is unusable; a malformed
/// stored amount is a storage error, never a silently skipped attempt.
#[allow(clippy::too_many_arguments)]
pub async fn load_reconciliation_attempt_page_postgres(
    pool: &Pool<Postgres>,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_code: &str,
    provider_account_id: Option<&str>,
    period_start: &str,
    period_end: &str,
    cursor: Option<&str>,
    limit: usize,
) -> Result<ReconciliationAttemptPage, CommerceServiceError> {
    let organization_id = concrete_organization_scope(organization_id);
    let limit = limit.clamp(1, 200) as i64;
    let rows = sqlx::query(
        r#"
        SELECT pa.id, pa.payment_intent_id, pa.provider_code, pa.provider_transaction_id,
               COALESCE(pa.out_trade_no, '') AS out_trade_no, pa.status,
               CAST(COALESCE(pa.amount, 0) AS BIGINT)::TEXT AS amount_minor,
               pa.currency_code, pa.provider_account_id, pa.provider_app_id
        FROM commerce_payment_attempt pa
        WHERE pa.tenant_id = CAST($1 AS TEXT)
          AND pa.organization_id = CAST($2 AS TEXT)
          AND LOWER(pa.provider_code) = LOWER(CAST($3 AS TEXT))
          AND pa.created_at >= CAST($4 AS TIMESTAMPTZ)
          AND pa.created_at <= CAST($5 AS TIMESTAMPTZ)
          AND pa.deleted_at IS NULL
          AND ($6::text IS NULL OR pa.id > CAST($6 AS TEXT))
          AND ($7::text IS NULL
               OR COALESCE(NULLIF(pa.callback_payload->>'providerAccountId', ''), '') = $7)
        ORDER BY pa.id ASC
        LIMIT $8
        "#,
    )
    .bind(tenant_id)
    .bind(organization_id)
    .bind(provider_code)
    .bind(period_start)
    .bind(period_end)
    .bind(cursor)
    .bind(provider_account_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|error| store_error("failed to scan reconciliation attempts", error))?;
    let attempts = rows
        .iter()
        .map(map_attempt)
        .collect::<Result<Vec<_>, _>>()?;
    let next_cursor = (attempts.len() as i64 == limit)
        .then(|| attempts.last().map(|attempt| attempt.attempt_id.clone()))
        .flatten();
    Ok(ReconciliationAttemptPage {
        attempts,
        next_cursor,
    })
}

/// SQL attempt source bound to one claimed run.
pub struct PostgresReconciliationAttemptSource {
    pool: Pool<Postgres>,
    tenant_id: String,
    organization_id: Option<String>,
    provider_code: String,
    provider_account_id: Option<String>,
    period_start: String,
    period_end: String,
}

impl PostgresReconciliationAttemptSource {
    #[must_use]
    pub fn new(pool: Pool<Postgres>, run: &ClaimedReconciliationRun) -> Self {
        Self {
            pool,
            tenant_id: run.tenant_id.clone(),
            organization_id: run.organization_id.clone(),
            provider_code: run.provider_code.clone(),
            provider_account_id: run.provider_account_id.clone(),
            period_start: run.period_start.clone(),
            period_end: run.period_end.clone(),
        }
    }
}

impl ReconciliationAttemptSourcePort for PostgresReconciliationAttemptSource {
    fn load_attempt_page<'a>(
        &'a self,
        cursor: Option<&'a str>,
        limit: usize,
    ) -> ReconciliationFuture<'a, ReconciliationAttemptPage> {
        Box::pin(async move {
            load_reconciliation_attempt_page_postgres(
                &self.pool,
                &self.tenant_id,
                self.organization_id.as_deref(),
                &self.provider_code,
                self.provider_account_id.as_deref(),
                &self.period_start,
                &self.period_end,
                cursor,
                limit,
            )
            .await
            .map_err(|error| ReconciliationError::new(error.message().to_string()))
        })
    }
}

/// Persists the executor result and the run's terminal state atomically.
///
/// The mismatch rows, the run counters/status, and — when supplied — the admin
/// audit record share one transaction, so a completed execution can never
/// commit without its findings or its audit trail.
///
/// # Errors
/// Conflict when the run is no longer `running` (another executor re-claimed or
/// finalized it); storage error when the writes fail.
pub async fn finalize_reconciliation_run_postgres(
    pool: &Pool<Postgres>,
    run: &ClaimedReconciliationRun,
    execution: &ReconciliationExecution,
    audit: Option<&AdminAuditEvent<'_>>,
) -> Result<ReconciliationRunStatus, CommerceServiceError> {
    let status = execution.status();
    let failure_reason = execution.failure_reason();
    let mut transaction = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin reconciliation finalization", error))?;

    for mismatch in &execution.mismatches {
        insert_reconciliation_mismatch(&mut transaction, run, mismatch).await?;
    }

    let updated = sqlx::query(
        r#"
        UPDATE commerce_payment_reconciliation_run
        SET status = $2,
            matched_count = CAST($3 AS INTEGER),
            mismatched_count = CAST($4 AS INTEGER),
            unmatched_count = CAST($5 AS INTEGER),
            total_difference_amount = CAST($6 AS BIGINT),
            failure_reason = $7,
            finished_at = NOW(),
            updated_at = NOW(),
            version = version + 1
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($8 AS TEXT)
          AND organization_id = CAST($9 AS TEXT)
          AND status = 'running'
        "#,
    )
    .bind(&run.id)
    .bind(status.as_str())
    .bind(counter_to_string(execution.matched_count))
    .bind(counter_to_string(execution.mismatched_count))
    .bind(counter_to_string(execution.unmatched_count))
    .bind(execution.total_difference_amount_minor.to_string())
    .bind(failure_reason.as_deref())
    .bind(&run.tenant_id)
    .bind(
        run.organization_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("0"),
    )
    .execute(&mut *transaction)
    .await
    .map_err(|error| store_error("failed to finalize reconciliation run", error))?;
    if updated.rows_affected() == 0 {
        return Err(CommerceServiceError::conflict(
            "reconciliation run is no longer running",
        ));
    }

    if let Some(audit) = audit {
        record_admin_audit_event_in_transaction(&mut transaction, audit).await?;
    }

    transaction
        .commit()
        .await
        .map_err(|error| store_error("failed to commit reconciliation finalization", error))?;
    Ok(status)
}

/// Marks a claimed run failed before or instead of an executor result.
///
/// Used when the execution cannot even start (for example the run's provider
/// account no longer resolves). The reason is bounded and the audit record
/// commits with the failure.
pub async fn fail_reconciliation_run_postgres(
    pool: &Pool<Postgres>,
    run: &ClaimedReconciliationRun,
    reason: &str,
    audit: Option<&AdminAuditEvent<'_>>,
) -> Result<(), CommerceServiceError> {
    let reason = bounded_failure_reason(reason);
    let mut transaction = pool
        .begin()
        .await
        .map_err(|error| store_error("failed to begin reconciliation failure write", error))?;
    let updated = sqlx::query(
        r#"
        UPDATE commerce_payment_reconciliation_run
        SET status = 'failed',
            failure_reason = $2,
            finished_at = NOW(),
            updated_at = NOW(),
            version = version + 1
        WHERE id = CAST($1 AS TEXT)
          AND tenant_id = CAST($3 AS TEXT)
          AND organization_id = CAST($4 AS TEXT)
          AND status = 'running'
        "#,
    )
    .bind(&run.id)
    .bind(&reason)
    .bind(&run.tenant_id)
    .bind(
        run.organization_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("0"),
    )
    .execute(&mut *transaction)
    .await
    .map_err(|error| store_error("failed to mark reconciliation run failed", error))?;
    if updated.rows_affected() == 0 {
        return Err(CommerceServiceError::conflict(
            "reconciliation run is no longer running",
        ));
    }
    if let Some(audit) = audit {
        record_admin_audit_event_in_transaction(&mut transaction, audit).await?;
    }
    transaction
        .commit()
        .await
        .map_err(|error| store_error("failed to commit reconciliation failure", error))?;
    Ok(())
}

async fn insert_reconciliation_mismatch(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    run: &ClaimedReconciliationRun,
    mismatch: &ReconciliationMismatch,
) -> Result<(), CommerceServiceError> {
    sqlx::query(
        r#"
        INSERT INTO commerce_payment_reconciliation_mismatch
            (id, tenant_id, organization_id, run_id, payment_intent_id, payment_attempt_id,
             provider_code, provider_transaction_id, out_trade_no, mismatch_kind, local_status,
             provider_status, local_amount, provider_amount, currency_code, created_at)
        VALUES
            (CAST($1 AS TEXT), CAST($2 AS TEXT), CAST($3 AS TEXT), CAST($4 AS TEXT), $5, $6,
             $7, $8, $9, $10, $11, $12, CAST($13 AS BIGINT), CAST($14 AS BIGINT), $15, NOW())
        ON CONFLICT DO NOTHING
        "#,
    )
    .bind(crate::entity_identity::next_snowflake_id())
    .bind(&run.tenant_id)
    .bind(
        run.organization_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("0"),
    )
    .bind(&run.id)
    .bind(&mismatch.payment_intent_id)
    .bind(&mismatch.payment_attempt_id)
    .bind(&mismatch.provider_code)
    .bind(mismatch.provider_transaction_id.as_deref())
    .bind(mismatch.out_trade_no.as_deref())
    .bind(mismatch.mismatch_kind.as_str())
    .bind(&mismatch.local_status)
    .bind(mismatch.provider_status.as_deref())
    .bind(mismatch.local_amount_minor.to_string())
    .bind(
        mismatch
            .provider_amount_minor
            .map(|amount| amount.to_string()),
    )
    .bind(&mismatch.currency_code)
    .execute(&mut **transaction)
    .await
    .map(|_| ())
    .map_err(|error| store_error("failed to record reconciliation mismatch", error))
}

fn counter_to_string(value: u64) -> String {
    i64::try_from(value).unwrap_or(i64::MAX).to_string()
}

fn map_attempt(row: &sqlx::postgres::PgRow) -> Result<ReconciliationAttempt, CommerceServiceError> {
    let amount_minor: String = string_cell(row, "amount_minor");
    let amount_minor = amount_minor.parse::<i64>().map_err(|_| {
        CommerceServiceError::storage(format!(
            "reconciliation attempt amount is not a smallest-unit integer: {amount_minor:?}"
        ))
    })?;
    Ok(ReconciliationAttempt {
        attempt_id: string_cell(row, "id"),
        payment_intent_id: string_cell(row, "payment_intent_id"),
        provider_code: string_cell(row, "provider_code"),
        provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
        out_trade_no: string_cell(row, "out_trade_no"),
        status: string_cell(row, "status"),
        amount_minor,
        currency_code: string_cell(row, "currency_code"),
        provider_account_id: optional_string_cell(row, "provider_account_id"),
        provider_app_id: optional_string_cell(row, "provider_app_id"),
    })
}

fn map_claimed_run(row: &sqlx::postgres::PgRow) -> ClaimedReconciliationRun {
    ClaimedReconciliationRun {
        id: string_cell(row, "id"),
        tenant_id: string_cell(row, "tenant_id"),
        organization_id: optional_string_cell(row, "organization_id"),
        run_no: string_cell(row, "run_no"),
        provider_code: string_cell(row, "provider_code"),
        provider_account_id: optional_string_cell(row, "provider_account_id"),
        reconciliation_type: string_cell(row, "reconciliation_type"),
        period_start: string_cell(row, "period_start"),
        period_end: string_cell(row, "period_end"),
        currency_code: string_cell(row, "currency_code"),
    }
}

fn map_run_record(row: &sqlx::postgres::PgRow) -> ReconciliationRunRecord {
    ReconciliationRunRecord {
        id: string_cell(row, "id"),
        run_no: string_cell(row, "run_no"),
        provider_code: string_cell(row, "provider_code"),
        provider_account_id: optional_string_cell(row, "provider_account_id"),
        reconciliation_type: string_cell(row, "reconciliation_type"),
        period_start: string_cell(row, "period_start"),
        period_end: string_cell(row, "period_end"),
        status: string_cell(row, "status"),
        matched_count: row
            .try_get::<i32, _>("matched_count")
            .map(i64::from)
            .unwrap_or(0),
        mismatched_count: row
            .try_get::<i32, _>("mismatched_count")
            .map(i64::from)
            .unwrap_or(0),
        unmatched_count: row
            .try_get::<i32, _>("unmatched_count")
            .map(i64::from)
            .unwrap_or(0),
        total_difference_amount: string_cell(row, "total_difference_amount"),
        currency_code: string_cell(row, "currency_code"),
        started_at: optional_string_cell(row, "started_at"),
        finished_at: optional_string_cell(row, "finished_at"),
        failure_reason: optional_string_cell(row, "failure_reason"),
        created_at: string_cell(row, "created_at"),
    }
}

fn map_mismatch_record(row: &sqlx::postgres::PgRow) -> ReconciliationMismatchRecord {
    ReconciliationMismatchRecord {
        id: string_cell(row, "id"),
        run_id: string_cell(row, "run_id"),
        payment_intent_id: optional_string_cell(row, "payment_intent_id"),
        payment_attempt_id: optional_string_cell(row, "payment_attempt_id"),
        provider_code: string_cell(row, "provider_code"),
        provider_transaction_id: optional_string_cell(row, "provider_transaction_id"),
        out_trade_no: optional_string_cell(row, "out_trade_no"),
        mismatch_kind: string_cell(row, "mismatch_kind"),
        local_status: optional_string_cell(row, "local_status"),
        provider_status: optional_string_cell(row, "provider_status"),
        local_amount: string_cell(row, "local_amount"),
        provider_amount: optional_string_cell(row, "provider_amount"),
        currency_code: string_cell(row, "currency_code"),
        created_at: string_cell(row, "created_at"),
    }
}

fn string_cell(row: &sqlx::postgres::PgRow, column: &str) -> String {
    optional_string_cell(row, column).unwrap_or_default()
}

fn optional_string_cell(row: &sqlx::postgres::PgRow, column: &str) -> Option<String> {
    row.try_get::<Option<String>, _>(column).ok().flatten()
}

#[cfg(test)]
mod tests {
    /// The shipped migration is the schema authority the executor writes to.
    const MIGRATION_UP: &str = include_str!(
        "../../../database/migrations/postgres/0014_payment_reconciliation_executor.up.sql"
    );
    const MIGRATION_DOWN: &str = include_str!(
        "../../../database/migrations/postgres/0014_payment_reconciliation_executor.down.sql"
    );
    /// The executor's own SQL, read back as text: the static guard proves the
    /// reconciliation path writes the mismatch store and never mutates money.
    const EXECUTOR_SOURCE: &str = include_str!("reconciliation.rs");

    #[test]
    fn migration_creates_the_mismatch_store_and_run_lifecycle_columns() {
        assert!(MIGRATION_UP
            .contains("CREATE TABLE IF NOT EXISTS commerce_payment_reconciliation_mismatch"));
        for column in ["run_id", "mismatch_kind", "local_status", "provider_status"] {
            assert!(MIGRATION_UP.contains(column), "missing column {column}");
        }
        for kind in [
            "amount",
            "currency",
            "status",
            "missing_local",
            "missing_provider",
        ] {
            assert!(
                MIGRATION_UP.contains(&format!("'{kind}'")),
                "mismatch_kind CHECK must allow {kind}"
            );
        }
        assert!(MIGRATION_UP.contains(
            "CREATE INDEX IF NOT EXISTS idx_commerce_payment_reconciliation_mismatch_run"
        ));
        assert!(MIGRATION_UP.contains(
            "CREATE INDEX IF NOT EXISTS idx_commerce_payment_reconciliation_mismatch_intent"
        ));
        for run_column in ["started_at", "finished_at", "failure_reason"] {
            assert!(
                MIGRATION_UP.contains(&format!("ADD COLUMN IF NOT EXISTS {run_column}")),
                "missing run lifecycle column {run_column}"
            );
        }
    }

    #[test]
    fn down_migration_reverses_the_mismatch_store_and_columns() {
        assert!(MIGRATION_DOWN
            .contains("DROP TABLE IF EXISTS commerce_payment_reconciliation_mismatch"));
        for run_column in ["started_at", "finished_at", "failure_reason"] {
            assert!(
                MIGRATION_DOWN.contains(&format!("DROP COLUMN IF EXISTS {run_column}")),
                "down migration must drop {run_column}"
            );
        }
    }

    #[test]
    fn executor_sql_uses_the_mismatch_store_and_is_read_only_against_money() {
        // Inspect only the production source: the test module itself names the
        // forbidden statement shapes it is checking for.
        let production = EXECUTOR_SOURCE
            .split("#[cfg(test)]")
            .next()
            .unwrap_or(EXECUTOR_SOURCE);
        assert!(production.contains("INSERT INTO commerce_payment_reconciliation_mismatch"));
        assert!(production.contains("DELETE FROM commerce_payment_reconciliation_mismatch"));
        assert!(production.contains("FROM commerce_payment_reconciliation_mismatch m"));
        assert!(production.contains("FROM commerce_payment_attempt pa"));
        // Reconciliation must never write an attempt, an intent, or a refund.
        for forbidden in [
            "UPDATE commerce_payment_attempt",
            "UPDATE commerce_payment_intent",
            "UPDATE commerce_refund",
            "DELETE FROM commerce_payment_attempt",
            "DELETE FROM commerce_payment_intent",
            "DELETE FROM commerce_refund",
            "INSERT INTO commerce_payment_attempt",
            "INSERT INTO commerce_payment_intent",
            "INSERT INTO commerce_refund",
        ] {
            assert!(
                !production.contains(forbidden),
                "reconciliation must not execute {forbidden}"
            );
        }
    }
}
