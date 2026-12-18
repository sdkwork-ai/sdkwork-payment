-- sdkwork:migration
-- id: 0017_payment_refund_purpose
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive refund purpose column.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

ALTER TABLE commerce_refund
    DROP CONSTRAINT IF EXISTS ck_commerce_refund_refund_purpose;
ALTER TABLE commerce_refund
    DROP COLUMN IF EXISTS refund_purpose;

COMMIT;
