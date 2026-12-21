//! Adyen Checkout API adapter.
//!
//! Adyen is a webhook-driven PSP: there is no server-side API to query a
//! payment's or refund's status by PSP reference, so this adapter declares no
//! `QueryPaymentIntent` / `QueryRefund` operation and those generic helpers
//! fail with an explicit unsupported-capability error before calling the
//! adapter.
//!
//! Cards, Apple Pay and Google Pay use the `paymentMethod` payload produced by
//! Adyen Web Drop-in / Components on the client, carried to the adapter in
//! `metadata.payment_method_payload`. Redirect-based local methods such as
//! iDEAL (`adyen_ideal`) are built server-side.

use std::fmt;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;

use crate::adapter::{
    metadata_string, require_non_empty, require_positive_amount, require_url_safe_trade_no,
    CurrencyPolicy, PaymentAdapterFuture, PaymentAdapterOperation,
    PaymentCancelPaymentIntentRequest, PaymentCreateIntentRequest, PaymentCreateRefundRequest,
    PaymentNormalizeWebhookRequest, PaymentNormalizedWebhookEvent, PaymentProviderAdapter,
    PaymentProviderCapabilities, PaymentProviderOperationOutcome,
    PaymentQueryPaymentIntentRequest, PaymentQueryRefundRequest, PaymentVerifyWebhookRequest,
    PaymentWebhookVerificationOutcome, RefundMode,
};
use crate::error::{ProviderError, ProviderResult};
use crate::http::ReqwestHttpClient;

pub const ADYEN_PROVIDER_CODE: &str = "adyen";

const ADYEN_TEST_BASE_URL: &str = "https://checkout-test.adyen.com/v71";
const ADYEN_LIVE_BASE_URL: &str = "https://checkout-live.adyen.com/v71";

pub(crate) fn adyen_capabilities() -> &'static PaymentProviderCapabilities {
    &ADYEN_CAPABILITIES
}

static ADYEN_CAPABILITIES: PaymentProviderCapabilities = PaymentProviderCapabilities {
    provider_code: ADYEN_PROVIDER_CODE,
    operations: &[
        PaymentAdapterOperation::CreatePaymentIntent,
        PaymentAdapterOperation::CancelPaymentIntent,
        PaymentAdapterOperation::CreateRefund,
        PaymentAdapterOperation::VerifyWebhook,
        PaymentAdapterOperation::NormalizeWebhook,
    ],
    products: &[
        "adyen_card",
        "adyen_apple_pay",
        "adyen_google_pay",
        "adyen_ideal",
    ],
    currencies: CurrencyPolicy::AnyTwoDecimal,
    refund_mode: RefundMode::FullOrPartial,
};

#[derive(Clone, PartialEq, Eq)]
pub struct AdyenPaymentProviderConfig {
    /// Checkout API key sent as `x-API-Key`.
    pub api_key: String,
    /// Adyen merchant account used on every Checkout API call.
    pub merchant_account: String,
    /// Webhook HMAC key (hex) from the Adyen Customer Area webhook settings.
    /// Verification fails closed (unverified) when it is not configured.
    pub hmac_webhook_secret: Option<String>,
    /// Default shopper return URL for redirect/3DS flows; a request-level
    /// `metadata.return_url` takes precedence.
    pub return_url: Option<String>,
    pub sandbox: bool,
}

impl fmt::Debug for AdyenPaymentProviderConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AdyenPaymentProviderConfig")
            .field("api_key", &"[REDACTED]")
            .field("merchant_account", &"[REDACTED]")
            .field(
                "hmac_webhook_secret",
                &self.hmac_webhook_secret.as_ref().map(|_| "<redacted>"),
            )
            .field("return_url", &self.return_url)
            .field("sandbox", &self.sandbox)
            .finish()
    }
}

pub struct AdyenPaymentProviderAdapter {
    config: AdyenPaymentProviderConfig,
    api: ReqwestHttpClient,
}

