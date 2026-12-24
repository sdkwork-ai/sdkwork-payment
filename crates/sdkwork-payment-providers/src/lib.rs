//! Payment service provider adapters for Stripe, Alipay, and WeChat Pay.

mod adapter;
mod adyen;
mod alipay;
mod checkout;
mod credential_cipher;
mod credentials;
mod dev_credentials;
mod error;
mod http;
mod money;
mod notification_sign;
mod notify_url;
mod operations;
mod paypal;
mod registry;
mod rsa_pem;
mod sandbox_webhook;
mod stablecoin;
mod stripe;
mod webhook_peek;
mod wechat_pay;

pub use adapter::{
    declared_provider_capabilities, declared_provider_codes, product_payer_requirements,
    CurrencyPolicy, PaymentAdapterOperation, PaymentProductRequirement,
    PaymentProviderCapabilities, RefundMode,
};
pub use adapter::{
    normalize_provider_code, PaymentCreateRefundRequest, PaymentProviderAdapter,
    PaymentProviderOperationOutcome, PaymentQueryPaymentIntentRequest, PaymentQueryRefundRequest,
};
pub use adapter::{PaymentNormalizeWebhookRequest, PaymentVerifyWebhookRequest};
pub use adyen::{AdyenPaymentProviderAdapter, AdyenPaymentProviderConfig};
pub use checkout::{enrich_pay_owner_order_outcome, CheckoutContext};
pub use money::{
    ensure_currency_supported, major_decimal_to_minor, money_to_minor,
    normalized_payment_currency, require_positive_minor,
};
pub use credential_cipher::{
    install_payment_credential_cipher, payment_credential_cipher,
    payment_credential_cipher_is_installed, CredentialCipherScope, EncryptedPaymentCredential,
    LocalFilePaymentCredentialCipher, PaymentCredentialCipher, PAYMENT_CREDENTIAL_ALGORITHM,
};
pub use credentials::{
    resolve_secret_ref, EnvPaymentCredentialResolver, ProviderAccountBinding,
    ProviderCredentialBundle,
};
pub use notify_url::{
    build_order_payment_webhook_url, build_order_refund_webhook_url, build_provider_notify_url,
    build_provider_notify_urls, normalize_notify_base, provider_supports_refund_notify,
    refund_notify_capability, refund_notify_url_for_channel, NotifyFamily, ProviderNotifyUrls,
    RefundNotifyCapability, ORDER_PAYMENT_WEBHOOK_PATH, ORDER_REFUND_WEBHOOK_PATH,
};
pub use dev_credentials::{
    generate_development_credentials, has_environment_provider_credentials, DevelopmentCredentials,
};
pub use operations::{
    cancel_provider_payment, capture_provider_payment, create_provider_refund,
    provider_operation_idempotency_key, provider_payment_awaits_capture,
    query_provider_payment_intent, query_provider_refund, query_provider_refund_facts,
    ProviderPaymentQueryState, ProviderRefundQuery, ProviderRefundSubmissionState,
};
pub use paypal::{PayPalPaymentProviderAdapter, PayPalPaymentProviderConfig};
pub use notification_sign::{
    default_sign_scheme, private_key_signs, sign_provider_notification, NotificationSignScheme,
    ProviderNotificationSignInputs, SignedProviderNotification,
};
pub use registry::{provider_registry_for_account, PaymentProviderRegistry};
pub use sandbox_webhook::SandboxWebhookPaymentProviderAdapter;
pub use stablecoin::{
    classify_stablecoin_deposit, compare_stablecoin_base_units, format_stablecoin_base_units,
    stablecoin_deposit_settleable,
    stablecoin_block_is_canonical, stablecoin_confirmation_depth,
    stablecoin_confirmation_state, stablecoin_depth_progress, StablecoinConfirmationState,
    stablecoin_observation_matches_intent, stablecoin_observation_should_advance,
    stablecoin_observation_status, stablecoin_observation_status_rank,
    parse_stablecoin_asset_amount, parse_stablecoin_base_units, stablecoin_asset,
    stablecoin_asset_catalog, stablecoin_asset_for_chain_symbol, stablecoin_asset_for_contract,
    stablecoin_asset_for_payment_method, stablecoin_assets_for_chain,
    stablecoin_asset_ids, stablecoin_assets_for_symbol, stablecoin_payment_method_key,
    StablecoinAsset,
    StablecoinChainFamily, StablecoinDepositMatch,
};
pub use webhook_peek::{peek_webhook_routing_fields, WebhookPeekOutcome};

#[cfg(any(test, feature = "test-support"))]
pub use adapter::{
    PaymentAdapterFuture, PaymentCancelPaymentIntentRequest, PaymentCapturePaymentIntentRequest,
    PaymentCreateIntentRequest, PaymentNormalizedWebhookEvent,
    PaymentWebhookVerificationOutcome,
};
#[cfg(any(test, feature = "test-support"))]
pub use error::ProviderError;
