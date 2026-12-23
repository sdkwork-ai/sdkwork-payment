-- sdkwork:migration
-- id: 0023_payment_app_merchant_binding
-- engine: postgres
-- module: sdkwork-payment
-- purpose: Roll back the additive app/merchant relationship structures.
--   WeChat business AppIDs removed from provider metadata are not restored:
--   the migration is forward-only for those values.
-- reversible: true
-- rollback: down-migration - drops the additive app/merchant relationship structures.
-- transactional: true

BEGIN;

ALTER TABLE commerce_payment_provider_account
    DROP CONSTRAINT IF EXISTS ck_commerce_payment_provider_account_no_wechat_app_id;

ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_provider_account;
ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_merchant;
ALTER TABLE commerce_payment_attempt
    DROP CONSTRAINT IF EXISTS fk_commerce_payment_attempt_app_identity;
DROP INDEX IF EXISTS idx_commerce_payment_attempt_payment_identity;
ALTER TABLE commerce_payment_attempt
    DROP COLUMN IF EXISTS payment_product,
    DROP COLUMN IF EXISTS provider_account_id,
    DROP COLUMN IF EXISTS merchant_id,
    DROP COLUMN IF EXISTS provider_app_id,
    DROP COLUMN IF EXISTS app_identity_id;

DROP TABLE IF EXISTS commerce_payment_binding_product;
DROP TABLE IF EXISTS commerce_payment_merchant_app_binding;
DROP TABLE IF EXISTS commerce_payment_app_identity;
DROP TABLE IF EXISTS commerce_payment_merchant;

COMMIT;
