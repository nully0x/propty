import type { TransactionDirection, TransactionEventType, TransactionStatus } from './api';

const statusLabels: Record<TransactionStatus, string> = {
  pending: 'Pending',
  verified: 'Verified',
  disputed: 'Disputed',
  voided: 'Voided',
};

export function transactionStatusLabel(status: TransactionStatus): string {
  return statusLabels[status];
}

const directionLabels: Record<TransactionDirection, string> = {
  payment_in: 'Payment in',
  expense_out: 'Expense out',
  rent_payment: 'Rent payment',
};

export function transactionDirectionLabel(direction: TransactionDirection): string {
  return directionLabels[direction];
}

const eventLabels: Record<TransactionEventType, string> = {
  created: 'Created',
  verified: 'Verified',
  disputed: 'Disputed',
  resubmitted: 'Resubmitted',
  voided: 'Voided',
};

export function transactionEventLabel(event: TransactionEventType): string {
  return eventLabels[event];
}

export type LedgerFilter = 'all' | TransactionStatus;

export const ledgerFilters: { value: LedgerFilter; label: string }[] = [
  { value: 'all', label: 'All' },
  { value: 'pending', label: 'Pending action' },
  { value: 'verified', label: 'Verified' },
  { value: 'disputed', label: 'Disputed' },
  { value: 'voided', label: 'Voided' },
];

export function counterpartyRole(creatorRole: 'developer' | 'client'): 'developer' | 'client' {
  return creatorRole === 'client' ? 'developer' : 'client';
}
