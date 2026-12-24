use std::collections::HashMap;
use std::sync::Arc;

use crate::adapter::PaymentProviderAdapter;
use crate::adyen::{AdyenPaymentProviderAdapter, AdyenPaymentProviderConfig};
use crate::alipay::{AlipayPaymentProviderAdapter, AlipayPaymentProviderConfig, RsaAlipaySigner};
use crate::credentials::{ProviderAccountBinding, ProviderCredentialBundle};
use crate::error::ProviderError;
use crate::notify_url::build_order_payment_webhook_url;
use crate::paypal::PayPalPaymentProviderAdapter;
use crate::stripe::{StripePaymentProviderAdapter, StripePaymentProviderConfig};
use crate::wechat_pay::{
    WeChatPayProviderAdapter, WeChatPayProviderConfig, WeChatPaySignVerifyMode,
};
use crate::SandboxWebhookPaymentProviderAdapter;

#[derive(Clone)]
pub struct PaymentProviderRegistry {
    adapters: HashMap<String, Arc<dyn PaymentProviderAdapter>>,
    notify_urls: HashMap<String, String>,
}

impl PaymentProviderRegistry {
    pub fn from_env() -> Self {
        Self::from_credentials(ProviderCredentialBundle::from_env())
    }

    pub fn from_credentials(bundle: ProviderCredentialBundle) -> Self {
        let mut registry = Self {
            adapters: HashMap::new(),
            notify_urls: HashMap::new(),
        };
        let webhook_base = bundle.webhook_base_url.clone();
        registry.register_stripe(bundle.stripe);
        registry.register_alipay(bundle.alipay, webhook_base.as_deref());
        registry.register_wechat_pay(bundle.wechat_pay, webhook_base.as_deref());
        registry.register_paypal(bundle.paypal, webhook_base.as_deref());
        registry.register_adyen(bundle.adyen, webhook_base.as_deref());
        // The sandbox webhook adapter accepts UNSIGNED bodies, so it must
        // never be reachable from the public webhook route outside local
        // development: an attacker who knows an `out_trade_no` could settle
        // an order as paid without payment. Registration is therefore gated —
        // on by default only in dev/test environments, overridable with
        // `SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED` (0/1) in either direction.
        if sandbox_webhook_enabled() {
            registry.adapters.insert(
                "sandbox".to_owned(),
                Arc::new(SandboxWebhookPaymentProviderAdapter::new()),
            );
        }
        registry
    }

