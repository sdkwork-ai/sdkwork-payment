#!/usr/bin/env node
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const baseline = readFileSync(path.join(ROOT, 'database/ddl/baseline/postgres/0001_payment_baseline.sql'), 'utf8');
const up = readFileSync(path.join(ROOT, 'database/migrations/postgres/0024_payment_reference_indexes.up.sql'), 'utf8');
const down = readFileSync(path.join(ROOT, 'database/migrations/postgres/0024_payment_reference_indexes.down.sql'), 'utf8');
const expected = ["idx_commerce_payment_provider_credential_provider_account_id","idx_commerce_payment_reconciliation_mismatch_run_id","idx_commerce_payment_merchant_provider_account_id","idx_commerce_payment_merchant_parent_merchant_id","idx_commerce_payment_merchant_app_binding_app_identity_id","idx_commerce_payment_merchant_app_binding_merchant_id"];
for (const name of expected) {
  assert.ok(name.length <= 63, `index name too long: ${name}`);
  assert.ok(baseline.includes(`CREATE INDEX IF NOT EXISTS ${name}`), `baseline missing ${name}`);
  assert.ok(up.includes(`CREATE INDEX CONCURRENTLY IF NOT EXISTS ${name}`), `up missing ${name}`);
  assert.ok(down.includes(`DROP INDEX CONCURRENTLY IF EXISTS ${name}`), `down missing ${name}`);
}
process.stdout.write('payment-reference-indexes.contract.test.mjs passed (' + expected.length + ' indexes)\n');
