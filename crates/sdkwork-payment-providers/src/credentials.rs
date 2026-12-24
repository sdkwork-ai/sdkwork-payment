use crate::notify_url::{
    build_order_payment_webhook_url, build_provider_notify_urls, provider_supports_refund_notify,
    NotifyFamily, ProviderNotifyUrls,
};
use crate::registry::{
    AdyenRegistryConfig, AlipayRegistryConfig, PayPalRegistryConfig, WeChatPayRegistryConfig,
};
use crate::stripe::StripePaymentProviderConfig;
use crate::wechat_pay::WeChatPaySignVerifyMode;

/// Resolves a legacy `secret_ref` pointer to a runtime secret.
///
/// New provider credentials are database-backed and bypass this compatibility path.
pub fn resolve_secret_ref(secret_ref: &str) -> Option<String> {
    if secret_ref.starts_with("database:") {
        return None;
    }
    env_required(secret_ref)
}

/// Tenant-scoped provider account binding (from `commerce_payment_provider_account`).
#[derive(Clone, Eq, PartialEq)]
pub struct ProviderAccountBinding {
    pub provider_code: String,
    pub merchant_id: Option<String>,
    pub environment: String,
    pub secret_ref: String,
    pub webhook_secret_ref: Option<String>,
    pub certificate_ref: Option<String>,
    pub primary_secret: Option<String>,
    pub webhook_secret: Option<String>,
    pub certificate: Option<String>,
    pub metadata: serde_json::Value,
}

#[derive(Clone)]
pub struct ProviderCredentialBundle {
    pub stripe: Option<StripePaymentProviderConfig>,
    pub alipay: Option<AlipayRegistryConfig>,
    pub wechat_pay: Option<WeChatPayRegistryConfig>,
    pub paypal: Option<PayPalRegistryConfig>,
    pub adyen: Option<AdyenRegistryConfig>,
    pub webhook_base_url: Option<String>,
    /// Test-only registry override. When present, account-specific credential
    /// resolution keeps the mock adapters instead of constructing real PSP
    /// clients from the seeded credential metadata.
    #[cfg(any(test, feature = "test-support"))]
    pub test_support_registry: Option<crate::registry::PaymentProviderRegistry>,
}

impl ProviderCredentialBundle {
    pub fn from_env() -> Self {
        Self {
            stripe: load_stripe(),
            alipay: load_alipay(),
            wechat_pay: load_wechat_pay(),
            paypal: load_paypal(),
            adyen: load_adyen(),
            webhook_base_url: load_webhook_base_url(),
            #[cfg(any(test, feature = "test-support"))]
            test_support_registry: None,
        }
    }

    /// Deployment-level payment notify URL (`ORDER_PAYMENT_WEBHOOK_BASE_URL`).
    pub fn provider_notify_url(&self, provider_code: &str) -> Option<String> {
        let base = self.webhook_base_url.as_deref()?;
        Some(build_order_payment_webhook_url(base, provider_code))
    }

    /// Deployment-level notify URL pair for `provider_code`.
    pub fn provider_notify_urls(&self, provider_code: &str) -> Option<ProviderNotifyUrls> {
        let base = self.webhook_base_url.as_deref()?;
        Some(build_provider_notify_urls(base, provider_code))
    }

    /// Refund notify URL for `provider_code`, or `None` when the channel does
    /// not accept an async refund callback (see
    /// [`provider_supports_refund_notify`]).
    ///
    /// Channels without refund-notify support still resolve well-formed URLs
    /// from the same base; refusing here keeps "we sent a refund notify URL
    /// nobody will ever call" from looking like configuration.
    pub fn provider_refund_notify_url(&self, provider_code: &str) -> Option<String> {
        if !provider_supports_refund_notify(provider_code) {
            return None;
        }
        let base = self.webhook_base_url.as_deref()?;
        Some(crate::notify_url::build_provider_notify_url(
            base,
            provider_code,
            NotifyFamily::Refund,
        ))
    }

    /// Merges tenant-scoped `commerce_payment_provider_account` credentials.
    ///
    /// Account rows override env defaults for the matching `provider_code` when secrets resolve.
    pub fn with_provider_account(mut self, account: &ProviderAccountBinding) -> Self {
        let provider_code = crate::adapter::normalize_provider_code(&account.provider_code);
        match provider_code.as_str() {
            "stripe" => merge_stripe_account(&mut self, account),
            "alipay" => merge_alipay_account(&mut self, account),
            "wechat_pay" => merge_wechat_account(&mut self, account),
            "paypal" => merge_paypal_account(&mut self, account),
            "adyen" => merge_adyen_account(&mut self, account),
            _ => {}
        }
        self
    }
}