    /// Builds a registry from explicit adapters for tests and embeddings that
    /// own their provider transport. Production provider adapters continuing to
    /// be built from credentials is unchanged.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_adapters(
        adapters: impl IntoIterator<Item = Arc<dyn PaymentProviderAdapter>>,
    ) -> Self {
        let mut registry = Self {
            adapters: HashMap::new(),
            notify_urls: HashMap::new(),
        };
        for adapter in adapters {
            let provider_code = adapter.capabilities().provider_code.to_owned();
            registry.adapters.insert(provider_code, adapter);
        }
        registry
    }

    pub fn resolve(&self, provider_code: &str) -> Option<Arc<dyn PaymentProviderAdapter>> {
        self.adapters
            .get(&crate::adapter::normalize_provider_code(provider_code))
            .cloned()
    }

    pub fn default_notify_url(&self, provider_code: &str) -> Option<String> {
        self.notify_urls
            .get(&crate::adapter::normalize_provider_code(provider_code))
            .cloned()
    }

    /// Adapter for `provider_code` whether or not it was registered here.
    ///
    /// Adapters register only when their deployment credentials exist, so a
    /// diagnostic surface (the admin one-cent test console) needs the static
    /// declaration even on a deployment where the PSP is not configured yet —
    /// that is exactly the state it exists to explain. Unknown provider codes
    /// still return `None`.
    pub fn capabilities(&self, provider_code: &str) -> Option<&'static crate::adapter::PaymentProviderCapabilities> {
        let normalized = crate::adapter::normalize_provider_code(provider_code);
        if let Some(adapter) = self.adapters.get(&normalized) {
            return Some(adapter.capabilities());
        }
        crate::adapter::declared_provider_capabilities(&normalized)
    }

    /// Provider codes this registry can produce an adapter for.
    pub fn provider_codes(&self) -> Vec<String> {
        let mut codes: Vec<String> = self.adapters.keys().cloned().collect();
        for code in crate::adapter::declared_provider_codes() {
            if !codes.iter().any(|candidate| candidate == code) {
                codes.push((*code).to_owned());
            }
        }
        codes.sort();
        codes
    }

    fn register_stripe(&mut self, config: Option<StripePaymentProviderConfig>) {
        let Some(config) = config else {
            return;
        };
        match StripePaymentProviderAdapter::with_default_http_client(config) {
            Ok(adapter) => {
                self.adapters.insert("stripe".to_owned(), Arc::new(adapter));
            }
            Err(error) => log_provider_construction_failure("stripe", &error),
        }
    }

    fn register_alipay(
        &mut self,
        config: Option<AlipayRegistryConfig>,
        webhook_base: Option<&str>,
    ) {
        let Some(mut config) = config else {
            return;
        };
        if config.notify_url.is_none() {
            config.notify_url =
                webhook_base.map(|base| build_order_payment_webhook_url(base, "alipay"));
        }
        if let Some(notify_url) = config.notify_url.clone() {
            self.notify_urls.insert("alipay".to_owned(), notify_url);
        }
        let signer = match RsaAlipaySigner::from_pem(
            &config.private_key_pem,
            &config.alipay_public_key_pem,
        ) {
            Ok(signer) => Arc::new(signer),
            Err(error) => {
                log_provider_construction_failure("alipay", &error);
                return;
            }
        };
        let provider_config = AlipayPaymentProviderConfig {
            app_id: config.app_id,
            notify_url: config.notify_url,
            return_url: config.return_url,
            sandbox: config.sandbox,
        };
        match AlipayPaymentProviderAdapter::new(provider_config, signer) {
            Ok(adapter) => {
                self.adapters.insert("alipay".to_owned(), Arc::new(adapter));
            }
            Err(error) => log_provider_construction_failure("alipay", &error),
        }
    }

    fn register_wechat_pay(
        &mut self,
        config: Option<WeChatPayRegistryConfig>,
        webhook_base: Option<&str>,
    ) {
        let Some(mut config) = config else {
            return;
        };
        if config.notify_url.is_none() {
            config.notify_url =
                webhook_base.map(|base| build_order_payment_webhook_url(base, "wechat_pay"));
        }
        if let Some(notify_url) = config.notify_url.clone() {
            self.notify_urls
                .insert("wechat_pay".to_owned(), notify_url.clone());
        }
        let provider_config = WeChatPayProviderConfig {
            app_id: config.app_id,
            mch_id: config.mch_id,
            merchant_serial_no: config.merchant_serial_no,
            merchant_private_key_pem: config.merchant_private_key_pem,
            api_v3_key: config.api_v3_key,
            notify_url: config.notify_url,
            sign_verify_mode: config.sign_verify_mode,
            verification_key_pem: config.verification_key_pem,
            verification_serial_no: config.verification_serial_no,
        };
        match WeChatPayProviderAdapter::new(provider_config) {
            Ok(adapter) => {
                self.adapters
                    .insert("wechat_pay".to_owned(), Arc::new(adapter));
            }
            Err(error) => log_provider_construction_failure("wechat_pay", &error),
        }
    }

    fn register_paypal(
        &mut self,
        config: Option<PayPalRegistryConfig>,
        webhook_base: Option<&str>,
    ) {
        let Some(config) = config else {
            return;
        };
        // PayPal webhooks are bound to the account's dashboard webhook_id
        // rather than a per-order notify URL; the default notify URL is
        // registered only so checkout surfaces stay uniform with the other
        // providers.
        let notify_url = webhook_base.map(|base| build_order_payment_webhook_url(base, "paypal"));
        if let Some(notify_url) = notify_url {
            self.notify_urls.insert("paypal".to_owned(), notify_url);
        }
        match PayPalPaymentProviderAdapter::with_default_http_client(
            crate::paypal::PayPalPaymentProviderConfig {
                client_id: config.client_id,
                client_secret: config.client_secret,
                webhook_id: config.webhook_id,
                sandbox: config.sandbox,
            },
        ) {
            Ok(adapter) => {
                self.adapters.insert("paypal".to_owned(), Arc::new(adapter));
            }
            Err(error) => log_provider_construction_failure("paypal", &error),
        }
    }

    fn register_adyen(
        &mut self,
        config: Option<AdyenRegistryConfig>,
        webhook_base: Option<&str>,
    ) {
        let Some(config) = config else {
            return;
        };
        // Adyen webhooks are configured per merchant account in the Customer
        // Area (with the HMAC key); the default notify URL is registered only
        // so checkout surfaces stay uniform with the other providers.
        let notify_url = webhook_base.map(|base| build_order_payment_webhook_url(base, "adyen"));
        if let Some(notify_url) = notify_url {
            self.notify_urls.insert("adyen".to_owned(), notify_url);
        }
        match AdyenPaymentProviderAdapter::with_default_http_client(AdyenPaymentProviderConfig {
            api_key: config.api_key,
            merchant_account: config.merchant_account,
            hmac_webhook_secret: config.hmac_webhook_secret,
            return_url: config.return_url,
            sandbox: config.sandbox,
        }) {
            Ok(adapter) => {
                self.adapters.insert("adyen".to_owned(), Arc::new(adapter));
            }
            Err(error) => log_provider_construction_failure("adyen", &error),
        }
    }
}

