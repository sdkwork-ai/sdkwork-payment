-- Default checkout scene policy: which provider product serves a buyer context.
--
-- Without these rows every deployment has to configure the mapping before the
-- first payment. The defaults cover the supported app architectures and systems:
-- an iOS app uses the native WeChat/Alipay SDKs, browsers use the H5/PC products,
-- and a mini-program uses JSAPI. `any` is the wildcard, so an operator only adds a
-- row when a platform needs something different (Pad, Harmony, a new app shell).
--
-- Resolution order (see checkout_scene_policy.rs):
--   scene + architecture + os  ->  scene + architecture  ->  scene
INSERT INTO commerce_payment_checkout_scene_policy (
    id, tenant_id, organization_id, scene, app_architecture, os_family,
    payment_method, product_code, status, priority, metadata, created_at, updated_at
)
VALUES
    -- WeChat
    ('bootstrap-checkout-scene-wechat-web',         '100001', '0', 'checkout', 'web',           'any',     'wechat', 'wechat_h5',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-wechat-mp',          '100001', '0', 'checkout', 'mini_program',  'any',     'wechat', 'wechat_jsapi', 'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-wechat-app-ios',     '100001', '0', 'checkout', 'app',           'ios',     'wechat', 'wechat_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-wechat-app-android', '100001', '0', 'checkout', 'app',           'android', 'wechat', 'wechat_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-wechat-app-any',     '100001', '0', 'checkout', 'app',           'any',     'wechat', 'wechat_h5',    'active', 200, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    -- Alipay
    ('bootstrap-checkout-scene-alipay-web',         '100001', '0', 'checkout', 'web',           'any',     'alipay', 'alipay_pc',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-alipay-wap',         '100001', '0', 'checkout', 'h5',            'any',     'alipay', 'alipay_wap',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-alipay-app-ios',     '100001', '0', 'checkout', 'app',           'ios',     'alipay', 'alipay_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-alipay-app-android', '100001', '0', 'checkout', 'app',           'android', 'alipay', 'alipay_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-alipay-app-any',     '100001', '0', 'checkout', 'app',           'any',     'alipay', 'alipay_wap',   'active', 200, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    -- Stripe (card + wallet products)
    ('bootstrap-checkout-scene-stripe-web',         '100001', '0', 'checkout', 'web',           'any',     'stripe', 'stripe_card',  'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stripe-app-ios',     '100001', '0', 'checkout', 'app',           'ios',     'stripe', 'stripe_apple_pay',  'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stripe-app-android', '100001', '0', 'checkout', 'app',           'android', 'stripe', 'stripe_google_pay', 'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-stripe-app-any',     '100001', '0', 'checkout', 'app',           'any',     'stripe', 'stripe_card',  'active', 200, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;

-- The same platform matrix for the purchase scenes the order service actually
-- sends: membership subscriptions and points recharge. Without these rows a
-- membership purchase on any platform has no configured product.
INSERT INTO commerce_payment_checkout_scene_policy (
    id, tenant_id, organization_id, scene, app_architecture, os_family,
    payment_method, product_code, status, priority, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-scene-membership-wechat-web',     '100001', '0', 'membership',      'web',          'any',     'wechat', 'wechat_h5',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-wechat-mp',      '100001', '0', 'membership',      'mini_program', 'any',     'wechat', 'wechat_jsapi', 'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-wechat-ios',     '100001', '0', 'membership',      'app',          'ios',     'wechat', 'wechat_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-wechat-android', '100001', '0', 'membership',      'app',          'android', 'wechat', 'wechat_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-alipay-web',     '100001', '0', 'membership',      'web',          'any',     'alipay', 'alipay_pc',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-alipay-ios',     '100001', '0', 'membership',      'app',          'ios',     'alipay', 'alipay_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-membership-stripe-web',     '100001', '0', 'membership',      'web',          'any',     'stripe', 'stripe_card',  'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-wechat-web',       '100001', '0', 'points_recharge', 'web',          'any',     'wechat', 'wechat_h5',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-wechat-mp',        '100001', '0', 'points_recharge', 'mini_program', 'any',     'wechat', 'wechat_jsapi', 'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-wechat-ios',       '100001', '0', 'points_recharge', 'app',          'ios',     'wechat', 'wechat_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-alipay-web',       '100001', '0', 'points_recharge', 'web',          'any',     'alipay', 'alipay_pc',    'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-alipay-ios',       '100001', '0', 'points_recharge', 'app',          'ios',     'alipay', 'alipay_app',   'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-scene-recharge-stripe-web',       '100001', '0', 'points_recharge', 'web',          'any',     'stripe', 'stripe_card',  'active', 100, '{"bootstrap":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;

-- Stablecoin asset catalogue (disabled by default; enable per tenant after
-- configuring confirmations/tolerance in the admin console).
INSERT INTO commerce_payment_asset
    (id, tenant_id, organization_id, asset_id, symbol, chain, network, contract, decimals, confirmations, enabled, underpay_tolerance_bps, metadata)
VALUES
    ('bootstrap-stablecoin-asset-usdt-trc20',  '100001', '0', 'usdt_trc20',  'USDT', 'tron',     'TRC-20', 'TR7NHqjeKQxGTCi8q8ZY4pL8otSzgjLj6t', 6, 19, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdt-erc20',  '100001', '0', 'usdt_erc20',  'USDT', 'ethereum', 'ERC-20', '0xdAC17F958D2ee523a2206206994597C13D831ec7', 6, 12, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdt-bep20',  '100001', '0', 'usdt_bep20',  'USDT', 'bnb_chain','BEP-20', '0x55d398326f99059fF775485246999027B3197955', 18, 15, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdc-erc20',  '100001', '0', 'usdc_erc20',  'USDC', 'ethereum', 'ERC-20', '0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48', 6, 12, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdc-polygon','100001', '0', 'usdc_polygon','USDC', 'polygon',  'ERC-20', '0x3c499c542cEF5E3811e1192ce70d8cC03d5c3359', 6, 64, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdc-base',   '100001', '0', 'usdc_base',   'USDC', 'base',     'ERC-20', '0x833589fCD6eDb6E08f4c7C32D4f71b54bda02913', 6, 12, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdc-arbitrum','100001','0', 'usdc_arbitrum','USDC','arbitrum', 'ERC-20', '0xaf88d065e77c8cC2239327C5EDb3A432268e5831', 6, 12, false, 0, '{"bootstrap":true}'::jsonb),
    ('bootstrap-stablecoin-asset-usdc-solana', '100001', '0', 'usdc_solana', 'USDC', 'solana',   'SPL',    'EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v', 6, 32, false, 0, '{"bootstrap":true}'::jsonb)
ON CONFLICT DO NOTHING;
