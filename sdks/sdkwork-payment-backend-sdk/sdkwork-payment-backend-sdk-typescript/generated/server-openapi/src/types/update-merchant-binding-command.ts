export interface UpdateMerchantBindingCommand {
  confirmed?: boolean;
  status?: 'active' | 'inactive';
  productCodes?: string[];
}
