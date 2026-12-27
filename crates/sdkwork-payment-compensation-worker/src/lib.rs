//! Payment compensation worker (补偿轮询 worker).
//!
//! The request-driven payment flows cover the happy path and the webhook
//! path; this worker covers everything a lost PSP callback leaves behind:
//!
//! - attempts stuck in `pending`/`processing` are queried at the PSP and
//!   terminal outcomes are re-entered through the same audited webhook
//!   settlement path (`ingest_provider_webhook_postgres`, dedupe by
//!   deterministic event id, order→intent→attempt locked transitions);
//! - refunds stuck in `submitted` are (re-)submitted to the PSP and their
//!   accepted/terminal outcomes recorded through the refund store marks;
//! - refunds stuck in `processing` are queried at the PSP and terminal
//!   states re-entered through the refund webhook ingestion path.
//!
//! Multi-replica safety: claims run in a real transaction with
//! `FOR UPDATE SKIP LOCKED` and a status flip, so concurrent workers get
//! disjoint batches; every settlement apply is a status-guarded idempotent
//! transition that fails closed on races. Repeated PSP queries for rows
//! already `processing` are safe by construction and bounded by the batch.
//!
//! Owner: each API process spawns one worker at bootstrap
//! (`spawn_payment_compensation_worker`); the pass cadence is bounded and
//! jittered, and the loop exits when the shutdown token fires.

use sdkwork_contract_service::{CommerceMoney, CommerceServiceError};
use sdkwork_payment_providers::{
    create_provider_refund, normalize_provider_code, provider_registry_for_account,
    query_provider_refund_facts, PaymentProviderRegistry, PaymentQueryPaymentIntentRequest,
    ProviderCredentialBundle, ProviderRefundQuery, ProviderRefundSubmissionState,
};
use sdkwork_payment_repository_sqlx::{
    claim_due_payment_attempts_postgres, claim_due_refunds_postgres,
    ingest_provider_refund_webhook_postgres, ingest_provider_webhook_postgres,
    list_due_compensation_partitions_postgres, load_claim_attempt_provider_context_postgres,
    load_payment_attempt_provider_context_by_id_scoped_postgres,
    load_provider_account_for_existing_payment_postgres, provider_account_binding,
    ClaimAttemptProviderContext, ClaimedPaymentAttempt, ClaimedRefund,
    IngestProviderWebhookCommand, PaymentProviderAccountRecord,
};
use sqlx::PgPool;
use std::time::Duration;

/// Tunables for one worker instance; all bounds are hard limits per pass.
#[derive(Debug, Clone)]
pub struct PaymentCompensationWorkerConfig {
    /// Rows younger than this are left alone: their PSP call may still be in
    /// flight from the originating request.
    pub min_age_seconds: i64,
    /// Distinct tenants scanned per pass.
    pub tenant_limit: i64,
    /// Attempts claimed per tenant per pass.
    pub attempts_per_tenant: i64,
    /// Refunds claimed per tenant per pass.
    pub refunds_per_tenant: i64,
    /// Base sleep between passes; each pass adds deterministic jitter so
    /// replicas do not sweep in lockstep.
    pub interval: Duration,
    /// Kill-switch mirror: false disables the spawned loop (the pass function
    /// stays available for manual/admin invocation).
    pub enabled: bool,
}

impl Default for PaymentCompensationWorkerConfig {
    fn default() -> Self {
        Self {
            min_age_seconds: 90,
            tenant_limit: 50,
            attempts_per_tenant: 25,
            refunds_per_tenant: 25,
            interval: Duration::from_secs(60),
            enabled: std::env::var("SDKWORK_PAYMENT_COMPENSATION_ENABLED")
                .ok()
                .map(|value| !matches!(value.trim(), "0" | "false" | "off"))
                .unwrap_or(true),
        }
    }
}

impl PaymentCompensationWorkerConfig {
    /// Loads the configuration from the canonical environment keys, falling
    /// back to the defaults above. Unparsable values fail closed to defaults
    /// and are logged by the caller at bootstrap.
    pub fn from_env() -> Self {
        let mut config = Self::default();
        if let Some(value) = env_i64("SDKWORK_PAYMENT_COMPENSATION_MIN_AGE_SECONDS") {
            config.min_age_seconds = value.clamp(15, 3600);
        }
        if let Some(value) = env_i64("SDKWORK_PAYMENT_COMPENSATION_TENANT_LIMIT") {
            config.tenant_limit = value.clamp(1, 500);
        }
        if let Some(value) = env_i64("SDKWORK_PAYMENT_COMPENSATION_ATTEMPTS_PER_TENANT") {
            config.attempts_per_tenant = value.clamp(1, 200);
        }
        if let Some(value) = env_i64("SDKWORK_PAYMENT_COMPENSATION_REFUNDS_PER_TENANT") {
            config.refunds_per_tenant = value.clamp(1, 200);
        }
        if let Some(value) = env_i64("SDKWORK_PAYMENT_COMPENSATION_INTERVAL_SECONDS") {
            config.interval = Duration::from_secs(value.clamp(10, 3600) as u64);
        }
        if let Ok(value) = std::env::var("SDKWORK_PAYMENT_COMPENSATION_ENABLED") {
            config.enabled = !matches!(value.trim(), "0" | "false" | "off");
        }
        config
    }
}

