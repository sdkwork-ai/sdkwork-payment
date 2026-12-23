import { backendApiPath } from './paths';
import type { ApiRequestOptions, HttpClient } from '../http/client';

import type { AuditEvent, CashierTokenKeySetCommand, CashierTokenSecretReveal, CashierTokenSetting, CashierTokenSettingRotateCommand, CashierTokenSettingUpdateCommand, Certificate, CheckAttemptStatusCommand, CheckAttemptStatusResult, CheckoutScenePolicyItem, CheckoutScenePolicyUpsertRequest, CreateCertificateCommand, CreateMerchantBindingCommand, CreatePaymentAppCommand, CreatePaymentChannelCommand, CreatePaymentMethodCommand, CreateProviderAccountCommand, CreateReconciliationRunCommand, CreateRefundCommand, CreateRouteRuleCommand, CreateSubMerchantCommand, CreateTestPaymentCommand, CredentialRotateCommand, MerchantBinding, NotifyDomain, NotifyDomainCreateRequest, NotifyDomainUpdateRequest, PageInfo, PaymentApp, PaymentAttempt, PaymentChannel, PaymentDomainSetting, PaymentEvent, PaymentIntent, PaymentIntentSummary, PaymentMerchant, PaymentMethod, ProviderAccount, ProviderAccountTestCommand, ProviderAccountTestResult, ReconciliationRun, ReconciliationRunsExecuteRequest, Refund, RefundSummary, RetryRefundCommand, RouteRule, SandboxTriggerCommand, SandboxTriggerResult, SdkWorkCommandData, SubMerchant, TestPayment, TestPaymentActionResult, TestPaymentCancelCommand, TestPaymentNotificationCommand, TestPaymentNotificationResult, TestPaymentProducts, TestPaymentRefundCommand, TestPaymentRefundResult, TestPaymentSettleCommand, UpdateMerchantBindingCommand, UpdatePaymentAppCommand, UpdatePaymentChannelCommand, UpdatePaymentDomainSettingRequest, UpdatePaymentMethodCommand, UpdateProviderAccountCommand, UpdateRouteRuleCommand, UpdateSubMerchantCommand, WebhookEvent, WebhookEventsReplayRequest, WebhookSignatureTestCommand, WebhookSignatureTestResult } from '../types';


export interface PaymentsMerchantBindingsListParams {
  page?: number;
  pageSize?: number;
  paymentAppId?: string;
  merchantId?: string;
}

export interface PaymentsMerchantBindingsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsMerchantBindingsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsMerchantBindingsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Merchant bindings list. */
  async list(params?: PaymentsMerchantBindingsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: MerchantBinding[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'payment_app_id', value: params?.paymentAppId, style: 'form', explode: true, allowReserved: false },
      { name: 'merchant_id', value: params?.merchantId, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: MerchantBinding[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/merchant_bindings`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Merchant binding create. */
  async create(body: CreateMerchantBindingCommand, params: PaymentsMerchantBindingsCreateParams, requestOptions?: ApiRequestOptions): Promise<MerchantBinding> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<MerchantBinding>(backendApiPath(`/payments/merchant_bindings`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Merchant binding update. */
  async update(bindingId: string, body: UpdateMerchantBindingCommand, params: PaymentsMerchantBindingsUpdateParams, requestOptions?: ApiRequestOptions): Promise<MerchantBinding> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<MerchantBinding>(backendApiPath(`/payments/merchant_bindings/${serializePathParameter(bindingId, { name: 'bindingId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Delete relationship resource. */
  async delete(bindingId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/merchant_bindings/${serializePathParameter(bindingId, { name: 'bindingId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsPaymentMerchantsListParams {
  page?: number;
  pageSize?: number;
  q?: string;
  providerCode?: string;
  environment?: 'development' | 'sandbox' | 'production';
  status?: 'active' | 'inactive' | 'deprecated';
}

export class PaymentsPaymentMerchantsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment merchants list. */
  async list(params?: PaymentsPaymentMerchantsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentMerchant[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'environment', value: params?.environment, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentMerchant[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/payment_merchants`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }
}

export interface PaymentsPaymentAppsListParams {
  page?: number;
  pageSize?: number;
  q?: string;
  providerCode?: string;
  sourceKind?: 'iam_resource_account' | 'deploy_application';
  sourceId?: string;
  status?: 'active' | 'inactive';
}

export interface PaymentsPaymentAppsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsPaymentAppsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsPaymentAppsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment application identities list. */
  async list(params?: PaymentsPaymentAppsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentApp[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'source_kind', value: params?.sourceKind, style: 'form', explode: true, allowReserved: false },
      { name: 'source_id', value: params?.sourceId, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentApp[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/payment_apps`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Payment application identity create. */
  async create(body: CreatePaymentAppCommand, params: PaymentsPaymentAppsCreateParams, requestOptions?: ApiRequestOptions): Promise<PaymentApp> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentApp>(backendApiPath(`/payments/payment_apps`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Payment application identity update. */
  async update(paymentAppId: string, body: UpdatePaymentAppCommand, params: PaymentsPaymentAppsUpdateParams, requestOptions?: ApiRequestOptions): Promise<PaymentApp> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentApp>(backendApiPath(`/payments/payment_apps/${serializePathParameter(paymentAppId, { name: 'paymentAppId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export class PaymentsDevTestPaymentProductsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** List one-cent test coverage per provider product (dev config). */
  async list(requestOptions?: ApiRequestOptions): Promise<TestPaymentProducts> {
    return this.client.request<TestPaymentProducts>(backendApiPath(`/payments/dev/test_payment_products`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsDevSandboxTriggerParams {
  idempotencyKey: string;
}

export interface PaymentsDevRefundTestPaymentParams {
  idempotencyKey: string;
}

export interface PaymentsDevNotificationTestParams {
  idempotencyKey: string;
}

export interface PaymentsDevTestPaymentsParams {
  idempotencyKey: string;
}

export interface PaymentsDevCheckAttemptStatusParams {
  idempotencyKey: string;
}

export interface PaymentsDevSettleTestPaymentParams {
  idempotencyKey: string;
}

export interface PaymentsDevCancelTestPaymentParams {
  idempotencyKey: string;
}

export interface PaymentsDevWebhookSignatureTestParams {
  idempotencyKey: string;
}

export class PaymentsDevApi {
  private client: HttpClient;
  public readonly testPaymentProducts: PaymentsDevTestPaymentProductsApi;

  constructor(client: HttpClient) {
    this.client = client;
    this.testPaymentProducts = new PaymentsDevTestPaymentProductsApi(client);
  }


/** Sandbox event trigger (dev config). */
  async sandboxTrigger(body: SandboxTriggerCommand, params: PaymentsDevSandboxTriggerParams, requestOptions?: ApiRequestOptions): Promise<SandboxTriggerResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<SandboxTriggerResult>(backendApiPath(`/payments/dev/sandbox_trigger`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Refund a settled dev test payment (dev config). */
  async refundTestPayment(body: TestPaymentRefundCommand, params: PaymentsDevRefundTestPaymentParams, requestOptions?: ApiRequestOptions): Promise<TestPaymentRefundResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<TestPaymentRefundResult>(backendApiPath(`/payments/dev/refund_test_payment`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Deliver a self-signed provider notification (dev config). */
  async notificationTest(body: TestPaymentNotificationCommand, params: PaymentsDevNotificationTestParams, requestOptions?: ApiRequestOptions): Promise<TestPaymentNotificationResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<TestPaymentNotificationResult>(backendApiPath(`/payments/dev/notification_test`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Create a test payment (dev config). */
  async testPayments(body: CreateTestPaymentCommand, params: PaymentsDevTestPaymentsParams, requestOptions?: ApiRequestOptions): Promise<TestPayment> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<TestPayment>(backendApiPath(`/payments/dev/test_payments`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Check PSP payment status for a dev test payment (dev config). */
  async checkAttemptStatus(body: CheckAttemptStatusCommand, params: PaymentsDevCheckAttemptStatusParams, requestOptions?: ApiRequestOptions): Promise<CheckAttemptStatusResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<CheckAttemptStatusResult>(backendApiPath(`/payments/dev/check_attempt_status`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Simulate settlement of a dev test payment (dev config). */
  async settleTestPayment(body: TestPaymentSettleCommand, params: PaymentsDevSettleTestPaymentParams, requestOptions?: ApiRequestOptions): Promise<TestPaymentActionResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<TestPaymentActionResult>(backendApiPath(`/payments/dev/settle_test_payment`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Cancel a dev test payment (dev config). */
  async cancelTestPayment(body: TestPaymentCancelCommand, params: PaymentsDevCancelTestPaymentParams, requestOptions?: ApiRequestOptions): Promise<TestPaymentActionResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<TestPaymentActionResult>(backendApiPath(`/payments/dev/cancel_test_payment`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Webhook signature verification test (dev config). */
  async webhookSignatureTest(body: WebhookSignatureTestCommand, params: PaymentsDevWebhookSignatureTestParams, requestOptions?: ApiRequestOptions): Promise<WebhookSignatureTestResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<WebhookSignatureTestResult>(backendApiPath(`/payments/dev/webhook_signature_test`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsReconciliationRunsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: 'pending' | 'queued' | 'running' | 'succeeded' | 'failed' | 'canceled';
  providerCode?: string;
  providerAccountId?: string;
}

export interface PaymentsReconciliationRunsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsReconciliationRunsExecuteParams {
  idempotencyKey: string;
}

export class PaymentsReconciliationRunsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Reconciliation runs list. */
  async list(params?: PaymentsReconciliationRunsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: ReconciliationRun[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_account_id', value: params?.providerAccountId, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: ReconciliationRun[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/reconciliation_runs`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Reconciliation run create. */
  async create(body: CreateReconciliationRunCommand, params: PaymentsReconciliationRunsCreateParams, requestOptions?: ApiRequestOptions): Promise<ReconciliationRun> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<ReconciliationRun>(backendApiPath(`/payments/reconciliation_runs`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Reconciliation run detail. */
  async retrieve(runId: string, requestOptions?: ApiRequestOptions): Promise<ReconciliationRun> {
    return this.client.request<ReconciliationRun>(backendApiPath(`/payments/reconciliation_runs/${serializePathParameter(runId, { name: 'runId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Reconciliation run execute. */
  async execute(runId: string, params: PaymentsReconciliationRunsExecuteParams, body?: ReconciliationRunsExecuteRequest, requestOptions?: ApiRequestOptions): Promise<SdkWorkCommandData> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<SdkWorkCommandData>(backendApiPath(`/payments/reconciliation_runs/${serializePathParameter(runId, { name: 'runId', style: 'simple', explode: false })}/execute`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, ...(body !== undefined ? { body, contentType: 'application/json' } : {}), ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'command' });
  }
}

export interface PaymentsWebhookEventsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: 'queued' | 'processing' | 'processed' | 'failed' | 'dead';
  providerCode?: string;
  eventType?: string;
}

export class PaymentsWebhookEventsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Webhook events list. */
  async list(params?: PaymentsWebhookEventsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: WebhookEvent[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'event_type', value: params?.eventType, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: WebhookEvent[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/webhook_events`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Webhook event replay. */
  async replay(eventId: string, body?: WebhookEventsReplayRequest, requestOptions?: ApiRequestOptions): Promise<SdkWorkCommandData> {
    return this.client.request<SdkWorkCommandData>(backendApiPath(`/payments/webhook_events/${serializePathParameter(eventId, { name: 'eventId', style: 'simple', explode: false })}/replay`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, ...(body !== undefined ? { body, contentType: 'application/json' } : {}), sdkworkUnwrapKind: 'command' });
  }
}

export interface PaymentsAuditEventsListParams {
  page?: number;
  pageSize?: number;
}

export class PaymentsAuditEventsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment admin audit trail list. */
  async list(params?: PaymentsAuditEventsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: AuditEvent[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: AuditEvent[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/audit_events`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }
}

export interface PaymentsCheckoutScenePoliciesListParams {
  page?: number;
  pageSize?: number;
}

export interface PaymentsCheckoutScenePoliciesRetrieveParams {
  scene?: string;
  appArchitecture?: string;
  osFamily?: string;
  paymentMethod: string;
}

export class PaymentsCheckoutScenePoliciesApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Checkout scene policy list. */
  async list(params?: PaymentsCheckoutScenePoliciesListParams, requestOptions?: ApiRequestOptions): Promise<{ items: CheckoutScenePolicyItem[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: CheckoutScenePolicyItem[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/checkout_scene_policies`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Create or replace a checkout scene rule. */
  async update(policyId: string, body: CheckoutScenePolicyUpsertRequest, requestOptions?: ApiRequestOptions): Promise<{ configured: boolean; productCode?: string | null; matchedScope?: string | null; }> {
    return this.client.request<{ configured: boolean; productCode?: string | null; matchedScope?: string | null; }>(backendApiPath(`/payments/checkout_scene_policies/${serializePathParameter(policyId, { name: 'policyId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PUT' as any, body, contentType: 'application/json', sdkworkUnwrapKind: 'data' });
  }

/** Resolve the checkout product for a buyer context. */
  async retrieve(params: PaymentsCheckoutScenePoliciesRetrieveParams, requestOptions?: ApiRequestOptions): Promise<{ configured: boolean; productCode?: string | null; matchedScope?: string | null; }> {
    const query = buildQueryString([
      { name: 'scene', value: params.scene, style: 'form', explode: true, allowReserved: false },
      { name: 'app_architecture', value: params.appArchitecture, style: 'form', explode: true, allowReserved: false },
      { name: 'os_family', value: params.osFamily, style: 'form', explode: true, allowReserved: false },
      { name: 'payment_method', value: params.paymentMethod, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ configured: boolean; productCode?: string | null; matchedScope?: string | null; }>(appendQueryString(backendApiPath(`/payments/checkout_scene_policy/resolve`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'data' });
  }
}

export interface PaymentsAttemptsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: 'created' | 'pending' | 'processing' | 'succeeded' | 'failed' | 'canceled' | 'closed';
  providerCode?: string;
  paymentIntentId?: string;
}

export class PaymentsAttemptsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment attempts list. */
  async list(params?: PaymentsAttemptsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentAttempt[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'payment_intent_id', value: params?.paymentIntentId, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentAttempt[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/attempts`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }
}

export interface PaymentsCertificatesListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  providerCode?: string;
  certificateType?: 'merchant_private_key' | 'provider_public_key' | 'platform_certificate' | 'webhook_secret';
  expiringWithinDays?: number;
}

export interface PaymentsCertificatesCreateParams {
  idempotencyKey: string;
}

export class PaymentsCertificatesApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Certificates list. */
  async list(params?: PaymentsCertificatesListParams, requestOptions?: ApiRequestOptions): Promise<{ items: Certificate[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'certificate_type', value: params?.certificateType, style: 'form', explode: true, allowReserved: false },
      { name: 'expiring_within_days', value: params?.expiringWithinDays, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: Certificate[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/certificates`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Certificate create (upload/register PEM). */
  async create(body: CreateCertificateCommand, params: PaymentsCertificatesCreateParams, requestOptions?: ApiRequestOptions): Promise<Certificate> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<Certificate>(backendApiPath(`/payments/certificates`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Certificate retrieve. */
  async retrieve(certificateId: string, requestOptions?: ApiRequestOptions): Promise<Certificate> {
    return this.client.request<Certificate>(backendApiPath(`/payments/certificates/${serializePathParameter(certificateId, { name: 'certificateId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Certificate delete. */
  async delete(certificateId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/certificates/${serializePathParameter(certificateId, { name: 'certificateId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsSubMerchantsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  providerAccountId?: string;
  providerCode?: string;
  status?: 'active' | 'inactive' | 'suspended' | 'deprecated';
}

export interface PaymentsSubMerchantsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsSubMerchantsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsSubMerchantsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Sub-merchants list (ISV/partner mode only). */
  async list(params?: PaymentsSubMerchantsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: SubMerchant[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_account_id', value: params?.providerAccountId, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: SubMerchant[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/sub_merchants`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Sub-merchant create (ISV/partner mode only). */
  async create(body: CreateSubMerchantCommand, params: PaymentsSubMerchantsCreateParams, requestOptions?: ApiRequestOptions): Promise<SubMerchant> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<SubMerchant>(backendApiPath(`/payments/sub_merchants`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Sub-merchant retrieve. */
  async retrieve(subMerchantId: string, requestOptions?: ApiRequestOptions): Promise<SubMerchant> {
    return this.client.request<SubMerchant>(backendApiPath(`/payments/sub_merchants/${serializePathParameter(subMerchantId, { name: 'subMerchantId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Sub-merchant update. */
  async update(subMerchantId: string, body: UpdateSubMerchantCommand, params: PaymentsSubMerchantsUpdateParams, requestOptions?: ApiRequestOptions): Promise<SubMerchant> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<SubMerchant>(backendApiPath(`/payments/sub_merchants/${serializePathParameter(subMerchantId, { name: 'subMerchantId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Sub-merchant delete. */
  async delete(subMerchantId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/sub_merchants/${serializePathParameter(subMerchantId, { name: 'subMerchantId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsRouteRulesListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: 'active' | 'inactive' | 'deprecated';
  channelId?: string;
}

export interface PaymentsRouteRulesCreateParams {
  idempotencyKey: string;
}

export interface PaymentsRouteRulesUpdateParams {
  idempotencyKey: string;
}

export class PaymentsRouteRulesApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Route rules list. */
  async list(params?: PaymentsRouteRulesListParams, requestOptions?: ApiRequestOptions): Promise<{ items: RouteRule[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'channel_id', value: params?.channelId, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: RouteRule[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/route_rules`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Route rule create. */
  async create(body: CreateRouteRuleCommand, params: PaymentsRouteRulesCreateParams, requestOptions?: ApiRequestOptions): Promise<RouteRule> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<RouteRule>(backendApiPath(`/payments/route_rules`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Route rule update. */
  async update(routeRuleId: string, body: UpdateRouteRuleCommand, params: PaymentsRouteRulesUpdateParams, requestOptions?: ApiRequestOptions): Promise<RouteRule> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<RouteRule>(backendApiPath(`/payments/route_rules/${serializePathParameter(routeRuleId, { name: 'routeRuleId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Route rule delete. */
  async delete(routeRuleId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/route_rules/${serializePathParameter(routeRuleId, { name: 'routeRuleId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsChannelsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  providerCode?: string;
  methodId?: string;
  sceneCode?: 'app' | 'web' | 'mini_program' | 'api';
  status?: 'active' | 'inactive' | 'deprecated';
}

export interface PaymentsChannelsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsChannelsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsChannelsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment channels list. */
  async list(params?: PaymentsChannelsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentChannel[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'method_id', value: params?.methodId, style: 'form', explode: true, allowReserved: false },
      { name: 'scene_code', value: params?.sceneCode, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentChannel[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/channels`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Payment channel create. */
  async create(body: CreatePaymentChannelCommand, params: PaymentsChannelsCreateParams, requestOptions?: ApiRequestOptions): Promise<PaymentChannel> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentChannel>(backendApiPath(`/payments/channels`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Payment channel update. */
  async update(channelId: string, body: UpdatePaymentChannelCommand, params: PaymentsChannelsUpdateParams, requestOptions?: ApiRequestOptions): Promise<PaymentChannel> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentChannel>(backendApiPath(`/payments/channels/${serializePathParameter(channelId, { name: 'channelId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Payment channel delete. */
  async delete(channelId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/channels/${serializePathParameter(channelId, { name: 'channelId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsProviderAccountsCredentialsRotateParams {
  idempotencyKey: string;
}

export class PaymentsProviderAccountsCredentialsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Provider account credentials read (masked previews). */
  async retrieve(providerAccountId: string, requestOptions?: ApiRequestOptions): Promise<{ providerAccountId?: string; primarySecret?: string; webhookSecret?: string; certificate?: string; }> {
    return this.client.request<{ providerAccountId?: string; primarySecret?: string; webhookSecret?: string; certificate?: string; }>(backendApiPath(`/payments/provider_accounts/${serializePathParameter(providerAccountId, { name: 'providerAccountId', style: 'simple', explode: false })}/credentials`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Provider account credential rotation. */
  async rotate(providerAccountId: string, body: CredentialRotateCommand, params: PaymentsProviderAccountsCredentialsRotateParams, requestOptions?: ApiRequestOptions): Promise<ProviderAccount> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<ProviderAccount>(backendApiPath(`/payments/provider_accounts/${serializePathParameter(providerAccountId, { name: 'providerAccountId', style: 'simple', explode: false })}/credentials/rotate`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsProviderAccountsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  providerCode?: 'stripe' | 'alipay' | 'wechat_pay' | 'sandbox';
  environment?: 'development' | 'sandbox' | 'production';
  accountMode?: 'direct' | 'partner';
  status?: 'active' | 'inactive' | 'suspended' | 'deprecated';
}

export interface PaymentsProviderAccountsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsProviderAccountsUpdateParams {
  idempotencyKey: string;
}

export interface PaymentsProviderAccountsTestParams {
  idempotencyKey: string;
}

export class PaymentsProviderAccountsApi {
  private client: HttpClient;
  public readonly credentials: PaymentsProviderAccountsCredentialsApi;

  constructor(client: HttpClient) {
    this.client = client;
    this.credentials = new PaymentsProviderAccountsCredentialsApi(client);
  }


/** Provider accounts list. */
  async list(params?: PaymentsProviderAccountsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: ProviderAccount[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'environment', value: params?.environment, style: 'form', explode: true, allowReserved: false },
      { name: 'account_mode', value: params?.accountMode, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: ProviderAccount[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/provider_accounts`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Provider account create. */
  async create(body: CreateProviderAccountCommand, params: PaymentsProviderAccountsCreateParams, requestOptions?: ApiRequestOptions): Promise<ProviderAccount> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<ProviderAccount>(backendApiPath(`/payments/provider_accounts`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Provider account update. */
  async update(providerAccountId: string, body: UpdateProviderAccountCommand, params: PaymentsProviderAccountsUpdateParams, requestOptions?: ApiRequestOptions): Promise<ProviderAccount> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<ProviderAccount>(backendApiPath(`/payments/provider_accounts/${serializePathParameter(providerAccountId, { name: 'providerAccountId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Provider account delete. */
  async delete(providerAccountId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/provider_accounts/${serializePathParameter(providerAccountId, { name: 'providerAccountId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }

/** Provider account credential connectivity test. */
  async test(providerAccountId: string, params: PaymentsProviderAccountsTestParams, body?: ProviderAccountTestCommand, requestOptions?: ApiRequestOptions): Promise<ProviderAccountTestResult> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<ProviderAccountTestResult>(backendApiPath(`/payments/provider_accounts/${serializePathParameter(providerAccountId, { name: 'providerAccountId', style: 'simple', explode: false })}/test`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, ...(body !== undefined ? { body, contentType: 'application/json' } : {}), ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export class PaymentsCashierTokenSettingsKeyApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Reveal the anonymous cashier signing key */
  async retrieve(requestOptions?: ApiRequestOptions): Promise<CashierTokenSecretReveal> {
    return this.client.request<CashierTokenSecretReveal>(backendApiPath(`/payments/cashier_token_settings/key`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Set the anonymous cashier signing key */
  async update(body: CashierTokenKeySetCommand, requestOptions?: ApiRequestOptions): Promise<CashierTokenSetting> {
    return this.client.request<CashierTokenSetting>(backendApiPath(`/payments/cashier_token_settings/key`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PUT' as any, body, contentType: 'application/json', sdkworkUnwrapKind: 'item' });
  }
}

export class PaymentsCashierTokenSettingsApi {
  private client: HttpClient;
  public readonly key: PaymentsCashierTokenSettingsKeyApi;

  constructor(client: HttpClient) {
    this.client = client;
    this.key = new PaymentsCashierTokenSettingsKeyApi(client);
  }


/** Read the anonymous cashier key epoch */
  async retrieve(requestOptions?: ApiRequestOptions): Promise<CashierTokenSetting> {
    return this.client.request<CashierTokenSetting>(backendApiPath(`/payments/cashier_token_settings`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Enable or disable the anonymous cashier */
  async update(body: CashierTokenSettingUpdateCommand, requestOptions?: ApiRequestOptions): Promise<CashierTokenSetting> {
    return this.client.request<CashierTokenSetting>(backendApiPath(`/payments/cashier_token_settings`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', sdkworkUnwrapKind: 'item' });
  }

/** Rotate the anonymous cashier key epoch */
  async rotate(body?: CashierTokenSettingRotateCommand, requestOptions?: ApiRequestOptions): Promise<CashierTokenSetting> {
    return this.client.request<CashierTokenSetting>(backendApiPath(`/payments/cashier_token_settings/rotate`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, ...(body !== undefined ? { body, contentType: 'application/json' } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsDomainSettingsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsDomainSettingsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Read the payment H5 domain settings */
  async retrieve(requestOptions?: ApiRequestOptions): Promise<PaymentDomainSetting> {
    return this.client.request<PaymentDomainSetting>(backendApiPath(`/payments/domain_settings`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Save the payment H5 domain settings */
  async update(body: UpdatePaymentDomainSettingRequest, params: PaymentsDomainSettingsUpdateParams, requestOptions?: ApiRequestOptions): Promise<PaymentDomainSetting> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentDomainSetting>(backendApiPath(`/payments/domain_settings`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PUT' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsNotifyDomainsListParams {
  page?: number;
  pageSize?: number;
}

export interface PaymentsNotifyDomainsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsNotifyDomainsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsNotifyDomainsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** List payment notify domains */
  async list(params?: PaymentsNotifyDomainsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: NotifyDomain[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: NotifyDomain[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/notify_domains`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Create payment notify domain */
  async create(body: NotifyDomainCreateRequest, params: PaymentsNotifyDomainsCreateParams, requestOptions?: ApiRequestOptions): Promise<NotifyDomain> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<NotifyDomain>(backendApiPath(`/payments/notify_domains`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Update payment notify domain */
  async update(domainId: string, body: NotifyDomainUpdateRequest, params: PaymentsNotifyDomainsUpdateParams, requestOptions?: ApiRequestOptions): Promise<NotifyDomain> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<NotifyDomain>(backendApiPath(`/payments/notify_domains/${serializePathParameter(domainId, { name: 'domainId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Delete payment notify domain */
  async delete(domainId: string, requestOptions?: ApiRequestOptions): Promise<void> {
    return this.client.request<void>(backendApiPath(`/payments/notify_domains/${serializePathParameter(domainId, { name: 'domainId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'DELETE' as any });
  }
}

export interface PaymentsMethodsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: 'active' | 'inactive' | 'deprecated';
}

export interface PaymentsMethodsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsMethodsUpdateParams {
  idempotencyKey: string;
}

export class PaymentsMethodsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment methods list. */
  async list(params?: PaymentsMethodsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentMethod[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentMethod[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/methods`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Payment method create. */
  async create(body: CreatePaymentMethodCommand, params: PaymentsMethodsCreateParams, requestOptions?: ApiRequestOptions): Promise<PaymentMethod> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentMethod>(backendApiPath(`/payments/methods`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Payment method update. */
  async update(methodKey: string, body: UpdatePaymentMethodCommand, params: PaymentsMethodsUpdateParams, requestOptions?: ApiRequestOptions): Promise<PaymentMethod> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<PaymentMethod>(backendApiPath(`/payments/methods/${serializePathParameter(methodKey, { name: 'methodKey', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'PATCH' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsRefundsSummaryRetrieveParams {
  q?: string;
  status?: 'submitted' | 'processing' | 'succeeded' | 'failed' | 'closed';
  orderId?: string;
  paymentIntentId?: string;
  providerCode?: string;
  currencyCode?: string;
  reasonCode?: 'customer_request' | 'duplicate' | 'fraud' | 'service_failure' | 'other';
  createdAfter?: string;
  createdBefore?: string;
}

export class PaymentsRefundsSummaryApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Refunds summary. */
  async retrieve(params?: PaymentsRefundsSummaryRetrieveParams, requestOptions?: ApiRequestOptions): Promise<RefundSummary> {
    const query = buildQueryString([
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'order_id', value: params?.orderId, style: 'form', explode: true, allowReserved: false },
      { name: 'payment_intent_id', value: params?.paymentIntentId, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'currency_code', value: params?.currencyCode, style: 'form', explode: true, allowReserved: false },
      { name: 'reason_code', value: params?.reasonCode, style: 'form', explode: true, allowReserved: false },
      { name: 'created_after', value: params?.createdAfter, style: 'form', explode: true, allowReserved: false },
      { name: 'created_before', value: params?.createdBefore, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<RefundSummary>(appendQueryString(backendApiPath(`/payments/refunds/summary`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsRefundsListParams {
  page?: number;
  pageSize?: number;
  q?: string;
  status?: 'submitted' | 'processing' | 'succeeded' | 'failed' | 'closed';
  orderId?: string;
  paymentIntentId?: string;
  providerCode?: string;
  currencyCode?: string;
  reasonCode?: 'customer_request' | 'duplicate' | 'fraud' | 'service_failure' | 'other';
  createdAfter?: string;
  createdBefore?: string;
}

export interface PaymentsRefundsCreateParams {
  idempotencyKey: string;
}

export interface PaymentsRefundsRetryParams {
  idempotencyKey: string;
}

export class PaymentsRefundsApi {
  private client: HttpClient;
  public readonly summary: PaymentsRefundsSummaryApi;

  constructor(client: HttpClient) {
    this.client = client;
    this.summary = new PaymentsRefundsSummaryApi(client);
  }


/** Refunds list. */
  async list(params?: PaymentsRefundsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: Refund[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'order_id', value: params?.orderId, style: 'form', explode: true, allowReserved: false },
      { name: 'payment_intent_id', value: params?.paymentIntentId, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'currency_code', value: params?.currencyCode, style: 'form', explode: true, allowReserved: false },
      { name: 'reason_code', value: params?.reasonCode, style: 'form', explode: true, allowReserved: false },
      { name: 'created_after', value: params?.createdAfter, style: 'form', explode: true, allowReserved: false },
      { name: 'created_before', value: params?.createdBefore, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: Refund[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/refunds`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Refund create. */
  async create(body: CreateRefundCommand, params: PaymentsRefundsCreateParams, requestOptions?: ApiRequestOptions): Promise<Refund> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<Refund>(backendApiPath(`/payments/refunds`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'item' });
  }

/** Refund retrieve. */
  async retrieve(refundId: string, requestOptions?: ApiRequestOptions): Promise<Refund> {
    return this.client.request<Refund>(backendApiPath(`/payments/refunds/${serializePathParameter(refundId, { name: 'refundId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }

/** Refund provider submission retry. */
  async retry(refundId: string, body: RetryRefundCommand, params: PaymentsRefundsRetryParams, requestOptions?: ApiRequestOptions): Promise<SdkWorkCommandData> {
    const requestHeaders = buildRequestHeaders(
      {
        'Idempotency-Key': { value: params.idempotencyKey, style: 'simple', explode: false },
      },
      {}
    );
    return this.client.request<SdkWorkCommandData>(backendApiPath(`/payments/refunds/${serializePathParameter(refundId, { name: 'refundId', style: 'simple', explode: false })}/retry`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'POST' as any, body, contentType: 'application/json', ...(requestHeaders !== undefined ? { headers: requestHeaders } : {}), sdkworkUnwrapKind: 'command' });
  }
}

export interface PaymentsIntentsEventsListParams {
  page?: number;
  pageSize?: number;
}

export class PaymentsIntentsEventsApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment intent lifecycle events. */
  async list(paymentIntentId: string, params?: PaymentsIntentsEventsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentEvent[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentEvent[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/intents/${serializePathParameter(paymentIntentId, { name: 'paymentIntentId', style: 'simple', explode: false })}/events`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }
}

export interface PaymentsIntentsSummaryRetrieveParams {
  q?: string;
  status?: string;
  ownerUserId?: string;
  orderId?: string;
  providerCode?: string;
  currencyCode?: string;
  createdAfter?: string;
  createdBefore?: string;
}

export class PaymentsIntentsSummaryApi {
  private client: HttpClient;

  constructor(client: HttpClient) {
    this.client = client;
  }


/** Payment intents summary. */
  async retrieve(params?: PaymentsIntentsSummaryRetrieveParams, requestOptions?: ApiRequestOptions): Promise<PaymentIntentSummary> {
    const query = buildQueryString([
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'owner_user_id', value: params?.ownerUserId, style: 'form', explode: true, allowReserved: false },
      { name: 'order_id', value: params?.orderId, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'currency_code', value: params?.currencyCode, style: 'form', explode: true, allowReserved: false },
      { name: 'created_after', value: params?.createdAfter, style: 'form', explode: true, allowReserved: false },
      { name: 'created_before', value: params?.createdBefore, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<PaymentIntentSummary>(appendQueryString(backendApiPath(`/payments/intents/summary`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }
}

export interface PaymentsIntentsListParams {
  page?: number;
  pageSize?: number;
  sort?: string;
  q?: string;
  status?: string;
  ownerUserId?: string;
  orderId?: string;
  providerCode?: string;
  currencyCode?: string;
  createdAfter?: string;
  createdBefore?: string;
}

export class PaymentsIntentsApi {
  private client: HttpClient;
  public readonly summary: PaymentsIntentsSummaryApi;
  public readonly events: PaymentsIntentsEventsApi;

  constructor(client: HttpClient) {
    this.client = client;
    this.summary = new PaymentsIntentsSummaryApi(client);
    this.events = new PaymentsIntentsEventsApi(client);
  }


/** Payment intents list. */
  async list(params?: PaymentsIntentsListParams, requestOptions?: ApiRequestOptions): Promise<{ items: PaymentIntent[]; pageInfo: PageInfo; }> {
    const query = buildQueryString([
      { name: 'page', value: params?.page, style: 'form', explode: true, allowReserved: false },
      { name: 'page_size', value: params?.pageSize, style: 'form', explode: true, allowReserved: false },
      { name: 'sort', value: params?.sort, style: 'form', explode: true, allowReserved: false },
      { name: 'q', value: params?.q, style: 'form', explode: true, allowReserved: false },
      { name: 'status', value: params?.status, style: 'form', explode: true, allowReserved: false },
      { name: 'owner_user_id', value: params?.ownerUserId, style: 'form', explode: true, allowReserved: false },
      { name: 'order_id', value: params?.orderId, style: 'form', explode: true, allowReserved: false },
      { name: 'provider_code', value: params?.providerCode, style: 'form', explode: true, allowReserved: false },
      { name: 'currency_code', value: params?.currencyCode, style: 'form', explode: true, allowReserved: false },
      { name: 'created_after', value: params?.createdAfter, style: 'form', explode: true, allowReserved: false },
      { name: 'created_before', value: params?.createdBefore, style: 'form', explode: true, allowReserved: false },
    ]);
    return this.client.request<{ items: PaymentIntent[]; pageInfo: PageInfo; }>(appendQueryString(backendApiPath(`/payments/intents`), query), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'page' });
  }

/** Payment intent retrieve. */
  async retrieve(paymentIntentId: string, requestOptions?: ApiRequestOptions): Promise<PaymentIntent> {
    return this.client.request<PaymentIntent>(backendApiPath(`/payments/intents/${serializePathParameter(paymentIntentId, { name: 'paymentIntentId', style: 'simple', explode: false })}`), { ...(requestOptions?.signal !== undefined ? { signal: requestOptions.signal } : {}), ...(requestOptions?.timeout !== undefined ? { timeout: requestOptions.timeout } : {}), method: 'GET' as any, sdkworkUnwrapKind: 'item' });
  }
}

export class PaymentsApi {
  public readonly intents: PaymentsIntentsApi;
  public readonly refunds: PaymentsRefundsApi;
  public readonly methods: PaymentsMethodsApi;
  public readonly notifyDomains: PaymentsNotifyDomainsApi;
  public readonly domainSettings: PaymentsDomainSettingsApi;
  public readonly cashierTokenSettings: PaymentsCashierTokenSettingsApi;
  public readonly providerAccounts: PaymentsProviderAccountsApi;
  public readonly channels: PaymentsChannelsApi;
  public readonly routeRules: PaymentsRouteRulesApi;
  public readonly subMerchants: PaymentsSubMerchantsApi;
  public readonly certificates: PaymentsCertificatesApi;
  public readonly attempts: PaymentsAttemptsApi;
  public readonly checkoutScenePolicies: PaymentsCheckoutScenePoliciesApi;
  public readonly auditEvents: PaymentsAuditEventsApi;
  public readonly webhookEvents: PaymentsWebhookEventsApi;
  public readonly reconciliationRuns: PaymentsReconciliationRunsApi;
  public readonly dev: PaymentsDevApi;
  public readonly paymentApps: PaymentsPaymentAppsApi;
  public readonly paymentMerchants: PaymentsPaymentMerchantsApi;
  public readonly merchantBindings: PaymentsMerchantBindingsApi;

  constructor(client: HttpClient) {
    this.intents = new PaymentsIntentsApi(client);
    this.refunds = new PaymentsRefundsApi(client);
    this.methods = new PaymentsMethodsApi(client);
    this.notifyDomains = new PaymentsNotifyDomainsApi(client);
    this.domainSettings = new PaymentsDomainSettingsApi(client);
    this.cashierTokenSettings = new PaymentsCashierTokenSettingsApi(client);
    this.providerAccounts = new PaymentsProviderAccountsApi(client);
    this.channels = new PaymentsChannelsApi(client);
    this.routeRules = new PaymentsRouteRulesApi(client);
    this.subMerchants = new PaymentsSubMerchantsApi(client);
    this.certificates = new PaymentsCertificatesApi(client);
    this.attempts = new PaymentsAttemptsApi(client);
    this.checkoutScenePolicies = new PaymentsCheckoutScenePoliciesApi(client);
    this.auditEvents = new PaymentsAuditEventsApi(client);
    this.webhookEvents = new PaymentsWebhookEventsApi(client);
    this.reconciliationRuns = new PaymentsReconciliationRunsApi(client);
    this.dev = new PaymentsDevApi(client);
    this.paymentApps = new PaymentsPaymentAppsApi(client);
    this.paymentMerchants = new PaymentsPaymentMerchantsApi(client);
    this.merchantBindings = new PaymentsMerchantBindingsApi(client);
  }

}

export function createPaymentsApi(client: HttpClient): PaymentsApi {
  return new PaymentsApi(client);
}

function appendQueryString(path: string, rawQueryString: string): string {
  const query = rawQueryString.replace(/^\?+/, '');
  if (!query) {
    return path;
  }
  return path.includes('?') ? `${path}&${query}` : `${path}?${query}`;
}

interface PathParameterSpec {
  name: string;
  style: string;
  explode: boolean;
}

function serializePathParameter(value: unknown, spec: PathParameterSpec): string {
  if (value === undefined || value === null) {
    return '';
  }

  const style = spec.style || 'simple';
  if (Array.isArray(value)) {
    return serializePathArray(spec.name, value, style, spec.explode);
  }
  if (typeof value === 'object') {
    return serializePathObject(spec.name, value as Record<string, unknown>, style, spec.explode);
  }
  return pathPrefix(spec.name, style, false) + encodePathValue(serializePathPrimitive(value));
}

function serializePathArray(name: string, values: unknown[], style: string, explode: boolean): string {
  const serialized = values
    .filter((item) => item !== undefined && item !== null)
    .map((item) => encodePathValue(serializePathPrimitive(item)));
  if (serialized.length === 0) {
    return pathPrefix(name, style, false);
  }
  if (style === 'matrix') {
    return explode
      ? serialized.map((item) => `;${name}=${item}`).join('')
      : `;${name}=${serialized.join(',')}`;
  }
  return pathPrefix(name, style, false) + serialized.join(explode ? '.' : ',');
}

function serializePathObject(name: string, value: Record<string, unknown>, style: string, explode: boolean): string {
  const entries = Object.entries(value).filter(([, entryValue]) => entryValue !== undefined && entryValue !== null);
  if (entries.length === 0) {
    return pathPrefix(name, style, true);
  }
  if (style === 'matrix') {
    return explode
      ? entries.map(([key, entryValue]) => `;${encodePathValue(key)}=${encodePathValue(serializePathPrimitive(entryValue))}`).join('')
      : `;${name}=${entries.flatMap(([key, entryValue]) => [encodePathValue(key), encodePathValue(serializePathPrimitive(entryValue))]).join(',')}`;
  }
  const serialized = explode
    ? entries.map(([key, entryValue]) => `${encodePathValue(key)}=${encodePathValue(serializePathPrimitive(entryValue))}`).join(style === 'label' ? '.' : ',')
    : entries.flatMap(([key, entryValue]) => [encodePathValue(key), encodePathValue(serializePathPrimitive(entryValue))]).join(',');
  return pathPrefix(name, style, true) + serialized;
}

function pathPrefix(name: string, style: string, _objectValue: boolean): string {
  if (style === 'label') return '.';
  if (style === 'matrix') return `;${name}`;
  return '';
}

function encodePathValue(value: string): string {
  return encodeURIComponent(value);
}

function serializePathPrimitive(value: unknown): string {
  if (value instanceof Date) {
    return value.toISOString();
  }
  if (typeof value === 'object') {
    return JSON.stringify(value);
  }
  return String(value);
}
interface QueryParameterSpec {
  name: string;
  value: unknown;
  style: string;
  explode: boolean;
  allowReserved: boolean;
  contentType?: string;
}

function buildQueryString(parameters: QueryParameterSpec[]): string {
  const pairs: string[] = [];
  for (const parameter of parameters) {
    appendSerializedParameter(pairs, parameter);
  }
  return pairs.join('&');
}

function appendSerializedParameter(pairs: string[], parameter: QueryParameterSpec): void {
  if (parameter.value === undefined || parameter.value === null) {
    return;
  }

  if (parameter.contentType) {
    pairs.push(`${encodeQueryComponent(parameter.name)}=${encodeQueryValue(JSON.stringify(parameter.value), parameter.allowReserved)}`);
    return;
  }

  const style = parameter.style || 'form';
  if (style === 'deepObject') {
    appendDeepObjectParameter(pairs, parameter.name, parameter.value, parameter.allowReserved);
    return;
  }

  if (Array.isArray(parameter.value)) {
    appendArrayParameter(pairs, parameter.name, parameter.value, style, parameter.explode, parameter.allowReserved);
    return;
  }

  if (typeof parameter.value === 'object') {
    appendObjectParameter(pairs, parameter.name, parameter.value as Record<string, unknown>, style, parameter.explode, parameter.allowReserved);
    return;
  }

  pairs.push(`${encodeQueryComponent(parameter.name)}=${encodeQueryValue(serializePrimitive(parameter.value), parameter.allowReserved)}`);
}

function appendArrayParameter(
  pairs: string[],
  name: string,
  value: unknown[],
  style: string,
  explode: boolean,
  allowReserved: boolean,
): void {
  const values = value
    .filter((item) => item !== undefined && item !== null)
    .map((item) => serializePrimitive(item));
  if (values.length === 0) {
    return;
  }

  if (style === 'form' && explode) {
    for (const item of values) {
      pairs.push(`${encodeQueryComponent(name)}=${encodeQueryValue(item, allowReserved)}`);
    }
    return;
  }

  pairs.push(`${encodeQueryComponent(name)}=${encodeQueryValue(values.join(','), allowReserved)}`);
}

function appendObjectParameter(
  pairs: string[],
  name: string,
  value: Record<string, unknown>,
  style: string,
  explode: boolean,
  allowReserved: boolean,
): void {
  const entries = Object.entries(value).filter(([, entryValue]) => entryValue !== undefined && entryValue !== null);
  if (entries.length === 0) {
    return;
  }

  if (style === 'form' && explode) {
    for (const [key, entryValue] of entries) {
      pairs.push(`${encodeQueryComponent(key)}=${encodeQueryValue(serializePrimitive(entryValue), allowReserved)}`);
    }
    return;
  }

  const serialized = entries.flatMap(([key, entryValue]) => [key, serializePrimitive(entryValue)]).join(',');
  pairs.push(`${encodeQueryComponent(name)}=${encodeQueryValue(serialized, allowReserved)}`);
}

function appendDeepObjectParameter(
  pairs: string[],
  name: string,
  value: unknown,
  allowReserved: boolean,
): void {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    pairs.push(`${encodeQueryComponent(name)}=${encodeQueryValue(serializePrimitive(value), allowReserved)}`);
    return;
  }

  for (const [key, entryValue] of Object.entries(value as Record<string, unknown>)) {
    if (entryValue === undefined || entryValue === null) {
      continue;
    }
    pairs.push(`${encodeQueryComponent(`${name}[${key}]`)}=${encodeQueryValue(serializePrimitive(entryValue), allowReserved)}`);
  }
}

function serializePrimitive(value: unknown): string {
  if (value instanceof Date) {
    return value.toISOString();
  }
  if (typeof value === 'object') {
    return JSON.stringify(value);
  }
  return String(value);
}

function encodeQueryComponent(value: string): string {
  return encodeURIComponent(value);
}

function encodeQueryValue(value: string, allowReserved: boolean): string {
  const encoded = encodeURIComponent(value);
  if (!allowReserved) {
    return encoded;
  }
  return encoded.replace(/%3A/gi, ':')
    .replace(/%2F/gi, '/')
    .replace(/%3F/gi, '?')
    .replace(/%23/gi, '#')
    .replace(/%5B/gi, '[')
    .replace(/%5D/gi, ']')
    .replace(/%40/gi, '@')
    .replace(/%21/gi, '!')
    .replace(/%24/gi, '$')
    .replace(/%26/gi, '&')
    .replace(/%27/gi, "'")
    .replace(/%28/gi, '(')
    .replace(/%29/gi, ')')
    .replace(/%2A/gi, '*')
    .replace(/%2B/gi, '+')
    .replace(/%2C/gi, ',')
    .replace(/%3B/gi, ';')
    .replace(/%3D/gi, '=');
}
function buildRequestHeaders(
  headers: Record<string, HeaderParameterSpec | undefined>,
  cookies: Record<string, HeaderParameterSpec | undefined> = {},
): Record<string, string> | undefined {
  const requestHeaders: Record<string, string> = {};

  for (const [name, parameter] of Object.entries(headers)) {
    const serialized = serializeParameterValue(parameter);
    if (serialized !== undefined) {
      requestHeaders[name] = serialized;
    }
  }

  const cookieHeader = buildCookieHeader(cookies);
  if (cookieHeader) {
    requestHeaders.Cookie = requestHeaders.Cookie
      ? `${requestHeaders.Cookie}; ${cookieHeader}`
      : cookieHeader;
  }

  return Object.keys(requestHeaders).length > 0 ? requestHeaders : undefined;
}

interface HeaderParameterSpec {
  value: unknown;
  style: string;
  explode: boolean;
  contentType?: string;
}

function buildCookieHeader(cookies: Record<string, HeaderParameterSpec | undefined>): string | undefined {
  const pairs: string[] = [];
  for (const [name, parameter] of Object.entries(cookies)) {
    const serialized = serializeParameterValue(parameter);
    if (serialized !== undefined) {
      pairs.push(`${encodeURIComponent(name)}=${encodeURIComponent(serialized)}`);
    }
  }
  return pairs.length > 0 ? pairs.join('; ') : undefined;
}

function serializeParameterValue(parameter: HeaderParameterSpec | undefined): string | undefined {
  const value = parameter?.value;
  if (value === undefined || value === null) {
    return undefined;
  }
  if (parameter?.contentType) {
    return JSON.stringify(value);
  }
  if (value instanceof Date) {
    return value.toISOString();
  }
  if (Array.isArray(value)) {
    return value.map((item) => serializeHeaderPrimitive(item)).join(',');
  }
  if (typeof value === 'object' && value !== null) {
    return serializeHeaderObject(value as Record<string, unknown>, parameter?.explode === true);
  }
  return serializeHeaderPrimitive(value);
}

function serializeHeaderObject(value: Record<string, unknown>, explode: boolean): string {
  const entries = Object.entries(value).filter(([, entryValue]) => entryValue !== undefined && entryValue !== null);
  if (explode) {
    return entries.map(([key, entryValue]) => `${key}=${serializeHeaderPrimitive(entryValue)}`).join(',');
  }
  return entries.flatMap(([key, entryValue]) => [key, serializeHeaderPrimitive(entryValue)]).join(',');
}

function serializeHeaderPrimitive(value: unknown): string {
  if (value instanceof Date) {
    return value.toISOString();
  }
  return String(value);
}
