import type { Membership } from './api';
import type { Role } from './invite';

export function canCreateProjects(memberships: readonly Membership[], workspaceId: string): boolean {
  return memberships.some(
    (m) => m.workspaceId === workspaceId && m.role === 'workspace_admin' && m.scopeType === 'workspace',
  );
}

export function canReadProjects(memberships: readonly Membership[], workspaceId: string): boolean {
  return memberships.some(
    (m) =>
      m.workspaceId === workspaceId &&
      ((m.role === 'workspace_admin' && m.scopeType === 'workspace') ||
        ((m.role === 'developer' || m.role === 'client') && m.scopeType === 'project')),
  );
}

export function projectRoles(
  memberships: readonly Membership[],
  workspaceId: string,
  projectId: string,
): Role[] {
  const roles: Role[] = [];
  const add = (role: Role) => {
    if (!roles.includes(role)) roles.push(role);
  };
  for (const m of memberships) {
    if (m.workspaceId !== workspaceId) continue;
    if (m.role === 'workspace_admin' && m.scopeType === 'workspace') {
      if (m.workspaceOwnerRole === 'developer' || m.workspaceOwnerRole === 'client') {
        add(m.workspaceOwnerRole);
      }
    } else if (m.scopeType === 'project' && m.scopeId === projectId) {
      if (m.role === 'developer' || m.role === 'client') add(m.role);
    }
  }
  return roles;
}

export type ProjectInviteRole = 'developer' | 'client';

export function projectInviteRoles(
  memberships: readonly Membership[],
  workspaceId: string,
  projectId: string,
): ProjectInviteRole[] {
  const targets = new Set<ProjectInviteRole>();
  for (const m of memberships) {
    if (m.workspaceId !== workspaceId) continue;
    if (m.role === 'workspace_admin' && m.scopeType === 'workspace') {
      targets.add('developer');
      targets.add('client');
    } else if (m.scopeType === 'project' && m.scopeId === projectId) {
      if (m.role === 'developer') targets.add('client');
      if (m.role === 'client') targets.add('developer');
    }
  }
  return [...targets];
}

export function canManageProjects(roles: readonly Role[]): boolean {
  return roles.includes('developer') || roles.includes('client');
}

export function canReportProgress(roles: readonly Role[]): boolean {
  return roles.includes('developer');
}

export interface AssetAccess {
  admin: boolean;
  roles: Role[];
}

export function assetAccess(
  memberships: readonly Membership[],
  workspaceId: string,
  assetId: string,
): AssetAccess {
  let admin = false;
  const roles: Role[] = [];
  for (const m of memberships) {
    if (m.workspaceId !== workspaceId) continue;
    if (m.role === 'workspace_admin' && m.scopeType === 'workspace') admin = true;
    if (m.scopeType === 'asset' && m.scopeId === assetId && !roles.includes(m.role)) roles.push(m.role);
  }
  return { admin, roles };
}

export function canCreateAsset(memberships: readonly Membership[], workspaceId: string): boolean {
  return memberships.some(
    (m) =>
      m.workspaceId === workspaceId &&
      ((m.role === 'workspace_admin' && m.scopeType === 'workspace') || m.role === 'client'),
  );
}

export function canManageAsset(access: AssetAccess): boolean {
  return access.admin || access.roles.includes('client');
}

export function canUploadAssetDocuments(access: AssetAccess): boolean {
  return (
    access.admin ||
    access.roles.includes('client') ||
    access.roles.includes('property_manager')
  );
}

export function canDeleteAssetDocument(access: AssetAccess): boolean {
  return access.admin || access.roles.includes('client');
}

export function canInviteToAsset(access: AssetAccess): boolean {
  return access.admin || access.roles.includes('client');
}