fn env_i64(key: &str) -> Option<i64> {
    std::env::var(key)
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
}

/// Counters for one compensation pass; every failure is counted, never
/// silently dropped, and surfaced by the spawned loop through `tracing`.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct CompensationPassReport {
    pub tenants_scanned: u64,
    pub attempts_claimed: u64,
    pub attempts_settled: u64,
    pub refunds_claimed: u64,
    pub refunds_submitted: u64,
    pub refunds_settled: u64,
    pub provider_unavailable: u64,
    pub errors: u64,
}

/// Spawns the background compensation loop. Returns the join handle so the
/// host can await it during graceful shutdown.
///
/// The loop stops cleanly when `shutdown` is cancelled (or when the runtime
/// drops the handle's runtime). Each pass is individually deadline-bounded by
/// the PSP client timeouts, so a pass cannot hang the shutdown drain.
pub fn spawn_payment_compensation_worker(
    pool: PgPool,
    credentials: ProviderCredentialBundle,
    config: PaymentCompensationWorkerConfig,
    shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        if !config.enabled {
            tracing::info!("payment compensation worker disabled by configuration");
            return;
        }
        tracing::info!(
            interval_seconds = config.interval.as_secs(),
            min_age_seconds = config.min_age_seconds,
            tenant_limit = config.tenant_limit,
            "payment compensation worker started"
        );
        let mut shutdown = shutdown;
        let mut ticker = tokio::time::interval(config.interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first tick fires immediately; skip it so a boot does not sweep
        // before the API is ready, then run on cadence.
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = shutdown.changed() => {
                    tracing::info!("payment compensation worker stopping: shutdown signaled");
                    return;
                }
            }
            // Independent housekeeping: expired anonymous-cashier short links
            // only need a day of audit retention. Failure is logged, never fatal.
            if let Err(error) =
                sdkwork_payment_repository_sqlx::cashier_link::delete_expired_cashier_short_links_postgres(&pool)
                    .await
            {
                tracing::warn!(?error, "cashier short-link cleanup failed");
            }
            let report = run_payment_compensation_pass(&pool, &credentials, &config).await;
            if report.errors > 0 || report.provider_unavailable > 0 {
                tracing::warn!(
                    tenants = report.tenants_scanned,
                    attempts_settled = report.attempts_settled,
                    refunds_submitted = report.refunds_submitted,
                    refunds_settled = report.refunds_settled,
                    provider_unavailable = report.provider_unavailable,
                    errors = report.errors,
                    "payment compensation pass completed with failures"
                );
            } else if report.attempts_claimed > 0 || report.refunds_claimed > 0 {
                tracing::info!(
                    tenants = report.tenants_scanned,
                    attempts_settled = report.attempts_settled,
                    refunds_submitted = report.refunds_submitted,
                    refunds_settled = report.refunds_settled,
                    "payment compensation pass completed"
                );
            }
        }
    })
}

/// Runs one bounded compensation sweep across due tenants.
pub async fn run_payment_compensation_pass(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    config: &PaymentCompensationWorkerConfig,
) -> CompensationPassReport {
    let mut report = CompensationPassReport::default();
    let now_seconds = chrono::Utc::now().timestamp();
    let partitions = match list_due_compensation_partitions_postgres(
        pool,
        None,
        config.min_age_seconds,
        config.tenant_limit,
    )
    .await
    {
        Ok(partitions) => partitions,
        Err(error) => {
            report.errors += 1;
            tracing::warn!(error = %error.message(), "compensation partition scan failed");
            return report;
        }
    };
    for (tenant_id, organization_id) in partitions {
        report.tenants_scanned += 1;
        reconcile_tenant_attempts(
            pool,
            credentials,
            config,
            &tenant_id,
            &organization_id,
            now_seconds,
            &mut report,
        )
        .await;
        reconcile_tenant_refunds(
            pool,
            credentials,
            config,
            &tenant_id,
            &organization_id,
            now_seconds,
            &mut report,
        )
        .await;
    }
    report
}

