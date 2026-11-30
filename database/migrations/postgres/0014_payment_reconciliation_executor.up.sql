-- sdkwork:migration
-- id: 0014_payment_reconciliation_executor
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Make a reconciliation run executable and its result reviewable.
--   The run row gains the execution lifecycle columns the bounded executor
--   writes (`started_at`, `finished_at`, `failure_reason`) and a durable
--   mismatch store records every provider divergence the executor observes.
--   Reconciliation never mutates an attempt or captured money: this migration
--   only adds a read-model table and run bookkeeping.
-- reversible: true
-- rollback: down-migration (drop the mismatch table and the executor run columns)
-- transactional: true
-- lock: heavyweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

-- Execution lifecycle. `updated_at` already exists and is the claim heartbeat:
-- a `running` run whose heartbeat is stale may be re-claimed after a crashed
-- process, so a run can never stay `running` forever.
ALTER TABLE commerce_payment_reconciliation_run
    ADD COLUMN IF NOT EXISTS started_at TIMESTAMPTZ NULL;
ALTER TABLE commerce_payment_reconciliation_run
    ADD COLUMN IF NOT EXISTS finished_at TIMESTAMPTZ NULL;
ALTER TABLE commerce_payment_reconciliation_run
    ADD COLUMN IF NOT EXISTS failure_reason TEXT NULL;

-- One row per observed divergence between a local payment attempt and the
-- provider's own trade. `payment_intent_id` / `payment_attempt_id` stay
-- nullable because `missing_local` is reserved for a future provider-statement
-- comparison: when the provider reports a trade the local tenant has no attempt
-- for, there is no local identity to point at. The current per-attempt executor
-- never produces that kind.
CREATE TABLE IF NOT EXISTS commerce_payment_reconciliation_mismatch (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    run_id                  TEXT NOT NULL
                            REFERENCES commerce_payment_reconciliation_run (id),
    payment_intent_id       TEXT NULL,
    payment_attempt_id      TEXT NULL,
    provider_code           TEXT NOT NULL,
    provider_transaction_id TEXT NULL,
    out_trade_no            TEXT NULL,
    mismatch_kind           TEXT NOT NULL
                            CHECK (mismatch_kind IN ('amount', 'currency', 'status', 'missing_local', 'missing_provider')),
    local_status            TEXT NULL
                            CHECK (local_status IS NULL OR local_status IN ('created', 'pending', 'processing', 'succeeded', 'failed', 'canceled', 'closed')),
    provider_status         TEXT NULL
                            CHECK (provider_status IS NULL OR provider_status IN ('pending', 'succeeded', 'failed', 'canceled', 'missing')),
    local_amount            NUMERIC(18,2) NOT NULL DEFAULT 0,
    provider_amount         NUMERIC(18,2) NULL,
    currency_code           TEXT NOT NULL DEFAULT 'CNY',
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_reconciliation_mismatch_run
    ON commerce_payment_reconciliation_mismatch (tenant_id, run_id, created_at, id);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_reconciliation_mismatch_intent
    ON commerce_payment_reconciliation_mismatch (tenant_id, payment_intent_id);

-- A re-executed run (stale claim recovery) repopulates the same facts; the
-- unique key keeps a retried execution idempotent instead of duplicating rows.
CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_reconciliation_mismatch_attempt_kind
    ON commerce_payment_reconciliation_mismatch (tenant_id, run_id, payment_attempt_id, mismatch_kind)
    WHERE payment_attempt_id IS NOT NULL;

COMMIT;
