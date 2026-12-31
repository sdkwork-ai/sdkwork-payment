# SDKWork Payment Backend SDK

This SDK family is generated from the `sdkwork-payment-backend-api` authority contract for `/backend/v3/api`.

The authored OpenAPI spec lives at `apis/backend-api/payment/sdkwork-payment-backend-api.openapi.yaml` and is materialized into this family under `openapi/sdkwork-payment-backend-api.openapi.yaml`. The sdkgen input (`openapi/sdkwork-payment-backend-api.sdkgen.yaml`) mirrors the authority spec until a dedicated materialization tool is added for payment.

## Contract

- SDK family: `sdkwork-payment-backend-sdk`
- API authority: `sdkwork-payment-backend-api`
- API prefix: `/backend/v3/api`
- Audience: backend consoles, finance operators, payment integrators, and reconciliation staff
- Auth mode: `Authorization: Bearer <auth_token>` plus `Access-Token: <access_token>`
- Request context: server middleware resolves `WebRequestContext`; clients must not send `X-Request-Id`
- Wire protocol: `sdkwork-v3` (default; omitted `x-sdkwork-wire-protocol`)
- Response envelope: `SdkWorkApiResponse` (`code: 0`, `data`, `traceId`) per `API_SPEC.md` §15
- Error envelope: `application/problem+json` (`ProblemDetail`) per `API_SPEC.md` §15.2
- Pagination: `data.items` + `data.pageInfo` per `API_SPEC.md` §16

Client responsibilities:

- Construct the generated backend SDK through backend/admin bootstrap.
- Set `auth_token` and `access_token` through generated SDK auth/bootstrap APIs.
- Call typed resource methods generated from `tag + dotted operationId`.
- Never parse tokens for tenant, organization, user, operator, or permission decisions.
- Never generate or send `X-Request-Id`.
- Never replace a missing backend method with raw HTTP.

## Languages

This family ships TypeScript only (no multi-language surface):

- `sdkwork-payment-backend-sdk-typescript` → `@sdkwork/payment-backend-sdk`

## Materialization Flow

1. Author the OpenAPI contract at `apis/backend-api/payment/sdkwork-payment-backend-api.openapi.yaml`.
2. Mirror it into the family `openapi/` directory as both the authority spec and sdkgen input.
3. Run the generator (see below) to materialize `sdkwork-payment-backend-sdk-typescript/generated/server-openapi/`.
4. The composed facade at `sdkwork-payment-backend-sdk-typescript/src/index.ts` re-exports from the generated transport.

## Generation

Run from the `sdkwork-payment` workspace root:

```bash
node sdks/sdkwork-payment-backend-sdk/bin/generate-sdk.mjs
```

Or call the platform-specific script directly:

```bash
# Windows PowerShell
pwsh -File sdks/sdkwork-payment-backend-sdk/bin/generate-sdk.ps1

# Bash
bash sdks/sdkwork-payment-backend-sdk/bin/generate-sdk.sh
```

The wrapper invokes `../../sdkwork-sdk-generator/bin/sdkgen.js` with `--standard-profile sdkwork-v3 -t backend`.

The `generated/server-openapi/` directory does **not** exist until the generator runs. The scripts fail fast with a clear message if the canonical generator (`../../sdkwork-sdk-generator/bin/sdkgen.js`) is not present in the workspace.

## SDKWork Documentation Contract

Domain: commerce
Capability: payment
Package type: sdk-family
Status: standard

### Public API

Public exports are declared in `specs/component.spec.json` under `contracts`.

### Configuration

Configuration keys and runtime entrypoints are declared in `specs/component.spec.json`.

### Security

Do not add secrets, live tokens, manual auth headers, or app-local credential handling to this module.

### Verification

- `pnpm run verify`
- `node sdks/sdkwork-payment-backend-sdk/bin/generate-sdk.mjs`

### Owner And Status

Owner and lifecycle status are tracked in `specs/component.spec.json`.

<!-- sdkwork:sdk-docs:start -->
<!-- sdkwork-docs:hash=8316721eea59cc266e8f0cd760177a9e8e65eb4c44d883b5a1ea1287500cfdbe template=1 -->
## SDK Capability Reference (Generated)

