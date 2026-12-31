import { describe, expect, it } from 'vitest';

import type { Membership } from './api';
import {
  canCreateProjects,
  canManageProjects,
  canReadProjects,
  canReportProgress,
  projectInviteRoles,
  projectRoles,
} from './permissions';
import type { Role } from './invite';

function membership(
  role: Role,
  scopeType: Membership['scopeType'],
  scopeId: string | null,
  workspaceOwnerRole: Role = 'developer',
): Membership {
  return {
    id: `m-${role}-${scopeType}-${scopeId ?? 'none'}`,
    workspaceId: 'w1',
    workspaceName: 'Acme',
    workspaceSlug: 'acme',
    workspaceOwnerRole,
    role,
    scopeType,
    scopeId,
  };
}

describe('project permissions', () => {
  it('lets a developer create and manage projects and report progress', () => {
    expect(canManageProjects(['developer'])).toBe(true);
    expect(canReportProgress(['developer'])).toBe(true);
    expect(canCreateProjects([membership('workspace_admin', 'workspace', null, 'developer')], 'w1')).toBe(true);
  });

  it('lets a client manage their own workspace projects but not report progress', () => {
    const owner = membership('workspace_admin', 'workspace', null, 'client');
    expect(canCreateProjects([owner], 'w1')).toBe(true);
    expect(projectRoles([owner], 'w1', 'p1')).toEqual(['client']);
    expect(canManageProjects(['client'])).toBe(true);
    expect(canReportProgress(['client'])).toBe(false);
  });

  it('scopes invited developers and clients to their project only', () => {
    const dev = membership('developer', 'project', 'p1');
    const client = membership('client', 'project', 'p2');
    expect(projectRoles([dev, client], 'w1', 'p1')).toEqual(['developer']);
    expect(projectRoles([dev, client], 'w1', 'p2')).toEqual(['client']);
    expect(projectRoles([dev, client], 'w1', 'p3')).toEqual([]);
    expect(canCreateProjects([dev, client], 'w1')).toBe(false);
    expect(canReadProjects([dev], 'w1')).toBe(true);
    expect(canReadProjects([dev], 'w2')).toBe(false);
  });

  it('keeps property managers and tenants out of build-mode projects', () => {
    const manager = membership('property_manager', 'asset', 'a1');
    const tenant = membership('tenant', 'asset', 'a1');
    expect(canCreateProjects([manager, tenant], 'w1')).toBe(false);
    expect(canReadProjects([manager, tenant], 'w1')).toBe(false);
    expect(projectRoles([manager, tenant], 'w1', 'p1')).toEqual([]);
    expect(canManageProjects(['property_manager'])).toBe(false);
    expect(canReportProgress(['tenant'])).toBe(false);
  });

  it('shows project invitations only for the project the caller belongs to', () => {
    const owner = membership('workspace_admin', 'workspace', null, 'developer');
    expect(projectInviteRoles([owner], 'w1', 'p1')).toEqual(['developer', 'client']);
    expect(projectInviteRoles([membership('developer', 'project', 'p1')], 'w1', 'p1')).toEqual(['client']);
    expect(projectInviteRoles([membership('client', 'project', 'p1')], 'w1', 'p1')).toEqual(['developer']);
    expect(projectInviteRoles([membership('developer', 'project', 'p2')], 'w1', 'p1')).toEqual([]);
    expect(projectInviteRoles([membership('property_manager', 'asset', 'a1')], 'w1', 'p1')).toEqual([]);
  });

  it('uses the owner operating role when a user owns the workspace', () => {
    const owner = membership('workspace_admin', 'workspace', null, 'developer');
    const projectMember = membership('client', 'project', 'p1');
    expect(projectRoles([owner, projectMember], 'w1', 'p1')).toEqual(['developer', 'client']);
    expect(canReportProgress(projectRoles([owner, projectMember], 'w1', 'p1'))).toBe(true);
  });
});
