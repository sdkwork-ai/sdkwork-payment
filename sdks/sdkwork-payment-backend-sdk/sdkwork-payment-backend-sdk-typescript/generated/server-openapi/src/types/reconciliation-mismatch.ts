export interface ReconciliationMismatch {
  id?: string;
  runId?: string;
  paymentIntentId?: string | null;
  paymentAttemptId?: string | null;
  providerCode?: string;
  providerTransactionId?: string | null;
  outTradeNo?: string | null;
  mismatchKind?: 'amount' | 'currency' | 'status' | 'missing_local' | 'missing_provider';
  localStatus?: 'created' | 'pending' | 'processing' | 'succeeded' | 'failed' | 'canceled' | 'closed' | null;
  providerStatus?: 'pending' | 'succeeded' | 'failed' | 'canceled' | 'missing' | null;
  localAmount?: string;
  providerAmount?: string | null;
  currencyCode?: string;
  createdAt?: string;
}
