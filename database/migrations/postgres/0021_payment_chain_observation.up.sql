-- sdkwork:migration
-- id: 0021_payment_chain_observation
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the on-chain observation table for stablecoin deposits
--   (tx_hash + log_index dedupe, matched chain intent, amount in token base
--   units, block/confirmations, seen/confirming/confirmed/reverted state).
-- reversible: true
-- rollback: down-migration - drops the chain observation table and indexes.
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - new table.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_chain_observation (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL,
    organization_id     TEXT NOT NULL DEFAULT '0',
    chain_intent_id     TEXT NULL,
    chain               TEXT NOT NULL,
    asset_id            TEXT NOT NULL,
    tx_hash             TEXT NOT NULL,
    log_index           INTEGER NOT NULL DEFAULT 0,
    from_address        TEXT NULL,
    to_address          TEXT NOT NULL,
    amount_base_units   TEXT NOT NULL,
    block_number        BIGINT NULL,
    block_hash          TEXT NULL,
    confirmations       INTEGER NOT NULL DEFAULT 0,
    status              TEXT NOT NULL DEFAULT 'seen'
                        CHECK (status IN ('seen', 'confirming', 'confirmed', 'reverted', 'ignored')),
    seen_at             TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    confirmed_at        TIMESTAMPTZ NULL,
    metadata            JSONB NOT NULL DEFAULT '{}'::jsonb,
    version             BIGINT NOT NULL DEFAULT 0,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at          TIMESTAMPTZ NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_chain_observation_tx_log
    ON commerce_payment_chain_observation (tenant_id, organization_id, chain, tx_hash, log_index)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_chain_observation_intent
    ON commerce_payment_chain_observation (tenant_id, organization_id, chain_intent_id);
CREATE INDEX IF NOT EXISTS idx_commerce_payment_chain_observation_status_block
    ON commerce_payment_chain_observation (tenant_id, organization_id, status, block_number);

COMMIT;