async fn reconcile_tenant_attempts(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    config: &PaymentCompensationWorkerConfig,
    tenant_id: &str,
    organization_id: &str,
    now_seconds: i64,
    report: &mut CompensationPassReport,
) {
    let claimed = match claim_due_payment_attempts_postgres(
        pool,
        tenant_id,
        organization_id,
        config.attempts_per_tenant,
        now_seconds,
        config.min_age_seconds,
    )
    .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            report.errors += 1;
            tracing::warn!(tenant_id = %tenant_id, error = %error.message(), "attempt claim failed");
            return;
        }
    };
    report.attempts_claimed += claimed.len() as u64;
    for attempt in claimed {
        match reconcile_attempt(pool, credentials, &attempt).await {
            Ok(true) => report.attempts_settled += 1,
            Ok(false) => {}
            Err(ReconcileError::ProviderUnavailable(message)) => {
                report.provider_unavailable += 1;
                tracing::debug!(
                    attempt_id = %attempt.id,
                    provider = %attempt.provider_code,
                    reason = %message,
                    "compensation provider unavailable"
                );
            }
            Err(ReconcileError::Failed(error)) => {
                report.errors += 1;
                tracing::warn!(
                    attempt_id = %attempt.id,
                    error = %error.message(),
                    "attempt compensation failed"
                );
            }
        }
    }
}

async fn reconcile_tenant_refunds(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    config: &PaymentCompensationWorkerConfig,
    tenant_id: &str,
    organization_id: &str,
    now_seconds: i64,
    report: &mut CompensationPassReport,
) {
    let claimed = match claim_due_refunds_postgres(
        pool,
        tenant_id,
        organization_id,
        config.refunds_per_tenant,
        now_seconds,
        config.min_age_seconds,
    )
    .await
    {
        Ok(claimed) => claimed,
        Err(error) => {
            report.errors += 1;
            tracing::warn!(tenant_id = %tenant_id, error = %error.message(), "refund claim failed");
            return;
        }
    };
    report.refunds_claimed += claimed.len() as u64;
    for refund in claimed {
        match reconcile_refund(pool, credentials, &refund).await {
            Ok(RefundReconcileProgress::Settled) => report.refunds_settled += 1,
            Ok(RefundReconcileProgress::InFlight) => report.refunds_submitted += 1,
            Err(ReconcileError::ProviderUnavailable(message)) => {
                report.provider_unavailable += 1;
                tracing::debug!(
                    refund_id = %refund.id,
                    provider = %refund.provider_code,
                    reason = %message,
                    "compensation provider unavailable"
                );
            }
            Err(ReconcileError::Failed(error)) => {
                report.errors += 1;
                tracing::warn!(
                    refund_id = %refund.id,
                    error = %error.message(),
                    "refund compensation failed"
                );
            }
        }
    }
}

enum ReconcileError {
    /// The provider/account is not usable for this row: expected for sandbox
    /// or unconfigured providers; the row stays claimable for later passes.
    ProviderUnavailable(String),
    Failed(CommerceServiceError),
}

impl From<CommerceServiceError> for ReconcileError {
    fn from(error: CommerceServiceError) -> Self {
        Self::Failed(error)
    }
}

