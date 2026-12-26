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

async function request<T>(path: string, init: RequestInit, parse: (body: unknown) => T): Promise<T> {
  let response: Response;
  try {
    response = await transport(`/api/v1/identity${path}`, {
      credentials: 'same-origin',
      headers: { 'content-type': 'application/json' },
      ...init,
    });
  } catch {
    throw new ApiError(0, 'network', 'The server did not answer.');
  }

  const body: unknown = response.status === 204 ? null : await response.json().catch(() => null);
  if (!response.ok) {
    const error = record(body).error;
    const detail = record(error);
    throw new ApiError(response.status, text(detail.code), text(detail.message));
  }
  return parse(body);
}

function send(method: string, payload?: unknown): RequestInit {
  return payload === undefined ? { method } : { method, body: JSON.stringify(payload) };
}

export const api = {
  register(input: { email: string; password: string; fullName: string; workspaceName: string; startingRole: Role }): Promise<Session> {
    return request(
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
    return request('/login', send('POST', { email: input.email, password: input.password }), parseSession);
  },

  async logout(): Promise<void> {
    await request('/logout', send('POST'), () => undefined);
  },

  me(): Promise<Context> {
    return request('/me', send('GET'), parseContext);
  },

  invite(
    workspaceId: string,
    input: { email: string; role: Role; scopeType: ScopeType; scopeId?: string },
  ): Promise<CreatedInvitation> {
    const payload: Record<string, unknown> = { email: input.email, role: input.role, scope_type: input.scopeType };
    if (input.scopeId !== undefined) {
      payload.scope_id = input.scopeId;
    }
    return request(`/workspaces/${workspaceId}/invitations`, send('POST', payload), (body) => {
      const invitation = record(body);
      return { ...parseInvitation(invitation), token: text(invitation.token) };
    });
  },

  invitations(workspaceId: string): Promise<Invitation[]> {
    return request(`/workspaces/${workspaceId}/invitations`, send('GET'), (body) => list(body).map(parseInvitation));
  },

  async revoke(workspaceId: string, invitationId: string): Promise<void> {
    await request(`/workspaces/${workspaceId}/invitations/${invitationId}/revoke`, send('POST'), () => undefined);
  },

  accept(input: { token: string; password?: string; fullName?: string }): Promise<Session> {
    const payload: Record<string, unknown> = { token: input.token };
    if (input.password !== undefined) {
      payload.password = input.password;
    }
    if (input.fullName !== undefined) {
      payload.full_name = input.fullName;
    }
    return request('/invitations/accept', send('POST', payload), parseSession);
  },
};
