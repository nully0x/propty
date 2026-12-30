import type { AuditPack, AuditTransaction, BudgetSummary, MilestoneBudgetBreakdown, TransactionStatus } from './api';

export type Rgb = readonly [number, number, number];

export interface ReportTheme {
  ink: Rgb;
  slate: Rgb;
  line: Rgb;
  paper: Rgb;
  patina: Rgb;
  brass: Rgb;
  brick: Rgb;
}

const CSV_HEADER = 'Date,Reference,Direction,Milestone,Description,Amount,Currency,Status,Created By,Verified By,Verified At,Dispute Reason';
const FOOTER_TEXT = 'Off-platform payments recorded and acknowledged via dual-party sign-off on Propty.';
const PAGE_W = 612;
const PAGE_H = 792;
const MARGIN = 48;
const CONTENT_BOTTOM = 54;

function milestoneTitle(pack: AuditPack, transaction: AuditTransaction['transaction']): string {
  if (!transaction.milestoneId) return '';
  return pack.summary.milestones.find((milestone) => milestone.milestoneId === transaction.milestoneId)?.title ?? '';
}

function escapeCsv(value: string): string {
  return /[",\r\n]/.test(value) ? `"${value.replaceAll('"', '""')}"` : value;
}

export function buildAuditCsv(pack: AuditPack): string {
  const rows = [CSV_HEADER];
  for (const item of pack.transactions) {
    const transaction = item.transaction;
    rows.push([
      transaction.paidAt,
      transaction.paymentReference,
      transaction.direction,
      milestoneTitle(pack, transaction),
      transaction.description,
      transaction.amount,
      transaction.currency,
      transaction.status,
      item.createdByName,
      item.acknowledgedByName ?? '',
      transaction.acknowledgedAt ?? '',
      transaction.disputeReason ?? '',
    ].map(escapeCsv).join(','));
  }
  return `${rows.join('\r\n')}\r\n`;
}

export function auditFilename(pack: AuditPack, extension: 'csv' | 'pdf'): string {
  const slug = pack.projectName
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean)
    .join('-')
    .slice(0, 40)
    .replace(/-+$/, '') || 'project';
  const date = pack.generatedAt.slice(0, 10);
  return `propty-audit-${slug}-${date}.${extension}`;
}

