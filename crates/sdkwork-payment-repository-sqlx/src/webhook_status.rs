//! Maps provider webhook payment statuses to commerce persistence wire values.

pub fn map_provider_payment_status(provider_code: &str, raw_status: &str) -> Option<&'static str> {
    let status = raw_status.trim().to_ascii_lowercase();
    match provider_code.trim().to_ascii_lowercase().as_str() {
        "stripe" => match status.as_str() {
            "succeeded" => Some("succeeded"),
            "canceled" | "cancelled" => Some("canceled"),
            "requires_payment_method"
            | "requires_confirmation"
            | "requires_action"
            | "processing"
            | "requires_capture" => Some("pending"),
            "payment_failed" => Some("failed"),
            _ => None,
        },
        "alipay" => match status.as_str() {
            "trade_success" | "trade_finished" => Some("succeeded"),
            "trade_closed" => Some("canceled"),
            "wait_buyer_pay" => Some("pending"),
            _ => None,
        },
        "wechat_pay" | "wechat-pay" => match status.as_str() {
            "success" => Some("succeeded"),
            // A WeChat REFUND trade state means the capture itself succeeded
            // and a refund (full or partial) exists. Refund completeness is
            // tracked on `commerce_refund` rows by the refund webhook family —
            // never on the attempt status, which would mark partially refunded
            // payments as fully refunded (and today also violates the attempt
            // status CHECK constraint, crashing webhook ingestion).
            "refund" => None,
            "revoked" => Some("canceled"),
            "closed" | "payerror" => Some("canceled"),
            "notpay" | "userpaying" => Some("pending"),
            _ => None,
        },
        // PayPal order/capture status vocabulary (the normalize layer maps
        // event types onto these before persistence). REFUND events never
        // reach the payment mapping: the normalize layer emits `None` for
        // them, mirroring the WeChat `REFUND` rule.
        "paypal" => match status.as_str() {
            "completed" => Some("succeeded"),
            "voided" => Some("canceled"),
            "declined" => Some("failed"),
            "created" | "saved" | "approved" | "pending" => Some("pending"),
            _ => None,
        },
        // Adyen standard webhook statuses produced by the Adyen adapter's
        // normalize layer (AUTHORISATION/CAPTURE/CANCELLATION events).
        "adyen" => match status.as_str() {
            "authorised" | "captured" | "settled" => Some("succeeded"),
            "refused" | "failed" | "error" | "capture_failed" | "cancellation_failed" => {
                Some("failed")
            }
            "cancelled" | "canceled" => Some("canceled"),
            "pending" | "received" => Some("pending"),
            _ => None,
        },
        // The sandbox provider mirrors WeChat-style statuses so local
        // development can simulate a PSP payment-success webhook end to end.
        "sandbox" => match status.as_str() {
            "succeeded" | "success" | "paid" => Some("succeeded"),
            "pending" | "created" | "processing" => Some("pending"),
            "failed" | "cancelled" | "canceled" => Some("canceled"),
            _ => None,
        },
        _ => None,
    }
}

