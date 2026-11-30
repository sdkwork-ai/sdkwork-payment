export interface PaymentEvent {
  id: string;
  paymentIntentId: string;
  paymentAttemptId?: string;
  refundId?: string;
  eventType: 'intent_created' | 'attempt_created' | 'attempt_processing' | 'attempt_succeeded' | 'attempt_failed' | 'attempt_canceled' | 'attempt_closed' | 'refund_created' | 'refund_processing' | 'refund_succeeded' | 'refund_failed';
  fromStatus?: string;
  toStatus: string;
  providerCode?: string;
  providerTransactionId?: string;
  outTradeNo?: string;
  /** Payment amount as an integer in the currency's smallest unit (minor units, e.g. cents). */
  amount: string;
  currencyCode: string;
  source: 'owner_checkout' | 'provider_callback' | 'admin' | 'reconciliation' | 'system';
  actorId?: string;
  payload: Record<string, unknown>;
  createdAt: string;
}
