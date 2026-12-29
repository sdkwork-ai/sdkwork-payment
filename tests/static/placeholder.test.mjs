import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const seedRoot = path.join(root, "database", "seeds");
const baselineRoot = path.join(root, "database", "ddl", "baseline", "postgres");
const migrationRoot = path.join(root, "database", "migrations", "postgres");

async function readSeed(relativePath) {
  return readFile(path.join(seedRoot, relativePath), "utf8");
}

async function readPaymentDdl() {
  const baselineFiles = (await readdir(baselineRoot)).filter((name) =>
    name.endsWith(".sql"),
  );
  const migrationFiles = (await readdir(migrationRoot)).filter((name) =>
    name.endsWith(".up.sql"),
  );
  const baseline = await Promise.all(
    baselineFiles.map((name) => readFile(path.join(baselineRoot, name), "utf8")),
  );
  const migrations = await Promise.all(
    migrationFiles.map((name) => readFile(path.join(migrationRoot, name), "utf8")),
  );
  return [...baseline, ...migrations].join("\n");
}

test("payment seed profiles select a complete and safe environment template", async () => {
  const manifest = JSON.parse(await readSeed("seed.manifest.json"));

  const sharedCatalogSeeds = [
    "011_stablecoin_asset_catalog.sql",
    "012_stablecoin_methods.sql",
    "013_stablecoin_channels.sql",
    "014_stablecoin_scene_policy.sql",
    "015_adyen_catalog.sql",
  ];
  assert.deepEqual(manifest.profiles.standard.common, [
    "001_payment_method_catalog.sql",
    "002_production_templates.sql",
    "006_upgrade_bootstrap_templates.sql",
    "005_production_sandbox_template.sql",
    "008_production_recharge_checkout_wechat_pay.sql",
    "009_production_recharge_checkout_alipay.sql",
    "010_checkout_scene_policy.sql",
    ...sharedCatalogSeeds,
  ]);
  assert.deepEqual(manifest.profiles.production.common, manifest.profiles.standard.common);
  assert.deepEqual(manifest.profiles.development.common, [
    "001_payment_method_catalog.sql",
    "002_production_templates.sql",
    "006_upgrade_bootstrap_templates.sql",
    "003_development_templates.sql",
    "008_development_recharge_checkout_wechat_pay.sql",
    "009_development_recharge_checkout_alipay.sql",
    "010_checkout_scene_policy.sql",
    ...sharedCatalogSeeds,
  ]);
  assert.deepEqual(manifest.profiles.test.common, [
    "001_payment_method_catalog.sql",
    "002_production_templates.sql",
    "006_upgrade_bootstrap_templates.sql",
    "004_test_templates.sql",
    "008_test_recharge_checkout_wechat_pay.sql",
    "009_test_recharge_checkout_alipay.sql",
    "010_checkout_scene_policy.sql",
    ...sharedCatalogSeeds,
  ]);
});

test("payment seeds keep real PSP accounts gated and sandbox profiles operable", async () => {
  const [
    catalog,
    externalTemplates,
    productionSandbox,
    development,
    testProfile,
    upgrade,
    productionRecharge,
    developmentRecharge,
    testRecharge,
  ] =
    await Promise.all([
      readSeed("common/001_payment_method_catalog.sql"),
      readSeed("common/002_production_templates.sql"),
      readSeed("common/005_production_sandbox_template.sql"),
      readSeed("common/003_development_templates.sql"),
      readSeed("common/004_test_templates.sql"),
      readSeed("common/006_upgrade_bootstrap_templates.sql"),
      readSeed("common/008_production_recharge_checkout_wechat_pay.sql"),
      readSeed("common/008_development_recharge_checkout_wechat_pay.sql"),
      readSeed("common/008_test_recharge_checkout_wechat_pay.sql"),
    ]);

  for (const methodKey of ["stripe_card", "alipay_qr", "wechat_native"]) {
    assert.match(catalog, new RegExp(`'${methodKey}'`));
  }
  assert.match(catalog, /'wechat_native'[^\n]*'active'/);
  assert.match(externalTemplates, /bootstrap-payment-channel-wechat-native[^\n]*'active'/);
  // The production sandbox template seeds sandbox_test ACTIVE on purpose:
  // the sandbox adapter is local-only (no real PSP call) and the unsigned
  // sandbox webhook registration is disabled outside dev/test environments.
  assert.match(productionSandbox, /'sandbox_test'[\s\S]*'active'/);
  assert.match(productionSandbox, /'sandbox'/);
  assert.match(externalTemplates, /database:primary_secret/);
  assert.match(externalTemplates, /database:webhook_secret/);
  assert.match(externalTemplates, /database:certificate/);
  // Bootstrap accounts carry explicit production-format demo identifiers the
  // operator replaces in Provider Accounts; no live secret material is ever
  // seeded (asserted below), and credentials stay database-encrypted refs.
  assert.match(externalTemplates, /'1900977762'/);
  assert.match(externalTemplates, /merchantSerialNo/);
  assert.match(externalTemplates, /"appId"/);
  assert.doesNotMatch(externalTemplates, /sk_live_|BEGIN (?:RSA )?PRIVATE KEY/);
  assert.match(development, /'sandbox_test'[\s\S]*'active'/);
  assert.match(testProfile, /'sandbox_test'[\s\S]*'active'/);
  assert.match(upgrade, /'1900977762'/);
  assert.match(productionRecharge, /'wechat_pay'[\s\S]*bootstrap-payment-provider-wechat-pay/);
  assert.match(developmentRecharge, /'wechat_pay'[\s\S]*bootstrap-payment-provider-sandbox/);
  assert.match(testRecharge, /'wechat_pay'[\s\S]*bootstrap-payment-provider-sandbox/);

  for (const [name, sql] of [
    ["production sandbox", productionSandbox],
    ["development sandbox", development],
    ["test sandbox", testProfile],
    ["production recharge", productionRecharge],
    ["development recharge", developmentRecharge],
    ["test recharge", testRecharge],
  ]) {
    assert.doesNotMatch(sql, /'100001',\s*'100002'/, name);
    assert.match(sql, /'100001',\s*'0'/, name);
  }

  assert.match(
    upgrade,
    /SET organization_id = '0'[\s\S]*AND organization_id = '100002'/,
  );
  assert.doesNotMatch(
    upgrade,
    /SET organization_id = '100002'[\s\S]*AND organization_id = '0'/,
  );
});

