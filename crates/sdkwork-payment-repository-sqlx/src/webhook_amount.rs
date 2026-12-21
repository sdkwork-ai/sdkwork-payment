//! Notified amount extraction for provider webhook settlement（通知金额校验）.
//!
//! Payment platform integration checklists (Alipay, WeChat Pay, Stripe alike)
//! require the settlement path to verify that the amount a notification
//! carries equals the locally stored attempt amount before confirming a
//! payment. Signature verification proves the notification came from the
//! provider; the amount check proves it belongs to THIS charge — closing the
//! cross-merchant replay / mis-routed-notification window where a genuine,
//! correctly-signed notification describes someone else's money.
//!
//! Extraction is deliberately tolerant only at the parsing boundary: an
//! unrecognized payload yields `None`, and the provider settlement path rejects
//! that success instead of confirming a payment. Internal synthetic events use
//! a separate trusted entrypoint; payload fields never select that path.
//!
//! Alipay and WeChat Pay protocols are CNY-only and do not repeat currency in
//! their payment notification amount objects. Their adapters enforce CNY when
//! creating the charge, so extraction derives the protocol currency `CNY`; the
//! settlement check still requires it to equal the stored attempt currency.
//!
//! Protocols that report major-unit decimal strings (Alipay `total_amount`,
//! PayPal `amount.value`) are converted to minor units through the same
//! [`sdkwork_payment_providers::major_decimal_to_minor`] boundary the adapter
//! query path uses, so a provider amount is rescaled exactly once.

use sdkwork_payment_providers::major_decimal_to_minor;
use serde_json::Value;

/// Amount facts extracted from a provider notification payload.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct NotifiedWebhookAmount {
    /// Notification amount in smallest currency units (cents).
    pub minor: i64,
    /// Normalized notification currency. `None` means the provider payload
    /// omitted a required currency fact (Stripe/PayPal), not permission to skip
    /// currency validation. Alipay/WeChat derive their protocol-fixed `CNY`.
    pub currency: Option<String>,
}

/// Extracts the charge amount a provider payment notification carries, or
/// `None` when the payload shape carries no recognizable amount.
///
/// Both the async-notification shape (WeChat decrypted under
/// `resource_plaintext`, Stripe under `data.object`, PayPal under
/// `resource`) and the direct query-response shape (top-level fields, used
/// by PSP status queries) are accepted so the same check covers settlement
/// from either source.
pub fn extract_notified_payment_amount(
    provider_code: &str,
    payload: &Value,
) -> Option<NotifiedWebhookAmount> {
    match provider_code {
        "alipay" => json_string(payload, &["total_amount"])
            .and_then(|value| major_decimal_to_minor(&value))
            .map(|minor| NotifiedWebhookAmount {
                minor,
                currency: Some("CNY".to_owned()),
            }),
        "wechat_pay" => {
            let plaintext = payload.get("resource_plaintext");
            let total = plaintext
                .and_then(|candidate| candidate.pointer("/amount/total"))
                .or_else(|| payload.pointer("/amount/total"))
                .and_then(Value::as_i64)?;
            Some(NotifiedWebhookAmount {
                minor: total,
                currency: Some("CNY".to_owned()),
            })
        }
        "stripe" => {
            let object = payload.pointer("/data/object").unwrap_or(payload);
            let amount = object.get("amount").and_then(Value::as_i64)?;
            let currency = object
                .get("currency")
                .and_then(Value::as_str)
                .map(|value| value.trim().to_ascii_uppercase())
                .filter(|value| !value.is_empty());
            Some(NotifiedWebhookAmount {
                minor: amount,
                currency,
            })
        }
        "paypal" => {
            // Capture/refund events embed the amount on the resource; order
            // query responses nest it under the first purchase unit (with or
            // without the event envelope's `resource` wrapper); capture GET
            // responses carry it at the top level. PayPal amounts are
            // major-unit decimal strings.
            let resource = payload.get("resource");
            let amount = resource
                .and_then(|candidate| candidate.get("amount"))
                .or_else(|| payload.pointer("/resource/purchase_units/0/amount"))
                .or_else(|| payload.pointer("/purchase_units/0/amount"))
                .or_else(|| payload.get("amount"))?;
            let value = amount.get("value").and_then(Value::as_str)?;
            let minor = major_decimal_to_minor(value)?;
            let currency = amount
                .get("currency_code")
                .and_then(Value::as_str)
                .map(|value| value.trim().to_ascii_uppercase())
                .filter(|value| !value.is_empty());
            Some(NotifiedWebhookAmount { minor, currency })
        }
        // Adyen standard webhooks carry the notified amount as an integer in
        // minor units plus the ISO currency. The adapter's normalize layer
        // returns the NotificationRequestItem itself (top-level `amount`);
        // the raw envelope (`notificationItems[0].NotificationRequestItem`)
        // is accepted as well.
        "adyen" => {
            let item = payload
                .pointer("/notificationItems/0/NotificationRequestItem")
                .unwrap_or(payload);
            let amount = item.get("amount")?;
            let minor = amount.get("value").and_then(Value::as_i64)?;
            let currency = amount
                .get("currency")
                .and_then(Value::as_str)
                .map(|value| value.trim().to_ascii_uppercase())
                .filter(|value| !value.is_empty());
            Some(NotifiedWebhookAmount { minor, currency })
        }
        _ => None,
    }
}