/// Reports a provider whose adapter could not be built from its account
/// credentials or certificate.
///
/// Registering these silently is what turns a fixable misconfiguration (a
/// PKCS#1 private key, a missing verification certificate) into the opaque
/// `payment provider <code> is not configured` at checkout time.
fn log_provider_construction_failure(provider_code: &str, error: &ProviderError) {
    tracing::error!(
        provider_code,
        error = ?error,
        "payment provider adapter could not be constructed; the channel is unavailable until its credentials are fixed"
    );
}

/// Whether the unsigned sandbox webhook adapter may be registered.
///
/// Default: dev/test environments only. `SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED`
/// overrides in either direction (production deployments that insist on the
/// sandbox simulate route must set it explicitly and accept the forgery risk).
fn sandbox_webhook_enabled() -> bool {
    if let Ok(value) = std::env::var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED") {
        return matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        );
    }
    matches!(
        std::env::var("SDKWORK_ENVIRONMENT")
            .ok()
            .map(|value| value.trim().to_ascii_lowercase())
            .as_deref(),
        Some("dev" | "development" | "test" | "testing" | "local")
    )
}

/// Builds a tenant-scoped registry when a provider account binding is present.
pub fn provider_registry_for_account(
    base_bundle: &ProviderCredentialBundle,
    account: Option<ProviderAccountBinding>,
) -> PaymentProviderRegistry {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(registry) = &base_bundle.test_support_registry {
        return registry.clone();
    }
    match account {
        Some(account) => PaymentProviderRegistry::from_credentials(
            base_bundle.clone().with_provider_account(&account),
        ),
        None => PaymentProviderRegistry::from_credentials(base_bundle.clone()),
    }
}

#[derive(Clone)]
pub struct AlipayRegistryConfig {
    pub app_id: String,
    pub private_key_pem: String,
    pub alipay_public_key_pem: String,
    pub notify_url: Option<String>,
    pub return_url: Option<String>,
    pub sandbox: bool,
}

