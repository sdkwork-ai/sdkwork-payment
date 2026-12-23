//! C17 淇锛歱ayment backend-api 鐨?HTTP route manifest銆?
//!
//! 閬靛惊 `API_SPEC.md` 搂4.2.1 涓?`WEB_BACKEND_SPEC.md` 搂4.2/搂4.3 鐨勮姹傦紝backend-api
//! route crate `MUST` 瀵煎嚭 `backend_route_manifest` 涓?`gateway_route_manifest`锛?
//! 骞堕€氳繃 framework contract 绫诲瀷 `HttpRoute` 澹版槑 manifest锛屼互渚匡細
//! 1. 妗嗘灦杩愯鏃惰В鏋?operationId / rate-limit tier / 鍏叡璺緞锛?
//! 2. 妗嗘灦鑷姩娲剧敓 `ContractFallbackConfig`锛屼负 manifest 鍐呮湭鎸傝浇 handler 鐨勮矾寰?
//!    杩斿洖 501 Problem+json銆佷负瀹屽叏鏈煡璺緞杩斿洖 404 Problem+json锛?
//! 3. OpenAPI 鐗╁寲鍣ㄧ敓鎴?owner-only authority 鏂囨。銆?
//!
//! 鎵€鏈夊彈淇濇姢璺敱缁熶竴浣跨敤 `RouteAuth::DualToken`锛坄API_SPEC.md` 搂4.2.1 瑙勫畾鍙椾繚鎶?
//! backend-api `MUST` 浣跨敤 `dual-token`锛宎gent 璺敱鍙敤 `agent-token`锛宲ayment
//! backend 鏆傛棤 agent 璺敱锛夈€傚啓鎿嶄綔锛圥OST/PATCH锛夋爣璁?`idempotent = true`锛岃〃绀?
//! 璇ヨ矾鐢辨帴鍙?`Idempotency-Key` / `Sdkwork-Request-Hash` 鍛戒护澶村苟鍙備笌骞傜瓑浠撳偍灞?
//! 鍘婚噸銆侱ELETE 涓?replay action 涓嶆爣璁?idempotent锛圚TTP DELETE 鏈韩骞傜瓑锛?
//! replay 鏄€掑 retries 鐨勫姩浣滐紝闈炲箓绛夛級銆?

use sdkwork_web_core::{HttpMethod, HttpRoute, HttpRouteManifest};

/// payment backend-api 璺敱鍓嶇紑锛坄API_SPEC.md` 搂4.2.1 瑙勫畾 backend-api `MUST`
/// 浣跨敤 `/backend/v3/api`锛夈€?
pub const BACKEND_API_PREFIX: &str = "/backend/v3/api";

/// payment backend-api 鍏叡璺緞鍓嶇紑銆備粎鍖呭惈 infra 鍋ュ悍妫€鏌ヨ矾寰勶紝涓氬姟璺緞鍏ㄩ儴鍙?
/// dual-token 淇濇姢銆?
pub fn payment_backend_api_public_path_prefixes() -> Vec<String> {
    sdkwork_web_bootstrap::infra_public_path_prefixes()
}