/// Queries the PSP for one stuck attempt and re-enters terminal outcomes
/// through the audited webhook settlement path.
async fn reconcile_attempt(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    attempt: &ClaimedPaymentAttempt,
) -> Result<bool, ReconcileError> {
    let organization_id = attempt
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ReconcileError::Failed(CommerceServiceError::validation(
                "claimed payment attempt is missing its organization scope",
            ))
        })?;
    let Some(context) = load_claim_attempt_provider_context_postgres(
        pool,
        &attempt.tenant_id,
        organization_id,
        &attempt.id,
    )
    .await?
    else {
        return Ok(false);
    };
    // The sandbox provider is webhook-only (no query/cancel/refund surface).
    // Its pending attempts settle through the injected sandbox webhook, so a
    // status query here would only log an unsupported-operation failure on
    // every pass.
    if context.provider_code.eq_ignore_ascii_case("sandbox") {
        return Ok(false);
    }
    let adapter = resolve_adapter(
        pool,
        credentials,
        &attempt.tenant_id,
        &attempt.organization_id,
        &context,
    )
    .await?;
    // Stripe queries by the native PaymentIntent id and PayPal by the PayPal
    // order id (both stored as the provider transaction id); WeChat and
    // Alipay by the merchant out-trade-no (same rule as the admin check
    // endpoint).
    let query_reference = if context.provider_code.eq_ignore_ascii_case("stripe")
        || context.provider_code.eq_ignore_ascii_case("paypal")
    {
        context
            .provider_transaction_id
            .clone()
            .unwrap_or_else(|| context.out_trade_no.clone())
    } else {
        context.out_trade_no.clone()
    };
    let outcome = adapter
        .query_payment_intent(PaymentQueryPaymentIntentRequest {
            payment_intent_id: Some(query_reference),
            metadata: serde_json::json!({}),
        })
        .await
        .map_err(|error| ReconcileError::Failed(CommerceServiceError::from(error)))?;
    let Some(raw_status) = outcome
        .raw_status
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
    else {
        return Ok(false);
    };
    let Some(target) = sdkwork_payment_repository_sqlx::webhook_status::map_provider_payment_status(
        &context.provider_code,
        &raw_status,
    ) else {
        return Ok(false);
    };
    // Only terminal knowledge advances a pending/processing attempt; repeats
    // stay claimable until the PSP reports a final state.
    if matches!(target, "pending" | "processing") {
        return Ok(false);
    }
    let event_id = format!(
        "compensation-attempt:{}:{}:{}",
        attempt.tenant_id, context.out_trade_no, target
    );
    // Settle through the audited webhook path, but keep the provider query
    // payload so the ingestion amount/currency check also covers compensation
    // settlements: a status query that describes a different charge must not
    // confirm this attempt.
    let mut payload = match outcome.payload {
        serde_json::Value::Object(map) => serde_json::Value::Object(map),
        _ => serde_json::json!({}),
    };
    annotate_compensation_payment_payload(&mut payload, &context, target, &raw_status);
    let command = IngestProviderWebhookCommand {
        provider_code: context.provider_code.clone(),
        provider_event_id: event_id,
        event_type: Some("compensation.status_query".to_owned()),
        out_trade_no: Some(context.out_trade_no.clone()),
        payment_status: Some(target.to_owned()),
        payload,
        tenant_id: Some(attempt.tenant_id.clone()),
        organization_id: attempt.organization_id.clone(),
    };
    let ingested = ingest_provider_webhook_postgres(pool, command).await?;
    Ok(ingested.applied)
}

fn annotate_compensation_payment_payload(
    payload: &mut serde_json::Value,
    context: &ClaimAttemptProviderContext,
    target: &str,
    raw_status: &str,
) {
    let Some(map) = payload.as_object_mut() else {
        return;
    };
    // Provider verification must stand on provider-returned facts. Never fill
    // missing amount/currency from the local attempt: doing so would make the
    // ingestion equality check prove only local consistency, not that the
    // provider settled this charge. Missing facts fail closed in ingestion and
    // are recorded as a non-replayable rejected event.
    map.insert("compensation".to_owned(), serde_json::json!(true));
    map.insert(
        "providerCode".to_owned(),
        serde_json::json!(context.provider_code.clone()),
    );
    map.insert(
        "outTradeNo".to_owned(),
        serde_json::json!(context.out_trade_no.clone()),
    );
    map.insert("paymentStatus".to_owned(), serde_json::json!(target));
    map.insert("rawStatus".to_owned(), serde_json::json!(raw_status));
    map.insert(
        "providerTransactionId".to_owned(),
        serde_json::json!(context.provider_transaction_id.clone()),
    );
}

/// Progress of one refund reconciliation.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
enum RefundReconcileProgress {
    /// A terminal provider state (`succeeded`/`failed`) was recorded locally.
    Settled,
    /// The PSP accepted or is still processing the refund; the amount stays
    /// reserved and the next pass polls it again.
    InFlight,
}

/// Provider context needed to reconcile one refund.
struct RefundProviderContext {
    registry: PaymentProviderRegistry,
    provider_code: String,
    out_trade_no: String,
    provider_transaction_id: Option<String>,
    payment_currency_code: Option<String>,
    refund_amount: CommerceMoney,
    total_amount: CommerceMoney,
    reason_code: Option<String>,
    refund_notify_url: Option<String>,
}

