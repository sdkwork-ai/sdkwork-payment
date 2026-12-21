-- sdkwork:migration
-- id: 0022_payment_chain_refund
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive on-chain refund table.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_chain_refund_status;
DROP INDEX IF EXISTS uq_commerce_payment_chain_refund_no;
DROP TABLE IF EXISTS commerce_payment_chain_refund;

COMMIT;
