BEGIN;

DROP INDEX IF EXISTS ux_commerce_payment_reconciliation_mismatch_attempt_kind;
DROP INDEX IF EXISTS idx_commerce_payment_reconciliation_mismatch_intent;
DROP INDEX IF EXISTS idx_commerce_payment_reconciliation_mismatch_run;
DROP TABLE IF EXISTS commerce_payment_reconciliation_mismatch;

ALTER TABLE commerce_payment_reconciliation_run
    DROP COLUMN IF EXISTS failure_reason;
ALTER TABLE commerce_payment_reconciliation_run
    DROP COLUMN IF EXISTS finished_at;
ALTER TABLE commerce_payment_reconciliation_run
    DROP COLUMN IF EXISTS started_at;

COMMIT;
