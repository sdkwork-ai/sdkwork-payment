//! Provider-side payment operations (cancel, refund) invoked from app handlers.

use sdkwork_contract_service::CommerceServiceError;
use serde_json::json;

use crate::adapter::{
    normalize_provider_code, PaymentAdapterOperation, PaymentCancelPaymentIntentRequest,
    PaymentCreateRefundRequest, PaymentQueryRefundRequest,
};
use crate::error::ProviderError;
use crate::money::{major_decimal_to_minor, money_to_minor};
use crate::registry::PaymentProviderRegistry;
use sdkwork_contract_service::CommerceMoney;

pub async fn cancel_provider_payment(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    out_trade_no: &str,
    provider_transaction_id: Option<&str>,
) -> Result<(), CommerceServiceError> {
    let provider_code = normalize_provider_code(provider_code);
    // The local sandbox performs no PSP calls at all (its adapter declares no
    // payment operations), so closing a sandbox trade is already true: local
    // state is the only state. Resolving the adapter here would report a
    // provider outage that does not exist.
    if provider_code == "sandbox" || provider_code.is_empty() {
        return Ok(());
    }
    let adapter = registry.resolve(&provider_code).ok_or_else(|| {
        CommerceServiceError::provider_unavailable(format!(
            "payment provider {provider_code} is not configured"
        ))
    })?;
    let cancel_reference = match provider_code.as_str() {
        "stripe" => provider_transaction_id
            .filter(|value| value.starts_with("pi_"))
            .unwrap_or(out_trade_no),
        // PayPal orders are addressed by their PayPal order id, which the
        // attempt stored as the provider transaction id at creation.
        "paypal" => provider_transaction_id.unwrap_or(out_trade_no),
        // Adyen modifications are addressed by the original payment's
        // `pspReference` (stored as provider_transaction_id), not by the
        // merchant reference (`out_trade_no`).
        "adyen" => provider_transaction_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CommerceServiceError::conflict(
                    "Adyen cancel requires the original provider payment reference",
                )
            })?,
        _ => out_trade_no,
    };
    let idempotency_key = provider_operation_idempotency_key(
        "cancel",
        &provider_code,
        &[out_trade_no, cancel_reference],
    );
    match adapter
        .cancel_payment_intent(PaymentCancelPaymentIntentRequest {
            payment_intent_id: Some(cancel_reference.to_owned()),
            reason: None,
            metadata: json!({ "idempotency_key": idempotency_key }),
        })
        .await
    {
        Ok(_) => Ok(()),
        Err(error) if cancel_error_means_trade_is_absent(&provider_code, &error) => Ok(()),
        Err(_) => Err(CommerceServiceError::provider_unavailable(
            "payment provider refund query did not produce a conclusive result",
        )),
    }
}

fn cancel_error_means_trade_is_absent(provider_code: &str, error: &ProviderError) -> bool {
    let ProviderError::Transport { message, .. } = error else {
        return false;
    };
    let message = message.to_ascii_uppercase();
    match provider_code {
        "wechat_pay" => {
            (message.contains("HTTP 404") && message.contains("ORDER_NOT_EXIST"))
                || (message.contains("HTTP 400") && message.contains("ORDER_CLOSED"))
        }
        "alipay" => message.contains("ACQ.TRADE_NOT_EXIST"),
        "stripe" => {
            (message.contains("HTTP 404")
                && (message.contains("RESOURCE_MISSING")
                    || message.contains("NO SUCH PAYMENT_INTENT")))
                || (message.contains("PAYMENT_INTENT_UNEXPECTED_STATE")
                    && message.contains("STATUS OF CANCELED"))
        }
        "paypal" => {
            message.contains("HTTP 404")
                && (message.contains("INVALID_RESOURCE_ID")
                    || message.contains("RESOURCE_NOT_FOUND"))
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderRefundSubmissionState {
    Processing,
    Succeeded,
    Failed,
}

/// Provider-verified facts from a refund query.
///
/// `amount_minor` is the refund amount in smallest units; `currency` is the
/// provider's normalized ISO currency. Neither field is filled from local
/// payment/refund records: a terminal result without them cannot be used for
/// settlement.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ProviderRefundQuery {
    pub state: ProviderRefundSubmissionState,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
}

/// Submits a refund to the channel.
///
/// `refund_notify_url` is the canonical order refund callback URL and is only
/// forwarded to channels whose refund contract defines one
/// ([`crate::RefundNotifyCapability::DedicatedUrl`]); for every other channel
/// the value is dropped rather than emitted into a payload the provider does
/// not define. Callers resolve it from the tenant notify domain and must pass
/// `None` when the channel does not support it.
#[allow(clippy::too_many_arguments)]
pub async fn create_provider_refund(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    out_trade_no: &str,
    provider_transaction_id: Option<&str>,
    refund_no: &str,
    refund_amount: &CommerceMoney,
    total_amount: &CommerceMoney,
    currency: Option<&str>,
    reason: Option<String>,
    refund_notify_url: Option<&str>,
) -> Result<ProviderRefundSubmissionState, CommerceServiceError> {
    let provider_code = normalize_provider_code(provider_code);
    if provider_code == "sandbox" || provider_code.is_empty() {
        return Ok(ProviderRefundSubmissionState::Succeeded);
    }
    let adapter = registry.resolve(&provider_code).ok_or_else(|| {
        CommerceServiceError::provider_unavailable(format!(
            "payment provider {provider_code} is not configured"
        ))
    })?;
    let amount_minor = money_to_minor(refund_amount)?;
    let total_amount_minor = money_to_minor(total_amount)?;
    let payment_reference =
        provider_refund_reference(&provider_code, out_trade_no, provider_transaction_id)?;
    let idempotency_key =
        provider_operation_idempotency_key("refund", &provider_code, &[out_trade_no, refund_no]);
    let notify_url =
        crate::notify_url::refund_notify_url_for_channel(&provider_code, refund_notify_url);
    let outcome = adapter
        .create_refund(PaymentCreateRefundRequest {
            payment_intent_id: Some(payment_reference.to_owned()),
            refund_no: Some(refund_no.to_owned()),
            amount_minor: Some(amount_minor),
            currency: currency
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_ascii_uppercase),
            reason,
            notify_url,
            metadata: json!({
                "idempotency_key": idempotency_key,
                "total_amount_minor": total_amount_minor,
            }),
        })
        .await?;
    Ok(provider_refund_submission_state(
        &provider_code,
        outcome.raw_status.as_deref(),
    ))
}

/// Normalized provider payment-intent query outcome used by the compensation
/// worker and reconciliation paths.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ProviderPaymentQueryState {
    Pending,
    Succeeded,
    Failed,
    Canceled,
}

