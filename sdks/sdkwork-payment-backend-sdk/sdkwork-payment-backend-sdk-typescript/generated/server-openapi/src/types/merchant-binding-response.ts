import type { MerchantBinding } from './merchant-binding';

export interface MerchantBindingResponse {
  code: 0;
  data: unknown & { item: MerchantBinding; };
  /** Server-owned request correlation id. */
  traceId: string;
}
