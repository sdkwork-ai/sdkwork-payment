import type { ReconciliationMismatch } from './reconciliation-mismatch';

export interface ReconciliationRun {
  id?: string;
  runNo?: string;
  providerCode?: string;
  providerAccountId?: string;
  reconciliationType?: 'daily' | 'weekly' | 'monthly' | 'manual' | 'settlement';
  periodStart?: string;
  periodEnd?: string;
  status?: 'pending' | 'queued' | 'running' | 'succeeded' | 'failed' | 'canceled';
  matchedCount?: number;
  mismatchedCount?: number;
  unmatchedCount?: number;
  totalDifferenceAmount?: string;
  currencyCode?: string;
  startedAt?: string | null;
  finishedAt?: string | null;
  failureReason?: string | null;
  mismatches?: ReconciliationMismatch[];
  createdAt?: string;
}
