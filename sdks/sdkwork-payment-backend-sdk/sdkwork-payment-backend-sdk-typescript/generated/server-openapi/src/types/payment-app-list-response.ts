import type { PageInfo } from './page-info';
import type { PaymentApp } from './payment-app';

export interface PaymentAppListResponse {
  code: 0;
  data: unknown & { items: PaymentApp[]; pageInfo: PageInfo; };
  /** Server-owned request correlation id. */
  traceId: string;
}
