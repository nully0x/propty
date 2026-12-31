import type { Role, ScopeType } from './invite';

export interface UserProfile {
  id: string;
  email: string;
  fullName: string;
  createdAt: string;
}

export interface Membership {
  id: string;
  workspaceId: string;
  workspaceName: string;
  workspaceSlug: string;
  workspaceOwnerRole: Role;
  role: Role;
  scopeType: ScopeType;
  scopeId: string | null;
}

export interface Session {
  token: string;
  expiresAt: string;
  user: UserProfile;
  memberships: Membership[];
}

export interface Context {
  user: UserProfile;
  memberships: Membership[];
}

export type InvitationStatus = 'pending' | 'accepted' | 'revoked';

export interface Invitation {
  id: string;
  workspaceId: string;
  email: string;
  role: Role;
  scopeType: ScopeType;
  scopeId: string | null;
  status: InvitationStatus;
  expiresAt: string;
  invitedBy: string;
  createdAt: string;
}

export interface CreatedInvitation extends Invitation {
  token: string;
}

/** A failure the server reported in the error contract, or a transport problem. */
export class ApiError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

/** The message the server sent, or `fallback` when the failure was not an answer. */
export function failure(caught: unknown, fallback: string): string {
  return caught instanceof ApiError ? caught.message : fallback;
}

let transport: typeof fetch = globalThis.fetch;

/** Tests inject a fake transport here. */
export function useTransport(next: typeof fetch): void {
  transport = next;
}

function badResponse(): ApiError {
  return new ApiError(200, 'bad_response', 'The server sent an unexpected response.');
}

function record(value: unknown): Record<string, unknown> {
  if (typeof value !== 'object' || value === null) {
    throw badResponse();
  }
  return value as Record<string, unknown>;
}

function text(value: unknown): string {
  if (typeof value !== 'string') {
    throw badResponse();
  }
  return value;
}

function nullableText(value: unknown): string | null {
  return value === null ? null : text(value);
}

