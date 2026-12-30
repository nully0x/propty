import { ApiError, api, type Membership, type Session, type UserProfile } from './api';
import type { Role } from './invite';

export const session = $state<{
  user: UserProfile | null;
  memberships: Membership[];
  loaded: boolean;
}>({ user: null, memberships: [], loaded: false });

export async function loadSession(): Promise<void> {
  try {
    const context = await api.me();
    session.user = context.user;
    session.memberships = context.memberships;
  } catch (error) {
    if (!(error instanceof ApiError) || error.status !== 401) {
      throw error;
    }
    session.user = null;
    session.memberships = [];
  } finally {
    session.loaded = true;
  }
}

export function signedIn(signed: Session): void {
  session.user = signed.user;
  session.memberships = signed.memberships;
}

export async function signOut(): Promise<void> {
  await api.logout();
  session.user = null;
  session.memberships = [];
}

export function rolesIn(workspaceId: string): Role[] {
  return session.memberships.filter((m) => m.workspaceId === workspaceId).map((m) => m.role);
}

/** The role the user holds in a workspace, or null outside it. */
export function roleIn(workspaceId: string): Role | null {
  const roles = rolesIn(workspaceId);
  if (roles.includes('developer')) return 'developer';
  return roles[0] ?? null;
}

export function workspaceName(workspaceId: string): string | null {
  return session.memberships.find((m) => m.workspaceId === workspaceId)?.workspaceName ?? null;
}
