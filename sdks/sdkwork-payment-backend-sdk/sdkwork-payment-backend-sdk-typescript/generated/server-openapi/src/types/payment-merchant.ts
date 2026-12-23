export interface PaymentMerchant {
  id: string;
  providerCode: string;
  providerAccountId: string;
  merchantNo: string;
  accountMode: 'direct' | 'partner';
  displayName: string | null;
  environment: 'development' | 'sandbox' | 'production';
  settlementCurrency: string;
  status: 'active' | 'inactive' | 'deprecated';
  accountNo: string | null;
  accountName: string | null;
  version: string;
  createdAt: string;
  updatedAt: string;
}
