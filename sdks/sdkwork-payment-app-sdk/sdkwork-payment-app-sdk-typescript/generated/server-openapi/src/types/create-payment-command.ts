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
  /** Payment-domain application identity for this checkout. Required when a credential account has multiple confirmed AppID associations for the selected product. */
  paymentAppId?: string;
  /** Optional receiving merchant target. Must be an active confirmed binding of paymentAppId; the server still derives the provider account from that merchant. */
  paymentMerchantId?: string;
  paymentScene?: string;
  productType?: string;
  /** Client-side PSP payment method payload (for example the Adyen Web Drop-in/Components paymentMethod object for cards, Apple Pay or Google Pay), forwarded to the provider adapter as payment metadata. */
  clientPaymentMethodPayload?: Record<string, unknown>;
}
