//! Bounded, read-only payment reconciliation executor.
//!
//! A reconciliation run compares every local payment attempt in its period
//! against the provider's own view of the trade. This module owns the pure
//! orchestration: it walks the attempt set in bounded pages through
//! [`ReconciliationAttemptSourcePort`], asks the provider through
//! [`ReconciliationProviderPort`], and accumulates the run counters plus one
//! mismatch draft per observed divergence. It never mutates an attempt, an
//! amount, or captured money — the ports are read-only queries and the caller
//! persists the returned facts.
//!
//! Hard bounds:
//!
//! - [`RECONCILIATION_ATTEMPT_BATCH_SIZE`] attempts per source page;
//! - [`RECONCILIATION_MAX_ATTEMPTS_PER_RUN`] attempts per run. A run whose
//!   attempt set exceeds that bound ends `failed` with a boundary reason
//!   instead of silently reconciling a truncated set.
//! - A provider query failure ends the run `failed` with a bounded
//!   [`RECONCILIATION_FAILURE_REASON_MAX_CHARS`] reason. It never reports a
//!   partially compared set as `succeeded`.
//!
//! `succeeded` means "the executor compared every attempt and every provider
//! call answered"; it does not mean "no mismatch was found". Mismatches are
//! findings recorded on a successful execution, and their counters are part of
//! the run result.

use std::future::Future;
use std::pin::Pin;

/// Attempts requested from the source per page.
pub const RECONCILIATION_ATTEMPT_BATCH_SIZE: usize = 100;

/// Hard ceiling on the attempts one run may compare.
pub const RECONCILIATION_MAX_ATTEMPTS_PER_RUN: usize = 500;

/// Upper bound on a persisted failure reason, so a provider message can never
/// grow without limit inside a single run row.
pub const RECONCILIATION_FAILURE_REASON_MAX_CHARS: usize = 240;

/// Tunables for one executor invocation; production callers use
/// [`ReconciliationLimits::default`], tests use their own bounds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconciliationLimits {
    pub batch_size: usize,
    pub max_attempts_per_run: usize,
}

impl Default for ReconciliationLimits {
    fn default() -> Self {
        Self {
            batch_size: RECONCILIATION_ATTEMPT_BATCH_SIZE,
            max_attempts_per_run: RECONCILIATION_MAX_ATTEMPTS_PER_RUN,
        }
    }
}

/// Boxed future used by the reconciliation ports so neither trait needs an
/// async-trait dependency.
pub type ReconciliationFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ReconciliationError>> + Send + 'a>>;

/// Typed error raised by a reconciliation port implementation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationError {
    message: String,
}

impl ReconciliationError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ReconciliationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ReconciliationError {}

/// Local attempt facts the executor compares against the provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationAttempt {
    pub attempt_id: String,
    pub payment_intent_id: String,
    pub provider_code: String,
    pub provider_transaction_id: Option<String>,
    pub out_trade_no: String,
    pub status: String,
    /// Smallest-unit amount, exactly as stored by the payment attempt.
    pub amount_minor: i64,
    pub currency_code: String,
    /// Credential account used by this attempt, when recorded.
    pub provider_account_id: Option<String>,
    /// AppID snapshot used for this attempt. Reconciliation must not use the
    /// merchant's current/default AppID when the attempt recorded one.
    pub provider_app_id: Option<String>,
}

impl ReconciliationAttempt {
    /// The reference the provider's query API addresses this trade by.
    ///
    /// Provider APIs are not uniform: Stripe and PayPal need the native
    /// transaction id while WeChat Pay and Alipay address the merchant trade
    /// number. An attempt can therefore be queryable before a transaction id is
    /// recorded, which is why the merchant number is an equally valid
    /// reference. Only an attempt with neither reference is unmatched.
    #[must_use]
    pub fn provider_reference(&self) -> Option<&str> {
        self.provider_transaction_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                let out_trade_no = self.out_trade_no.trim();
                (!out_trade_no.is_empty()).then_some(out_trade_no)
            })
    }
}

/// One bounded page of the run's attempt set.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReconciliationAttemptPage {
    pub attempts: Vec<ReconciliationAttempt>,
    /// Opaque cursor for the next page; `None` means the attempt set is
    /// exhausted. The port owns the cursor format, the executor only echoes it.
    pub next_cursor: Option<String>,
}