/// Extracts the amount facts from the server-built convergence payload
/// (`{"amount": <minor integer>, "currency": "<ISO 4217>"}`).
///
/// The payment compensation sweep constructs this payload from the persisted
/// attempt when it re-enters settlement for an already-succeeded attempt whose
/// order never recorded success. It is not provider input and has no
/// provider-specific envelope, so the normal provider extractors cannot read
/// it. The returned facts are still validated against the stored attempt by
/// the same settlement-integrity check as provider notifications.
pub fn extract_internal_converged_payment_amount(payload: &Value) -> Option<NotifiedWebhookAmount> {
    let minor = payload.get("amount").and_then(Value::as_i64)?;
    let currency = payload
        .get("currency")
        .and_then(Value::as_str)
        .map(|value| value.trim().to_ascii_uppercase())
        .filter(|value| !value.is_empty());
    Some(NotifiedWebhookAmount { minor, currency })
}

/// Parses a refund notification amount into smallest units. WeChat
/// (`refund_fee`/`refund_amount`) and Stripe (`amount`) travel as minor-unit
/// integers; Alipay's async `refund_fee` travels as a major-unit decimal
/// string, mirroring its payment `total_amount` field.
pub(crate) fn parse_notified_refund_minor(value: &str) -> Option<i64> {
    let value = value.trim();
    if value.contains('.') {
        major_decimal_to_minor(value)
    } else if !value.is_empty() && value.chars().all(|c| c.is_ascii_digit()) {
        value.parse().ok()
    } else {
        None
    }
}

