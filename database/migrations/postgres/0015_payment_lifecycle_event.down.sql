BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_event_tenant_time;
DROP INDEX IF EXISTS idx_commerce_payment_event_refund;
DROP INDEX IF EXISTS idx_commerce_payment_event_intent;
DROP TABLE IF EXISTS commerce_payment_event;

COMMIT;