fn load_stripe() -> Option<StripePaymentProviderConfig> {
    let secret_key = env_required("STRIPE_SECRET_KEY")?;
    Some(StripePaymentProviderConfig {
        secret_key,
        webhook_secret: env_optional("STRIPE_WEBHOOK_SECRET"),
        publishable_key: env_optional("STRIPE_PUBLISHABLE_KEY"),
    })
}

fn load_alipay() -> Option<AlipayRegistryConfig> {
    Some(AlipayRegistryConfig {
        app_id: env_required("ALIPAY_APP_ID")?,
        private_key_pem: env_required("ALIPAY_PRIVATE_KEY_PEM")?,
        alipay_public_key_pem: env_required("ALIPAY_PUBLIC_KEY_PEM")?,
        notify_url: env_optional("ALIPAY_NOTIFY_URL"),
        return_url: env_optional("ALIPAY_RETURN_URL"),
        sandbox: env_optional("ALIPAY_SANDBOX")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false),
    })
}

fn load_wechat_pay() -> Option<WeChatPayRegistryConfig> {
    let sign_verify_mode = std::env::var("WECHAT_PAY_SIGN_VERIFY_MODE")
        .ok()
        .and_then(|mode| WeChatPaySignVerifyMode::parse(&mode))
        .unwrap_or_default();
    let verification_serial_no = match sign_verify_mode {
        WeChatPaySignVerifyMode::WeChatPayPublicKey => env_optional("WECHAT_PAY_PUBLIC_KEY_ID"),
        WeChatPaySignVerifyMode::PlatformCertificate => {
            env_optional("WECHAT_PAY_PLATFORM_CERT_SERIAL_NO")
        }
    };
    Some(WeChatPayRegistryConfig {
        app_id: env_required("WECHAT_PAY_APP_ID")?,
        mch_id: env_required("WECHAT_PAY_MCH_ID")?,
        merchant_serial_no: env_required("WECHAT_PAY_MERCHANT_SERIAL_NO")?,
        merchant_private_key_pem: env_required("WECHAT_PAY_PRIVATE_KEY_PEM")?,
        api_v3_key: env_required("WECHAT_PAY_API_V3_KEY")?,
        notify_url: env_optional("WECHAT_PAY_NOTIFY_URL"),
        sign_verify_mode,
        verification_key_pem: env_optional("WECHAT_PAY_PLATFORM_PUBLIC_KEY_PEM"),
        verification_serial_no,
    })
}

fn load_paypal() -> Option<PayPalRegistryConfig> {
    Some(PayPalRegistryConfig {
        client_id: env_required("PAYPAL_CLIENT_ID")?,
        client_secret: env_required("PAYPAL_CLIENT_SECRET")?,
        webhook_id: env_optional("PAYPAL_WEBHOOK_ID"),
        sandbox: env_optional("PAYPAL_SANDBOX")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false),
    })
}

fn load_adyen() -> Option<AdyenRegistryConfig> {
    Some(AdyenRegistryConfig {
        api_key: env_required("ADYEN_API_KEY")?,
        merchant_account: env_required("ADYEN_MERCHANT_ACCOUNT")?,
        hmac_webhook_secret: env_optional("ADYEN_HMAC_WEBHOOK_SECRET"),
        return_url: env_optional("ADYEN_RETURN_URL"),
        sandbox: env_optional("ADYEN_SANDBOX")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false),
    })
}

