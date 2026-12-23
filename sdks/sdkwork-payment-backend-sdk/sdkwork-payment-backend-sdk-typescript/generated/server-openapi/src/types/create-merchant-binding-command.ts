export interface CreateMerchantBindingCommand {
  paymentAppId: string;
  merchantId: string;
  productCodes: string[];
  confirmed?: boolean;
}
