-- sdkwork:migration
-- id: 0025_payment_owner_inclusive_keys
-- engine: postgres
-- module: payment
-- purpose: Make payment business, idempotency, provider-trade, refund,
--   webhook, reconciliation, and configuration uniqueness keys owner-inclusive
--   by including organization_id alongside tenant_id, and remove nullable
--   COALESCE(organization_id, ...) expressions from unique indexes
--   (PAYMENT_SCOPE_SPEC.md section 7, DATABASE_SPEC.md section 16.5).
--   No table or column is added; the contract table registries need no change.
-- reversible: false
-- rollback: forward-fix (reverting would re-introduce cross-owner key collisions
--   and tenant-wide uniqueness pools; an old owner-less unique key cannot be
--   re-established without dropping owner-separated data)
-- transactional: true
-- lock: explicit
-- lock_timeout: 5s
-- statement_timeout: 60s

BEGIN;

DROP INDEX IF EXISTS ux_commerce_payment_method_tenant_org_key;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_method_tenant_org_key
    ON commerce_payment_method (tenant_id, organization_id, method_key)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_method_idempotency;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_method_idempotency
    ON commerce_payment_method (tenant_id, organization_id, idempotency_key)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_intent_idempotency;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_intent_idempotency
    ON commerce_payment_intent (tenant_id, organization_id, order_id, idempotency_key)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_intent_tenant_intent_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_intent_tenant_intent_no
    ON commerce_payment_intent (tenant_id, organization_id, payment_intent_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_attempt_idempotency;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_idempotency
    ON commerce_payment_attempt (tenant_id, organization_id, payment_intent_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL AND deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_attempt_provider_trade;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_provider_trade
    ON commerce_payment_attempt (tenant_id, organization_id, provider_code, out_trade_no)
    WHERE out_trade_no IS NOT NULL AND deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_refund_idempotency;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_refund_idempotency
    ON commerce_refund (tenant_id, organization_id, order_id, idempotency_key)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_refund_tenant_refund_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_refund_tenant_refund_no
    ON commerce_refund (tenant_id, organization_id, refund_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_refund_event_idempotency;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_refund_event_idempotency
    ON commerce_refund_event (tenant_id, organization_id, refund_id, event_type, idempotency_key);

DROP INDEX IF EXISTS ux_commerce_payment_channel_tenant_org_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_channel_tenant_org_no
    ON commerce_payment_channel (tenant_id, organization_id, channel_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_provider_account_tenant_org_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_provider_account_tenant_org_no
    ON commerce_payment_provider_account (tenant_id, organization_id, account_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_provider_credential_active;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_provider_credential_active
    ON commerce_payment_provider_credential (tenant_id, organization_id, provider_account_id, credential_kind)
    WHERE status = 'active' AND deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_sub_merchant_external;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_sub_merchant_external
    ON commerce_payment_sub_merchant (tenant_id, organization_id, provider_account_id, external_sub_merchant_id)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_certificate_tenant_org_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_certificate_tenant_org_no
    ON commerce_payment_certificate (tenant_id, organization_id, certificate_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_certificate_fingerprint;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_certificate_fingerprint
    ON commerce_payment_certificate (tenant_id, organization_id, fingerprint_sha256)
    WHERE fingerprint_sha256 IS NOT NULL AND deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_route_rule_tenant_org_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_route_rule_tenant_org_no
    ON commerce_payment_route_rule (tenant_id, organization_id, rule_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_webhook_event_event_id;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_webhook_event_event_id
    ON commerce_payment_webhook_event (tenant_id, organization_id, event_id);

DROP INDEX IF EXISTS ux_commerce_payment_webhook_delivery_event;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_webhook_delivery_event
    ON commerce_payment_webhook_delivery (tenant_id, organization_id, provider_code, event_id);

DROP INDEX IF EXISTS ux_commerce_payment_reconciliation_run_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_reconciliation_run_no
    ON commerce_payment_reconciliation_run (tenant_id, organization_id, run_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_reconciliation_mismatch_attempt_kind;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_reconciliation_mismatch_attempt_kind
    ON commerce_payment_reconciliation_mismatch (tenant_id, organization_id, run_id, payment_attempt_id, mismatch_kind)
    WHERE payment_attempt_id IS NOT NULL;

DROP INDEX IF EXISTS ux_commerce_payment_provider_tenant_org_code;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_provider_tenant_org_code
    ON commerce_payment_provider (tenant_id, organization_id, provider_code)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_notify_domain_identity;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_notify_domain_identity
    ON commerce_payment_notify_domain (tenant_id, organization_id, protocol, hostname)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_notify_domain_default;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_notify_domain_default
    ON commerce_payment_notify_domain (tenant_id, organization_id)
    WHERE is_default AND deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_merchant_account_no;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_merchant_account_no
    ON commerce_payment_merchant (tenant_id, organization_id, provider_account_id, merchant_no)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_app_identity_provider_app;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_app_identity_provider_app
    ON commerce_payment_app_identity (tenant_id, organization_id, provider_code, provider_app_id)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_app_identity_source;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_app_identity_source
    ON commerce_payment_app_identity (tenant_id, organization_id, source_kind, source_id, provider_code)
    WHERE deleted_at IS NULL;

DROP INDEX IF EXISTS ux_commerce_payment_binding_pair;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_binding_pair
    ON commerce_payment_merchant_app_binding (tenant_id, organization_id, app_identity_id, merchant_id)
    WHERE deleted_at IS NULL;

COMMIT;