impl AdyenPaymentProviderAdapter {
    pub fn with_default_http_client(config: AdyenPaymentProviderConfig) -> ProviderResult<Self> {
        if config.api_key.trim().is_empty() {
            return Err(ProviderError::invalid_request(
                PaymentAdapterOperation::CreatePaymentIntent,
                "Adyen api_key is required",
            ));
        }
        if config.merchant_account.trim().is_empty() {
            return Err(ProviderError::invalid_request(
                PaymentAdapterOperation::CreatePaymentIntent,
                "Adyen merchant_account is required",
            ));
        }
        if let Some(secret) = &config.hmac_webhook_secret {
            if secret.trim().is_empty() {
                return Err(ProviderError::invalid_request(
                    PaymentAdapterOperation::VerifyWebhook,
                    "Adyen hmac_webhook_secret must not be empty when configured",
                ));
            }
        }
        let base = if config.sandbox {
            ADYEN_TEST_BASE_URL
        } else {
            ADYEN_LIVE_BASE_URL
        };
        Ok(Self {
            api: ReqwestHttpClient::new(base)?,
            config,
        })
    }

    fn base_url(&self) -> &'static str {
        if self.config.sandbox {
            ADYEN_TEST_BASE_URL
        } else {
            ADYEN_LIVE_BASE_URL
        }
    }

    async fn send_json(
        &self,
        operation: PaymentAdapterOperation,
        method: &str,
        path: &str,
        payload: Option<Value>,
        idempotency_key: Option<&str>,
    ) -> ProviderResult<Value> {
        let body = match payload {
            Some(payload) => serde_json::to_vec(&payload).map_err(|error| {
                ProviderError::invalid_request(
                    operation,
                    format!("Adyen request payload could not be serialized: {error}"),
                )
            })?,
            None => Vec::new(),
        };
        let mut headers = vec![
            ("x-API-Key".to_owned(), self.config.api_key.trim().to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        if !body.is_empty() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        if let Some(idempotency_key) = idempotency_key {
            headers.push(("Idempotency-Key".to_owned(), idempotency_key.to_owned()));
        }
        let url = format!("{}{path}", self.base_url());
        let response = self
            .api
            .request_with_headers_detailed(ADYEN_PROVIDER_CODE, method, &url, body, headers)
            .await?;
        Ok(response.body)
    }
}

impl PaymentProviderAdapter for AdyenPaymentProviderAdapter {
    fn capabilities(&self) -> &'static PaymentProviderCapabilities {
        &ADYEN_CAPABILITIES
    }

    fn create_payment_intent<'a>(
        &'a self,
        request: PaymentCreateIntentRequest,
    ) -> PaymentAdapterFuture<'a, PaymentProviderOperationOutcome> {
        Box::pin(async move {
            let amount_minor = require_positive_amount(
                request.amount_minor,
                PaymentAdapterOperation::CreatePaymentIntent,
                "amount_minor",
            )?;
            let currency = adyen_currency(
                request.currency.as_deref(),
                PaymentAdapterOperation::CreatePaymentIntent,
            )?;
            let out_trade_no = require_non_empty(
                request.merchant_order_no.as_deref(),
                PaymentAdapterOperation::CreatePaymentIntent,
                "merchant_order_no",
            )?;
            let payment_method =
                adyen_payment_method(request.payment_scene.as_deref(), &request.metadata)?;
            let return_url = metadata_string(&request.metadata, "return_url")
                .map(str::to_owned)
                .or_else(|| self.config.return_url.clone())
                .ok_or_else(|| {
                    ProviderError::invalid_request(
                        PaymentAdapterOperation::CreatePaymentIntent,
                        "return_url is required for Adyen payments",
                    )
                })?;
            let mut body = json!({
                "amount": { "currency": currency, "value": amount_minor },
                "reference": out_trade_no,
                "merchantAccount": self.config.merchant_account.trim(),
                "paymentMethod": payment_method,
                "returnUrl": return_url,
            });
            if let Some(shopper_reference) = metadata_string(&request.metadata, "shopper_reference") {
                body["shopperReference"] = json!(shopper_reference);
            }
            if let Some(client_ip) = metadata_string(&request.metadata, "client_ip") {
                body["shopperIP"] = json!(client_ip);
            }
            if let Some(channel) = metadata_string(&request.metadata, "channel") {
                body["channel"] = json!(channel);
            }
            let idempotency_key = metadata_string(&request.metadata, "idempotency_key");
            let response = self
                .send_json(
                    PaymentAdapterOperation::CreatePaymentIntent,
                    "POST",
                    "/payments",
                    Some(body),
                    idempotency_key,
                )
                .await?;
            adyen_operation_outcome(
                PaymentAdapterOperation::CreatePaymentIntent,
                response,
            )
        })
    }

    /// Adyen has no server-side "get payment status by pspReference" API. The
    /// outcome arrives through webhooks; the capability declaration omits
    /// `QueryPaymentIntent` and the generic query helper rejects the call
    /// before reaching this method.
    fn query_payment_intent<'a>(
        &'a self,
        _request: PaymentQueryPaymentIntentRequest,
    ) -> PaymentAdapterFuture<'a, PaymentProviderOperationOutcome> {
        Box::pin(async move {
            Err(ProviderError::invalid_request(
                PaymentAdapterOperation::QueryPaymentIntent,
                "Adyen payment status is delivered by webhooks, not queried",
            ))
        })
    }

    fn cancel_payment_intent<'a>(
        &'a self,
        request: PaymentCancelPaymentIntentRequest,
    ) -> PaymentAdapterFuture<'a, PaymentProviderOperationOutcome> {
        Box::pin(async move {
            let payment_reference = require_non_empty(
                request.payment_intent_id.as_deref(),
                PaymentAdapterOperation::CancelPaymentIntent,
                "payment_intent_id",
            )?;
            let payment_reference = require_url_safe_trade_no(
                &payment_reference,
                PaymentAdapterOperation::CancelPaymentIntent,
                "payment_intent_id",
            )?;
            let body = json!({
                "merchantAccount": self.config.merchant_account.trim(),
            });
            let response = self
                .send_json(
                    PaymentAdapterOperation::CancelPaymentIntent,
                    "POST",
                    &format!("/payments/{payment_reference}/cancels"),
                    Some(body),
                    None,
                )
                .await?;
            adyen_operation_outcome(PaymentAdapterOperation::CancelPaymentIntent, response)
        })
    }

    fn create_refund<'a>(
        &'a self,
        request: PaymentCreateRefundRequest,
    ) -> PaymentAdapterFuture<'a, PaymentProviderOperationOutcome> {
        Box::pin(async move {
            let payment_reference = require_non_empty(
                request.payment_intent_id.as_deref(),
                PaymentAdapterOperation::CreateRefund,
                "payment_intent_id",
            )?;
            let payment_reference = require_url_safe_trade_no(
                &payment_reference,
                PaymentAdapterOperation::CreateRefund,
                "payment_intent_id",
            )?;
            let amount_minor = require_positive_amount(
                request.amount_minor,
                PaymentAdapterOperation::CreateRefund,
                "amount_minor",
            )?;
            let currency = adyen_currency(
                request.currency.as_deref(),
                PaymentAdapterOperation::CreateRefund,
            )?;
            let refund_no = require_non_empty(
                request.refund_no.as_deref(),
                PaymentAdapterOperation::CreateRefund,
                "refund_no",
            )?;
            let body = json!({
                "amount": { "currency": currency, "value": amount_minor },
                "merchantAccount": self.config.merchant_account.trim(),
                "reference": refund_no,
            });
            let idempotency_key = metadata_string(&request.metadata, "idempotency_key");
            let response = self
                .send_json(
                    PaymentAdapterOperation::CreateRefund,
                    "POST",
                    &format!("/payments/{payment_reference}/refunds"),
                    Some(body),
                    idempotency_key,
                )
                .await?;
            adyen_operation_outcome(PaymentAdapterOperation::CreateRefund, response)
        })
    }

    /// Refund outcomes arrive through `REFUND` webhooks; Adyen exposes no
    /// refund status query.
    fn query_refund<'a>(
        &'a self,
        _request: PaymentQueryRefundRequest,
    ) -> PaymentAdapterFuture<'a, PaymentProviderOperationOutcome> {
        Box::pin(async move {
            Err(ProviderError::invalid_request(
                PaymentAdapterOperation::QueryRefund,
                "Adyen refund status is delivered by webhooks, not queried",
            ))
        })
    }

    /// Verifies every `NotificationRequestItem` in the standard webhook
    /// envelope with the account's HMAC key (hex). Missing key, missing or
    /// malformed signature, or any mismatch fails closed (verified = false).
    fn verify_webhook<'a>(
        &'a self,
        request: PaymentVerifyWebhookRequest,
    ) -> PaymentAdapterFuture<'a, PaymentWebhookVerificationOutcome> {
        Box::pin(async move {
            let Some(secret) = self
                .config
                .hmac_webhook_secret
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            else {
                return Ok(PaymentWebhookVerificationOutcome {
                    verified: false,
                    provider_event_id: None,
                });
            };
            let Ok(payload) = serde_json::from_slice::<Value>(&request.body) else {
                return Ok(PaymentWebhookVerificationOutcome {
                    verified: false,
                    provider_event_id: None,
                });
            };
            let items = adyen_webhook_items(&payload);
            if items.is_empty() {
                return Ok(PaymentWebhookVerificationOutcome {
                    verified: false,
                    provider_event_id: None,
                });
            }
            let provider_event_id = items.first().and_then(|item| adyen_event_id(item));
            if items
                .iter()
                .any(|item| !adyen_hmac_signature_matches(secret, item))
            {
                return Ok(PaymentWebhookVerificationOutcome {
                    verified: false,
                    provider_event_id,
                });
            }
            Ok(PaymentWebhookVerificationOutcome {
                verified: true,
                provider_event_id,
            })
        })
    }

    fn normalize_webhook<'a>(
        &'a self,
        request: PaymentNormalizeWebhookRequest,
    ) -> PaymentAdapterFuture<'a, PaymentNormalizedWebhookEvent> {
        Box::pin(async move {
            let payload = serde_json::from_slice::<Value>(&request.body).map_err(|error| {
                ProviderError::invalid_response(
                    PaymentAdapterOperation::NormalizeWebhook,
                    format!("Adyen webhook JSON is invalid: {error}"),
                )
            })?;
            let item = adyen_webhook_items(&payload)
                .into_iter()
                .next()
                .ok_or_else(|| {
                    ProviderError::invalid_response(
                        PaymentAdapterOperation::NormalizeWebhook,
                        "Adyen webhook has no notificationItems NotificationRequestItem",
                    )
                })?;
            let event_code = item
                .get("eventCode")
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or_default()
                .to_owned();
            let success = item
                .get("success")
                .and_then(Value::as_str)
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("true"));
            let payment_status = adyen_webhook_status(&event_code, success);
            let mut normalized_payload = item.clone();
            // The generic refund-notify parser reads flat aliases
            // (refund_no/refund_status/refund_amount/currency); expose the
            // Adyen NotificationRequestItem fields under those names for
            // REFUND* events.
            if event_code.to_ascii_uppercase().starts_with("REFUND") {
                if let Some(object) = normalized_payload.as_object_mut() {
                    if let Some(reference) = item.get("merchantReference").cloned() {
                        object.insert("refund_no".to_owned(), reference);
                    }
                    if let Some(status) = &payment_status {
                        object.insert("refund_status".to_owned(), json!(status));
                    }
                    if let Some(amount) = item.pointer("/amount/value").cloned() {
                        object.insert("refund_amount".to_owned(), amount);
                    }
                    if let Some(currency) = item.pointer("/amount/currency").cloned() {
                        object.insert("currency".to_owned(), currency);
                    }
                }
            }
            Ok(PaymentNormalizedWebhookEvent {
                provider_code: ADYEN_PROVIDER_CODE.to_owned(),
                event_type: Some(event_code).filter(|value| !value.is_empty()),
                provider_event_id: adyen_event_id(item),
                out_trade_no: item
                    .get("merchantReference")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                payment_status,
                payload: normalized_payload,
            })
        })
    }
}