#[derive(Clone)]
pub struct WeChatPayRegistryConfig {
    pub app_id: String,
    pub mch_id: String,
    pub merchant_serial_no: String,
    pub merchant_private_key_pem: String,
    pub api_v3_key: String,
    pub notify_url: Option<String>,
    /// 验签模式：微信支付公钥（默认、官方推荐）或平台证书。
    pub sign_verify_mode: WeChatPaySignVerifyMode,
    /// 验签密钥 PEM（公钥 `pub_key.pem` 或平台证书 `wechatpay_cert.pem`）。
    pub verification_key_pem: Option<String>,
    /// 微信支付公钥 ID（`PUB_KEY_ID_` 前缀）或平台证书序列号。
    pub verification_serial_no: Option<String>,
}

#[derive(Clone)]
pub struct PayPalRegistryConfig {
    pub client_id: String,
    pub client_secret: String,
    /// Dashboard webhook ID; remote signature verification fails closed
    /// without it.
    pub webhook_id: Option<String>,
    pub sandbox: bool,
}

#[derive(Clone)]
pub struct AdyenRegistryConfig {
    pub api_key: String,
    pub merchant_account: String,
    /// Webhook HMAC key (hex) from the Adyen Customer Area.
    pub hmac_webhook_secret: Option<String>,
    pub return_url: Option<String>,
    pub sandbox: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// The env read is process-global; all env-touching tests share one lock
    /// so parallel tests can never race each other's env state.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn sandbox_webhook_adapter_is_gated_by_environment() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        std::env::remove_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED");
        std::env::set_var("SDKWORK_ENVIRONMENT", "prod");
        assert!(!sandbox_webhook_enabled());

        std::env::set_var("SDKWORK_ENVIRONMENT", "dev");
        assert!(sandbox_webhook_enabled());

        // Explicit flag overrides in either direction.
        std::env::set_var("SDKWORK_ENVIRONMENT", "dev");
        std::env::set_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED", "0");
        assert!(!sandbox_webhook_enabled());

        std::env::set_var("SDKWORK_ENVIRONMENT", "prod");
        std::env::set_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED", "1");
        assert!(sandbox_webhook_enabled());

        std::env::remove_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED");
        std::env::remove_var("SDKWORK_ENVIRONMENT");
    }

    #[test]
    fn registry_exposes_the_unsigned_sandbox_adapter_only_when_enabled() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        let bundle = ProviderCredentialBundle {
            stripe: None,
            alipay: None,
            wechat_pay: None,
            paypal: None,
            adyen: None,
            webhook_base_url: None,
            test_support_registry: None,
        };
        std::env::set_var("SDKWORK_ENVIRONMENT", "prod");
        let registry = PaymentProviderRegistry::from_credentials(bundle.clone());
        assert!(
            registry.resolve("sandbox").is_none(),
            "production registry must not expose the unsigned sandbox webhook adapter"
        );

        std::env::set_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED", "1");
        let registry = PaymentProviderRegistry::from_credentials(bundle);
        assert!(
            registry.resolve("sandbox").is_some(),
            "explicit enablement must register the sandbox webhook adapter"
        );

        std::env::remove_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED");
        std::env::remove_var("SDKWORK_ENVIRONMENT");
    }

    #[test]
    fn registry_resolves_normalized_provider_codes() {
        let _guard = ENV_LOCK.lock().expect("env lock");
        let bundle = ProviderCredentialBundle {
            stripe: None,
            alipay: None,
            wechat_pay: None,
            paypal: None,
            adyen: None,
            webhook_base_url: None,
            test_support_registry: None,
        };
        std::env::set_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED", "1");
        let registry = PaymentProviderRegistry::from_credentials(bundle);
        // resolve() must use the same normalization as capabilities():
        // surrounding whitespace / case / hyphens cannot change the lookup.
        assert!(registry.resolve(" sandbox ").is_some());
        assert!(registry.resolve("Sandbox").is_some());
        assert!(registry.resolve("missing-provider").is_none());
        std::env::remove_var("SDKWORK_PAYMENT_SANDBOX_WEBHOOK_ENABLED");
    }
}