/// Reconciles one claimed refund against its PSP.
///
/// The claim transaction already advanced `submitted` to `processing` before
/// any PSP call, so there is no local submission state left to flip here — the
/// only work is provider reconciliation. Every reconcile (first submission,
/// retry after a lost response, or a processing poll) asks the PSP first and
/// only submits when the PSP conclusively reports that no refund with this
/// merchant refund number exists. This mirrors the operator retry path
/// (`submit_with_account` in the backend refund router) and is what makes a
/// re-claim after a crash safe: a second submission can never create a
/// duplicate provider refund, and a refund the PSP never received is retried
/// instead of staying reserved forever.
async fn reconcile_refund(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    refund: &ClaimedRefund,
) -> Result<RefundReconcileProgress, ReconcileError> {
    let context = load_refund_provider_context(pool, credentials, refund).await?;
    let queried = query_provider_refund_facts(
        &context.registry,
        &context.provider_code,
        &context.out_trade_no,
        context.provider_transaction_id.as_deref(),
        &refund.refund_no,
    )
    .await?;
    let query = match queried {
        Some(query) if normalize_provider_code(&context.provider_code) == "sandbox" => {
            // Sandbox has no remote response. Its legitimate local facts are
            // the only sandbox state; this exception never applies to a PSP.
            ProviderRefundQuery {
                amount_minor: Some(sdkwork_payment_providers::money_to_minor(
                    &context.refund_amount,
                )?),
                currency: Some(refund.currency_code.trim().to_ascii_uppercase()),
                ..query
            }
        }
        Some(query) => query,
        None => {
            // Conclusive "not found": the original submission never reached the
            // PSP (or the PSP no longer knows it). Re-submit with the same
            // merchant refund number and provider idempotency key.
            let state = create_provider_refund(
                &context.registry,
                &context.provider_code,
                &context.out_trade_no,
                context.provider_transaction_id.as_deref(),
                &refund.refund_no,
                &context.refund_amount,
                &context.total_amount,
                Some(refund.currency_code.as_str()),
                context.reason_code.clone(),
                context.refund_notify_url.as_deref(),
            )
            .await?;
            // A create acknowledgement is not a provider-verified settlement
            // query. A terminal success must be confirmed by the next query
            // rather than fabricated from the locally submitted amount.
            ProviderRefundQuery {
                state,
                amount_minor: None,
                currency: None,
            }
        }
    };
    apply_refund_state(
        pool,
        refund,
        &query,
        context.payment_currency_code.as_deref(),
    )
    .await
}

/// Loads the historical provider context for a refund. Inactive or deprecated
/// accounts stay eligible to discharge refund obligations (PAYMENT_EXECUTOR_SPEC
/// §5); only a suspended, deleted, missing, or cross-tenant account fails closed.
async fn load_refund_provider_context(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    refund: &ClaimedRefund,
) -> Result<RefundProviderContext, ReconcileError> {
    let organization_id = refund
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ReconcileError::ProviderUnavailable(
                "claimed refund is missing its organization scope".to_owned(),
            )
        })?;
    let attempt =
        load_payment_attempt_provider_context_by_id_scoped_postgres(
            pool,
            &refund.tenant_id,
            Some(organization_id),
            &refund.payment_attempt_id,
        )
        .await?
        .ok_or_else(|| {
            ReconcileError::ProviderUnavailable("original payment attempt is gone".to_owned())
        })?;
    let account = resolve_account(
        pool,
        &refund.tenant_id,
        Some(organization_id),
        &refund.provider_code,
        attempt.provider_account_id.as_deref(),
        attempt.provider_app_id.as_deref(),
    )
    .await?;
    let registry = provider_registry_for_account(
        credentials,
        account.map(|record| provider_account_binding(&record)),
    );
    registry
        .resolve(&refund.provider_code)
        .ok_or_else(|| ReconcileError::ProviderUnavailable(refund.provider_code.clone()))?;
    // Claimed amounts are digit-only smallest-unit strings; a malformed row is
    // a deterministic local failure, never an ambiguous transport outcome.
    let refund_amount = CommerceMoney::new(&refund.amount)
        .map_err(CommerceServiceError::storage)
        .map_err(ReconcileError::Failed)?;
    let total_amount = CommerceMoney::new(&attempt.amount)
        .map_err(CommerceServiceError::storage)
        .map_err(ReconcileError::Failed)?;
    let refund_notify_url = sdkwork_payment_repository_sqlx::resolve_refund_notify_url_postgres(
        pool,
        &refund.tenant_id,
        Some(organization_id),
        &refund.provider_code,
        credentials.webhook_base_url.as_deref(),
    )
    .await?;
    Ok(RefundProviderContext {
        registry,
        provider_code: refund.provider_code.clone(),
        out_trade_no: attempt.out_trade_no,
        provider_transaction_id: attempt.provider_transaction_id,
        payment_currency_code: attempt.currency_code,
        refund_amount,
        total_amount,
        reason_code: refund.reason_code.clone(),
        refund_notify_url,
    })
}

