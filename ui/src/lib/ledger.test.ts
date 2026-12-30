import { describe, expect, it } from 'vitest';
import { counterpartyRole, ledgerFilters, transactionDirectionLabel, transactionEventLabel, transactionStatusLabel } from './ledger';

describe('ledger labels', () => {
  it('names statuses, directions, and events in sentence case', () => {
    expect(transactionStatusLabel('pending')).toBe('Pending');
    expect(transactionStatusLabel('verified')).toBe('Verified');
    expect(transactionStatusLabel('disputed')).toBe('Disputed');
    expect(transactionStatusLabel('voided')).toBe('Voided');
    expect(transactionDirectionLabel('payment_in')).toBe('Payment in');
    expect(transactionDirectionLabel('expense_out')).toBe('Expense out');
    expect(transactionDirectionLabel('rent_payment')).toBe('Rent payment');
    expect(transactionEventLabel('created')).toBe('Created');
    expect(transactionEventLabel('verified')).toBe('Verified');
    expect(transactionEventLabel('disputed')).toBe('Disputed');
    expect(transactionEventLabel('resubmitted')).toBe('Resubmitted');
    expect(transactionEventLabel('voided')).toBe('Voided');
  });

  it('lists the filter pills in order', () => {
    expect(ledgerFilters.map((f) => f.value)).toEqual(['all', 'pending', 'verified', 'disputed', 'voided']);
    expect(ledgerFilters.map((f) => f.label)).toEqual(['All', 'Pending action', 'Verified', 'Disputed', 'Voided']);
  });

  it('pairs developer and client as counterparties', () => {
    expect(counterpartyRole('client')).toBe('developer');
    expect(counterpartyRole('developer')).toBe('client');
  });
});
