-- Stablecoin asset catalogue for the direct on-chain stablecoin rail.
-- Disabled by default (enabled=false, underpay tolerance 0): enable per tenant
-- in the admin console after configuring confirmations and tolerance.
-- Idempotent (ON CONFLICT DO NOTHING) so repeated dev/test seed runs are safe.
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