/// Bounded provider state vocabulary, matching the mismatch table CHECK.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderPaymentStatus {
    Pending,
    Succeeded,
    Failed,
    Canceled,
}

impl ProviderPaymentStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            "canceled" | "cancelled" => Some(Self::Canceled),
            _ => None,
        }
    }
}

/// Provider-verified trade facts.
///
/// `amount_minor` and `currency_code` stay optional because not every channel
/// echoes both on a status query (an Alipay trade query returns the amount but
/// no currency). A field the provider did not report is not compared; the
/// executor never fills a provider fact from the local attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderPaymentFacts {
    pub status: ProviderPaymentStatus,
    pub amount_minor: Option<i64>,
    pub currency_code: Option<String>,
}

impl ProviderPaymentFacts {
    #[must_use]
    pub fn new(status: ProviderPaymentStatus) -> Self {
        Self {
            status,
            amount_minor: None,
            currency_code: None,
        }
    }
}

/// Read-only provider lookup used by the executor.
///
/// `Ok(None)` means the provider conclusively reports that no trade exists for
/// the attempt; `Err` means the provider could not answer, which fails the run.
pub trait ReconciliationProviderPort {
    fn query_payment<'a>(
        &'a self,
        attempt: &'a ReconciliationAttempt,
    ) -> ReconciliationFuture<'a, Option<ProviderPaymentFacts>>;
}

/// Read-only attempt page source (the persistence layer's keyset scan).
pub trait ReconciliationAttemptSourcePort {
    fn load_attempt_page<'a>(
        &'a self,
        cursor: Option<&'a str>,
        limit: usize,
    ) -> ReconciliationFuture<'a, ReconciliationAttemptPage>;
}

/// One kind of provider divergence, matching the
/// `commerce_payment_reconciliation_mismatch.mismatch_kind` CHECK.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconciliationMismatchKind {
    Amount,
    Currency,
    Status,
    /// Reserved for a future provider-statement comparison: the provider
    /// reports a trade the local tenant has no attempt for. The per-attempt
    /// executor never produces this kind.
    MissingLocal,
    MissingProvider,
}

impl ReconciliationMismatchKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Amount => "amount",
            Self::Currency => "currency",
            Self::Status => "status",
            Self::MissingLocal => "missing_local",
            Self::MissingProvider => "missing_provider",
        }
    }
}

/// One durable divergence fact, ready for the mismatch store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciliationMismatch {
    pub payment_intent_id: String,
    pub payment_attempt_id: String,
    pub provider_code: String,
    pub provider_transaction_id: Option<String>,
    pub out_trade_no: Option<String>,
    pub mismatch_kind: ReconciliationMismatchKind,
    pub local_status: String,
    pub provider_status: Option<String>,
    pub local_amount_minor: i64,
    pub provider_amount_minor: Option<i64>,
    pub currency_code: String,
}

/// Terminal outcome of one executor invocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReconciliationRunStatus {
    Succeeded,
    Failed,
}

impl ReconciliationRunStatus {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }
}

/// Accumulated run result: counters, mismatch drafts, and why the execution
/// failed (if it did).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReconciliationExecution {
    pub attempts_scanned: u64,
    pub attempts_compared: u64,
    /// Attempts whose provider facts matched exactly.
    pub matched_count: u64,
    /// Attempts with at least one divergence (one attempt can own several
    /// mismatch rows, e.g. status and amount).
    pub mismatched_count: u64,
    /// Attempts with no provider reference, so there was nothing to compare.
    pub unmatched_count: u64,
    /// Sum of absolute amount differences, in smallest units.
    pub total_difference_amount_minor: i64,
    pub mismatches: Vec<ReconciliationMismatch>,
    /// Bounded provider/scan failure message. `Some` always means `failed`.
    pub failure_reason: Option<String>,
    /// The attempt set exceeded [`ReconciliationLimits::max_attempts_per_run`].
    pub bound_exceeded: bool,
}

