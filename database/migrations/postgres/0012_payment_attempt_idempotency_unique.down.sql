BEGIN;

DROP INDEX IF EXISTS ux_commerce_payment_attempt_idempotency;

CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_idempotency
    ON commerce_payment_attempt (tenant_id, owner_user_id, payment_intent_id, id)
    WHERE deleted_at IS NULL;

COMMIT;
