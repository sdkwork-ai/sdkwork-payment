-- sdkwork:migration
-- id: 0022_payment_chain_refund
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the on-chain stablecoin refund record (destination address,
--   amount in token base units, broadcast tx hash, requested/submitted/
--   confirmed/failed/rejected state).
-- reversible: true
-- rollback: down-migration - drops the chain refund table and indexes.
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - new table.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_chain_refund (
    id                  TEXT PRIMARY KEY,
    tenant_id           TEXT NOT NULL,
    organization_id     TEXT NOT NULL DEFAULT '0',
    payment_attempt_id  TEXT NULL,
    chain_intent_id     TEXT NULL,
    refund_no           TEXT NOT NULL,
    asset_id            TEXT NOT NULL,
    chain               TEXT NOT NULL,
    destination_address TEXT NOT NULL,
    amount_base_units   TEXT NOT NULL,
    tx_hash             TEXT NULL,
    status              TEXT NOT NULL DEFAULT 'requested'
                        CHECK (status IN ('requested', 'submitted', 'confirmed', 'failed', 'rejected')),
    reason              TEXT NULL,
    metadata            JSONB NOT NULL DEFAULT '{}'::jsonb,
    version             BIGINT NOT NULL DEFAULT 0,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at          TIMESTAMPTZ NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_chain_refund_no
    ON commerce_payment_chain_refund (tenant_id, organization_id, refund_no)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_chain_refund_status
    ON commerce_payment_chain_refund (tenant_id, organization_id, status);

COMMIT;
