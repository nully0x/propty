import { describe, expect, it } from 'vitest';
import { inviteTargets, roleLabel, scopeLabel, scopeTypesFor, type Role } from './invite';

const roles: Role[] = ['workspace_admin', 'developer', 'client', 'property_manager', 'tenant'];

describe('the invitation matrix', () => {
  it('matches the server, cell by cell', () => {
    const expected: Record<string, string[] | null> = {
      'workspace_admin>developer': ['project'],
      'workspace_admin>client': ['project', 'asset'],
      'workspace_admin>property_manager': ['asset'],
      'workspace_admin>tenant': ['asset'],
      'developer>client': ['project'],
      'client>developer': ['project'],
      'client>property_manager': ['asset'],
      'client>tenant': ['asset'],
      'property_manager>tenant': ['asset'],
    };
    for (const caller of roles) {
      for (const target of roles) {
        expect(scopeTypesFor(caller, target), `${caller} > ${target}`).toEqual(expected[`${caller}>${target}`] ?? null);
      }
    }
  });

  it('lists only what the caller may invite, in a stable order', () => {
    expect(inviteTargets('workspace_admin')).toEqual([
      { role: 'developer', scopes: ['project'] },
      { role: 'client', scopes: ['project', 'asset'] },
      { role: 'property_manager', scopes: ['asset'] },
      { role: 'tenant', scopes: ['asset'] },
    ]);
    expect(inviteTargets('developer')).toEqual([{ role: 'client', scopes: ['project'] }]);
    expect(inviteTargets('client')).toEqual([
      { role: 'developer', scopes: ['project'] },
      { role: 'property_manager', scopes: ['asset'] },
      { role: 'tenant', scopes: ['asset'] },
    ]);
    expect(inviteTargets('property_manager')).toEqual([{ role: 'tenant', scopes: ['asset'] }]);
    expect(inviteTargets('tenant')).toEqual([]);
  });

  it('names roles and scopes for people', () => {
    expect(roleLabel('workspace_admin')).toBe('Workspace owner');
    expect(roleLabel('property_manager')).toBe('Property manager');
    expect(roleLabel('client')).toBe('Client');
    expect(scopeLabel('project')).toBe('one project');
    expect(scopeLabel('asset')).toBe('one asset');
  });
});
