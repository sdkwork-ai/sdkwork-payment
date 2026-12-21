-- sdkwork:migration
-- id: 0020_payment_deposit_address
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Reverse the additive stablecoin deposit address pool table.
-- reversible: true
-- rollback: up-migration
-- transactional: true
-- lock: lightweight
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP INDEX IF EXISTS idx_commerce_payment_deposit_address_asset_status;
DROP INDEX IF EXISTS uq_commerce_payment_deposit_address_chain_address;
DROP TABLE IF EXISTS commerce_payment_deposit_address;

COMMIT;