/// Normalized outcome of a provider payment-intent query.
///
/// `raw_status` keeps the provider's own vocabulary (PayPal `APPROVED`, WeChat
/// `NOTPAY`, …) because some channels need it for channel-specific decisions —
/// capturing an approved PayPal order is the only way its money ever moves.
///
/// `amount_minor` and `currency` carry the provider's own trade facts when the
/// channel's query response reports them. They are never filled from the local
/// attempt, so a reconciliation comparison cannot prove only local
/// consistency. Channels whose response omits a fact leave it `None` (an
/// Alipay trade query returns the amount but no currency).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderPaymentQuery {
    pub state: ProviderPaymentQueryState,
    pub raw_status: Option<String>,
    pub amount_minor: Option<i64>,
    pub currency: Option<String>,
}

/// Queries the PSP for the current payment-intent state. Returns `None` when
/// the trade does not exist at the provider (order never reached the PSP or
/// was closed before submission).
pub async fn query_provider_payment_intent(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    out_trade_no: &str,
    provider_transaction_id: Option<&str>,
) -> Result<Option<ProviderPaymentQuery>, CommerceServiceError> {
    let provider_code = normalize_provider_code(provider_code);
    if provider_code == "sandbox" || provider_code.is_empty() {
        return Ok(Some(ProviderPaymentQuery {
            state: ProviderPaymentQueryState::Succeeded,
            raw_status: None,
            amount_minor: None,
            currency: None,
        }));
    }
    let adapter = registry.resolve(&provider_code).ok_or_else(|| {
        CommerceServiceError::provider_unavailable(format!(
            "payment provider {provider_code} is not configured"
        ))
    })?;
    // Webhook-driven channels (e.g. Adyen) have no server-side payment status
    // query. That is a declared capability gap, not a provider outage: fail
    // with an explicit unsupported-capability error instead of invoking an
    // unimplemented adapter operation and surfacing provider_unavailable.
    if !adapter
        .capabilities()
        .operations
        .contains(&PaymentAdapterOperation::QueryPaymentIntent)
    {
        return Err(CommerceServiceError::unsupported_capability(format!(
            "payment provider {provider_code} does not support payment intent queries"
        )));
    }
    let query_reference = match provider_code.as_str() {
        // Stripe requires the native `pi_` resource id; the merchant order no
        // is only a fallback for pre-submission diagnostics.
        "stripe" => provider_transaction_id
            .filter(|value| value.starts_with("pi_"))
            .unwrap_or(out_trade_no),
        // PayPal orders are addressed by the PayPal order id stored as the
        // provider transaction id.
        "paypal" => provider_transaction_id.unwrap_or(out_trade_no),
        _ => out_trade_no,
    };
    let result = adapter
        .query_payment_intent(crate::adapter::PaymentQueryPaymentIntentRequest {
            payment_intent_id: Some(query_reference.to_owned()),
            metadata: json!({ "out_trade_no": out_trade_no }),
        })
        .await;
    match result {
        Ok(outcome) => {
            let raw_status = outcome.raw_status.clone();
            Ok(Some(provider_payment_query(
                &provider_code,
                raw_status,
                &outcome.payload,
            )))
        }
        Err(error) if payment_query_error_means_not_found(&provider_code, &error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// True when the provider's raw status means the buyer approved but the merchant
/// has not captured yet (PayPal Orders v2 stops at `APPROVED`).
///
/// The compensation loop uses this to decide whether it must capture; every
/// other channel captures as part of its own flow and returns `false`.
#[must_use]
pub fn provider_payment_awaits_capture(provider_code: &str, raw_status: Option<&str>) -> bool {
    if !provider_code.trim().eq_ignore_ascii_case("paypal") {
        return false;
    }
    matches!(
        raw_status
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("approved")
    )
}

/// Captures a provider order that stopped at buyer approval.
///
/// Only a channel that declares [`PaymentAdapterOperation::CapturePaymentIntent`]
/// can capture; asking another channel is a caller bug, not a provider outage, so
/// it fails as a validation error instead of a retried one. The caller supplies
/// the idempotency key so a retry after a lost response cannot double-charge.
pub async fn capture_provider_payment(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    provider_order_id: &str,
    idempotency_key: Option<&str>,
) -> Result<Option<String>, CommerceServiceError> {
    let provider_code = normalize_provider_code(provider_code);
    let adapter = registry.resolve(&provider_code).ok_or_else(|| {
        CommerceServiceError::provider_unavailable(format!(
            "payment provider {provider_code} is not configured"
        ))
    })?;
    if !adapter
        .capabilities()
        .operations
        .contains(&PaymentAdapterOperation::CapturePaymentIntent)
    {
        return Err(CommerceServiceError::validation(format!(
            "payment provider {provider_code} does not require a separate capture"
        )));
    }
    // A caller without its own retry identity still gets one: the capture is
    // the operation that moves money, so an un-keyed retry must be impossible.
    let idempotency_key = idempotency_key.map(str::to_owned).unwrap_or_else(|| {
        provider_operation_idempotency_key("capture", &provider_code, &[provider_order_id])
    });
    let outcome = adapter
        .capture_payment_intent(crate::adapter::PaymentCapturePaymentIntentRequest {
            payment_intent_id: Some(provider_order_id.to_owned()),
            idempotency_key: Some(idempotency_key),
            metadata: json!({ "source": "payment-compensation" }),
        })
        .await?;
    // The capture result keeps the provider's own status vocabulary (PayPal
    // `COMPLETED`, ...) so the caller maps it exactly as it maps a query
    // response: one status vocabulary, one mapping table.
    Ok(outcome.raw_status)
}

fn provider_payment_query_state(
    provider_code: &str,
    raw_status: Option<&str>,
) -> ProviderPaymentQueryState {
    let status = raw_status
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase();
    match provider_code {
        "stripe" => match status.as_str() {
            "succeeded" => ProviderPaymentQueryState::Succeeded,
            "canceled" | "cancelled" => ProviderPaymentQueryState::Canceled,
            "payment_failed" => ProviderPaymentQueryState::Failed,
            _ => ProviderPaymentQueryState::Pending,
        },
        "wechat_pay" => match status.as_str() {
            // `REFUND` means the capture succeeded and a refund (full or
            // partial) exists: as a payment-intent state it is still Succeeded,
            // matching the webhook mapping where `refund` never downgrades the
            // attempt. Falling through to Pending made reconciliation report a
            // refunded WeChat payment as "provider pending" against a local
            // succeeded attempt.
            "success" | "refund" => ProviderPaymentQueryState::Succeeded,
            "closed" | "revoked" | "payerror" => ProviderPaymentQueryState::Canceled,
            _ => ProviderPaymentQueryState::Pending,
        },
        "alipay" => match status.as_str() {
            "trade_success" | "trade_finished" => ProviderPaymentQueryState::Succeeded,
            "trade_closed" => ProviderPaymentQueryState::Canceled,
            _ => ProviderPaymentQueryState::Pending,
        },
        "paypal" => match status.as_str() {
            "completed" => ProviderPaymentQueryState::Succeeded,
            "voided" => ProviderPaymentQueryState::Canceled,
            "declined" => ProviderPaymentQueryState::Failed,
            _ => ProviderPaymentQueryState::Pending,
        },
        _ => ProviderPaymentQueryState::Pending,
    }
}

/// Extracts provider trade facts from a payment-intent query response.
///
/// Each channel reports its trade differently: Stripe and WeChat Pay use
/// smallest units, Alipay and PayPal use a major-unit decimal string; only
/// Stripe, WeChat Pay, and PayPal echo the currency. A missing fact stays
/// `None` so the reconciliation comparison skips it instead of inventing it.
fn provider_payment_query(
    provider_code: &str,
    raw_status: Option<String>,
    payload: &serde_json::Value,
) -> ProviderPaymentQuery {
    let amount = match provider_code {
        "stripe" => payload.get("amount").and_then(serde_json::Value::as_i64),
        "wechat_pay" => payload
            .pointer("/amount/total")
            .and_then(serde_json::Value::as_i64),
        "alipay" => payload
            .get("total_amount")
            .and_then(serde_json::Value::as_str)
            .and_then(major_decimal_to_minor),
        "paypal" => payload
            .pointer("/purchase_units/0/amount/value")
            .and_then(serde_json::Value::as_str)
            .and_then(major_decimal_to_minor),
        _ => None,
    };
    let currency = match provider_code {
        "stripe" => payload.get("currency").and_then(serde_json::Value::as_str),
        "wechat_pay" => payload
            .pointer("/amount/currency")
            .and_then(serde_json::Value::as_str),
        "paypal" => payload
            .pointer("/purchase_units/0/amount/currency_code")
            .and_then(serde_json::Value::as_str),
        // Alipay's trade query carries no currency field; CNY is the only
        // settled currency, but inferring it would fabricate a provider fact.
        _ => None,
    };
    ProviderPaymentQuery {
        state: provider_payment_query_state(provider_code, raw_status.as_deref()),
        raw_status,
        amount_minor: amount,
        currency: normalized_provider_currency(currency),
    }
}

fn payment_query_error_means_not_found(provider_code: &str, error: &ProviderError) -> bool {
    let message = match error {
        ProviderError::InvalidResponse { message, .. }
        | ProviderError::Transport { message, .. } => message.to_ascii_uppercase(),
        _ => return false,
    };
    match provider_code {
        "stripe" => message.contains("NO SUCH PAYMENT_INTENT"),
        "wechat_pay" => {
            message.contains("HTTP 404")
                && (message.contains("ORDER_NOT_EXIST") || message.contains("RESOURCE_NOT_EXISTS"))
        }
        "alipay" => message.contains("ACQ.TRADE_NOT_EXIST"),
        "paypal" => {
            message.contains("HTTP 404")
                && (message.contains("INVALID_RESOURCE_ID")
                    || message.contains("RESOURCE_NOT_FOUND"))
        }
        _ => false,
    }
}

pub async fn query_provider_refund(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    out_trade_no: &str,
    provider_transaction_id: Option<&str>,
    refund_no: &str,
) -> Result<Option<ProviderRefundSubmissionState>, CommerceServiceError> {
    Ok(query_provider_refund_facts(
        registry,
        provider_code,
        out_trade_no,
        provider_transaction_id,
        refund_no,
    )
    .await?
    .map(|query| query.state))
}

/// Queries a refund and preserves the provider's amount/currency facts.
///
/// The sandbox has no remote response; its state-only result intentionally
/// carries no settlement facts. Sandbox compensation uses its own legitimate
/// local facts instead of treating these absent fields as provider evidence.
pub async fn query_provider_refund_facts(
    registry: &PaymentProviderRegistry,
    provider_code: &str,
    out_trade_no: &str,
    provider_transaction_id: Option<&str>,
    refund_no: &str,
) -> Result<Option<ProviderRefundQuery>, CommerceServiceError> {
    let provider_code = normalize_provider_code(provider_code);
    if provider_code == "sandbox" || provider_code.is_empty() {
        return Ok(Some(ProviderRefundQuery {
            state: ProviderRefundSubmissionState::Succeeded,
            amount_minor: None,
            currency: None,
        }));
    }
    let adapter = registry.resolve(&provider_code).ok_or_else(|| {
        CommerceServiceError::provider_unavailable(format!(
            "payment provider {provider_code} is not configured"
        ))
    })?;
    // Same capability gate as payment queries: webhook-driven channels do not
    // expose a refund status query API, which is a declared capability gap and
    // must not be reported as a provider outage.
    if !adapter
        .capabilities()
        .operations
        .contains(&PaymentAdapterOperation::QueryRefund)
    {
        return Err(CommerceServiceError::unsupported_capability(format!(
            "payment provider {provider_code} does not support refund queries"
        )));
    }
    let refund_id = provider_transaction_id
        .filter(|value| provider_code == "stripe" && value.starts_with("re_"))
        .map(str::to_owned);
    let result = adapter
        .query_refund(PaymentQueryRefundRequest {
            refund_id,
            refund_no: Some(refund_no.to_owned()),
            metadata: json!({
                "out_trade_no": out_trade_no,
                "payment_intent_id": provider_transaction_id,
            }),
        })
        .await;
    match result {
        Ok(outcome) => Ok(Some(provider_refund_query(
            &provider_code,
            outcome.raw_status.as_deref(),
            &outcome.payload,
        ))),
        Err(error) if refund_query_error_means_not_found(&provider_code, &error) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn provider_refund_query(
    provider_code: &str,
    raw_status: Option<&str>,
    payload: &serde_json::Value,
) -> ProviderRefundQuery {
    let amount = match provider_code {
        "stripe" => payload.get("amount").and_then(serde_json::Value::as_i64),
        "wechat_pay" => payload
            .pointer("/amount/refund")
            .and_then(serde_json::Value::as_i64),
        "alipay" => payload
            .get("refund_amount")
            .and_then(serde_json::Value::as_str)
            .and_then(major_decimal_to_minor),
        "paypal" => payload
            .pointer("/amount/value")
            .and_then(serde_json::Value::as_str)
            .and_then(major_decimal_to_minor),
        _ => None,
    };
    let currency = match provider_code {
        "stripe" | "alipay" => payload
            .get("currency")
            .or_else(|| payload.get("currency_code"))
            .and_then(serde_json::Value::as_str),
        "wechat_pay" => payload
            .pointer("/amount/currency")
            .and_then(serde_json::Value::as_str),
        "paypal" => payload
            .pointer("/amount/currency_code")
            .and_then(serde_json::Value::as_str),
        _ => None,
    };
    let currency = normalized_provider_currency(currency);
    ProviderRefundQuery {
        state: provider_refund_submission_state(provider_code, raw_status),
        amount_minor: amount,
        currency,
    }
}

fn normalized_provider_currency(value: Option<&str>) -> Option<String> {
    value
        .map(|value| value.trim().to_ascii_uppercase())
        .filter(|value| value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_alphabetic()))
}

fn provider_refund_submission_state(
    provider_code: &str,
    raw_status: Option<&str>,
) -> ProviderRefundSubmissionState {
    let status = raw_status
        .map(str::trim)
        .unwrap_or_default()
        .to_ascii_lowercase();
    match provider_code {
        "stripe" => match status.as_str() {
            "succeeded" => ProviderRefundSubmissionState::Succeeded,
            "failed" | "canceled" | "cancelled" => ProviderRefundSubmissionState::Failed,
            _ => ProviderRefundSubmissionState::Processing,
        },
        // PayPal refund objects report COMPLETED / PENDING / …, and the
        // capture-state fallback reports REFUNDED / PROCESSING.
        "paypal" => match status.as_str() {
            "completed" | "refunded" => ProviderRefundSubmissionState::Succeeded,
            // PayPal refund objects end as DENIED / EXPIRED (terminal failures)
            // in addition to FAILED / CANCELLED; without these the refund would
            // stay Processing and remain reserved forever.
            "failed" | "declined" | "canceled" | "cancelled" | "voided" | "denied" | "expired" => {
                ProviderRefundSubmissionState::Failed
            }
            _ => ProviderRefundSubmissionState::Processing,
        },
        "wechat_pay" => match status.as_str() {
            "success" => ProviderRefundSubmissionState::Succeeded,
            // `closed` is terminal. `abnormal` (退款异常) means the money did not land
            // and WeChat needs manual handling: marking it failed invites a retry
            // that WeChat rejects on the same out_refund_no, and hides the limbo state
            // from operators. Keep it non-terminal so the refund stays watched.
            "closed" => ProviderRefundSubmissionState::Failed,
            "abnormal" => ProviderRefundSubmissionState::Processing,
            _ => ProviderRefundSubmissionState::Processing,
        },
        "alipay" => match status.as_str() {
            "success" | "refund_success" | "trade_success" | "trade_finished" => {
                ProviderRefundSubmissionState::Succeeded
            }
            // `refund_failed` / `refund_fail` are the refund_status spellings
            // (the webhook mapping already accepted `refund_failed`); keep the
            // query/submission path in parity so a failed refund does not stay
            // Processing and reserved forever.
            "failed" | "failure" | "refund_failed" | "refund_fail" | "trade_closed" => {
                ProviderRefundSubmissionState::Failed
            }
            _ => ProviderRefundSubmissionState::Processing,
        },
        // Adyen refund create responses report `status: received`; the final
        // outcome arrives through REFUND webhooks (refund_succeeded/refund_failed).
        "adyen" => match status.as_str() {
            "refund_succeeded" | "refunded" | "succeeded" => ProviderRefundSubmissionState::Succeeded,
            "refund_failed" | "failed" | "cancelled" | "canceled" | "refused" => {
                ProviderRefundSubmissionState::Failed
            }
            _ => ProviderRefundSubmissionState::Processing,
        },
        _ => ProviderRefundSubmissionState::Processing,
    }
}

fn refund_query_error_means_not_found(provider_code: &str, error: &ProviderError) -> bool {
    let message = match error {
        ProviderError::InvalidResponse { message, .. }
        | ProviderError::Transport { message, .. } => message.to_ascii_uppercase(),
        _ => return false,
    };
    match provider_code {
        "stripe" => message.contains("STRIPE REFUND WAS NOT FOUND"),
        "wechat_pay" => {
            message.contains("HTTP 404")
                && (message.contains("RESOURCE_NOT_EXISTS")
                    || message.contains("REFUND_NOT_EXIST")
                    || message.contains("REFUND_NOT_FOUND"))
        }
        "alipay" => {
            message.contains("ACQ.TRADE_NOT_EXIST")
                || message.contains("ACQ.REFUND_NOT_EXIST")
                || message.contains("ACQ.REFUND_RECORD_NOT_EXIST")
        }
        "paypal" => {
            message.contains("HTTP 404")
                && (message.contains("INVALID_RESOURCE_ID")
                    || message.contains("RESOURCE_NOT_FOUND"))
        }
        _ => false,
    }
}

fn provider_refund_reference<'a>(
    provider_code: &str,
    out_trade_no: &'a str,
    provider_transaction_id: Option<&'a str>,
) -> Result<&'a str, CommerceServiceError> {
    if provider_code == "stripe" {
        return provider_transaction_id
            .filter(|value| value.starts_with("pi_"))
            .ok_or_else(|| {
                CommerceServiceError::conflict(
                    "Stripe refund requires the original provider transaction id",
                )
            });
    }
    if provider_code == "paypal" {
        // PayPal refunds address a capture that only exists on the stored
        // PayPal order; the out_trade_no alone cannot locate it.
        return provider_transaction_id
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CommerceServiceError::conflict(
                    "PayPal refund requires the original provider transaction id",
                )
            });
    }
    if provider_code == "adyen" {
        // Adyen refunds address the original payment's pspReference stored as
        // provider_transaction_id; the merchant reference is not a valid path
        // resource.
        return provider_transaction_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                CommerceServiceError::conflict(
                    "Adyen refund requires the original provider payment reference",
                )
            });
    }
    Ok(out_trade_no)
}