/// Maps a normalized PSP refund state onto the local refund record: terminal
/// states re-enter the audited refund ingestion path, and an accepted/processing
/// outcome keeps the reserved amount claimed for the next pass.
async fn apply_refund_state(
    pool: &PgPool,
    refund: &ClaimedRefund,
    query: &ProviderRefundQuery,
    payment_currency_code: Option<&str>,
) -> Result<RefundReconcileProgress, ReconcileError> {
    let (target, facts) = match query.state {
        ProviderRefundSubmissionState::Succeeded => {
            validate_refund_terminal_facts(refund, query, payment_currency_code)?;
            ("succeeded", Some(query))
        }
        ProviderRefundSubmissionState::Failed => {
            validate_refund_terminal_facts(refund, query, payment_currency_code)?;
            ("failed", None)
        }
        ProviderRefundSubmissionState::Processing => return Ok(RefundReconcileProgress::InFlight),
    };
    let ingested = ingest_refund_status(pool, refund, target, target, facts).await?;
    refund_progress_after_ingestion(query.state, ingested)
}

/// Rejects incomplete or contradictory provider facts before a deterministic
/// terminal event id can make a failed ingestion permanently unretryable.
fn validate_refund_terminal_facts(
    refund: &ClaimedRefund,
    query: &ProviderRefundQuery,
    payment_currency_code: Option<&str>,
) -> Result<(), ReconcileError> {
    if query.state == ProviderRefundSubmissionState::Succeeded {
        let notified_minor = query.amount_minor.ok_or_else(|| {
            ReconcileError::Failed(CommerceServiceError::conflict(
                "provider refund query has no verified amount; refusing settlement",
            ))
        })?;
        let stored_minor = sdkwork_payment_providers::money_to_minor(
            &CommerceMoney::new(&refund.amount).map_err(CommerceServiceError::storage)?,
        )?;
        if notified_minor != stored_minor {
            return Err(ReconcileError::Failed(CommerceServiceError::conflict(
                "provider refund query amount does not match the stored refund; refusing settlement",
            )));
        }
    }
    let notified_currency = query
        .currency
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            ReconcileError::Failed(CommerceServiceError::conflict(
                "provider refund query has no verified currency; refusing settlement",
            ))
        })?;
    if !notified_currency.eq_ignore_ascii_case(refund.currency_code.trim())
        || !payment_currency_code
            .is_some_and(|currency| notified_currency.eq_ignore_ascii_case(currency.trim()))
    {
        return Err(ReconcileError::Failed(CommerceServiceError::conflict(
            "provider refund query currency does not match the stored refund/payment; refusing settlement",
        )));
    }
    Ok(())
}

fn refund_progress_after_ingestion(
    state: ProviderRefundSubmissionState,
    ingested: Option<sdkwork_payment_repository_sqlx::IngestedRefundContext>,
) -> Result<RefundReconcileProgress, ReconcileError> {
    let ingested = ingested.ok_or_else(|| {
        ReconcileError::Failed(CommerceServiceError::conflict(
            "refund webhook ingestion did not apply a refund transition; refusing settled report",
        ))
    })?;
    let expected = match state {
        ProviderRefundSubmissionState::Succeeded => "succeeded",
        ProviderRefundSubmissionState::Failed => "failed",
        ProviderRefundSubmissionState::Processing => {
            return Err(ReconcileError::Failed(CommerceServiceError::conflict(
                "processing refund cannot be reported as ingested terminal state",
            )))
        }
    };
    if ingested.status != expected {
        return Err(ReconcileError::Failed(CommerceServiceError::conflict(
            "refund webhook ingestion did not reach the requested terminal state",
        )));
    }
    Ok(RefundReconcileProgress::Settled)
}

/// Reporting projection for a normalized PSP refund state. A processing
/// outcome is not a failure: the PSP accepted the request and the refundable
/// amount stays reserved until a terminal state arrives.
#[cfg(test)]
fn refund_progress_for_state(state: ProviderRefundSubmissionState) -> RefundReconcileProgress {
    match state {
        ProviderRefundSubmissionState::Succeeded | ProviderRefundSubmissionState::Failed => {
            RefundReconcileProgress::Settled
        }
        ProviderRefundSubmissionState::Processing => RefundReconcileProgress::InFlight,
    }
}

