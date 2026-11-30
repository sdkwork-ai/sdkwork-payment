-- sdkwork:migration
-- id: 0016_payment_money_minor_units
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Restore the pre-migration NUMERIC(18,2) major-unit money columns.
--   Kept as the paired down migration for a local/dev rollback; the deployment
--   is greenfield and no production row ever carries the restored shape.
-- reversible: true
-- rollback: down-migration (restore the NUMERIC(18,2) money columns and drop the non-negative checks)
-- transactional: true
-- lock: heavyweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

ALTER TABLE commerce_payment_intent
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_intent_amount_non_negative;
ALTER TABLE commerce_payment_intent
    ALTER COLUMN amount TYPE NUMERIC(18,2) USING amount::NUMERIC(18,2);

ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_attempt_amount_non_negative;
ALTER TABLE commerce_payment_attempt
    ALTER COLUMN amount TYPE NUMERIC(18,2) USING amount::NUMERIC(18,2);

ALTER TABLE commerce_refund
    DROP CONSTRAINT IF EXISTS ck_commerce_refund_amount_non_negative;
ALTER TABLE commerce_refund
    ALTER COLUMN amount TYPE NUMERIC(18,2) USING amount::NUMERIC(18,2);

ALTER TABLE commerce_payment_route_rule
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_route_rule_amount_min_non_negative;
ALTER TABLE commerce_payment_route_rule
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_route_rule_amount_max_non_negative;
ALTER TABLE commerce_payment_route_rule
    ALTER COLUMN amount_min TYPE NUMERIC(18,2) USING amount_min::NUMERIC(18,2);
ALTER TABLE commerce_payment_route_rule
    ALTER COLUMN amount_max TYPE NUMERIC(18,2) USING amount_max::NUMERIC(18,2);

ALTER TABLE commerce_payment_reconciliation_run
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_run_difference_non_negative;
ALTER TABLE commerce_payment_reconciliation_run
    ALTER COLUMN total_difference_amount TYPE NUMERIC(18,2)
        USING total_difference_amount::NUMERIC(18,2);

ALTER TABLE commerce_payment_event
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_event_amount_non_negative;
ALTER TABLE commerce_payment_event
    ALTER COLUMN amount TYPE NUMERIC(18,2) USING amount::NUMERIC(18,2);

ALTER TABLE commerce_payment_reconciliation_mismatch
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_mismatch_local_amount_non_negative;
ALTER TABLE commerce_payment_reconciliation_mismatch
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_mismatch_provider_amount_non_negative;
ALTER TABLE commerce_payment_reconciliation_mismatch
    ALTER COLUMN local_amount TYPE NUMERIC(18,2) USING local_amount::NUMERIC(18,2);
ALTER TABLE commerce_payment_reconciliation_mismatch
    ALTER COLUMN provider_amount TYPE NUMERIC(18,2) USING provider_amount::NUMERIC(18,2);

COMMIT;
