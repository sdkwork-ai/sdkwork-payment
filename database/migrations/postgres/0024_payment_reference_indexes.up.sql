-- sdkwork:migration
-- id: 0024_payment_reference_indexes
-- engine: postgres
-- module: payment
-- purpose: Add leading supporting indexes for reference/foreign-key columns
--   and tenant-leading indexes for tenant-scoped tables without one
--   (DATABASE_SPEC.md sections 10.1 and 10.2, DB180).
-- reversible: true
-- rollback: down-migration
-- transactional: false
-- lock: share-update-exclusive (concurrent builds; does not block reads/writes)
-- lock_timeout: 5s
-- statement_timeout: 60min
--
-- Run each statement outside a transaction (CREATE INDEX CONCURRENTLY is
-- rejected inside one). An interrupted build may leave an invalid index; drop
-- that exact invalid index and rerun.

SET lock_timeout = '5s';
SET statement_timeout = '60min';

CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_provider_credential_provider_account_id
    ON commerce_payment_provider_credential (provider_account_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_reconciliation_mismatch_run_id
    ON commerce_payment_reconciliation_mismatch (run_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_merchant_provider_account_id
    ON commerce_payment_merchant (provider_account_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_merchant_parent_merchant_id
    ON commerce_payment_merchant (parent_merchant_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_merchant_app_binding_app_identity_id
    ON commerce_payment_merchant_app_binding (app_identity_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS idx_commerce_payment_merchant_app_binding_merchant_id
    ON commerce_payment_merchant_app_binding (merchant_id);
