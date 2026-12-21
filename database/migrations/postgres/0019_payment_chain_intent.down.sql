-- sdkwork:migration
-- id: 0019_payment_chain_intent
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive chain payment intent table.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_chain_intent_deposit_address;
DROP INDEX IF EXISTS idx_commerce_payment_chain_intent_status_expiry;
DROP INDEX IF EXISTS uq_commerce_payment_chain_intent_attempt;
DROP TABLE IF EXISTS commerce_payment_chain_intent;

COMMIT;
