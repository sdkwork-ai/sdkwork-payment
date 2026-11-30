-- sdkwork:migration
-- id: 0015_payment_lifecycle_event
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Add the append-only payment lifecycle event store.
--   Intent, attempt, and refund status transitions previously left no durable
--   event row: only `commerce_refund_event` existed, so a finance operator
--   could not reconstruct who or what changed a payment. Every lifecycle
--   transition now writes one bounded row in the same transaction as the
--   status change. The table is never updated or deleted by application code.
-- reversible: true
-- rollback: down-migration (drop the lifecycle event table and its indexes)
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

CREATE TABLE IF NOT EXISTS commerce_payment_event (
    id                      TEXT PRIMARY KEY,
    tenant_id               TEXT NOT NULL,
    organization_id         TEXT NOT NULL DEFAULT '0',
    payment_intent_id       TEXT NOT NULL,
    payment_attempt_id      TEXT NULL,
    refund_id               TEXT NULL,
    event_type              TEXT NOT NULL
                            CHECK (event_type IN (
                                'intent_created',
                                'attempt_created',
                                'attempt_processing',
                                'attempt_succeeded',
                                'attempt_failed',
                                'attempt_canceled',
                                'attempt_closed',
                                'refund_created',
                                'refund_processing',
                                'refund_succeeded',
                                'refund_failed'
                            )),
    from_status             TEXT NULL,
    to_status               TEXT NOT NULL,
    provider_code           TEXT NULL,
    provider_transaction_id TEXT NULL,
    out_trade_no            TEXT NULL,
    amount                  NUMERIC(18,2) NOT NULL,
    currency_code           TEXT NOT NULL,
    source                  TEXT NOT NULL
                            CHECK (source IN (
                                'owner_checkout',
                                'provider_callback',
                                'admin',
                                'reconciliation',
                                'system'
                            )),
    actor_id                TEXT NULL,
    payload_json            JSONB NOT NULL DEFAULT '{}'::jsonb
                            CHECK (octet_length(payload_json::text) <= 16384),
    created_at              TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_event_intent
    ON commerce_payment_event (tenant_id, payment_intent_id, created_at, id);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_event_refund
    ON commerce_payment_event (tenant_id, refund_id, created_at, id);

CREATE INDEX IF NOT EXISTS idx_commerce_payment_event_tenant_time
    ON commerce_payment_event (tenant_id, created_at, id);

COMMIT;
