import { describe, expect, it } from 'vitest';

import type { AuditPack, AuditTransaction } from './api';
import { auditFilename, buildAuditCsv, buildAuditPdf, type ReportTheme } from './audit';

const theme: ReportTheme = {
  ink: [19, 35, 33],
  slate: [90, 107, 104],
  line: [226, 230, 227],
  paper: [255, 255, 255],
  patina: [31, 122, 109],
  brass: [138, 106, 31],
  brick: [168, 67, 47],
};

function fixtureTransaction(): AuditTransaction {
  return {
    transaction: {
      id: 't1',
      workspaceId: 'w1',
      scopeType: 'project',
      scopeId: 'p1',
      milestoneId: 'm1',
      amount: '650000.00',
      currency: 'NGN',
      direction: 'payment_in',
      paymentReference: 'BANK-REF-2',
      description: 'First, "corrected" transfer',
      paidAt: '2026-03-02',
      proof: null,
      status: 'verified',
      createdByUserId: 'u1',
      createdByRole: 'client',
      acknowledgedByUserId: 'u2',
      acknowledgedByRole: 'developer',
      acknowledgedAt: '2026-03-03T10:00:00Z',
      disputeReason: null,
      createdAt: '2026-03-02T09:00:00Z',
      updatedAt: '2026-03-03T10:00:00Z',
    },
    events: [
      {
        id: 'e1',
        transactionId: 't1',
        eventType: 'created',
        actorUserId: 'u1',
        actorRole: 'client',
        note: null,
        createdAt: '2026-03-02T09:00:00Z',
      },
      {
        id: 'e2',
        transactionId: 't1',
        eventType: 'verified',
        actorUserId: 'u2',
        actorRole: 'developer',
        note: null,
        createdAt: '2026-03-03T10:00:00Z',
      },
    ],
    createdByName: 'Ada Client',
    acknowledgedByName: 'Grace Developer',
  };
}

function fixturePack(): AuditPack {
  return {
    projectName: 'Lekki Villa',
    projectLocation: 'Plot 7, Lekki',
    projectStatus: 'in_progress',
    generatedAt: '2026-12-30T01:00:00Z',
    requestedBy: 'E2E Developer',
    summary: {
      currency: 'NGN',
      plannedBudget: '1000000.00',
      verifiedPaid: '650000.00',
      pendingAmount: '0.00',
      disputedAmount: '0.00',
      remainingBudget: '350000.00',
      percentFunded: 65,
      verifiedCount: 1,
      pendingCount: 0,
      disputedCount: 0,
      voidedCount: 0,
      milestones: [
        {
          milestoneId: 'm1',
          title: 'Foundation',
          sequenceOrder: 1,
          allocatedBudget: '500000.00',
          verifiedPaid: '650000.00',
          pendingAmount: '0.00',
          disputedAmount: '0.00',
          remainingBudget: '-150000.00',
        },
      ],
    },
    transactions: [fixtureTransaction()],
  };
}

describe('ui audit report templates', () => {
  it('builds the RFC-4180 CSV columns and rows from the audit pack data', () => {
    const csv = buildAuditCsv(fixturePack());
    expect(csv.startsWith('Date,Reference,Direction,Milestone,Description,Amount,Currency,Status,Created By,Verified By,Verified At,Dispute Reason\r\n')).toBe(true);
    expect(csv.endsWith('\r\n')).toBe(true);
    expect(csv).toContain('"First, ""corrected"" transfer"');
    expect(csv).toContain('2026-03-02');
    expect(csv).toContain('BANK-REF-2');
    expect(csv).toContain('payment_in');
    expect(csv).toContain('Foundation');
    expect(csv).toContain('650000.00');
    expect(csv).toContain('NGN');
    expect(csv).toContain('verified');
    expect(csv).toContain('Ada Client');
    expect(csv).toContain('Grace Developer');
    expect(csv).toContain('2026-03-03T10:00:00Z');
    expect(csv.trimEnd().split('\r\n')).toHaveLength(2);
  });

  it('derives the report filename from the project and generated date', () => {
    const pack = fixturePack();
    expect(auditFilename(pack, 'csv')).toBe('propty-audit-lekki-villa-2026-12-30.csv');
    expect(auditFilename(pack, 'pdf')).toBe('propty-audit-lekki-villa-2026-12-30.pdf');
    expect(auditFilename({ ...pack, projectName: '  ---  ' }, 'csv')).toBe('propty-audit-project-2026-12-30.csv');
  });

  it('renders the PDF report from the pack and the report theme', () => {
    const pdf = buildAuditPdf(fixturePack(), theme);
    expect(pdf.startsWith('%PDF-1.4')).toBe(true);
    expect(pdf.endsWith('%%EOF\n')).toBe(true);
    for (const needle of [
      'Propty Verified Ledger Report',
      'Lekki Villa',
      'Plot 7, Lekki',
      'Requested by: E2E Developer',
      'Planned Budget',
      'Verified Paid',
      '650000.00',
      '1000000.00',
      'Pending Sign-off',
      'Disputed',
      'Remaining Budget',
      'Milestone Breakdown',
      'Foundation',
      'Transaction Ledger',
      'BANK-REF-2',
      'Ada Client',
      'Grace Developer',
      'VERIFIED',
      'dual-party sign-off on Propty',
    ]) {
      expect(pdf).toContain(needle);
    }
  });

  it('escapes control characters in report text instead of injecting PDF operators', () => {
    const pack = fixturePack();
    pack.transactions[0].createdByName = 'A (B) \\ C';
    const pdf = buildAuditPdf(pack, theme);
    expect(pdf).toContain('(A \\(B\\) \\\\ C) Tj');
    pack.transactions[0].createdByName = 'Ada';
    expect(buildAuditPdf(pack, theme)).toContain('(Ada) Tj');
  });

  it('breaks a long ledger over multiple pages with a repeated table header', () => {
    const pack = fixturePack();
    pack.transactions = Array.from({ length: 60 }, (_, index) => {
      const base = fixtureTransaction();
      return { ...base, transaction: { ...base.transaction, id: `t${index}`, paymentReference: `REF-${index}` } };
    });
    const pdf = buildAuditPdf(pack, theme);
    const count = Number(pdf.match(/\/Count (\d+)/)?.[1]);
    expect(count).toBeGreaterThan(1);
    expect(pdf.match(/Transaction Ledger/g)?.length).toBeGreaterThanOrEqual(1);
    expect(pdf.match(/Reference/g)?.length).toBeGreaterThanOrEqual(2);
    expect(pdf).toContain('REF-0');
    expect(pdf).toContain('REF-59');
  });
});
