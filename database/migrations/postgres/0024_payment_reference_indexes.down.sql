-- sdkwork:migration
-- id: 0024_payment_reference_indexes
-- engine: postgres
-- module: payment
-- purpose: Revert the reference/tenant supporting indexes.
-- reversible: true
-- rollback: down-migration
-- transactional: false
-- lock: share-update-exclusive (DROP INDEX CONCURRENTLY does not block reads/writes)
-- lock_timeout: 5s
-- statement_timeout: 60min

SET lock_timeout = '5s';
SET statement_timeout = '60min';

DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_provider_credential_provider_account_id;
DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_reconciliation_mismatch_run_id;
DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_merchant_provider_account_id;
DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_merchant_parent_merchant_id;
DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_merchant_app_binding_app_identity_id;
DROP INDEX CONCURRENTLY IF EXISTS idx_commerce_payment_merchant_app_binding_merchant_id;
