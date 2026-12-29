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

const roles: readonly Role[] = ['developer', 'client', 'property_manager', 'tenant'];
const scopeTypes: readonly ScopeType[] = ['workspace', 'property'];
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

/** The fields that were set; `null` is a value and stays, `undefined` means absent. */
function present(payload: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(payload).filter(([, value]) => value !== undefined));
}


const IDENTITY = '/api/v1/identity';
const PROJECTS = '/api/v1/projects';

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
};
