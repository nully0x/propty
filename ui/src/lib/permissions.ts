import type { Role } from './invite';

export function canManageProjects(roles: readonly Role[]): boolean {
  return roles.includes('developer') || roles.includes('client');
}

export function canReportProgress(roles: readonly Role[]): boolean {
  return roles.includes('developer');
}