impl ReconciliationExecution {
    #[must_use]
    pub fn status(&self) -> ReconciliationRunStatus {
        if self.failure_reason.is_some() || self.bound_exceeded {
            ReconciliationRunStatus::Failed
        } else {
            ReconciliationRunStatus::Succeeded
        }
    }

    /// The reason persisted with a failed run, including the bound case.
    #[must_use]
    pub fn failure_reason(&self) -> Option<String> {
        if let Some(reason) = &self.failure_reason {
            return Some(reason.clone());
        }
        self.bound_exceeded.then(|| {
            bounded_failure_reason(format!(
                "attempt set exceeds the {RECONCILIATION_MAX_ATTEMPTS_PER_RUN}-attempt reconciliation bound; narrow the period"
            ))
        })
    }

    fn record_provider_facts(
        &mut self,
        attempt: &ReconciliationAttempt,
        facts: Option<&ProviderPaymentFacts>,
    ) {
        self.attempts_compared += 1;
        let Some(facts) = facts else {
            self.mismatched_count += 1;
            self.mismatches.push(build_mismatch(
                attempt,
                ReconciliationMismatchKind::MissingProvider,
                Some("missing"),
                None,
            ));
            return;
        };

        let mut diverged = false;
        if local_status_bucket(&attempt.status) != Some(facts.status.as_str()) {
            diverged = true;
            self.mismatches.push(build_mismatch(
                attempt,
                ReconciliationMismatchKind::Status,
                Some(facts.status.as_str()),
                facts.amount_minor,
            ));
        }
        if let Some(provider_amount) = facts.amount_minor {
            if provider_amount != attempt.amount_minor {
                diverged = true;
                self.total_difference_amount_minor = self
                    .total_difference_amount_minor
                    .saturating_add(amount_difference(attempt.amount_minor, provider_amount));
                self.mismatches.push(build_mismatch(
                    attempt,
                    ReconciliationMismatchKind::Amount,
                    Some(facts.status.as_str()),
                    Some(provider_amount),
                ));
            }
        }
        if let Some(provider_currency) = reported_currency(facts.currency_code.as_deref()) {
            if provider_currency != normalize_currency(&attempt.currency_code) {
                diverged = true;
                self.mismatches.push(build_mismatch(
                    attempt,
                    ReconciliationMismatchKind::Currency,
                    Some(facts.status.as_str()),
                    facts.amount_minor,
                ));
            }
        }
        if diverged {
            self.mismatched_count += 1;
        } else {
            self.matched_count += 1;
        }
    }
}

