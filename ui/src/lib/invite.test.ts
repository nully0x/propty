import { describe, expect, it } from 'vitest';
import { inviteTargets, roleLabel, scopeTypesFor, type Role } from './invite';

const roles: Role[] = ['developer', 'client', 'property_manager', 'tenant'];

describe('the invitation matrix', () => {
  it('matches the server, cell by cell', () => {
    const expected: Record<string, string[] | null> = {
      'developer>client': ['workspace'],
      'client>developer': ['workspace'],
      'client>property_manager': ['workspace', 'property'],
      'client>tenant': ['property'],
      'property_manager>tenant': ['property'],
    };
    for (const caller of roles) {
      for (const target of roles) {
        expect(scopeTypesFor(caller, target), `${caller} > ${target}`).toEqual(expected[`${caller}>${target}`] ?? null);
      }
    }
  });

  it('lists only what the caller may invite, in a stable order', () => {
    expect(inviteTargets('developer')).toEqual([{ role: 'client', scopes: ['workspace'] }]);
    expect(inviteTargets('client')).toEqual([
      { role: 'developer', scopes: ['workspace'] },
      { role: 'property_manager', scopes: ['workspace', 'property'] },
      { role: 'tenant', scopes: ['property'] },
    ]);
    expect(inviteTargets('property_manager')).toEqual([{ role: 'tenant', scopes: ['property'] }]);
    expect(inviteTargets('tenant')).toEqual([]);
  });

  it('names roles for people', () => {
    expect(roleLabel('property_manager')).toBe('Property manager');
    expect(roleLabel('client')).toBe('Client');
  });
});
