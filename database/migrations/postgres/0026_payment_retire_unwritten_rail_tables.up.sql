-- sdkwork:migration
-- id: 0026_payment_retire_unwritten_rail_tables
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Retire three never-written legacy rail tables:
--     * commerce_payment_webhook_delivery - webhook ingestion is owned by
--       commerce_payment_webhook_event; no runtime reader or writer used the
--       duplicate delivery table;
--     * commerce_payment_deposit_address and commerce_payment_chain_refund -
--       no runtime repository reads or writes these planned on-chain tables.
-- reversible: false
-- rollback: forward-fix
-- transactional: true
-- lock: exclusive
-- lock_timeout: 2s
-- statement_timeout: 30s

BEGIN;

DROP TABLE IF EXISTS commerce_payment_webhook_delivery;
DROP TABLE IF EXISTS commerce_payment_deposit_address;
DROP TABLE IF EXISTS commerce_payment_chain_refund;

COMMIT;
