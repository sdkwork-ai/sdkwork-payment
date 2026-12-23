export interface MerchantBinding {
  id: string;
  paymentAppId: string;
  merchantId: string;
  status: 'active' | 'inactive';
  confirmationStatus: 'pending' | 'confirmed';
  confirmedAt?: string | null;
  confirmedBy?: string | null;
  products: ({ productCode: string; priority: number; status: 'active' | 'inactive'; })[];
  version: string;
  createdAt: string;
  updatedAt: string;
  providerCode: string;
  merchantNo: string;
  merchantName: string | null;
  environment: 'development' | 'sandbox' | 'production';
  merchantStatus: 'active' | 'inactive' | 'deprecated';
  providerAccountId: string;
}