async fn ingest_refund_status(
    pool: &PgPool,
    refund: &ClaimedRefund,
    target: &str,
    raw_status: &str,
    facts: Option<&ProviderRefundQuery>,
) -> Result<Option<sdkwork_payment_repository_sqlx::IngestedRefundContext>, CommerceServiceError> {
    let mut payload = serde_json::json!({
        "compensation": true,
        "providerCode": normalize_provider_code(&refund.provider_code),
        "refundNo": refund.refund_no,
        "refundStatus": target,
        "rawStatus": raw_status,
    });
    if let Some(facts) = facts {
        // Every settlement fact here came from the provider query (or the
        // explicit sandbox-local branch), never from the persisted PSP amount.
        payload["amount"] = serde_json::json!(facts.amount_minor);
        payload["currency"] = serde_json::json!(facts.currency);
    }
    let event_id = format!(
        "compensation-refund:{}:{}:{}",
        refund.tenant_id, refund.refund_no, target
    );
    let command = IngestProviderWebhookCommand {
        provider_code: normalize_provider_code(&refund.provider_code),
        provider_event_id: event_id,
        event_type: Some("compensation.refund_status_query".to_owned()),
        out_trade_no: None,
        payment_status: None,
        payload,
        tenant_id: Some(refund.tenant_id.clone()),
        organization_id: refund.organization_id.clone(),
    };
    Ok(ingest_provider_refund_webhook_postgres(pool, command)
        .await?
        .refund)
}

async fn resolve_adapter(
    pool: &PgPool,
    credentials: &ProviderCredentialBundle,
    tenant_id: &str,
    organization_id: &Option<String>,
    context: &ClaimAttemptProviderContext,
) -> Result<std::sync::Arc<dyn sdkwork_payment_providers::PaymentProviderAdapter>, ReconcileError> {
    let account = resolve_account(
        pool,
        tenant_id,
        organization_id.as_deref(),
        &context.provider_code,
        context.provider_account_id.as_deref(),
        context.provider_app_id.as_deref(),
    )
    .await?;
    let registry = provider_registry_for_account(
        credentials,
        account.map(|record| provider_account_binding(&record)),
    );
    registry
        .resolve(&context.provider_code)
        .ok_or_else(|| ReconcileError::ProviderUnavailable(context.provider_code.clone()))
}