fn adyen_currency(
    currency: Option<&str>,
    operation: PaymentAdapterOperation,
) -> ProviderResult<String> {
    currency
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_ascii_uppercase)
        .ok_or_else(|| ProviderError::invalid_request(operation, "currency is required"))
}

/// `metadata.payment_method_payload` is the client-side Adyen paymentMethod
/// object (cards / Apple Pay / Google Pay). Redirect methods with a fixed
/// Adyen `type` (iDEAL) are built server-side.
fn adyen_payment_method(scene: Option<&str>, metadata: &Value) -> ProviderResult<Value> {
    if let Some(payload) = metadata.get("payment_method_payload") {
        if payload.is_object() && payload.as_object().is_some_and(|map| !map.is_empty()) {
            return Ok(payload.clone());
        }
    }
    let scene = scene.unwrap_or_default().trim().to_ascii_lowercase();
    match scene.as_str() {
        "adyen_ideal" => Ok(json!({ "type": "ideal" })),
        other => Err(ProviderError::invalid_request(
            PaymentAdapterOperation::CreatePaymentIntent,
            format!(
                "Adyen product '{other}' requires the client payment_method_payload in metadata"
            ),
        )),
    }
}

fn adyen_operation_outcome(
    operation: PaymentAdapterOperation,
    mut response: Value,
) -> ProviderResult<PaymentProviderOperationOutcome> {
    if !response.is_object() {
        return Err(ProviderError::invalid_response(
            operation,
            "Adyen response is not a JSON object",
        ));
    }
    let native_id = response
        .get("pspReference")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let raw_status = response
        .get("resultCode")
        .or_else(|| response.get("status"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    // Normalize the redirect launch the same way the other adapters do: the
    // cashier reads `redirect_url` from the outcome payload.
    let redirect_url = response
        .pointer("/action/url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    if let Some(url) = redirect_url {
        if let Some(object) = response.as_object_mut() {
            object.insert("redirect_url".to_owned(), json!(url));
        }
    }
    Ok(PaymentProviderOperationOutcome {
        provider_code: ADYEN_PROVIDER_CODE.to_owned(),
        native_id,
        raw_status,
        payload: response,
    })
}

fn adyen_webhook_items(payload: &Value) -> Vec<&Value> {
    payload
        .get("notificationItems")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| entry.get("NotificationRequestItem"))
                .filter(|item| item.is_object())
                .collect()
        })
        .unwrap_or_default()
}

