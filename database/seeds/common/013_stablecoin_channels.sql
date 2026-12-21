-- Stablecoin on-chain rail channels (provider_code=onchain). Disabled by
-- default (status=inactive) until the onchain adapter/watcher ships.
-- provider_account_id stays NULL until an operator binds an onchain account.
INSERT INTO commerce_payment_channel (
    id, tenant_id, organization_id, channel_no, channel_name, provider_account_id,
    method_id, provider_code, scene_code, currency_code, country_code, status,
    priority, sort_order, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-stablecoin-channel-usdt-trc20-web',   '100001', '0', 'stablecoin-usdt-trc20-web',   'USDT (TRC-20) Web',   NULL, 'bootstrap-payment-method-stablecoin-usdt-trc20',   'onchain', 'web', 'USD', 'US', 'inactive', 100, 500, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdt-erc20-web',   '100001', '0', 'stablecoin-usdt-erc20-web',   'USDT (ERC-20) Web',   NULL, 'bootstrap-payment-method-stablecoin-usdt-erc20',   'onchain', 'web', 'USD', 'US', 'inactive', 100, 510, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdt-bep20-web',   '100001', '0', 'stablecoin-usdt-bep20-web',   'USDT (BEP-20) Web',   NULL, 'bootstrap-payment-method-stablecoin-usdt-bep20',   'onchain', 'web', 'USD', 'US', 'inactive', 100, 520, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdc-erc20-web',   '100001', '0', 'stablecoin-usdc-erc20-web',   'USDC (ERC-20) Web',   NULL, 'bootstrap-payment-method-stablecoin-usdc-erc20',   'onchain', 'web', 'USD', 'US', 'inactive', 100, 530, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdc-polygon-web', '100001', '0', 'stablecoin-usdc-polygon-web', 'USDC (Polygon) Web',  NULL, 'bootstrap-payment-method-stablecoin-usdc-polygon', 'onchain', 'web', 'USD', 'US', 'inactive', 100, 540, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdc-base-web',    '100001', '0', 'stablecoin-usdc-base-web',    'USDC (Base) Web',     NULL, 'bootstrap-payment-method-stablecoin-usdc-base',    'onchain', 'web', 'USD', 'US', 'inactive', 100, 550, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdc-arbitrum-web','100001', '0', 'stablecoin-usdc-arbitrum-web','USDC (Arbitrum) Web', NULL, 'bootstrap-payment-method-stablecoin-usdc-arbitrum','onchain', 'web', 'USD', 'US', 'inactive', 100, 560, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-stablecoin-channel-usdc-solana-web',  '100001', '0', 'stablecoin-usdc-solana-web',  'USDC (Solana) Web',   NULL, 'bootstrap-payment-method-stablecoin-usdc-solana',  'onchain', 'web', 'USD', 'US', 'inactive', 100, 570, '{"bootstrap":true,"provider":"onchain","stablecoin":true}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;
