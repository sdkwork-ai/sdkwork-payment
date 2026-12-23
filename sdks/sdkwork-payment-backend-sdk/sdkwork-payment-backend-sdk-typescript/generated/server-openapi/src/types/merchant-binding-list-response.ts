import type { MerchantBinding } from './merchant-binding';
import type { PageInfo } from './page-info';

export interface MerchantBindingListResponse {
  code: 0;
  data: unknown & { items: MerchantBinding[]; pageInfo: PageInfo; };
  /** Server-owned request correlation id. */
  traceId: string;
}