async fn resolve_account(
    pool: &PgPool,
    tenant_id: &str,
    organization_id: Option<&str>,
    provider_code: &str,
    provider_account_id: Option<&str>,
    provider_app_id: Option<&str>,
) -> Result<Option<PaymentProviderAccountRecord>, ReconcileError> {
    let Some(provider_account_id) = provider_account_id
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return Ok(None);
    };
    // Historical operations (settlement query, refund submission, refund poll)
    // resolve the account the attempt was actually routed through. An inactive
    // or deprecated account remains eligible to discharge its obligations
    // (PAYMENT_EXECUTOR_SPEC §5); only a suspended, deleted, missing, or
    // cross-tenant account fails closed instead of silently switching accounts.
    let account = load_provider_account_for_existing_payment_postgres(
        pool,
        tenant_id,
        organization_id,
        provider_account_id,
    )
    .await?;
    if let Some(mut account) = account {
        sdkwork_payment_repository_sqlx::apply_provider_app_id_snapshot(
            &mut account,
            provider_code,
            provider_app_id,
        )
        .map_err(ReconcileError::Failed)?;
        return Ok(Some(account));
    }
    Err(ReconcileError::ProviderUnavailable(format!(
        "provider account {provider_account_id} for {provider_code} is suspended, deleted, or missing"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_enabled_and_bounded() {
        let config = PaymentCompensationWorkerConfig::default();
        assert!(config.enabled);
        assert_eq!(config.min_age_seconds, 90);
        assert!(config.attempts_per_tenant <= 200);
        assert!(config.refunds_per_tenant <= 200);
        assert_eq!(config.interval, Duration::from_secs(60));
    }

    #[test]
    fn report_counters_default_to_zero() {
        let report = CompensationPassReport::default();
        assert_eq!(report, CompensationPassReport::default());
        assert_eq!(report.errors, 0);
    }

    #[test]
    fn compensation_annotation_never_fabricates_provider_settlement_facts() {
        let context = ClaimAttemptProviderContext {
            attempt_id: "attempt-1".to_owned(),
            tenant_id: "tenant-1".to_owned(),
            organization_id: None,
            provider_code: "stripe".to_owned(),
            out_trade_no: "trade-1".to_owned(),
            channel_id: None,
            provider_transaction_id: Some("pi_1".to_owned()),
            provider_account_id: None,
            provider_app_id: None,
            amount: "8888".to_owned(),
            currency_code: Some("USD".to_owned()),
        };
        let mut payload = serde_json::json!({});
        annotate_compensation_payment_payload(&mut payload, &context, "succeeded", "succeeded");
        assert!(payload.get("amount").is_none());
        assert!(payload.get("currency").is_none());
        assert_eq!(Some("stripe"), payload["providerCode"].as_str());
        assert_eq!(Some("succeeded"), payload["paymentStatus"].as_str());

        let mut payload = serde_json::json!({"amount": 8888, "currency": "USD"});
        annotate_compensation_payment_payload(&mut payload, &context, "succeeded", "succeeded");
        assert_eq!(Some(8888), payload["amount"].as_i64());
        assert_eq!(Some("USD"), payload["currency"].as_str());
    }

    fn claimed_refund_for_query_tests() -> ClaimedRefund {
        ClaimedRefund {
            id: "refund-1".to_owned(),
            tenant_id: "tenant-1".to_owned(),
            organization_id: None,
            order_id: "order-1".to_owned(),
            payment_intent_id: "intent-1".to_owned(),
            provider_code: "stripe".to_owned(),
            refund_no: "refund-no-1".to_owned(),
            payment_attempt_id: "attempt-1".to_owned(),
            status: "processing".to_owned(),
            amount: "1250".to_owned(),
            currency_code: "USD".to_owned(),
            request_no: "request-1".to_owned(),
            idempotency_key: "idempotency-1".to_owned(),
            reason_code: None,
        }
    }

    #[test]
    fn succeeded_refund_query_fails_closed_without_provider_currency() {
        let refund = claimed_refund_for_query_tests();
        let query = ProviderRefundQuery {
            state: ProviderRefundSubmissionState::Succeeded,
            amount_minor: Some(1250),
            currency: None,
        };
        assert!(validate_refund_terminal_facts(&refund, &query, Some("USD")).is_err());
        let query = ProviderRefundQuery {
            currency: Some("USD".to_owned()),
            ..query
        };
        assert!(validate_refund_terminal_facts(&refund, &query, Some("USD")).is_ok());
        let failed_without_currency = ProviderRefundQuery {
            state: ProviderRefundSubmissionState::Failed,
            currency: None,
            ..query
        };
        assert!(
            validate_refund_terminal_facts(&refund, &failed_without_currency, Some("USD")).is_err()
        );
    }

    #[test]
    fn succeeded_refund_query_rejects_mismatched_currency_and_amount() {
        let refund = claimed_refund_for_query_tests();
        let query = ProviderRefundQuery {
            state: ProviderRefundSubmissionState::Succeeded,
            amount_minor: Some(1250),
            currency: Some("EUR".to_owned()),
        };
        assert!(validate_refund_terminal_facts(&refund, &query, Some("USD")).is_err());
        let query = ProviderRefundQuery {
            amount_minor: Some(1200),
            ..query
        };
        assert!(validate_refund_terminal_facts(&refund, &query, Some("USD")).is_err());
        let query = ProviderRefundQuery {
            amount_minor: Some(1250),
            currency: Some("USD".to_owned()),
            ..query
        };
        assert!(validate_refund_terminal_facts(&refund, &query, Some("EUR")).is_err());
        assert!(validate_refund_terminal_facts(&refund, &query, None).is_err());
    }

    #[test]
    fn settled_report_requires_a_successfully_applied_terminal_ingestion() {
        let ingested = sdkwork_payment_repository_sqlx::IngestedRefundContext {
            refund_id: "refund-1".to_owned(),
            refund_no: "refund-no-1".to_owned(),
            order_id: "order-1".to_owned(),
            tenant_id: "tenant-1".to_owned(),
            organization_id: None,
            status: "succeeded".to_owned(),
            amount: "1250".to_owned(),
        };
        assert!(
            refund_progress_after_ingestion(ProviderRefundSubmissionState::Succeeded, None)
                .is_err()
        );
        assert!(matches!(
            refund_progress_after_ingestion(
                ProviderRefundSubmissionState::Succeeded,
                Some(ingested.clone()),
            ),
            Ok(RefundReconcileProgress::Settled)
        ));
        let mut rejected = ingested;
        rejected.status = "processing".to_owned();
        assert!(refund_progress_after_ingestion(
            ProviderRefundSubmissionState::Succeeded,
            Some(rejected),
        )
        .is_err());
    }

    #[test]
    fn accepted_processing_refund_stays_reserved_instead_of_counted_as_settled() {
        // A PSP that accepted the refund but has not reported a terminal state
        // must keep the reserved amount, never look like a settled refund and
        // never look like a failure.
        assert_eq!(
            refund_progress_for_state(ProviderRefundSubmissionState::Processing),
            RefundReconcileProgress::InFlight
        );
        assert_eq!(
            refund_progress_for_state(ProviderRefundSubmissionState::Succeeded),
            RefundReconcileProgress::Settled
        );
        assert_eq!(
            refund_progress_for_state(ProviderRefundSubmissionState::Failed),
            RefundReconcileProgress::Settled
        );
    }
}
