-- Stablecoin on-chain rail checkout scene policies (provider onchain).
-- Inactive by default until the onchain adapter/watcher ships and an operator
-- enables the asset/method/channel.
INSERT INTO commerce_payment_checkout_scene_policy (
    id, tenant_id, organization_id, scene, app_architecture, os_family,
    payment_method, product_code, status, priority, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-checkout-scene-stablecoin-usdt-trc20-web',   '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdt_trc20',   'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdt-erc20-web',   '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdt_erc20',   'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdt-bep20-web',   '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdt_bep20',   'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdc-erc20-web',   '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdc_erc20',   'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdc-polygon-web', '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdc_polygon', 'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdc-base-web',    '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdc_base',    'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdc-arbitrum-web','100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdc_arbitrum','inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stablecoin-usdc-solana-web',  '100001', '0', 'checkout', 'web', 'any', 'onchain', 'stablecoin_usdc_solana',  'inactive', 100, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;