function cssRgb(name: string): Rgb {
  const probe = document.createElement('span');
  probe.style.cssText = 'position:absolute;visibility:hidden;';
  probe.style.colorScheme = 'light';
  probe.style.color = `var(${name})`;
  document.body.appendChild(probe);
  const value = getComputedStyle(probe).color;
  probe.remove();
  const match = value.match(/^rgba?\(\s*(\d+)[,\s]+(\d+)[,\s]+(\d+)/);
  if (!match) throw new Error(`the report design token ${name} did not resolve to a color`);
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

export function reportThemeFromCss(): ReportTheme {
  return {
    ink: cssRgb('--ink'),
    slate: cssRgb('--slate'),
    line: cssRgb('--line'),
    paper: cssRgb('--sheet'),
    patina: cssRgb('--patina'),
    brass: cssRgb('--brass'),
    brick: cssRgb('--brick'),
  };
}

function colorOp(color: Rgb): string {
  return `${(color[0] / 255).toFixed(3)} ${(color[1] / 255).toFixed(3)} ${(color[2] / 255).toFixed(3)} rg`;
}

function mix(color: Rgb, toward: Rgb, weight: number): Rgb {
  return [
    Math.round(color[0] * (1 - weight) + toward[0] * weight),
    Math.round(color[1] * (1 - weight) + toward[1] * weight),
    Math.round(color[2] * (1 - weight) + toward[2] * weight),
  ];
}

function statusColor(status: TransactionStatus, theme: ReportTheme): Rgb {
  const accent = status === 'verified'
    ? theme.patina
    : status === 'pending'
      ? theme.brass
      : status === 'disputed'
        ? theme.brick
        : theme.slate;
  return mix(accent, theme.paper, 0.85);
}

function escapePdf(value: string): string {
  let out = '(';
  for (const ch of value) {
    const code = ch.codePointAt(0) ?? 0;
    if (ch === '\\') out += '\\\\';
    else if (ch === '(') out += '\\(';
    else if (ch === ')') out += '\\)';
    else if (ch === '\n' || ch === '\r' || ch === '\t') out += ' ';
    else if (code >= 32 && code <= 126) out += ch;
    else if (code >= 160 && code <= 255) out += `\\${code.toString(8).padStart(3, '0')}`;
    else out += '?';
  }
  return `${out})`;
}

function fit(value: string, width: number, size: number): string {
  const maxChars = Math.max(1, Math.floor(width / (size * 0.52)));
  const chars = [...value];
  if (chars.length <= maxChars) return value;
  return `${chars.slice(0, Math.max(0, maxChars - 3)).join('')}...`;
}

class Pdf {
  private pages: string[][] = [];
  private y = PAGE_H - MARGIN;

  constructor(private readonly theme: ReportTheme) {
    this.newPage();
  }

  private newPage(): void {
    this.pages.push([`${colorOp(this.theme.paper)} 0 0 ${PAGE_W} ${PAGE_H} re f`]);
    this.y = PAGE_H - MARGIN;
  }

  private add(op: string): void {
    this.pages[this.pages.length - 1].push(op);
  }

  text(x: number, y: number, size: number, bold: boolean, value: string, color: Rgb = this.theme.ink): void {
    const font = bold ? 'F2' : 'F1';
    this.add(`${colorOp(color)} BT /${font} ${size} Tf ${x.toFixed(2)} ${y.toFixed(2)} Td ${escapePdf(value)} Tj ET`);
  }

  line(x1: number, y1: number, x2: number, y2: number): void {
    this.add(`${colorOp(this.theme.line)} 0.5 w ${x1.toFixed(2)} ${y1.toFixed(2)} m ${x2.toFixed(2)} ${y2.toFixed(2)} l S`);
  }

  rect(x: number, y: number, w: number, h: number, color: Rgb): void {
    this.add(`${colorOp(color)} ${x.toFixed(2)} ${y.toFixed(2)} ${w.toFixed(2)} ${h.toFixed(2)} re f`);
  }

  ensure(needed: number): void {
    if (this.y - needed < CONTENT_BOTTOM) {
      this.footer();
      this.newPage();
    }
  }

  private footer(): void {
    const number = this.pages.length;
    this.add(`${colorOp(this.theme.slate)} BT /F1 7 Tf ${MARGIN.toFixed(2)} 30 Td ${escapePdf(FOOTER_TEXT)} Tj ET`);
    this.add(`BT /F1 7 Tf ${(PAGE_W - MARGIN - 8).toFixed(2)} 30 Td (${number}) Tj ET`);
  }

  pageBreak(): void {
    this.footer();
    this.newPage();
  }

  finish(): string {
    this.footer();
    const pageCount = this.pages.length;
    const total = 4 + pageCount * 2;
    const objects: string[] = Array.from({ length: total }, () => '');
    objects[0] = '<< /Type /Catalog /Pages 2 0 R >>';
    const kids = Array.from({ length: pageCount }, (_, index) => `${5 + index * 2} 0 R`).join(' ');
    objects[1] = `<< /Type /Pages /Kids [${kids}] /Count ${pageCount} >>`;
    objects[2] = '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>';
    objects[3] = '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>';
    this.pages.forEach((ops, index) => {
      const pageId = 5 + index * 2;
      const contentId = 6 + index * 2;
      objects[pageId - 1] = `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 ${PAGE_W} ${PAGE_H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents ${contentId} 0 R >>`;
      const content = ops.join('\n');
      objects[contentId - 1] = `<< /Length ${content.length} >>\nstream\n${content}\nendstream`;
    });
    let out = '%PDF-1.4\n';
    const offsets = [0];
    objects.forEach((object, index) => {
      const id = index + 1;
      offsets.push(out.length);
      out += `${id} 0 obj\n${object}\nendobj\n`;
    });
    const xref = out.length;
    out += `xref\n0 ${total + 1}\n0000000000 65535 f \n`;
    for (const offset of offsets.slice(1)) out += `${String(offset).padStart(10, '0')} 00000 n \n`;
    out += `trailer\n<< /Size ${total + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    return out;
  }

  get cursor(): number {
    return this.y;
  }

  set cursor(value: number) {
    this.y = value;
  }
}

function moneyText(currency: string, amount: string): string {
  return `${currency} ${amount}`;
}

function drawHeader(pdf: Pdf, pack: AuditPack): void {
  pdf.ensure(110);
  pdf.text(MARGIN, pdf.cursor, 16, true, 'Propty Verified Ledger Report');
  pdf.cursor -= 22;
  pdf.text(MARGIN, pdf.cursor, 12, true, pack.projectName);
  pdf.cursor -= 15;
  if (pack.projectLocation) {
    pdf.text(MARGIN, pdf.cursor, 9, false, pack.projectLocation);
    pdf.cursor -= 13;
  }
  const generated = `${pack.generatedAt.replace('T', ' ').slice(0, 16)} UTC`;
  pdf.text(MARGIN, pdf.cursor, 9, false, `Generated: ${generated}`);
  pdf.cursor -= 13;
  pdf.text(MARGIN, pdf.cursor, 9, false, `Requested by: ${pack.requestedBy}`);
  pdf.cursor -= 24;
}

function drawSummary(pdf: Pdf, summary: BudgetSummary): void {
  pdf.ensure(140);
  pdf.text(MARGIN, pdf.cursor, 12, true, 'Executive Summary');
  pdf.cursor -= 16;
  const rows: [string, string][] = [
    ['Planned Budget', moneyText(summary.currency, summary.plannedBudget)],
    ['Verified Paid', moneyText(summary.currency, summary.verifiedPaid)],
    ['Pending Sign-off', moneyText(summary.currency, summary.pendingAmount)],
    ['Disputed', moneyText(summary.currency, summary.disputedAmount)],
    ['Remaining Budget', moneyText(summary.currency, summary.remainingBudget)],
  ];
  for (const [label, value] of rows) {
    pdf.line(MARGIN, pdf.cursor - 3, PAGE_W - MARGIN, pdf.cursor - 3);
    pdf.text(MARGIN + 2, pdf.cursor, 9, false, label);
    pdf.text(300, pdf.cursor, 9, true, value);
    pdf.cursor -= 15;
  }
  pdf.line(MARGIN, pdf.cursor - 2, PAGE_W - MARGIN, pdf.cursor - 2);
  pdf.cursor -= 24;
}

const milestoneColumns: [string, number, number][] = [
  ['Milestone', 48, 170],
  ['Seq', 218, 28],
  ['Allocated', 246, 84],
  ['Verified', 330, 84],
  ['Pending', 414, 70],
  ['Remaining', 484, 80],
];

function drawMilestoneHeader(pdf: Pdf): void {
  for (const [label, x, width] of milestoneColumns) pdf.text(x, pdf.cursor, 8, true, fit(label, width - 4, 8));
  pdf.cursor -= 5;
  pdf.line(MARGIN, pdf.cursor, PAGE_W - MARGIN, pdf.cursor);
  pdf.cursor -= 12;
}

function drawMilestones(pdf: Pdf, milestones: MilestoneBudgetBreakdown[]): void {
  pdf.ensure(80);
  pdf.text(MARGIN, pdf.cursor, 12, true, 'Milestone Breakdown');
  pdf.cursor -= 16;
  drawMilestoneHeader(pdf);
  for (const milestone of milestones) {
    pdf.ensure(20);
    const values: [number, number, string][] = [
      [48, 170, milestone.title],
      [218, 28, String(milestone.sequenceOrder)],
      [246, 84, milestone.allocatedBudget ?? '-'],
      [330, 84, milestone.verifiedPaid],
      [414, 70, milestone.pendingAmount],
      [484, 80, milestone.remainingBudget ?? '-'],
    ];
    for (const [x, width, value] of values) pdf.text(x, pdf.cursor, 8, false, fit(value, width - 4, 8));
    pdf.cursor -= 5;
    pdf.line(MARGIN, pdf.cursor, PAGE_W - MARGIN, pdf.cursor);
    pdf.cursor -= 12;
  }
  if (milestones.length === 0) {
    pdf.text(MARGIN, pdf.cursor, 8, false, 'No milestones.');
    pdf.cursor -= 14;
  }
  pdf.cursor -= 12;
}

const transactionColumns: [string, number, number][] = [
  ['Date', 48, 46],
  ['Reference', 94, 78],
  ['Direction', 172, 50],
  ['Milestone', 222, 62],
  ['Amount', 284, 64],
  ['Status', 348, 48],
  ['Created By', 396, 84],
  ['Verified By', 480, 84],
];

function drawTransactionHeader(pdf: Pdf): void {
  for (const [label, x, width] of transactionColumns) pdf.text(x, pdf.cursor, 8, true, fit(label, width - 4, 8));
  pdf.cursor -= 5;
  pdf.line(MARGIN, pdf.cursor, PAGE_W - MARGIN, pdf.cursor);
  pdf.cursor -= 12;
}

function drawTransactions(pdf: Pdf, pack: AuditPack, theme: ReportTheme): void {
  pdf.ensure(80);
  pdf.text(MARGIN, pdf.cursor, 12, true, 'Transaction Ledger');
  pdf.cursor -= 16;
  drawTransactionHeader(pdf);
  if (pack.transactions.length === 0) {
    pdf.text(MARGIN, pdf.cursor, 8, false, 'No transactions.');
    pdf.cursor -= 14;
    return;
  }
  for (const item of pack.transactions) {
    if (pdf.cursor - 20 < CONTENT_BOTTOM) {
      pdf.pageBreak();
      drawTransactionHeader(pdf);
    }
    const transaction = item.transaction;
    const row: [number, number, string][] = [
      [48, 46, transaction.paidAt],
      [94, 78, transaction.paymentReference],
      [172, 50, transaction.direction],
      [222, 62, milestoneTitle(pack, transaction) || '-'],
      [284, 64, transaction.amount],
      [396, 84, item.createdByName],
      [480, 84, item.acknowledgedByName ?? '-'],
    ];
    for (const [x, width, value] of row) pdf.text(x, pdf.cursor, 7, false, fit(value, width - 4, 7));
    const badgeText = transaction.status.toUpperCase();
    pdf.rect(348, pdf.cursor - 2.5, 44, 11, statusColor(transaction.status, theme));
    pdf.text(350, pdf.cursor, 7, true, fit(badgeText, 40, 7));
    pdf.cursor -= 5;
    pdf.line(MARGIN, pdf.cursor, PAGE_W - MARGIN, pdf.cursor);
    pdf.cursor -= 12;
  }
}

export function buildAuditPdf(pack: AuditPack, theme: ReportTheme): string {
  const pdf = new Pdf(theme);
  drawHeader(pdf, pack);
  drawSummary(pdf, pack.summary);
  drawMilestones(pdf, pack.summary.milestones);
  drawTransactions(pdf, pack, theme);
  return pdf.finish();
}
