import type { MilestoneStatus, ProjectStatus } from './api';

const labels: Record<ProjectStatus, string> = {
  planning: 'Planning',
  in_progress: 'In progress',
  on_hold: 'On hold',
  completed: 'Completed',
  archived: 'Archived',
};

export function projectStatusLabel(status: ProjectStatus): string {
  return labels[status];
}

const milestoneLabels: Record<MilestoneStatus, string> = {
  not_started: 'Not started',
  in_progress: 'In progress',
  completed: 'Completed',
};

export function milestoneStatusLabel(status: MilestoneStatus): string {
  return milestoneLabels[status];
}

const locale = 'en-GB';

export const supportedCurrencies = ['NGN', 'USD', 'GBP', 'EUR', 'GHS', 'KES', 'ZAR'] as const;
export type SupportedCurrency = (typeof supportedCurrencies)[number];

const currencyNames: Record<SupportedCurrency, string> = {
  NGN: 'Nigerian Naira',
  USD: 'US Dollar',
  GBP: 'British Pound',
  EUR: 'Euro',
  GHS: 'Ghanaian Cedi',
  KES: 'Kenyan Shilling',
  ZAR: 'South African Rand',
};

export function currencyLabel(code: SupportedCurrency): string {
  return `${code} — ${currencyNames[code]}`;
}

/** `1250000.00` in NGN as `₦1,250,000.00`. Two decimals are exact in a double. */
export function formatMoney(decimal: string, currency: string): string {
  return new Intl.NumberFormat(locale, { style: 'currency', currency, currencyDisplay: 'narrowSymbol' }).format(
    Number(decimal),
  );
}

/** An ISO day as `15 Jan 2026`, read as a calendar day and not as an instant. */
export function formatDate(isoDay: string): string {
  const [year, month, day] = isoDay.split('-').map(Number);
  return new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'short', year: 'numeric' }).format(
    new Date(year, month - 1, day),
  );
}

export function formatDateTime(iso: string): string {
  return new Intl.DateTimeFormat(locale, { day: 'numeric', month: 'short', year: 'numeric', hour: 'numeric', minute: '2-digit' }).format(
    new Date(iso),
  );
}

export function fileSizeLabel(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export const acceptedUploadTypes = ['image/jpeg', 'image/png', 'image/webp', 'application/pdf'];
