import type { PaymentApp } from './payment-app';

export interface PaymentAppResponse {
  code: 0;
  data: unknown & { item: PaymentApp; };
  /** Server-owned request correlation id. */
  traceId: string;
}
