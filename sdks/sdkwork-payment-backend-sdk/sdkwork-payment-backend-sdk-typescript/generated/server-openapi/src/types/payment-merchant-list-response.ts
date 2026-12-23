import type { PageInfo } from './page-info';
import type { PaymentMerchant } from './payment-merchant';

export interface PaymentMerchantListResponse {
  code: 0;
  data: unknown & { items: PaymentMerchant[]; pageInfo: PageInfo; };
  /** Server-owned request correlation id. */
  traceId: string;
}
