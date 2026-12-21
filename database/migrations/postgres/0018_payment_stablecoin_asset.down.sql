-- sdkwork:migration
-- id: 0018_payment_stablecoin_asset
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive stablecoin asset registry table.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_asset_symbol_chain;
DROP INDEX IF EXISTS uq_commerce_payment_asset_scope_chain_contract;
DROP INDEX IF EXISTS uq_commerce_payment_asset_scope_asset;
DROP TABLE IF EXISTS commerce_payment_asset;

COMMIT;