function list(value: unknown): unknown[] {
  if (!Array.isArray(value)) {
    throw badResponse();
  }
  return value;
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T {
  const text = String(value);
  if (typeof value !== 'string' || !allowed.includes(text as T)) {
    throw badResponse();
  }
  return text as T;
}

function integer(value: unknown): number {
  if (typeof value !== 'number' || !Number.isInteger(value)) {
    throw badResponse();
  }
  return value;
}

const roles: readonly Role[] = ['workspace_admin', 'developer', 'client', 'property_manager', 'tenant'];
const scopeTypes: readonly ScopeType[] = ['workspace', 'project', 'asset'];
const statuses: readonly InvitationStatus[] = ['pending', 'accepted', 'revoked'];

function parseUser(value: unknown): UserProfile {
  const user = record(value);
  return {
    id: text(user.id),
    email: text(user.email),
    fullName: text(user.full_name),
    createdAt: text(user.created_at),
  };
}

function parseMembership(value: unknown): Membership {
  const m = record(value);
  return {
    id: text(m.id),
    workspaceId: text(m.workspace_id),
    workspaceName: text(m.workspace_name),
    workspaceSlug: text(m.workspace_slug),
    workspaceOwnerRole: oneOf(m.workspace_owner_role, roles),
    role: oneOf(m.role, roles),
    scopeType: oneOf(m.scope_type, scopeTypes),
    scopeId: nullableText(m.scope_id),
  };
}

function parseSession(value: unknown): Session {
  const session = record(value);
  return {
    token: text(session.token),
    expiresAt: text(session.expires_at),
    user: parseUser(session.user),
    memberships: list(session.memberships).map(parseMembership),
  };
}

function parseContext(value: unknown): Context {
  const context = record(value);
  return { user: parseUser(context.user), memberships: list(context.memberships).map(parseMembership) };
}

function parseInvitation(value: unknown): Invitation {
  const invitation = record(value);
  return {
    id: text(invitation.id),
    workspaceId: text(invitation.workspace_id),
    email: text(invitation.email),
    role: oneOf(invitation.role, roles),
    scopeType: oneOf(invitation.scope_type, scopeTypes),
    scopeId: nullableText(invitation.scope_id),
    status: oneOf(invitation.status, statuses),
    expiresAt: text(invitation.expires_at),
    invitedBy: text(invitation.invited_by),
    createdAt: text(invitation.created_at),
  };
}


export type ProjectStatus = 'planning' | 'in_progress' | 'on_hold' | 'completed' | 'archived';
export type MilestoneStatus = 'not_started' | 'in_progress' | 'completed';

/** Money comes as a decimal string; the server never sends a float. */
export interface Project {
  id: string;
  workspaceId: string;
  name: string;
  description: string;
  location: string | null;
  plannedBudget: string;
  currency: string;
  status: ProjectStatus;
  startDate: string;
  targetCompletionDate: string;
  createdBy: string;
  createdAt: string;
  updatedAt: string;
  milestonesTotal: number;
  milestonesCompleted: number;
}

export type AssetType = 'residential' | 'commercial' | 'mixed_use' | 'land' | 'unit';
export type AssetStatus = 'active' | 'vacant' | 'occupied' | 'maintenance' | 'archived';
export type AssetSourceType = 'project_handover' | 'external_direct';
export type DocumentCategory = 'blueprint' | 'warranty' | 'manual' | 'title_deed' | 'compliance_cert' | 'handover_report' | 'other';

export interface Asset {
  id: string;
  workspaceId: string;
  sourceType: AssetSourceType;
  sourceProjectId: string | null;
  name: string;
  assetType: AssetType;
  location: string | null;
  size: number | null;
  bedrooms: number | null;
  bathrooms: number | null;
  status: AssetStatus;
  importBatchId: string | null;
  createdByUserId: string;
  handedOverAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface NewExternalAsset {
  name: string;
  assetType: AssetType;
  location?: string;
  size?: number;
  bedrooms?: number;
  bathrooms?: number;
}

export interface AssetPatch {
  name?: string;
  assetType?: AssetType;
  location?: string | null;
  size?: number | null;
  bedrooms?: number | null;
  bathrooms?: number | null;
  status?: AssetStatus;
}

export interface AssetDocument {
  id: string;
  assetId: string;
  title: string;
  category: DocumentCategory;
  expiresAt: string | null;
  expiryWarning: boolean;
  visibleToTenant: boolean;
  fileName: string;
  contentType: string;
  fileSizeBytes: number;
  downloadUrl: string;
  uploadedByUserId: string;
  createdAt: string;
  updatedAt: string;
}

export type ImportFormat = 'csv' | 'json';
export type ImportBatchStatus = 'previewed' | 'committed' | 'failed';

export interface ImportRowError {
  row: number;
  message: string;
}

export interface ImportBatch {
  id: string;
  batchId: string;
  workspaceId: string;
  uploadedByUserId: string;
  format: ImportFormat;
  originalFileName: string;
  fileSizeBytes: number;
  totalRows: number;
  validCount: number;
  failedCount: number;
  status: ImportBatchStatus;
  createdAt: string;
  committedAt: string | null;
  downloadUrl: string;
}

export interface ImportReport extends ImportBatch {
  errors: ImportRowError[];
}

export interface NewVaultDocument {
  title: string;
  category: DocumentCategory;
  expiresAt?: string;
  visibleToTenant?: boolean;
}

export interface Milestone {
  id: string;
  projectId: string;
  title: string;
  description: string;
  sequenceOrder: number;
  allocatedBudget: string | null;
  targetDate: string | null;
  status: MilestoneStatus;
  completedAt: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface MediaAttachment {
  id: string;
  progressUpdateId: string;
  fileName: string;
  contentType: string;
  fileSizeBytes: number;
  createdAt: string;
  downloadUrl: string;
}

export interface ProgressUpdate {
  id: string;
  projectId: string;
  milestoneId: string | null;
  authorUserId: string;
  title: string;
  body: string;
  recordedAt: string;
  createdAt: string;
  media: MediaAttachment[];
}

export interface UpdatePage {
  items: ProgressUpdate[];
  nextCursor: string | null;
}

export interface NewProject {
  name: string;
  description?: string;
  location?: string;
  plannedBudget: string;
  currency: string;
  startDate: string;
  targetCompletionDate: string;
}

export interface ProjectPatch {
  name?: string;
  description?: string;
  location?: string | null;
  plannedBudget?: string;
  currency?: string;
  startDate?: string;
  targetCompletionDate?: string;
  status?: ProjectStatus;
}

export interface NewMilestone {
  title: string;
  description?: string;
  sequenceOrder?: number;
  allocatedBudget?: string;
  targetDate?: string;
}

export interface MilestonePatch {
  title?: string;
  description?: string;
  sequenceOrder?: number;
  allocatedBudget?: string | null;
  targetDate?: string | null;
  status?: MilestoneStatus;
}

export interface NewUpdate {
  title: string;
  body: string;
  milestoneId?: string;
  recordedAt?: string;
}

export interface UpdateQuery {
  milestoneId?: string;
  limit?: number;
  cursor?: string;
}

/** What the server stores with one new update; more files go up one by one. */
export const maxFilesPerUpdate = 5;

export type TransactionStatus = 'pending' | 'verified' | 'disputed' | 'voided';
export type TransactionDirection = 'payment_in' | 'expense_out' | 'rent_payment';
export type TransactionEventType = 'created' | 'verified' | 'disputed' | 'resubmitted' | 'voided';

export interface ProofAttachment {
  fileName: string;
  contentType: string;
  fileSizeBytes: number;
  downloadUrl: string;
}

export interface Transaction {
  id: string;
  workspaceId: string;
  scopeType: 'project' | 'asset';
  scopeId: string;
  milestoneId: string | null;
  amount: string;
  currency: string;
  direction: TransactionDirection;
  paymentReference: string;
  description: string;
  paidAt: string;
  proof: ProofAttachment | null;
  status: TransactionStatus;
  createdByUserId: string;
  createdByRole: Role;
  acknowledgedByUserId: string | null;
  acknowledgedByRole: Role | null;
  acknowledgedAt: string | null;
  disputeReason: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface TransactionEvent {
  id: string;
  transactionId: string;
  eventType: TransactionEventType;
  actorUserId: string;
  actorRole: Role;
  note: string | null;
  createdAt: string;
}

export interface TransactionDetail extends Transaction {
  events: TransactionEvent[];
}

export interface TransactionPage {
  items: Transaction[];
  nextCursor: string | null;
}

export interface LogTransactionInput {
  amount: string;
  currency: string;
  direction: TransactionDirection;
  paymentReference: string;
  description?: string;
  paidAt: string;
  milestoneId?: string;
}

export interface ResubmitInput {
  amount?: string;
  paymentReference?: string;
  description?: string;
  paidAt?: string;
}

export interface TransactionQuery {
  status?: TransactionStatus;
  milestoneId?: string;
  direction?: TransactionDirection;
  limit?: number;
  cursor?: string;
}

export interface MilestoneBudgetBreakdown {
  milestoneId: string;
  title: string;
  sequenceOrder: number;
  allocatedBudget: string | null;
  verifiedPaid: string;
  pendingAmount: string;
  disputedAmount: string;
  remainingBudget: string | null;
}

export interface BudgetSummary {
  currency: string;
  plannedBudget: string;
  verifiedPaid: string;
  pendingAmount: string;
  disputedAmount: string;
  remainingBudget: string;
  percentFunded: number;
  verifiedCount: number;
  pendingCount: number;
  disputedCount: number;
  voidedCount: number;
  milestones: MilestoneBudgetBreakdown[];
}

export interface AuditPackQuery {
  includeVoided?: boolean;
  status?: TransactionStatus;
}

export interface AuditTransaction {
  transaction: Transaction;
  events: TransactionEvent[];
  createdByName: string;
  acknowledgedByName: string | null;
}

export interface AuditPack {
  projectName: string;
  projectLocation: string | null;
  projectStatus: ProjectStatus;
  generatedAt: string;
  requestedBy: string;
  summary: BudgetSummary;
  transactions: AuditTransaction[];
}

const projectStatuses: readonly ProjectStatus[] = ['planning', 'in_progress', 'on_hold', 'completed', 'archived'];
const milestoneStatuses: readonly MilestoneStatus[] = ['not_started', 'in_progress', 'completed'];

function parseProject(value: unknown): Project {
  const p = record(value);
  return {
    id: text(p.id),
    workspaceId: text(p.workspace_id),
    name: text(p.name),
    description: text(p.description),
    location: nullableText(p.location),
    plannedBudget: text(p.planned_budget),
    currency: text(p.currency),
    status: oneOf(p.status, projectStatuses),
    startDate: text(p.start_date),
    targetCompletionDate: text(p.target_completion_date),
    createdBy: text(p.created_by),
    createdAt: text(p.created_at),
    updatedAt: text(p.updated_at),
    milestonesTotal: integer(p.milestones_total),
    milestonesCompleted: integer(p.milestones_completed),
  };
}

const assetTypes: readonly AssetType[] = ['residential', 'commercial', 'mixed_use', 'land', 'unit'];
const assetStatuses: readonly AssetStatus[] = ['active', 'vacant', 'occupied', 'maintenance', 'archived'];
const assetSourceTypes: readonly AssetSourceType[] = ['project_handover', 'external_direct'];
const documentCategories: readonly DocumentCategory[] = ['blueprint', 'warranty', 'manual', 'title_deed', 'compliance_cert', 'handover_report', 'other'];

function nullableNumber(value: unknown): number | null {
  if (value === null || value === undefined) return null;
  if (typeof value !== 'number' || !Number.isFinite(value)) throw badResponse();
  return value;
}

function nullableInteger(value: unknown): number | null {
  if (value === null || value === undefined) return null;
  return integer(value);
}

function boolean(value: unknown): boolean {
  if (typeof value !== 'boolean') throw badResponse();
  return value;
}

function parseAsset(value: unknown): Asset {
  const a = record(value);
  return {
    id: text(a.id),
    workspaceId: text(a.workspace_id),
    sourceType: oneOf(a.source_type, assetSourceTypes),
    sourceProjectId: nullableText(a.source_project_id),
    name: text(a.name),
    assetType: oneOf(a.asset_type, assetTypes),
    location: nullableText(a.location),
    size: nullableNumber(a.size),
    bedrooms: nullableInteger(a.bedrooms),
    bathrooms: nullableInteger(a.bathrooms),
    status: oneOf(a.status, assetStatuses),
    importBatchId: nullableText(a.import_batch_id),
    createdByUserId: text(a.created_by_user_id),
    handedOverAt: nullableText(a.handed_over_at),
    createdAt: text(a.created_at),
    updatedAt: text(a.updated_at),
  };
}

function parseAssetDocument(value: unknown): AssetDocument {
  const d = record(value);
  return {
    id: text(d.id),
    assetId: text(d.asset_id),
    title: text(d.title),
    category: oneOf(d.category, documentCategories),
    expiresAt: nullableText(d.expires_at),
    expiryWarning: boolean(d.expiry_warning),
    visibleToTenant: boolean(d.visible_to_tenant),
    fileName: text(d.file_name),
    contentType: text(d.content_type),
    fileSizeBytes: integer(d.file_size_bytes),
    downloadUrl: text(d.download_url),
    uploadedByUserId: text(d.uploaded_by_user_id),
    createdAt: text(d.created_at),
    updatedAt: text(d.updated_at),
  };
}

function parseMilestone(value: unknown): Milestone {
  const m = record(value);
  return {
    id: text(m.id),
    projectId: text(m.project_id),
    title: text(m.title),
    description: text(m.description),
    sequenceOrder: integer(m.sequence_order),
    allocatedBudget: nullableText(m.allocated_budget),
    targetDate: nullableText(m.target_date),
    status: oneOf(m.status, milestoneStatuses),
    completedAt: nullableText(m.completed_at),
    createdAt: text(m.created_at),
    updatedAt: text(m.updated_at),
  };
}

function parseMedia(value: unknown): MediaAttachment {
  const a = record(value);
  return {
    id: text(a.id),
    progressUpdateId: text(a.progress_update_id),
    fileName: text(a.file_name),
    contentType: text(a.content_type),
    fileSizeBytes: integer(a.file_size_bytes),
    createdAt: text(a.created_at),
    downloadUrl: text(a.download_url),
  };
}

function parseUpdate(value: unknown): ProgressUpdate {
  const u = record(value);
  return {
    id: text(u.id),
    projectId: text(u.project_id),
    milestoneId: nullableText(u.milestone_id),
    authorUserId: text(u.author_user_id),
    title: text(u.title),
    body: text(u.body),
    recordedAt: text(u.recorded_at),
    createdAt: text(u.created_at),
    media: list(u.media).map(parseMedia),
  };
}

function parsePage(value: unknown): UpdatePage {
  const page = record(value);
  return { items: list(page.items).map(parseUpdate), nextCursor: nullableText(page.next_cursor) };
}

const importFormats: readonly ImportFormat[] = ['csv', 'json'];
const importStatuses: readonly ImportBatchStatus[] = ['previewed', 'committed', 'failed'];

function parseImportBatch(value: unknown): ImportBatch {
  const b = record(value);
  return {
    id: text(b.id),
    batchId: text(b.batch_id),
    workspaceId: text(b.workspace_id),
    uploadedByUserId: text(b.uploaded_by_user_id),
    format: oneOf(b.format, importFormats),
    originalFileName: text(b.original_file_name),
    fileSizeBytes: integer(b.file_size_bytes),
    totalRows: integer(b.total_rows),
    validCount: integer(b.valid_count),
    failedCount: integer(b.failed_count),
    status: oneOf(b.status, importStatuses),
    createdAt: text(b.created_at),
    committedAt: nullableText(b.committed_at),
    downloadUrl: text(b.download_url),
  };
}

function parseImportReport(value: unknown): ImportReport {
  const report = record(value);
  return {
    ...parseImportBatch(report),
    errors: list(report.errors).map((item) => {
      const error = record(item);
      return { row: integer(error.row), message: text(error.message) };
    }),
  };
}

const transactionStatuses: readonly TransactionStatus[] = ['pending', 'verified', 'disputed', 'voided'];
const transactionDirections: readonly TransactionDirection[] = ['payment_in', 'expense_out', 'rent_payment'];
const transactionEventTypes: readonly TransactionEventType[] = ['created', 'verified', 'disputed', 'resubmitted', 'voided'];

function parseProof(value: unknown): ProofAttachment | null {
  if (value === null) return null;
  const p = record(value);
  return {
    fileName: text(p.file_name),
    contentType: text(p.content_type),
    fileSizeBytes: integer(p.file_size_bytes),
    downloadUrl: text(p.download_url),
  };
}

function parseTransaction(value: unknown): Transaction {
  const t = record(value);
  return {
    id: text(t.id),
    workspaceId: text(t.workspace_id),
    scopeType: oneOf(t.scope_type, ['project', 'asset'] as const),
    scopeId: text(t.scope_id),
    milestoneId: nullableText(t.milestone_id),
    amount: text(t.amount),
    currency: text(t.currency),
    direction: oneOf(t.direction, transactionDirections),
    paymentReference: text(t.payment_reference),
    description: text(t.description),
    paidAt: text(t.paid_at),
    proof: parseProof(t.proof),
    status: oneOf(t.status, transactionStatuses),
    createdByUserId: text(t.created_by_user_id),
    createdByRole: oneOf(t.created_by_role, roles),
    acknowledgedByUserId: nullableText(t.acknowledged_by_user_id),
    acknowledgedByRole: t.acknowledged_by_role === null ? null : oneOf(t.acknowledged_by_role, roles),
    acknowledgedAt: nullableText(t.acknowledged_at),
    disputeReason: nullableText(t.dispute_reason),
    createdAt: text(t.created_at),
    updatedAt: text(t.updated_at),
  };
}

function parseTransactionEvent(value: unknown): TransactionEvent {
  const e = record(value);
  return {
    id: text(e.id),
    transactionId: text(e.transaction_id),
    eventType: oneOf(e.event_type, transactionEventTypes),
    actorUserId: text(e.actor_user_id),
    actorRole: oneOf(e.actor_role, roles),
    note: nullableText(e.note),
    createdAt: text(e.created_at),
  };
}

function parseTransactionDetail(value: unknown): TransactionDetail {
  return { ...parseTransaction(value), events: list(record(value).events).map(parseTransactionEvent) };
}

function parseTransactionPage(value: unknown): TransactionPage {
  const page = record(value);
  return { items: list(page.items).map(parseTransaction), nextCursor: nullableText(page.next_cursor) };
}

function parseMilestoneBudget(value: unknown): MilestoneBudgetBreakdown {
  const m = record(value);
  return {
    milestoneId: text(m.milestone_id),
    title: text(m.title),
    sequenceOrder: integer(m.sequence_order),
    allocatedBudget: nullableText(m.allocated_budget),
    verifiedPaid: text(m.verified_paid),
    pendingAmount: text(m.pending_amount),
    disputedAmount: text(m.disputed_amount),
    remainingBudget: nullableText(m.remaining_budget),
  };
}

function parseBudgetSummary(value: unknown): BudgetSummary {
  const b = record(value);
  return {
    currency: text(b.currency),
    plannedBudget: text(b.planned_budget),
    verifiedPaid: text(b.verified_paid),
    pendingAmount: text(b.pending_amount),
    disputedAmount: text(b.disputed_amount),
    remainingBudget: text(b.remaining_budget),
    percentFunded: Number(b.percent_funded),
    verifiedCount: integer(b.verified_count),
    pendingCount: integer(b.pending_count),
    disputedCount: integer(b.disputed_count),
    voidedCount: integer(b.voided_count),
    milestones: list(b.milestones).map(parseMilestoneBudget),
  };
}

/** The fields that were set; `null` is a value and stays, `undefined` means absent. */
function present(payload: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(payload).filter(([, value]) => value !== undefined));
}


const IDENTITY = '/api/v1/identity';
const PROJECTS = '/api/v1/projects';
const LEDGER = '/api/v1/ledger';
const ASSETS = '/api/v1/assets';

/// One request in the error contract; the body comes back unparsed.
async function call(url: string, init: RequestInit): Promise<unknown> {
  let response: Response;
  try {
    response = await transport(url, { credentials: 'same-origin', ...init });
  } catch {
    throw new ApiError(0, 'network', 'The server did not answer.');
  }

  const body: unknown = response.status === 204 ? null : await response.json().catch(() => null);
  if (!response.ok) {
    const error = record(body).error;
    const detail = record(error);
    throw new ApiError(response.status, text(detail.code), text(detail.message));
  }
  return body;
}

function request<T>(base: string, path: string, init: RequestInit, parse: (body: unknown) => T): Promise<T> {
  return call(`${base}${path}`, init).then(parse);
}


function parseAuditPack(value: unknown): AuditPack {
  const pack = record(value);
  return {
    projectName: text(pack.project_name),
    projectLocation: nullableText(pack.project_location),
    projectStatus: oneOf(pack.project_status, projectStatuses),
    generatedAt: text(pack.generated_at),
    requestedBy: text(pack.requested_by),
    summary: parseBudgetSummary(pack.summary),
    transactions: list(pack.transactions).map((item) => {
      const entry = record(item);
      return {
        transaction: parseTransaction(entry.transaction),
        events: list(entry.events).map(parseTransactionEvent),
        createdByName: text(entry.created_by_name),
        acknowledgedByName: nullableText(entry.acknowledged_by_name),
      };
    }),
  };
}
function send(method: string, payload?: unknown): RequestInit {
  const headers = { 'content-type': 'application/json' };
  return payload === undefined
    ? { method, headers }
    : { method, headers, body: JSON.stringify(payload) };
}


export const api = {
  register(input: { email: string; password: string; fullName: string; workspaceName: string; startingRole: Role }): Promise<Session> {
    return request(
      IDENTITY,
      '/register',
      send('POST', {
        email: input.email,
        password: input.password,
        full_name: input.fullName,
        workspace_name: input.workspaceName,
        starting_role: input.startingRole,
      }),
      parseSession,
    );
  },

  login(input: { email: string; password: string }): Promise<Session> {
    return request(IDENTITY, '/login', send('POST', { email: input.email, password: input.password }), parseSession);
  },

  async logout(): Promise<void> {
    await request(IDENTITY, '/logout', send('POST'), () => undefined);
  },

  me(): Promise<Context> {
    return request(IDENTITY, '/me', send('GET'), parseContext);
  },

  invite(
    workspaceId: string,
    input: { email: string; role: Role; scopeType: ScopeType; scopeId?: string },
  ): Promise<CreatedInvitation> {
    const payload: Record<string, unknown> = { email: input.email, role: input.role, scope_type: input.scopeType };
    if (input.scopeId !== undefined) {
      payload.scope_id = input.scopeId;
    }
    return request(IDENTITY, `/workspaces/${workspaceId}/invitations`, send('POST', payload), (body) => {
      const invitation = record(body);
      return { ...parseInvitation(invitation), token: text(invitation.token) };
    });
  },

  invitations(workspaceId: string): Promise<Invitation[]> {
    return request(IDENTITY, `/workspaces/${workspaceId}/invitations`, send('GET'), (body) => list(body).map(parseInvitation));
  },

  async revoke(workspaceId: string, invitationId: string): Promise<void> {
    await request(IDENTITY, `/workspaces/${workspaceId}/invitations/${invitationId}/revoke`, send('POST'), () => undefined);
  },

  accept(input: { token: string; password?: string; fullName?: string }): Promise<Session> {
    const payload: Record<string, unknown> = { token: input.token };
    if (input.password !== undefined) {
      payload.password = input.password;
    }
    if (input.fullName !== undefined) {
      payload.full_name = input.fullName;
    }
    return request(IDENTITY, '/invitations/accept', send('POST', payload), parseSession);
  },
  projects: {
    createProject(workspaceId: string, input: NewProject): Promise<Project> {
      return request(
        PROJECTS,
        `/workspaces/${workspaceId}`,
        send('POST', present({
          name: input.name,
          description: input.description,
          location: input.location,
          planned_budget: input.plannedBudget,
          currency: input.currency,
          start_date: input.startDate,
          target_completion_date: input.targetCompletionDate,
        })),
        parseProject,
      );
    },

    listProjects(workspaceId: string): Promise<Project[]> {
      return request(PROJECTS, `/workspaces/${workspaceId}`, send('GET'), (body) => list(body).map(parseProject));
    },

    getProject(projectId: string): Promise<Project> {
      return request(PROJECTS, `/${projectId}`, send('GET'), parseProject);
    },

    updateProject(projectId: string, patch: ProjectPatch): Promise<Project> {
      return request(
        PROJECTS,
        `/${projectId}`,
        send('PATCH', present({
          name: patch.name,
          description: patch.description,
          location: patch.location,
          planned_budget: patch.plannedBudget,
          currency: patch.currency,
          start_date: patch.startDate,
          target_completion_date: patch.targetCompletionDate,
          status: patch.status,
        })),
        parseProject,
      );
    },

    createMilestone(projectId: string, input: NewMilestone): Promise<Milestone> {
      return request(
        PROJECTS,
        `/${projectId}/milestones`,
        send('POST', present({
          title: input.title,
          description: input.description,
          sequence_order: input.sequenceOrder,
          allocated_budget: input.allocatedBudget,
          target_date: input.targetDate,
        })),
        parseMilestone,
      );
    },

    listMilestones(projectId: string): Promise<Milestone[]> {
      return request(PROJECTS, `/${projectId}/milestones`, send('GET'), (body) => list(body).map(parseMilestone));
    },

    updateMilestone(projectId: string, milestoneId: string, patch: MilestonePatch): Promise<Milestone> {
      return request(
        PROJECTS,
        `/${projectId}/milestones/${milestoneId}`,
        send('PATCH', present({
          title: patch.title,
          description: patch.description,
          sequence_order: patch.sequenceOrder,
          allocated_budget: patch.allocatedBudget,
          target_date: patch.targetDate,
          status: patch.status,
        })),
        parseMilestone,
      );
    },

    /** With files, the update and the files go in one request. */
    async postUpdate(projectId: string, input: NewUpdate, files: File[] = []): Promise<ProgressUpdate> {
      const payload = present({
        title: input.title,
        body: input.body,
        milestone_id: input.milestoneId,
        recorded_at: input.recordedAt,
      });
      const url = `${PROJECTS}/${projectId}/updates`;
      if (files.length === 0) {
        return request(PROJECTS, `/${projectId}/updates`, send('POST', payload), parseUpdate);
      }
      const form = new FormData();
      form.append('update', new Blob([JSON.stringify(payload)], { type: 'application/json' }));
      for (const file of files) {
        form.append('file', file);
      }
      // The browser sets the multipart content type with its boundary.
      return call(url, { method: 'POST', body: form }).then(parseUpdate);
    },

    listUpdates(projectId: string, query: UpdateQuery): Promise<UpdatePage> {
      const params = new URLSearchParams();
      if (query.limit !== undefined) params.set('limit', String(query.limit));
      if (query.cursor !== undefined) params.set('cursor', query.cursor);
      if (query.milestoneId !== undefined) params.set('milestone_id', query.milestoneId);
      const suffix = params.size === 0 ? '' : `?${params}`;
      return request(PROJECTS, `/${projectId}/updates${suffix}`, send('GET'), parsePage);
    },

    uploadMedia(projectId: string, updateId: string, file: File): Promise<MediaAttachment> {
      const form = new FormData();
      form.append('file', file);
      // The browser sets the multipart content type with its boundary.
      return call(`${PROJECTS}/${projectId}/updates/${updateId}/media`, { method: 'POST', body: form }).then(parseMedia);
    },

    /** The order is every milestone of the project, once. */
    reorderMilestones(projectId: string, milestoneIds: string[]): Promise<Milestone[]> {
      return request(
        PROJECTS,
        `/${projectId}/milestones/order`,
        send('PUT', { milestone_ids: milestoneIds }),
        (body) => list(body).map(parseMilestone),
      );
    },

    async deleteMedia(mediaId: string): Promise<void> {
      await request(PROJECTS, `/media/${mediaId}`, send('DELETE'), () => undefined);
    },
  },

  ledger: {
    logTransaction(projectId: string, input: LogTransactionInput, proof?: File): Promise<Transaction> {
      const payload = present({
        amount: input.amount,
        currency: input.currency,
        direction: input.direction,
        payment_reference: input.paymentReference,
        description: input.description,
        paid_at: input.paidAt,
        milestone_id: input.milestoneId,
      });
      if (proof) {
        const form = new FormData();
        form.append('transaction', new Blob([JSON.stringify(payload)], { type: 'application/json' }));
        form.append('proof', proof);
        return call(`${LEDGER}/projects/${projectId}/transactions`, { method: 'POST', body: form }).then(parseTransaction);
      }
      return request(LEDGER, `/projects/${projectId}/transactions`, send('POST', payload), parseTransaction);
    },

    listTransactions(projectId: string, query: TransactionQuery): Promise<TransactionPage> {
      const params = new URLSearchParams();
      if (query.status !== undefined) params.set('status', query.status);
      if (query.milestoneId !== undefined) params.set('milestone_id', query.milestoneId);
      if (query.direction !== undefined) params.set('direction', query.direction);
      if (query.limit !== undefined) params.set('limit', String(query.limit));
      if (query.cursor !== undefined) params.set('cursor', query.cursor);
      const suffix = params.size === 0 ? '' : `?${params}`;
      return request(LEDGER, `/projects/${projectId}/transactions${suffix}`, send('GET'), parseTransactionPage);
    },

    getTransaction(id: string): Promise<TransactionDetail> {
      return request(LEDGER, `/transactions/${id}`, send('GET'), parseTransactionDetail);
    },

    verifyTransaction(id: string): Promise<Transaction> {
      return request(LEDGER, `/transactions/${id}/verify`, send('POST'), parseTransaction);
    },

    disputeTransaction(id: string, reason: string): Promise<Transaction> {
      return request(LEDGER, `/transactions/${id}/dispute`, send('POST', { reason }), parseTransaction);
    },

    resubmitTransaction(id: string, input: ResubmitInput, proof?: File): Promise<Transaction> {
      const payload = present({
        amount: input.amount,
        payment_reference: input.paymentReference,
        description: input.description,
        paid_at: input.paidAt,
      });
      if (proof) {
        const form = new FormData();
        form.append('resubmit', new Blob([JSON.stringify(payload)], { type: 'application/json' }));
        form.append('proof', proof);
        return call(`${LEDGER}/transactions/${id}/resubmit`, { method: 'PATCH', body: form }).then(parseTransaction);
      }
      return request(LEDGER, `/transactions/${id}/resubmit`, send('PATCH', payload), parseTransaction);
    },

    voidTransaction(id: string): Promise<Transaction> {
      return request(LEDGER, `/transactions/${id}/void`, send('POST'), parseTransaction);
    },

    budgetSummary(projectId: string): Promise<BudgetSummary> {
      return request(LEDGER, `/projects/${projectId}/summary`, send('GET'), parseBudgetSummary);
    },

    auditPack(projectId: string, query: AuditPackQuery = {}): Promise<AuditPack> {
      const params = new URLSearchParams();
      params.set('include_voided', String(query.includeVoided ?? false));
      if (query.status !== undefined) params.set('status', query.status);
      return request(LEDGER, `/projects/${projectId}/audit-pack?${params}`, send('GET'), parseAuditPack);
    },
  },

  assets: {
    listAssets(workspaceId: string): Promise<Asset[]> {
      return request(ASSETS, `/workspaces/${workspaceId}`, send('GET'), (body) => list(body).map(parseAsset));
    },

    getAsset(assetId: string): Promise<Asset> {
      return request(ASSETS, `/${assetId}`, send('GET'), parseAsset);
    },

    createExternalAsset(workspaceId: string, input: NewExternalAsset): Promise<Asset> {
      return request(
        ASSETS,
        `/workspaces/${workspaceId}/external`,
        send('POST', present({
          name: input.name,
          asset_type: input.assetType,
          location: input.location,
          size: input.size,
          bedrooms: input.bedrooms,
          bathrooms: input.bathrooms,
        })),
        parseAsset,
      );
    },

    handoverProject(projectId: string): Promise<Asset> {
      return request(ASSETS, `/handover/${projectId}`, send('POST', {}), parseAsset);
    },

    projectAssetId(projectId: string): Promise<string | null> {
      return request(ASSETS, `/projects/${projectId}/asset`, send('GET'), (body) => nullableText(record(body).asset_id));
    },

    updateAsset(assetId: string, patch: AssetPatch): Promise<Asset> {
      return request(
        ASSETS,
        `/${assetId}`,
        send('PATCH', present({
          name: patch.name,
          asset_type: patch.assetType,
          location: patch.location,
          size: patch.size,
          bedrooms: patch.bedrooms,
          bathrooms: patch.bathrooms,
          status: patch.status,
        })),
        parseAsset,
      );
    },

    listDocuments(assetId: string, category?: DocumentCategory): Promise<AssetDocument[]> {
      const query = category ? `?category=${encodeURIComponent(category)}` : '';
      return request(ASSETS, `/${assetId}/documents${query}`, send('GET'), (body) =>
        list(body).map(parseAssetDocument),
      );
    },

    uploadDocument(assetId: string, input: NewVaultDocument, file: File): Promise<AssetDocument> {
      const payload = present({
        title: input.title,
        category: input.category,
        expires_at: input.expiresAt || undefined,
        visible_to_tenant: input.visibleToTenant ?? false,
      });
      const form = new FormData();
      form.append('document', new Blob([JSON.stringify(payload)], { type: 'application/json' }));
      form.append('file', file);
      return call(`${ASSETS}/${assetId}/documents`, { method: 'POST', body: form }).then(parseAssetDocument);
    },

    async deleteDocument(documentId: string): Promise<void> {
      await request(ASSETS, `/documents/${documentId}`, send('DELETE'), () => undefined);
    },

    importAssets(workspaceId: string, file: File): Promise<ImportReport> {
      const form = new FormData();
      form.append('file', file);
      return call(`${ASSETS}/workspaces/${workspaceId}/import`, { method: 'POST', body: form }).then(parseImportReport);
    },

    commitImport(workspaceId: string, batchId: string, skipInvalid = false): Promise<ImportReport> {
      const query = `?skip_invalid=${skipInvalid ? 'true' : 'false'}`;
      return request(
        ASSETS,
        `/workspaces/${workspaceId}/import/${batchId}/commit${query}`,
        send('POST'),
        parseImportReport,
      );
    },

    listImports(workspaceId: string): Promise<ImportBatch[]> {
      return request(
        ASSETS,
        `/workspaces/${workspaceId}/imports`,
        send('GET'),
        (body) => list(body).map(parseImportBatch),
      );
    },
  },
};
