import type { PayerIdentity } from './payer-identity';

export interface CreateTestPaymentCommand {
  /** Payment method key (e.g., wechat_native, alipay_qr, alipay_wap, alipay_pc, stripe_card); must reference an active test-payment-capable method */
  methodKey: string;
  /** Test amount in integer minor units (1 = one cent; defaults to 1) */
  amount?: string;
  /** Test currency (defaults to CNY) */
  currencyCode?: string;
  payerIdentity?: PayerIdentity;
}
