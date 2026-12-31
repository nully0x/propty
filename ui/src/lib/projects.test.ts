import { describe, expect, it } from 'vitest';
import {
  currencyLabel,
  fileSizeLabel,
  formatDate,
  formatDateTime,
  formatMoney,
  milestoneStatusLabel,
  projectStatusLabel,
  supportedCurrencies,
} from './projects';

describe('project formatting', () => {
  it('formats a decimal string in its currency without parsing it as a float first', () => {
    expect(formatMoney('1250000.00', 'NGN')).toBe('₦1,250,000.00');
    expect(formatMoney('0.00', 'USD')).toBe('$0.00');
    expect(formatMoney('9999999999999.99', 'GBP')).toBe('£9,999,999,999,999.99');
  });

  it('formats an ISO date as a calendar day, whatever the time zone', () => {
    const day = formatDate('2026-01-15');
    expect(day).toContain('2026');
    expect(day).toContain('Jan');
    expect(day).toContain('15');
    expect(formatDate('2026-12-31')).toContain('31');
  });

  it('formats a timestamp with its time', () => {
    const stamp = formatDateTime('2026-03-01T09:00:00Z');
    expect(stamp).toContain('2026');
    expect(stamp).toMatch(/\d{1,2}:\d{2}/);
  });

  it('names every status in sentence case', () => {
    expect(projectStatusLabel('planning')).toBe('Planning');
    expect(projectStatusLabel('in_progress')).toBe('In progress');
    expect(projectStatusLabel('on_hold')).toBe('On hold');
    expect(projectStatusLabel('completed')).toBe('Completed');
    expect(projectStatusLabel('archived')).toBe('Archived');
    expect(milestoneStatusLabel('not_started')).toBe('Not started');
    expect(milestoneStatusLabel('in_progress')).toBe('In progress');
    expect(milestoneStatusLabel('completed')).toBe('Completed');
  });

  it('offers the supported two-decimal currencies with NGN first', () => {
    expect([...supportedCurrencies]).toEqual(['NGN', 'USD', 'GBP', 'EUR', 'GHS', 'KES', 'ZAR']);
    expect(currencyLabel('NGN')).toBe('NGN — Nigerian Naira');
    expect(currencyLabel('USD')).toBe('USD — US Dollar');
    expect(currencyLabel('EUR')).toBe('EUR — Euro');
  });

  it('names a file size in units a person reads', () => {
    expect(fileSizeLabel(70)).toBe('70 B');
    expect(fileSizeLabel(2048)).toBe('2.0 KB');
    expect(fileSizeLabel(10_485_760)).toBe('10.0 MB');
  });
});
