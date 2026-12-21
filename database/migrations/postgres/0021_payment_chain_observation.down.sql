-- sdkwork:migration
-- id: 0021_payment_chain_observation
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive on-chain observation table.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_chain_observation_status_block;
DROP INDEX IF EXISTS idx_commerce_payment_chain_observation_intent;
DROP INDEX IF EXISTS uq_commerce_payment_chain_observation_tx_log;
DROP TABLE IF EXISTS commerce_payment_chain_observation;

COMMIT;