/// Maps provider webhook refund statuses to commerce persistence wire
/// values. Refund notifications are a distinct event family from payment
/// notifications: WeChat refund resources carry `refund_status`, Stripe
/// `charge.refunded` carries the refund object status, and Alipay refund
/// async notifications carry their own status field.
pub fn map_provider_refund_status(provider_code: &str, raw_status: &str) -> Option<&'static str> {
    let status = raw_status.trim().to_ascii_lowercase();
    match provider_code.trim().to_ascii_lowercase().as_str() {
        "wechat_pay" | "wechat-pay" => match status.as_str() {
            "success" | "succeeded" => Some("succeeded"),
            // `abnormal` (refund exception) is NOT terminal: the money did not
            // land, WeChat rejects a retry on the same out_refund_no, and the
            // operator must keep seeing the limbo state. Keep it non-terminal
            // like the provider query path (`provider_refund_submission_state`)
            // so the compensation loop keeps watching the refund.
            "processing" | "process" | "abnormal" => Some("processing"),
            "closed" | "failed" | "fail" => Some("failed"),
            _ => None,
        },
        "stripe" => match status.as_str() {
            "succeeded" => Some("succeeded"),
            "pending" | "processing" => Some("processing"),
            "failed" | "canceled" | "cancelled" => Some("failed"),
            _ => None,
        },
        "alipay" => match status.as_str() {
            "refund_success" | "refund_succeeded" | "succeeded" | "success" => Some("succeeded"),
            "refund_failed" | "refund_fail" | "failed" | "fail" => Some("failed"),
            "refund_processing" | "processing" | "pending" => Some("processing"),
            _ => None,
        },
        // PayPal refund objects (PAYMENT.CAPTURE.REFUNDED family, refund
        // query responses) plus the capture-state fallback statuses.
        "paypal" => match status.as_str() {
            "completed" | "refunded" => Some("succeeded"),
            "created" | "pending" | "processing" | "partially_refunded" => Some("processing"),
            // PayPal refund objects also end as DENIED / EXPIRED (terminal
            // failures); they must not stay processing forever.
            "failed" | "cancelled" | "canceled" | "declined" | "denied" | "expired" | "voided" => {
                Some("failed")
            }
            _ => None,
        },
        // Adyen refund events (the adapter's normalize layer emits
        // refund_succeeded/refund_failed from the REFUND event's success flag).
        "adyen" => match status.as_str() {
            "refund_succeeded" | "refunded" | "succeeded" => Some("succeeded"),
            "refund_failed" | "failed" | "cancelled" | "canceled" | "refused" => Some("failed"),
            "refund_processing" | "processing" | "pending" | "received" => Some("processing"),
            _ => None,
        },
        // The sandbox provider mirrors WeChat-style refund statuses so local
        // development can simulate a PSP refund-success webhook end to end.
        "sandbox" => match status.as_str() {
            "succeeded" | "success" | "refunded" => Some("succeeded"),
            "processing" | "pending" | "created" => Some("processing"),
            "failed" | "cancelled" | "canceled" | "closed" | "abnormal" => Some("failed"),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_wechat_refund_success() {
        assert_eq!(
            map_provider_refund_status("wechat_pay", "SUCCESS"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("wechat_pay", "succeeded"),
            Some("succeeded")
        );
    }

    #[test]
    fn maps_wechat_refund_closed_to_failed_and_abnormal_to_processing() {
        assert_eq!(
            map_provider_refund_status("wechat_pay", "CLOSED"),
            Some("failed")
        );
        assert_eq!(
            map_provider_refund_status("wechat_pay", "ABNORMAL"),
            Some("processing")
        );
    }

    #[test]
    fn maps_stripe_refund_statuses() {
        assert_eq!(
            map_provider_refund_status("stripe", "succeeded"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("stripe", "pending"),
            Some("processing")
        );
        assert_eq!(
            map_provider_refund_status("stripe", "failed"),
            Some("failed")
        );
    }

    #[test]
    fn maps_alipay_refund_statuses() {
        assert_eq!(
            map_provider_refund_status("alipay", "refund_success"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("alipay", "refund_failed"),
            Some("failed")
        );
        assert_eq!(
            map_provider_refund_status("alipay", "REFUND_FAIL"),
            Some("failed")
        );
        assert_eq!(
            map_provider_refund_status("alipay", "REFUND_PROCESSING"),
            Some("processing")
        );
    }

    #[test]
    fn maps_sandbox_refund_statuses() {
        assert_eq!(
            map_provider_refund_status("sandbox", "SUCCESS"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("sandbox", "CLOSED"),
            Some("failed")
        );
    }

    #[test]
    fn maps_adyen_payment_and_refund_statuses() {
        assert_eq!(
            map_provider_payment_status("adyen", "authorised"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_payment_status("adyen", "captured"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_payment_status("adyen", "refused"),
            Some("failed")
        );
        assert_eq!(
            map_provider_payment_status("adyen", "cancelled"),
            Some("canceled")
        );
        // Refund vocabulary never leaks into the payment status mapping.
        assert_eq!(map_provider_payment_status("adyen", "refund_succeeded"), None);

        assert_eq!(
            map_provider_refund_status("adyen", "refund_succeeded"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("adyen", "refund_failed"),
            Some("failed")
        );
        assert_eq!(
            map_provider_refund_status("adyen", "refund_processing"),
            Some("processing")
        );
        assert_eq!(map_provider_refund_status("adyen", "authorised"), None);
    }

    #[test]
    fn maps_paypal_refund_terminal_failures() {
        for status in ["DENIED", "EXPIRED", "FAILED", "CANCELLED", "VOIDED"] {
            assert_eq!(
                map_provider_refund_status("paypal", status),
                Some("failed"),
                "{status} must be a terminal refund failure"
            );
        }
        assert_eq!(
            map_provider_refund_status("paypal", "COMPLETED"),
            Some("succeeded")
        );
        assert_eq!(
            map_provider_refund_status("paypal", "PENDING"),
            Some("processing")
        );
    }

    #[test]
    fn maps_unknown_refund_statuses_to_none() {
        assert_eq!(map_provider_refund_status("wechat_pay", "UNKNOWN"), None);
        assert_eq!(map_provider_refund_status("stripe", "whatever"), None);
        assert_eq!(
            map_provider_refund_status("unknown_provider", "succeeded"),
            None
        );
    }

    #[test]
    fn maps_stripe_succeeded() {
        assert_eq!(
            map_provider_payment_status("stripe", "succeeded"),
            Some("succeeded")
        );
    }

    #[test]
    fn maps_alipay_trade_success() {
        assert_eq!(
            map_provider_payment_status("alipay", "TRADE_SUCCESS"),
            Some("succeeded")
        );
    }

    #[test]
    fn maps_wechat_success() {
        assert_eq!(
            map_provider_payment_status("wechat_pay", "SUCCESS"),
            Some("succeeded")
        );
    }

    #[test]
    fn maps_wechat_refund_to_no_payment_status_change() {
        // Refund completeness lives on commerce_refund rows: writing a
        // refund-derived status onto the attempt would mark partially
        // refunded payments as fully refunded and violates the status CHECK.
        assert_eq!(map_provider_payment_status("wechat_pay", "REFUND"), None);
    }

    #[test]
    fn maps_wechat_revoked_to_canceled() {
        assert_eq!(
            map_provider_payment_status("wechat_pay", "REVOKED"),
            Some("canceled")
        );
    }
}
