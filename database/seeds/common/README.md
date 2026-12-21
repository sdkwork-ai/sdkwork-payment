# Common Seed Scripts

Locale-agnostic payment bootstrap data. The seed manifest explicitly selects one
of the following environment profiles; directory ordering is never used.

For CLI-driven local setup, select the profile explicitly through
`pnpm db:seed:dev` or `pnpm db:bootstrap:dev`. The unsuffixed CLI commands use
the `standard` profile; `SDKWORK_DATABASE_SEED_PROFILE` is consumed by
embedded service startup rather than overriding the CLI subcommand default.

- `development`: complete payment catalog, an active local sandbox channel, and
  organization-scoped bootstrap records covering the full admin workflow.
  Template rows contain no usable credentials or private certificate material.
- `test`: complete payment catalog plus an active isolated sandbox channel.
- `production` / `standard`: complete payment catalog and editable PSP templates.
  Catalog methods, channels and bootstrap provider accounts are seeded active
  (`002_production_templates.sql`, and `006_upgrade_bootstrap_templates.sql`
  repairs bootstrap-marked rows back to `active`), so the checkout path runs end
  to end once credentials are configured. The accounts carry realistic
  production identifiers — Stripe account IDs (`acct_*`), Alipay partner/app
  IDs, WeChat merchant IDs, app IDs and merchant certificate serial numbers, and
  the platform callback domain (`api.sdkwork.com`) — but no usable credentials
  are seeded. Replace the referenced database-backed write-only credentials and
  validate with the dry-run account test before going live; until then provider
  calls fail. To hide a method from routing before credentials are ready, set
  its provider account (or the provider inventory) to `inactive`.

All records are scoped to the platform bootstrap tenant `100001`. Backend-admin
records use the stable bootstrap administrator organization `100002`; IAM
organization id `0` is a tenant-login sentinel and is not a valid organization
session scope. Catalog/template scripts insert only missing business records.
`006_upgrade_bootstrap_templates.sql` repairs only bootstrap-marked rows, so
real administrator-owned configurations are not overwritten.

Keep JSON literals inside the target table's `INSERT ... VALUES` context. Moving
them into an untyped CTE makes PostgreSQL infer `text`, which cannot be assigned
to the payment tables' `jsonb` columns; target-context values remain portable to
SQLite's TEXT-backed JSON fields.

No seed contains merchant credentials, certificate material, API keys, webhook
secrets, or private keys. Operators replace the template identifier references
and provide write-only credentials from the payment admin workspace (or by
editing the seed before first bootstrap) before enabling a live channel. For
WeChat Pay, the merchant private-key PEM, API v3 key, and platform certificate
PEM are encrypted into versioned `commerce_payment_provider_credential` rows.

Activation/deactivation is a status-only update. An operator can set a bootstrap
account to `inactive` to hide its methods, run the backend provider-account
dry-run after entering the credentials, then set `status` to `active`. The
backend rejects stale tests, remaining bootstrap template markers, and
activation requests that also change credentials or merchant identifiers.