fn env_required(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_optional(key: &str) -> Option<String> {
    env_required(key)
}

fn load_webhook_base_url() -> Option<String> {
    env_optional("ORDER_PAYMENT_WEBHOOK_BASE_URL")
}

pub struct EnvPaymentCredentialResolver;

impl EnvPaymentCredentialResolver {
    pub fn load() -> ProviderCredentialBundle {
        ProviderCredentialBundle::from_env()
    }
}

fn merge_stripe_account(bundle: &mut ProviderCredentialBundle, account: &ProviderAccountBinding) {
    let Some(secret_key) = account
        .primary_secret
        .clone()
        .or_else(|| resolve_secret_ref(&account.secret_ref))
    else {
        return;
    };
    bundle.stripe = Some(StripePaymentProviderConfig {
        secret_key,
        webhook_secret: account.webhook_secret.clone().or_else(|| {
            account
                .webhook_secret_ref
                .as_ref()
                .and_then(|value| resolve_secret_ref(value))
        }),
        publishable_key: metadata_string(&account.metadata, "publishableKey"),
    });
}

fn merge_alipay_account(bundle: &mut ProviderCredentialBundle, account: &ProviderAccountBinding) {
    let app_id = account
        .merchant_id
        .clone()
        .or_else(|| metadata_string(&account.metadata, "appId"));
    let Some(app_id) = app_id.filter(|value| !value.trim().is_empty()) else {
        return;
    };
    let Some(private_key_pem) = account
        .primary_secret
        .clone()
        .or_else(|| resolve_secret_ref(&account.secret_ref))
    else {
        return;
    };
    let Some(alipay_public_key_pem) = account.certificate.clone().or_else(|| {
        account
            .certificate_ref
            .as_ref()
            .and_then(|value| resolve_secret_ref(value))
    }) else {
        return;
    };
    bundle.alipay = Some(AlipayRegistryConfig {
        app_id,
        private_key_pem,
        alipay_public_key_pem,
        notify_url: metadata_string(&account.metadata, "notifyUrl"),
        return_url: metadata_string(&account.metadata, "returnUrl"),
        sandbox: account.environment.eq_ignore_ascii_case("sandbox"),
    });
}

fn merge_wechat_account(bundle: &mut ProviderCredentialBundle, account: &ProviderAccountBinding) {
    let Some(app_id) = metadata_string(&account.metadata, "appId") else {
        return;
    };
    let Some(mch_id) = account
        .merchant_id
        .clone()
        .filter(|value| !value.trim().is_empty())
    else {
        return;
    };
    let Some(merchant_serial_no) = metadata_string(&account.metadata, "merchantSerialNo") else {
        return;
    };
    let Some(merchant_private_key_pem) = account
        .primary_secret
        .clone()
        .or_else(|| resolve_secret_ref(&account.secret_ref))
    else {
        return;
    };
    let Some(api_v3_key) = account.webhook_secret.clone().or_else(|| {
        account
            .webhook_secret_ref
            .as_ref()
            .and_then(|value| resolve_secret_ref(value))
    }) else {
        return;
    };
    let verification_key_pem = account.certificate.clone().or_else(|| {
        account
            .certificate_ref
            .as_ref()
            .and_then(|value| resolve_secret_ref(value))
    });
    // 验签模式：显式配置时严格解析（非法值跳过该账户注册），未配置按官方
    // 推荐默认微信支付公钥模式（与既有"证书槽即验签公钥"行为兼容）。
    let sign_verify_mode = match metadata_string(&account.metadata, "signVerifyMode") {
        Some(raw) => match WeChatPaySignVerifyMode::parse(&raw) {
            Some(mode) => mode,
            None => return,
        },
        None => WeChatPaySignVerifyMode::WeChatPayPublicKey,
    };
    let verification_serial_no = match sign_verify_mode {
        WeChatPaySignVerifyMode::WeChatPayPublicKey => {
            metadata_string(&account.metadata, "wechatpayPublicKeyId")
        }
        WeChatPaySignVerifyMode::PlatformCertificate => {
            metadata_string(&account.metadata, "platformCertificateSerialNo")
        }
    };
    bundle.wechat_pay = Some(WeChatPayRegistryConfig {
        app_id,
        mch_id,
        merchant_serial_no,
        merchant_private_key_pem,
        api_v3_key,
        notify_url: metadata_string(&account.metadata, "notifyUrl"),
        sign_verify_mode,
        verification_key_pem,
        verification_serial_no,
    });
}

/// PayPal account binding: the client id rides `merchant_id` (or
/// `metadata.clientId`), the client secret is the primary secret, and the
/// webhook id occupies the webhook-secret slot. Unlike WeChat, the webhook
/// id is an account identifier rather than a verification key — but it is
/// still never fabricated by dev credential generation, so webhook
/// verification fails closed until the operator installs the real value.
fn merge_paypal_account(bundle: &mut ProviderCredentialBundle, account: &ProviderAccountBinding) {
    let Some(client_id) = account
        .merchant_id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| metadata_string(&account.metadata, "clientId"))
    else {
        return;
    };
    let Some(client_secret) = account
        .primary_secret
        .clone()
        .or_else(|| resolve_secret_ref(&account.secret_ref))
    else {
        return;
    };
    bundle.paypal = Some(PayPalRegistryConfig {
        client_id,
        client_secret,
        webhook_id: account.webhook_secret.clone().or_else(|| {
            account
                .webhook_secret_ref
                .as_ref()
                .and_then(|value| resolve_secret_ref(value))
        }),
        sandbox: account.environment.eq_ignore_ascii_case("sandbox"),
    });
}

