-- Stablecoin payment methods for the direct on-chain rail (provider_code=onchain).
-- Disabled by default (status=inactive): the onchain adapter / watcher is not
-- implemented yet, so operators must enable these only after that rail ships.
-- Idempotent (ON CONFLICT DO NOTHING).
INSERT INTO commerce_payment_method (
    id, tenant_id, organization_id, method_key, display_name, provider_code,
    status, sort_order, scope, currency_code, country_code, metadata,
    idempotency_key, created_at, updated_at
)
VALUES
    ('bootstrap-payment-method-stablecoin-usdt-trc20',   '100001', '0', 'stablecoin_usdt_trc20',   'USDT (TRC-20)',  'onchain', 'inactive', 500, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdt_trc20"}',   'bootstrap-payment-method-stablecoin-usdt-trc20',   CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdt-erc20',   '100001', '0', 'stablecoin_usdt_erc20',   'USDT (ERC-20)',  'onchain', 'inactive', 510, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdt_erc20"}',   'bootstrap-payment-method-stablecoin-usdt-erc20',   CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdt-bep20',   '100001', '0', 'stablecoin_usdt_bep20',   'USDT (BEP-20)',  'onchain', 'inactive', 520, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdt_bep20"}',   'bootstrap-payment-method-stablecoin-usdt-bep20',   CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdc-erc20',   '100001', '0', 'stablecoin_usdc_erc20',   'USDC (ERC-20)',  'onchain', 'inactive', 530, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdc_erc20"}',   'bootstrap-payment-method-stablecoin-usdc-erc20',   CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdc-polygon', '100001', '0', 'stablecoin_usdc_polygon', 'USDC (Polygon)', 'onchain', 'inactive', 540, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdc_polygon"}', 'bootstrap-payment-method-stablecoin-usdc-polygon', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdc-base',    '100001', '0', 'stablecoin_usdc_base',    'USDC (Base)',    'onchain', 'inactive', 550, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdc_base"}',    'bootstrap-payment-method-stablecoin-usdc-base',    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdc-arbitrum','100001', '0', 'stablecoin_usdc_arbitrum','USDC (Arbitrum)','onchain', 'inactive', 560, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdc_arbitrum"}', 'bootstrap-payment-method-stablecoin-usdc-arbitrum', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-stablecoin-usdc-solana',  '100001', '0', 'stablecoin_usdc_solana',  'USDC (Solana)',  'onchain', 'inactive', 570, 'organization', 'USD', 'US', '{"bootstrap":true,"provider":"onchain","stablecoin":true,"assetId":"usdc_solana"}',  'bootstrap-payment-method-stablecoin-usdc-solana',  CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;
