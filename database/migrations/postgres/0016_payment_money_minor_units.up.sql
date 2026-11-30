-- sdkwork:migration
-- id: 0016_payment_money_minor_units
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Store every payment money column as an integer minor-unit BIGINT.
--   Payment amounts were NUMERIC(18,2) major-unit decimals, which forces every
--   reader to guess whether a stored value is major or minor units and makes a
--   scale mistake (a 100x overcharge) undetectable. The order module already
--   stores NUMERIC(20,0) minor units, so the payment schema now agrees with it
--   and with DATABASE_SPEC.md section 14 / DB094: money is an exact integer
--   amount in the currency's smallest unit, and rounding happens only at the
--   display boundary. Each converted column gains a non-negative CHECK; this is
--   a payment invariant (a negative charge/refund/difference is never valid).
--   The deployment is greenfield (the system is not live, no production rows
--   exist) and no legacy decimal row is preserved or dual-read. The
--   `ROUND(column)::BIGINT` USING clause keeps the conversion well-defined for
--   any development row created before this change.
-- reversible: true
-- rollback: down-migration (restore the NUMERIC(18,2) money columns and drop the non-negative checks)
-- transactional: true
-- lock: heavyweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

-- Captured money: the intent/attempt/refund amount a buyer was charged.
ALTER TABLE commerce_payment_intent
    ALTER COLUMN amount TYPE BIGINT USING ROUND(amount)::BIGINT;
ALTER TABLE commerce_payment_intent
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_intent_amount_non_negative;
ALTER TABLE commerce_payment_intent
    ADD CONSTRAINT ck_commerce_payment_intent_amount_non_negative CHECK (amount >= 0);

ALTER TABLE commerce_payment_attempt
    ALTER COLUMN amount TYPE BIGINT USING ROUND(amount)::BIGINT;
ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_attempt_amount_non_negative;
ALTER TABLE commerce_payment_attempt
    ADD CONSTRAINT ck_commerce_payment_attempt_amount_non_negative CHECK (amount >= 0);

ALTER TABLE commerce_refund
    ALTER COLUMN amount TYPE BIGINT USING ROUND(amount)::BIGINT;
ALTER TABLE commerce_refund
    DROP CONSTRAINT IF EXISTS ck_commerce_refund_amount_non_negative;
ALTER TABLE commerce_refund
    ADD CONSTRAINT ck_commerce_refund_amount_non_negative CHECK (amount >= 0);

-- Routing bounds: optional minor-unit thresholds, so NULL and >= 0 are both valid.
ALTER TABLE commerce_payment_route_rule
    ALTER COLUMN amount_min TYPE BIGINT USING ROUND(amount_min)::BIGINT;
ALTER TABLE commerce_payment_route_rule
    ALTER COLUMN amount_max TYPE BIGINT USING ROUND(amount_max)::BIGINT;
ALTER TABLE commerce_payment_route_rule
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_route_rule_amount_min_non_negative;
ALTER TABLE commerce_payment_route_rule
    ADD CONSTRAINT ck_commerce_payment_route_rule_amount_min_non_negative
        CHECK (amount_min IS NULL OR amount_min >= 0);
ALTER TABLE commerce_payment_route_rule
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_route_rule_amount_max_non_negative;
ALTER TABLE commerce_payment_route_rule
    ADD CONSTRAINT ck_commerce_payment_route_rule_amount_max_non_negative
        CHECK (amount_max IS NULL OR amount_max >= 0);

-- Reconciliation totals: absolute difference sums in minor units.
ALTER TABLE commerce_payment_reconciliation_run
    ALTER COLUMN total_difference_amount TYPE BIGINT USING ROUND(total_difference_amount)::BIGINT;
ALTER TABLE commerce_payment_reconciliation_run
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_run_difference_non_negative;
ALTER TABLE commerce_payment_reconciliation_run
    ADD CONSTRAINT ck_commerce_payment_reconciliation_run_difference_non_negative
        CHECK (total_difference_amount >= 0);

-- Audit trail: the amount recorded on each lifecycle event.
ALTER TABLE commerce_payment_event
    ALTER COLUMN amount TYPE BIGINT USING ROUND(amount)::BIGINT;
ALTER TABLE commerce_payment_event
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_event_amount_non_negative;
ALTER TABLE commerce_payment_event
    ADD CONSTRAINT ck_commerce_payment_event_amount_non_negative CHECK (amount >= 0);

-- Reconciliation mismatches: local and (optional) provider minor-unit amounts.
ALTER TABLE commerce_payment_reconciliation_mismatch
    ALTER COLUMN local_amount TYPE BIGINT USING ROUND(local_amount)::BIGINT;
ALTER TABLE commerce_payment_reconciliation_mismatch
    ALTER COLUMN provider_amount TYPE BIGINT USING ROUND(provider_amount)::BIGINT;
ALTER TABLE commerce_payment_reconciliation_mismatch
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_mismatch_local_amount_non_negative;
ALTER TABLE commerce_payment_reconciliation_mismatch
    ADD CONSTRAINT ck_commerce_payment_reconciliation_mismatch_local_amount_non_negative
        CHECK (local_amount >= 0);
ALTER TABLE commerce_payment_reconciliation_mismatch
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_reconciliation_mismatch_provider_amount_non_negative;
ALTER TABLE commerce_payment_reconciliation_mismatch
    ADD CONSTRAINT ck_commerce_payment_reconciliation_mismatch_provider_amount_non_negative
        CHECK (provider_amount IS NULL OR provider_amount >= 0);

COMMIT;
