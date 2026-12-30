import { describe, expect, it } from 'vitest';

import { canManageProjects, canReportProgress } from './permissions';

describe('project permissions', () => {
  it('lets a developer create and manage projects and report progress', () => {
    expect(canManageProjects(['developer'])).toBe(true);
    expect(canReportProgress(['developer'])).toBe(true);
  });

  it('lets a client create and manage projects but not report progress', () => {
    expect(canManageProjects(['client'])).toBe(true);
    expect(canReportProgress(['client'])).toBe(false);
  });

  it('keeps property managers and tenants out of both controls', () => {
    for (const roles of [['property_manager'], ['tenant']] as const) {
      expect(canManageProjects([...roles])).toBe(false);
      expect(canReportProgress([...roles])).toBe(false);
    }
  });

  it('uses the developer capability when a user holds both roles', () => {
    expect(canManageProjects(['client', 'developer'])).toBe(true);
    expect(canReportProgress(['client', 'developer'])).toBe(true);
  });
});
