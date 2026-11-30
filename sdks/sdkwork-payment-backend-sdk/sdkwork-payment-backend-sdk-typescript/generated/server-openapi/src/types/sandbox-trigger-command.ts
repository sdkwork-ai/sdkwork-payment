export interface SandboxTriggerCommand {
  /** Must reference a development/sandbox environment account */
  providerAccountId: string;
  /** PSP event type: stripe payment_intent.succeeded, alipay TRADE_SUCCESS, wechat_pay TRANSACTION_SUCCESS */
  eventType: string;
  /** Amount copied verbatim into the synthetic provider notification payload: a provider wire value, not a payment API minor-unit amount (Alipay/PayPal report major-unit decimals here). */
  amount?: string;
  currencyCode?: string;
  /** Optional existing attempt out_trade_no to attach */
  outTradeNo?: string;
}
