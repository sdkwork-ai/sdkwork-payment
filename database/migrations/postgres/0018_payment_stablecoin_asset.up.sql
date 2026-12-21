-- sdkwork:migration
-- id: 0018_payment_stablecoin_asset
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the tenant-scoped stablecoin asset registry (chain, token
--   contract/mint, decimals, confirmation threshold, enabled flag, underpay
--   tolerance) used by the stablecoin payment rail and the on-chain watcher.
-- reversible: true
-- rollback: down-migration - drops the stablecoin asset registry table and its
--   indexes (no existing table is modified).
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - new table.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_asset (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    asset_id                TEXT NOT NULL,
    symbol                  TEXT NOT NULL,
    chain                   TEXT NOT NULL,
    network                 TEXT NOT NULL,
    contract                TEXT NOT NULL,
    decimals                SMALLINT NOT NULL CHECK (decimals BETWEEN 0 AND 36),
    confirmations           INTEGER NOT NULL DEFAULT 12 CHECK (confirmations >= 0),
    enabled                 BOOLEAN NOT NULL DEFAULT FALSE,
    underpay_tolerance_bps  INTEGER NOT NULL DEFAULT 0
                            CHECK (underpay_tolerance_bps BETWEEN 0 AND 10000),
    metadata                JSONB NOT NULL DEFAULT '{}'::jsonb,
    version                 BIGINT NOT NULL DEFAULT 0,
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at              TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at              TIMESTAMPTZ NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_asset_scope_asset
    ON commerce_payment_asset (tenant_id, organization_id, asset_id)
    WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_asset_scope_chain_contract
    ON commerce_payment_asset (tenant_id, organization_id, chain, lower(contract))
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_asset_symbol_chain
    ON commerce_payment_asset (tenant_id, organization_id, symbol, chain);

COMMIT;