fn adyen_event_id(item: &Value) -> Option<String> {
    let psp_reference = item
        .get("pspReference")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    let event_code = item
        .get("eventCode")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    Some(match event_code {
        Some(event_code) => format!("{event_code}:{psp_reference}"),
        None => psp_reference.to_owned(),
    })
}

/// Adyen standard-webhook event → provider status vocabulary consumed by the
/// repository `webhook_status` mappings for `adyen`.
fn adyen_webhook_status(event_code: &str, success: bool) -> Option<String> {
    let status = match event_code.trim().to_ascii_uppercase().as_str() {
        "AUTHORISATION" => {
            if success {
                "authorised"
            } else {
                "refused"
            }
        }
        "CAPTURE" => {
            if success {
                "captured"
            } else {
                "capture_failed"
            }
        }
        "CAPTURE_FAILED" => "capture_failed",
        "CANCELLATION" => {
            if success {
                "cancelled"
            } else {
                "cancellation_failed"
            }
        }
        "CANCELLATION_FAILED" => "cancellation_failed",
        "REFUND" => {
            if success {
                "refund_succeeded"
            } else {
                "refund_failed"
            }
        }
        "REFUND_FAILED" => "refund_failed",
        _ => return None,
    };
    Some(status.to_owned())
}

fn adyen_hmac_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace(':', "\\:")
}