> Generated from `sdk-manifest.json`, `specs/component.spec.json`, and the family OpenAPI contract by `sdkwork-specs/tools/sync-sdk-docs.mjs`. Do not edit this block by hand; run the sync command after regenerating the SDK.

### Contract

| Fact | Value |
| --- | --- |
| Title | SDKWork Payment Backend API SDK |
| SDK family | `sdkwork-payment-backend-sdk` |
| SDK owner | `sdkwork-payment` |
| API authority | `sdkwork-payment-backend-api` |
| Surface | `backend-api` |
| API prefix | `/backend/v3/api` |
| Protocol | `http-openapi` |
| Auth | dual-token |
| Primary client | `see generated README` |
| License | `AGPL-3.0-or-later` |

### Resource Operations

| Resource | Action | HTTP | Auth | Call path | Summary |
| --- | --- | --- | --- | --- | --- |
| `payments.intents` | `list` | `GET /backend/v3/api/payments/intents` | dual-token | `payments.intents.list` | Payment intents list. |
| `payments.intents.summary` | `retrieve` | `GET /backend/v3/api/payments/intents/summary` | dual-token | `payments.intents.summary.retrieve` | Payment intents summary. |
| `payments.intents` | `retrieve` | `GET /backend/v3/api/payments/intents/{paymentIntentId}` | dual-token | `payments.intents.retrieve` | Payment intent retrieve. |
| `payments.intents.events` | `list` | `GET /backend/v3/api/payments/intents/{paymentIntentId}/events` | dual-token | `payments.intents.events.list` | Payment intent lifecycle events. |
| `payments.refunds` | `list` | `GET /backend/v3/api/payments/refunds` | dual-token | `payments.refunds.list` | Refunds list. |
| `payments.refunds` | `create` | `POST /backend/v3/api/payments/refunds` | dual-token | `payments.refunds.create` | Refund create. |
| `payments.refunds.summary` | `retrieve` | `GET /backend/v3/api/payments/refunds/summary` | dual-token | `payments.refunds.summary.retrieve` | Refunds summary. |
| `payments.refunds` | `retrieve` | `GET /backend/v3/api/payments/refunds/{refundId}` | dual-token | `payments.refunds.retrieve` | Refund retrieve. |
| `payments.refunds` | `retry` | `POST /backend/v3/api/payments/refunds/{refundId}/retry` | dual-token | `payments.refunds.retry` | Refund provider submission retry. |
| `payments.methods` | `list` | `GET /backend/v3/api/payments/methods` | dual-token | `payments.methods.list` | Payment methods list. |
| `payments.methods` | `create` | `POST /backend/v3/api/payments/methods` | dual-token | `payments.methods.create` | Payment method create. |
| `payments.methods` | `update` | `PATCH /backend/v3/api/payments/methods/{methodKey}` | dual-token | `payments.methods.update` | Payment method update. |
| `payments.notifyDomains` | `list` | `GET /backend/v3/api/payments/notify_domains` | dual-token | `payments.notifyDomains.list` | List payment notify domains |
| `payments.notifyDomains` | `create` | `POST /backend/v3/api/payments/notify_domains` | dual-token | `payments.notifyDomains.create` | Create payment notify domain |
| `payments.notifyDomains` | `update` | `PATCH /backend/v3/api/payments/notify_domains/{domainId}` | dual-token | `payments.notifyDomains.update` | Update payment notify domain |
| `payments.notifyDomains` | `delete` | `DELETE /backend/v3/api/payments/notify_domains/{domainId}` | dual-token | `payments.notifyDomains.delete` | Delete payment notify domain |
| `payments.domainSettings` | `retrieve` | `GET /backend/v3/api/payments/domain_settings` | dual-token | `payments.domainSettings.retrieve` | Read the payment H5 domain settings |
| `payments.domainSettings` | `update` | `PUT /backend/v3/api/payments/domain_settings` | dual-token | `payments.domainSettings.update` | Save the payment H5 domain settings |
| `payments.cashierTokenSettings` | `retrieve` | `GET /backend/v3/api/payments/cashier_token_settings` | dual-token | `payments.cashierTokenSettings.retrieve` | Read the anonymous cashier key epoch |
| `payments.cashierTokenSettings` | `update` | `PATCH /backend/v3/api/payments/cashier_token_settings` | dual-token | `payments.cashierTokenSettings.update` | Enable or disable the anonymous cashier |
| `payments.cashierTokenSettings` | `rotate` | `POST /backend/v3/api/payments/cashier_token_settings/rotate` | dual-token | `payments.cashierTokenSettings.rotate` | Rotate the anonymous cashier key epoch |
| `payments.cashierTokenSettings.key` | `retrieve` | `GET /backend/v3/api/payments/cashier_token_settings/key` | dual-token | `payments.cashierTokenSettings.key.retrieve` | Reveal the anonymous cashier signing key |
| `payments.cashierTokenSettings.key` | `update` | `PUT /backend/v3/api/payments/cashier_token_settings/key` | dual-token | `payments.cashierTokenSettings.key.update` | Set the anonymous cashier signing key |
| `payments.providerAccounts` | `list` | `GET /backend/v3/api/payments/provider_accounts` | dual-token | `payments.providerAccounts.list` | Provider accounts list. |
| `payments.providerAccounts` | `create` | `POST /backend/v3/api/payments/provider_accounts` | dual-token | `payments.providerAccounts.create` | Provider account create. |
| `payments.providerAccounts` | `update` | `PATCH /backend/v3/api/payments/provider_accounts/{providerAccountId}` | dual-token | `payments.providerAccounts.update` | Provider account update. |
| `payments.providerAccounts` | `delete` | `DELETE /backend/v3/api/payments/provider_accounts/{providerAccountId}` | dual-token | `payments.providerAccounts.delete` | Provider account delete. |
| `payments.providerAccounts` | `test` | `POST /backend/v3/api/payments/provider_accounts/{providerAccountId}/test` | dual-token | `payments.providerAccounts.test` | Provider account credential connectivity test. |
| `payments.providerAccounts.credentials` | `retrieve` | `GET /backend/v3/api/payments/provider_accounts/{providerAccountId}/credentials` | dual-token | `payments.providerAccounts.credentials.retrieve` | Provider account credentials read (masked previews). |
| `payments.providerAccounts.credentials` | `rotate` | `POST /backend/v3/api/payments/provider_accounts/{providerAccountId}/credentials/rotate` | dual-token | `payments.providerAccounts.credentials.rotate` | Provider account credential rotation. |
| `payments.channels` | `list` | `GET /backend/v3/api/payments/channels` | dual-token | `payments.channels.list` | Payment channels list. |
| `payments.channels` | `create` | `POST /backend/v3/api/payments/channels` | dual-token | `payments.channels.create` | Payment channel create. |
| `payments.channels` | `update` | `PATCH /backend/v3/api/payments/channels/{channelId}` | dual-token | `payments.channels.update` | Payment channel update. |
| `payments.channels` | `delete` | `DELETE /backend/v3/api/payments/channels/{channelId}` | dual-token | `payments.channels.delete` | Payment channel delete. |
| `payments.routeRules` | `list` | `GET /backend/v3/api/payments/route_rules` | dual-token | `payments.routeRules.list` | Route rules list. |
| `payments.routeRules` | `create` | `POST /backend/v3/api/payments/route_rules` | dual-token | `payments.routeRules.create` | Route rule create. |
| `payments.routeRules` | `update` | `PATCH /backend/v3/api/payments/route_rules/{routeRuleId}` | dual-token | `payments.routeRules.update` | Route rule update. |
| `payments.routeRules` | `delete` | `DELETE /backend/v3/api/payments/route_rules/{routeRuleId}` | dual-token | `payments.routeRules.delete` | Route rule delete. |
| `payments.subMerchants` | `list` | `GET /backend/v3/api/payments/sub_merchants` | dual-token | `payments.subMerchants.list` | Sub-merchants list (ISV/partner mode only). |
| `payments.subMerchants` | `create` | `POST /backend/v3/api/payments/sub_merchants` | dual-token | `payments.subMerchants.create` | Sub-merchant create (ISV/partner mode only). |
| `payments.subMerchants` | `retrieve` | `GET /backend/v3/api/payments/sub_merchants/{subMerchantId}` | dual-token | `payments.subMerchants.retrieve` | Sub-merchant retrieve. |
| `payments.subMerchants` | `update` | `PATCH /backend/v3/api/payments/sub_merchants/{subMerchantId}` | dual-token | `payments.subMerchants.update` | Sub-merchant update. |
| `payments.subMerchants` | `delete` | `DELETE /backend/v3/api/payments/sub_merchants/{subMerchantId}` | dual-token | `payments.subMerchants.delete` | Sub-merchant delete. |
| `payments.certificates` | `list` | `GET /backend/v3/api/payments/certificates` | dual-token | `payments.certificates.list` | Certificates list. |
| `payments.certificates` | `create` | `POST /backend/v3/api/payments/certificates` | dual-token | `payments.certificates.create` | Certificate create (upload/register PEM). |
| `payments.certificates` | `retrieve` | `GET /backend/v3/api/payments/certificates/{certificateId}` | dual-token | `payments.certificates.retrieve` | Certificate retrieve. |
| `payments.certificates` | `delete` | `DELETE /backend/v3/api/payments/certificates/{certificateId}` | dual-token | `payments.certificates.delete` | Certificate delete. |
| `payments.attempts` | `list` | `GET /backend/v3/api/payments/attempts` | dual-token | `payments.attempts.list` | Payment attempts list. |
| `payments.checkoutScenePolicies` | `list` | `GET /backend/v3/api/payments/checkout_scene_policies` | dual-token | `payments.checkoutScenePolicies.list` | Checkout scene policy list. |
| `payments.checkoutScenePolicies` | `update` | `PUT /backend/v3/api/payments/checkout_scene_policies/{policyId}` | dual-token | `payments.checkoutScenePolicies.update` | Create or replace a checkout scene rule. |
| `payments.checkoutScenePolicy` | `retrieve` | `GET /backend/v3/api/payments/checkout_scene_policy/resolve` | dual-token | `payments.checkoutScenePolicy.retrieve` | Resolve the checkout product for a buyer context. |
| `payments.auditEvents` | `list` | `GET /backend/v3/api/payments/audit_events` | dual-token | `payments.auditEvents.list` | Payment admin audit trail list. |
| `payments.webhookEvents` | `list` | `GET /backend/v3/api/payments/webhook_events` | dual-token | `payments.webhookEvents.list` | Webhook events list. |
| `payments.webhookEvents` | `replay` | `POST /backend/v3/api/payments/webhook_events/{eventId}/replay` | dual-token | `payments.webhookEvents.replay` | Webhook event replay. |
| `payments.reconciliationRuns` | `list` | `GET /backend/v3/api/payments/reconciliation_runs` | dual-token | `payments.reconciliationRuns.list` | Reconciliation runs list. |
| `payments.reconciliationRuns` | `create` | `POST /backend/v3/api/payments/reconciliation_runs` | dual-token | `payments.reconciliationRuns.create` | Reconciliation run create. |
| `payments.reconciliationRuns` | `retrieve` | `GET /backend/v3/api/payments/reconciliation_runs/{runId}` | dual-token | `payments.reconciliationRuns.retrieve` | Reconciliation run detail. |
| `payments.reconciliationRuns` | `execute` | `POST /backend/v3/api/payments/reconciliation_runs/{runId}/execute` | dual-token | `payments.reconciliationRuns.execute` | Reconciliation run execute. |
| `payments.dev` | `sandboxTrigger` | `POST /backend/v3/api/payments/dev/sandbox_trigger` | dual-token | `payments.dev.sandboxTrigger` | Sandbox event trigger (dev config). |
| `payments.dev.testPaymentProducts` | `list` | `GET /backend/v3/api/payments/dev/test_payment_products` | dual-token | `payments.dev.testPaymentProducts.list` | List one-cent test coverage per provider product (dev config). |
| `payments.dev` | `refundTestPayment` | `POST /backend/v3/api/payments/dev/refund_test_payment` | dual-token | `payments.dev.refundTestPayment` | Refund a settled dev test payment (dev config). |
| `payments.dev` | `notificationTest` | `POST /backend/v3/api/payments/dev/notification_test` | dual-token | `payments.dev.notificationTest` | Deliver a self-signed provider notification (dev config). |
| `payments.dev` | `testPayments` | `POST /backend/v3/api/payments/dev/test_payments` | dual-token | `payments.dev.testPayments` | Create a test payment (dev config). |
| `payments.dev` | `checkAttemptStatus` | `POST /backend/v3/api/payments/dev/check_attempt_status` | dual-token | `payments.dev.checkAttemptStatus` | Check PSP payment status for a dev test payment (dev config). |
| `payments.dev` | `settleTestPayment` | `POST /backend/v3/api/payments/dev/settle_test_payment` | dual-token | `payments.dev.settleTestPayment` | Simulate settlement of a dev test payment (dev config). |
| `payments.dev` | `cancelTestPayment` | `POST /backend/v3/api/payments/dev/cancel_test_payment` | dual-token | `payments.dev.cancelTestPayment` | Cancel a dev test payment (dev config). |
| `payments.dev` | `webhookSignatureTest` | `POST /backend/v3/api/payments/dev/webhook_signature_test` | dual-token | `payments.dev.webhookSignatureTest` | Webhook signature verification test (dev config). |
| `payments.paymentApps` | `list` | `GET /backend/v3/api/payments/payment_apps` | dual-token | `payments.paymentApps.list` | Payment application identities list. |
| `payments.paymentApps` | `create` | `POST /backend/v3/api/payments/payment_apps` | dual-token | `payments.paymentApps.create` | Payment application identity create. |
| `payments.paymentApps` | `update` | `PATCH /backend/v3/api/payments/payment_apps/{paymentAppId}` | dual-token | `payments.paymentApps.update` | Payment application identity update. |
| `payments.paymentMerchants` | `list` | `GET /backend/v3/api/payments/payment_merchants` | dual-token | `payments.paymentMerchants.list` | Payment merchants list. |
| `payments.merchantBindings` | `list` | `GET /backend/v3/api/payments/merchant_bindings` | dual-token | `payments.merchantBindings.list` | Merchant bindings list. |
| `payments.merchantBindings` | `create` | `POST /backend/v3/api/payments/merchant_bindings` | dual-token | `payments.merchantBindings.create` | Merchant binding create. |
| `payments.merchantBindings` | `update` | `PATCH /backend/v3/api/payments/merchant_bindings/{bindingId}` | dual-token | `payments.merchantBindings.update` | Merchant binding update. |
| `payments.merchantBindings` | `delete` | `DELETE /backend/v3/api/payments/merchant_bindings/{bindingId}` | dual-token | `payments.merchantBindings.delete` | Delete relationship resource. |