/// Runs one reconciliation execution over the source's attempt set.
///
/// The source is paged until exhaustion or until the per-run bound is reached;
/// one extra one-row probe distinguishes "exactly at the bound" from "more
/// attempts remain", so an over-bound run fails instead of silently truncating
/// its findings.
pub async fn execute_reconciliation<S, P>(
    source: &S,
    provider: &P,
    limits: ReconciliationLimits,
) -> ReconciliationExecution
where
    S: ReconciliationAttemptSourcePort + ?Sized,
    P: ReconciliationProviderPort + ?Sized,
{
    let mut execution = ReconciliationExecution::default();
    let mut cursor: Option<String> = None;
    loop {
        let scanned = usize::try_from(execution.attempts_scanned).unwrap_or(usize::MAX);
        let remaining = limits.max_attempts_per_run.saturating_sub(scanned);
        let page_limit = limits.batch_size.min(remaining.max(1));
        let page = match source
            .load_attempt_page(cursor.as_deref(), page_limit)
            .await
        {
            Ok(page) => page,
            Err(error) => {
                execution.failure_reason = Some(bounded_failure_reason(format!(
                    "attempt scan failed: {}",
                    error.message()
                )));
                break;
            }
        };
        if page.attempts.is_empty() {
            break;
        }
        let take = remaining.min(page.attempts.len());
        for attempt in page.attempts.iter().take(take) {
            execution.attempts_scanned += 1;
            // An attempt with no provider reference has nothing to compare.
            // It is reported as unmatched rather than guessed at.
            if attempt.provider_reference().is_none() {
                execution.unmatched_count += 1;
                continue;
            }
            match provider.query_payment(attempt).await {
                Ok(facts) => execution.record_provider_facts(attempt, facts.as_ref()),
                Err(error) => {
                    execution.failure_reason = Some(bounded_failure_reason(format!(
                        "payment provider query failed: {}",
                        error.message()
                    )));
                    break;
                }
            }
        }
        if execution.failure_reason.is_some() {
            break;
        }
        if take < page.attempts.len() || take == 0 {
            // Either the source ignored the limit or the bound left no budget
            // while the page still held attempts: the run is over-bound.
            execution.bound_exceeded = true;
            break;
        }
        if page.next_cursor.is_some() && page.next_cursor == cursor {
            // A page source that re-emits its own cursor would scan the same
            // page forever; fail bounded instead of looping.
            execution.failure_reason = Some(bounded_failure_reason(
                "attempt scan did not advance its cursor",
            ));
            break;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    execution
}

/// Truncates a failure reason to the persisted bound without splitting a
/// multi-byte character.
#[must_use]
pub fn bounded_failure_reason(message: impl Into<String>) -> String {
    let message = message.into();
    let trimmed = message.trim();
    if trimmed.chars().count() <= RECONCILIATION_FAILURE_REASON_MAX_CHARS {
        return trimmed.to_owned();
    }
    let mut bounded: String = trimmed
        .chars()
        .take(RECONCILIATION_FAILURE_REASON_MAX_CHARS)
        .collect();
    bounded.push('…');
    bounded
}

/// Maps a local attempt status onto the provider state vocabulary.
///
/// `created`, `pending`, and `processing` all mean "the provider has not
/// reported a terminal result yet"; an unknown local status maps to `None`,
/// which always counts as a status divergence (fail closed rather than match a
/// state the executor does not understand).
fn local_status_bucket(status: &str) -> Option<&'static str> {
    match status.trim().to_ascii_lowercase().as_str() {
        "created" | "pending" | "processing" => Some("pending"),
        "succeeded" => Some("succeeded"),
        "failed" => Some("failed"),
        "canceled" | "closed" => Some("canceled"),
        _ => None,
    }
}

fn amount_difference(local: i64, provider: i64) -> i64 {
    provider
        .checked_sub(local)
        .and_then(i64::checked_abs)
        .unwrap_or(i64::MAX)
}

fn normalize_currency(currency: &str) -> String {
    currency.trim().to_ascii_uppercase()
}

fn reported_currency(currency: Option<&str>) -> Option<String> {
    let normalized = normalize_currency(currency?);
    (normalized.len() == 3 && normalized.bytes().all(|byte| byte.is_ascii_alphabetic()))
        .then_some(normalized)
}

fn build_mismatch(
    attempt: &ReconciliationAttempt,
    kind: ReconciliationMismatchKind,
    provider_status: Option<&str>,
    provider_amount_minor: Option<i64>,
) -> ReconciliationMismatch {
    ReconciliationMismatch {
        payment_intent_id: attempt.payment_intent_id.clone(),
        payment_attempt_id: attempt.attempt_id.clone(),
        provider_code: attempt.provider_code.clone(),
        provider_transaction_id: attempt.provider_transaction_id.clone(),
        out_trade_no: {
            let out_trade_no = attempt.out_trade_no.trim();
            (!out_trade_no.is_empty()).then(|| out_trade_no.to_owned())
        },
        mismatch_kind: kind,
        local_status: attempt.status.clone(),
        provider_status: provider_status.map(str::to_owned),
        local_amount_minor: attempt.amount_minor,
        provider_amount_minor,
        currency_code: normalize_currency(&attempt.currency_code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Deterministic attempt source: generates `total` attempts whose ids encode
    /// their position, so pagination is verifiable without fixture rows.
    struct CountingSource {
        total: usize,
        requested_limits: Mutex<Vec<usize>>,
    }

    impl CountingSource {
        fn new(total: usize) -> Self {
            Self {
                total,
                requested_limits: Mutex::new(Vec::new()),
            }
        }

        fn requested_limits(&self) -> Vec<usize> {
            self.requested_limits
                .lock()
                .map(|limits| limits.clone())
                .unwrap_or_default()
        }
    }

    impl ReconciliationAttemptSourcePort for CountingSource {
        fn load_attempt_page<'a>(
            &'a self,
            cursor: Option<&'a str>,
            limit: usize,
        ) -> ReconciliationFuture<'a, ReconciliationAttemptPage> {
            if let Ok(mut limits) = self.requested_limits.lock() {
                limits.push(limit);
            }
            let start = cursor
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0)
                .min(self.total);
            let end = start.saturating_add(limit).min(self.total);
            let attempts: Vec<ReconciliationAttempt> = (start..end)
                .map(|index| ReconciliationAttempt {
                    attempt_id: format!("attempt-{index:04}"),
                    payment_intent_id: format!("intent-{index:04}"),
                    provider_code: "stripe".to_owned(),
                    provider_transaction_id: Some(format!("pi_{index:04}")),
                    out_trade_no: format!("trade-{index:04}"),
                    status: "succeeded".to_owned(),
                    amount_minor: 1_000,
                    currency_code: "USD".to_owned(),
                    provider_account_id: None,
                    provider_app_id: None,
                })
                .collect();
            // Mirror the SQL keyset scan: a full page means "another page may
            // exist", so exactly-at-the-bound runs issue one extra probe.
            let next_cursor = (attempts.len() == limit).then(|| end.to_string());
            Box::pin(async move {
                Ok(ReconciliationAttemptPage {
                    attempts,
                    next_cursor,
                })
            })
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum FakeMode {
        Match,
        AmountDiffers,
        FailOnSecond,
    }

    struct FakeProvider {
        mode: FakeMode,
        queries: AtomicUsize,
    }

    impl FakeProvider {
        fn new(mode: FakeMode) -> Self {
            Self {
                mode,
                queries: AtomicUsize::new(0),
            }
        }

        fn queries(&self) -> usize {
            self.queries.load(Ordering::SeqCst)
        }
    }

    impl ReconciliationProviderPort for FakeProvider {
        fn query_payment<'a>(
            &'a self,
            attempt: &'a ReconciliationAttempt,
        ) -> ReconciliationFuture<'a, Option<ProviderPaymentFacts>> {
            let query_index = self.queries.fetch_add(1, Ordering::SeqCst);
            let mode = self.mode;
            Box::pin(async move {
                match mode {
                    FakeMode::FailOnSecond if query_index == 1 => {
                        Err(ReconciliationError::new("HTTP 503: provider unavailable"))
                    }
                    FakeMode::FailOnSecond | FakeMode::Match => Ok(Some(ProviderPaymentFacts {
                        status: provider_status_for_local(&attempt.status),
                        amount_minor: Some(attempt.amount_minor),
                        currency_code: Some(attempt.currency_code.clone()),
                    })),
                    FakeMode::AmountDiffers => Ok(Some(ProviderPaymentFacts {
                        status: provider_status_for_local(&attempt.status),
                        amount_minor: Some(attempt.amount_minor + 500),
                        currency_code: Some(attempt.currency_code.clone()),
                    })),
                }
            })
        }
    }

    /// Provider state that matches a local status: the fake proves the
    /// executor's comparison, not a channel mapping.
    fn provider_status_for_local(status: &str) -> ProviderPaymentStatus {
        ProviderPaymentStatus::parse(local_status_bucket(status).unwrap_or("pending"))
            .unwrap_or(ProviderPaymentStatus::Pending)
    }

    fn attempt(status: &str, amount_minor: i64, currency: &str) -> ReconciliationAttempt {
        ReconciliationAttempt {
            attempt_id: "attempt-1".to_owned(),
            payment_intent_id: "intent-1".to_owned(),
            provider_code: "stripe".to_owned(),
            provider_transaction_id: Some("pi_1".to_owned()),
            out_trade_no: "trade-1".to_owned(),
            status: status.to_owned(),
            amount_minor,
            currency_code: currency.to_owned(),
            provider_account_id: None,
            provider_app_id: None,
        }
    }

    #[tokio::test]
    async fn matched_attempts_succeed_with_counters_and_no_mismatch() {
        let source = CountingSource::new(3);
        let provider = FakeProvider::new(FakeMode::Match);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(execution.attempts_scanned, 3);
        assert_eq!(execution.attempts_compared, 3);
        assert_eq!(execution.matched_count, 3);
        assert_eq!(execution.mismatched_count, 0);
        assert_eq!(execution.unmatched_count, 0);
        assert_eq!(execution.total_difference_amount_minor, 0);
        assert!(execution.mismatches.is_empty());
        assert_eq!(execution.failure_reason(), None);
        assert_eq!(provider.queries(), 3);
    }

    #[tokio::test]
    async fn amount_divergence_is_recorded_and_counted() {
        let source = CountingSource::new(2);
        let provider = FakeProvider::new(FakeMode::AmountDiffers);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(execution.matched_count, 0);
        assert_eq!(execution.mismatched_count, 2);
        assert_eq!(execution.mismatches.len(), 2);
        assert!(execution
            .mismatches
            .iter()
            .all(|mismatch| mismatch.mismatch_kind == ReconciliationMismatchKind::Amount));
        assert_eq!(execution.mismatches[0].provider_amount_minor, Some(1_500));
        assert_eq!(execution.mismatches[0].local_amount_minor, 1_000);
        assert_eq!(execution.total_difference_amount_minor, 1_000);
    }

    #[tokio::test]
    async fn provider_error_fails_the_run_without_partial_success() {
        let source = CountingSource::new(3);
        let provider = FakeProvider::new(FakeMode::FailOnSecond);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Failed);
        let reason = execution.failure_reason().unwrap_or_default();
        assert!(
            reason.contains("payment provider query failed"),
            "unexpected reason: {reason}"
        );
        assert!(reason.contains("HTTP 503"), "unexpected reason: {reason}");
        // The first attempt was compared before the failure; the run still
        // fails, so its counters can never be read as a completed success.
        assert_eq!(execution.attempts_compared, 1);
        assert_eq!(execution.matched_count, 1);
        assert_eq!(execution.mismatched_count, 0);
        assert_eq!(provider.queries(), 2);
    }

    #[tokio::test]
    async fn provider_missing_trade_is_a_missing_provider_mismatch() {
        let source = CountingSource::new(1);
        struct MissingProvider;
        impl ReconciliationProviderPort for MissingProvider {
            fn query_payment<'a>(
                &'a self,
                _attempt: &'a ReconciliationAttempt,
            ) -> ReconciliationFuture<'a, Option<ProviderPaymentFacts>> {
                Box::pin(async move { Ok(None) })
            }
        }
        let execution =
            execute_reconciliation(&source, &MissingProvider, ReconciliationLimits::default())
                .await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(execution.mismatched_count, 1);
        assert_eq!(execution.mismatches.len(), 1);
        assert_eq!(
            execution.mismatches[0].mismatch_kind,
            ReconciliationMismatchKind::MissingProvider
        );
        assert_eq!(
            execution.mismatches[0].provider_status.as_deref(),
            Some("missing")
        );
    }

    #[tokio::test]
    async fn attempt_without_provider_reference_is_unmatched_and_not_queried() {
        struct OneUnreferencedSource;
        impl ReconciliationAttemptSourcePort for OneUnreferencedSource {
            fn load_attempt_page<'a>(
                &'a self,
                cursor: Option<&'a str>,
                _limit: usize,
            ) -> ReconciliationFuture<'a, ReconciliationAttemptPage> {
                let page = if cursor.is_some() {
                    ReconciliationAttemptPage::default()
                } else {
                    ReconciliationAttemptPage {
                        attempts: vec![ReconciliationAttempt {
                            provider_transaction_id: None,
                            out_trade_no: String::new(),
                            ..attempt("pending", 1_000, "USD")
                        }],
                        next_cursor: None,
                    }
                };
                Box::pin(async move { Ok(page) })
            }
        }
        let provider = FakeProvider::new(FakeMode::Match);
        let execution = execute_reconciliation(
            &OneUnreferencedSource,
            &provider,
            ReconciliationLimits::default(),
        )
        .await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(execution.attempts_scanned, 1);
        assert_eq!(execution.attempts_compared, 0);
        assert_eq!(execution.unmatched_count, 1);
        assert_eq!(provider.queries(), 0);
        assert!(execution.mismatches.is_empty());
    }

    #[tokio::test]
    async fn pages_are_bounded_and_pagination_reaches_exhaustion() {
        let source = CountingSource::new(250);
        let provider = FakeProvider::new(FakeMode::Match);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(execution.attempts_scanned, 250);
        assert_eq!(provider.queries(), 250);
        let limits = source.requested_limits();
        assert_eq!(limits, vec![100, 100, 100]);
        assert!(limits
            .iter()
            .all(|limit| *limit <= RECONCILIATION_ATTEMPT_BATCH_SIZE));
    }

    #[tokio::test]
    async fn exactly_the_bound_succeeds_after_an_empty_probe() {
        let source = CountingSource::new(RECONCILIATION_MAX_ATTEMPTS_PER_RUN);
        let provider = FakeProvider::new(FakeMode::Match);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Succeeded);
        assert_eq!(
            execution.attempts_scanned,
            RECONCILIATION_MAX_ATTEMPTS_PER_RUN as u64
        );
        assert_eq!(provider.queries(), RECONCILIATION_MAX_ATTEMPTS_PER_RUN);
        let limits = source.requested_limits();
        assert_eq!(limits.len(), 6, "five full pages plus a one-row probe");
        assert!(limits
            .iter()
            .all(|limit| *limit <= RECONCILIATION_ATTEMPT_BATCH_SIZE));
        assert_eq!(limits.last().copied(), Some(1));
    }

    #[tokio::test]
    async fn an_over_bound_attempt_set_fails_instead_of_truncating_silently() {
        let source = CountingSource::new(RECONCILIATION_MAX_ATTEMPTS_PER_RUN + 1);
        let provider = FakeProvider::new(FakeMode::Match);
        let execution =
            execute_reconciliation(&source, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Failed);
        assert_eq!(
            execution.attempts_scanned,
            RECONCILIATION_MAX_ATTEMPTS_PER_RUN as u64
        );
        assert_eq!(provider.queries(), RECONCILIATION_MAX_ATTEMPTS_PER_RUN);
        let reason = execution.failure_reason().unwrap_or_default();
        assert!(
            reason.contains("500-attempt reconciliation bound"),
            "{reason}"
        );
    }

    #[tokio::test]
    async fn a_page_source_that_never_advances_its_cursor_fails_bounded() {
        struct StuckSource;
        impl ReconciliationAttemptSourcePort for StuckSource {
            fn load_attempt_page<'a>(
                &'a self,
                _cursor: Option<&'a str>,
                _limit: usize,
            ) -> ReconciliationFuture<'a, ReconciliationAttemptPage> {
                Box::pin(async move {
                    Ok(ReconciliationAttemptPage {
                        attempts: vec![attempt("succeeded", 1_000, "USD")],
                        next_cursor: Some("stuck-cursor".to_owned()),
                    })
                })
            }
        }
        let provider = FakeProvider::new(FakeMode::Match);
        let execution =
            execute_reconciliation(&StuckSource, &provider, ReconciliationLimits::default()).await;

        assert_eq!(execution.status(), ReconciliationRunStatus::Failed);
        let reason = execution.failure_reason().unwrap_or_default();
        assert!(reason.contains("did not advance"), "{reason}");
        assert_eq!(
            provider.queries(),
            2,
            "the stuck page is scanned twice, no more"
        );
    }

    #[test]
    fn status_buckets_are_explicit_and_unknown_statuses_fail_closed() {
        assert_eq!(local_status_bucket("created"), Some("pending"));
        assert_eq!(local_status_bucket("pending"), Some("pending"));
        assert_eq!(local_status_bucket("processing"), Some("pending"));
        assert_eq!(local_status_bucket("succeeded"), Some("succeeded"));
        assert_eq!(local_status_bucket("failed"), Some("failed"));
        assert_eq!(local_status_bucket("closed"), Some("canceled"));
        assert_eq!(local_status_bucket("mystery"), None);
    }

    #[test]
    fn failure_reasons_are_truncated_at_the_persisted_bound() {
        let long = "x".repeat(RECONCILIATION_FAILURE_REASON_MAX_CHARS + 100);
        let bounded = bounded_failure_reason(long);
        assert_eq!(
            bounded.chars().count(),
            RECONCILIATION_FAILURE_REASON_MAX_CHARS + 1
        );
        assert!(bounded.ends_with('…'));
        assert_eq!(bounded_failure_reason(" short reason "), "short reason");
    }
}
