-- Stablecoin on-chain rail checkout scene policy (provider onchain).
-- The scene-policy unique index is (tenant, org, scene, app_architecture,
-- os_family, payment_method): only ONE product_code per payment_method family
-- and platform is allowed, so this seed pins the web checkout default to
-- USDT-TRC20. Operators can switch the product or add other platforms; other
-- stablecoin assets are available through their methods/channels.
-- Inactive by default until the onchain adapter/watcher ships.
INSERT INTO commerce_payment_checkout_scene_policy (
    id, tenant_id, organization_id, scene, app_architecture, os_family,
    payment_method, product_code, status, priority, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-checkout-scene-stablecoin-onchain-web', '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdt_trc20', 'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;