/// The canonical Adyen standard-webhook signing string:
/// `pspReference:originalReference:merchantAccountCode:merchantReference:amount.value:amount.currency:eventCode:success`.
fn adyen_hmac_signing_string(item: &Value) -> Option<String> {
    let psp_reference = item.get("pspReference").and_then(Value::as_str)?;
    let original_reference = item
        .get("originalReference")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let merchant_account_code = item.get("merchantAccountCode").and_then(Value::as_str)?;
    let merchant_reference = item.get("merchantReference").and_then(Value::as_str)?;
    let amount_value = item
        .pointer("/amount/value")
        .and_then(Value::as_i64)?
        .to_string();
    let amount_currency = item.pointer("/amount/currency").and_then(Value::as_str)?;
    let event_code = item.get("eventCode").and_then(Value::as_str)?;
    let success = item.get("success").and_then(Value::as_str)?;
    let fields = [
        psp_reference,
        original_reference,
        merchant_account_code,
        merchant_reference,
        amount_value.as_str(),
        amount_currency,
        event_code,
        success,
    ];
    Some(
        fields
            .iter()
            .map(|field| adyen_hmac_escape(field))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

fn adyen_hmac_signature_matches(hmac_key_hex: &str, item: &Value) -> bool {
    let Some(signature) = item
        .pointer("/additionalData/hmacSignature")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    let Some(payload) = adyen_hmac_signing_string(item) else {
        return false;
    };
    let Some(key) = decode_hex(hmac_key_hex.trim()) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
        return false;
    };
    mac.update(payload.as_bytes());
    let expected = mac.finalize().into_bytes();
    let Ok(provided) = BASE64.decode(signature) else {
        return false;
    };
    provided.as_slice() == expected.as_slice()
}

fn decode_hex(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() || value.len() % 2 != 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(value.len() / 2);
    let raw = value.as_bytes();
    for index in (0..raw.len()).step_by(2) {
        let high = (raw[index] as char).to_digit(16)?;
        let low = (raw[index + 1] as char).to_digit(16)?;
        bytes.push(((high << 4) | low) as u8);
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_config() -> AdyenPaymentProviderConfig {
        AdyenPaymentProviderConfig {
            api_key: "test-adyen-api-key".to_owned(),
            merchant_account: "TestMerchant".to_owned(),
            hmac_webhook_secret: Some("00112233445566778899aabbccddeeff".to_owned()),
            return_url: Some("https://shop.example.com/return".to_owned()),
            sandbox: true,
        }
    }

    fn signed_item() -> Value {
        let item = json!({
            "pspReference": "8836123456789012",
            "originalReference": "8812345678901234",
            "merchantAccountCode": "TestMerchant",
            "merchantReference": "order-1001",
            "amount": { "value": 1250, "currency": "EUR" },
            "eventCode": "AUTHORISATION",
            "success": "true",
            "additionalData": { "hmacSignature": "" }
        });
        json!(item)
    }

    fn sign_item(item: &mut Value, key_hex: &str) {
        let payload = adyen_hmac_signing_string(item).expect("signing string");
        let key = decode_hex(key_hex).expect("hex key");
        let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("hmac");
        mac.update(payload.as_bytes());
        let signature = BASE64.encode(mac.finalize().into_bytes());
        item["additionalData"]["hmacSignature"] = json!(signature);
    }

    #[test]
    fn adyen_declares_products_and_webhook_only_operations() {
        let capabilities = adyen_capabilities();
        assert_eq!(capabilities.provider_code, "adyen");
        for product in ["adyen_card", "adyen_apple_pay", "adyen_google_pay", "adyen_ideal"] {
            assert!(capabilities.products.contains(&product), "missing {product}");
        }
        assert!(capabilities
            .operations
            .contains(&PaymentAdapterOperation::CreatePaymentIntent));
        assert!(capabilities
            .operations
            .contains(&PaymentAdapterOperation::CreateRefund));
        assert!(capabilities
            .operations
            .contains(&PaymentAdapterOperation::VerifyWebhook));
        // Adyen has no status query API; the declaration must not promise one.
        assert!(!capabilities
            .operations
            .contains(&PaymentAdapterOperation::QueryPaymentIntent));
        assert!(!capabilities
            .operations
            .contains(&PaymentAdapterOperation::QueryRefund));
        assert!(crate::adapter::declared_provider_capabilities("adyen").is_some());
    }

    #[test]
    fn adyen_payment_method_requires_client_payload_for_cards_and_builds_ideal() {
        let empty = json!({});
        assert!(adyen_payment_method(Some("adyen_card"), &empty).is_err());
        assert!(adyen_payment_method(Some("adyen_apple_pay"), &empty).is_err());
        assert!(adyen_payment_method(Some("unknown"), &empty).is_err());

        let client_payload = json!({
            "payment_method_payload": {
                "type": "scheme",
                "encryptedCardNumber": "adyenjs_0_1_25$encrypted",
                "encryptedExpiryMonth": "adyenjs_0_1_25$encrypted",
                "encryptedExpiryYear": "adyenjs_0_1_25$encrypted",
                "encryptedSecurityCode": "adyenjs_0_1_25$encrypted"
            }
        });
        let method = adyen_payment_method(Some("adyen_card"), &client_payload).expect("card method");
        assert_eq!(method["type"], "scheme");
        assert_eq!(
            method["encryptedCardNumber"],
            "adyenjs_0_1_25$encrypted"
        );

        let ideal = adyen_payment_method(Some("adyen_ideal"), &empty).expect("ideal");
        assert_eq!(ideal, json!({ "type": "ideal" }));
    }

    #[test]
    fn adyen_outcome_surfaces_redirect_url_and_status() {
        let response = json!({
            "resultCode": "RedirectShopper",
            "pspReference": "8836123456789012",
            "action": { "type": "redirect", "url": "https://test.adyen.com/hpp/redirect", "method": "GET" }
        });
        let outcome = adyen_operation_outcome(
            PaymentAdapterOperation::CreatePaymentIntent,
            response,
        )
        .expect("outcome");
        assert_eq!(outcome.provider_code, "adyen");
        assert_eq!(outcome.native_id.as_deref(), Some("8836123456789012"));
        assert_eq!(outcome.raw_status.as_deref(), Some("RedirectShopper"));
        assert_eq!(
            outcome.payload.get("redirect_url").and_then(Value::as_str),
            Some("https://test.adyen.com/hpp/redirect")
        );

        let refund = adyen_operation_outcome(
            PaymentAdapterOperation::CreateRefund,
            json!({ "pspReference": "8820000000000001", "status": "received" }),
        )
        .expect("refund outcome");
        assert_eq!(refund.raw_status.as_deref(), Some("received"));
    }

    #[test]
    fn adyen_webhook_hmac_verifies_and_rejects_tampering() {
        let key_hex = "00112233445566778899aabbccddeeff";
        let mut item = signed_item();
        assert!(!adyen_hmac_signature_matches(key_hex, &item));
        sign_item(&mut item, key_hex);
        assert!(adyen_hmac_signature_matches(key_hex, &item));
        let mut tampered = item.clone();
        tampered["amount"]["value"] = json!(9999);
        assert!(!adyen_hmac_signature_matches(key_hex, &tampered));
        assert!(!adyen_hmac_signature_matches(
            "ffffffffffffffffffffffffffffffff",
            &item
        ));
        // Not a hex key → closed.
        assert!(!adyen_hmac_signature_matches("not-a-hex-key", &item));
    }

    #[test]
    fn adyen_webhook_status_maps_payment_and_refund_events() {
        assert_eq!(
            adyen_webhook_status("AUTHORISATION", true).as_deref(),
            Some("authorised")
        );
        assert_eq!(
            adyen_webhook_status("AUTHORISATION", false).as_deref(),
            Some("refused")
        );
        assert_eq!(
            adyen_webhook_status("CAPTURE", true).as_deref(),
            Some("captured")
        );
        assert_eq!(
            adyen_webhook_status("CAPTURE_FAILED", false).as_deref(),
            Some("capture_failed")
        );
        assert_eq!(
            adyen_webhook_status("CANCELLATION", true).as_deref(),
            Some("cancelled")
        );
        assert_eq!(
            adyen_webhook_status("REFUND", true).as_deref(),
            Some("refund_succeeded")
        );
        assert_eq!(
            adyen_webhook_status("REFUND", false).as_deref(),
            Some("refund_failed")
        );
        assert_eq!(adyen_webhook_status("ORDER_CLOSED", true), None);
    }

    #[test]
    fn adyen_config_debug_redacts_secrets() {
        let config = test_config();
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("test-adyen-api-key"));
        assert!(!rendered.contains("00112233445566778899aabbccddeeff"));
        assert!(!rendered.contains("TestMerchant"));
    }

    #[test]
    fn adyen_event_id_includes_event_code_for_dedupe() {
        let mut item = signed_item();
        sign_item(&mut item, "00112233445566778899aabbccddeeff");
        assert_eq!(
            adyen_event_id(&item).as_deref(),
            Some("AUTHORISATION:8836123456789012")
        );
    }

    #[tokio::test]
    async fn adyen_webhook_verifies_and_normalizes_authorisation_event() {
        let adapter = AdyenPaymentProviderAdapter::with_default_http_client(test_config())
            .expect("adapter");
        let mut item = signed_item();
        sign_item(&mut item, "00112233445566778899aabbccddeeff");
        let body = serde_json::to_vec(&json!({
            "live": "false",
            "notificationItems": [ { "NotificationRequestItem": item } ]
        }))
        .expect("body");
        let verification = adapter
            .verify_webhook(PaymentVerifyWebhookRequest {
                headers: Vec::new(),
                body: body.clone(),
                metadata: json!({}),
            })
            .await
            .expect("verification");
        assert!(verification.verified);
        assert_eq!(
            verification.provider_event_id.as_deref(),
            Some("AUTHORISATION:8836123456789012")
        );

        let event = adapter
            .normalize_webhook(PaymentNormalizeWebhookRequest {
                headers: Vec::new(),
                body,
                metadata: json!({}),
            })
            .await
            .expect("normalized");
        assert_eq!(event.provider_code, "adyen");
        assert_eq!(event.event_type.as_deref(), Some("AUTHORISATION"));
        assert_eq!(event.out_trade_no.as_deref(), Some("order-1001"));
        assert_eq!(event.payment_status.as_deref(), Some("authorised"));

        // Unsigned / tampered body never verifies.
        let bad = adapter
            .verify_webhook(PaymentVerifyWebhookRequest {
                headers: Vec::new(),
                body: b"{\"notificationItems\":[]}".to_vec(),
                metadata: json!({}),
            })
            .await
            .expect("verification result");
        assert!(!bad.verified);
    }

    #[tokio::test]
    async fn adyen_refund_webhook_exposes_flat_refund_aliases() {
        let adapter = AdyenPaymentProviderAdapter::with_default_http_client(test_config())
            .expect("adapter");
        let mut item = signed_item();
        item["eventCode"] = json!("REFUND");
        item["merchantReference"] = json!("refund-9001");
        item["originalReference"] = json!("8836123456789012");
        item["additionalData"]["hmacSignature"] = json!("");
        sign_item(&mut item, "00112233445566778899aabbccddeeff");
        let body = serde_json::to_vec(&json!({
            "notificationItems": [ { "NotificationRequestItem": item } ]
        }))
        .expect("body");
        let event = adapter
            .normalize_webhook(PaymentNormalizeWebhookRequest {
                headers: Vec::new(),
                body,
                metadata: json!({}),
            })
            .await
            .expect("normalized refund event");
        assert_eq!(event.event_type.as_deref(), Some("REFUND"));
        assert_eq!(event.payment_status.as_deref(), Some("refund_succeeded"));
        assert_eq!(event.out_trade_no.as_deref(), Some("refund-9001"));
        assert_eq!(
            event.payload.get("refund_no").and_then(Value::as_str),
            Some("refund-9001")
        );
        assert_eq!(
            event.payload.get("refund_status").and_then(Value::as_str),
            Some("refund_succeeded")
        );
        assert_eq!(
            event.payload.get("refund_amount").and_then(Value::as_i64),
            Some(1250)
        );
        assert_eq!(
            event.payload.get("currency").and_then(Value::as_str),
            Some("EUR")
        );
    }
}
