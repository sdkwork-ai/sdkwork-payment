export interface PaymentApp {
  id: string;
  providerCode: string;
  providerAppId: string;
  appKind: 'official_account' | 'mini_program' | 'mobile_app' | 'desktop_app' | 'web_app';
  sourceKind: 'iam_resource_account' | 'deploy_application';
  sourceId: string;
  displayName: string | null;
  status: 'active' | 'inactive';
  bindingCount: number;
  version: string;
  createdAt: string;
  updatedAt: string;
}
