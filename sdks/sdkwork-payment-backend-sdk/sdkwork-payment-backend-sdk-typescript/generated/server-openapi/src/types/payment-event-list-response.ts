import type { PageInfo } from './page-info';
import type { PaymentEvent } from './payment-event';

export interface PaymentEventListResponse {
  code: 0;
  data: unknown & { items: PaymentEvent[]; pageInfo: PageInfo; };
  /** Server-owned request correlation id. */
  traceId: string;
}
