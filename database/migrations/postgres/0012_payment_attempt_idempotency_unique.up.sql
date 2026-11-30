-- sdkwork:migration
-- id: 0012_payment_attempt_idempotency_unique
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Enforce payment-attempt idempotency at the database boundary.
--   The historical index `ux_commerce_payment_attempt_idempotency` was keyed on
--   `(tenant_id, owner_user_id, payment_intent_id, id)`; because `id` is the
--   primary key the index could never reject a duplicate, so two rows carrying
--   the same business idempotency key could both be persisted. It is replaced
--   with a unique index on `(tenant_id, payment_intent_id, idempotency_key)`.
--   `idempotency_key` is declared NOT NULL by the baseline and added with a
--   NOT NULL default by the self-heal ALTER, so no live row is NULL there; the
--   predicate still guards an older/pre-created table shape and keeps the
--   soft-delete convention of the other idempotency indexes. Creation fails
--   loudly if legacy data already contains duplicate keys; deduplication is a
--   data fix that must precede this migration.
-- reversible: true
-- rollback: down-migration (restore the previous non-constraining index)
-- transactional: true
-- lock: heavyweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS ux_commerce_payment_attempt_idempotency;

CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_idempotency
    ON commerce_payment_attempt (tenant_id, payment_intent_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL AND deleted_at IS NULL;

COMMIT;
