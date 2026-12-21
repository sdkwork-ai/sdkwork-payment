import type { CheckoutScenePolicyItem } from './checkout-scene-policy-item';

export interface CheckoutScenePolicyResponse {
  code: 0;
  data: unknown & { item: CheckoutScenePolicyItem; };
  /** Server-owned request correlation id. */
  traceId: string;
}