fn merge_adyen_account(bundle: &mut ProviderCredentialBundle, account: &ProviderAccountBinding) {
    let Some(api_key) = account
        .primary_secret
        .clone()
        .or_else(|| resolve_secret_ref(&account.secret_ref))
    else {
        return;
    };
    let Some(merchant_account) = account
        .merchant_id
        .clone()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| metadata_string(&account.metadata, "merchantAccount"))
    else {
        return;
    };
    bundle.adyen = Some(AdyenRegistryConfig {
        api_key,
        merchant_account,
        hmac_webhook_secret: account.webhook_secret.clone().or_else(|| {
            account
                .webhook_secret_ref
                .as_ref()
                .and_then(|value| resolve_secret_ref(value))
        }),
        return_url: metadata_string(&account.metadata, "returnUrl"),
        sandbox: account.environment.eq_ignore_ascii_case("sandbox"),
    });
}

fn metadata_string(metadata: &serde_json::Value, key: &str) -> Option<String> {
    metadata
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wechat_account_uses_database_values_including_notify_url() {
        let bundle = ProviderCredentialBundle {
            stripe: None,
            alipay: None,
            wechat_pay: None,
            paypal: None,
            adyen: None,
            webhook_base_url: None,
            test_support_registry: None,
        };
        let account = ProviderAccountBinding {
            provider_code: "wechat_pay".to_owned(),
            merchant_id: Some("1900977762".to_owned()),
            environment: "production".to_owned(),
            secret_ref: "database:primary_secret".to_owned(),
            webhook_secret_ref: Some("database:webhook_secret".to_owned()),
            certificate_ref: Some("database:certificate".to_owned()),
            primary_secret: Some("merchant-private-key".to_owned()),
            webhook_secret: Some("12345678901234567890123456789012".to_owned()),
            certificate: Some("platform-certificate".to_owned()),
            metadata: serde_json::json!({
                "appId": "wx-app-id",
                "merchantSerialNo": "merchant-serial",
                "notifyUrl": "https://pay.example.com/app/v3/api/orders/payments/webhooks/wechat_pay"
            }),
        };

        let resolved = bundle.with_provider_account(&account);
        let wechat = resolved.wechat_pay.expect("WeChat database credentials");
        assert_eq!(wechat.mch_id, "1900977762");
        assert_eq!(
            wechat.notify_url.as_deref(),
            Some("https://pay.example.com/app/v3/api/orders/payments/webhooks/wechat_pay")
        );
    }

    fn empty_bundle() -> ProviderCredentialBundle {
        ProviderCredentialBundle {
            stripe: None,
            alipay: None,
            wechat_pay: None,
            paypal: None,
            adyen: None,
            webhook_base_url: None,
            test_support_registry: None,
        }
    }

    fn account_binding(provider_code: &str) -> ProviderAccountBinding {
        ProviderAccountBinding {
            provider_code: provider_code.to_owned(),
            merchant_id: None,
            environment: "production".to_owned(),
            secret_ref: "database:primary_secret".to_owned(),
            webhook_secret_ref: None,
            certificate_ref: None,
            primary_secret: None,
            webhook_secret: None,
            certificate: None,
            metadata: serde_json::json!({}),
        }
    }

    #[test]
    fn stripe_account_binding_uses_primary_secret_and_metadata_publishable_key() {
        let mut account = account_binding(" Stripe ");
        account.primary_secret = Some("sk_test_account".to_owned());
        account.webhook_secret = Some("whsec_account".to_owned());
        account.metadata = serde_json::json!({"publishableKey": "pk_test_account"});
        let resolved = empty_bundle().with_provider_account(&account);
        let stripe = resolved.stripe.expect("Stripe database credentials");
        assert_eq!(stripe.secret_key, "sk_test_account");
        assert_eq!(stripe.webhook_secret.as_deref(), Some("whsec_account"));
        assert_eq!(stripe.publishable_key.as_deref(), Some("pk_test_account"));

        // Without a resolvable primary secret the env default stays untouched.
        let mut secretless = account_binding("stripe");
        secretless.secret_ref = "database:primary_secret".to_owned();
        assert!(empty_bundle().with_provider_account(&secretless).stripe.is_none());
    }

    #[test]
    fn paypal_account_binding_uses_webhook_secret_slot_and_sandbox_environment() {
        let mut account = account_binding("paypal");
        account.environment = "sandbox".to_owned();
        account.merchant_id = Some("paypal-client-id".to_owned());
        account.primary_secret = Some("paypal-client-secret".to_owned());
        account.webhook_secret = Some("WH-webhook-id".to_owned());
        let resolved = empty_bundle().with_provider_account(&account);
        let paypal = resolved.paypal.expect("PayPal database credentials");
        assert_eq!(paypal.client_id, "paypal-client-id");
        assert_eq!(paypal.client_secret, "paypal-client-secret");
        assert_eq!(paypal.webhook_id.as_deref(), Some("WH-webhook-id"));
        assert!(paypal.sandbox);
    }

    #[test]
    fn alipay_account_binding_requires_private_key_and_public_key() {
        let mut account = account_binding("alipay");
        account.merchant_id = Some("alipay-app-id".to_owned());
        account.primary_secret = Some("alipay-private-key".to_owned());
        account.certificate = Some("alipay-public-key".to_owned());
        account.metadata = serde_json::json!({
            "notifyUrl": "https://pay.example.com/app/v3/api/orders/payments/webhooks/alipay",
            "returnUrl": "https://pay.example.com/return"
        });
        let resolved = empty_bundle().with_provider_account(&account);
        let alipay = resolved.alipay.expect("Alipay database credentials");
        assert_eq!(alipay.app_id, "alipay-app-id");
        assert_eq!(alipay.private_key_pem, "alipay-private-key");
        assert_eq!(alipay.alipay_public_key_pem, "alipay-public-key");
        assert!(!alipay.sandbox);
        assert_eq!(
            alipay.notify_url.as_deref(),
            Some("https://pay.example.com/app/v3/api/orders/payments/webhooks/alipay")
        );

        // A missing certificate/public key must not register a half-configured adapter.
        let mut incomplete = account_binding("alipay");
        incomplete.merchant_id = Some("alipay-app-id".to_owned());
        incomplete.primary_secret = Some("alipay-private-key".to_owned());
        assert!(empty_bundle().with_provider_account(&incomplete).alipay.is_none());
    }

    #[test]
    fn bundle_notify_urls_follow_the_per_channel_refund_contract() {
        let bundle = ProviderCredentialBundle {
            webhook_base_url: Some("https://pay.example.com/".to_owned()),
            ..empty_bundle()
        };
        let urls = bundle
            .provider_notify_urls("wechat_pay")
            .expect("notify urls");
        assert_eq!(
            urls.payment,
            "https://pay.example.com/app/v3/api/orders/payments/webhooks/wechat_pay"
        );
        assert_eq!(
            urls.refund,
            "https://pay.example.com/app/v3/api/orders/refunds/webhooks/wechat_pay"
        );
        assert_eq!(
            bundle.provider_notify_url("stripe").as_deref(),
            Some("https://pay.example.com/app/v3/api/orders/payments/webhooks/stripe")
        );
        // Only channels whose refund contract defines a dedicated notify URL
        // receive one; the others (Stripe/PayPal notify on the payment URL
        // family, Alipay queries) refuse to pretend they have one.
        assert_eq!(
            bundle.provider_refund_notify_url("wechat_pay").as_deref(),
            Some("https://pay.example.com/app/v3/api/orders/refunds/webhooks/wechat_pay")
        );
        assert_eq!(bundle.provider_refund_notify_url("stripe"), None);
        assert_eq!(bundle.provider_refund_notify_url("paypal"), None);
        assert_eq!(bundle.provider_refund_notify_url("alipay"), None);

        let base_less = ProviderCredentialBundle {
            webhook_base_url: None,
            test_support_registry: None,
            ..empty_bundle()
        };
        assert_eq!(base_less.provider_notify_url("stripe"), None);
        assert_eq!(base_less.provider_notify_urls("wechat_pay"), None);
        assert_eq!(base_less.provider_refund_notify_url("wechat_pay"), None);
        // `database:` refs are resolved through the encrypted credential store,
        // never through the environment.
        assert_eq!(resolve_secret_ref("database:primary_secret"), None);
    }
}