const HTTP_ROUTES: &[HttpRoute] = &[
    // === Payment Intent锛堟煡璇級 ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/intents",
        "payments",
        "intents.list",
    )
    .with_required_permission("commerce.payments.intents.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/intents/summary",
        "payments",
        "intents.summary.retrieve",
    )
    .with_required_permission("commerce.payments.intents.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/intents/{paymentIntentId}",
        "payments",
        "intents.retrieve",
    )
    .with_required_permission("commerce.payments.intents.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/intents/{paymentIntentId}/events",
        "payments",
        "intents.events.list",
    )
    .with_required_permission("commerce.payments.intents.read"),
    // === Refund operations ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/refunds",
        "payments",
        "refunds.list",
    )
    .with_required_permission("commerce.payments.refunds.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/refunds/summary",
        "payments",
        "refunds.summary.retrieve",
    )
    .with_required_permission("commerce.payments.refunds.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/refunds",
        "payments",
        "refunds.create",
    )
    .with_required_permission("commerce.payments.refunds.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/refunds/{refundId}",
        "payments",
        "refunds.retrieve",
    )
    .with_required_permission("commerce.payments.refunds.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/refunds/{refundId}/retry",
        "payments",
        "refunds.retry",
    )
    .with_required_permission("commerce.payments.refunds.retry")
    .with_idempotent(true),
    // === Payment Method ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/methods",
        "payments",
        "methods.list",
    )
    .with_required_permission("commerce.payments.methods.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/methods",
        "payments",
        "methods.create",
    )
    .with_required_permission("commerce.payments.methods.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/methods/{methodKey}",
        "payments",
        "methods.update",
    )
    .with_required_permission("commerce.payments.methods.update")
    .with_idempotent(true),
    // === Provider Account ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/provider_accounts",
        "payments",
        "providerAccounts.list",
    )
    .with_required_permission("commerce.payments.provider_accounts.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/provider_accounts",
        "payments",
        "providerAccounts.create",
    )
    .with_required_permission("commerce.payments.provider_accounts.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/provider_accounts/{providerAccountId}",
        "payments",
        "providerAccounts.update",
    )
    .with_required_permission("commerce.payments.provider_accounts.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/provider_accounts/{providerAccountId}",
        "payments",
        "providerAccounts.delete",
    )
    .with_required_permission("commerce.payments.provider_accounts.delete"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/provider_accounts/{providerAccountId}/test",
        "payments",
        "providerAccounts.test",
    )
    .with_required_permission("commerce.payments.provider_accounts.test")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/provider_accounts/{providerAccountId}/credentials",
        "payments",
        "providerAccounts.credentials.retrieve",
    )
    .with_required_permission("commerce.payments.provider_accounts.credentials.rotate"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/provider_accounts/{providerAccountId}/credentials/rotate",
        "payments",
        "providerAccounts.credentials.rotate",
    )
    .with_required_permission("commerce.payments.provider_accounts.credentials.rotate")
    .with_idempotent(true),
    // === Payment App Identity / Merchant Binding ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/payment_apps",
        "payments",
        "paymentApps.list",
    )
    .with_required_permission("commerce.payments.provider_accounts.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/payment_apps",
        "payments",
        "paymentApps.create",
    )
    .with_required_permission("commerce.payments.provider_accounts.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/payment_apps/{paymentAppId}",
        "payments",
        "paymentApps.update",
    )
    .with_required_permission("commerce.payments.provider_accounts.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/payment_merchants",
        "payments",
        "paymentMerchants.list",
    )
    .with_required_permission("commerce.payments.provider_accounts.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/merchant_bindings",
        "payments",
        "merchantBindings.list",
    )
    .with_required_permission("commerce.payments.provider_accounts.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/merchant_bindings",
        "payments",
        "merchantBindings.create",
    )
    .with_required_permission("commerce.payments.provider_accounts.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/merchant_bindings/{bindingId}",
        "payments",
        "merchantBindings.update",
    )
    .with_required_permission("commerce.payments.provider_accounts.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/merchant_bindings/{bindingId}",
        "payments",
        "merchantBindings.delete",
    )
    .with_required_permission("commerce.payments.provider_accounts.update"),
    // === Channel ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/channels",
        "payments",
        "channels.list",
    )
    .with_required_permission("commerce.payments.channels.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/channels",
        "payments",
        "channels.create",
    )
    .with_required_permission("commerce.payments.channels.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/channels/{channelId}",
        "payments",
        "channels.update",
    )
    .with_required_permission("commerce.payments.channels.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/channels/{channelId}",
        "payments",
        "channels.delete",
    )
    .with_required_permission("commerce.payments.channels.delete"),
    // === Route Rule ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/route_rules",
        "payments",
        "routeRules.list",
    )
    .with_required_permission("commerce.payments.route_rules.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/route_rules",
        "payments",
        "routeRules.create",
    )
    .with_required_permission("commerce.payments.route_rules.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/route_rules/{routeRuleId}",
        "payments",
        "routeRules.update",
    )
    .with_required_permission("commerce.payments.route_rules.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/route_rules/{routeRuleId}",
        "payments",
        "routeRules.delete",
    )
    .with_required_permission("commerce.payments.route_rules.delete"),
    // === Partner sub-merchants ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/sub_merchants",
        "payments",
        "subMerchants.list",
    )
    .with_required_permission("commerce.payments.sub_merchants.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/sub_merchants",
        "payments",
        "subMerchants.create",
    )
    .with_required_permission("commerce.payments.sub_merchants.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/sub_merchants/{subMerchantId}",
        "payments",
        "subMerchants.retrieve",
    )
    .with_required_permission("commerce.payments.sub_merchants.read"),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/sub_merchants/{subMerchantId}",
        "payments",
        "subMerchants.update",
    )
    .with_required_permission("commerce.payments.sub_merchants.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/sub_merchants/{subMerchantId}",
        "payments",
        "subMerchants.delete",
    )
    .with_required_permission("commerce.payments.sub_merchants.delete"),
    // === Provider certificates ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/certificates",
        "payments",
        "certificates.list",
    )
    .with_required_permission("commerce.payments.certificates.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/certificates",
        "payments",
        "certificates.create",
    )
    .with_required_permission("commerce.payments.certificates.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/certificates/{certificateId}",
        "payments",
        "certificates.retrieve",
    )
    .with_required_permission("commerce.payments.certificates.read"),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/certificates/{certificateId}",
        "payments",
        "certificates.delete",
    )
    .with_required_permission("commerce.payments.certificates.delete"),
    // === Attempt / Webhook / Reconciliation ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/notify_domains",
        "payments",
        "notifyDomains.list",
    )
    .with_required_permission("commerce.payments.notify_domains.list"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/notify_domains",
        "payments",
        "notifyDomains.create",
    )
    .with_required_permission("commerce.payments.notify_domains.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/notify_domains/{domainId}",
        "payments",
        "notifyDomains.update",
    )
    .with_required_permission("commerce.payments.notify_domains.update")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Delete,
        "/backend/v3/api/payments/notify_domains/{domainId}",
        "payments",
        "notifyDomains.delete",
    )
    .with_required_permission("commerce.payments.notify_domains.delete"),
    // === Payment domain settings (支付设置 → 域名设置) ===
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/domain_settings",
        "payments",
        "domainSettings.retrieve",
    )
    .with_required_permission("commerce.payments.domain_settings.read"),
    HttpRoute::dual_token(
        HttpMethod::Put,
        "/backend/v3/api/payments/domain_settings",
        "payments",
        "domainSettings.update",
    )
    .with_required_permission("commerce.payments.domain_settings.update")
    .with_idempotent(true),
    // === Anonymous cashier signing key (支付设置 → 收银台密钥) ===
    // The signing key is generated and stored encrypted in the payment database;
    // the admin surface can enable/disable the anonymous cashier, rotate the key,
    // and inspect the epoch/provider metadata without ever reading a key.
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/cashier_token_settings",
        "payments",
        "cashierTokenSettings.retrieve",
    )
    .with_required_permission("commerce.payments.domain_settings.read"),
    HttpRoute::dual_token(
        HttpMethod::Patch,
        "/backend/v3/api/payments/cashier_token_settings",
        "payments",
        "cashierTokenSettings.update",
    )
    .with_required_permission("commerce.payments.domain_settings.update"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/cashier_token_settings/rotate",
        "payments",
        "cashierTokenSettings.rotate",
    )
    .with_required_permission("commerce.payments.domain_settings.update"),
    // Reading and replacing signing key material is operator maintenance. Both
    // actions require the elevated update permission: a read-only operator can
    // inspect epoch/rotation metadata but never the key itself.
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/cashier_token_settings/key",
        "payments",
        "cashierTokenSettings.key.retrieve",
    )
    .with_required_permission("commerce.payments.domain_settings.update"),
    HttpRoute::dual_token(
        HttpMethod::Put,
        "/backend/v3/api/payments/cashier_token_settings/key",
        "payments",
        "cashierTokenSettings.key.update",
    )
    .with_required_permission("commerce.payments.domain_settings.update"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/attempts",
        "payments",
        "attempts.list",
    )
    .with_required_permission("commerce.payments.attempts.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/checkout_scene_policies",
        "payments",
        "checkoutScenePolicies.list",
    )
    .with_required_permission("commerce.payments.checkout_scene_policy.read"),
    HttpRoute::dual_token(
        HttpMethod::Put,
        "/backend/v3/api/payments/checkout_scene_policies/{policyId}",
        "payments",
        "checkoutScenePolicies.update",
    )
    .with_required_permission("commerce.payments.checkout_scene_policy.write"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/checkout_scene_policy/resolve",
        "payments",
        "checkoutScenePolicy.retrieve",
    )
    .with_required_permission("commerce.payments.checkout_scene_policy.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/audit_events",
        "payments",
        "auditEvents.list",
    )
    .with_required_permission("commerce.payments.audit_events.read"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/webhook_events",
        "payments",
        "webhookEvents.list",
    )
    .with_required_permission("commerce.payments.webhook_events.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/webhook_events/{eventId}/replay",
        "payments",
        "webhookEvents.replay",
    )
    .with_required_permission("commerce.payments.webhook_events.replay"),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/reconciliation_runs",
        "payments",
        "reconciliationRuns.list",
    )
    .with_required_permission("commerce.payments.reconciliation_runs.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/reconciliation_runs",
        "payments",
        "reconciliationRuns.create",
    )
    .with_required_permission("commerce.payments.reconciliation_runs.create")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/reconciliation_runs/{runId}",
        "payments",
        "reconciliationRuns.retrieve",
    )
    .with_required_permission("commerce.payments.reconciliation_runs.read"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/reconciliation_runs/{runId}/execute",
        "payments",
        "reconciliationRuns.execute",
    )
    .with_required_permission("commerce.payments.reconciliation_runs.execute")
    .with_idempotent(true),
    // === Development diagnostics ===
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/sandbox_trigger",
        "payments",
        "dev.sandboxTrigger",
    )
    .with_required_permission("commerce.payments.dev.sandbox_trigger")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/test_payments",
        "payments",
        "dev.testPayments",
    )
    .with_required_permission("commerce.payments.dev.test_payments")
    .with_idempotent(true),
    // Service-provider × product coverage matrix: every declared product with
    // the configuration still missing for a one-cent test.
    HttpRoute::dual_token(
        HttpMethod::Get,
        "/backend/v3/api/payments/dev/test_payment_products",
        "payments",
        "dev.testPaymentProducts.list",
    )
    .with_required_permission("commerce.payments.dev.test_payments"),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/check_attempt_status",
        "payments",
        "dev.checkAttemptStatus",
    )
    .with_required_permission("commerce.payments.dev.test_payments")
    .with_idempotent(true),
    // Settlement of a one-cent test payment whose product cannot be completed
    // from an admin browser (sandbox, wallet payloads). It shares the sandbox
    // settlement permission family, so production-like deployments (where the
    // family is not granted) cannot simulate a settlement.
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/settle_test_payment",
        "payments",
        "dev.settleTestPayment",
    )
    .with_required_permission("commerce.payments.dev.sandbox_trigger")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/cancel_test_payment",
        "payments",
        "dev.cancelTestPayment",
    )
    .with_required_permission("commerce.payments.dev.test_payments")
    .with_idempotent(true),
    // Refund a settled one-cent test payment through the production refund
    // path (amount cap, eligibility, provider submission, status machine).
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/refund_test_payment",
        "payments",
        "dev.refundTestPayment",
    )
    .with_required_permission("commerce.payments.dev.test_payments")
    .with_idempotent(true),
    // Deliver a notification the deployment signed with the account's own
    // credentials so verification AND the ingest pipeline run end to end.
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/notification_test",
        "payments",
        "dev.notificationTest",
    )
    .with_required_permission("commerce.payments.dev.sandbox_trigger")
    .with_idempotent(true),
    HttpRoute::dual_token(
        HttpMethod::Post,
        "/backend/v3/api/payments/dev/webhook_signature_test",
        "payments",
        "dev.webhookSignatureTest",
    )
    .with_required_permission("commerce.payments.dev.webhook_signature_test")
    .with_idempotent(true),
];

