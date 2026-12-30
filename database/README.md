# payment database module

Reference contract for payment capability tables under commerce platform bootstrap.

## Initialization state

This module is in **initialization state** for greenfield deployments:

1. **Baseline**: `database/ddl/baseline/{engine}/0001_payment_baseline.sql` contains the consolidated DDL snapshot for the payment store.
2. **Migrations**: `database/migrations/{engine}/` carries ordered incremental changes, including `0026_payment_retire_unwritten_rail_tables.up.sql`, which retires unused legacy webhook-delivery/deposit-address/chain-refund tables.
3. **Drift**: run `pnpm db:drift:check` before release.

## Commands

```bash
pnpm run db:validate
pnpm run db:materialize:contract
pnpm run db:plan
pnpm run db:init
pnpm run db:migrate
pnpm run db:seed
pnpm run db:status
pnpm run db:drift:check
```
