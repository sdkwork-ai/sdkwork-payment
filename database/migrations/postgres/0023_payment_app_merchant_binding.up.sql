-- sdkwork:migration
-- id: 0023_payment_app_merchant_binding
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Separate a payment merchant from provider credentials and bind
--   merchant accounts to provider application identities many-to-many. A
--   WeChat Pay merchant no longer owns a business AppID; payment callers,
--   official accounts and mini programs are represented by app identities.
-- reversible: true
-- rollback: down-migration - drops the additive payment routing structures.
--   Business AppIDs removed from WeChat provider metadata are not restored.
-- transactional: true
-- lock: ACCESS EXCLUSIVE on the new tables and ALTER TABLE locks on
--   commerce_payment_attempt and commerce_payment_provider_account.
-- lock_timeout: 3s
-- statement_timeout: 30s
-- backfill: derives one merchant per direct provider account and one merchant
--   per partner sub-merchant so existing credentials keep a receiver.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_merchant (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    provider_account_id     TEXT NOT NULL,
    provider_code           TEXT NOT NULL,
    merchant_no             TEXT NOT NULL,
    account_mode            TEXT NOT NULL DEFAULT 'direct'
                            CHECK (account_mode IN ('direct', 'partner')),
    parent_merchant_id      TEXT NULL,
    display_name            TEXT NULL,
    environment             TEXT NOT NULL DEFAULT 'production'
                            CHECK (environment IN ('development', 'sandbox', 'production')),
    settlement_currency     TEXT NOT NULL DEFAULT 'CNY',
    status                  TEXT NOT NULL DEFAULT 'active'
                            CHECK (status IN ('active', 'inactive', 'deprecated')),
    metadata                JSONB NOT NULL DEFAULT '{}'::jsonb,
    version                 BIGINT NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at              TIMESTAMPTZ NULL,
    CONSTRAINT fk_commerce_payment_merchant_provider_account
        FOREIGN KEY (provider_account_id) REFERENCES commerce_payment_provider_account(id),
    CONSTRAINT fk_commerce_payment_merchant_parent
        FOREIGN KEY (parent_merchant_id) REFERENCES commerce_payment_merchant(id),
    CONSTRAINT ck_commerce_payment_merchant_no CHECK (btrim(merchant_no) <> ''),
    CONSTRAINT ck_commerce_payment_merchant_parent
        CHECK (parent_merchant_id IS NULL OR parent_merchant_id <> id)
);

CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_merchant_account_no
    ON commerce_payment_merchant (tenant_id, provider_account_id, merchant_no)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_merchant_tenant_status
    ON commerce_payment_merchant (tenant_id, organization_id, provider_code, environment, status)
    WHERE deleted_at IS NULL;

CREATE TABLE IF NOT EXISTS commerce_payment_app_identity (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    provider_code           TEXT NOT NULL,
    provider_app_id         TEXT NOT NULL,
    app_kind                TEXT NOT NULL
                            CHECK (app_kind IN (
                                'official_account', 'mini_program', 'mobile_app',
                                'desktop_app', 'web_app'
                            )),
    source_kind             TEXT NOT NULL
                            CHECK (source_kind IN ('iam_resource_account', 'deploy_application')),
    source_id               TEXT NOT NULL,
    display_name            TEXT NULL,
    status                  TEXT NOT NULL DEFAULT 'active'
                            CHECK (status IN ('active', 'inactive')),
    metadata                JSONB NOT NULL DEFAULT '{}'::jsonb,
    version                 BIGINT NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at              TIMESTAMPTZ NULL,
    CONSTRAINT ck_commerce_payment_app_identity_app_id CHECK (btrim(provider_app_id) <> ''),
    CONSTRAINT ck_commerce_payment_app_identity_source CHECK (btrim(source_id) <> '')
);

CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_app_identity_provider_app
    ON commerce_payment_app_identity (tenant_id, provider_code, provider_app_id)
    WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_app_identity_source
    ON commerce_payment_app_identity (tenant_id, source_kind, source_id, provider_code)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_app_identity_source
    ON commerce_payment_app_identity (tenant_id, organization_id, source_kind, source_id, status)
    WHERE deleted_at IS NULL;