/// Deterministic idempotency key for a provider operation. Every caller that
/// submits a create to a PSP must derive the key here and carry it in the
/// request metadata so retries (compensation worker re-submission, redelivery)
/// reuse the provider's idempotency window instead of double-charging.
pub fn provider_operation_idempotency_key(
    operation: &str,
    provider_code: &str,
    identity_parts: &[&str],
) -> String {
    let mut fingerprint = format!(
        "payment-provider-operation:v1|{}:{}|{}:{}",
        operation.len(),
        operation,
        provider_code.len(),
        provider_code,
    );
    for part in identity_parts {
        fingerprint.push('|');
        fingerprint.push_str(&part.len().to_string());
        fingerprint.push(':');
        fingerprint.push_str(part);
    }
    format!(
        "sdkwork-{operation}-{}",
        sdkwork_utils_rust::crypto::sha256_hash(fingerprint.as_bytes())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::PaymentAdapterOperation;

    #[test]
    fn provider_operation_keys_are_stable_and_operation_scoped() {
        let cancel = provider_operation_idempotency_key("cancel", "stripe", &["trade-1", "pi_1"]);
        assert_eq!(
            cancel,
            provider_operation_idempotency_key("cancel", "stripe", &["trade-1", "pi_1"])
        );
        assert_ne!(
            cancel,
            provider_operation_idempotency_key("refund", "stripe", &["trade-1", "pi_1"])
        );
        assert!(cancel.is_ascii());
        assert!(cancel.len() <= 255);
    }

    #[test]
    fn refund_reference_uses_stripe_native_id_and_other_provider_trade_number() {
        assert_eq!(
            provider_refund_reference("stripe", "trade-1", Some("pi_123"))
                .expect("Stripe native reference"),
            "pi_123"
        );
        assert!(provider_refund_reference("stripe", "trade-1", None).is_err());
        assert_eq!(
            provider_refund_reference("wechat_pay", "trade-1", Some("wx-1"))
                .expect("WeChat merchant reference"),
            "trade-1"
        );
        // Adyen refund/cancel paths take the original pspReference, never the
        // merchant order number.
        assert_eq!(
            provider_refund_reference("adyen", "order-1", Some("8836123456789012"))
                .expect("Adyen pspReference"),
            "8836123456789012"
        );
        assert!(provider_refund_reference("adyen", "order-1", None).is_err());
    }

    #[test]
    fn refund_submission_status_is_provider_specific_and_fails_safe() {
        assert_eq!(
            provider_refund_submission_state("stripe", Some("succeeded")),
            ProviderRefundSubmissionState::Succeeded
        );
        assert_eq!(
            provider_refund_submission_state("wechat_pay", Some("PROCESSING")),
            ProviderRefundSubmissionState::Processing
        );
        // 退款异常: not terminal, and not a failure that may be resubmitted.
        assert_eq!(
            provider_refund_submission_state("wechat_pay", Some("ABNORMAL")),
            ProviderRefundSubmissionState::Processing
        );
        assert_eq!(
            provider_refund_submission_state("wechat_pay", Some("CLOSED")),
            ProviderRefundSubmissionState::Failed
        );
        assert_eq!(
            provider_refund_submission_state("alipay", Some("Success")),
            ProviderRefundSubmissionState::Succeeded
        );
        assert_eq!(
            provider_refund_submission_state("alipay", Some("REFUND_FAIL")),
            ProviderRefundSubmissionState::Failed
        );
        assert_eq!(
            provider_refund_submission_state("alipay", Some("refund_failed")),
            ProviderRefundSubmissionState::Failed
        );
        assert_eq!(
            provider_refund_submission_state("alipay", Some("REFUND_PROCESSING")),
            ProviderRefundSubmissionState::Processing
        );
        assert_eq!(
            provider_refund_submission_state("adyen", Some("received")),
            ProviderRefundSubmissionState::Processing
        );
        assert_eq!(
            provider_refund_submission_state("adyen", Some("refund_succeeded")),
            ProviderRefundSubmissionState::Succeeded
        );
        assert_eq!(
            provider_refund_submission_state("adyen", Some("refund_failed")),
            ProviderRefundSubmissionState::Failed
        );
        assert_eq!(
            provider_refund_submission_state("stripe", Some("unknown-new-status")),
            ProviderRefundSubmissionState::Processing
        );
    }

    #[test]
    fn paypal_denied_or_expired_refunds_are_terminal_failures() {
        for status in [
            "DENIED", "EXPIRED", "FAILED", "CANCELLED", "VOIDED", "DECLINED",
        ] {
            assert_eq!(
                provider_refund_submission_state("paypal", Some(status)),
                ProviderRefundSubmissionState::Failed,
                "{status} must be a terminal refund failure"
            );
        }
        assert_eq!(
            provider_refund_submission_state("paypal", Some("COMPLETED")),
            ProviderRefundSubmissionState::Succeeded
        );
        assert_eq!(
            provider_refund_submission_state("paypal", Some("PENDING")),
            ProviderRefundSubmissionState::Processing
        );
    }

    #[test]
    fn refund_query_keeps_provider_amount_and_currency_facts() {
        for (provider, status, payload, amount) in [
            (
                "stripe",
                "succeeded",
                serde_json::json!({"amount": 1250, "currency": "usd"}),
                1250,
            ),
            (
                "wechat_pay",
                "SUCCESS",
                serde_json::json!({"amount": {"refund": 1250, "currency": "cny"}}),
                1250,
            ),
            (
                "alipay",
                "REFUND_SUCCESS",
                serde_json::json!({"refund_amount": "12.50", "currency": "cny"}),
                1250,
            ),
            (
                "paypal",
                "COMPLETED",
                serde_json::json!({"amount": {"value": "12.50", "currency_code": "USD"}}),
                1250,
            ),
        ] {
            let query = provider_refund_query(provider, Some(status), &payload);
            assert_eq!(query.state, ProviderRefundSubmissionState::Succeeded);
            assert_eq!(query.amount_minor, Some(amount), "{provider}");
            assert!(query.currency.is_some(), "{provider}");
        }
    }

    #[test]
    fn terminal_refund_query_never_invents_missing_currency() {
        for (provider, payload, status) in [
            (
                "stripe",
                serde_json::json!({"amount": 1250, "status": "succeeded"}),
                "succeeded",
            ),
            (
                "wechat_pay",
                serde_json::json!({"status": "SUCCESS", "amount": {"refund": 1250}}),
                "SUCCESS",
            ),
            (
                "alipay",
                serde_json::json!({"refund_status": "REFUND_SUCCESS", "refund_amount": "12.50"}),
                "REFUND_SUCCESS",
            ),
            (
                "paypal",
                serde_json::json!({"status": "COMPLETED", "amount": {"value": "12.50"}}),
                "COMPLETED",
            ),
        ] {
            let query = provider_refund_query(provider, Some(status), &payload);
            assert_eq!(query.state, ProviderRefundSubmissionState::Succeeded);
            assert_eq!(query.amount_minor, Some(1250));
            assert_eq!(
                query.currency, None,
                "{provider} must fail closed without provider currency"
            );
        }
    }

    #[test]
    fn payment_query_keeps_provider_amount_and_currency_facts() {
        for (provider, payload, amount, currency) in [
            (
                "stripe",
                serde_json::json!({"amount": 1250, "currency": "usd", "status": "succeeded"}),
                1250,
                Some("USD"),
            ),
            (
                "wechat_pay",
                serde_json::json!({
                    "trade_state": "SUCCESS",
                    "amount": {"total": 1250, "currency": "cny"}
                }),
                1250,
                Some("CNY"),
            ),
            (
                "alipay",
                serde_json::json!({"trade_status": "TRADE_SUCCESS", "total_amount": "12.50"}),
                1250,
                None,
            ),
            (
                "paypal",
                serde_json::json!({
                    "status": "COMPLETED",
                    "purchase_units": [
                        {"amount": {"value": "12.50", "currency_code": "USD"}}
                    ]
                }),
                1250,
                Some("USD"),
            ),
        ] {
            let raw_status = payload
                .get("status")
                .or_else(|| payload.get("trade_status"))
                .or_else(|| payload.get("trade_state"))
                .and_then(serde_json::Value::as_str);
            let query = provider_payment_query(provider, raw_status.map(str::to_owned), &payload);
            assert_eq!(
                query.state,
                ProviderPaymentQueryState::Succeeded,
                "{provider}"
            );
            assert_eq!(query.amount_minor, Some(amount), "{provider}");
            assert_eq!(query.currency.as_deref(), currency, "{provider}");
        }
    }

    #[test]
    fn payment_query_never_invents_missing_provider_facts() {
        let query = provider_payment_query(
            "alipay",
            Some("WAIT_BUYER_PAY".to_owned()),
            &serde_json::json!({"trade_status": "WAIT_BUYER_PAY"}),
        );
        assert_eq!(query.amount_minor, None);
        assert_eq!(query.currency, None);
    }

    #[test]
    fn wechat_refunded_trade_state_is_still_a_successful_payment_query() {
        let query = provider_payment_query(
            "wechat_pay",
            Some("REFUND".to_owned()),
            &serde_json::json!({
                "trade_state": "REFUND",
                "amount": {"total": 100, "currency": "CNY", "refund": 100}
            }),
        );
        assert_eq!(query.state, ProviderPaymentQueryState::Succeeded);
        assert_eq!(query.amount_minor, Some(100));
        assert_eq!(query.currency.as_deref(), Some("CNY"));
        assert_eq!(
            provider_payment_query_state("wechat_pay", Some("CLOSED")),
            ProviderPaymentQueryState::Canceled
        );
        assert_eq!(
            provider_payment_query_state("wechat_pay", Some("USERPAYING")),
            ProviderPaymentQueryState::Pending
        );
    }

    #[test]
    fn provider_trade_not_found_is_an_idempotent_cancel_result() {
        for (provider_code, message) in [
            ("wechat_pay", r#"HTTP 404: {"code":"ORDER_NOT_EXIST"}"#),
            (
                "alipay",
                "Alipay alipay.trade.close failed (40004/ACQ.TRADE_NOT_EXIST): trade missing",
            ),
            (
                "stripe",
                r#"HTTP 404: {"code":"resource_missing","message":"No such payment_intent"}"#,
            ),
            (
                "stripe",
                r#"HTTP 400: {"code":"payment_intent_unexpected_state","message":"You cannot cancel this PaymentIntent because it has a status of canceled."}"#,
            ),
            (
                "wechat_pay",
                r#"HTTP 400: {"code":"ORDER_CLOSED","message":"The order has been closed"}"#,
            ),
        ] {
            assert!(cancel_error_means_trade_is_absent(
                provider_code,
                &ProviderError::transport(provider_code, message)
            ));
        }
    }

    #[test]
    fn refund_query_not_found_is_provider_specific() {
        for (provider_code, error) in [
            (
                "stripe",
                ProviderError::invalid_response(
                    PaymentAdapterOperation::QueryRefund,
                    "Stripe refund was not found for the supplied refund_no",
                ),
            ),
            (
                "wechat_pay",
                ProviderError::transport(
                    "wechat_pay",
                    r#"HTTP 404: {"code":"RESOURCE_NOT_EXISTS"}"#,
                ),
            ),
            (
                "alipay",
                ProviderError::transport(
                    "alipay",
                    "Alipay query failed (40004/ACQ.REFUND_NOT_EXIST)",
                ),
            ),
        ] {
            assert!(refund_query_error_means_not_found(provider_code, &error));
        }
        assert!(!refund_query_error_means_not_found(
            "stripe",
            &ProviderError::transport("stripe", "HTTP 401: invalid API key")
        ));
    }

    #[test]
    fn provider_cancel_does_not_hide_unknown_failures() {
        assert!(!cancel_error_means_trade_is_absent(
            "wechat_pay",
            &ProviderError::transport("wechat_pay", "HTTP 401: SIGN_ERROR")
        ));
        assert!(!cancel_error_means_trade_is_absent(
            "wechat_pay",
            &ProviderError::transport("wechat_pay", "HTTP 500: ORDER_NOT_EXIST")
        ));
        assert!(!cancel_error_means_trade_is_absent(
            "alipay",
            &ProviderError::ProviderUnavailable {
                provider_code: "alipay".to_owned(),
                message: "credentials unavailable".to_owned(),
            }
        ));
    }

    #[test]
    fn only_a_paypal_approval_awaits_a_capture() {
        assert!(super::provider_payment_awaits_capture(
            "paypal",
            Some("approved")
        ));
        assert!(super::provider_payment_awaits_capture(
            " PayPal ",
            Some(" APPROVED ")
        ));
        // Money already moved, or not approved yet: nothing to capture.
        assert!(!super::provider_payment_awaits_capture(
            "paypal",
            Some("completed")
        ));
        assert!(!super::provider_payment_awaits_capture(
            "paypal",
            Some("created")
        ));
        assert!(!super::provider_payment_awaits_capture("paypal", None));
        // Every other channel captures in its own flow.
        for provider in ["stripe", "alipay", "wechat_pay", "sandbox"] {
            assert!(!super::provider_payment_awaits_capture(
                provider,
                Some("approved")
            ));
        }
    }

    #[test]
    fn capture_outcome_keeps_the_provider_status_vocabulary() {
        // `capture_provider_payment` returns the provider's own raw status so a
        // caller maps it with the same table it uses for query responses: an
        // approved PayPal order needs a capture, a completed one is settled.
        assert!(super::provider_payment_awaits_capture(
            "paypal",
            Some("APPROVED")
        ));
        assert!(!super::provider_payment_awaits_capture(
            "paypal",
            Some("COMPLETED")
        ));
    }

    #[tokio::test]
    async fn sandbox_cancel_is_a_local_no_op_instead_of_a_provider_outage() {
        // The sandbox adapter declares no payment operations, so a resolved
        // adapter would fail; the cancel must short-circuit before that.
        let registry = std::sync::Arc::new(PaymentProviderRegistry::from_credentials(
            crate::credentials::ProviderCredentialBundle::from_env(),
        ));
        super::cancel_provider_payment(&registry, "sandbox", "trade-1", None)
            .await
            .expect("sandbox cancel must be a no-op");
        super::cancel_provider_payment(&registry, "  ", "trade-1", None)
            .await
            .expect("an empty provider code must not be cancelled against");
    }
}
