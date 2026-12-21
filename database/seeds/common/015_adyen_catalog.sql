-- Adyen catalog: provider inventory, payment methods, channels and checkout
-- scene policies. All disabled by default (inactive) until an operator stores
-- the Adyen API key / merchant account / HMAC webhook key and enables them.
-- The adapter itself is registered only when credentials are configured.
INSERT INTO commerce_payment_provider (
    id, tenant_id, organization_id, provider_code, display_name, provider_type,
    supported_countries, supported_currencies, status, sort_order,
    created_at, updated_at
)
VALUES
    ('bootstrap-provider-adyen', '100001', '0', 'adyen', 'Adyen', 'card', '["NL","DE","FR","GB","US","CA","AU","SG","HK","JP","CN"]', '["EUR","USD","GBP","CAD","AUD","SGD","HKD","JPY","CNY"]', 'inactive', 700, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;

INSERT INTO commerce_payment_method (
    id, tenant_id, organization_id, method_key, display_name, provider_code,
    status, sort_order, scope, currency_code, country_code, metadata,
    idempotency_key, created_at, updated_at
)
VALUES
    ('bootstrap-payment-method-adyen-card',      '100001', '0', 'adyen_card',      'Adyen Card',      'adyen', 'inactive', 600, 'organization', 'EUR', 'NL', '{"bootstrap":true,"provider":"adyen"}', 'bootstrap-payment-method-adyen-card',      CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-adyen-apple-pay', '100001', '0', 'adyen_apple_pay', 'Adyen Apple Pay', 'adyen', 'inactive', 610, 'organization', 'EUR', 'NL', '{"bootstrap":true,"provider":"adyen"}', 'bootstrap-payment-method-adyen-apple-pay', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-adyen-google-pay','100001', '0', 'adyen_google_pay','Adyen Google Pay','adyen', 'inactive', 620, 'organization', 'EUR', 'NL', '{"bootstrap":true,"provider":"adyen"}', 'bootstrap-payment-method-adyen-google-pay',CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-payment-method-adyen-ideal',     '100001', '0', 'adyen_ideal',     'Adyen iDEAL',     'adyen', 'inactive', 630, 'organization', 'EUR', 'NL', '{"bootstrap":true,"provider":"adyen"}', 'bootstrap-payment-method-adyen-ideal',     CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;

INSERT INTO commerce_payment_channel (
    id, tenant_id, organization_id, channel_no, channel_name, provider_account_id,
    method_id, provider_code, scene_code, currency_code, country_code, status,
    priority, sort_order, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-adyen-channel-card-web',      '100001', '0', 'adyen-card-web',      'Adyen Card Web',      NULL, 'bootstrap-payment-method-adyen-card',      'adyen', 'web', 'EUR', 'NL', 'inactive', 100, 600, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-adyen-channel-apple-pay-web', '100001', '0', 'adyen-apple-pay-web', 'Adyen Apple Pay Web', NULL, 'bootstrap-payment-method-adyen-apple-pay', 'adyen', 'web', 'EUR', 'NL', 'inactive', 100, 610, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-adyen-channel-google-pay-web','100001', '0', 'adyen-google-pay-web','Adyen Google Pay Web',NULL, 'bootstrap-payment-method-adyen-google-pay','adyen', 'web', 'EUR', 'NL', 'inactive', 100, 620, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-adyen-channel-ideal-web',     '100001', '0', 'adyen-ideal-web',     'Adyen iDEAL Web',     NULL, 'bootstrap-payment-method-adyen-ideal',     'adyen', 'web', 'EUR', 'NL', 'inactive', 100, 630, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;

INSERT INTO commerce_payment_checkout_scene_policy (
    id, tenant_id, organization_id, scene, app_architecture, os_family,
    payment_method, product_code, status, priority, metadata, created_at, updated_at
)
VALUES
    ('bootstrap-checkout-scene-adyen-card-web',      '100001', '0', 'checkout', 'web', 'any', 'adyen', 'adyen_card',      'inactive', 100, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-adyen-apple-pay-web', '100001', '0', 'checkout', 'web', 'any', 'adyen', 'adyen_apple_pay', 'inactive', 100, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-adyen-google-pay-web','100001', '0', 'checkout', 'web', 'any', 'adyen', 'adyen_google_pay','inactive', 100, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP),
    ('bootstrap-checkout-scene-adyen-ideal-web',     '100001', '0', 'checkout', 'web', 'any', 'adyen', 'adyen_ideal',     'inactive', 100, '{"bootstrap":true,"provider":"adyen"}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
ON CONFLICT DO NOTHING;