CREATE TABLE IF NOT EXISTS commerce_payment_merchant_app_binding (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    app_identity_id         TEXT NOT NULL,
    merchant_id             TEXT NOT NULL,
    status                  TEXT NOT NULL DEFAULT 'inactive'
                            CHECK (status IN ('active', 'inactive')),
    confirmation_status     TEXT NOT NULL DEFAULT 'pending'
                            CHECK (confirmation_status IN ('pending', 'confirmed')),
    confirmed_at            TIMESTAMPTZ NULL,
    confirmed_by            TEXT NULL,
    metadata                JSONB NOT NULL DEFAULT '{}'::jsonb,
    version                 BIGINT NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at              TIMESTAMPTZ NULL,
    CONSTRAINT fk_commerce_payment_binding_app_identity
        FOREIGN KEY (app_identity_id) REFERENCES commerce_payment_app_identity(id),
    CONSTRAINT fk_commerce_payment_binding_merchant
        FOREIGN KEY (merchant_id) REFERENCES commerce_payment_merchant(id),
    CONSTRAINT ck_commerce_payment_binding_confirmed
        CHECK (confirmation_status = 'pending' OR (confirmed_at IS NOT NULL AND confirmed_by IS NOT NULL))
);

CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_binding_pair
    ON commerce_payment_merchant_app_binding (tenant_id, app_identity_id, merchant_id)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_binding_merchant
    ON commerce_payment_merchant_app_binding (tenant_id, organization_id, merchant_id, status, deleted_at);
CREATE INDEX IF NOT EXISTS idx_commerce_payment_binding_app
    ON commerce_payment_merchant_app_binding (tenant_id, organization_id, app_identity_id, status, deleted_at);

CREATE TABLE IF NOT EXISTS commerce_payment_binding_product (
    binding_id              TEXT NOT NULL,
    product_code            TEXT NOT NULL,
    priority                INTEGER NOT NULL DEFAULT 100,
    status                  TEXT NOT NULL DEFAULT 'active'
                            CHECK (status IN ('active', 'inactive')),
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT pk_commerce_payment_binding_product PRIMARY KEY (binding_id, product_code),
    CONSTRAINT fk_commerce_payment_binding_product
        FOREIGN KEY (binding_id) REFERENCES commerce_payment_merchant_app_binding(id),
    CONSTRAINT ck_commerce_payment_binding_product_code CHECK (btrim(product_code) <> ''),
    CONSTRAINT ck_commerce_payment_binding_product_priority CHECK (priority >= 0)
);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_binding_product_product
    ON commerce_payment_binding_product (product_code, status, priority);

-- Immutable payment-time context. These columns are written once when an
-- attempt is created; callbacks, refunds and reconciliation compare provider
-- messages against this snapshot instead of the current bindings.
ALTER TABLE commerce_payment_attempt
    ADD COLUMN IF NOT EXISTS app_identity_id TEXT NULL,
    ADD COLUMN IF NOT EXISTS provider_app_id TEXT NULL,
    ADD COLUMN IF NOT EXISTS merchant_id TEXT NULL,
    ADD COLUMN IF NOT EXISTS provider_account_id TEXT NULL,
    ADD COLUMN IF NOT EXISTS payment_product TEXT NULL;

ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_app_identity;
ALTER TABLE commerce_payment_attempt
    ADD CONSTRAINT fk_commerce_payment_attempt_app_identity
        FOREIGN KEY (app_identity_id) REFERENCES commerce_payment_app_identity(id);
ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_merchant;
ALTER TABLE commerce_payment_attempt
    ADD CONSTRAINT fk_commerce_payment_attempt_merchant
        FOREIGN KEY (merchant_id) REFERENCES commerce_payment_merchant(id);
ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_provider_account;
ALTER TABLE commerce_payment_attempt
    ADD CONSTRAINT fk_commerce_payment_attempt_provider_account
        FOREIGN KEY (provider_account_id) REFERENCES commerce_payment_provider_account(id);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_attempt_payment_identity
    ON commerce_payment_attempt (tenant_id, app_identity_id, created_at DESC)
    WHERE app_identity_id IS NOT NULL AND deleted_at IS NULL;

