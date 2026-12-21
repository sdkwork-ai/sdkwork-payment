export interface CreatePaymentCommand {
  orderId: string;
  paymentMethod?: string;
  amount?: string;
  businessOrderId?: string;
  businessType?: string;
  clientIp?: string;
  /** WeChat JSAPI payer openid */
  payerOpenId?: string;
  paymentProvider?: string;
  paymentScene?: string;
  productType?: string;
  /** Client-side PSP payment method payload (for example the Adyen Web Drop-in/Components paymentMethod object for cards, Apple Pay or Google Pay), forwarded to the provider adapter as payment metadata. */
  clientPaymentMethodPayload?: Record<string, unknown>;
}
