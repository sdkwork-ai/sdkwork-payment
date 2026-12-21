-- sdkwork:migration
-- id: 0019_payment_chain_intent
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the chain payment intent table (expected stablecoin amount in
--   token base units, fiat quote, deposit address/memo, confirmation state
--   machine awaiting_deposit/seen/confirming/confirmed/settled plus exception
--   states) for the direct on-chain stablecoin rail.
-- reversible: true
-- rollback: down-migration - drops the chain payment intent table and indexes.
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - new table.

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_chain_intent (
    id                          TEXT PRIMARY KEY,
    tenant_id                   TEXT NOT NULL,
    organization_id             TEXT NOT NULL DEFAULT '0',
    payment_attempt_id          TEXT NOT NULL,
    asset_id                    TEXT NOT NULL,
    chain                       TEXT NOT NULL,
    expected_amount_base_units  TEXT NOT NULL,
    fiat_amount_minor           BIGINT NOT NULL,
    fiat_currency               TEXT NOT NULL,
    quoted_rate                 TEXT NULL,
    deposit_address             TEXT NULL,
    deposit_memo                TEXT NULL,
    status                      TEXT NOT NULL DEFAULT 'awaiting_deposit'
                                CHECK (status IN (
                                    'awaiting_deposit', 'seen', 'confirming', 'confirmed',
                                    'settled', 'underpaid', 'overpaid', 'late', 'expired',
                                    'wrong_asset'
                                )),
    expires_at                  TIMESTAMPTZ NULL,
    version                     BIGINT NOT NULL DEFAULT 0,
    created_at                  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at                  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    deleted_at                  TIMESTAMPTZ NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_commerce_payment_chain_intent_attempt
    ON commerce_payment_chain_intent (tenant_id, organization_id, payment_attempt_id)
    WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_commerce_payment_chain_intent_status_expiry
    ON commerce_payment_chain_intent (tenant_id, organization_id, status, expires_at);
CREATE INDEX IF NOT EXISTS idx_commerce_payment_chain_intent_deposit_address
    ON commerce_payment_chain_intent (tenant_id, organization_id, deposit_address);

COMMIT;