-- A payment merchant (the receiver) already exists for every usable credential
-- account. Direct accounts become one merchant; partner accounts contribute
-- one merchant per sub-merchant. No provider AppID is copied into this table.
INSERT INTO commerce_payment_merchant (
    id, tenant_id, organization_id, provider_account_id, provider_code,
    merchant_no, account_mode, display_name, environment, settlement_currency,
    status, metadata, version, created_at, updated_at
)
SELECT
    'pm_' || substr(md5(pa.id), 1, 24),
    pa.tenant_id,
    pa.organization_id,
    pa.id,
    lower(pa.provider_code),
    pa.merchant_id,
    'direct',
    COALESCE(pa.account_name, pa.account_no),
    pa.environment,
    pa.settlement_currency,
    CASE pa.status
        WHEN 'suspended' THEN 'inactive'
        ELSE pa.status
    END,
    jsonb_build_object('migratedFrom', 'commerce_payment_provider_account'),
    pa.version,
    pa.created_at,
    pa.updated_at
FROM commerce_payment_provider_account pa
WHERE pa.deleted_at IS NULL
  AND pa.account_mode = 'direct'
  AND pa.merchant_id IS NOT NULL
  AND btrim(pa.merchant_id) <> ''
ON CONFLICT DO NOTHING;

INSERT INTO commerce_payment_merchant (
    id, tenant_id, organization_id, provider_account_id, provider_code,
    merchant_no, account_mode, display_name, environment, settlement_currency,
    status, metadata, version, created_at, updated_at
)
SELECT
    'pm_' || substr(md5(sm.id), 1, 24),
    sm.tenant_id,
    sm.organization_id,
    sm.provider_account_id,
    lower(pa.provider_code),
    COALESCE(NULLIF(btrim(sm.sub_mch_id), ''), NULLIF(btrim(sm.external_sub_merchant_id), ''), sm.sub_appid),
    'partner',
    COALESCE(sm.display_name, sm.external_sub_merchant_id),
    pa.environment,
    pa.settlement_currency,
    CASE sm.status
        WHEN 'suspended' THEN 'inactive'
        WHEN 'pending_review' THEN 'inactive'
        ELSE sm.status
    END,
    jsonb_build_object('migratedFrom', 'commerce_payment_sub_merchant', 'subMerchantId', sm.id),
    sm.version,
    sm.created_at,
    sm.updated_at
FROM commerce_payment_sub_merchant sm
JOIN commerce_payment_provider_account pa
  ON pa.id = sm.provider_account_id
 AND pa.tenant_id = sm.tenant_id
 AND pa.deleted_at IS NULL
WHERE sm.deleted_at IS NULL
  AND pa.account_mode = 'partner'
  AND COALESCE(NULLIF(btrim(sm.sub_mch_id), ''), NULLIF(btrim(sm.external_sub_merchant_id), ''), sm.sub_appid) IS NOT NULL
ON CONFLICT DO NOTHING;

-- WeChat Pay's merchant credential has no business AppID. Alipay's app_id is
-- the Alipay open-platform application credential and intentionally remains.
UPDATE commerce_payment_provider_account
SET metadata = metadata - 'appId',
    updated_at = NOW(),
    version = version + 1
WHERE lower(provider_code) = 'wechat_pay'
  AND metadata ? 'appId';

ALTER TABLE commerce_payment_provider_account
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_provider_account_no_wechat_app_id;
ALTER TABLE commerce_payment_provider_account
    ADD CONSTRAINT ck_commerce_payment_provider_account_no_wechat_app_id
    CHECK (lower(provider_code) <> 'wechat_pay' OR NOT (metadata ? 'appId'));

COMMIT;
