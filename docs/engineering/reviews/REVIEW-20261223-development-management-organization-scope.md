# Development Management Organization Scope — Payment Provider Accounts

Date: 2026-12-23

## Scope

The enterprise-admin “支付配置” page consumes `payments.providerAccounts.*`.
This review hardens the provider-account admin SQL and transactions so every
read and write binds the verified tenant and resolved organization scope.

## Findings And Fixes

- Provider-account list/update/delete/test/credential queries already used the
  resolved scope as the main predicate, but several SQL paths still admitted
  NULL-optional organization branches. These are now exact
  `organization_id = resolved_scope` predicates and fail closed when the scope
  is missing.
- List credential-existence subqueries now bind
  `credential.organization_id = account.organization_id`.
- Credential rotation version selection, old-version supersede, and legacy
  marker updates now bind the resolved organization.
- Provider-account update now executes inside the same transaction as its
  credential writes and audit record.
- Credential rotation validates account ownership before reading credentials,
  writes credential history + account metadata + audit in one transaction, and
  emits `payment_provider_credential.rotate`.
- The generated provider-account stable id now includes organization scope, so
  two organizations using the same `accountNo` cannot collide.
- The OpenAPI authority documents the scope on list/create/update/delete/test/
  credential-read/rotate operations.

## Files

- `crates/sdkwork-payment-repository-sqlx/src/provider_account.rs`
- `crates/sdkwork-payment-repository-sqlx/src/provider_credential.rs`
- `crates/sdkwork-routes-payment-backend-api/src/backend_payment_admin_router.rs`
- `crates/sdkwork-routes-payment-backend-api/src/backend_payment_integration_router.rs`
- `crates/sdkwork-routes-payment-backend-api/src/subject.rs`
- `crates/sdkwork-routes-payment-backend-api/tests/backend_payment_provider_account_scope_postgres.rs`
- `crates/sdkwork-routes-payment-backend-api/tests/backend_payment_provider_accounts_postgres.rs`
- `apis/backend-api/payment/sdkwork-payment-backend-api.openapi.yaml` and generated SDK inputs

## Verification

- `cargo check -p sdkwork-payment-repository-sqlx -p sdkwork-routes-payment-backend-api --tests` — passed.
- New organization-scope PostgreSQL tests — 4 passed (list, create, update/delete/test, credentials/rotation).
- Provider/backend route PostgreSQL integration targets — 26 passed.
- `cargo test -p sdkwork-payment-repository-sqlx --lib` — 129 passed.
- Payment SDK generation + `--check`, generated TypeScript publish check/build — passed.
- API operation patterns, tenant isolation SQL, pagination, response envelope,
  Rust naming/manifest, and app-SDK consumer import gates — passed.
- `cargo test -p sdkwork-routes-payment-backend-api --lib` — 51 passed after the
  Adyen test-surface closure.
- Payment devconfig UI tests — 14 passed, including the Adyen client
  `paymentMethodPayload` JSON submission; package `tsc --noEmit` — passed.

## Residual

No known residual in this provider-account admin scope. The one-cent test surface
now declares all Adyen products; `adyen_card`, `adyen_apple_pay`, and
`adyen_google_pay` accept the client `paymentMethod` JSON object through
`payerIdentity.paymentMethodPayload`, while `adyen_ideal` remains server-built.