fn json_string(value: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| match value.get(*key) {
        Some(Value::String(value)) => Some(value.clone()),
        Some(Value::Number(value)) => Some(value.to_string()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn alipay_total_amount_parses_as_major_decimal() {
        let amount = extract_notified_payment_amount(
            "alipay",
            &json!({ "total_amount": "88.88", "trade_status": "TRADE_SUCCESS" }),
        )
        .expect("alipay notify carries total_amount");
        assert_eq!(8888, amount.minor);
        assert_eq!(Some("CNY".to_owned()), amount.currency);
    }

    #[test]
    fn alipay_whole_yuan_amount_has_zero_fraction() {
        let amount = extract_notified_payment_amount("alipay", &json!({ "total_amount": "100" }))
            .expect("integer yuan string parses");
        assert_eq!(10000, amount.minor);
    }

    #[test]
    fn wechat_amount_comes_from_decrypted_resource() {
        let amount = extract_notified_payment_amount(
            "wechat_pay",
            &json!({
                "event_type": "TRANSACTION.SUCCESS",
                "resource_plaintext": { "amount": { "total": 8888, "payer_total": 8888 } },
            }),
        )
        .expect("wechat notify carries resource amount");
        assert_eq!(8888, amount.minor);
        assert_eq!(Some("CNY".to_owned()), amount.currency);
    }

    #[test]
    fn wechat_query_response_amount_is_top_level() {
        let amount = extract_notified_payment_amount(
            "wechat_pay",
            &json!({ "out_trade_no": "t-1", "amount": { "total": 500 } }),
        )
        .expect("query response carries amount");
        assert_eq!(500, amount.minor);
        assert_eq!(Some("CNY".to_owned()), amount.currency);
    }

    #[test]
    fn stripe_amount_and_currency_come_from_event_object() {
        let amount = extract_notified_payment_amount(
            "stripe",
            &json!({
                "type": "payment_intent.succeeded",
                "data": { "object": { "amount": 950, "currency": "usd" } },
            }),
        )
        .expect("stripe event carries object amount");
        assert_eq!(950, amount.minor);
        assert_eq!(Some("USD".to_owned()), amount.currency);
    }

    #[test]
    fn stripe_query_object_is_accepted_top_level() {
        let amount = extract_notified_payment_amount(
            "stripe",
            &json!({ "id": "pi_1", "amount": 1200, "currency": "EUR" }),
        )
        .expect("query object carries amount");
        assert_eq!(1200, amount.minor);
        assert_eq!(Some("EUR".to_owned()), amount.currency);
    }

    #[test]
    fn paypal_amount_and_currency_come_from_the_capture_resource() {
        let amount = extract_notified_payment_amount(
            "paypal",
            &json!({
                "id": "WH-1",
                "event_type": "PAYMENT.CAPTURE.COMPLETED",
                "resource": {
                    "custom_id": "trade-1",
                    "amount": { "value": "10.50", "currency_code": "USD" },
                },
            }),
        )
        .expect("paypal capture event carries resource amount");
        assert_eq!(1050, amount.minor);
        assert_eq!(Some("USD".to_owned()), amount.currency);

        // Order query responses nest the amount under the purchase unit.
        let order_amount = extract_notified_payment_amount(
            "paypal",
            &json!({
                "id": "5O190127TN364715T",
                "status": "COMPLETED",
                "purchase_units": [{
                    "amount": { "value": "88.88", "currency_code": "USD" },
                }],
            }),
        )
        .expect("paypal order response carries purchase-unit amount");
        assert_eq!(8888, order_amount.minor);
    }

    #[test]
    fn unknown_provider_and_shapeless_payloads_yield_none() {
        assert_eq!(
            None,
            extract_notified_payment_amount("sandbox", &json!({ "amount": 100 }))
        );
        assert_eq!(
            None,
            extract_notified_payment_amount("stripe", &json!({ "type": "payout.paid" }))
        );
        assert_eq!(
            None,
            extract_notified_payment_amount("alipay", &json!({ "trade_status": "TRADE_SUCCESS" }))
        );
    }

    #[test]
    fn malformed_decimal_amounts_are_rejected_not_misparsed() {
        assert_eq!(None, major_decimal_to_minor("88.888"));
        assert_eq!(None, major_decimal_to_minor("-1.00"));
        assert_eq!(None, major_decimal_to_minor(""));
        assert_eq!(None, major_decimal_to_minor("abc"));
        assert_eq!(Some(0), major_decimal_to_minor("0.00"));
    }

    #[test]
    fn refund_amount_parses_minor_integers_and_alipay_decimals() {
        assert_eq!(Some(880), parse_notified_refund_minor("880"));
        assert_eq!(Some(8888), parse_notified_refund_minor("88.88"));
        assert_eq!(None, parse_notified_refund_minor("88.888"));
        assert_eq!(None, parse_notified_refund_minor("x"));
        assert_eq!(None, parse_notified_refund_minor(""));
    }

    #[test]
    fn internal_converged_amount_uses_canonical_payload_for_any_provider() {
        // The compensation sweep builds one canonical payload from the stored
        // attempt; it has no provider envelope for the provider-specific
        // extractors to read.
        let amount = extract_internal_converged_payment_amount(&json!({
            "amount": 9900,
            "currency": "cny",
            "source": "payment-convergence"
        }))
        .expect("canonical convergence payload carries amount and currency");
        assert_eq!(9900, amount.minor);
        assert_eq!(Some("CNY".to_owned()), amount.currency);
        // Missing facts reject rather than skipping the attempt-amount check.
        assert_eq!(
            None,
            extract_internal_converged_payment_amount(&json!({ "source": "payment-convergence" }))
        );
    assert_eq!(
        Some(9900),
        extract_internal_converged_payment_amount(&json!({ "amount": 9900 }))
            .map(|value| value.minor)
    );
}

    #[test]
    fn adyen_notification_amount_is_minor_units_with_currency() {
        let raw = json!({
            "notificationItems": [{
                "NotificationRequestItem": {
                    "amount": { "value": 1250, "currency": "EUR" }
                }
            }]
        });
        let facts = extract_notified_payment_amount("adyen", &raw).expect("adyen amount");
        assert_eq!(facts.minor, 1250);
        assert_eq!(facts.currency.as_deref(), Some("EUR"));

        // The adapter's normalized payload puts the NotificationRequestItem
        // itself at the top level.
        let flat = json!({ "amount": { "value": 500, "currency": "USD" } });
        let facts = extract_notified_payment_amount("adyen", &flat).expect("flat adyen amount");
        assert_eq!(facts.minor, 500);
        assert_eq!(facts.currency.as_deref(), Some("USD"));

        assert!(extract_notified_payment_amount("adyen", &json!({})).is_none());
    }
}