test("payment JSON seeds preserve PostgreSQL jsonb and SQLite portability", async () => {
  const seedFiles = [
    "common/001_payment_method_catalog.sql",
    "common/002_production_templates.sql",
    "common/003_development_templates.sql",
    "common/004_test_templates.sql",
    "common/005_production_sandbox_template.sql",
    "common/008_production_recharge_checkout_wechat_pay.sql",
    "common/008_development_recharge_checkout_wechat_pay.sql",
    "common/008_test_recharge_checkout_wechat_pay.sql",
  ];

  for (const relativePath of seedFiles) {
    const sql = await readSeed(relativePath);
    assert.doesNotMatch(sql, /WITH\s+seed\s*\(/i, relativePath);
    assert.match(sql, /ON\s+CONFLICT\s+DO\s+NOTHING/i, relativePath);
  }

  const upgrade = await readSeed("common/006_upgrade_bootstrap_templates.sql");
  assert.doesNotMatch(upgrade, /json_(?:set|patch|extract)/i);
});

test("payment attempt idempotency is enforced by a real database unique key", async () => {
  const ddl = await readPaymentDdl();

  // The historical index keyed its last column on the primary key (`id`), so it
  // could never reject a duplicate. The shipped unique index must cover the
  // business idempotency identity instead.
  assert.match(
    ddl,
    /CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_idempotency\s+ON commerce_payment_attempt \(tenant_id, organization_id, payment_intent_id, idempotency_key\)/,
    "ux_commerce_payment_attempt_idempotency must uniquely key (tenant_id, organization_id, payment_intent_id, idempotency_key)",
  );
  assert.match(
    ddl,
    /CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_attempt_provider_trade\s+ON commerce_payment_attempt \(tenant_id, organization_id, provider_code, out_trade_no\)/,
    "ux_commerce_payment_attempt_provider_trade must uniquely key (tenant_id, organization_id, provider_code, out_trade_no)",
  );
  assert.match(
    ddl,
    /CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_refund_idempotency\s+ON commerce_refund \(tenant_id, organization_id, order_id, idempotency_key\)/,
    "ux_commerce_refund_idempotency must uniquely key (tenant_id, organization_id, order_id, idempotency_key)",
  );
  assert.match(
    ddl,
    /CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_webhook_event_event_id\s+ON commerce_payment_webhook_event \(tenant_id, organization_id, event_id\)/,
    "ux_commerce_payment_webhook_event_event_id must uniquely key (tenant_id, organization_id, event_id)",
  );
  assert.match(
    ddl,
    /CREATE UNIQUE INDEX IF NOT EXISTS ux_commerce_payment_webhook_delivery_event\s+ON commerce_payment_webhook_delivery \(tenant_id, organization_id, provider_code, event_id\)/,
    "ux_commerce_payment_webhook_delivery_event must uniquely key (tenant_id, organization_id, provider_code, event_id)",
  );
  assert.match(
    ddl,
    /DROP INDEX IF EXISTS ux_commerce_payment_attempt_idempotency/,
    "the non-constraining legacy index must be replaced by the new migration",
  );
});

test("payment captured-money identity is guarded by immutability triggers", async () => {
  const ddl = await readPaymentDdl();

  for (const [trigger, table] of [
    ["trg_commerce_payment_intent_money_immutable", "commerce_payment_intent"],
    ["trg_commerce_payment_attempt_money_immutable", "commerce_payment_attempt"],
  ]) {
    assert.match(
      ddl,
      new RegExp(
        `CREATE TRIGGER ${trigger}\\s+BEFORE UPDATE ON ${table}\\s+FOR EACH ROW\\s+EXECUTE FUNCTION`,
      ),
      `${trigger} must exist on ${table}`,
    );
  }

  for (const column of ["amount", "currency_code", "order_id", "out_trade_no"]) {
    assert.match(
      ddl,
      new RegExp(`NEW\\.${column} IS DISTINCT FROM OLD\\.${column}`),
      `the immutability guard must compare ${column}`,
    );
  }
});