### Language Packages

| Language | Package | Install | Workspace | Status |
| --- | --- | --- | --- | --- |
| TypeScript | `@sdkwork/payment-backend-sdk` | `npm install @sdkwork/payment-backend-sdk` | `sdkwork-payment-backend-sdk-typescript` | materialized |

### Dependency SDKs

No dependency SDKs declared (`sdkDependencies: []`).

### Agent And Machine Entrypoints

- [AGENTS.md](AGENTS.md) — agent integration guide
- [sdk-capabilities.json](sdk-capabilities.json) — machine-readable capability index
- [payment-backend-sdk-integration/SKILL.md](skills/payment-backend-sdk-integration/SKILL.md) — integration skill (declared in [skills/README.md](skills/README.md))
- Generated language READMEs: `sdkwork-payment-backend-sdk-typescript/generated/server-openapi/README.md`

### Regenerate And Verify

Run from the repository root:

```bash
node sdks/sdkwork-payment-backend-sdk/bin/generate-sdk.mjs
node ../sdkwork-specs/tools/sync-sdk-docs.mjs --repo .
node ../sdkwork-specs/tools/check-sdk-docs-standard.mjs --repo .
```

### License

`AGPL-3.0-or-later` — see repository [LICENSE](../../LICENSE).
<!-- sdkwork:sdk-docs:end -->
