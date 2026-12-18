-- sdkwork:migration
-- id: 0017_payment_refund_purpose
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Persist the explicit refund purpose so the dedicated membership
--   seat-shrink partial refund can be distinguished from generic entitlement
--   refunds on provider submission retries. Only `membership_seat_shrink`
--   refunds may be created or submitted for a membership/subscription order,
--   and only after the payment repository verifies the linked order refund
--   request, committed shrink receipt, frozen obligation/quote and captured
--   payment attempt.
-- reversible: true
-- rollback: down-migration - drops the additive purpose column; every existing
--   refund keeps the generic `order_refund` semantics.
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s
-- backfill: none - the default `order_refund` keeps existing rows generic.

BEGIN;

ALTER TABLE commerce_refund
    ADD COLUMN IF NOT EXISTS refund_purpose TEXT NOT NULL DEFAULT 'order_refund';
ALTER TABLE commerce_refund
    DROP CONSTRAINT IF EXISTS ck_commerce_refund_refund_purpose;
ALTER TABLE commerce_refund
    ADD CONSTRAINT ck_commerce_refund_refund_purpose
    CHECK (refund_purpose IN ('order_refund', 'membership_seat_shrink'));

COMMIT;