/// 鏋勯€?payment backend-api 鐨?route manifest銆?
pub fn backend_route_manifest() -> HttpRouteManifest {
    HttpRouteManifest::new(HTTP_ROUTES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdkwork_web_core::RouteAuth;
    use std::collections::BTreeSet;

    #[test]
    fn manifest_declares_all_routes_with_dual_token_auth() {
        let manifest = backend_route_manifest();
        assert!(!manifest.routes().is_empty());
        for route in manifest.routes() {
            assert_eq!(
                route.auth,
                RouteAuth::DualToken,
                "route {:?} {} must be dual-token protected",
                route.method,
                route.path,
            );
        }
    }

    #[test]
    fn manifest_routes_use_backend_api_prefix() {
        let manifest = backend_route_manifest();
        for route in manifest.routes() {
            assert!(
                route.path.starts_with(BACKEND_API_PREFIX),
                "route {:?} {} must start with backend-api prefix {}",
                route.method,
                route.path,
                BACKEND_API_PREFIX,
            );
        }
    }

    #[test]
    fn manifest_has_no_duplicate_method_path_pairs() {
        let manifest = backend_route_manifest();
        let mut seen = std::collections::HashSet::new();
        for route in manifest.routes() {
            let key = (format!("{:?}", route.method), route.path);
            assert!(
                seen.insert(key),
                "duplicate (method, path) pair in backend-api manifest: {:?} {}",
                route.method,
                route.path,
            );
        }
    }

    #[test]
    fn write_routes_are_marked_idempotent() {
        let manifest = backend_route_manifest();
        let idempotent_write_routes: Vec<_> = manifest
            .routes()
            .iter()
            .filter(|route| route.method == HttpMethod::Post || route.method == HttpMethod::Patch)
            .filter(|route| route.idempotent)
            .map(|route| route.operation_id)
            .collect();
        // 鏍稿績鍐欐搷浣滃繀椤绘爣璁板箓绛?
        assert!(idempotent_write_routes.contains(&"methods.create"));
        assert!(idempotent_write_routes.contains(&"methods.update"));
        assert!(idempotent_write_routes.contains(&"providerAccounts.create"));
        assert!(idempotent_write_routes.contains(&"channels.create"));
        assert!(idempotent_write_routes.contains(&"routeRules.create"));
        assert!(idempotent_write_routes.contains(&"routeRules.update"));
        assert!(idempotent_write_routes.contains(&"reconciliationRuns.create"));
        assert!(idempotent_write_routes.contains(&"refunds.create"));
        assert!(idempotent_write_routes.contains(&"refunds.retry"));
    }

    #[test]
    fn delete_and_replay_are_not_idempotent() {
        let manifest = backend_route_manifest();
        let non_idempotent: Vec<_> = manifest
            .routes()
            .iter()
            .filter(|route| !route.idempotent)
            .map(|route| route.operation_id)
            .collect();
        // DELETE 鏈韩骞傜瓑锛宺eplay 鏄€掑 retries 鐨勫姩浣滐紝鍧囦笉浣跨敤骞傜瓑澶?
        assert!(non_idempotent.contains(&"routeRules.delete"));
        assert!(non_idempotent.contains(&"webhookEvents.replay"));
    }

    #[test]
    fn manifest_passes_framework_validations() {
        use sdkwork_web_core::WebRequestContextProfile;

        let manifest = backend_route_manifest();
        let profile = WebRequestContextProfile {
            public_path_prefixes: payment_backend_api_public_path_prefixes(),
            ..WebRequestContextProfile::default()
        };
        manifest
            .validate_public_path_prefixes(&profile.public_path_prefixes)
            .expect("public prefixes must not cover protected manifest routes");
        manifest
            .validate_route_auth_for_surfaces(&profile)
            .expect("all backend-api routes must declare dual-token auth");
        manifest
            .validate_no_ambient_context_path_markers(&profile)
            .expect("manifest must not embed ambient tenant/org scoping");
    }

    #[test]
    fn manifest_operations_match_backend_openapi_authority() {
        let authority = include_str!(
            "../../../apis/backend-api/payment/sdkwork-payment-backend-api.openapi.yaml"
        )
        .trim_start_matches('\u{feff}');
        let document: serde_json::Value = serde_json::from_str(authority)
            .expect("payment backend OpenAPI must be valid JSON-compatible YAML");
        let openapi_operations = openapi_operations(&document);
        let manifest_operations = backend_route_manifest()
            .routes()
            .iter()
            .map(|route| {
                (
                    method_label(route.method).to_owned(),
                    route.path.to_owned(),
                    route.operation_id.to_owned(),
                )
            })
            .collect::<BTreeSet<_>>();

        assert_eq!(openapi_operations, manifest_operations);
    }

    #[test]
    fn manifest_routes_carry_openapi_required_permissions() {
        // `ManifestAuthorizationPolicy` enforces the manifest permission on
        // every backend-api request, so the manifest must carry exactly the
        // OpenAPI `x-sdkwork-permission` authority — a missing entry would
        // silently downgrade the route to membership-only access.
        let authority = include_str!(
            "../../../apis/backend-api/payment/sdkwork-payment-backend-api.openapi.yaml"
        )
        .trim_start_matches('\u{feff}');
        let document: serde_json::Value = serde_json::from_str(authority)
            .expect("payment backend OpenAPI must be valid JSON-compatible YAML");
        let mut expected = BTreeSet::new();
        for (path, path_item) in document["paths"].as_object().expect("paths object") {
            for method in ["get", "post", "put", "patch", "delete"] {
                let Some(operation) = path_item.get(method) else {
                    continue;
                };
                let permission = operation["x-sdkwork-permission"]
                    .as_str()
                    .expect("every backend operation declares x-sdkwork-permission");
                expected.insert((method.to_owned(), path.to_owned(), permission.to_owned()));
            }
        }
        let declared = backend_route_manifest()
            .routes()
            .iter()
            .map(|route| {
                (
                    method_label(route.method).to_owned(),
                    route.path.to_owned(),
                    route
                        .required_permission
                        .expect("every payment backend route declares a required permission")
                        .to_owned(),
                )
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(expected, declared);
    }

    fn openapi_operations(document: &serde_json::Value) -> BTreeSet<(String, String, String)> {
        let mut operations = BTreeSet::new();
        for (path, path_item) in document["paths"].as_object().expect("paths object") {
            for method in ["get", "post", "put", "patch", "delete"] {
                let Some(operation) = path_item.get(method) else {
                    continue;
                };
                operations.insert((
                    method.to_owned(),
                    path.to_owned(),
                    operation["operationId"]
                        .as_str()
                        .expect("operationId")
                        .to_owned(),
                ));
            }
        }
        operations
    }

    fn method_label(method: HttpMethod) -> &'static str {
        match method {
            HttpMethod::Get => "get",
            HttpMethod::Post => "post",
            HttpMethod::Put => "put",
            HttpMethod::Patch => "patch",
            HttpMethod::Delete => "delete",
        }
    }
}
