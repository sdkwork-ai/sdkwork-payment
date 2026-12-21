-- sdkwork:migration
-- id: 0020_payment_deposit_address
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the stablecoin deposit address pool (address, memo/tag,
--   derivation path, asset/chain, allocation state) used by the on-chain rail.
-- reversible: true
-- rollback: down-migration - drops the deposit address table and indexes.
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - new table.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_deposit_address (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    provider_account_id     TEXT NULL,
    asset_id                TEXT NOT NULL,
    chain                   TEXT NOT NULL,
    address                 TEXT NOT NULL,
    memo                    TEXT NULL,
    derivation_path         TEXT NULL,
    allocated_attempt_id    TEXT NULL,
    status                  TEXT NOT NULL DEFAULT 'active'
                            CHECK (status IN ('active', 'allocated', 'used', 'retired')),
    metadata                JSONB NOT NULL DEFAULT '{}'::jsonb,
    version                 BIGINT NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at              TIMESTAMPTZ NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_deposit_address_chain_address
    ON commerce_payment_deposit_address (tenant_id, organization_id, chain, address)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_deposit_address_asset_status
    ON commerce_payment_deposit_address (tenant_id, organization_id, asset_id, status);

COMMIT;
